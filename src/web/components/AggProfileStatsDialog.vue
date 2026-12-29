<script setup lang="ts">
import { t } from "@shared/i18n";
import { buildAbsolutePublicUrl, normalizeBaseUrl } from "@shared/urlScheme";
import type {
  AggProfileAccessLog,
  AggProfileLogsResponse,
  AggProfileStatsResponse,
  AggProfileView,
  ShortLinkRecord,
} from "@shared/types";
import {
  BarChart3,
  Check,
  Clock,
  Copy,
  Download,
  Globe,
  Layers,
  Link2,
  Radio,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
  TrendingUp,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import { httpStatusTone, tokenizeLogLine } from "./ui/logCodeHighlight";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    profile: AggProfileView | null;
    publicBaseUrl: string;
  }>(),
  {
    publicBaseUrl: "",
  },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  notify: [msg: string, tone?: "ok" | "err"];
  changed: [];
  openPublicSettings: [section?: "services" | "shortlink" | "base-url"];
}>();

const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();

const activeTab = ref("links");
const statsLoading = ref(false);
const statsError = ref("");
const stats = ref<AggProfileStatsResponse | null>(null);

const logsLoading = ref(false);
const logsError = ref("");
const logsData = ref<AggProfileLogsResponse>({ items: [], total: 0, page: 1, pageSize: 20 });
const logsSearch = ref("");
const logsVia = ref("");
const logsPage = ref(1);
const logsPageSize = ref(20);

const togglingDirect = ref(false);
const togglingLinkIds = reactive(new Set<number>());
const pendingDeleteLink = ref<ShortLinkRecord | null>(null);
const deletingLink = ref(false);
const clearShortLinksOpen = ref(false);
const clearingShortLinks = ref(false);
const resetTokenOpen = ref(false);
const resettingToken = ref(false);
const clearLogsOpen = ref(false);
const clearingLogs = ref(false);

let statsSeq = 0;
let logsSeq = 0;
let searchDebounceTimer: ReturnType<typeof setTimeout> | null = null;

const normalizedBaseUrl = computed(() => normalizeBaseUrl(props.publicBaseUrl));
const hasPublicBase = computed(() => Boolean(normalizedBaseUrl.value));

const hasLegacyShortLinks = computed(
  () =>
    Boolean(stats.value?.shortLinks.length) ||
    Boolean(stats.value?.byVia.some((item) => item.name === "short_link")),
);

const tabOptions = computed(() => [
  {
    value: "links",
    label: t("统计概览"),
  },
  {
    value: "logs",
    label: t("订阅日志 ({count})", { count: logsData.value.total }),
  },
]);

const viaOptions = computed(() => [
  { value: "", label: t("全部方式") },
  { value: "direct", label: t("直接订阅") },
  { value: "convert", label: t("规则转换") },
  ...(hasLegacyShortLinks.value ? [{ value: "short_link", label: t("历史短链") }] : []),
]);

const maxDailyCount = computed(() => {
  const list = stats.value?.dailyTrend ?? [];
  return list.reduce((max, item) => Math.max(max, item.count), 1);
});

const peakDailyRaw = computed(() => {
  const list = stats.value?.dailyTrend ?? [];
  return list.reduce((max, item) => Math.max(max, item.count), 0);
});

const viaTotal = computed(() =>
  (stats.value?.byVia ?? []).reduce((sum, item) => sum + item.count, 0),
);

const formatTotal = computed(() =>
  (stats.value?.byFormat ?? []).reduce((sum, item) => sum + item.count, 0),
);

const directEnabled = computed(() => stats.value?.directLinkEnabled ?? props.profile?.enabled ?? false);

const directFullUrl = computed(() => {
  const path = stats.value?.directLink ?? props.profile?.link ?? "";
  if (!path) return "";
  return buildAbsolutePublicUrl(path, normalizedBaseUrl.value);
});

function percentOf(count: number, total: number): number {
  if (total <= 0) return 0;
  return Math.min(100, Math.round((count / total) * 100));
}

function viaLabel(via: string): string {
  switch (via) {
    case "short_link":
      return t("历史短链");
    case "convert":
      return t("规则转换");
    default:
      return t("直接订阅");
  }
}

function viaColorClass(via: string): string {
  switch (via) {
    case "short_link":
      return "is-brand";
    case "convert":
      return "is-ok";
    default:
      return "is-violet";
  }
}

function viaPillClass(via: string): string {
  switch (via) {
    case "short_link":
      return "st-pill--accent";
    case "convert":
      return "st-pill--ok";
    default:
      return "";
  }
}

function formatColorClass(format: string, index: number): string {
  switch (format.toLowerCase()) {
    case "clash":
    case "mihomo":
      return "is-brand";
    case "singbox":
    case "sing-box":
      return "is-violet";
    case "base64":
    case "mixed":
    case "shadowrocket":
      return "is-ok";
    case "uri":
    case "plain":
      return "is-cyan";
    default:
      return index % 2 === 0 ? "is-warn" : "is-brand";
  }
}

function formatDisplayName(format: string): string {
  const key = format.toLowerCase();
  if (!key || key === "auto") return "AUTO";
  return format.toUpperCase();
}

function shortLinkStatus(link: ShortLinkRecord): { label: string; className: string } {
  if (!link.enabled) return { label: t("已停用"), className: "" };
  if (link.expiresAt <= Date.now()) return { label: t("已过期"), className: "st-pill--warn" };
  return { label: t("有效"), className: "st-pill--ok" };
}

function shortLinkTypeLabel(link: ShortLinkRecord): string {
  return link.targetPath.startsWith("/agg/") ? t("直接聚合") : t("规则转换");
}

function shortLinkFullUrl(link: ShortLinkRecord): string {
  return buildAbsolutePublicUrl(`/d/${link.code}`, normalizedBaseUrl.value);
}

function formatShortDate(ymd: string): string {
  return ymd.length >= 10 ? ymd.slice(5) : ymd;
}

function clearSearchTimer() {
  if (searchDebounceTimer !== null) {
    clearTimeout(searchDebounceTimer);
    searchDebounceTimer = null;
  }
}

async function loadStats() {
  const id = props.profile?.id;
  if (!props.open || id == null) return;
  const seq = ++statsSeq;
  statsLoading.value = true;
  statsError.value = "";
  try {
    const res = await api.aggProfileStats(id);
    if (seq !== statsSeq) return;
    stats.value = res;
  } catch (err) {
    if (seq !== statsSeq) return;
    statsError.value = err instanceof Error ? err.message : t("加载订阅统计失败");
  } finally {
    if (seq === statsSeq) statsLoading.value = false;
  }
}

async function loadLogs() {
  const id = props.profile?.id;
  if (!props.open || id == null) return;
  const seq = ++logsSeq;
  logsLoading.value = true;
  logsError.value = "";
  try {
    const res = await api.aggProfileLogs(id, {
      page: logsPage.value,
      pageSize: logsPageSize.value,
      via: logsVia.value || undefined,
      query: logsSearch.value.trim() || undefined,
    });
    if (seq !== logsSeq) return;
    logsData.value = res;
    void ensureIpGeo(res.items.map((item) => item.clientIp).filter(Boolean));
  } catch (err) {
    if (seq !== logsSeq) return;
    logsError.value = err instanceof Error ? err.message : t("加载订阅日志失败");
  } finally {
    if (seq === logsSeq) logsLoading.value = false;
  }
}

watch(
  () => [props.open, props.profile?.id] as const,
  ([open]) => {
    clearSearchTimer();
    if (!open) return;
    activeTab.value = "links";
    logsSearch.value = "";
    logsVia.value = "";
    logsPage.value = 1;
    stats.value = null;
    clearCopyFeedback();
    void loadStats();
    void loadLogs();
  },
);

watch([logsVia, logsPage, logsPageSize], () => {
  if (props.open && props.profile) void loadLogs();
});

watch(logsSearch, () => {
  if (!props.open || !props.profile) return;
  clearSearchTimer();
  searchDebounceTimer = setTimeout(() => {
    searchDebounceTimer = null;
    logsPage.value = 1;
    void loadLogs();
  }, 280);
});

onBeforeUnmount(() => {
  clearSearchTimer();
});

function applyLogSearch() {
  clearSearchTimer();
  logsPage.value = 1;
  void loadLogs();
}

async function copyText(text: string, key: string, msg: string) {
  if (!text) return;
  try {
    await copyToClipboard(text);
    markCopied(key);
    emit("notify", msg, "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function toggleDirectEnabled(enabled: boolean) {
  const id = props.profile?.id;
  if (id == null || togglingDirect.value) return;
  togglingDirect.value = true;
  try {
    await api.updateAggProfile(id, { enabled });
    const name = props.profile?.name ?? "";
    emit("notify", enabled ? t("已启用分组「{name}」", { name }) : t("已停用分组「{name}」", { name }), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("更新分组状态失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    togglingDirect.value = false;
  }
}

async function confirmResetToken() {
  const profile = props.profile;
  if (!profile || resettingToken.value) return;
  resettingToken.value = true;
  try {
    await api.resetAggProfileToken(profile.id);
    resetTokenOpen.value = false;
    emit("notify", t("已重置匿名订阅链接"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("重置链接失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    resettingToken.value = false;
  }
}

async function toggleShortLink(link: ShortLinkRecord, enabled: boolean) {
  if (togglingLinkIds.has(link.id)) return;
  togglingLinkIds.add(link.id);
  try {
    await api.updateShortLink(link.id, { enabled });
    emit("notify", enabled ? t("已启用短链") : t("已禁用短链"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("更新短链状态失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    togglingLinkIds.delete(link.id);
  }
}

async function confirmDeleteShortLink() {
  const target = pendingDeleteLink.value;
  if (!target || deletingLink.value) return;
  deletingLink.value = true;
  try {
    await api.deleteShortLink(target.id);
    pendingDeleteLink.value = null;
    emit("notify", t("已删除短链 /d/{code}", { code: target.code }), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("删除短链失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    deletingLink.value = false;
  }
}

async function confirmClearShortLinks() {
  const id = props.profile?.id;
  if (id == null || clearingShortLinks.value) return;
  clearingShortLinks.value = true;
  try {
    await api.clearAggProfileShortLinks(id);
    clearShortLinksOpen.value = false;
    emit("notify", t("已撤销全部短链"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("撤销短链失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    clearingShortLinks.value = false;
  }
}

async function confirmClearLogs() {
  const id = props.profile?.id;
  if (id == null || clearingLogs.value) return;
  clearingLogs.value = true;
  try {
    await api.clearAggProfileLogs(id);
    clearLogsOpen.value = false;
    logsPage.value = 1;
    emit("notify", t("已清空订阅日志"), "ok");
    await Promise.all([loadStats(), loadLogs()]);
  } catch (err) {
    emit(
      "notify",
      t("清空日志失败：{reason}", {
        reason: err instanceof Error ? err.message : t("未知错误"),
      }),
      "err",
    );
  } finally {
    clearingLogs.value = false;
  }
}

const logLineOffset = computed(() => (logsPage.value - 1) * logsPageSize.value);

function logLineNumber(index: number): number {
  return logLineOffset.value + index + 1;
}

function formatStatusLabel(status: number): string {
  return Number.isFinite(status) && status > 0 ? String(status) : "—";
}

function exportLogs(): void {
  if (!logsData.value.items.length || !props.profile) return;
  const payload = {
    profileId: props.profile.id,
    profileName: props.profile.name,
    page: logsPage.value,
    pageSize: logsPageSize.value,
    total: logsData.value.total,
    exportedAt: new Date().toISOString(),
    items: logsData.value.items,
  };
  const blob = new Blob([JSON.stringify(payload, null, 2)], { type: "application/json;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = `subgate-agg-logs-${props.profile.id}-p${logsPage.value}.json`;
  link.click();
  URL.revokeObjectURL(url);
  emit("notify", t("已导出当前页日志"), "ok");
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="profile ? t('订阅统计与日志 · {name}', { name: profile.name }) : t('订阅统计与日志')"
    :description="t('查看匿名订阅链接状态、拉取趋势与每次订阅的具体时间')"
    size="xl"
    @update:open="emit('update:open', $event)"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--violet" aria-hidden="true">
        <BarChart3 class="h-4 w-4" />
      </span>
    </template>

    <div v-if="profile" class="st-agg-stats-dialog">
      <!-- 4-cell KPI strip -->
      <div class="st-agg-stats-kpis">
        <div class="st-agg-stats-kpi" :class="directEnabled ? 'is-green' : ''">
          <div class="st-agg-kpi-head">
            <span class="st-agg-stats-kpi-label">{{ t("订阅状态") }}</span>
            <span
              class="st-head-icon st-agg-kpi-icon"
              :class="directEnabled ? 'st-head-icon--green' : ''"
              aria-hidden="true"
            >
              <Radio class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="inline-flex items-center gap-1.5 text-[1.05rem] font-bold leading-tight text-ink">
            <span v-if="directEnabled" class="st-agg-live-dot" aria-hidden="true" />
            {{ directEnabled ? t("启用中") : t("已停用") }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ profile.ruleConfigUrl ? t("已启用默认规则") : t("直接聚合输出") }}
          </span>
        </div>
        <div class="st-agg-stats-kpi is-blue">
          <div class="st-agg-kpi-head">
            <span class="st-agg-stats-kpi-label">{{ t("累计拉取") }}</span>
            <span class="st-head-icon st-head-icon--blue st-agg-kpi-icon" aria-hidden="true">
              <TrendingUp class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="mono text-[1.25rem] font-bold leading-tight text-ink">
            {{ stats?.totalAccessCount ?? profile.accessCount }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ t("近 24 小时 {day} · 近 7 天 {week}", { day: stats?.access24h ?? 0, week: stats?.access7d ?? 0 }) }}
          </span>
        </div>
        <div class="st-agg-stats-kpi is-violet">
          <div class="st-agg-kpi-head">
            <span class="st-agg-stats-kpi-label">{{ t("独立访问 IP") }}</span>
            <span class="st-head-icon st-head-icon--violet st-agg-kpi-icon" aria-hidden="true">
              <Globe class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="mono text-[1.25rem] font-bold leading-tight text-ink">
            {{ stats?.uniqueIps7d ?? 0 }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ t("累计 {total} 个", { total: stats?.uniqueIpsTotal ?? 0 }) }}
          </span>
        </div>
        <div class="st-agg-stats-kpi is-amber">
          <div class="st-agg-kpi-head">
            <span class="st-agg-stats-kpi-label">{{ t("最近订阅时间") }}</span>
            <span class="st-head-icon st-head-icon--amber st-agg-kpi-icon" aria-hidden="true">
              <Clock class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="mono text-[13px] font-semibold leading-snug text-ink">
            {{ (stats?.lastAccessAt ?? profile.lastAccessAt) ? formatFullTime(stats?.lastAccessAt ?? profile.lastAccessAt!) : t("尚未订阅") }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ (stats?.lastAccessAt ?? profile.lastAccessAt) ? formatTime(stats?.lastAccessAt ?? profile.lastAccessAt!) : "—" }}
          </span>
        </div>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-2">
        <UiSegmented v-model="activeTab" :options="tabOptions" />
        <UiButton
          variant="ghost"
          size="sm"
          :disabled="statsLoading || logsLoading"
          @click="loadStats(); loadLogs()"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': statsLoading || logsLoading }" />
          {{ t("刷新数据") }}
        </UiButton>
      </div>

      <!-- Tab 1: Issued Links & Breakdown -->
      <div v-if="activeTab === 'links'" class="st-agg-stats-pane space-y-3">
        <p v-if="statsError" class="rounded-field bg-danger-soft px-3 py-2 text-xs text-danger">{{ statsError }}</p>
        <div v-else-if="stats === null && statsLoading" class="st-agg-loading-box">
          <RefreshCw class="h-4 w-4 animate-spin text-ink-3" />
          <span>{{ t("正在加载统计数据...") }}</span>
        </div>

        <!-- Anonymous subscription link with reset/toggle controls -->
        <section class="st-agg-stats-panel">
          <div class="st-agg-stats-panel-head">
            <div class="flex flex-wrap items-center gap-2">
              <span class="st-head-icon st-head-icon--blue st-agg-panel-icon" aria-hidden="true">
                <Link2 class="h-3.5 w-3.5" />
              </span>
              <span class="text-xs font-semibold text-ink">{{ t("匿名订阅链接") }}</span>
              <el-tag
                class="st-pill st-pill--dot st-pill--compact"
                :class="directEnabled ? 'st-pill--ok' : ''"
              >
                {{ directEnabled ? t("有效") : t("已停用") }}
              </el-tag>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <UiSwitch
                :model-value="directEnabled"
                :disabled="togglingDirect"
                :label="directEnabled ? t('停用分组') : t('启用分组')"
                @update:model-value="(val) => toggleDirectEnabled(Boolean(val))"
              />
              <UiButton
                variant="danger-quiet"
                size="sm"
                @click="resetTokenOpen = true"
              >
                <RotateCcw class="h-3.5 w-3.5" />
                {{ t("重置作废") }}
              </UiButton>
            </div>
          </div>
          <div v-if="hasPublicBase" class="st-agg-stats-link-row">
            <code class="mono min-w-0 flex-1 break-all text-xs text-ink">{{ directFullUrl }}</code>
            <UiButton
              variant="quiet"
              size="sm"
              class="shrink-0"
              @click="copyText(directFullUrl, 'stats:direct', t('已复制订阅链接'))"
            >
              <Check v-if="isCopied('stats:direct')" class="h-3.5 w-3.5 text-ok" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied("stats:direct") ? t("已复制") : t("复制") }}
            </UiButton>
          </div>
          <div v-else class="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-2">
            <span>{{ t("配置公开访问地址后可复制完整订阅链接。") }}</span>
            <UiButton
              variant="quiet"
              size="sm"
              @click="emit('update:open', false); emit('openPublicSettings', 'base-url')"
            >
              {{ t("去配置") }}
            </UiButton>
          </div>
        </section>

        <!-- Legacy short links (only shown when historical records exist) -->
        <section v-if="stats && stats.shortLinks.length > 0" class="st-agg-stats-panel">
          <div class="st-agg-stats-panel-head">
            <span class="inline-flex items-center gap-2 text-xs font-semibold text-ink">
              <span class="st-head-icon st-head-icon--amber st-agg-panel-icon" aria-hidden="true">
                <Link2 class="h-3.5 w-3.5" />
              </span>
              {{ t("历史短链 ({active}/{total})", { active: stats.activeShortLinkCount, total: stats.totalShortLinkCount }) }}
            </span>
            <UiButton
              variant="danger-quiet"
              size="sm"
              @click="clearShortLinksOpen = true"
            >
              <Trash2 class="h-3.5 w-3.5" />
              {{ t("撤销全部短链") }}
            </UiButton>
          </div>
          <div class="st-agg-short-list">
            <div v-for="link in stats.shortLinks" :key="link.id" class="st-agg-short-row">
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <code class="mono text-xs font-semibold text-ink">/d/{{ link.code }}</code>
                  <el-tag class="st-pill st-pill--compact" :class="shortLinkStatus(link).className">
                    {{ shortLinkStatus(link).label }}
                  </el-tag>
                  <el-tag class="st-pill st-pill--compact">
                    {{ shortLinkTypeLabel(link) }}
                  </el-tag>
                  <span v-if="link.note" class="truncate text-[11.5px] text-ink-2">{{ link.note }}</span>
                </div>
                <p class="text-[11px] text-ink-3">
                  {{
                    t("拉取 {count} 次 · 最近 {last} · 到期 {exp}", {
                      count: link.accessCount,
                      last: link.lastAccessedAt ? formatFullTime(link.lastAccessedAt) : t("尚未访问"),
                      exp: formatFullTime(link.expiresAt),
                    })
                  }}
                </p>
              </div>
              <div class="flex shrink-0 flex-wrap items-center gap-1.5">
                <UiSwitch
                  :model-value="link.enabled"
                  :disabled="togglingLinkIds.has(link.id)"
                  :label="link.enabled ? t('禁用短链') : t('启用短链')"
                  @update:model-value="(val) => toggleShortLink(link, Boolean(val))"
                />
                <UiButton
                  v-if="hasPublicBase"
                  variant="ghost"
                  size="sm"
                  @click="copyText(shortLinkFullUrl(link), `stats:sl:${link.id}`, t('已复制短链地址'))"
                >
                  <Check v-if="isCopied(`stats:sl:${link.id}`)" class="h-3.5 w-3.5 text-ok" />
                  <Copy v-else class="h-3.5 w-3.5" />
                  {{ isCopied(`stats:sl:${link.id}`) ? t("已复制") : t("复制") }}
                </UiButton>
                <UiButton
                  variant="danger-quiet"
                  size="sm"
                  @click="pendingDeleteLink = link"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                  {{ t("撤销短链") }}
                </UiButton>
              </div>
            </div>
          </div>
        </section>

        <!-- 7-day trend + styled breakdowns -->
        <section v-if="stats" class="grid grid-cols-1 gap-3 md:grid-cols-2">
          <div class="st-agg-stats-panel st-agg-stats-panel--flex">
            <div class="st-agg-stats-panel-head">
              <span class="inline-flex items-center gap-2 text-xs font-semibold text-ink">
                <span class="st-head-icon st-head-icon--blue st-agg-panel-icon" aria-hidden="true">
                  <BarChart3 class="h-3.5 w-3.5" />
                </span>
                {{ t("近 7 天订阅趋势") }}
              </span>
              <span class="mono text-[11px] text-ink-3">{{ t("近 7 天 {count} 次", { count: stats.access7d }) }}</span>
            </div>
            <div class="st-agg-trend">
              <div
                v-for="item in stats.dailyTrend"
                :key="item.date"
                class="st-agg-trend-col"
                :class="{ 'is-peak': peakDailyRaw > 0 && item.count === peakDailyRaw }"
                :title="`${item.date}: ${item.count}`"
              >
                <span class="mono st-agg-trend-val">{{ item.count > 0 ? item.count : "" }}</span>
                <div class="st-agg-trend-track">
                  <div
                    class="st-agg-trend-bar"
                    :style="{ height: item.count > 0 ? `${Math.max(10, Math.round((item.count / maxDailyCount) * 100))}%` : '0%' }"
                  />
                </div>
                <span class="mono st-agg-trend-date">{{ formatShortDate(item.date) }}</span>
              </div>
            </div>
          </div>

          <div class="st-agg-stats-panel st-agg-stats-panel--flex">
            <div class="st-agg-stats-panel-head">
              <span class="inline-flex items-center gap-2 text-xs font-semibold text-ink">
                <span class="st-head-icon st-head-icon--teal st-agg-panel-icon" aria-hidden="true">
                  <Layers class="h-3.5 w-3.5" />
                </span>
                {{ t("格式与方式分布") }}
              </span>
            </div>
            <div class="st-dist-sections">
              <div class="st-dist-group">
                <p class="st-dist-heading">{{ t("访问方式") }}</p>
                <div v-if="stats.byVia.length > 0" class="st-dist-list">
                  <div v-for="item in stats.byVia" :key="item.name" class="st-dist-row">
                    <div class="st-dist-row-head">
                      <span class="st-dist-name">
                        <span class="st-dist-dot" :class="viaColorClass(item.name)" aria-hidden="true" />
                        <span>{{ viaLabel(item.name) }}</span>
                      </span>
                      <span class="mono st-dist-meta">
                        {{ t("{count} 次", { count: item.count }) }} · {{ percentOf(item.count, viaTotal) }}%
                      </span>
                    </div>
                    <div class="st-dist-track">
                      <div
                        class="st-dist-fill"
                        :class="viaColorClass(item.name)"
                        :style="{ width: `${Math.max(4, percentOf(item.count, viaTotal))}%` }"
                      />
                    </div>
                  </div>
                </div>
                <p v-else class="st-dist-empty">{{ t("暂无记录") }}</p>
              </div>

              <div class="st-dist-divider" />

              <div class="st-dist-group">
                <p class="st-dist-heading">{{ t("输出格式") }}</p>
                <div v-if="stats.byFormat.length > 0" class="st-dist-list">
                  <div v-for="(item, idx) in stats.byFormat" :key="item.name" class="st-dist-row">
                    <div class="st-dist-row-head">
                      <span class="st-dist-name">
                        <span class="st-dist-dot" :class="formatColorClass(item.name, idx)" aria-hidden="true" />
                        <span class="mono">{{ formatDisplayName(item.name) }}</span>
                      </span>
                      <span class="mono st-dist-meta">
                        {{ t("{count} 次", { count: item.count }) }} · {{ percentOf(item.count, formatTotal) }}%
                      </span>
                    </div>
                    <div class="st-dist-track">
                      <div
                        class="st-dist-fill"
                        :class="formatColorClass(item.name, idx)"
                        :style="{ width: `${Math.max(4, percentOf(item.count, formatTotal))}%` }"
                      />
                    </div>
                  </div>
                </div>
                <p v-else class="st-dist-empty">{{ t("暂无记录") }}</p>
              </div>
            </div>
          </div>
        </section>
      </div>

      <!-- Tab 2: Access Logs -->
      <div v-else class="st-agg-logs-pane">
        <div class="flex flex-none flex-wrap items-center gap-2">
          <form class="min-w-[180px] flex-1" @submit.prevent="applyLogSearch">
            <el-input
              v-model="logsSearch"
              clearable
              :placeholder="t('搜索 IP、客户端或规则')"
              :aria-label="t('搜索订阅日志')"
              @clear="applyLogSearch"
            >
              <template #prefix>
                <Search class="h-3.5 w-3.5 text-ink-3" />
              </template>
            </el-input>
          </form>
          <div class="w-[132px] shrink-0">
            <UiSelect v-model="logsVia" :options="viaOptions" :aria-label="t('筛选访问方式')" />
          </div>
          <UiButton
            variant="quiet"
            size="sm"
            :disabled="logsData.items.length === 0"
            :title="t('导出当前页订阅日志（JSON）')"
            @click="exportLogs"
          >
            <Download class="h-3.5 w-3.5" />
            {{ t("导出当前页") }}
          </UiButton>
          <UiButton
            variant="danger-quiet"
            size="sm"
            :disabled="logsData.total === 0 || clearingLogs"
            @click="clearLogsOpen = true"
          >
            <Trash2 class="h-3.5 w-3.5" />
            {{ t("清空日志") }}
          </UiButton>
        </div>

        <p v-if="logsError" class="flex-none rounded-field bg-danger-soft px-3 py-2 text-xs text-danger">{{ logsError }}</p>

        <div v-else-if="logsLoading && logsData.items.length === 0" class="st-agg-loading-box">
          <RefreshCw class="h-4 w-4 animate-spin text-ink-3" />
          <span>{{ t("正在加载日志...") }}</span>
        </div>

        <div v-else-if="!logsLoading && logsData.items.length === 0" class="st-agg-logs-empty">
          <EmptyState
            :icon="Search"
            :title="t('暂无订阅日志')"
            :description="t('客户端通过匿名订阅链接或规则转换拉取订阅后，会在此记录具体时间与来源。')"
          />
        </div>

        <template v-else>
          <div class="st-agg-code-log" role="region" :aria-label="t('订阅日志')">
            <div class="st-agg-code-bar">
              <span class="st-agg-code-bar-title">{{ t("订阅日志") }}</span>
              <span class="mono st-agg-code-bar-meta">
                {{ t("共 {total} 条 · 当前页 {shown} 条", { total: logsData.total, shown: logsData.items.length }) }}
              </span>
            </div>
            <div class="st-agg-code-head" aria-hidden="true">
              <span class="st-agg-code-col-num">#</span>
              <span class="st-agg-code-col-time">{{ t("订阅时间") }}</span>
              <span class="st-agg-code-col-status">{{ t("状态") }}</span>
              <span class="st-agg-code-col-via">{{ t("访问方式") }}</span>
              <span class="st-agg-code-col-fmt">{{ t("格式") }}</span>
              <span class="st-agg-code-col-ip">{{ t("客户端 IP") }}</span>
              <span class="st-agg-code-col-nodes">{{ t("节点") }}</span>
              <span class="st-agg-code-col-detail">{{ t("客户端与规则") }}</span>
            </div>

            <div class="st-agg-code-body">
              <div
                v-for="(row, index) in logsData.items"
                :key="row.id"
                class="st-agg-code-row"
                :class="'is-' + httpStatusTone(row.status)"
              >
                <span class="st-agg-code-gutter" aria-hidden="true">{{ logLineNumber(index) }}</span>
                <span class="st-agg-code-cell st-agg-code-col-time st-tok-time">{{ formatFullTime(row.ts) }}</span>
                <span class="st-agg-code-cell st-agg-code-col-status">
                  <span class="st-code-status" :class="'is-' + httpStatusTone(row.status)">
                    {{ formatStatusLabel(row.status) }}
                  </span>
                </span>
                <span class="st-agg-code-cell st-agg-code-col-via">
                  <span class="st-agg-code-via-wrap">
                    <el-tag class="st-pill st-pill--compact" :class="viaPillClass(row.via)">
                      {{ viaLabel(row.via) }}
                    </el-tag>
                    <span v-if="row.shortCode" class="st-tok-url">/d/{{ row.shortCode }}</span>
                  </span>
                </span>
                <span class="st-agg-code-cell st-agg-code-col-fmt">
                  <span class="st-code-fmt">{{ (row.format || "auto").toUpperCase() }}</span>
                </span>
                <span class="st-agg-code-cell st-agg-code-col-ip">
                  <span class="st-agg-code-ip">{{ row.clientIp || "—" }}</span>
                  <span v-if="ipGeoText(row.clientIp)" class="st-agg-code-geo">{{ ipGeoText(row.clientIp) }}</span>
                </span>
                <span class="st-agg-code-cell st-agg-code-col-nodes st-tok-number">
                  {{ row.nodeCount }}
                </span>
                <span class="st-agg-code-cell st-agg-code-col-detail">
                  <span v-if="row.userAgent" class="st-agg-code-line">
                    <template v-for="(tok, ti) in tokenizeLogLine(row.userAgent)" :key="ti">
                      <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                      <template v-else>{{ tok.text }}</template>
                    </template>
                  </span>
                  <span v-else class="st-tok-time">—</span>
                  <span v-if="row.ruleUrl" class="st-agg-code-rule">
                    <template v-for="(tok, ti) in tokenizeLogLine(row.ruleUrl)" :key="'r' + ti">
                      <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                      <template v-else>{{ tok.text }}</template>
                    </template>
                  </span>
                </span>
              </div>
            </div>

            <div class="st-agg-code-cards">
              <article
                v-for="(row, index) in logsData.items"
                :key="'m-' + row.id"
                class="st-agg-code-card"
                :class="'is-' + httpStatusTone(row.status)"
              >
                <div class="st-agg-code-card-head">
                  <span class="st-agg-code-card-num" aria-hidden="true">#{{ logLineNumber(index) }}</span>
                  <span class="st-tok-time">{{ formatFullTime(row.ts) }}</span>
                  <span class="st-code-status" :class="'is-' + httpStatusTone(row.status)">
                    {{ formatStatusLabel(row.status) }}
                  </span>
                  <span class="st-tok-number st-agg-code-card-nodes">
                    {{ t("{count} 节点", { count: row.nodeCount }) }}
                  </span>
                </div>
                <div class="st-agg-code-card-meta">
                  <el-tag class="st-pill st-pill--compact" :class="viaPillClass(row.via)">{{ viaLabel(row.via) }}</el-tag>
                  <span class="st-code-fmt">{{ (row.format || "auto").toUpperCase() }}</span>
                  <span v-if="row.shortCode" class="st-tok-url">/d/{{ row.shortCode }}</span>
                </div>
                <div class="st-agg-code-card-line">
                  <span class="st-agg-code-ip">{{ row.clientIp || "—" }}</span>
                  <span v-if="ipGeoText(row.clientIp)" class="st-agg-code-geo"> · {{ ipGeoText(row.clientIp) }}</span>
                </div>
                <div v-if="row.ruleUrl" class="st-agg-code-card-line">
                  <template v-for="(tok, ti) in tokenizeLogLine(row.ruleUrl)" :key="'mr' + ti">
                    <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                    <template v-else>{{ tok.text }}</template>
                  </template>
                </div>
                <div v-if="row.userAgent" class="st-agg-code-card-line st-agg-code-card-ua">
                  <template v-for="(tok, ti) in tokenizeLogLine(row.userAgent)" :key="'mu' + ti">
                    <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                    <template v-else>{{ tok.text }}</template>
                  </template>
                </div>
              </article>
            </div>
          </div>

          <div class="flex-none pt-0.5">
            <UiPagination
              v-model:page="logsPage"
              v-model:page-size="logsPageSize"
              :total="logsData.total"
              :unit="t('条记录')"
            />
          </div>
        </template>
      </div>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("关闭") }}</UiButton>
    </template>
  </UiDialog>

  <ConfirmDialog
    :open="pendingDeleteLink !== null"
    :title="t('撤销短链')"
    :message="pendingDeleteLink ? t('确认撤销短链 /d/{code} 吗？撤销后该链接立即失效且无法恢复。', { code: pendingDeleteLink.code }) : ''"
    :confirm-label="t('撤销短链')"
    :loading="deletingLink"
    @update:open="(val) => !val && (pendingDeleteLink = null)"
    @confirm="confirmDeleteShortLink"
  />

  <ConfirmDialog
    :open="clearShortLinksOpen"
    :title="t('撤销全部短链')"
    :message="profile ? t('确认撤销「{name}」名下的全部 {count} 个短链吗？撤销后均立即失效。', { name: profile.name, count: stats?.totalShortLinkCount ?? 0 }) : ''"
    :confirm-label="t('撤销全部短链')"
    :loading="clearingShortLinks"
    @update:open="(val) => !val && (clearShortLinksOpen = false)"
    @confirm="confirmClearShortLinks"
  />

  <ConfirmDialog
    :open="resetTokenOpen"
    :title="t('重置并作废旧地址')"
    :message="profile ? t('重置后「{name}」的旧匿名订阅链接会立即失效，客户端需更换新链接。', { name: profile.name }) : ''"
    :confirm-label="t('确认重置')"
    :loading="resettingToken"
    @update:open="(val) => !val && (resetTokenOpen = false)"
    @confirm="confirmResetToken"
  />

  <ConfirmDialog
    :open="clearLogsOpen"
    :title="t('清空订阅日志')"
    :message="profile ? t('确认清空「{name}」的所有订阅日志吗？累计拉取计数不会重置。', { name: profile.name }) : ''"
    :confirm-label="t('清空日志')"
    :loading="clearingLogs"
    @update:open="(val) => !val && (clearLogsOpen = false)"
    @confirm="confirmClearLogs"
  />
</template>

<style scoped>
.st-agg-stats-dialog {
  display: flex;
  flex-direction: column;
  gap: 12px;
  height: clamp(500px, 68dvh, 660px);
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}
.st-agg-stats-pane {
  flex: 1 1 0;
  min-width: 0;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding-right: 2px;
}
.st-agg-logs-pane {
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}
.st-agg-stats-kpis {
  display: grid;
  flex: none;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 9px;
}
.st-agg-stats-kpi {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  padding: 11px 13px;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}
.st-agg-stats-kpi::before {
  content: "";
  position: absolute;
  inset: 0;
  pointer-events: none;
  background: radial-gradient(125px 72px at 96% 4%, color-mix(in srgb, var(--st-ink-3) 8%, transparent), transparent 72%);
}
.st-agg-stats-kpi.is-green::before {
  background: radial-gradient(135px 78px at 96% 4%, color-mix(in srgb, var(--st-ok) 15%, transparent), transparent 72%);
}
.st-agg-stats-kpi.is-blue::before {
  background: radial-gradient(135px 78px at 96% 4%, color-mix(in srgb, var(--st-brand) 15%, transparent), transparent 72%);
}
.st-agg-stats-kpi.is-violet::before {
  background: radial-gradient(135px 78px at 96% 4%, color-mix(in srgb, var(--st-violet) 15%, transparent), transparent 72%);
}
.st-agg-stats-kpi.is-amber::before {
  background: radial-gradient(135px 78px at 96% 4%, color-mix(in srgb, var(--st-warn) 16%, transparent), transparent 72%);
}
.st-agg-stats-kpi > * {
  position: relative;
  z-index: 1;
}
.st-agg-kpi-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
.st-agg-kpi-icon,
.st-agg-panel-icon {
  width: 24px;
  height: 24px;
  border-radius: 7px;
}
.st-agg-live-dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--st-ok);
  box-shadow: 0 0 0 3px var(--st-ok-soft);
  flex: none;
  animation: st-agg-pulse 2s ease-in-out infinite;
}
@keyframes st-agg-pulse {
  0%, 100% { opacity: 1; }
  50% { opacity: 0.45; }
}
.st-agg-stats-kpi-label {
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 500;
}
.st-agg-stats-panel {
  padding: 13px 15px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}
.st-agg-stats-panel--flex {
  display: flex;
  flex-direction: column;
  height: 100%;
}
.st-agg-stats-panel-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 10px;
}
.st-agg-stats-link-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 9px 8px 12px;
  border: 1px solid var(--st-line);
  border-left: 3px solid color-mix(in srgb, var(--st-brand) 60%, transparent);
  border-radius: 9px;
  background: color-mix(in srgb, var(--st-bg-soft) 72%, var(--st-bg));
}
.st-agg-loading-box {
  display: flex;
  flex: 1 1 0;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 0;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 12.5px;
}
.st-agg-logs-empty {
  display: flex;
  flex: 1 1 0;
  align-items: center;
  justify-content: center;
  min-height: 0;
  padding: 20px 16px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}
.st-agg-short-list {
  display: flex;
  flex-direction: column;
}
.st-agg-short-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 0;
  border-bottom: 1px solid var(--st-line);
}
.st-agg-short-row:first-child {
  padding-top: 2px;
}
.st-agg-short-row:last-child {
  padding-bottom: 2px;
  border-bottom: 0;
}
/* 7-day vertical bar chart with explicit track height */
.st-agg-trend {
  position: relative;
  display: grid;
  flex: 1 1 auto;
  align-items: end;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 8px;
  padding-top: 8px;
}
.st-agg-trend-col {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 5px;
  min-width: 0;
}
.st-agg-trend-val {
  min-height: 14px;
  color: var(--st-ink-2);
  font-size: 10.5px;
  line-height: 1;
}
.st-agg-trend-col.is-peak .st-agg-trend-val {
  color: var(--st-brand-text);
  font-weight: 700;
}
.st-agg-trend-track {
  position: relative;
  width: 100%;
  max-width: 30px;
  height: 92px;
  border-radius: 7px;
  background:
    repeating-linear-gradient(
      to top,
      color-mix(in srgb, var(--st-line) 55%, transparent) 0 1px,
      transparent 1px 23px
    ),
    var(--st-bg-soft);
  overflow: hidden;
}
.st-agg-trend-bar {
  position: absolute;
  right: 0;
  bottom: 0;
  left: 0;
  border-radius: 7px 7px 4px 4px;
  background: linear-gradient(180deg, var(--st-brand), color-mix(in srgb, var(--st-violet) 82%, var(--st-brand)));
  opacity: 0.85;
  transition: height 240ms var(--st-ease), opacity 160ms var(--st-ease), filter 160ms var(--st-ease);
}
.st-agg-trend-col.is-peak .st-agg-trend-bar {
  opacity: 1;
  box-shadow: 0 -2px 10px color-mix(in srgb, var(--st-brand) 35%, transparent);
}
@media (hover: hover) and (pointer: fine) {
  .st-agg-trend-col:hover .st-agg-trend-bar {
    opacity: 1;
    filter: brightness(1.06);
  }
}
.st-agg-trend-date {
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1;
}
/* Horizontal proportion breakdown */
.st-dist-sections {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  justify-content: center;
  gap: 12px;
}
.st-dist-group {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.st-dist-heading {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 600;
}
.st-dist-divider {
  height: 1px;
  background: var(--st-line);
}
.st-dist-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.st-dist-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.st-dist-row-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 12px;
}
.st-dist-name {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  color: var(--st-ink);
  font-weight: 500;
}
.st-dist-dot {
  flex: none;
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--st-ink-3);
}
.st-dist-dot.is-brand { background: var(--st-brand); }
.st-dist-dot.is-ok { background: var(--st-ok); }
.st-dist-dot.is-violet { background: var(--st-violet); }
.st-dist-dot.is-cyan { background: var(--st-cyan); }
.st-dist-dot.is-warn { background: var(--st-warn); }
.st-dist-meta {
  flex: none;
  color: var(--st-ink-3);
  font-size: 11px;
}
.st-dist-track {
  height: 6px;
  border-radius: 999px;
  background: var(--st-bg-sink);
  overflow: hidden;
}
.st-dist-fill {
  height: 100%;
  border-radius: inherit;
  background: var(--st-ink-3);
  transition: width 260ms var(--st-ease);
}
.st-dist-fill.is-brand { background: var(--st-brand); }
.st-dist-fill.is-ok { background: var(--st-ok); }
.st-dist-fill.is-violet { background: var(--st-violet); }
.st-dist-fill.is-cyan { background: var(--st-cyan); }
.st-dist-fill.is-warn { background: var(--st-warn); }
.st-dist-empty {
  margin: 0;
  padding: 8px 10px;
  border: 1px dashed var(--st-line);
  border-radius: 8px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  text-align: center;
}
.st-agg-code-bar {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 11px;
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 85%, var(--st-bg));
  font-family: var(--st-font-body);
}
.st-agg-code-bar-title {
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 600;
}
.st-agg-code-bar-meta {
  color: var(--st-ink-3);
  font-size: 11px;
}
.st-agg-code-log {
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg-soft) 45%, var(--st-bg));
  box-shadow: var(--st-shadow-1);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.55;
  font-variant-numeric: tabular-nums;
}
.st-agg-code-head,
.st-agg-code-row {
  display: grid;
  grid-template-columns: 44px 144px 54px 112px 66px 136px 52px minmax(0, 1fr);
  align-items: start;
  min-width: 0;
}
.st-agg-code-head {
  flex: none;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-family: var(--st-font-body);
  font-size: 11px;
  font-weight: 600;
}
.st-agg-code-head > span {
  padding: 7px 8px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.st-agg-code-head > .st-agg-code-col-num {
  text-align: right;
  border-right: 1px solid var(--st-line);
}
.st-agg-code-head > .st-agg-code-col-nodes {
  text-align: right;
}
.st-agg-code-body {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
}
.st-agg-code-row {
  border-bottom: 1px solid color-mix(in srgb, var(--st-line) 55%, transparent);
  box-shadow: inset 3px 0 0 transparent;
}
.st-agg-code-row:last-child {
  border-bottom: 0;
}
.st-agg-code-row:hover {
  background: color-mix(in srgb, var(--st-brand-soft) 45%, transparent);
}
.st-agg-code-row.is-success {
  box-shadow: inset 3px 0 0 color-mix(in srgb, var(--st-ok) 65%, transparent);
}
.st-agg-code-row.is-error {
  box-shadow: inset 3px 0 0 var(--st-danger);
  background: color-mix(in srgb, var(--st-danger-soft) 50%, transparent);
}
.st-agg-code-row.is-warn {
  box-shadow: inset 3px 0 0 var(--st-warn);
  background: color-mix(in srgb, var(--st-warn-soft) 42%, transparent);
}
.st-agg-code-gutter {
  align-self: stretch;
  padding: 6px 8px;
  border-right: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  text-align: right;
  user-select: none;
  -webkit-user-select: none;
}
.st-agg-code-cell {
  min-width: 0;
  padding: 6px 8px;
  color: var(--st-ink);
}
.st-agg-code-col-time {
  white-space: nowrap;
}
.st-agg-code-col-via {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.st-agg-code-via-wrap {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px;
  min-width: 0;
}
.st-agg-code-col-ip {
  display: flex;
  flex-direction: column;
  gap: 1px;
  word-break: break-all;
}
.st-agg-code-ip {
  color: var(--st-ink);
}
.st-agg-code-geo {
  font-family: var(--st-font-body);
  font-size: 10.5px;
  color: var(--st-ink-3);
  word-break: break-word;
}
.st-agg-code-col-nodes {
  text-align: right;
  white-space: nowrap;
}
.st-agg-code-col-detail {
  display: flex;
  flex-direction: column;
  gap: 2px;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  word-break: break-word;
}
.st-agg-code-line,
.st-agg-code-rule {
  min-width: 0;
  overflow-wrap: anywhere;
  word-break: break-word;
}
.st-code-status {
  display: inline-flex;
  align-items: center;
  padding: 0 5px;
  border-radius: 4px;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
}
.st-code-status.is-success {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-code-status.is-warn {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-code-status.is-error {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-code-status.is-info {
  background: var(--st-info-soft);
  color: var(--st-info);
}
.st-code-fmt {
  display: inline-flex;
  align-items: center;
  padding: 0 5px;
  border: 1px solid var(--st-line);
  border-radius: 4px;
  background: var(--st-bg-soft);
  color: var(--st-teal);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.5;
}
.st-agg-code-cards {
  display: none;
}
@media (max-width: 1023px) {
  .st-agg-code-head,
  .st-agg-code-row {
    grid-template-columns: 38px 132px 48px 96px 58px 116px 46px minmax(0, 1fr);
  }
}
@media (max-width: 639px) {
  .st-agg-stats-dialog {
    height: min(74dvh, 580px);
  }
  .st-agg-code-head,
  .st-agg-code-body {
    display: none;
  }
  .st-agg-code-cards {
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    gap: 0;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    padding: 0;
  }
  .st-agg-code-card {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 10px 12px;
    border: 0;
    border-bottom: 1px solid var(--st-line);
    border-radius: 0;
    box-shadow: inset 3px 0 0 transparent;
    background: transparent;
  }
  .st-agg-code-card.is-success {
    box-shadow: inset 3px 0 0 color-mix(in srgb, var(--st-ok) 65%, transparent);
  }
  .st-agg-code-card:last-child {
    border-bottom: 0;
  }
  .st-agg-code-card.is-error {
    box-shadow: inset 3px 0 0 var(--st-danger);
    background: color-mix(in srgb, var(--st-danger-soft) 45%, var(--st-bg));
  }
  .st-agg-code-card.is-warn {
    box-shadow: inset 3px 0 0 var(--st-warn);
    background: color-mix(in srgb, var(--st-warn-soft) 38%, var(--st-bg));
  }
  .st-agg-code-card-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .st-agg-code-card-num {
    color: var(--st-ink-3);
    user-select: none;
  }
  .st-agg-code-card-nodes {
    margin-left: auto;
  }
  .st-agg-code-card-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .st-agg-code-card-line {
    min-width: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .st-agg-code-card-ua {
    color: var(--st-ink-2);
  }
}
@media (max-width: 767px) {
  .st-agg-stats-kpis {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
}
@media (prefers-reduced-motion: reduce) {
  .st-agg-live-dot {
    animation: none;
  }
  .st-agg-trend-bar {
    transition: none;
  }
}
@media (max-width: 639px) {
  .st-agg-stats-link-row {
    flex-direction: column;
    align-items: stretch;
  }
}
</style>
