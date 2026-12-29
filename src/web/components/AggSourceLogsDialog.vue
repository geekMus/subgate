<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggSourceRefreshLogItem, AggSourceView } from "@shared/types";
import { Check, ChevronDown, Copy, FileText, RefreshCw } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import EmptyState from "./ui/EmptyState.vue";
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
    :description="t('展示最近 7 天内最多 200 条订阅抓取与重试记录，URL 已脱敏处理。')"
    size="xl"
    fill-height
    @update:open="(v) => emit('update:open', v)"
  >
    <div class="st-agg-shell">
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
      <div
        v-if="loadError"
        class="st-agg-error-banner"
      >
        {{ loadError }}
      </div>

      <!-- Loading -->
      <div v-if="loading && items.length === 0" class="st-agg-state text-[13px] text-ink-3">
        {{ t("正在加载抓取日志...") }}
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

      <!-- Content -->
      <div v-else class="st-agg-content">
        <!-- Desktop table (>1023px) -->
        <div class="st-agg-desktop">
          <div class="st-agg-table-wrap">
            <table class="st-agg-table">
              <colgroup>
                <col class="st-col-time" />
                <col class="st-col-outcome" />
                <col class="st-col-endpoint" />
                <col class="st-col-attempt" />
                <col class="st-col-http" />
                <col class="st-col-duration" />
                <col class="st-col-detail" />
                <col class="st-col-action" />
              </colgroup>
              <thead>
                <tr>
                  <th>{{ t("时间") }}</th>
                  <th>{{ t("结果") }}</th>
                  <th>{{ t("端点") }}</th>
                  <th>{{ t("尝试") }}</th>
                  <th>{{ t("HTTP") }}</th>
                  <th>{{ t("耗时") }}</th>
                  <th>{{ t("详情 / 错误") }}</th>
                  <th class="st-th-action">{{ t("操作") }}</th>
                </tr>
              </thead>
              <tbody>
                <template v-for="row in items" :key="row.id">
                  <tr class="st-agg-row" :class="{ 'is-expanded': isExpanded(row.id) }">
                    <td class="mono st-td-muted" :title="formatFullTime(row.ts)">
                      {{ formatTime(row.ts) }}
                    </td>
                    <td>
                      <span
                        class="st-pill st-pill--compact"
                        :class="row.outcome === 'ok' ? 'st-pill--ok' : 'st-pill--danger'"
                      >
                        {{ row.outcome === "ok" ? t("成功") : t("失败") }}
                      </span>
                    </td>
                    <td>
                      <span
                        class="st-pill st-pill--compact"
                        :class="row.endpointKind === 'internal' ? 'st-pill--accent' : ''"
                      >
                        {{ endpointLabel(row.endpointKind) }}
                      </span>
                    </td>
                    <td class="mono st-td-muted">#{{ row.attempt }}</td>
                    <td class="mono st-td-muted">{{ row.httpStatus ?? "—" }}</td>
                    <td class="mono st-td-muted">{{ row.durationMs }} ms</td>
                    <td class="st-td-summary" @click="toggleExpand(row.id)">
                      <div v-if="row.outcome !== 'ok'" class="st-summary-line st-summary-line--err">
                        <span class="st-summary-kind">{{ errorKindLabel(row.errorKind) }}</span>
                        <span class="st-summary-text">{{ row.errorDetail || t("未知错误") }}</span>
                      </div>
                      <div v-else class="st-summary-line">
                        <span class="mono st-summary-url">{{ row.maskedUrl || "—" }}</span>
                        <span class="mono st-summary-meta">
                          {{ t("节点") }} {{ row.nodeCount }} · {{ formatBytes(row.responseBytes) }}
                        </span>
                      </div>
                    </td>
                    <td class="st-td-action">
                      <div class="st-row-actions">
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
                      </div>
                    </td>
                  </tr>

                  <!-- Inline expanded details -->
                  <tr v-if="isExpanded(row.id)" class="st-agg-detail-row">
                    <td colspan="8" class="st-agg-detail-cell">
                      <div class="st-agg-detail-panel">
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

                        <div v-if="row.maskedUrl" class="st-detail-block">
                          <div class="st-detail-block-head">
                            <span class="st-detail-label">{{ t("请求地址") }}</span>
                            <button
                              type="button"
                              class="st-detail-copy-btn"
                              :class="{ 'is-copied': isCopied(`agg-log-url:${row.id}`) }"
                              @click="copyUrl(row)"
                            >
                              <Check v-if="isCopied(`agg-log-url:${row.id}`)" class="h-3.5 w-3.5" />
                              <Copy v-else class="h-3.5 w-3.5" />
                              <span>{{ isCopied(`agg-log-url:${row.id}`) ? t("已复制") : t("复制地址") }}</span>
                            </button>
                          </div>
                          <p class="mono st-detail-url">{{ row.maskedUrl }}</p>
                        </div>

                        <div v-if="row.outcome !== 'ok'" class="st-detail-block st-detail-block--err">
                          <div class="st-detail-block-head">
                            <span class="st-detail-label st-detail-label--err">
                              {{ t("错误详情") }} · {{ errorKindLabel(row.errorKind) }}
                            </span>
                            <button
                              type="button"
                              class="st-detail-copy-btn st-detail-copy-btn--err"
                              :class="{ 'is-copied': isCopied(`agg-log-err:${row.id}`) }"
                              @click="copyError(row)"
                            >
                              <Check v-if="isCopied(`agg-log-err:${row.id}`)" class="h-3.5 w-3.5" />
                              <Copy v-else class="h-3.5 w-3.5" />
                              <span>{{ isCopied(`agg-log-err:${row.id}`) ? t("已复制") : t("复制错误") }}</span>
                            </button>
                          </div>
                          <p class="st-detail-err-text">{{ row.errorDetail || t("未知错误") }}</p>
                        </div>
                      </div>
                    </td>
                  </tr>
                </template>
              </tbody>
            </table>
          </div>
        </div>

        <!-- Mobile & tablet cards (<=1023px) -->
        <div class="st-agg-mobile">
          <article
            v-for="row in items"
            :key="row.id"
            class="st-agg-card"
          >
            <!-- Row 1: time + outcome pill -->
            <div class="st-card-head">
              <span class="mono st-card-time" :title="formatFullTime(row.ts)">
                {{ formatTime(row.ts) }}
              </span>
              <span
                class="st-pill st-pill--compact"
                :class="row.outcome === 'ok' ? 'st-pill--ok' : 'st-pill--danger'"
              >
                {{ row.outcome === "ok" ? t("成功") : t("失败") }}
              </span>
            </div>

            <!-- Row 2: endpoint / attempt / HTTP / duration / nodes compact -->
            <div class="st-card-meta">
              <span
                class="st-pill st-pill--compact"
                :class="row.endpointKind === 'internal' ? 'st-pill--accent' : ''"
              >
                {{ endpointLabel(row.endpointKind) }}
              </span>
              <span class="mono st-card-metric">#{{ row.attempt }}</span>
              <span class="mono st-card-metric">{{ t("HTTP") }} {{ row.httpStatus ?? "—" }}</span>
              <span class="mono st-card-metric">{{ row.durationMs }} ms</span>
              <span v-if="row.outcome === 'ok'" class="mono st-card-metric">
                {{ t("节点") }} {{ row.nodeCount }}
              </span>
              <span v-if="row.outcome === 'ok' && row.responseBytes > 0" class="mono st-card-metric">
                {{ formatBytes(row.responseBytes) }}
              </span>
            </div>

            <!-- Full wrapped URL (tap to copy) -->
            <div v-if="row.maskedUrl" class="st-card-url-section">
              <button
                type="button"
                class="st-card-url-tap"
                :class="{ 'is-copied': isCopied(`agg-log-url:${row.id}`) }"
                :aria-label="t('复制地址')"
                @click="copyUrl(row)"
              >
                <span class="st-card-url-head">
                  <span class="st-card-url-label">{{ t("请求地址") }}</span>
                  <span class="st-card-url-copy-tag">
                    <Check v-if="isCopied(`agg-log-url:${row.id}`)" class="h-3.5 w-3.5" />
                    <Copy v-else class="h-3.5 w-3.5" />
                    <span>{{ isCopied(`agg-log-url:${row.id}`) ? t("已复制") : t("复制地址") }}</span>
                  </span>
                </span>
                <span class="mono st-card-url-text">{{ row.maskedUrl }}</span>
              </button>
            </div>

            <!-- Full wrapped error detail -->
            <div v-if="row.outcome !== 'ok'" class="st-card-err-box">
              <div class="st-card-err-head">
                <span class="st-card-err-kind">{{ errorKindLabel(row.errorKind) }}</span>
                <button
                  type="button"
                  class="st-card-err-copy"
                  :class="{ 'is-copied': isCopied(`agg-log-err:${row.id}`) }"
                  @click="copyError(row)"
                >
                  <Check v-if="isCopied(`agg-log-err:${row.id}`)" class="h-3.5 w-3.5" />
                  <Copy v-else class="h-3.5 w-3.5" />
                  <span>{{ isCopied(`agg-log-err:${row.id}`) ? t("已复制") : t("复制错误") }}</span>
                </button>
              </div>
              <p class="st-card-err-text">{{ row.errorDetail || t("未知错误") }}</p>
            </div>
          </article>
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
                ? t("加载中...")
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
  gap: 12px;
  min-height: 0;
  flex: 1;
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

/* Desktop table (>1023px) */
.st-agg-desktop {
  display: none;
}

@media (min-width: 1024px) {
  .st-agg-desktop {
    display: flex;
    flex: 1;
    min-height: 0;
    flex-direction: column;
  }
}

.st-agg-table-wrap {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-surface);
}

.st-agg-table {
  width: 100%;
  table-layout: fixed;
  border-collapse: collapse;
  text-align: left;
  font-size: 12px;
}

.st-col-time {
  width: 104px;
}
.st-col-outcome {
  width: 66px;
}
.st-col-endpoint {
  width: 66px;
}
.st-col-attempt {
  width: 52px;
}
.st-col-http {
  width: 58px;
}
.st-col-duration {
  width: 74px;
}
.st-col-detail {
  width: auto;
}
.st-col-action {
  width: 108px;
}

.st-agg-table thead th {
  position: sticky;
  top: 0;
  z-index: 2;
  padding: 10px 8px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}

.st-agg-table thead th:first-child,
.st-agg-row td:first-child {
  padding-left: 12px;
}

.st-agg-table thead th:last-child,
.st-agg-row td:last-child {
  padding-right: 12px;
}

.st-th-action {
  text-align: right;
}

.st-agg-row td {
  padding: 10px 8px;
  border-bottom: 1px solid var(--st-line);
  vertical-align: middle;
}

.st-agg-row:hover {
  background: var(--st-bg-soft);
}

.st-agg-row.is-expanded {
  background: var(--st-bg-soft);
}

.st-agg-row.is-expanded td {
  border-bottom-color: transparent;
}

.st-td-muted {
  color: var(--st-ink-2);
  font-size: 11.5px;
  white-space: nowrap;
}

.st-td-summary {
  cursor: pointer;
  overflow: hidden;
}

.st-summary-line {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.st-summary-line--err {
  color: var(--st-danger);
}

.st-summary-kind {
  flex: none;
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}

.st-summary-text {
  min-width: 0;
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
}

.st-summary-url {
  min-width: 0;
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11.5px;
  color: var(--st-ink-2);
}

.st-summary-meta {
  flex: none;
  font-size: 11px;
  color: var(--st-ink-3);
  white-space: nowrap;
}

.st-td-action {
  text-align: right;
}

.st-row-actions {
  display: inline-flex;
  align-items: center;
  justify-content: flex-end;
  gap: 6px;
}

.st-log-icon-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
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
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
  transition: border-color 140ms ease, color 140ms ease, background-color 140ms ease;
}

.st-log-expand-btn:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

/* Inline expanded detail panel */
.st-agg-detail-row {
  background: var(--st-bg-soft);
}

.st-agg-detail-cell {
  padding: 0 12px 12px;
  border-bottom: 1px solid var(--st-line);
}

.st-agg-detail-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}

.st-detail-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 16px;
  font-size: 11.5px;
  color: var(--st-ink-2);
}

.st-detail-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.st-detail-chip-label {
  color: var(--st-ink-3);
}

.st-detail-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-surface);
}

.st-detail-block--err {
  border-color: color-mix(in srgb, var(--st-danger) 30%, var(--st-line));
  background: var(--st-danger-soft);
}

.st-detail-block-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.st-detail-label {
  font-size: 11px;
  font-weight: 600;
  color: var(--st-ink-3);
}

.st-detail-label--err {
  color: var(--st-danger);
}

.st-detail-copy-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 26px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 500;
  cursor: pointer;
}

.st-detail-copy-btn:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.st-detail-copy-btn--err {
  border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
  background: var(--st-surface);
  color: var(--st-danger);
}

.st-detail-copy-btn.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-detail-url {
  margin: 0;
  font-size: 11.5px;
  line-height: 1.55;
  color: var(--st-ink);
  word-break: break-all;
  overflow-wrap: anywhere;
}

.st-detail-err-text {
  margin: 0;
  font-size: 12px;
  line-height: 1.55;
  color: var(--st-danger);
  word-break: break-all;
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}

/* Mobile & tablet cards (<=1023px) */
.st-agg-mobile {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

@media (min-width: 640px) and (max-width: 1023px) {
  .st-agg-mobile {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding-right: 2px;
  }
}

@media (min-width: 1024px) {
  .st-agg-mobile {
    display: none;
  }
}

.st-agg-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-surface);
}

.st-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.st-card-time {
  font-size: 12px;
  font-weight: 500;
  color: var(--st-ink-2);
}

.st-card-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
}

.st-card-metric {
  display: inline-flex;
  align-items: center;
  padding: 2px 6px;
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.4;
}

.st-card-url-section {
  display: flex;
  flex-direction: column;
}

.st-card-url-tap {
  display: flex;
  flex-direction: column;
  gap: 6px;
  width: 100%;
  padding: 8px 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  text-align: left;
  cursor: pointer;
  transition: border-color 140ms ease, background-color 140ms ease;
}

.st-card-url-tap:active {
  border-color: var(--st-line-2);
}

.st-card-url-tap.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
}

.st-card-url-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.st-card-url-label {
  font-size: 11px;
  font-weight: 600;
  color: var(--st-ink-3);
}

.st-card-url-copy-tag {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 11px;
  font-weight: 500;
  color: var(--st-ink-2);
}

.st-card-url-tap.is-copied .st-card-url-copy-tag {
  color: var(--st-ok);
}

.st-card-url-text {
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--st-ink);
  word-break: break-all;
  overflow-wrap: anywhere;
}

.st-card-err-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 28%, var(--st-line));
  border-radius: 8px;
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.st-card-err-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.st-card-err-kind {
  font-size: 12px;
  font-weight: 600;
}

.st-card-err-copy {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-height: 36px;
  padding: 0 10px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 30%, var(--st-line));
  border-radius: 8px;
  background: var(--st-surface);
  color: var(--st-danger);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
}

.st-card-err-copy.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-card-err-text {
  margin: 0;
  font-size: 12px;
  line-height: 1.55;
  word-break: break-all;
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}

/* Fixed footer */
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
