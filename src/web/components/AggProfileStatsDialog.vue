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
  KeyRound,
  Layers,
  Link2,
  MapPin,
  Radio,
  RefreshCw,
  RotateCcw,
  Search,
  Smartphone,
  Trash2,
  TrendingUp,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import { splitAggSubscriptionUrl } from "../utils/aggUrl";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import { httpStatusTone } from "./ui/logCodeHighlight";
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
  updated: [profile: AggProfileView];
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
    label: t("statistics.overview"),
  },
  {
    value: "logs",
    label: t("statistics.accessLogsCount", { count: logsData.value.total }),
  },
]);

const viaOptions = computed(() => [
  { value: "", label: t("statistics.allChannels") },
  { value: "direct", label: t("statistics.direct") },
  { value: "convert", label: t("admin.ruleConvert") },
  ...(hasLegacyShortLinks.value ? [{ value: "short_link", label: t("statistics.legacyShortLinks") }] : []),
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
const directUrlParts = computed(() => splitAggSubscriptionUrl(directFullUrl.value));

const currentToken = computed(() => {
  const direct = stats.value?.directLink ?? "";
  if (direct.startsWith("/agg/")) {
    return direct.slice("/agg/".length);
  }
  return props.profile?.token ?? "";
});

function percentOf(count: number, total: number): number {
  if (total <= 0) return 0;
  return Math.min(100, Math.round((count / total) * 100));
}

function viaLabel(via: string): string {
  switch (via) {
    case "short_link":
      return t("statistics.legacyShortLinks");
    case "convert":
      return t("admin.ruleConvert");
    default:
      return t("statistics.direct");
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
      return "is-brand";
    case "convert":
      return "is-ok";
    default:
      return "is-violet";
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
  if (!link.enabled) return { label: t("common.disabled"), className: "" };
  if (link.expiresAt <= Date.now()) return { label: t("admin.expired"), className: "st-pill--warn" };
  return { label: t("admin.active"), className: "st-pill--ok" };
}

function shortLinkTypeLabel(link: ShortLinkRecord): string {
  return link.targetPath.startsWith("/agg/") ? t("statistics.directAggregate") : t("admin.ruleConvert");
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
    statsError.value = err instanceof Error ? err.message : t("statistics.failedLoadSubscriptionStats");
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
    logsError.value = err instanceof Error ? err.message : t("statistics.failedLoadAccessLogs");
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
    emit("notify", t("common.copyFailed"), "err");
  }
}

async function toggleDirectEnabled(enabled: boolean) {
  const id = props.profile?.id;
  if (id == null || togglingDirect.value) return;
  togglingDirect.value = true;
  try {
    await api.updateAggProfile(id, { enabled });
    const name = props.profile?.name ?? "";
    emit("notify", enabled ? t("admin.enabledGroupName", { name }) : t("admin.disabledGroupName", { name }), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("admin.failedUpdateGroupStatusReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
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
    const updated = await api.resetAggProfileToken(profile.id);
    resetTokenOpen.value = false;
    emit("updated", updated);
    emit("notify", t("admin.idReset"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("statistics.failedResetLinkReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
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
    emit("notify", enabled ? t("statistics.shortLinkEnabled") : t("statistics.shortLinkDisabled"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("statistics.failedUpdateShortLinkStatusReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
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
    emit("notify", t("statistics.deletedShortLinkDCode", { code: target.code }), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("statistics.failedDeleteShortLinkReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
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
    emit("notify", t("statistics.allShortLinksRevoked"), "ok");
    await loadStats();
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("statistics.failedRevokeShortLinksReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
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
    emit("notify", t("statistics.accessLogsCleared"), "ok");
    await Promise.all([loadStats(), loadLogs()]);
  } catch (err) {
    emit(
      "notify",
      t("statistics.failedClearAccessLogsReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    clearingLogs.value = false;
  }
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
  emit("notify", t("statistics.exportedCurrentPageLogs"), "ok");
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="profile ? t('statistics.statsLogsName', { name: profile.name }) : t('statistics.statsLogs')"
    :description="t('statistics.reviewAnonymousLinkStatusFetchTrends')"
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
            <span class="st-agg-stats-kpi-label">{{ t("statistics.linkStatus") }}</span>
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
            {{ directEnabled ? t("admin.enabling") : t("common.disabled") }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ profile.ruleConfigUrl ? t("statistics.defaultRuleEnabled") : t("statistics.directAggregateOutput") }}
          </span>
        </div>
        <div class="st-agg-stats-kpi is-blue">
          <div class="st-agg-kpi-head">
            <span class="st-agg-stats-kpi-label">{{ t("admin.totalFetches") }}</span>
            <span class="st-head-icon st-head-icon--blue st-agg-kpi-icon" aria-hidden="true">
              <TrendingUp class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="mono text-[1.25rem] font-bold leading-tight text-ink">
            {{ stats?.totalAccessCount ?? profile.accessCount }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ t("statistics.recentTotals", { day: stats?.access24h ?? 0, week: stats?.access7d ?? 0 }) }}
          </span>
        </div>
        <div class="st-agg-stats-kpi is-violet">
          <div class="st-agg-kpi-head">
            <span class="st-agg-stats-kpi-label">{{ t("statistics.uniqueIps") }}</span>
            <span class="st-head-icon st-head-icon--violet st-agg-kpi-icon" aria-hidden="true">
              <Globe class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="mono text-[1.25rem] font-bold leading-tight text-ink">
            {{ stats?.uniqueIps7d ?? 0 }}
          </strong>
          <span class="text-[11px] text-ink-3">
            {{ t("statistics.totalTotal", { total: stats?.uniqueIpsTotal ?? 0 }) }}
          </span>
        </div>
        <div class="st-agg-stats-kpi is-amber">
          <div class="st-agg-kpi-head">
            <span class="st-agg-stats-kpi-label">{{ t("statistics.lastFetched") }}</span>
            <span class="st-head-icon st-head-icon--amber st-agg-kpi-icon" aria-hidden="true">
              <Clock class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="mono text-[13px] font-semibold leading-snug text-ink">
            {{ (stats?.lastAccessAt ?? profile.lastAccessAt) ? formatFullTime(stats?.lastAccessAt ?? profile.lastAccessAt!) : t("statistics.neverFetched") }}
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
          {{ t("admin.refreshData") }}
        </UiButton>
      </div>

      <!-- Tab 1: Issued Links & Breakdown -->
      <div v-if="activeTab === 'links'" class="st-agg-stats-pane space-y-3">
        <p v-if="statsError" class="rounded-field bg-danger-soft px-3 py-2 text-xs text-danger">{{ statsError }}</p>
        <div v-else-if="stats === null && statsLoading" class="st-agg-loading-box">
          <RefreshCw class="h-4 w-4 animate-spin text-ink-3" />
          <span>{{ t("statistics.loadingStats") }}</span>
        </div>

        <!-- Anonymous subscription link with reset/toggle controls -->
        <section class="st-agg-stats-panel">
          <div class="st-agg-stats-panel-head">
            <div class="flex flex-wrap items-center gap-2">
              <span class="st-head-icon st-head-icon--blue st-agg-panel-icon" aria-hidden="true">
                <Link2 class="h-3.5 w-3.5" />
              </span>
              <span class="text-xs font-semibold text-ink">{{ t("statistics.anonymousSubscriptionLink") }}</span>
              <el-tag
                class="st-pill st-pill--dot st-pill--compact"
                :class="directEnabled ? 'st-pill--ok' : ''"
              >
                {{ directEnabled ? t("admin.active") : t("common.disabled") }}
              </el-tag>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <UiSwitch
                :model-value="directEnabled"
                :disabled="togglingDirect"
                :label="directEnabled ? t('admin.disableGroup') : t('admin.enableGroup')"
                @update:model-value="(val) => toggleDirectEnabled(Boolean(val))"
              />
              <UiButton
                variant="danger-quiet"
                size="sm"
                @click="resetTokenOpen = true"
              >
                <RotateCcw class="h-3.5 w-3.5" />
                {{ t("statistics.resetRevoke") }}
              </UiButton>
            </div>
          </div>
          <div class="st-agg-endpoint-box">
            <div v-if="hasPublicBase" class="st-agg-endpoint-url">
              <code v-if="directUrlParts" class="mono st-agg-endpoint-code"><span v-if="directUrlParts.origin" class="st-agg-url-origin">{{ directUrlParts.origin }}</span><span class="st-agg-url-prefix">{{ directUrlParts.prefix }}</span><span class="st-agg-url-token">{{ directUrlParts.token }}</span><span v-if="directUrlParts.query" class="st-agg-url-query">{{ directUrlParts.query }}</span></code>
              <code v-else class="mono st-agg-endpoint-code">{{ directFullUrl }}</code>
              <UiButton
                variant="soft"
                size="sm"
                class="st-agg-endpoint-copy shrink-0"
                @click="copyText(directFullUrl, 'stats:direct', t('common.subscriptionUrlCopied'))"
              >
                <Check v-if="isCopied('stats:direct')" class="h-3.5 w-3.5 text-ok" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied("stats:direct") ? t("common.copied") : t("common.copyLink") }}
              </UiButton>
            </div>
            <div v-else class="st-agg-endpoint-empty">
              <span class="text-xs text-ink-2">{{ t("statistics.configurePublicBaseUrlCopyFull") }}</span>
              <UiButton
                variant="quiet"
                size="sm"
                @click="emit('update:open', false); emit('openPublicSettings', 'base-url')"
              >
                {{ t("admin.configure") }}
              </UiButton>
            </div>
            <div v-if="currentToken" class="st-agg-endpoint-id">
              <div class="st-agg-endpoint-id-meta">
                <span class="st-agg-stats-token-label">
                  <KeyRound class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  {{ t("admin.subscriptionId") }}
                </span>
                <code class="mono st-agg-token-pill">{{ currentToken }}</code>
              </div>
              <UiButton
                variant="quiet"
                size="sm"
                class="st-agg-endpoint-id-copy shrink-0"
                @click="copyText(currentToken, 'stats:token', t('admin.subscriptionIdCopied'))"
              >
                <Check v-if="isCopied('stats:token')" class="h-3.5 w-3.5 text-ok" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied("stats:token") ? t("common.copied") : t("admin.copyId") }}
              </UiButton>
            </div>
          </div>
        </section>

        <!-- Legacy short links (only shown when historical records exist) -->
        <section v-if="stats && stats.shortLinks.length > 0" class="st-agg-stats-panel">
          <div class="st-agg-stats-panel-head">
            <span class="inline-flex items-center gap-2 text-xs font-semibold text-ink">
              <span class="st-head-icon st-head-icon--amber st-agg-panel-icon" aria-hidden="true">
                <Link2 class="h-3.5 w-3.5" />
              </span>
              {{ t("statistics.legacyShortLinksActiveTotal", { active: stats.activeShortLinkCount, total: stats.totalShortLinkCount }) }}
            </span>
            <UiButton
              variant="danger-quiet"
              size="sm"
              @click="clearShortLinksOpen = true"
            >
              <Trash2 class="h-3.5 w-3.5" />
              {{ t("statistics.revokeAllShortLinks") }}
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
                    t("statistics.countFetchesLastLastExpiresExp", {
                      count: link.accessCount,
                      last: link.lastAccessedAt ? formatFullTime(link.lastAccessedAt) : t("admin.notAccessedYet"),
                      exp: formatFullTime(link.expiresAt),
                    })
                  }}
                </p>
              </div>
              <div class="flex shrink-0 flex-wrap items-center gap-1.5">
                <UiSwitch
                  :model-value="link.enabled"
                  :disabled="togglingLinkIds.has(link.id)"
                  :label="link.enabled ? t('admin.disableShortLink') : t('admin.enableShortLink')"
                  @update:model-value="(val) => toggleShortLink(link, Boolean(val))"
                />
                <UiButton
                  v-if="hasPublicBase"
                  variant="ghost"
                  size="sm"
                  @click="copyText(shortLinkFullUrl(link), `stats:sl:${link.id}`, t('admin.shortLinkUrlCopied'))"
                >
                  <Check v-if="isCopied(`stats:sl:${link.id}`)" class="h-3.5 w-3.5 text-ok" />
                  <Copy v-else class="h-3.5 w-3.5" />
                  {{ isCopied(`stats:sl:${link.id}`) ? t("common.copied") : t("common.copy") }}
                </UiButton>
                <UiButton
                  variant="danger-quiet"
                  size="sm"
                  @click="pendingDeleteLink = link"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                  {{ t("statistics.revokeShortLink") }}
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
                {{ t("statistics.weeklyTrend") }}
              </span>
              <span class="mono text-[11px] text-ink-3">{{ t("statistics.count7d", { count: stats.access7d }) }}</span>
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
                {{ t("statistics.formatChannelBreakdown") }}
              </span>
            </div>
            <div class="st-dist-sections">
              <div class="st-dist-group">
                <p class="st-dist-heading">{{ t("statistics.channel") }}</p>
                <div v-if="stats.byVia.length > 0" class="st-dist-list">
                  <div v-for="item in stats.byVia" :key="item.name" class="st-dist-row">
                    <div class="st-dist-row-head">
                      <span class="st-dist-name">
                        <span class="st-dist-dot" :class="viaColorClass(item.name)" aria-hidden="true" />
                        <span>{{ viaLabel(item.name) }}</span>
                      </span>
                      <span class="mono st-dist-meta">
                        {{ t("admin.times", { count: item.count }) }} · {{ percentOf(item.count, viaTotal) }}%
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
                <p v-else class="st-dist-empty">{{ t("statistics.noRecords") }}</p>
              </div>

              <div class="st-dist-divider" />

              <div class="st-dist-group">
                <p class="st-dist-heading">{{ t("statistics.format") }}</p>
                <div v-if="stats.byFormat.length > 0" class="st-dist-list">
                  <div v-for="(item, idx) in stats.byFormat" :key="item.name" class="st-dist-row">
                    <div class="st-dist-row-head">
                      <span class="st-dist-name">
                        <span class="st-dist-dot" :class="formatColorClass(item.name, idx)" aria-hidden="true" />
                        <span class="mono">{{ formatDisplayName(item.name) }}</span>
                      </span>
                      <span class="mono st-dist-meta">
                        {{ t("admin.times", { count: item.count }) }} · {{ percentOf(item.count, formatTotal) }}%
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
                <p v-else class="st-dist-empty">{{ t("statistics.noRecords") }}</p>
              </div>
            </div>
          </div>
        </section>
      </div>

      <!-- Tab 2: Access Logs -->
      <div v-else class="st-agg-logs-pane">
        <div v-if="currentToken" class="st-agg-logs-token-bar">
          <div class="st-agg-logs-token-meta">
            <span class="st-agg-stats-token-label">
              <KeyRound class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              {{ t("admin.subscriptionId") }}
            </span>
            <code class="mono st-agg-token-pill">{{ currentToken }}</code>
          </div>
          <div class="st-agg-logs-token-actions">
            <UiButton
              variant="quiet"
              size="sm"
              @click="copyText(currentToken, 'logs:token', t('admin.subscriptionIdCopied'))"
            >
              <Check v-if="isCopied('logs:token')" class="h-3.5 w-3.5 text-ok" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ isCopied("logs:token") ? t("common.copied") : t("admin.copyId") }}
            </UiButton>
            <UiButton
              variant="danger-quiet"
              size="sm"
              @click="resetTokenOpen = true"
            >
              <RotateCcw class="h-3.5 w-3.5" />
              {{ t("admin.resetId") }}
            </UiButton>
          </div>
        </div>
        <div class="st-agg-logs-toolbar">
          <form class="st-agg-logs-search" @submit.prevent="applyLogSearch">
            <el-input
              v-model="logsSearch"
              clearable
              :placeholder="t('statistics.searchIpClientRule')"
              :aria-label="t('statistics.searchAccessLogs')"
              @clear="applyLogSearch"
            >
              <template #prefix>
                <Search class="h-3.5 w-3.5 text-ink-3" />
              </template>
            </el-input>
          </form>
          <div class="st-agg-logs-controls">
            <div class="st-agg-logs-via">
              <UiSelect v-model="logsVia" :options="viaOptions" :aria-label="t('statistics.filterChannel')" />
            </div>
            <div class="st-agg-logs-actions">
              <UiButton
                variant="quiet"
                size="sm"
                :disabled="logsData.items.length === 0"
                :title="t('statistics.exportCurrentPageAccessLogsJson')"
                @click="exportLogs"
              >
                <Download class="h-3.5 w-3.5" />
                {{ t("statistics.exportPage") }}
              </UiButton>
              <UiButton
                variant="danger-quiet"
                size="sm"
                :disabled="logsData.total === 0 || clearingLogs"
                @click="clearLogsOpen = true"
              >
                <Trash2 class="h-3.5 w-3.5" />
                {{ t("admin.clearLogs") }}
              </UiButton>
            </div>
          </div>
        </div>

        <p v-if="logsError" class="flex-none rounded-field bg-danger-soft px-3 py-2 text-xs text-danger">{{ logsError }}</p>

        <div v-else-if="logsLoading && logsData.items.length === 0" class="st-agg-loading-box">
          <RefreshCw class="h-4 w-4 animate-spin text-ink-3" />
          <span>{{ t("statistics.loadingLogs") }}</span>
        </div>

        <div v-else-if="!logsLoading && logsData.items.length === 0" class="st-agg-logs-empty">
          <EmptyState
            :icon="Search"
            :title="t('statistics.noAccessLogsYet')"
            :description="t('statistics.clientFetchesViaAnonymousLinkRule')"
          />
        </div>

        <template v-else>
          <div class="st-ledger" role="region" :aria-label="t('statistics.subscriptionLogs')">
            <div class="st-ledger-bar">
              <span class="st-ledger-bar-title">{{ t("statistics.subscriptionLogs") }}</span>
              <span class="mono st-ledger-bar-meta">
                {{ t("statistics.totalTotalShowingShown", { total: logsData.total, shown: logsData.items.length }) }}
              </span>
            </div>

            <ul class="st-ledger-list">
              <li
                v-for="row in logsData.items"
                :key="row.id"
                class="st-ledger-row"
                :class="'is-' + httpStatusTone(row.status)"
              >
                <div class="st-ledger-status-col">
                  <span class="st-ledger-status mono" :class="'is-' + httpStatusTone(row.status)">
                    {{ formatStatusLabel(row.status) }}
                  </span>
                </div>

                <div class="st-ledger-main">
                  <div class="st-ledger-primary">
                    <span class="st-ledger-ip mono">{{ row.clientIp || "—" }}</span>
                    <span v-if="ipGeoText(row.clientIp)" class="st-ledger-geo-pill">
                      <MapPin class="h-3 w-3 shrink-0" aria-hidden="true" />
                      <span>{{ ipGeoText(row.clientIp) }}</span>
                    </span>
                    <div class="st-ledger-tags">
                      <span class="st-ledger-via" :class="viaPillClass(row.via)">
                        {{ viaLabel(row.via) }}
                      </span>
                      <span class="st-ledger-fmt mono" :class="formatColorClass(row.format || 'auto', 0)">
                        {{ (row.format || "auto").toUpperCase() }}
                      </span>
                      <span v-if="row.shortCode" class="st-ledger-short mono">/d/{{ row.shortCode }}</span>
                    </div>
                  </div>
                  <div class="st-ledger-sub">
                    <span class="st-ledger-device" :title="row.userAgent || undefined">
                      <Smartphone class="h-3 w-3 shrink-0" aria-hidden="true" />
                      <span>{{ row.userAgent || t("statistics.unknownClient") }}</span>
                    </span>
                    <span v-if="row.ruleUrl" class="st-ledger-rule-pill" :title="row.ruleUrl">
                      <Link2 class="h-3 w-3 shrink-0" aria-hidden="true" />
                      <span class="mono">{{ row.ruleUrl }}</span>
                    </span>
                  </div>
                </div>

                <div class="st-ledger-side">
                  <span class="st-ledger-nodes mono">{{ t("common.countNodes", { count: row.nodeCount }) }}</span>
                  <span class="st-ledger-time" :title="formatFullTime(row.ts)">{{ formatTime(row.ts) }}</span>
                </div>
              </li>
            </ul>
          </div>

          <div class="flex-none pt-0.5">
            <UiPagination
              v-model:page="logsPage"
              v-model:page-size="logsPageSize"
              :total="logsData.total"
              :unit="t('admin.records')"
            />
          </div>
        </template>
      </div>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("common.close") }}</UiButton>
    </template>
  </UiDialog>

  <ConfirmDialog
    :open="pendingDeleteLink !== null"
    :title="t('statistics.revokeShortLink')"
    :message="pendingDeleteLink ? t('statistics.revokeShortLinkDCodeStops', { code: pendingDeleteLink.code }) : ''"
    :confirm-label="t('statistics.revokeShortLink')"
    :loading="deletingLink"
    @update:open="(val) => !val && (pendingDeleteLink = null)"
    @confirm="confirmDeleteShortLink"
  />

  <ConfirmDialog
    :open="clearShortLinksOpen"
    :title="t('statistics.revokeAllShortLinks')"
    :message="profile ? t('statistics.revokeAllCountShortLinkName', { name: profile.name, count: stats?.totalShortLinkCount ?? 0 }) : ''"
    :confirm-label="t('statistics.revokeAllShortLinks')"
    :loading="clearingShortLinks"
    @update:open="(val) => !val && (clearShortLinksOpen = false)"
    @confirm="confirmClearShortLinks"
  />

  <ConfirmDialog
    :open="resetTokenOpen"
    :title="t('statistics.resetInvalidateOldLinks')"
    :message="profile ? t('statistics.resetAnonymousWarning', { name: profile.name }) : ''"
    :confirm-label="t('common.confirmReset')"
    :loading="resettingToken"
    @update:open="(val) => !val && (resetTokenOpen = false)"
    @confirm="confirmResetToken"
  />

  <ConfirmDialog
    :open="clearLogsOpen"
    :title="t('statistics.clearAccessLogs')"
    :message="profile ? t('statistics.clearAllAccessLogsNameTotal', { name: profile.name }) : ''"
    :confirm-label="t('admin.clearLogs')"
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
  height: auto;
  min-width: 0;
  min-height: 0;
  overflow: visible;
}
.st-agg-stats-pane {
  flex: none;
  min-width: 0;
  min-height: 0;
  overflow: visible;
}
.st-agg-logs-pane {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
  overflow: visible;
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
.st-agg-endpoint-box {
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}
.st-agg-endpoint-url {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 11px 10px 14px;
  box-shadow: inset 3px 0 0 color-mix(in srgb, var(--st-brand) 74%, transparent);
}
.st-agg-endpoint-code {
  min-width: 0;
  flex: 1 1 auto;
  overflow-wrap: anywhere;
  color: var(--st-ink);
  font-size: 12px;
  line-height: 1.55;
  user-select: all;
}
.st-agg-url-origin {
  color: var(--st-ink-3);
}
.st-agg-url-prefix {
  color: var(--st-ink-2);
}
.st-agg-url-token {
  color: var(--st-brand-text);
  font-weight: 700;
}
.st-agg-url-query {
  color: var(--st-ink-2);
}
.st-agg-endpoint-empty {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 10px 12px 10px 14px;
  box-shadow: inset 3px 0 0 color-mix(in srgb, var(--st-warn) 65%, transparent);
}
.st-agg-endpoint-id {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
  padding: 8px 11px 8px 14px;
  border-top: 1px dashed var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 78%, var(--st-bg));
}
.st-agg-endpoint-id-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
  flex: 1 1 auto;
}
.st-agg-token-pill {
  display: inline-block;
  min-width: 0;
  max-width: 100%;
  padding: 2px 8px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.45;
  word-break: break-all;
  user-select: all;
}
.st-agg-stats-token-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex: none;
  font-size: 11px;
  font-weight: 600;
  color: var(--st-ink-2);
}
.st-agg-logs-token-bar {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
  padding: 8px 12px;
  border: 1px solid var(--st-line);
  border-left: 3px solid color-mix(in srgb, var(--st-violet) 68%, transparent);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg-soft) 78%, var(--st-bg));
}
.st-agg-logs-token-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
  flex: 1 1 auto;
}
.st-agg-logs-token-actions {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  flex: none;
}
.st-agg-logs-token-actions :deep(.el-button + .el-button) {
  margin-left: 0;
}
.st-agg-loading-box {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 120px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 12.5px;
}
.st-agg-logs-empty {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: center;
  min-height: 140px;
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
.st-ledger {
  display: flex;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}
.st-ledger-bar {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 13px;
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 88%, var(--st-bg));
}
.st-ledger-bar-title {
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 600;
}
.st-ledger-bar-meta {
  color: var(--st-ink-3);
  font-size: 11px;
}
.st-ledger-list {
  display: flex;
  flex-direction: column;
  max-height: min(46dvh, 400px);
  margin: 0;
  padding: 0;
  list-style: none;
  overflow-y: auto;
  overflow-x: hidden;
}
.st-ledger-row {
  display: grid;
  grid-template-columns: 54px minmax(0, 1fr) auto;
  align-items: center;
  gap: 12px;
  padding: 11px 14px;
  border-bottom: 1px solid color-mix(in srgb, var(--st-line) 72%, transparent);
  box-shadow: inset 3px 0 0 transparent;
  transition: background-color var(--st-t-fast) var(--st-ease);
}
.st-ledger-row:last-child {
  border-bottom: 0;
}
.st-ledger-row.is-success {
  box-shadow: inset 3px 0 0 color-mix(in srgb, var(--st-ok) 68%, transparent);
}
.st-ledger-row.is-warn {
  box-shadow: inset 3px 0 0 var(--st-warn);
  background: color-mix(in srgb, var(--st-warn-soft) 24%, transparent);
}
.st-ledger-row.is-error {
  box-shadow: inset 3px 0 0 var(--st-danger);
  background: color-mix(in srgb, var(--st-danger-soft) 28%, transparent);
}
@media (hover: hover) and (pointer: fine) {
  .st-ledger-row:hover {
    background: color-mix(in srgb, var(--st-bg-soft) 72%, var(--st-bg));
  }
}
.st-ledger-status-col {
  display: flex;
  align-items: center;
  justify-content: center;
}
.st-ledger-status {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 44px;
  height: 26px;
  padding: 0 7px;
  border-radius: 8px;
  font-size: 11.5px;
  font-weight: 700;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
}
.st-ledger-status.is-success {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-ledger-status.is-warn {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-ledger-status.is-error {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-ledger-status.is-info {
  background: var(--st-info-soft);
  color: var(--st-info);
}
.st-ledger-main {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}
.st-ledger-primary {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
}
.st-ledger-ip {
  color: var(--st-ink);
  font-size: 13.5px;
  font-weight: 700;
  line-height: 1.3;
  letter-spacing: -0.01em;
  word-break: break-all;
}
.st-ledger-geo-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  max-width: 100%;
  min-height: 22px;
  padding: 2px 8px;
  border: 1px solid color-mix(in srgb, var(--st-teal) 28%, transparent);
  border-radius: 11px;
  background: var(--st-teal-soft);
  color: var(--st-teal);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.3;
  white-space: nowrap;
}
.st-ledger-geo-pill svg {
  flex: none;
}
.st-ledger-geo-pill span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}
.st-ledger-tags {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px;
}
.st-ledger-via {
  display: inline-flex;
  align-items: center;
  max-width: 100%;
  min-height: 20px;
  padding: 2px 7px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.25;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
}
.st-ledger-via.is-brand {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-ledger-via.is-ok {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-ledger-via.is-violet {
  background: var(--st-violet-soft);
  color: var(--st-violet);
}
.st-ledger-fmt {
  display: inline-flex;
  align-items: center;
  max-width: 100%;
  min-height: 20px;
  padding: 2px 6px;
  border: 1px solid var(--st-line);
  border-radius: 5px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 10px;
  font-weight: 700;
  line-height: 1.25;
}
.st-ledger-fmt.is-brand {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-ledger-fmt.is-violet {
  border-color: color-mix(in srgb, var(--st-violet) 28%, transparent);
  background: var(--st-violet-soft);
  color: var(--st-violet);
}
.st-ledger-fmt.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 28%, transparent);
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-ledger-fmt.is-cyan {
  border-color: color-mix(in srgb, var(--st-cyan) 28%, transparent);
  background: var(--st-cyan-soft);
  color: var(--st-cyan);
}
.st-ledger-fmt.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 28%, transparent);
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-ledger-short {
  display: inline-flex;
  align-items: center;
  max-width: 100%;
  min-height: 20px;
  padding: 2px 6px;
  border-radius: 5px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.25;
}
.st-ledger-sub {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 5px 7px;
  min-width: 0;
  font-size: 11px;
  color: var(--st-ink-3);
}
.st-ledger-device,
.st-ledger-rule-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
  max-width: 100%;
  min-height: 21px;
  padding: 2px 7px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  line-height: 1.3;
}
.st-ledger-device svg,
.st-ledger-rule-pill svg {
  flex: none;
}
.st-ledger-device span,
.st-ledger-rule-pill span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-ledger-rule-pill {
  max-width: 280px;
  border-color: color-mix(in srgb, var(--st-brand) 20%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand-soft) 45%, var(--st-bg));
  color: var(--st-brand-text);
}
.st-ledger-side {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 4px;
  flex: none;
}
.st-ledger-nodes {
  display: inline-flex;
  align-items: center;
  max-width: 100%;
  min-height: 22px;
  padding: 2px 8px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.25;
  white-space: nowrap;
}
.st-ledger-time {
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}
.st-agg-logs-toolbar {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-agg-logs-search {
  min-width: 180px;
  flex: 1 1 200px;
}
.st-agg-logs-controls {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.st-agg-logs-via {
  width: 132px;
  flex: none;
}
.st-agg-logs-actions {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
@media (max-width: 639px) {
  .st-agg-stats-kpi {
    padding: 9px 10px;
  }
  .st-agg-logs-search {
    flex: 1 1 100%;
    min-width: 0;
  }
  .st-agg-logs-controls {
    width: 100%;
    justify-content: space-between;
  }
  .st-agg-logs-via {
    flex: 1 1 120px;
    width: auto;
    min-width: 0;
  }
  .st-agg-logs-actions {
    flex: none;
  }
  .st-agg-logs-actions :deep(.el-button) {
    min-height: 36px;
  }
  .st-ledger-list {
    max-height: none;
    overflow: visible;
  }
  .st-ledger-row {
    grid-template-columns: auto minmax(0, 1fr);
    align-items: center;
    gap: 8px 10px;
    padding: 11px 12px 11px 14px;
  }
  .st-ledger-status-col {
    grid-column: 1;
    grid-row: 1;
    justify-content: flex-start;
  }
  .st-ledger-side {
    grid-column: 2;
    grid-row: 1;
    justify-self: end;
    flex-direction: row;
    align-items: center;
    gap: 6px;
  }
  .st-ledger-main {
    grid-column: 1 / -1;
    grid-row: 2;
  }
  .st-ledger-geo-pill {
    white-space: normal;
    overflow-wrap: anywhere;
    max-width: 100%;
  }
  .st-ledger-device {
    height: auto;
    min-height: 22px;
    padding: 2px 7px;
  }
  .st-ledger-device span,
  .st-ledger-rule-pill span {
    white-space: normal;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .st-ledger-rule-pill {
    max-width: 100%;
  }
  .st-agg-endpoint-url {
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
    padding: 10px 11px 10px 13px;
  }
  .st-agg-endpoint-code {
    flex: none;
    width: 100%;
  }
  .st-agg-endpoint-copy {
    width: 100%;
    min-height: 36px;
  }
  .st-agg-endpoint-id {
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
    padding: 9px 11px 9px 13px;
  }
  .st-agg-endpoint-id-meta {
    flex: none;
    width: 100%;
  }
  .st-agg-endpoint-id-copy {
    align-self: flex-end;
    min-height: 34px;
  }
  .st-agg-logs-token-bar {
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
    padding: 9px 11px 9px 13px;
  }
  .st-agg-logs-token-meta {
    flex: none;
    width: 100%;
  }
  .st-agg-logs-token-actions {
    width: 100%;
    justify-content: flex-end;
  }
  .st-agg-logs-token-actions :deep(.el-button) {
    min-height: 34px;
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
</style>
