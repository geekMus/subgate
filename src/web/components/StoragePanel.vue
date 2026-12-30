<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { StorageCleanupResult, StorageCleanupTarget, StorageOverview } from "@shared/types";
import { Database, RefreshCw, Trash2 } from "lucide-vue-next";
import { computed, onMounted, ref } from "vue";
import { api } from "../api";
import { formatBytes, formatInterval, formatTime } from "../format";
import { useTableColumns } from "../tableColumns";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import MobileCard from "./ui/MobileCard.vue";
import type { DataTableColumn } from "./ui/dataTable";
import TableColumnFilter from "./ui/TableColumnFilter.vue";
import UiButton from "./ui/UiButton.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  cleaned: [];
}>();

interface TableMeta {
  label: string;
  hint: string;
  target?: StorageCleanupTarget;
}

function protectedMeta(): TableMeta {
  return {
    get label() {
      return t("settings.protectedData");
    },
    get hint() {
      return t("settings.protectedCleanupNotDelete");
    },
  };
}

const TABLE_META: Record<string, TableMeta> = {
  request_logs: {
    get label() {
      return t("admin.requestLogs");
    },
    get hint() {
      return t("settings.cacheHint");
    },
    target: "requestLogs",
  },
  admin_audit: {
    get label() {
      return t("admin.auditLogs");
    },
    get hint() {
      return t("settings.adminSignInsConsoleAuditTrail");
    },
    target: "auditLogs",
  },
  ip_geo: {
    get label() {
      return t("settings.ipGeolocationCache");
    },
    get hint() {
      return t("settings.publicIpGeolocationLookupResultsCached");
    },
    target: "ipGeoCache",
  },
  blacklist: {
    get label() {
      return t("admin.blacklistRules");
    },
    get hint() {
      return t("settings.protectedCleanupNotDelete");
    },
  },
  backends: {
    get label() {
      return t("admin.backends");
    },
    get hint() {
      return t("settings.protectedCleanupNotDelete");
    },
  },
  settings: {
    get label() {
      return t("settings.systemSettings");
    },
    get hint() {
      return t("settings.protectedCleanupNotDelete");
    },
  },
  admin_remember_tokens: {
    get label() {
      return t("settings.rememberLoginTokens");
    },
    get hint() {
      return t("settings.protectedCleanupNotDelete");
    },
  },
};

const TARGET_LABELS: Record<StorageCleanupTarget, string> = {
  get requestLogs() {
    return t("admin.requestLogs");
  },
  get auditLogs() {
    return t("admin.auditLogs");
  },
  get ipGeoCache() {
    return t("settings.ipGeolocationCache");
  },
  get responseCache() {
    return t("settings.resultCache");
  },
};

const ALL_TARGETS: StorageCleanupTarget[] = [
  "requestLogs",
  "auditLogs",
  "ipGeoCache",
  "responseCache",
];

const overview = ref<StorageOverview | null>(null);
const loading = ref(true);
const loadError = ref("");
const pendingTargets = ref<StorageCleanupTarget[] | null>(null);
const cleaning = ref(false);

const tableRows = computed(() =>
  (overview.value?.tables ?? []).map((table) => ({
    ...table,
    meta: TABLE_META[table.key] ?? { label: table.key, hint: "" },
  })),
);

const detailRows = computed(() => tableRows.value.filter((table) => table.meta.target));

interface StorageTableRow {
  key: string;
  meta: TableMeta;
  rows: number;
  bytes: number | null;
  share: number | null;
}

const storageColumnsAll = computed<DataTableColumn<StorageTableRow>[]>(() => [
  {
    key: "item",
    label: t("settings.item"),
    fixed: "left",
    tdClass: "whitespace-nowrap font-medium text-ink",
    minWidth: 140,
    tabletMinWidth: 124,
    mobileMinWidth: 100,
    maxWidth: 156,
    grow: 0.04,
  },
  {
    key: "hint",
    label: t("settings.description"),
    tdClass: "text-[11.5px] text-ink-3",
    minWidth: 240,
    tabletMinWidth: 200,
    grow: 3.0,
  },
  {
    key: "rows",
    label: t("settings.entries"),
    align: "right",
    tdClass: "mono",
    width: 96,
    tabletWidth: 90,
    maxWidth: 118,
    grow: 0.04,
    mobileWidth: 52,
  },
  {
    key: "bytes",
    label: t("settings.size"),
    align: "right",
    tdClass: "mono",
    width: 104,
    tabletWidth: 96,
    maxWidth: 128,
    grow: 0.04,
    mobileWidth: 72,
  },
  {
    key: "share",
    label: t("settings.share"),
    align: "right",
    tdClass: "mono text-ink-3",
    width: 92,
    tabletWidth: 86,
    maxWidth: 106,
    grow: 0.03,
    defaultHidden: true,
    mobileWidth: 64,
  },
  {
    key: "actions",
    label: t("admin.actions"),
    align: "right",
    fixed: "right",
    tdClass: "whitespace-nowrap",
    width: 104,
    tabletWidth: 100,
    maxWidth: 118,
    grow: 0.02,
    mobileWidth: 68,
  },
]);

const {
  visibleColumns: storageColumns,
  hiddenColumns: storageHiddenColumns,
  toggleColumn: toggleStorageColumn,
  resetColumns: resetStorageColumns,
  isDefaultColumns: storageColumnsDefault,
} = useTableColumns("storage", storageColumnsAll);

function byteShare(bytes: number | null): number | null {
  const total = overview.value?.logicalBytes ?? 0;
  if (bytes === null || total <= 0) return null;
  return bytes / total;
}

const storageRows = computed<StorageTableRow[]>(() => [
  ...detailRows.value.map((table) => ({
    key: table.key,
    meta: table.meta,
    rows: table.rows,
    bytes: table.bytes as number | null,
    share: byteShare(table.bytes as number | null),
  })),
  {
    key: "response_cache",
    meta: { label: t("settings.memoryResultCache"), hint: t("settings.storedProcessMemoryOnlyClearedRestart") },
    rows: overview.value?.cacheEntries ?? 0,
    bytes: null,
    share: null,
  },
]);

const hasClearableData = computed(() => {
  const data = overview.value;
  if (!data) return false;
  const rows = new Map(data.tables.map((table) => [table.key, table.rows]));
  return (
    (rows.get("request_logs") ?? 0) > 0 ||
    (rows.get("admin_audit") ?? 0) > 0 ||
    (rows.get("ip_geo") ?? 0) > 0 ||
    data.cacheEntries > 0
  );
});

const confirmTitle = computed(() => {
  const targets = pendingTargets.value ?? [];
  return targets.length === ALL_TARGETS.length ? t("settings.cleanUpAllLogsCache") : t("settings.confirmDataCleanup");
});

const confirmMessage = computed(() => {
  const targets = pendingTargets.value ?? [];
  if (targets.length === 0) return "";
  const names = targets.map((target) => TARGET_LABELS[target]).join(t("admin.listSeparator"));
  const allSelected = targets.length === ALL_TARGETS.length;
  const notes: string[] = [];
  if (targets.includes("auditLogs")) {
    notes.push(t("settings.cleanupItselfLeaveOneNewAudit"));
  }
  if (targets.includes("ipGeoCache")) {
    notes.push(t("settings.nextIpGeolocationLookupAfterCleanup"));
  }
  const dbTouched = targets.some((target) => target !== "responseCache");
  const suffix = dbTouched ? t("settings.compactDatabaseReclaimDiskSpace") : "";
  const list = allSelected ? t("settings.allRequestLogsAuditLogsIp") : names;
  const noteText = notes.length > 0 ? t("settings.notes", { notes: notes.join(t("admin.semicolon")) }) : "";
  return t("settings.clearListNotesSuffixCannotUndone", {
    list,
    notes: noteText,
    suffix,
  });
});

async function loadOverview() {
  loading.value = true;
  loadError.value = "";
  try {
    overview.value = await api.storageOverview();
  } catch (err) {
    loadError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    loading.value = false;
  }
}

function requestCleanup(targets: StorageCleanupTarget[]) {
  if (cleaning.value) return;
  pendingTargets.value = [...targets];
}

function requestAllCleanup() {
  requestCleanup(ALL_TARGETS);
}

function clearTable(target: StorageCleanupTarget | undefined) {
  if (!target) return;
  requestCleanup([target]);
}

function closeConfirm() {
  if (cleaning.value) return;
  pendingTargets.value = null;
}

function summarizeResult(result: StorageCleanupResult, targets: StorageCleanupTarget[]): string {
  const parts: string[] = [];
  if (targets.includes("requestLogs")) {
    parts.push(
      t("settings.countRequestLog", {
        count: result.clearedRequestLogs.toLocaleString(localeTag()),
      }),
    );
  }
  if (targets.includes("auditLogs")) {
    parts.push(
      t("settings.countAuditRecord", { count: result.clearedAuditLogs.toLocaleString(localeTag()) }),
    );
  }
  if (targets.includes("ipGeoCache")) {
    parts.push(
      t("settings.countIpGeolocationCacheEntry", { count: result.clearedIpGeo.toLocaleString(localeTag()) }),
    );
  }
  if (targets.includes("responseCache")) {
    parts.push(
      t("settings.countCachedResult", { count: result.purgedCacheEntries.toLocaleString(localeTag()) }),
    );
  }
  const reclaimed =
    result.reclaimedBytes > 0
      ? t("settings.reclaimedSize", { size: formatBytes(result.reclaimedBytes) })
      : "";
  return t("settings.clearedPartsReclaimed", { parts: parts.join(t("admin.listSeparator")), reclaimed });
}

async function confirmCleanup() {
  const targets = pendingTargets.value;
  if (!targets || cleaning.value) return;
  cleaning.value = true;
  try {
    const result = await api.cleanupStorage(targets);
    overview.value = result.storage;
    pendingTargets.value = null;
    emit("notify", summarizeResult(result, targets), "ok");
    emit("cleaned");
  } catch (err) {
    emit(
      "notify",
      t("settings.cleanupFailedReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    cleaning.value = false;
  }
}

onMounted(() => {
  void loadOverview();
});
</script>

<template>
  <section id="system-storage" class="st-flat-section lg:col-span-2">
    <header class="st-flat-section-head">
      <div class="st-card-head-main">
        <span class="st-head-icon st-head-icon--amber"><Database class="h-3.5 w-3.5" /></span>
        <h3 class="st-section-title">{{ t("settings.storageData") }}</h3>
      </div>
      <div class="flex shrink-0 flex-wrap items-center justify-end gap-2">
        <TableColumnFilter
          :columns="storageColumnsAll"
          :hidden="storageHiddenColumns"
          :is-default="storageColumnsDefault"
          @toggle="toggleStorageColumn"
          @reset="resetStorageColumns"
        />
        <UiButton :disabled="loading" @click="loadOverview" variant="quiet" size="sm" class="shrink-0">
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
          {{ t("admin.refresh") }}
        </UiButton>
      </div>
    </header>
    <div class="space-y-2.5">
      <p v-if="loadError" class="text-xs text-danger">
        {{ t("settings.failedLoadStorageInfoErrorClick", { error: loadError }) }}
      </p>
      <div
        v-if="!overview && loading"
        class="flex items-center justify-center gap-2 py-8 text-xs text-ink-3"
      >
        <el-icon class="is-loading"><RefreshCw class="h-3.5 w-3.5" /></el-icon>
        {{ t("settings.loadingStorageUsage") }}
      </div>

      <template v-if="overview">
        <div class="st-storage-kpi-grid grid grid-cols-2 gap-2.5 xl:grid-cols-4">
          <div class="rounded-card border border-line bg-surface px-3 py-2">
            <div class="flex items-baseline justify-between gap-2">
              <span class="text-[11px] tracking-[0.06em] text-ink-3">{{ t("settings.diskUsage") }}</span>
              <span class="mono text-[15px] font-semibold text-ink">{{ formatBytes(overview.diskBytes) }}</span>
            </div>
            <p class="mt-0.5 truncate text-[11px] leading-relaxed text-ink-3">
              <template v-if="overview.inMemory">{{ t("settings.memoryDatabaseUsesNoDiskSpace") }}</template>
              <template v-else>
                {{ t("settings.mainDbDbWalWal", { db: formatBytes(overview.dbFileBytes), wal: formatBytes(overview.walBytes) }) }}
                <template v-if="overview.shmBytes > 0">{{ t("settings.shmShm", { shm: formatBytes(overview.shmBytes) }) }}</template>
              </template>
            </p>
          </div>
          <div class="rounded-card border border-line bg-surface px-3 py-2">
            <div class="flex items-baseline justify-between gap-2">
              <span class="text-[11px] tracking-[0.06em] text-ink-3">{{ t("settings.logicalDatabaseSize") }}</span>
              <span class="mono text-[15px] font-semibold text-ink">{{ formatBytes(overview.logicalBytes) }}</span>
            </div>
            <p class="mt-0.5 truncate text-[11px] leading-relaxed text-ink-3">
              {{ t("settings.sizeFreeReclaimable", { size: formatBytes(overview.freeBytes) }) }}
            </p>
          </div>
          <div class="rounded-card border border-line bg-surface px-3 py-2">
            <div class="flex items-baseline justify-between gap-2">
              <span class="text-[11px] tracking-[0.06em] text-ink-3">{{ t("admin.requestLogs") }}</span>
              <span class="mono text-[15px] font-semibold text-ink">
                {{ overview.logStorage.totalLogs.toLocaleString() }}
                <span class="text-[11px] font-normal text-ink-3">{{ t("admin.entries") }}</span>
              </span>
            </div>
            <p v-if="overview.logStorage.oldestTs" class="mono mt-0.5 truncate text-[11px] leading-relaxed text-ink-3">
              {{ formatTime(overview.logStorage.oldestTs) }} – {{ overview.logStorage.newestTs ? formatTime(overview.logStorage.newestTs) : "—" }}
            </p>
            <p v-else class="mt-0.5 text-[11px] leading-relaxed text-ink-3">{{ t("settings.noRequestLogs") }}</p>
          </div>
          <div class="rounded-card border border-line bg-surface px-3 py-2">
            <div class="flex items-baseline justify-between gap-2">
              <span class="text-[11px] tracking-[0.06em] text-ink-3">{{ t("settings.memoryResultCache") }}</span>
              <span class="mono text-[15px] font-semibold text-ink">
                {{ overview.cacheEntries.toLocaleString() }}
                <span class="text-[11px] font-normal text-ink-3">{{ t("admin.entries") }}</span>
              </span>
            </div>
            <p class="mt-0.5 truncate text-[11px] leading-relaxed text-ink-3">
              {{ overview.cacheEnabled ? t("settings.upCountEntries", { count: overview.cacheMaxEntries.toLocaleString(localeTag()) }) : t("settings.notEnabled") }}
            </p>
          </div>
        </div>

        <div
          class="flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-card border border-line bg-surface px-3 py-2 text-[11px] text-ink-3"
        >
          <span>
            {{ t("settings.logRetention") }} <strong class="mono text-ink">{{ overview.logStorage.retentionDays }}</strong> {{ t("admin.uptimeDays") }}
            <strong class="mono text-ink">{{ overview.logStorage.maxRows.toLocaleString() }}</strong> {{ t("admin.entries") }}
          </span>
          <span>{{ t("settings.autoCleanedEveryInterval", { interval: formatInterval(overview.logStorage.cleanupIntervalSec) }) }}</span>
          <span
            v-if="overview.logStorage.expiredLogs + overview.logStorage.overLimitLogs > 0"
            class="font-medium text-warn"
          >
            {{ t("settings.pendingCleanupCount", { count: (overview.logStorage.expiredLogs + overview.logStorage.overLimitLogs).toLocaleString(localeTag()) }) }}
          </span>
          <span v-if="overview.inMemory" class="font-medium text-warn">{{ t("settings.currentlyUsingMemoryDatabase") }}</span>
        </div>

        <DataTable
          class="rounded-card border border-line bg-surface"
          :columns="storageColumns"
          :rows="storageRows"
          :row-key="(row) => row.key"
          :label="t('settings.storageDetails')"
        >
          <template #cell-item="{ row: table }">
            <span class="text-[12px] text-ink">{{ table.meta.label }}</span>
          </template>
          <template #cell-hint="{ row: table }">
            <span class="text-[11.5px] text-ink-3">{{ table.meta.hint }}</span>
          </template>
          <template #cell-rows="{ row: table }">{{ table.rows.toLocaleString() }}</template>
          <template #cell-bytes="{ row: table }">
            {{ table.bytes != null ? formatBytes(table.bytes) : "—" }}
          </template>
          <template #cell-share="{ row: table }">
            {{ table.share != null ? (table.share * 100).toFixed(1) + "%" : "—" }}
          </template>
          <template #cell-actions="{ row: table }">
            <UiButton
              v-if="table.key === 'response_cache'"
              :disabled="cleaning || (overview?.cacheEntries ?? 0) === 0"
              @click="requestCleanup(['responseCache'])"
              variant="danger-quiet"
              size="sm"
            >
              <Trash2 class="h-3.5 w-3.5" />
              {{ t("common.clear") }}
            </UiButton>
            <UiButton
              v-else-if="table.meta.target"
              :disabled="cleaning || table.rows === 0"
              @click="clearTable(table.meta.target)"
              variant="danger-quiet"
              size="sm"
            >
              <Trash2 class="h-3.5 w-3.5" />
              {{ t("common.clear") }}
            </UiButton>
            <span v-else class="text-[11px] text-ink-3">{{ t("settings.retained") }}</span>
          </template>
          <template #mobile="{ row: table }">
            <MobileCard compact>
              <template #title>
                <span class="min-w-0 break-words">{{ table.meta.label }}</span>
              </template>
              <template #aside>
                <UiButton
                  v-if="table.key === 'response_cache'"
                  :disabled="cleaning || (overview?.cacheEntries ?? 0) === 0"
                  @click="requestCleanup(['responseCache'])"
                  variant="danger-quiet"
                  size="sm"
                  class="shrink-0"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                  {{ t("common.clear") }}
                </UiButton>
                <UiButton
                  v-else-if="table.meta.target"
                  :disabled="cleaning || table.rows === 0"
                  @click="clearTable(table.meta.target)"
                  variant="danger-quiet"
                  size="sm"
                  class="shrink-0"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                  {{ t("common.clear") }}
                </UiButton>
                <span v-else class="text-[11.5px] text-ink-3">{{ t("settings.retained") }}</span>
              </template>
              <template #subtitle>{{ table.meta.hint }}</template>
              <div class="st-mcard-facts">
                <span class="st-mcard-facts__item">{{ t("settings.entries") }} <span class="mono">{{ table.rows.toLocaleString() }}</span></span>
                <span class="st-mcard-facts__item">
                  {{ t("settings.size") }} <span class="mono">{{ table.bytes != null ? formatBytes(table.bytes) : "—" }}</span>
                </span>
              </div>
            </MobileCard>
          </template>
        </DataTable>

        <div class="flex flex-wrap items-center justify-between gap-3">
          <p class="st-hint !mt-0">
            {{ t("settings.compactHint") }}
          </p>
          <UiButton
            :disabled="cleaning || !hasClearableData"
            @click="requestAllCleanup"
            variant="danger-quiet"
            size="sm"
            class="shrink-0"
          >
            <Trash2 class="h-3.5 w-3.5" />
            {{ t("settings.cleanUpAllLogsCache") }}
          </UiButton>
        </div>
      </template>
    </div>
  </section>

  <ConfirmDialog
    :open="pendingTargets !== null"
    :title="confirmTitle"
    :message="confirmMessage"
    :confirm-label="t('settings.confirmCleanup')"
    :loading="cleaning"
    tone="danger"
    @update:open="(value) => !value && closeConfirm()"
    @confirm="confirmCleanup"
  />
</template>
