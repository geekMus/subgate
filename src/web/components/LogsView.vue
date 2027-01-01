<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BackendView, BlacklistType, LogStorageStats, RequestLogRecord } from "@shared/types";
import {
  ChevronRight,
  Eye,
  Inbox,
  MapPin,
  RefreshCw,
  Search,
  ShieldBan,
  SlidersHorizontal,
  Trash2,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { ApiError, api, type LogQueryParams } from "../api";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import {
  ACTION_META,
  formatBytes,
  formatClock,
  formatInterval,
  formatLatencyMs,
  formatShortTime,
  formatTime,
  requestUrlOf,
  sanitizeConfigUrl,
  sanitizeLogUrl,
  subscriptionFormatLabel,
} from "../format";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import { useTableColumns } from "../tableColumns";
import TableColumnFilter from "./ui/TableColumnFilter.vue";
import { useTablePageSize } from "../tablePageSize";
import UiButton from "./ui/UiButton.vue";
import UiHelpTip from "./ui/UiHelpTip.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import DataTable from "./ui/DataTable.vue";
import type { DataTableColumn } from "./ui/dataTable";
import UiPagination from "./ui/UiPagination.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = defineProps<{
  presetFilter?: { ip?: string; domain?: string; subId?: string; target?: string } | null;
  backends?: BackendView[];
  activeLogId?: number | null;
}>();

const emit = defineEmits<{
  consumePreset: [];
  openDetail: [log: RequestLogRecord];
  quickBan: [payload: { type: BlacklistType; pattern: string; reason: string }];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const EMPTY_FILTERS = {
  q: "",
  ip: "",
  subId: "",
  domain: "",
  target: "",
  action: "",
  backendId: "",
  range: "",
};

const RANGE_OPTIONS = computed(() => [
  { value: "", label: t("logs.allTime") },
  { value: "1h", label: t("logs.lastHour") },
  { value: "24h", label: t("admin.last24Hours") },
  { value: "7d", label: t("admin.last7Days") },
  { value: "30d", label: t("admin.last30Days") },
]);
type LogFilterKey = keyof typeof EMPTY_FILTERS;

// The form edits a draft; only appliedFilters drive fetching, live SSE matching and exports.
const filters = reactive({ ...EMPTY_FILTERS });
const appliedFilters = reactive({ ...EMPTY_FILTERS });

function normalizedFilters(source: typeof filters): typeof EMPTY_FILTERS {
  return {
    q: source.q.trim(),
    ip: source.ip.trim(),
    subId: source.subId.trim(),
    domain: source.domain.trim(),
    target: source.target.trim(),
    action: source.action,
    backendId: source.backendId,
    range: source.range,
  };
}

const backendOptions = computed(() => [
  { value: "", label: t("logs.allBackends") },
  ...(props.backends ?? []).map((backend) => ({
    value: String(backend.id),
    label: backend.name || t("logs.backendId", { id: backend.id }),
  })),
]);

function appliedApiParams(): LogQueryParams {
  const { range, backendId, ...rest } = appliedFilters;
  const params: LogQueryParams = {
    ...rest,
    backendId: backendId ? Number(backendId) : undefined,
  };
  const hours =
    range === "1h" ? 1 : range === "24h" ? 24 : range === "7d" ? 168 : range === "30d" ? 720 : 0;
  if (hours > 0) {
    const now = Date.now();
    params.from = now - hours * 3_600_000;
    params.to = now + 1000;
  }
  return params;
}

const hasUnappliedFilters = computed(() => {
  const draft = normalizedFilters(filters);
  return (Object.keys(EMPTY_FILTERS) as LogFilterKey[]).some(
    (key) => draft[key] !== appliedFilters[key],
  );
});

const logColumnsAll = computed<DataTableColumn<RequestLogRecord>[]>(() => [
  {
    key: "time",
    label: t("admin.time"),
    fixed: "left",
    width: 136,
    tabletWidth: 136,
    maxWidth: 144,
    grow: 0.04,
    tdClass: "mono text-[11.5px] whitespace-nowrap text-ink-3",
  },
  {
    key: "requestUrl",
    label: t("logs.requestUrl"),
    minWidth: 180,
    tabletMinWidth: 120,
    grow: 3.2,
    tdClass: "min-w-0",
  },
  {
    key: "status",
    label: t("logs.result"),
    width: 176,
    tabletWidth: 150,
    maxWidth: 188,
    grow: 0.08,
    tdClass: "whitespace-nowrap",
  },
  {
    key: "ip",
    label: t("admin.clientIp"),
    minWidth: 118,
    tabletMinWidth: 100,
    maxWidth: 142,
    grow: 0.15,
    tdClass: "min-w-0",
  },
  {
    key: "latency",
    label: t("common.latency"),
    align: "right",
    width: 86,
    tabletWidth: 76,
    maxWidth: 94,
    grow: 0.04,
    tdClass: "mono whitespace-nowrap text-ink-2",
  },
  {
    key: "subUrl",
    label: t("logs.upstreamSubscription"),
    minWidth: 200,
    tabletMinWidth: 150,
    maxWidth: 420,
    grow: 1.4,
    defaultHidden: true,
    tdClass: "min-w-0",
  },
  {
    key: "subIds",
    label: t("admin.subscriptionId"),
    minWidth: 150,
    tabletMinWidth: 130,
    maxWidth: 196,
    grow: 0.08,
    defaultHidden: true,
    tdClass: "min-w-0",
  },
  {
    key: "target",
    label: t("logs.format"),
    width: 114,
    tabletWidth: 106,
    maxWidth: 156,
    grow: 0.03,
    defaultHidden: true,
    tdClass: "whitespace-normal break-words text-ink-2",
  },
  {
    key: "actions",
    label: t("admin.actions"),
    align: "right",
    fixed: "right",
    width: 172,
    tabletWidth: 150,
    maxWidth: 180,
    grow: 0.02,
    tdClass: "whitespace-nowrap",
  },
]);

const {
  visibleColumns: logColumns,
  hiddenColumns: logHiddenColumns,
  toggleColumn: toggleLogColumn,
  resetColumns: resetLogColumns,
  isDefaultColumns: logColumnsDefault,
} = useTableColumns("logs", logColumnsAll);

const actionOptions = computed(() => [
  { value: "", label: t("logs.allResults") },
  { value: "allow", label: t("admin.allowed") },
  { value: "block", label: t("admin.blockedBlacklist") },
  { value: "ratelimit", label: t("admin.rateLimited") },
  { value: "error", label: t("admin.backendError") },
]);

const items = ref<RequestLogRecord[]>([]);
const total = ref(0);
const storage = ref<LogStorageStats | null>(null);
const page = ref(1);
const pageSize = useTablePageSize();
const loading = ref(true);
const ready = ref(false);
const liveEnabled = ref(true);
const sseConnected = ref(false);
const confirmClearOpen = ref(false);
const clearing = ref(false);
const showAdvanced = ref(false);
let eventSource: EventSource | null = null;

function cacheMeta(status: string | null): { label: string; className: string } | null {
  if (status === "hit") return { label: t("admin.cacheHit"), className: "st-pill--ok" };
  if (status === "coalesced") return { label: t("admin.requestCoalesced"), className: "st-pill--accent" };
  if (status === "stale") return { label: t("admin.staleCacheFallback"), className: "st-pill--warn" };
  return null;
}

function cacheTone(status: string | null): string {
  if (status === "hit") return "text-ok";
  if (status === "coalesced") return "text-brand-text";
  if (status === "stale") return "text-warn";
  return "";
}


const extraFilterCount = computed(
  () =>
    [filters.ip, filters.subId, filters.domain, filters.target].filter((v) => v.trim() !== "").length +
    (filters.backendId ? 1 : 0) +
    (filters.range ? 1 : 0),
);

const liveDotClass = computed(() => {
  if (!liveEnabled.value) return "bg-ink-3";
  return sseConnected.value ? "bg-ok st-dot--pulse" : "bg-warn";
});

const liveLabel = computed(() => {
  if (!liveEnabled.value) return t("logs.liveUpdatesPaused");
  return sseConnected.value ? t("logs.liveUpdates") : t("logs.connecting");
});

const liveShortLabel = computed(() => {
  if (!liveEnabled.value) return t("logs.paused");
  return sseConnected.value ? t("admin.updating") : t("logs.connectingStatus");
});

async function loadStorage() {
  try {
    storage.value = await api.logStorage();
  } catch {
    // storage card is non-critical
  }
}

let fetchSeq = 0;

async function fetchLogs(targetPage = page.value) {
  const seq = ++fetchSeq;
  loading.value = true;
  page.value = targetPage;
  try {
    const res = await api.logs({
      ...appliedApiParams(),
      page: page.value,
      pageSize: pageSize.value,
    });
    if (seq !== fetchSeq) return;
    items.value = res.items;
    total.value = res.total;
    void ensureIpGeo(res.items.map((item) => item.clientIp));
  } catch (err) {
    if (seq !== fetchSeq) return;
    emit(
      "notify",
      t("logs.failedLoadLogsReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    if (seq === fetchSeq) loading.value = false;
  }
}

function applyFilters() {
  Object.assign(appliedFilters, normalizedFilters(filters));
  void fetchLogs(1);
}

function onPageChange(next: number) {
  if (next === page.value) return;
  void fetchLogs(next);
}

function onPageSizeChange(next: number) {
  pageSize.value = next;
  page.value = 1;
  void fetchLogs(1);
}

function resetFilters() {
  Object.assign(filters, EMPTY_FILTERS);
  Object.assign(appliedFilters, EMPTY_FILTERS);
  void fetchLogs(1);
}

function matchesAppliedFilter(log: RequestLogRecord): boolean {
  if (appliedFilters.ip && !log.clientIp.includes(appliedFilters.ip)) return false;
  if (appliedFilters.subId && !log.subIds.some((id) => id.includes(appliedFilters.subId))) return false;
  if (
    appliedFilters.domain &&
    !log.subDomains.some((d) => d.includes(appliedFilters.domain.toLowerCase()))
  ) {
    return false;
  }
  if (appliedFilters.target && log.target !== appliedFilters.target.toLowerCase()) return false;
  if (appliedFilters.action && log.action !== appliedFilters.action) return false;
  if (appliedFilters.backendId && String(log.backendId ?? "") !== appliedFilters.backendId) return false;
  if (appliedFilters.q) {
    const q = appliedFilters.q.toLowerCase();
    const hay = [
      log.clientIp,
      ipGeoText(log.clientIp),
      log.userAgent,
      sanitizeConfigUrl(log.configUrl),
      log.path,
      requestUrlOf(log),
      ...log.subIds,
      ...log.subUrls,
      ...log.subDomains,
      log.backendName ?? "",
      log.errorMessage ?? "",
      log.shortCode ?? "",
      sanitizeLogUrl(log.resolvedUrl ?? ""),
    ]
      .join(" ")
      .toLowerCase();
    if (!hay.includes(q)) return false;
  }
  return true;
}

let sseAuthProbeInFlight = false;

function connectSse() {
  disconnectSse();
  if (!liveEnabled.value) return;
  eventSource = new EventSource("/api/admin/events", { withCredentials: true });
  eventSource.onopen = () => {
    sseConnected.value = true;
  };
  eventSource.onerror = () => {
    sseConnected.value = false;
    if (sseAuthProbeInFlight) return;
    sseAuthProbeInFlight = true;
    void api
      .me()
      .catch((err) => {
        if (err instanceof ApiError && err.status === 401) {
          disconnectSse();
        }
      })
      .finally(() => {
        sseAuthProbeInFlight = false;
      });
  };
  eventSource.addEventListener("log", (ev) => {
    try {
      const log = JSON.parse((ev as MessageEvent<string>).data) as RequestLogRecord;
      void ensureIpGeo([log.clientIp]);
      if (storage.value) {
        storage.value.totalLogs += 1;
        storage.value.newestTs = Math.max(storage.value.newestTs ?? log.ts, log.ts);
        storage.value.oldestTs = Math.min(storage.value.oldestTs ?? log.ts, log.ts);
        if (storage.value.maxRows > 0) {
          storage.value.overLimitLogs = Math.max(0, storage.value.totalLogs - storage.value.maxRows);
        }
      }
      if (matchesAppliedFilter(log)) {
        total.value += 1;
        if (page.value === 1) {
          items.value = [log, ...items.value].slice(0, pageSize.value);
        }
      }
    } catch {
      // ignore malformed SSE payload
    }
  });
}

function disconnectSse() {
  if (eventSource) {
    eventSource.close();
    eventSource = null;
  }
  sseConnected.value = false;
}

watch(liveEnabled, () => {
  if (liveEnabled.value) connectSse();
  else disconnectSse();
});

function applyPresetFilter(preset: NonNullable<typeof props.presetFilter>) {
  filters.q = "";
  filters.ip = preset.ip ?? "";
  filters.subId = preset.subId ?? "";
  filters.domain = preset.domain ?? "";
  filters.target = preset.target ?? "";
  filters.action = "";
  Object.assign(appliedFilters, normalizedFilters(filters));
  emit("consumePreset");
}

watch(
  () => props.presetFilter,
  (preset) => {
    if (!preset) return;
    applyPresetFilter(preset);
    void fetchLogs(1);
  },
);

function requestClearLogs() {
  confirmClearOpen.value = true;
}

async function confirmClearLogs() {
  clearing.value = true;
  try {
    const res = await api.pruneLogs();
    emit("notify", t("logs.clearedCountLogEntry", { count: res.deleted }), "ok");
    confirmClearOpen.value = false;
    fetchLogs(1);
    loadStorage();
  } catch (err) {
    emit(
      "notify",
      t("logs.clearFailedReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    clearing.value = false;
  }
}

async function initialize() {
  if (props.presetFilter) applyPresetFilter(props.presetFilter);
  await Promise.allSettled([fetchLogs(1), loadStorage()]);
  if (liveEnabled.value) connectSse();
  ready.value = true;
}

onMounted(() => {
  void initialize();
});

onBeforeUnmount(() => {
  disconnectSse();
});
</script>

<template>
  <div class="st-page st-page--fill st-page--list">
    <UiPageLoading v-if="!ready" :label="t('logs.loadingRequestLogs')" />
    <template v-else>
    <!-- Toolbar: filters + log actions -->
    <form class="st-card st-toolbar-card" @submit.prevent="applyFilters">
      <div class="flex flex-wrap items-end gap-2">
        <div class="st-logs-filter-top">
          <div class="flex w-full items-end gap-2 sm:contents">
            <label class="st-filter-field min-w-0 flex-1 sm:min-w-[240px]">
              <span class="st-filter-label">{{ t("admin.keywords") }}</span>
              <el-input
                v-model="filters.q"
                :placeholder="t('logs.ipUrlSubscriptionIdShortCode')"
                clearable
              >
                <template #prefix>
                  <Search class="h-3.5 w-3.5" />
                </template>
              </el-input>
            </label>
            <UiButton
              :aria-expanded="showAdvanced"
              aria-controls="log-advanced-filters"
              @click="showAdvanced = !showAdvanced"
              variant="quiet"
              size="sm"
              class="st-logs-adv-toggle shrink-0 px-3 sm:hidden"
            >
              <SlidersHorizontal class="h-3.5 w-3.5" />
              {{ showAdvanced ? t("common.collapse") : t("logs.moreFilters") }}
              <span
                v-if="extraFilterCount > 0"
                class="rounded-full bg-brand-soft px-1.5 py-0.5 font-mono text-[11px] font-semibold text-brand-text"
              >
                {{ extraFilterCount }}
              </span>
            </UiButton>
          </div>
          <div
            id="log-advanced-filters"
            class="st-mobile-reveal"
            :class="{ 'is-open': showAdvanced }"
          >
            <div class="st-mobile-reveal__inner">
              <div class="st-mobile-reveal__content">
                <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[142px]">
                  <span class="st-filter-label">{{ t("admin.clientIp") }}</span>
                  <el-input v-model="filters.ip" :placeholder="t('admin.ipPlaceholder')" class="mono" />
                </label>
                <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[142px]">
                  <span class="st-filter-label">{{ t("admin.subscriptionId") }}</span>
                  <el-input v-model="filters.subId" :placeholder="t('admin.subscriptionId')" class="mono" />
                </label>
                <label class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[152px]">
                  <span class="st-filter-label">{{ t("logs.subscriptionDomain") }}</span>
                  <el-input v-model="filters.domain" placeholder="sub.example.com" class="mono" />
                </label>
                <div class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[118px]">
                  <div class="st-filter-label st-label--help flex items-center">
                    <label for="log-filter-target">{{ t("logs.format") }}</label>
                    <UiHelpTip :title="t('logs.targetFormat')" :text="t('logs.targetFilterHelp')" example="singbox" />
                  </div>
                  <el-input id="log-filter-target" v-model="filters.target" placeholder="clash" class="mono" />
                </div>
                <div class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[142px]">
                  <span class="st-filter-label">{{ t("admin.backends") }}</span>
                  <UiSelect v-model="filters.backendId" :options="backendOptions" :aria-label="t('logs.filterBackend')" />
                </div>
                <div class="st-filter-field w-[calc(50%-0.25rem)] sm:w-[128px]">
                  <span class="st-filter-label">{{ t("admin.timeRange") }}</span>
                  <UiSelect v-model="filters.range" :options="RANGE_OPTIONS" :aria-label="t('logs.filterTimeRange')" />
                </div>
              </div>
            </div>
          </div>
        </div>
        <div class="flex w-full items-end gap-2 sm:contents">
          <div class="st-filter-field min-w-0 flex-1 sm:w-[136px] sm:flex-none">
            <span class="st-filter-label">{{ t("logs.result") }}</span>
            <UiSelect v-model="filters.action" :options="actionOptions" :aria-label="t('logs.filterResult')" />
          </div>
          <div class="flex shrink-0 items-center gap-1.5 sm:gap-2">
            <UiButton type="submit" :title="hasUnappliedFilters ? t('logs.filtersChangedClickFilterApply') : t('logs.applyFilters')" variant="primary" size="sm" class="px-3">
              <span
                v-if="hasUnappliedFilters"
                class="h-1.5 w-1.5 rounded-full bg-warn"
                aria-hidden="true"
              />
              {{ t("admin.filter") }}
            </UiButton>
            <UiButton @click="resetFilters" variant="ghost" size="sm" class="px-2.5">
              {{ t("common.reset") }}
            </UiButton>
          </div>
        </div>
        <div class="st-toolbar-actions st-log-actions flex w-full flex-wrap items-center gap-2 sm:ml-auto sm:w-auto sm:self-stretch">
          <UiButton
            :title="liveEnabled ? t('logs.clickPauseLiveUpdates') : t('logs.clickResumeLiveUpdates')"
            :class="{ 'st-live-btn--on': liveEnabled }"
            @click="liveEnabled = !liveEnabled"
            variant="quiet"
            size="sm"
            class="st-log-live gap-1.5 px-2.5 sm:gap-2 sm:px-3"
          >
            <span class="st-dot" :class="liveDotClass" />
            <span class="hidden sm:inline">{{ liveLabel }}</span>
            <span class="sm:hidden">{{ liveShortLabel }}</span>
          </UiButton>
          <TableColumnFilter
            :columns="logColumnsAll"
            :hidden="logHiddenColumns"
            :is-default="logColumnsDefault"
            @toggle="toggleLogColumn"
            @reset="resetLogColumns"
          />
          <UiButton
            :title="t('logs.clearAllRequestLogs')"
            :aria-label="t('admin.clearLogs')"
            @click="requestClearLogs"
            variant="danger-quiet"
            size="sm"
            class="st-log-action st-log-action--icon px-2.5 sm:px-3"
          >
            <Trash2 class="h-3.5 w-3.5" />
            <span class="hidden sm:inline">{{ t("common.clear") }}</span>
          </UiButton>
          <UiButton
            :title="t('logs.refreshLogs')"
            :aria-label="t('logs.refreshLogs')"
            :disabled="loading"
            @click="fetchLogs(page)"
            variant="quiet"
            size="sm"
            class="st-log-action st-log-action--icon px-2.5 sm:px-3"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            <span class="hidden sm:inline">{{ t("admin.refresh") }}</span>
          </UiButton>
        </div>
      </div>
    </form>

    <!-- Log storage & retention summary -->
    <div
      v-if="storage"
      class="st-log-meta flex flex-wrap items-center gap-x-4 gap-y-1 text-[11.5px] text-ink-2"
    >
      <span>
        {{ t("admin.requestLogs") }}
        <strong class="mono font-semibold text-ink">{{ storage.totalLogs.toLocaleString() }}</strong> {{ t("admin.entries") }}
      </span>
      <span>
        {{ t("logs.retentionPolicy") }}
        <strong class="mono font-semibold text-ink">{{ storage.retentionDays }}</strong> {{ t("admin.uptimeDays") }}
        <strong class="mono font-semibold text-ink">{{ storage.maxRows.toLocaleString() }}</strong> {{ t("admin.entries") }}
      </span>
      <span>{{ t("logs.autoCleanupEveryInterval", { interval: formatInterval(storage.cleanupIntervalSec) }) }}</span>
      <span>
        {{ t("logs.oldestRecord") }}
        <span class="mono text-ink-2">{{ storage.oldestTs ? formatTime(storage.oldestTs) : "—" }}</span>
      </span>
      <span>
        {{ t("logs.newestRecord") }}
        <span class="mono text-ink-2">{{ storage.newestTs ? formatTime(storage.newestTs) : "—" }}</span>
      </span>
      <span>
        {{ t("admin.databaseSize") }} <span class="mono text-ink-2">{{ formatBytes(storage.databaseBytes) }}</span>
      </span>
      <span v-if="storage.expiredLogs > 0" class="font-medium text-warn">
        {{ t("logs.countEntryPastRetention", { count: storage.expiredLogs.toLocaleString() }) }}
      </span>
      <span v-if="storage.overLimitLogs > 0" class="font-medium text-warn">
        {{ t("logs.countEntryExceedsRowLimit", { count: storage.overLimitLogs.toLocaleString() }) }}
      </span>
    </div>

    <!-- Table -->
    <div class="st-card st-table-card overflow-hidden">
      <DataTable
        :columns="logColumns"
        :rows="items"
        :row-key="(row, index) => row.id ?? index"
        :label="t('admin.requestLogs')"
        :loading="loading && items.length === 0"
        :skeleton-rows="6"
        :empty="!loading && items.length === 0"
        fill
        clickable-rows
        :active-row-key="activeLogId ?? null"
        row-class="group"
        @row-click="emit('openDetail', $event)"
      >
        <template #cell-time="{ row }">
          <span class="whitespace-nowrap sm:hidden">{{ formatClock(row.ts) }}</span>
          <span class="hidden whitespace-nowrap sm:inline">{{ formatTime(row.ts) }}</span>
        </template>
        <template #cell-ip="{ row }">
          <div class="mono break-all text-[13px] font-bold text-ink">{{ row.clientIp }}</div>
          <span
            v-if="ipGeoText(row.clientIp)"
            class="st-ip-geo-pill mt-1"
            :title="ipGeoText(row.clientIp)"
          >
            <MapPin class="h-3 w-3 shrink-0" aria-hidden="true" />
            <span>{{ ipGeoText(row.clientIp) }}</span>
          </span>
        </template>
        <template #cell-status="{ row }">
          <div class="st-table-status">
            <el-tag
              class="st-pill st-pill--dot"
              :class="ACTION_META[row.action].className"
              :title="ACTION_META[row.action].label + ' ' + row.statusCode"
            >
              {{ ACTION_META[row.action].label }}
              <span class="mono font-normal opacity-70">{{ row.statusCode }}</span>
            </el-tag>
            <span v-if="row.failover || cacheMeta(row.cacheStatus)" class="st-table-status__sub">
              <span v-if="row.failover" :title="t('logs.failoverTriedCountBackend', { count: row.attemptCount })">
                {{ t("logs.failoverCount", { count: row.attemptCount }) }}
              </span>
              <span v-if="cacheMeta(row.cacheStatus)" :class="cacheTone(row.cacheStatus)">
                {{ cacheMeta(row.cacheStatus)!.label }}
              </span>
            </span>
          </div>
        </template>
        <template #cell-requestUrl="{ row }">
          <div class="min-w-0">
            <div class="flex min-w-0 items-center gap-1.5">
              <span class="mono shrink-0 text-[11px] text-ink-3">{{ row.method }}</span>
              <el-tag v-if="row.shortCode" class="st-pill st-pill--accent st-pill--compact shrink-0">{{ t("admin.shortLinks") }}</el-tag>
              <span class="mono truncate text-ink" :title="sanitizeLogUrl(row.resolvedUrl || '') || requestUrlOf(row)">{{ requestUrlOf(row) }}</span>
            </div>
            <div
              v-if="row.resolvedUrl && sanitizeLogUrl(row.resolvedUrl)"
              class="mono mt-0.5 truncate text-[11px] text-ink-3"
              :title="sanitizeLogUrl(row.resolvedUrl)"
            >
              → {{ sanitizeLogUrl(row.resolvedUrl) }}
            </div>
          </div>
        </template>
        <template #cell-subIds="{ row }">
          <div v-if="row.subIds.length > 0" class="flex flex-wrap items-center gap-1">
            <el-tag v-for="id in row.subIds.slice(0, 2)" :key="id" class="st-id-chip mono">{{ id }}</el-tag>
            <span v-if="row.subIds.length > 2" class="text-[11px] text-ink-3">
              +{{ row.subIds.length - 2 }}
            </span>
          </div>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-subUrl="{ row }">
          <div v-if="row.subUrls.length > 0" class="min-w-0">
            <div class="truncate">
              <span class="mono text-ink">{{ row.subDomains[0] || row.subUrls[0] }}</span>
              <span v-if="row.subUrls.length > 1" class="ml-1 text-[11px] text-ink-3">
                {{ t("logs.countMore", { count: row.subUrls.length }) }}
              </span>
            </div>
            <div class="mono truncate text-[11px] text-ink-3">{{ row.subUrls[0] }}</div>
          </div>
          <span v-else class="text-ink-3">—</span>
        </template>
        <template #cell-target="{ row }">
          <span :title="row.target">{{ subscriptionFormatLabel(row.target) || "—" }}</span>
        </template>
        <template #cell-latency="{ row }">{{ formatLatencyMs(row.latencyMs) }}</template>
        <template #cell-actions="{ row }">
          <div class="st-table-cell-actions">
            <UiButton
              variant="ghost"
              size="sm"
              :title="t('admin.viewDetails')"
              :aria-label="t('admin.viewDetails')"
              @click.stop="emit('openDetail', row)"
            >
              <Eye class="h-3.5 w-3.5" />
              {{ t("admin.details") }}
            </UiButton>
            <UiButton
              variant="danger-quiet"
              size="sm"
              :title="t('logs.addIpBlacklist')"
              :aria-label="t('logs.addIpBlacklist')"
              @click.stop="emit('quickBan', { type: 'ip', pattern: row.clientIp, reason: t('logs.logId', { id: row.id }) })"
            >
              <ShieldBan class="h-3.5 w-3.5" />
              {{ t("admin.block") }}
            </UiButton>
          </div>
        </template>
        <template #mobile="{ row }">
          <MobileCard
            clickable
            :active="activeLogId === row.id"
            :aria-label="t('logs.viewRequestDetails')"
            @click="emit('openDetail', row)"
          >
            <template #title>
              <el-tag class="st-pill st-pill--dot" :class="ACTION_META[row.action].className">
                {{ ACTION_META[row.action].label }}
                <span class="mono font-normal opacity-70">{{ row.statusCode }}</span>
              </el-tag>
              <el-tag v-if="row.shortCode" class="st-pill st-pill--accent st-pill--compact">
                {{ t("admin.shortLinkCode", { code: row.shortCode }) }}
              </el-tag>
            </template>
            <template #aside>
              <span class="mono" :title="formatTime(row.ts)">{{ formatShortTime(row.ts) }}</span>
              <ChevronRight class="h-4 w-4 shrink-0" aria-hidden="true" />
            </template>
            <template #subtitle>
              <span class="flex flex-wrap items-center gap-1.5">
                <span class="mono text-[12.5px] font-bold text-ink">{{ row.clientIp }}</span>
                <span v-if="ipGeoText(row.clientIp)" class="st-ip-geo-pill">
                  <MapPin class="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
                  <span>{{ ipGeoText(row.clientIp) }}</span>
                </span>
                <el-tag v-if="row.failover" class="st-pill st-pill--compact st-pill--warn">
                  {{ t("logs.failoverCount", { count: row.attemptCount }) }}
                </el-tag>
                <span v-if="cacheMeta(row.cacheStatus)">{{ cacheMeta(row.cacheStatus)!.label }}</span>
              </span>
            </template>
            <div class="st-mcard-request">
              <span class="st-mcard-method">{{ row.method }}</span>
              <span class="st-mcard-url flex-1" :title="sanitizeLogUrl(row.resolvedUrl || '') || requestUrlOf(row)">
                {{ requestUrlOf(row) }}
              </span>
            </div>
            <div class="st-mcard-facts">
              <span class="st-mcard-facts__item">
                {{ t("logs.format") }} <strong :title="row.target">{{ subscriptionFormatLabel(row.target) || "—" }}</strong>
              </span>
              <span class="st-mcard-facts__item">{{ t("common.latency") }} <span class="mono">{{ formatLatencyMs(row.latencyMs) }}</span></span>
              <span class="st-mcard-facts__item">
                {{ t("admin.subscriptions") }} <span class="mono">{{ row.subDomains[0] || row.subIds[0] || "—" }}</span>
              </span>
            </div>
            <template #footer>
              <UiButton variant="quiet" size="sm" @click="emit('openDetail', row)">
                <Eye class="h-3.5 w-3.5" />
                {{ t("admin.viewDetails") }}
              </UiButton>
              <UiButton
                variant="danger-quiet"
                size="sm"
                @click="emit('quickBan', { type: 'ip', pattern: row.clientIp, reason: t('logs.logId', { id: row.id }) })"
              >
                <ShieldBan class="h-3.5 w-3.5" />
                {{ t("admin.addBlacklist") }}
              </UiButton>
            </template>
          </MobileCard>
        </template>
        <template #empty>
          <EmptyState :icon="Inbox" :title="t('logs.noMatchingRequestLogs')" :description="t('logs.adjustFiltersWaitNewRequests')" />
        </template>
      </DataTable>

      <!-- Pagination -->
      <UiPagination
        :total="total"
        :page="page"
        :page-size="pageSize"
        :unit="t('admin.records')"
        :disabled="loading"
        @update:page="onPageChange"
        @update:page-size="onPageSizeChange"
      />
    </div>


    <ConfirmDialog
      :open="confirmClearOpen"
      :title="t('logs.clearAllRequestLogs')"
      :message="t('logs.clearAllRequestLogsDeletedLogs')"
      :confirm-label="t('admin.clearRequestLogs')"
      :loading="clearing"
      @update:open="confirmClearOpen = $event"
      @confirm="confirmClearLogs"
    />
    </template>
  </div>
</template>

<style scoped>
.st-ip-geo-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  max-width: 100%;
  min-height: 20px;
  padding: 2px 7px;
  border: 1px solid color-mix(in srgb, var(--st-teal) 26%, transparent);
  border-radius: 10px;
  background: var(--st-teal-soft);
  color: var(--st-teal);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.3;
}
.st-ip-geo-pill svg {
  flex: none;
}
.st-ip-geo-pill span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
@media (max-width: 639px) {
  .st-ip-geo-pill span {
    overflow: visible;
    text-overflow: clip;
    white-space: normal;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
}
</style>
