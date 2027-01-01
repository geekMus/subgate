<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggSourceRefreshLogItem, AggSourceView } from "@shared/types";
import {
  Activity,
  AlertTriangle,
  Check,
  CheckCircle2,
  Clock,
  Copy,
  FileText,
  RefreshCw,
  Timer,
  XCircle,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import EmptyState from "./ui/EmptyState.vue";
import { httpStatusTone } from "./ui/logCodeHighlight";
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
const appliedFailedOnly = ref(false);
const initialized = ref(false);
const loading = ref(false);
const loadingMore = ref(false);
const loadError = ref("");

let reqSeq = 0;

const dialogTitle = computed(() =>
  props.source ? t("sources.fetchLogsName", { name: props.source.name }) : t("sources.fetchLogs"),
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
  return kind === "internal" ? t("sources.internal") : t("sources.public");
}

function errorKindLabel(kind: string): string {
  switch (kind) {
    case "network":
      return t("sources.networkError");
    case "timeout":
      return t("sources.timeout");
    case "decode":
      return t("sources.decodeFailed");
    case "http_status":
      return t("sources.httpError");
    case "too_large":
      return t("sources.responseTooLarge");
    case "parse":
      return t("sources.parseFailed");
    case "blocked":
      return t("sources.policyBlocked");
    default:
      return kind || t("sources.fetchFailed");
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

async function fetchLogs(append = false) {
  if (!props.source) return;
  const seq = ++reqSeq;
  const requestedFailedOnly = failedOnly.value;
  if (append) {
    loadingMore.value = true;
  } else {
    loading.value = true;
    loadError.value = "";
  }
  try {
    const offset = append ? items.value.length : 0;
    const res = await api.aggSourceLogs(props.source.id, {
      limit: PAGE_SIZE,
      offset,
      failedOnly: requestedFailedOnly,
    });
    if (seq !== reqSeq) return;
    items.value = append ? [...items.value, ...res.items] : res.items;
    total.value = res.total;
    failedTotal.value = res.failedTotal;
    hasMore.value = res.hasMore;
    appliedFailedOnly.value = requestedFailedOnly;
    initialized.value = true;
  } catch (err) {
    if (seq !== reqSeq) return;
    loadError.value = err instanceof Error ? err.message : t("sources.failedLoadFetchLogs");
  } finally {
    if (seq === reqSeq) {
      loading.value = false;
      loadingMore.value = false;
    }
  }
}

async function copyUrl(item: AggSourceRefreshLogItem) {
  const url = item.url?.trim();
  if (!url) return;
  try {
    await copyToClipboard(url);
    markCopied(`agg-log-url:${item.id}`);
    emit("notify", t("sources.urlCopied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

async function copyError(item: AggSourceRefreshLogItem) {
  const detail = item.errorDetail || item.url;
  if (!detail) return;
  try {
    await copyToClipboard(detail);
    markCopied(`agg-log-err:${item.id}`);
    emit("notify", t("admin.errorDetailsCopied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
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
      failedOnly.value = false;
      appliedFailedOnly.value = false;
      initialized.value = false;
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
    :description="t('sources.showsUp200FetchRetryRecords')"
    size="xl"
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
            <span class="st-src-kpi-label">{{ t("sources.totalFetches") }}</span>
            <span class="st-head-icon st-head-icon--blue st-src-kpi-icon" aria-hidden="true">
              <Activity class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="st-src-kpi-val mono">{{ total }}</strong>
          <span class="st-src-kpi-sub">{{ t("sources.countLoaded", { count: items.length }) }}</span>
        </div>

        <div class="st-src-kpi" :class="'is-' + successRateTone">
          <div class="st-src-kpi-head">
            <span class="st-src-kpi-label">{{ t("sources.successRate") }}</span>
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
            {{ failedTotal > 0 ? t("sources.countFailed", { count: failedTotal }) : t("sources.noFailures") }}
          </span>
        </div>

        <div class="st-src-kpi is-violet">
          <div class="st-src-kpi-head">
            <span class="st-src-kpi-label">{{ t("admin.avgLatency") }}</span>
            <span class="st-head-icon st-head-icon--violet st-src-kpi-icon" aria-hidden="true">
              <Timer class="h-3.5 w-3.5" />
            </span>
          </div>
          <strong class="st-src-kpi-val mono">{{ avgDurationText }}</strong>
          <span class="st-src-kpi-sub">
            {{ items.length > 0 ? t("sources.avgLastCount", { count: items.length }) : "—" }}
          </span>
        </div>

        <div class="st-src-kpi" :class="'is-' + latestTone">
          <div class="st-src-kpi-head">
            <span class="st-src-kpi-label">{{ t("sources.latestAttempt") }}</span>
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
              <span>{{ latestAttempt.outcome === "ok" ? t("admin.success") : t("admin.failed") }}</span>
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
        <div class="st-agg-toolbar-counts flex flex-wrap items-center gap-2 text-[12px]">
          <span class="st-pill st-pill--compact">
            {{ t("sources.countTotal", { count: total }) }}
          </span>
          <span
            class="st-pill st-pill--compact"
            :class="failedTotal > 0 ? 'st-pill--danger' : 'st-pill--ok'"
          >
            {{ t("sources.countFailed", { count: failedTotal }) }}
          </span>
        </div>
        <div class="st-agg-toolbar-actions flex items-center gap-3">
          <label class="inline-flex min-h-9 cursor-pointer items-center gap-2 text-[12px] text-ink-2">
            <UiSwitch
              :model-value="failedOnly"
              :label="t('sources.failuresOnly')"
              @update:model-value="(val) => (failedOnly = Boolean(val))"
            />
            <span>{{ t("sources.failuresOnly") }}</span>
          </label>
          <UiButton
            variant="quiet"
            size="sm"
            class="min-h-9"
            :disabled="loading"
            @click="fetchLogs(false)"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            {{ t("admin.refresh") }}
          </UiButton>
        </div>
      </div>

      <!-- Error banner -->
      <div v-if="loadError" class="st-agg-error-banner" role="alert">
        {{ loadError }}
      </div>

      <!-- Content area with smooth switch transition -->
      <div class="st-log-stage" :class="{ 'is-switching': initialized && loading }">
        <Transition name="st-log-fade" mode="out-in">
          <div v-if="!initialized && loading && items.length === 0" key="loading" class="st-agg-state text-[13px] text-ink-3">
            {{ t("sources.loadingFetchLogs") }}
          </div>

          <div v-else-if="items.length === 0" :key="`empty-${appliedFailedOnly ? 'failed' : 'all'}`" class="st-agg-state">
            <EmptyState
              :icon="FileText"
              :title="appliedFailedOnly ? t('sources.noFailedRecords') : t('sources.noFetchLogsYet')"
              :description="
                appliedFailedOnly
                  ? t('sources.noErrorsRecentFetchesTurnOff')
                  : t('sources.afterRefreshingSourceEachAttemptEndpoint')
              "
            />
          </div>

          <div v-else :key="`list-${appliedFailedOnly ? 'failed' : 'all'}`" class="st-trace-scroll" role="region" :aria-label="t('sources.fetchLogs')">
            <ol class="st-trace-timeline">
              <li
                v-for="row in items"
                :key="row.id"
                class="st-trace-item"
                :class="'is-' + rowTone(row)"
              >
                <div class="st-trace-axis" aria-hidden="true">
                  <span class="st-trace-node" :class="'is-' + rowTone(row)">
                    <CheckCircle2 v-if="row.outcome === 'ok' && rowTone(row) === 'success'" class="h-3.5 w-3.5" />
                    <AlertTriangle v-else-if="rowTone(row) === 'warn'" class="h-3.5 w-3.5" />
                    <XCircle v-else class="h-3.5 w-3.5" />
                  </span>
                </div>

                <article class="st-trace-card" :class="'is-' + rowTone(row)">
                  <div class="st-trace-head">
                    <div class="st-trace-title-group">
                      <span class="st-trace-title" :class="'is-' + rowTone(row)">
                        {{ row.outcome === "ok" ? t("sources.fetchSucceeded") : errorKindLabel(row.errorKind) }}
                      </span>
                      <span v-if="row.httpStatus != null && row.httpStatus > 0" class="st-trace-http mono" :class="'is-' + statusPillTone(row)">
                        HTTP {{ row.httpStatus }}
                      </span>
                      <span class="st-pill st-pill--compact" :class="row.endpointKind === 'internal' ? 'st-pill--accent' : ''">
                        {{ endpointLabel(row.endpointKind) }}
                      </span>
                      <span class="st-trace-attempt">
                        {{ t("sources.attemptAttempt", { attempt: row.attempt }) }}
                      </span>
                    </div>

                    <div class="st-trace-meta-right">
                      <span class="st-trace-duration mono">{{ row.durationMs }} ms</span>
                      <span class="st-trace-time" :title="formatFullTime(row.ts)">{{ formatTime(row.ts) }}</span>
                      <button
                        v-if="row.url"
                        type="button"
                        class="st-trace-icon-btn"
                        :class="{ 'is-copied': isCopied(`agg-log-url:${row.id}`) }"
                        :title="isCopied(`agg-log-url:${row.id}`) ? t('common.copied') : t('admin.copyUrl')"
                        :aria-label="isCopied(`agg-log-url:${row.id}`) ? t('common.copied') : t('admin.copyUrl')"
                        @click="copyUrl(row)"
                      >
                        <Check v-if="isCopied(`agg-log-url:${row.id}`)" class="h-3.5 w-3.5" />
                        <Copy v-else class="h-3.5 w-3.5" />
                        <span>{{ isCopied(`agg-log-url:${row.id}`) ? t("common.copied") : t("common.copy") }}</span>
                      </button>
                    </div>
                  </div>

                  <!-- Direct content row (no collapse drawer needed) -->
                  <div v-if="row.outcome === 'ok'" class="st-trace-summary">
                    <span class="st-trace-url mono" :title="row.url || undefined">{{ row.url || "—" }}</span>
                    <span class="st-trace-facts">
                      <span class="st-trace-fact">{{ t("common.countNodes", { count: row.nodeCount }) }}</span>
                      <span v-if="row.responseBytes > 0" class="st-trace-fact mono">{{ formatBytes(row.responseBytes) }}</span>
                    </span>
                  </div>

                  <div v-else class="st-trace-fail-body">
                    <span v-if="row.url" class="st-trace-url mono" :title="row.url">{{ row.url }}</span>
                    <div class="st-trace-box is-error">
                      <div class="st-trace-box-head">
                        <span>{{ t("admin.errorDetails") }} · {{ errorKindLabel(row.errorKind) }}</span>
                        <button
                          type="button"
                          class="st-trace-box-btn is-error"
                          :class="{ 'is-copied': isCopied(`agg-log-err:${row.id}`) }"
                          @click="copyError(row)"
                        >
                          <Check v-if="isCopied(`agg-log-err:${row.id}`)" class="h-3.5 w-3.5" />
                          <Copy v-else class="h-3.5 w-3.5" />
                          <span>{{ isCopied(`agg-log-err:${row.id}`) ? t("common.copied") : t("sources.copyError") }}</span>
                        </button>
                      </div>
                      <p class="st-trace-box-text mono">{{ row.errorDetail || t("common.unknownError") }}</p>
                    </div>
                  </div>
                </article>
              </li>
            </ol>
          </div>
        </Transition>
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
                ? t("sources.loading")
                : t("sources.loadMoreShownTotalShown", { shown: items.length, total })
            }}
          </UiButton>
          <span v-else-if="items.length > 0" class="text-[12px] text-ink-3">
            {{ t("sources.countTotal", { count: total }) }}
          </span>
        </div>
        <UiButton
          variant="quiet"
          size="sm"
          class="min-h-9"
          @click="emit('update:open', false)"
        >
          {{ t("common.close") }}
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
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 180px;
  padding: 28px 16px;
  border: 1px dashed var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}

.st-log-stage {
  min-height: 180px;
  transition: opacity 160ms ease;
}

.st-log-stage.is-switching {
  opacity: 0.58;
  pointer-events: none;
}

.st-log-fade-enter-active,
.st-log-fade-leave-active {
  transition:
    opacity 150ms ease-out,
    transform 150ms ease-out;
}

.st-log-fade-enter-from {
  opacity: 0;
  transform: translateY(2px);
}

.st-log-fade-leave-to {
  opacity: 0;
  transform: translateY(-2px);
}

@media (prefers-reduced-motion: reduce) {
  .st-log-stage,
  .st-log-fade-enter-active,
  .st-log-fade-leave-active {
    transition: none;
  }
  .st-log-fade-enter-from,
  .st-log-fade-leave-to {
    transform: none;
  }
}

.st-trace-scroll {
  max-height: min(54dvh, 460px);
  overflow-y: auto;
  overflow-x: hidden;
  padding: 2px 4px 2px 0;
}

.st-trace-timeline {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.st-trace-item {
  display: grid;
  grid-template-columns: 24px minmax(0, 1fr);
  gap: 10px;
  align-items: stretch;
  min-width: 0;
}

.st-trace-axis {
  position: relative;
  display: flex;
  justify-content: center;
}

.st-trace-axis::before {
  content: "";
  position: absolute;
  top: 26px;
  bottom: -14px;
  left: 50%;
  width: 1.5px;
  transform: translateX(-50%);
  background: var(--st-line);
}

.st-trace-item:last-child .st-trace-axis::before {
  display: none;
}

.st-trace-node {
  position: relative;
  z-index: 1;
  display: inline-grid;
  place-items: center;
  width: 24px;
  height: 24px;
  margin-top: 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-3);
}

.st-trace-node.is-success {
  border-color: color-mix(in srgb, var(--st-ok) 36%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-trace-node.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 38%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-trace-node.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 38%, var(--st-line));
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.st-trace-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 11px 13px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
  transition: border-color var(--st-t-fast) var(--st-ease), background-color var(--st-t-fast) var(--st-ease);
}

.st-trace-card.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 18%, var(--st-bg));
}

.st-trace-card.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 28%, var(--st-line));
}

.st-trace-item.is-expanded .st-trace-card {
  border-color: var(--st-brand-line);
}

.st-trace-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
}

.st-trace-title-group {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.st-trace-title {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--st-ink);
}

.st-trace-title.is-success { color: var(--st-ok); }
.st-trace-title.is-warn { color: var(--st-warn); }
.st-trace-title.is-error { color: var(--st-danger); }

.st-trace-http {
  display: inline-flex;
  align-items: center;
  padding: 1px 6px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.45;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
}

.st-trace-http.is-success { background: var(--st-ok-soft); color: var(--st-ok); }
.st-trace-http.is-warn { background: var(--st-warn-soft); color: var(--st-warn); }
.st-trace-http.is-error { background: var(--st-danger-soft); color: var(--st-danger); }
.st-trace-http.is-info { background: var(--st-info-soft); color: var(--st-info); }

.st-trace-attempt {
  color: var(--st-ink-3);
  font-size: 11px;
}

.st-trace-meta-right {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.st-trace-duration {
  padding: 1px 7px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 500;
}

.st-trace-time {
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}

.st-trace-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 26px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 7px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease), background-color var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

@media (hover: hover) and (pointer: fine) {
  .st-trace-icon-btn:hover:not(.is-copied) {
    border-color: var(--st-line-2);
    background: var(--st-bg-soft);
    color: var(--st-ink);
  }
}

.st-trace-icon-btn.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 38%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-trace-summary {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 12px;
  min-width: 0;
}

.st-trace-fail-body {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.st-trace-url {
  flex: 1 1 200px;
  min-width: 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-trace-fail-body .st-trace-url {
  flex: none;
  white-space: normal;
  word-break: break-all;
}

.st-trace-facts {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex: none;
}

.st-trace-fact {
  padding: 1px 7px;
  border-radius: 6px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11px;
}

.st-trace-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 9px 11px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
}

.st-trace-box.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 30%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 52%, var(--st-bg));
}

.st-trace-box-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 8px;
  font-size: 11px;
  font-weight: 600;
  color: var(--st-ink-2);
}

.st-trace-box.is-error .st-trace-box-head {
  color: var(--st-danger);
}

.st-trace-box-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 26px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 500;
  cursor: pointer;
}

.st-trace-box-btn.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
  color: var(--st-danger);
}

.st-trace-box-btn.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 38%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-trace-box-text {
  margin: 0;
  color: var(--st-ink);
  font-size: 11.5px;
  line-height: 1.55;
  white-space: pre-wrap;
  word-break: break-all;
  overflow-wrap: anywhere;
}

.st-trace-box.is-error .st-trace-box-text {
  color: var(--st-danger);
}

@media (max-width: 767px) {
  .st-src-kpis {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
}

@media (max-width: 639px) {
  .st-src-kpi {
    padding: 9px 10px;
  }

  .st-src-kpi-val {
    font-size: 16px;
  }

  .st-agg-toolbar {
    padding: 8px 10px;
  }

  .st-agg-toolbar-counts {
    display: none;
  }

  .st-agg-toolbar-actions {
    width: 100%;
    justify-content: space-between;
  }

  .st-trace-scroll {
    max-height: none;
    overflow: visible;
    padding: 0;
  }

  .st-trace-timeline {
    gap: 0;
    border: 1px solid var(--st-line);
    border-radius: 12px;
    background: var(--st-bg);
    overflow: hidden;
  }

  .st-trace-item {
    display: block;
    border-bottom: 1px solid var(--st-line);
  }

  .st-trace-item:last-child {
    border-bottom: 0;
  }

  .st-trace-axis {
    display: none;
  }

  .st-trace-card {
    padding: 11px 12px 11px 14px;
    border: 0;
    border-radius: 0;
    box-shadow: inset 3px 0 0 transparent;
  }

  .st-trace-card.is-success {
    box-shadow: inset 3px 0 0 color-mix(in srgb, var(--st-ok) 72%, transparent);
  }

  .st-trace-card.is-warn {
    box-shadow: inset 3px 0 0 var(--st-warn);
  }

  .st-trace-card.is-error {
    box-shadow: inset 3px 0 0 var(--st-danger);
  }

  .st-trace-head {
    position: relative;
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
  }

  .st-trace-head:has(.st-trace-icon-btn) .st-trace-title-group {
    padding-right: 76px;
  }

  .st-trace-meta-right {
    width: 100%;
    justify-content: flex-start;
    gap: 6px 8px;
  }

  .st-trace-icon-btn {
    position: absolute;
    top: 0;
    right: 0;
    margin-left: 0;
    width: auto;
    height: 32px;
    padding: 0 9px;
    font-size: 11.5px;
  }

  .st-trace-summary {
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
  }

  .st-trace-url {
    flex: none;
    white-space: normal;
    word-break: break-all;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
  }

  .st-trace-box-btn {
    min-height: 34px;
    padding: 0 11px;
  }
}

.st-agg-footer {
  display: flex;
  flex-wrap: wrap;
  width: 100%;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
}

.st-agg-footer-left {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  margin-right: auto;
}
</style>
