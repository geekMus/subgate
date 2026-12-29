<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggSourceRefreshLogItem, AggSourceView } from "@shared/types";
import {
  Activity,
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  Clock,
  Copy,
  FileText,
  RefreshCw,
  Timer,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import CodeViewer from "./ui/CodeViewer.vue";
import EmptyState from "./ui/EmptyState.vue";
import { httpStatusTone, tokenizeLogLine } from "./ui/logCodeHighlight";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{
  open: boolean;
  source: AggSourceView | null;
}>();

const emit = defineEmits<{
  "update:open": [open: boolean];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const PAGE_SIZE = 30;
const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();

const items = ref<AggSourceRefreshLogItem[]>([]);
const total = ref(0);
const failedTotal = ref(0);
const hasMore = ref(false);
const failedOnly = ref(false);
const loading = ref(false);
const loadingMore = ref(false);
const loadError = ref("");
const expandedIds = ref<number[]>([]);

let reqSeq = 0;

const dialogTitle = computed(() =>
  props.source ? t("抓取日志 · {name}", { name: props.source.name }) : t("抓取日志"),
);

const successRate = computed<number | null>(() => {
  if (total.value <= 0) return null;
  const okCount = Math.max(0, total.value - failedTotal.value);
  return Math.round((okCount / total.value) * 100);
});

const successRateText = computed(() => (successRate.value === null ? "—" : `${successRate.value}%`));

const successRateTone = computed<"green" | "amber" | "rose" | "blue">(() => {
  if (successRate.value === null) return "blue";
  if (successRate.value >= 95) return "green";
  if (successRate.value >= 70) return "amber";
  return "rose";
});

const avgDurationText = computed(() => {
  const durations = items.value
    .map((item) => item.durationMs)
    .filter((ms) => Number.isFinite(ms) && ms >= 0);
  if (!durations.length) return "—";
  const avg = Math.round(durations.reduce((sum, ms) => sum + ms, 0) / durations.length);
  return `${avg} ms`;
});

const latestAttempt = computed(() => items.value[0] ?? null);

const latestTone = computed<"green" | "rose" | "blue">(() => {
  if (!latestAttempt.value) return "blue";
  return latestAttempt.value.outcome === "ok" ? "green" : "rose";
});

function endpointLabel(kind: string): string {
  return kind === "internal" ? t("内网") : t("公网");
}

function errorKindLabel(kind: string): string {
  switch (kind) {
    case "network":
      return t("网络错误");
    case "timeout":
      return t("请求超时");
    case "decode":
      return t("解码失败");
    case "http_status":
      return t("HTTP 异常");
    case "too_large":
      return t("内容过大");
    case "parse":
      return t("解析失败");
    case "blocked":
      return t("策略拦截");
    default:
      return kind || t("抓取失败");
  }
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "—";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function rowTone(row: AggSourceRefreshLogItem): "success" | "warn" | "error" | "info" {
  if (row.outcome !== "ok") return "error";
  return httpStatusTone(row.httpStatus ?? undefined);
}

function statusPillTone(row: AggSourceRefreshLogItem): "success" | "warn" | "error" | "info" {
  if (row.httpStatus != null && row.httpStatus > 0) return httpStatusTone(row.httpStatus);
  return row.outcome === "ok" ? "success" : "error";
}

function isExpanded(id: number): boolean {
  return expandedIds.value.includes(id);
}

function toggleExpand(id: number): void {
  if (expandedIds.value.includes(id)) {
    expandedIds.value = expandedIds.value.filter((item) => item !== id);
  } else {
    expandedIds.value = [...expandedIds.value, id];
  }
}

async function fetchLogs(append = false) {
  if (!props.source) return;
  const seq = ++reqSeq;
  if (append) {
    loadingMore.value = true;
  } else {
    loading.value = true;
    loadError.value = "";
    expandedIds.value = [];
  }
  try {
    const offset = append ? items.value.length : 0;
    const res = await api.aggSourceLogs(props.source.id, {
      limit: PAGE_SIZE,
      offset,
      failedOnly: failedOnly.value,
    });
    if (seq !== reqSeq) return;
    items.value = append ? [...items.value, ...res.items] : res.items;
    total.value = res.total;
    failedTotal.value = res.failedTotal;
    hasMore.value = res.hasMore;
  } catch (err) {
    if (seq !== reqSeq) return;
    loadError.value = err instanceof Error ? err.message : t("加载抓取日志失败");
  } finally {
    if (seq === reqSeq) {
      loading.value = false;
      loadingMore.value = false;
    }
  }
}

async function copyUrl(item: AggSourceRefreshLogItem) {
  const url = item.maskedUrl?.trim();
  if (!url) return;
  try {
    await copyToClipboard(url);
    markCopied(`agg-log-url:${item.id}`);
    emit("notify", t("已复制地址"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function copyError(item: AggSourceRefreshLogItem) {
  const detail = item.errorDetail || item.maskedUrl;
  if (!detail) return;
  try {
    await copyToClipboard(detail);
    markCopied(`agg-log-err:${item.id}`);
    emit("notify", t("已复制错误详情"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

watch(
  () => [props.open, props.source?.id] as const,
  ([isOpen, sourceId]) => {
    if (isOpen && sourceId) {
      items.value = [];
      total.value = 0;
      failedTotal.value = 0;
      hasMore.value = false;
      expandedIds.value = [];
      clearCopyFeedback();
      void fetchLogs(false);
    }
  },
);

watch(failedOnly, () => {
  if (props.open && props.source) {
    void fetchLogs(false);
  }
});
</script>

<template>
  <UiDialog
    :open="open"
    :title="dialogTitle"
    :description="t('展示最近 7 天内最多 200 条订阅抓取与重试记录（请求地址跟随全局脱敏开关显示）。')"
    size="xl"
    fill-height
    @update:open="(v) => emit('update:open', v)"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--cyan" aria-hidden="true">
        <FileText class="h-4 w-4" />
      </span>
    </template>

    <div class="st-agg-shell">
      <!-- 4-cell health KPI strip -->
      <div class="st-src-kpis">
        <div class="st-src-kpi is-blue">
          <div class="st-src-kpi-head">
            <span class="st-src-kpi-label">{{ t("总抓取次数") }}</span>
            <span class="st-head-icon st-head-icon--blue st-src-kpi-icon" aria-hidden="true">
              <Activity class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="st-src-kpi-val mono">{{ total }}</strong>
          <span class="st-src-kpi-sub">{{ t("已加载 {count} 条", { count: items.length }) }}</span>
        </div>

        <div class="st-src-kpi" :class="'is-' + successRateTone">
          <div class="st-src-kpi-head">
            <span class="st-src-kpi-label">{{ t("成功率") }}</span>
            <span
              class="st-head-icon st-src-kpi-icon"
              :class="'st-head-icon--' + successRateTone"
              aria-hidden="true"
            >
              <CheckCircle2 v-if="successRateTone === 'green' || successRateTone === 'blue'" class="h-3.5 w-3.5" />
              <AlertTriangle v-else class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="st-src-kpi-val mono">{{ successRateText }}</strong>
          <span class="st-src-kpi-sub">
            {{ failedTotal > 0 ? t("失败 {count} 条", { count: failedTotal }) : t("无失败") }}
          </span>
        </div>

        <div class="st-src-kpi is-violet">
          <div class="st-src-kpi-head">
            <span class="st-src-kpi-label">{{ t("平均耗时") }}</span>
            <span class="st-head-icon st-head-icon--violet st-src-kpi-icon" aria-hidden="true">
              <Timer class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="st-src-kpi-val mono">{{ avgDurationText }}</strong>
          <span class="st-src-kpi-sub">
            {{ items.length > 0 ? t("最近 {count} 次均值", { count: items.length }) : "—" }}
          </span>
        </div>

        <div class="st-src-kpi" :class="'is-' + latestTone">
          <div class="st-src-kpi-head">
            <span class="st-src-kpi-label">{{ t("最近一次") }}</span>
            <span
              class="st-head-icon st-src-kpi-icon"
              :class="'st-head-icon--' + latestTone"
              aria-hidden="true"
            >
              <Clock class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="st-src-kpi-val st-src-kpi-val--compact">
            <template v-if="latestAttempt">
              <span>{{ latestAttempt.outcome === "ok" ? t("成功") : t("失败") }}</span>
              <span v-if="latestAttempt.httpStatus" class="mono st-src-kpi-http">{{ latestAttempt.httpStatus }}</span>
            </template>
            <template v-else>—</template>
          </strong>
          <span class="st-src-kpi-sub" :title="latestAttempt ? formatFullTime(latestAttempt.ts) : undefined">
            {{ latestAttempt ? formatTime(latestAttempt.ts) : "—" }}
          </span>
        </div>
      </div>

      <!-- Toolbar -->
      <div class="st-agg-toolbar">
        <div class="flex flex-wrap items-center gap-2 text-[12px]">
          <span class="st-pill st-pill--compact">
            {{ t("共 {count} 条", { count: total }) }}
          </span>
          <span
            class="st-pill st-pill--compact"
            :class="failedTotal > 0 ? 'st-pill--danger' : 'st-pill--ok'"
          >
            {{ t("失败 {count} 条", { count: failedTotal }) }}
          </span>
        </div>
        <div class="flex items-center gap-3">
          <label class="inline-flex min-h-9 cursor-pointer items-center gap-2 text-[12px] text-ink-2">
            <UiSwitch
              :model-value="failedOnly"
              :label="t('只看失败')"
              @update:model-value="(val) => (failedOnly = Boolean(val))"
            />
            <span>{{ t("只看失败") }}</span>
          </label>
          <UiButton
            variant="quiet"
            size="sm"
            class="min-h-9"
            :disabled="loading"
            @click="fetchLogs(false)"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            {{ t("刷新") }}
          </UiButton>
        </div>
      </div>

      <!-- Error banner -->
      <div v-if="loadError" class="st-agg-error-banner" role="alert">
        {{ loadError }}
      </div>

      <!-- Loading -->
      <div v-if="loading && items.length === 0" class="st-agg-state text-[13px] text-ink-3">
        {{ t("正在加载抓取日志…") }}
      </div>

      <!-- Empty -->
      <div v-else-if="items.length === 0" class="st-agg-state">
        <EmptyState
          :icon="FileText"
          :title="failedOnly ? t('暂无失败记录') : t('暂无抓取日志')"
          :description="
            failedOnly
              ? t('最近抓取记录均未发生错误，可关闭「只看失败」查看全部历史。')
              : t('刷新该订阅源后，这里会记录每次尝试的端点、耗时、状态码与错误详情。')
          "
        />
      </div>

      <!-- Content: unified code-log visual language -->
      <div v-else class="st-agg-content">
        <div class="st-src-code-log" role="region" :aria-label="t('抓取日志')">
          <!-- Desktop (>1023px) -->
          <div class="st-src-code-head" aria-hidden="true">
            <span>#</span>
            <span>{{ t("时间") }}</span>
            <span>{{ t("结果") }}</span>
            <span>{{ t("端点") }}</span>
            <span>{{ t("尝试") }}</span>
            <span>{{ t("HTTP") }}</span>
            <span class="st-src-align-r">{{ t("耗时") }}</span>
            <span>{{ t("详情 / 错误") }}</span>
            <span class="st-src-align-r">{{ t("操作") }}</span>
          </div>

          <div class="st-src-code-body">
            <div
              v-for="(row, index) in items"
              :key="row.id"
              class="st-src-code-entry"
              :class="['is-' + rowTone(row), { 'is-expanded': isExpanded(row.id) }]"
            >
              <div class="st-src-code-row">
                <span class="st-src-code-gutter" aria-hidden="true">{{ index + 1 }}</span>
                <span class="st-src-code-cell st-tok-time" :title="formatFullTime(row.ts)">
                  {{ formatTime(row.ts) }}
                </span>
                <span class="st-src-code-cell">
                  <span
                    class="st-src-status"
                    :class="row.outcome === 'ok' ? 'is-success' : 'is-error'"
                  >
                    {{ row.outcome === "ok" ? t("成功") : t("失败") }}
                  </span>
                </span>
                <span class="st-src-code-cell">
                  <span class="st-pill st-pill--compact" :class="row.endpointKind === 'internal' ? 'st-pill--accent' : ''">
                    {{ endpointLabel(row.endpointKind) }}
                  </span>
                </span>
                <span class="st-src-code-cell st-tok-number">#{{ row.attempt }}</span>
                <span class="st-src-code-cell">
                  <span class="st-src-status" :class="'is-' + statusPillTone(row)">
                    {{ row.httpStatus ?? "—" }}
                  </span>
                </span>
                <span class="st-src-code-cell st-src-align-r st-tok-number">
                  {{ row.durationMs }} ms
                </span>
                <span class="st-src-code-cell st-src-code-summary" @click="toggleExpand(row.id)">
                  <template v-if="row.outcome !== 'ok'">
                    <span class="st-src-err-kind">{{ errorKindLabel(row.errorKind) }}</span>
                    <span class="st-src-summary-text">
                      <template v-for="(tok, ti) in tokenizeLogLine(row.errorDetail || t('未知错误'))" :key="ti">
                        <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                        <template v-else>{{ tok.text }}</template>
                      </template>
                    </span>
                  </template>
                  <template v-else>
                    <span class="st-src-summary-text">
                      <template v-if="row.maskedUrl">
                        <template v-for="(tok, ti) in tokenizeLogLine(row.maskedUrl)" :key="ti">
                          <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                          <template v-else>{{ tok.text }}</template>
                        </template>
                      </template>
                      <template v-else>—</template>
                    </span>
                    <span class="st-src-summary-meta">
                      {{ t("节点") }} {{ row.nodeCount }} · {{ formatBytes(row.responseBytes) }}
                    </span>
                  </template>
                </span>
                <span class="st-src-code-cell st-src-actions">
                  <button
                    v-if="row.maskedUrl"
                    type="button"
                    class="st-log-icon-btn"
                    :class="{ 'is-copied': isCopied(`agg-log-url:${row.id}`) }"
                    :title="isCopied(`agg-log-url:${row.id}`) ? t('已复制') : t('复制地址')"
                    :aria-label="isCopied(`agg-log-url:${row.id}`) ? t('已复制') : t('复制地址')"
                    @click="copyUrl(row)"
                  >
                    <Check v-if="isCopied(`agg-log-url:${row.id}`)" class="h-3.5 w-3.5" />
                    <Copy v-else class="h-3.5 w-3.5" />
                  </button>
                  <button
                    type="button"
                    class="st-log-expand-btn"
                    :aria-expanded="isExpanded(row.id)"
                    @click="toggleExpand(row.id)"
                  >
                    <span>{{ isExpanded(row.id) ? t("收起") : t("展开") }}</span>
                    <ChevronDown
                      class="h-3.5 w-3.5 transition-transform"
                      :class="{ 'rotate-180': isExpanded(row.id) }"
                    />
                  </button>
                </span>
              </div>

              <!-- Expanded detail panel with compact CodeViewer blocks -->
              <div v-if="isExpanded(row.id)" class="st-agg-detail-panel">
                <div class="st-detail-meta">
                  <span class="st-detail-chip">
                    <span class="st-detail-chip-label">{{ t("完整时间") }}</span>
                    <span class="mono">{{ formatFullTime(row.ts) }}</span>
                  </span>
                  <span class="st-detail-chip">
                    <span class="st-detail-chip-label">{{ t("节点数") }}</span>
                    <span class="mono">{{ row.outcome === "ok" ? row.nodeCount : "—" }}</span>
                  </span>
                  <span class="st-detail-chip">
                    <span class="st-detail-chip-label">{{ t("响应大小") }}</span>
                    <span class="mono">{{ formatBytes(row.responseBytes) }}</span>
                  </span>
                </div>

                <CodeViewer
                  v-if="row.maskedUrl"
                  :code="row.maskedUrl"
                  language="log"
                  :title="t('请求地址')"
                  height-mode="auto"
                  :show-line-numbers="false"
                  hide-count
                  wrap-default
                  external-copy
                  :copied="isCopied(`agg-log-url:${row.id}`)"
                  :copy-label="t('复制地址')"
                  @copy="copyUrl(row)"
                />

                <CodeViewer
                  v-if="row.outcome !== 'ok'"
                  :code="row.errorDetail || t('未知错误')"
                  language="log"
                  tone="error"
                  :title="`${t('错误详情')} · ${errorKindLabel(row.errorKind)}`"
                  height-mode="auto"
                  :show-line-numbers="false"
                  hide-count
                  wrap-default
                  external-copy
                  :copied="isCopied(`agg-log-err:${row.id}`)"
                  :copy-label="t('复制错误')"
                  @copy="copyError(row)"
                />
              </div>
            </div>
          </div>

          <!-- Tablet & Mobile (<=1023px): borderless divider rows inside outer container -->
          <div class="st-src-code-mobile">
            <article
              v-for="(row, index) in items"
              :key="'m-' + row.id"
              class="st-src-mrow"
              :class="'is-' + rowTone(row)"
            >
              <div class="st-src-mrow-head">
                <span class="st-src-mrow-num" aria-hidden="true">#{{ index + 1 }}</span>
                <span class="st-tok-time" :title="formatFullTime(row.ts)">{{ formatTime(row.ts) }}</span>
                <span
                  class="st-src-status"
                  :class="row.outcome === 'ok' ? 'is-success' : 'is-error'"
                >
                  {{ row.outcome === "ok" ? t("成功") : t("失败") }}
                </span>
                <span class="st-src-status ml-auto" :class="'is-' + statusPillTone(row)">
                  {{ t("HTTP") }} {{ row.httpStatus ?? "—" }}
                </span>
              </div>

              <div class="st-src-mrow-meta">
                <span class="st-pill st-pill--compact" :class="row.endpointKind === 'internal' ? 'st-pill--accent' : ''">
                  {{ endpointLabel(row.endpointKind) }}
                </span>
                <span class="st-tok-number">#{{ row.attempt }}</span>
                <span class="st-tok-number">{{ row.durationMs }} ms</span>
                <span v-if="row.outcome === 'ok'" class="st-src-mrow-fact">
                  {{ t("节点") }} {{ row.nodeCount }}
                </span>
                <span v-if="row.outcome === 'ok' && row.responseBytes > 0" class="st-src-mrow-fact">
                  {{ formatBytes(row.responseBytes) }}
                </span>
              </div>

              <div v-if="row.maskedUrl" class="st-src-mrow-line">
                <span class="st-src-mrow-text">
                  <template v-for="(tok, ti) in tokenizeLogLine(row.maskedUrl)" :key="ti">
                    <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                    <template v-else>{{ tok.text }}</template>
                  </template>
                </span>
                <button
                  type="button"
                  class="st-src-mrow-btn"
                  :class="{ 'is-copied': isCopied(`agg-log-url:${row.id}`) }"
                  @click="copyUrl(row)"
                >
                  <Check v-if="isCopied(`agg-log-url:${row.id}`)" class="h-3.5 w-3.5" />
                  <Copy v-else class="h-3.5 w-3.5" />
                  <span>{{ isCopied(`agg-log-url:${row.id}`) ? t("已复制") : t("复制地址") }}</span>
                </button>
              </div>

              <div v-if="row.outcome !== 'ok'" class="st-src-mrow-err">
                <div class="st-src-mrow-err-head">
                  <span class="st-src-err-kind">{{ errorKindLabel(row.errorKind) }}</span>
                  <button
                    type="button"
                    class="st-src-mrow-btn st-src-mrow-btn--err"
                    :class="{ 'is-copied': isCopied(`agg-log-err:${row.id}`) }"
                    @click="copyError(row)"
                  >
                    <Check v-if="isCopied(`agg-log-err:${row.id}`)" class="h-3.5 w-3.5" />
                    <Copy v-else class="h-3.5 w-3.5" />
                    <span>{{ isCopied(`agg-log-err:${row.id}`) ? t("已复制") : t("复制错误") }}</span>
                  </button>
                </div>
                <p class="st-src-mrow-err-text">
                  <template v-for="(tok, ti) in tokenizeLogLine(row.errorDetail || t('未知错误'))" :key="ti">
                    <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                    <template v-else>{{ tok.text }}</template>
                  </template>
                </p>
              </div>
            </article>
          </div>
        </div>
      </div>
    </div>

    <template #footer>
      <div class="st-agg-footer">
        <div class="st-agg-footer-left">
          <UiButton
            v-if="hasMore"
            variant="quiet"
            size="sm"
            class="min-h-9"
            :disabled="loadingMore"
            @click="fetchLogs(true)"
          >
            {{
              loadingMore
                ? t("加载中…")
                : t("加载更多（已显示 {shown}/{total}）", { shown: items.length, total })
            }}
          </UiButton>
          <span v-else-if="items.length > 0" class="text-[12px] text-ink-3">
            {{ t("共 {count} 条", { count: total }) }}
          </span>
        </div>
        <UiButton
          variant="quiet"
          size="sm"
          class="min-h-9"
          @click="emit('update:open', false)"
        >
          {{ t("关闭") }}
        </UiButton>
      </div>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-agg-shell {
  display: flex;
  flex-direction: column;
  gap: 11px;
  min-height: 0;
  flex: 1;
}

.st-src-kpis {
  display: grid;
  flex: none;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 9px;
}

.st-src-kpi {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  padding: 11px 12px;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}

.st-src-kpi::before {
  content: "";
  position: absolute;
  inset: 0;
  pointer-events: none;
  background: radial-gradient(120px 70px at 96% 4%, color-mix(in srgb, var(--st-ink-3) 8%, transparent), transparent 72%);
}

.st-src-kpi.is-blue::before {
  background: radial-gradient(130px 75px at 96% 4%, color-mix(in srgb, var(--st-brand) 14%, transparent), transparent 72%);
}

.st-src-kpi.is-green::before {
  background: radial-gradient(130px 75px at 96% 4%, color-mix(in srgb, var(--st-ok) 14%, transparent), transparent 72%);
}

.st-src-kpi.is-amber::before {
  background: radial-gradient(130px 75px at 96% 4%, color-mix(in srgb, var(--st-warn) 15%, transparent), transparent 72%);
}

.st-src-kpi.is-rose::before {
  background: radial-gradient(130px 75px at 96% 4%, color-mix(in srgb, var(--st-danger) 15%, transparent), transparent 72%);
}

.st-src-kpi.is-violet::before {
  background: radial-gradient(130px 75px at 96% 4%, color-mix(in srgb, var(--st-violet) 14%, transparent), transparent 72%);
}

.st-src-kpi-head,
.st-src-kpi-val,
.st-src-kpi-sub {
  position: relative;
  z-index: 1;
}

.st-src-kpi-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.st-src-kpi-label {
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 500;
}

.st-src-kpi-icon {
  width: 24px;
  height: 24px;
  border-radius: 7px;
}

.st-src-kpi-val {
  color: var(--st-ink);
  font-size: 19px;
  font-weight: 700;
  line-height: 1.2;
  font-variant-numeric: tabular-nums;
}

.st-src-kpi-val--compact {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 15px;
}

.st-src-kpi-http {
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--st-bg-soft);
  border: 1px solid var(--st-line);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 600;
}

.st-src-kpi-sub {
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.3;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.st-agg-toolbar {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 12px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}

.st-agg-error-banner {
  flex: none;
  padding: 8px 12px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 30%, var(--st-line));
  border-radius: 12px;
  background: var(--st-danger-soft);
  color: var(--st-danger);
  font-size: 12px;
  line-height: 1.5;
  word-break: break-word;
}

.st-agg-state {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 32px 16px;
}

.st-agg-content {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.st-src-code-log {
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.55;
  font-variant-numeric: tabular-nums;
}

.st-src-code-head,
.st-src-code-row {
  display: grid;
  grid-template-columns: 40px 104px 58px 58px 46px 56px 70px minmax(0, 1fr) 108px;
  align-items: stretch;
  min-width: 0;
}

.st-src-code-head {
  flex: none;
  padding: 7px 0;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-family: var(--st-font-body);
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}

.st-src-code-head > span {
  padding: 0 8px;
}

.st-src-code-head > span:first-child {
  text-align: right;
}

.st-src-align-r {
  text-align: right;
  justify-content: flex-end;
}

.st-src-code-body {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
}

.st-src-code-entry {
  border-bottom: 1px solid color-mix(in srgb, var(--st-line) 60%, transparent);
  box-shadow: inset 3px 0 0 transparent;
}

.st-src-code-entry:last-child {
  border-bottom: 0;
}

.st-src-code-entry.is-success {
  box-shadow: inset 3px 0 0 color-mix(in srgb, var(--st-ok) 65%, transparent);
}

.st-src-code-entry.is-error {
  box-shadow: inset 3px 0 0 var(--st-danger);
}

.st-src-code-entry.is-warn {
  box-shadow: inset 3px 0 0 var(--st-warn);
}

.st-src-code-entry.is-error .st-src-code-row {
  background: color-mix(in srgb, var(--st-danger-soft) 45%, transparent);
}

.st-src-code-entry.is-warn .st-src-code-row {
  background: color-mix(in srgb, var(--st-warn-soft) 38%, transparent);
}

.st-src-code-row:hover {
  background: color-mix(in srgb, var(--st-brand-soft) 45%, transparent);
}

.st-src-code-entry.is-expanded .st-src-code-row {
  background: color-mix(in srgb, var(--st-bg-soft) 78%, var(--st-bg));
}

.st-src-code-gutter {
  padding: 8px;
  border-right: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  text-align: right;
  user-select: none;
  -webkit-user-select: none;
}

.st-src-code-cell {
  display: flex;
  align-items: center;
  min-width: 0;
  padding: 7px 8px;
  color: var(--st-ink);
  white-space: nowrap;
}

.st-src-code-summary {
  gap: 8px;
  cursor: pointer;
  overflow: hidden;
}

.st-src-err-kind {
  flex: none;
  color: var(--st-danger);
  font-family: var(--st-font-body);
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}

.st-src-summary-text {
  min-width: 0;
  flex: 1 1 auto;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-src-summary-meta {
  flex: none;
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}

.st-src-status {
  display: inline-flex;
  align-items: center;
  padding: 0 5px;
  border-radius: 4px;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
  white-space: nowrap;
}

.st-src-status.is-success {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-src-status.is-warn {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-src-status.is-error {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.st-src-status.is-info {
  background: var(--st-info-soft);
  color: var(--st-info);
}

.st-src-actions {
  justify-content: flex-end;
  gap: 6px;
}

.st-log-icon-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  cursor: pointer;
  transition: border-color 140ms ease, color 140ms ease, background-color 140ms ease;
}

.st-log-icon-btn:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.st-log-icon-btn.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-log-expand-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  height: 26px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-family: var(--st-font-body);
  font-size: 11px;
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
  transition: border-color 140ms ease, color 140ms ease, background-color 140ms ease;
}

.st-log-expand-btn:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.st-agg-detail-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 11px 14px 12px 48px;
  border-top: 1px solid var(--st-line);
  border-left: 3px solid color-mix(in srgb, var(--st-brand) 45%, transparent);
  background: color-mix(in srgb, var(--st-bg-soft) 62%, var(--st-bg));
  font-family: var(--st-font-body);
}

.st-detail-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 8px;
  font-size: 11.5px;
  color: var(--st-ink-2);
}

.st-detail-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 3px 9px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
}

.st-detail-chip-label {
  color: var(--st-ink-3);
}

/* Tablet & Mobile (<=1023px): borderless divider rows inside outer container */
.st-src-code-mobile {
  display: none;
}

@media (max-width: 767px) {
  .st-src-kpis {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
}

@media (max-width: 1023px) {
  .st-src-code-head,
  .st-src-code-body {
    display: none;
  }

  .st-src-code-mobile {
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
  }

  .st-src-mrow {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding: 11px 12px;
    border-bottom: 1px solid var(--st-line);
    box-shadow: inset 3px 0 0 transparent;
    background: transparent;
  }

  .st-src-mrow.is-success {
    box-shadow: inset 3px 0 0 color-mix(in srgb, var(--st-ok) 65%, transparent);
  }

  .st-src-mrow:last-child {
    border-bottom: 0;
  }

  .st-src-mrow.is-error {
    box-shadow: inset 3px 0 0 var(--st-danger);
    background: color-mix(in srgb, var(--st-danger-soft) 40%, transparent);
  }

  .st-src-mrow.is-warn {
    box-shadow: inset 3px 0 0 var(--st-warn);
    background: color-mix(in srgb, var(--st-warn-soft) 32%, transparent);
  }

  .st-src-mrow-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .st-src-mrow-num {
    color: var(--st-ink-3);
    user-select: none;
  }

  .st-src-mrow-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
  }

  .st-src-mrow-fact {
    color: var(--st-ink-2);
    font-size: 11px;
  }

  .st-src-mrow-line {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .st-src-mrow-text {
    font-size: 11.5px;
    line-height: 1.5;
    word-break: break-all;
    overflow-wrap: anywhere;
  }

  .st-src-mrow-err {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-top: 6px;
    border-top: 1px dashed color-mix(in srgb, var(--st-danger) 30%, var(--st-line));
  }

  .st-src-mrow-err-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .st-src-mrow-err-text {
    margin: 0;
    font-size: 11.5px;
    line-height: 1.55;
    white-space: pre-wrap;
    word-break: break-all;
    overflow-wrap: anywhere;
    color: var(--st-danger);
  }

  .st-src-mrow-btn {
    display: inline-flex;
    align-self: flex-start;
    align-items: center;
    justify-content: center;
    gap: 5px;
    min-height: 34px;
    padding: 0 11px;
    border: 1px solid var(--st-line);
    border-radius: 7px;
    background: var(--st-bg);
    color: var(--st-ink-2);
    font-family: var(--st-font-body);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
  }

  .st-src-mrow-btn--err {
    border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
    color: var(--st-danger);
  }

  .st-src-mrow-btn.is-copied {
    border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
    background: var(--st-ok-soft);
    color: var(--st-ok);
  }
}

.st-agg-footer {
  display: flex;
  width: 100%;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.st-agg-footer-left {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
</style>
