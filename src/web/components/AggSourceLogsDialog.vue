<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggSourceRefreshLogItem, AggSourceView } from "@shared/types";
import { Check, Copy, FileText, RefreshCw } from "lucide-vue-next";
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

async function fetchLogs(append = false) {
  if (!props.source) return;
  const seq = ++reqSeq;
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

async function copyError(item: AggSourceRefreshLogItem) {
  const detail = item.errorDetail || item.maskedUrl;
  if (!detail) return;
  try {
    await copyToClipboard(detail);
    markCopied(`agg-log:${item.id}`);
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
    size="lg"
    @update:open="(v) => emit('update:open', v)"
  >
    <div class="space-y-3">
      <!-- Toolbar -->
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-field border border-line bg-bg px-3 py-2">
        <div class="flex flex-wrap items-center gap-2 text-[12px]">
          <span class="st-pill st-pill--compact st-pill--neutral">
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
        class="rounded-field border border-danger/30 bg-danger-soft px-3 py-2 text-[12px] text-danger"
      >
        {{ loadError }}
      </div>

      <!-- Loading -->
      <div v-if="loading && items.length === 0" class="py-10 text-center text-[13px] text-ink-3">
        {{ t("正在加载抓取日志...") }}
      </div>

      <!-- Empty -->
      <EmptyState
        v-else-if="items.length === 0"
        :icon="FileText"
        :title="failedOnly ? t('暂无失败记录') : t('暂无抓取日志')"
        :description="
          failedOnly
            ? t('最近抓取记录均未发生错误，可关闭「只看失败」查看全部历史。')
            : t('刷新该订阅源后，这里会记录每次尝试的端点、耗时、状态码与错误详情。')
        "
      />

      <!-- Desktop compact table -->
      <div v-else>
        <div class="hidden overflow-x-auto rounded-field border border-line md:block">
          <table class="w-full border-collapse text-left text-[12px]">
            <thead class="bg-bg text-[11px] font-medium text-ink-3">
              <tr class="border-b border-line">
                <th class="px-2.5 py-2 whitespace-nowrap">{{ t("时间") }}</th>
                <th class="px-2 py-2 whitespace-nowrap">{{ t("结果") }}</th>
                <th class="px-2 py-2 whitespace-nowrap">{{ t("端点") }}</th>
                <th class="px-2 py-2 whitespace-nowrap">{{ t("尝试") }}</th>
                <th class="px-2 py-2 whitespace-nowrap">{{ t("HTTP") }}</th>
                <th class="px-2 py-2 whitespace-nowrap">{{ t("耗时") }}</th>
                <th class="px-2 py-2 whitespace-nowrap">{{ t("节点") }}</th>
                <th class="px-2.5 py-2">{{ t("详情 / 错误") }}</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-line">
              <tr
                v-for="row in items"
                :key="row.id"
                class="align-top transition-colors hover:bg-bg/70"
              >
                <td
                  class="mono px-2.5 py-2 whitespace-nowrap text-[11.5px] text-ink-2"
                  :title="formatFullTime(row.ts)"
                >
                  {{ formatTime(row.ts) }}
                </td>
                <td class="px-2 py-2 whitespace-nowrap">
                  <span
                    class="st-pill st-pill--compact"
                    :class="row.outcome === 'ok' ? 'st-pill--ok' : 'st-pill--danger'"
                  >
                    {{ row.outcome === "ok" ? t("成功") : t("失败") }}
                  </span>
                </td>
                <td class="px-2 py-2 whitespace-nowrap">
                  <span
                    class="st-pill st-pill--compact"
                    :class="row.endpointKind === 'internal' ? 'st-pill--brand' : 'st-pill--neutral'"
                  >
                    {{ endpointLabel(row.endpointKind) }}
                  </span>
                </td>
                <td class="mono px-2 py-2 whitespace-nowrap text-ink-2">#{{ row.attempt }}</td>
                <td class="mono px-2 py-2 whitespace-nowrap text-ink-2">
                  {{ row.httpStatus ?? "—" }}
                </td>
                <td class="mono px-2 py-2 whitespace-nowrap text-ink-2">{{ row.durationMs }} ms</td>
                <td class="mono px-2 py-2 whitespace-nowrap text-ink-2">
                  {{ row.outcome === "ok" ? row.nodeCount : "—" }}
                </td>
                <td class="max-w-[260px] px-2.5 py-2">
                  <div v-if="row.outcome !== 'ok'" class="flex items-start gap-1.5">
                    <div class="min-w-0 flex-1 space-y-0.5">
                      <span class="inline-block text-[11px] font-medium text-danger">
                        {{ errorKindLabel(row.errorKind) }}
                      </span>
                      <p
                        class="line-clamp-2 break-all text-[11.5px] leading-snug text-danger"
                        :title="row.errorDetail"
                      >
                        {{ row.errorDetail || t("未知错误") }}
                      </p>
                    </div>
                    <button
                      type="button"
                      class="st-log-copy-btn"
                      :class="{ 'is-copied': isCopied(`agg-log:${row.id}`) }"
                      :title="isCopied(`agg-log:${row.id}`) ? t('已复制') : t('复制错误')"
                      :aria-label="isCopied(`agg-log:${row.id}`) ? t('已复制') : t('复制错误')"
                      @click="copyError(row)"
                    >
                      <Check v-if="isCopied(`agg-log:${row.id}`)" class="h-3.5 w-3.5" />
                      <Copy v-else class="h-3.5 w-3.5" />
                    </button>
                  </div>
                  <div v-else class="space-y-0.5">
                    <p class="mono truncate text-[11px] text-ink-3" :title="row.maskedUrl">
                      {{ row.maskedUrl || "—" }}
                    </p>
                    <span class="mono text-[10.5px] text-ink-3">
                      {{ formatBytes(row.responseBytes) }}
                    </span>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>

        <!-- Mobile card list -->
        <div class="space-y-2.5 md:hidden">
          <article
            v-for="row in items"
            :key="row.id"
            class="rounded-field border border-line bg-surface p-3"
          >
            <div class="flex items-center justify-between gap-2">
              <div class="flex flex-wrap items-center gap-1.5">
                <span
                  class="st-pill st-pill--compact"
                  :class="row.outcome === 'ok' ? 'st-pill--ok' : 'st-pill--danger'"
                >
                  {{ row.outcome === "ok" ? t("成功") : t("失败") }}
                </span>
                <span
                  class="st-pill st-pill--compact"
                  :class="row.endpointKind === 'internal' ? 'st-pill--brand' : 'st-pill--neutral'"
                >
                  {{ endpointLabel(row.endpointKind) }}
                </span>
                <span class="mono rounded bg-bg px-1.5 py-0.5 text-[11px] text-ink-2">
                  #{{ row.attempt }}
                </span>
              </div>
              <span class="mono shrink-0 text-[11px] text-ink-3" :title="formatFullTime(row.ts)">
                {{ formatTime(row.ts) }}
              </span>
            </div>

            <div class="mt-2 grid grid-cols-3 gap-2 rounded bg-bg px-2.5 py-1.5 text-[11px]">
              <div>
                <span class="text-ink-3">{{ t("HTTP") }}</span>
                <div class="mono font-medium text-ink">{{ row.httpStatus ?? "—" }}</div>
              </div>
              <div>
                <span class="text-ink-3">{{ t("耗时") }}</span>
                <div class="mono font-medium text-ink">{{ row.durationMs }} ms</div>
              </div>
              <div>
                <span class="text-ink-3">{{ t("节点") }}</span>
                <div class="mono font-medium text-ink">
                  {{ row.outcome === "ok" ? row.nodeCount : "—" }}
                </div>
              </div>
            </div>

            <div
              v-if="row.outcome !== 'ok'"
              class="mt-2 rounded bg-danger-soft px-2.5 py-2 text-[11.5px] text-danger"
            >
              <div class="flex items-center justify-between gap-2">
                <span class="font-medium">{{ errorKindLabel(row.errorKind) }}</span>
                <button
                  type="button"
                  class="inline-flex min-h-9 min-w-9 items-center justify-center gap-1 rounded border border-danger/30 bg-surface px-2.5 text-[11.5px] text-danger"
                  @click="copyError(row)"
                >
                  <Check v-if="isCopied(`agg-log:${row.id}`)" class="h-3.5 w-3.5" />
                  <Copy v-else class="h-3.5 w-3.5" />
                  {{ isCopied(`agg-log:${row.id}`) ? t("已复制") : t("复制错误") }}
                </button>
              </div>
              <p class="mt-1 break-all leading-relaxed">
                {{ row.errorDetail || t("未知错误") }}
              </p>
            </div>
            <p v-else-if="row.maskedUrl" class="mono mt-2 truncate text-[11px] text-ink-3">
              {{ row.maskedUrl }}
            </p>
          </article>
        </div>

        <!-- Load more -->
        <div v-if="hasMore" class="mt-3 flex justify-center">
          <UiButton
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
        </div>
      </div>
    </div>
  </UiDialog>
</template>

<style scoped>
.st-log-copy-btn {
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
}
.st-log-copy-btn.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
</style>
