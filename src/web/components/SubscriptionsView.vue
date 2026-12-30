<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { BlacklistType, SubscriptionInsight } from "@shared/types";
import { Check, ChevronRight, Copy, Eye, Gauge, RefreshCw, Search, ShieldBan } from "lucide-vue-next";
import { computed, onMounted, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatBytes, formatShortTime, formatTime, formatTimeWindow } from "../format";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import type { DataTableColumn } from "./ui/dataTable";
import { useTableColumns } from "../tableColumns";
import { useTablePageSize } from "../tablePageSize";
import TableColumnFilter from "./ui/TableColumnFilter.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiButton from "./ui/UiButton.vue";

defineProps<{
  activeSubscriptionKey?: string | null;
}>();

const emit = defineEmits<{
  openDetail: [item: SubscriptionInsight];
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();

const items = ref<SubscriptionInsight[]>([]);
const urlDialogItem = ref<SubscriptionInsight | null>(null);
const urlDialogOpen = ref(false);

function displayTitle(item: SubscriptionInsight): string {
  return item.subId || item.subUrls[0] || item.domains[0] || t("subscriptions.unknownSubscription");
}

const subscriptionColumnsAll = computed<DataTableColumn<SubscriptionInsight>[]>(() => [
  {
    key: "sub",
    label: t("subscriptions.subscriptionDomain"),
    fixed: "left",
    tdClass: "min-w-0 align-middle",
    minWidth: 200,
    mobileMinWidth: 144,
    tabletMinWidth: 168,
    maxWidth: 300,
    grow: 1.0,
  },
  {
    key: "url",
    label: t("common.subscriptionUrl"),
    minWidth: 216,
    tabletMinWidth: 150,
    grow: 2.6,
    tdClass: "min-w-0 align-middle",
  },
  {
    key: "traffic",
    label: t("subscriptions.trafficUsage"),
    tdClass: "st-sub-traffic min-w-[90px] sm:min-w-[130px]",
    width: 148,
    mobileWidth: 94,
    tabletWidth: 132,
    maxWidth: 190,
    grow: 0.35,
  },
  {
    key: "expire",
    label: t("admin.expiryTime"),
    tdClass: "whitespace-nowrap",
    width: 144,
    mobileWidth: 104,
    tabletWidth: 132,
    maxWidth: 160,
    grow: 0.12,
  },
  {
    key: "requests",
    label: t("admin.requests"),
    tdClass: "mono whitespace-nowrap text-ink",
    width: 86,
    tabletWidth: 80,
    maxWidth: 96,
    grow: 0.05,
  },
  {
    key: "nodes",
    label: t("admin.nodes"),
    tdClass: "mono whitespace-nowrap text-ink",
    width: 68,
    tabletWidth: 64,
    maxWidth: 78,
    grow: 0.05,
    defaultHidden: true,
  },
  {
    key: "lastSeen",
    label: t("subscriptions.lastSeen"),
    tdClass: "mono whitespace-nowrap text-[11.5px] text-ink-3",
    width: 124,
    tabletWidth: 112,
    maxWidth: 142,
    grow: 0.1,
    defaultHidden: true,
  },
  {
    key: "actions",
    label: t("admin.actions"),
    align: "right",
    fixed: "right",
    tdClass: "whitespace-nowrap",
    width: 172,
    tabletWidth: 160,
    maxWidth: 180,
    grow: 0.04,
  },
]);

const {
  visibleColumns: subscriptionColumns,
  hiddenColumns: subscriptionHiddenColumns,
  toggleColumn: toggleSubscriptionColumn,
  resetColumns: resetSubscriptionColumns,
  isDefaultColumns: subscriptionColumnsDefault,
} = useTableColumns("subscriptions", subscriptionColumnsAll);

const loading = ref(true);
const ready = ref(false);
const query = ref("");
const statusFilter = ref("all");
const sortBy = ref("recent");
const STATUS_OPTIONS = computed(() => [
  { value: "all", label: t("admin.allStatuses") },
  { value: "expiring", label: t("subscriptions.expiringWithin7Days") },
  { value: "expired", label: t("admin.expired") },
  { value: "lowTraffic", label: t("subscriptions.lowTraffic") },
]);
const SORT_OPTIONS = computed(() => [
  { value: "recent", label: t("subscriptions.lastSeen") },
  { value: "expire", label: t("subscriptions.expiringSoonestFirst") },
  { value: "traffic", label: t("subscriptions.highestTrafficUsage") },
  { value: "requests", label: t("subscriptions.mostRequests") },
]);
const SUBSCRIPTION_LIMIT = 500;
const DAY_MS = 86_400_000;
const hours = ref(24 * 30);
const HOURS_OPTIONS = computed(() => [
  { value: "24", label: t("admin.last24Hours") },
  { value: "168", label: t("admin.last7Days") },
  { value: "720", label: t("admin.last30Days") },
]);
const hoursValue = computed({
  get: () => String(hours.value),
  set: (value: string) => {
    hours.value = Number(value);
  },
});
const hoursLabel = computed(() => formatTimeWindow(hours.value));

function trafficRatio(item: SubscriptionInsight): number {
  if (item.total == null || item.total <= 0) return -1;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return used / item.total;
}

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  const now = Date.now();
  const result = items.value.filter((item) => {
    if (
      q &&
      !item.subId.toLowerCase().includes(q) &&
      !item.domains.some((d) => d.toLowerCase().includes(q)) &&
      !item.subUrls.some((u) => u.toLowerCase().includes(q))
    ) {
      return false;
    }
    if (statusFilter.value === "expiring") {
      if (item.expire == null || item.expire <= 0) return false;
      const left = item.expire * 1000 - now;
      return left > 0 && left <= 7 * DAY_MS;
    }
    if (statusFilter.value === "expired") {
      return item.expire != null && item.expire > 0 && item.expire * 1000 <= now;
    }
    if (statusFilter.value === "lowTraffic") {
      return trafficRatio(item) >= 0.8;
    }
    return true;
  });
  const sorted = [...result];
  if (sortBy.value === "expire") {
    const expireKey = (item: SubscriptionInsight) =>
      item.expire != null && item.expire > 0 ? item.expire : Number.MAX_SAFE_INTEGER;
    sorted.sort((a, b) => expireKey(a) - expireKey(b) || b.lastSeen - a.lastSeen);
  } else if (sortBy.value === "traffic") {
    sorted.sort((a, b) => {
      const ar = trafficRatio(a);
      const br = trafficRatio(b);
      if (ar < 0 && br < 0) return b.requests - a.requests || b.lastSeen - a.lastSeen;
      if (ar < 0) return 1;
      if (br < 0) return -1;
      return br - ar || b.requests - a.requests;
    });
  } else if (sortBy.value === "requests") {
    sorted.sort((a, b) => b.requests - a.requests || b.lastSeen - a.lastSeen);
  } else {
    sorted.sort((a, b) => b.lastSeen - a.lastSeen);
  }
  return sorted;
});

const page = ref(1);
const pageSize = useTablePageSize();
const pageCount = computed(() => Math.max(1, Math.ceil(filtered.value.length / Math.max(1, pageSize.value))));
const paged = computed(() => {
  const current = Math.min(Math.max(1, page.value), pageCount.value);
  const start = (current - 1) * pageSize.value;
  return filtered.value.slice(start, start + pageSize.value);
});

watch([query, statusFilter, sortBy, hoursValue], () => {
  page.value = 1;
});
watch(pageCount, (count) => {
  if (page.value > count) page.value = count;
});
function onPageSizeChange(next: number) {
  pageSize.value = next;
  page.value = 1;
}

const summary = computed(() => {
  const now = Date.now();
  let expiringSoon = 0;
  let expired = 0;
  let requests = 0;
  let withTraffic = 0;
  for (const item of items.value) {
    requests += item.requests;
    if (item.total != null && item.total > 0) withTraffic += 1;
    if (item.expire != null && item.expire > 0) {
      const ms = item.expire * 1000 - now;
      if (ms <= 0) expired += 1;
      else if (ms <= 7 * 86_400_000) expiringSoon += 1;
    }
  }
  return {
    total: items.value.length,
    expiringSoon,
    expired,
    requests,
    withTraffic,
    limited: items.value.length >= SUBSCRIPTION_LIMIT,
  };
});

function expiryMeta(expire: number | null): { label: string; className: string } {
  if (!expire || expire <= 0) return { label: t("common.unknown"), className: "" };
  const diff = expire * 1000 - Date.now();
  if (diff <= 0) return { label: t("admin.expired"), className: "st-pill--danger" };
  if (diff < DAY_MS) return { label: t("admin.lessThan1Day"), className: "st-pill--warn" };
  if (diff <= 7 * DAY_MS) {
    return {
      label: t("admin.expiresCountDay", { count: Math.ceil(diff / DAY_MS) }),
      className: "st-pill--warn",
    };
  }
  return {
    label: new Date(expire * 1000).toLocaleDateString(localeTag()),
    className: "st-pill--ok",
  };
}

const hasActiveFilter = computed(() => Boolean(query.value.trim()) || statusFilter.value !== "all");
const emptyTitle = computed(() => (hasActiveFilter.value ? t("subscriptions.noMatchingSubscriptions") : t("subscriptions.noSubscriptionData")));
const emptyDesc = computed(() => {
  if (query.value.trim()) return t("subscriptions.tryDifferentSubscriptionIdUrlDomain");
  if (statusFilter.value !== "all") return t("subscriptions.noResultsCurrentFiltersTryAnother");
  return t("subscriptions.confirmedRequestsHint");
});

function trafficInfo(item: SubscriptionInsight) {
  const has = item.total != null && item.total > 0;
  if (!has) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  const percent = Math.max(0, Math.min(100, Math.round((used / (item.total ?? 1)) * 100)));
  return { used, total: item.total ?? 0, percent };
}

function trafficTone(item: SubscriptionInsight): string {
  const percent = trafficInfo(item)?.percent ?? 0;
  return percent >= 90 ? "bg-danger" : percent >= 70 ? "bg-warn" : "bg-brand-text";
}

function firstUrl(item: SubscriptionInsight): string {
  return item.subUrls[0] ?? "";
}

function openUrlDialog(item: SubscriptionInsight) {
  urlDialogItem.value = item;
  urlDialogOpen.value = true;
}

function closeUrlDialog() {
  urlDialogOpen.value = false;
}

function onUrlDialogClosed() {
  if (!urlDialogOpen.value) urlDialogItem.value = null;
}

function banPayloadFor(item: SubscriptionInsight): { type: BlacklistType; pattern: string } | null {
  if (item.subId) return { type: "sub_id", pattern: item.subId };
  if (item.subUrls[0]) return { type: "url", pattern: item.subUrls[0] };
  if (item.domains[0]) return { type: "domain", pattern: item.domains[0] };
  return null;
}

function banInsight(
  item: SubscriptionInsight,
  reason = t("subscriptions.subscriptionInsightsId", { id: displayTitle(item) }),
) {
  const payload = banPayloadFor(item);
  if (!payload) return;
  emit("quickBan", { ...payload, reason });
}

function banUrlFromDialog(url: string) {
  if (!urlDialogItem.value) return;
  emit("quickBan", {
    type: "url",
    pattern: url,
    reason: t("subscriptions.subscriptionInsightsId", { id: displayTitle(urlDialogItem.value) }),
  });
}

async function copyText(text: string, key = "") {
  try {
    await copyToClipboard(text);
    if (key) markCopied(key);
    emit("notify", t("admin.copiedClipboard"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

let loadSeq = 0;

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const result = await api.subscriptions(hours.value, SUBSCRIPTION_LIMIT);
    if (seq === loadSeq) {
      items.value = result;
      if (urlDialogOpen.value && urlDialogItem.value) {
        const prev = urlDialogItem.value;
        const refreshed =
          result.find((entry) => prev.latestLogId > 0 && entry.latestLogId === prev.latestLogId) ??
          result.find((entry) => entry.key === prev.key) ??
          result.find(
            (entry) =>
              entry.domains[0] &&
              entry.domains[0] === prev.domains[0] &&
              entry.requests === prev.requests &&
              entry.subUrls.length === prev.subUrls.length,
          );
        if (refreshed) urlDialogItem.value = refreshed;
      }
    }
  } catch (err) {
    if (seq === loadSeq) {
      emit(
        "notify",
        t("subscriptions.failedLoadSubscriptionInsightsReason", {
          reason: err instanceof Error ? err.message : t("common.unknownError"),
        }),
        "err",
      );
    }
  } finally {
    if (seq === loadSeq) {
      loading.value = false;
      ready.value = true;
    }
  }
}

watch(hours, () => {
  void load();
});

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="st-page st-page--fill st-page--list">
    <UiPageLoading v-if="!ready" :label="t('subscriptions.loadingSubscriptionInsights')" />
    <template v-else>
    <section class="st-card st-stats-card" :aria-label="t('subscriptions.subscriptionOverviewMetrics')">
      <div class="st-stats-grid">
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("subscriptions.totalSubscriptions") }}</p>
          <p class="st-stat-value">{{ summary.total }}</p>
          <p class="st-stat-meta">
            {{
              summary.limited
                ? t("subscriptions.recentConfirmed", {
                    range: hoursLabel,
                    count: SUBSCRIPTION_LIMIT,
                  })
                : t("subscriptions.confirmedSubscriptionsRange", { range: hoursLabel })
            }}
          </p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("subscriptions.expiryAlerts") }}</p>
          <p class="st-stat-value">
            {{ summary.expiringSoon }}
            <span class="st-stat-value__unit">/ {{ summary.expired }}</span>
          </p>
          <p class="st-stat-meta">{{ t("subscriptions.expiringWithin7DaysExpired") }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("subscriptions.totalRequests") }}</p>
          <p class="st-stat-value">{{ summary.requests.toLocaleString() }}</p>
          <p class="st-stat-meta">{{ t("subscriptions.confirmedSubscriptionRequests") }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">
            <span class="sm:hidden">{{ t("subscriptions.hasTraffic") }}</span>
            <span class="hidden sm:inline">{{ t("subscriptions.trafficDataAvailable") }}</span>
          </p>
          <p class="st-stat-value">{{ summary.withTraffic }}</p>
          <p class="st-stat-meta">{{ t("subscriptions.subscriptionsReadableTrafficUsage") }}</p>
        </div>
      </div>
    </section>

    <div class="st-card st-toolbar-card">
      <div class="st-subs-filters flex flex-wrap items-end gap-2">
        <label class="st-filter-field min-w-0 flex-1 sm:min-w-[200px]">
          <span class="st-filter-label">{{ t("subscriptions.searchSubscriptions") }}</span>
          <el-input v-model="query" :placeholder="t('subscriptions.subscriptionIdUrlDomain')" clearable>
            <template #prefix>
              <Search class="h-3.5 w-3.5" />
            </template>
          </el-input>
        </label>
        <div class="st-filter-field w-full sm:w-[136px] sm:shrink-0">
          <span class="st-filter-label">{{ t("admin.status") }}</span>
          <UiSelect v-model="statusFilter" :options="STATUS_OPTIONS" :aria-label="t('subscriptions.filterSubscriptionStatus')" />
        </div>
        <div class="st-filter-field w-full sm:w-[164px] sm:shrink-0">
          <span class="st-filter-label">{{ t("subscriptions.sort") }}</span>
          <UiSelect v-model="sortBy" :options="SORT_OPTIONS" :aria-label="t('subscriptions.sortSubscriptions')" />
        </div>
        <div class="st-filter-field w-full sm:w-[142px] sm:shrink-0">
          <span class="st-filter-label">{{ t("admin.timeRange") }}</span>
          <UiSelect v-model="hoursValue" :options="HOURS_OPTIONS" :aria-label="t('admin.timeRange')" />
        </div>
        <div class="st-subs-actions flex w-full items-center gap-2 sm:contents">
          <TableColumnFilter
            :columns="subscriptionColumnsAll"
            :hidden="subscriptionHiddenColumns"
            :is-default="subscriptionColumnsDefault"
            @toggle="toggleSubscriptionColumn"
            @reset="resetSubscriptionColumns"
          />
          <UiButton
            :disabled="loading"
            @click="load"
            variant="quiet"
            size="sm"
            class="min-w-0 flex-1 sm:flex-none sm:shrink-0"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            {{ t("admin.refresh") }}
          </UiButton>
        </div>
      </div>
    </div>

    <div class="st-card st-table-card overflow-hidden">
      <DataTable
        :columns="subscriptionColumns"
        :rows="paged"
        :row-key="(row) => row.key"
        :label="t('admin.subscriptionInsights')"
        :loading="loading && items.length === 0"
        :skeleton-rows="5"
        :empty="!loading && filtered.length === 0"
        fill
        clickable-rows
        :active-row-key="activeSubscriptionKey ?? null"
        @row-click="emit('openDetail', $event)"
      >
        <template #cell-sub="{ row: item }">
          <div class="min-w-0">
            <span class="st-table-primary mono block truncate" :title="displayTitle(item)">
              {{ displayTitle(item) }}
            </span>
            <div
              v-if="item.domains.length > 0"
              class="st-table-secondary mono truncate"
              :title="item.domains.join(' · ')"
            >
              {{ item.domains.slice(0, 2).join(" · ") }}
            </div>
          </div>
        </template>
        <template #cell-url="{ row: item }">
          <div v-if="item.subUrls.length > 0" class="min-w-0">
            <span
              class="mono block truncate text-[11.5px] leading-relaxed text-ink"
              :title="item.subUrls.join('\n')"
            >
              {{ firstUrl(item) }}
            </span>
            <button
              v-if="item.subUrls.length > 1"
              type="button"
              class="st-table-link mt-0.5"
              :title="t('subscriptions.viewAllCountSubscriptionUrls', { count: item.subUrls.length })"
              @click.stop="openUrlDialog(item)"
            >
              {{ t("subscriptions.viewAllCountAddresses", { count: item.subUrls.length }) }}
              <ChevronRight class="h-3 w-3" aria-hidden="true" />
            </button>
          </div>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #head-nodes>
          <span :title="t('subscriptions.nodeStatsHint')">{{ t("admin.nodes") }}</span>
        </template>
        <template #cell-requests="{ row: item }">{{ item.requests }}</template>
        <template #cell-nodes="{ row: item }">
          <span v-if="item.nodeCount != null" :title="t('subscriptions.latestNodeCount')">{{ item.nodeCount }}</span>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-traffic="{ row: item }">
          <template v-if="trafficInfo(item)">
            <div class="st-sub-traffic-text mono text-[11px] whitespace-nowrap text-ink-3">
              <span>{{ formatBytes(trafficInfo(item)!.used) }}</span>
              <span class="st-sub-traffic-sep"> / </span>
              <span class="st-sub-traffic-total">{{ formatBytes(trafficInfo(item)!.total) }}</span>
            </div>
            <div class="mt-1.5 flex items-center gap-1.5">
              <div class="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-sink">
                <div
                  class="h-full rounded-full transition-[width]"
                  :class="trafficTone(item)"
                  :style="{ width: trafficInfo(item)!.percent + '%' }"
                />
              </div>
              <span class="mono shrink-0 text-[11px] text-ink-3">{{ trafficInfo(item)!.percent }}%</span>
            </div>
          </template>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-expire="{ row: item }">
          <el-tag
            class="st-pill"
            :class="expiryMeta(item.expire).className"
            :title="expiryMeta(item.expire).label"
          >
            {{ expiryMeta(item.expire).label }}
          </el-tag>
        </template>
        <template #cell-lastSeen="{ row: item }">
          <span class="mono whitespace-nowrap" :title="formatTime(item.lastSeen)">{{ formatShortTime(item.lastSeen) }}</span>
        </template>
        <template #cell-actions="{ row: item }">
          <div class="st-table-cell-actions">
            <UiButton
              variant="ghost"
              size="sm"
              :title="t('admin.viewSubscriptionDetails')"
              :aria-label="t('admin.viewSubscriptionDetails')"
              @click.stop="emit('openDetail', item)"
            >
              <Eye class="h-3.5 w-3.5" />
              {{ t("admin.details") }}
            </UiButton>
            <UiButton
              v-if="banPayloadFor(item)"
              variant="danger-quiet"
              size="sm"
              :title="t('subscriptions.addSubscriptionBlacklist')"
              :aria-label="t('subscriptions.addSubscriptionBlacklist')"
              @click.stop="banInsight(item)"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              {{ t("admin.block") }}
            </UiButton>
          </div>
        </template>
        <template #mobile="{ row: item }">
          <MobileCard
            clickable
            :active="activeSubscriptionKey === item.key"
            :aria-label="t('admin.viewSubscriptionDetails')"
            @click="emit('openDetail', item)"
          >
            <template #title>
              <span class="st-mcard-primary break-all">{{ displayTitle(item) }}</span>
              <el-tag class="st-pill shrink-0" :class="expiryMeta(item.expire).className">
                {{ expiryMeta(item.expire).label }}
              </el-tag>
            </template>
            <template #aside>
              <ChevronRight class="h-4 w-4 shrink-0" aria-hidden="true" />
            </template>
            <template #subtitle>
              <span class="block truncate" :title="item.domains.join(' · ') || firstUrl(item)">
                {{ item.domains.join(" · ") || firstUrl(item) || "—" }}
              </span>
            </template>
            <div v-if="trafficInfo(item)" class="st-mcard-progress">
              <div class="st-mcard-progress__head">
                <span class="mono text-ink-2">
                  {{ formatBytes(trafficInfo(item)!.used) }} / {{ formatBytes(trafficInfo(item)!.total) }}
                </span>
                <span class="mono">{{ trafficInfo(item)!.percent }}%</span>
              </div>
              <div class="st-mcard-progress__track">
                <span
                  class="st-mcard-progress__bar"
                  :class="trafficTone(item)"
                  :style="{ width: trafficInfo(item)!.percent + '%' }"
                />
              </div>
            </div>
            <span v-else class="text-[12px] text-ink-3">{{ t("subscriptions.noTrafficData") }}</span>
            <div class="st-mcard-facts">
              <span class="st-mcard-facts__item">{{ t("admin.requests") }} <span class="mono">{{ item.requests.toLocaleString() }}</span></span>
              <span class="st-mcard-facts__item">{{ t("admin.nodes") }} <span class="mono">{{ item.nodeCount ?? "—" }}</span></span>
              <span class="st-mcard-facts__item">{{ t("admin.last") }} <span class="mono">{{ formatShortTime(item.lastSeen) }}</span></span>
            </div>
            <template #footer>
              <div class="st-mcard-actions st-mcard-actions--end">
                <UiButton
                  v-if="banPayloadFor(item)"
                  variant="danger-quiet"
                  size="sm"
                  @click.stop="banInsight(item)"
                >
                  <ShieldBan class="h-3.5 w-3.5" />
                  {{ t("admin.addBlacklist") }}
                </UiButton>
              </div>
            </template>
          </MobileCard>
        </template>
        <template #empty>
          <EmptyState :icon="Gauge" :title="emptyTitle" :description="emptyDesc" />
        </template>
      </DataTable>
      <UiPagination
        :total="filtered.length"
        :page="page"
        :page-size="pageSize"
        :unit="t('subscriptions.subscriptions')"
        :disabled="loading"
        @update:page="page = $event"
        @update:page-size="onPageSizeChange"
      />
    </div>

    <UiDialog
      :open="urlDialogOpen"
      :title="t('common.subscriptionUrl')"
      :description="urlDialogItem ? t('subscriptions.subscriptionIdCountUrls', { id: displayTitle(urlDialogItem), count: urlDialogItem.subUrls.length }) : undefined"
      size="xl"
      @update:open="(open) => (open ? (urlDialogOpen = true) : closeUrlDialog())"
      @closed="onUrlDialogClosed"
    >
      <div v-if="urlDialogItem" class="space-y-2.5">
        <div
          v-for="u in urlDialogItem.subUrls"
          :key="u"
          class="rounded-field border border-line bg-soft p-3"
        >
          <div class="mono break-all text-[11px] leading-relaxed text-ink">{{ u }}</div>
          <div class="mt-2 flex flex-wrap items-center gap-1">
            <UiButton
              @click="copyText(u, `url:${u}`)"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[0.72rem]"
              :class="{ 'is-copied': isCopied(`url:${u}`) }"
            >
              <Check v-if="isCopied(`url:${u}`)" class="h-3 w-3" />
              <Copy v-else class="h-3 w-3" />
              {{ isCopied(`url:${u}`) ? t("common.copied") : t("admin.copyUrl") }}
            </UiButton>
            <UiButton
              @click="banUrlFromDialog(u)"
              variant="ghost"
              size="sm"
              class="h-7 px-2 text-[0.72rem] hover:text-danger"
            >
              <ShieldBan class="h-3 w-3" /> {{ t("admin.addBlacklist") }}
            </UiButton>
          </div>
        </div>
      </div>
    </UiDialog>

    </template>
  </div>
</template>
