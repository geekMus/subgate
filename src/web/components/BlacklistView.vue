<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BlacklistEntry, BlacklistType } from "@shared/types";
import { Plus, RefreshCw, ShieldBan, Trash2 } from "lucide-vue-next";
import { computed, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { BLACKLIST_TYPE_META, formatExpiry, formatTime } from "../format";
import { useTableColumns } from "../tableColumns";
import { useTablePageSize } from "../tablePageSize";
import BlacklistReason from "./BlacklistReason.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import type { DataTableColumn } from "./ui/dataTable";
import TableColumnFilter from "./ui/TableColumnFilter.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSwitch from "./ui/UiSwitch.vue";
import UiButton from "./ui/UiButton.vue";

const emit = defineEmits<{
  openAdd: [type?: BlacklistType];
  openLog: [id: number];
  openSubscription: [id: string];
  notify: [msg: string, tone?: "ok" | "err"];
  changed: [];
}>();

const filterType = ref<string>("all");
const rules = ref<BlacklistEntry[]>([]);
const loading = ref(true);
const ready = ref(false);
const pendingDelete = ref<BlacklistEntry | null>(null);
const deleting = ref(false);
const togglingIds = reactive(new Set<number>());

const ruleColumnsAll = computed<DataTableColumn<BlacklistEntry>[]>(() => [
  {
    key: "rule",
    label: t("common.rule"),
    fixed: "left",
    tdClass: "min-w-0",
    minWidth: 210,
    tabletMinWidth: 190,
    mobileMinWidth: 160,
    maxWidth: 620,
    grow: 2.0,
  },
  {
    key: "reason",
    label: t("admin.note"),
    tdClass: "min-w-0 text-ink-2",
    minWidth: 160,
    tabletMinWidth: 150,
    maxWidth: 520,
    grow: 1.5,
  },
  {
    key: "hits",
    label: t("blacklist.blockCount"),
    width: 126,
    tabletWidth: 122,
    maxWidth: 136,
    grow: 0.05,
    tdClass: "whitespace-nowrap",
  },
  {
    key: "status",
    label: t("admin.status"),
    tdClass: "whitespace-nowrap",
    width: 124,
    tabletWidth: 118,
    maxWidth: 136,
    grow: 0.04,
    mobileWidth: 96,
  },
  {
    key: "expires",
    label: t("blacklist.expiry"),
    width: 128,
    maxWidth: 140,
    grow: 0.05,
    defaultHidden: true,
    tdClass: "whitespace-nowrap text-ink-2",
  },
  {
    key: "createdAt",
    label: t("admin.created"),
    width: 150,
    tabletWidth: 140,
    maxWidth: 162,
    grow: 0.03,
    defaultHidden: true,
    tdClass: "mono whitespace-nowrap text-[11.5px] text-ink-3",
  },
  {
    key: "actions",
    label: t("admin.actions"),
    align: "right",
    fixed: "right",
    width: 140,
    tabletWidth: 136,
    maxWidth: 148,
    grow: 0.02,
    mobileWidth: 54,
  },
]);

const {
  visibleColumns: ruleColumns,
  hiddenColumns: blacklistHiddenColumns,
  toggleColumn: toggleBlacklistColumn,
  resetColumns: resetBlacklistColumns,
  isDefaultColumns: blacklistColumnsDefault,
} = useTableColumns("blacklist", ruleColumnsAll);

const FILTER_TABS = computed<Array<{ key: string; label: string }>>(() => [
  { key: "all", label: t("admin.all") },
  { key: "ip", label: "IP" },
  { key: "cidr", label: t("admin.ipCidr") },
  { key: "domain", label: t("admin.domain") },
  { key: "url", label: t("common.subscriptionUrl") },
  { key: "sub_id", label: t("admin.subscriptionId") },
  { key: "ua", label: t("blacklist.clientUa") },
]);

const counts = computed<Record<string, number>>(() => {
  const result: Record<string, number> = { all: rules.value.length };
  for (const rule of rules.value) {
    result[rule.type] = (result[rule.type] ?? 0) + 1;
  }
  return result;
});

const filteredRules = computed(() =>
  filterType.value === "all" ? rules.value : rules.value.filter((r) => r.type === filterType.value),
);

const page = ref(1);
const pageSize = useTablePageSize();
const pageCount = computed(() => Math.max(1, Math.ceil(filteredRules.value.length / Math.max(1, pageSize.value))));
const pagedRules = computed(() => {
  const current = Math.min(Math.max(1, page.value), pageCount.value);
  const start = (current - 1) * pageSize.value;
  return filteredRules.value.slice(start, start + pageSize.value);
});
watch(filterType, () => {
  page.value = 1;
});
watch(pageCount, (count) => {
  if (page.value > count) page.value = count;
});
function onPageSizeChange(next: number) {
  pageSize.value = next;
  page.value = 1;
}

const emptyTitle = computed(() =>
  filterType.value === "all" ? t("blacklist.noBlacklistRules") : t("blacklist.noRulesCategory"),
);

const filterTabOptions = computed(() =>
  FILTER_TABS.value.map((tab) => ({
    value: tab.key,
    label: tab.label,
    count: counts.value[tab.key] ?? 0,
  })),
);

let loadSeq = 0;

async function load() {
  const seq = ++loadSeq;
  loading.value = true;
  try {
    const result = await api.blacklist();
    if (seq === loadSeq) rules.value = result;
  } catch (err) {
    if (seq === loadSeq) {
      emit(
        "notify",
        t("blacklist.failedLoadBlacklistReason", {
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

async function toggleRule(rule: BlacklistEntry) {
  if (togglingIds.has(rule.id)) return;
  togglingIds.add(rule.id);
  try {
    const updated = await api.updateBlacklist(rule.id, { enabled: !rule.enabled });
    const idx = rules.value.findIndex((r) => r.id === rule.id);
    if (idx !== -1) rules.value[idx] = updated;
    emit("notify", updated.enabled ? t("blacklist.ruleEnabled") : t("blacklist.ruleDisabled"), "ok");
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("admin.operationFailedReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    togglingIds.delete(rule.id);
  }
}

function requestRemove(rule: BlacklistEntry) {
  pendingDelete.value = rule;
}

async function confirmRemove() {
  const target = pendingDelete.value;
  if (!target) return;
  deleting.value = true;
  try {
    await api.deleteBlacklist(target.id);
    rules.value = rules.value.filter((r) => r.id !== target.id);
    pendingDelete.value = null;
    emit("notify", t("blacklist.ruleDeleted"), "ok");
    emit("changed");
  } catch (err) {
    emit(
      "notify",
      t("admin.deleteFailedReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    deleting.value = false;
  }
}

function addType(): BlacklistType {
  return filterType.value === "all" ? "ip" : (filterType.value as BlacklistType);
}

defineExpose({ reload: load });

onMounted(() => {
  load();
});
</script>

<template>
  <div class="st-page st-page--fill st-page--list">
    <UiPageLoading v-if="!ready" :label="t('blacklist.loadingBlacklistRules')" />
    <template v-else>
    <!-- Toolbar: type filter + actions -->
    <div class="st-card st-toolbar-card">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="st-seg-scroll min-w-0 overflow-x-auto">
          <UiSegmented v-model="filterType" :options="filterTabOptions" :aria-label="t('blacklist.filterBlacklistType')" />
        </div>
        <div class="st-blacklist-actions flex shrink-0 items-center gap-2">
          <TableColumnFilter
            :columns="ruleColumnsAll"
            :hidden="blacklistHiddenColumns"
            :is-default="blacklistColumnsDefault"
            @toggle="toggleBlacklistColumn"
            @reset="resetBlacklistColumns"
          />
          <UiButton :disabled="loading" @click="load" variant="quiet" size="sm">
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
            {{ t("admin.refresh") }}
          </UiButton>
          <UiButton @click="emit('openAdd', addType())" variant="primary" size="sm">
            <Plus class="h-3.5 w-3.5" />
            {{ t("admin.addRule") }}
          </UiButton>
        </div>
      </div>
    </div>

    <!-- Rules table -->
    <div class="st-card st-table-card overflow-hidden">
      <DataTable
        :columns="ruleColumns"
        :rows="pagedRules"
        :row-key="(row) => row.id"
        :label="t('admin.blacklistRules')"
        :loading="loading && rules.length === 0"
        :skeleton-rows="4"
        :empty="!loading && filteredRules.length === 0"
        fill
      >
        <template #cell-rule="{ row: rule }">
          <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
            <el-tag class="st-pill shrink-0">{{ BLACKLIST_TYPE_META[rule.type].label }}</el-tag>
            <el-tag v-if="rule.createdBy === 'auto'" class="st-pill st-pill--warn shrink-0">{{ t("blacklist.automatic") }}</el-tag>
            <span class="mono font-medium break-all text-ink">{{ rule.pattern }}</span>
          </div>
        </template>
        <template #cell-reason="{ row: rule }">
          <span v-if="rule.reason" class="st-rule-reason" :title="rule.reason">
            <BlacklistReason
              :reason="rule.reason"
              @open-log="emit('openLog', $event)"
              @open-subscription="emit('openSubscription', $event)"
            />
          </span>
          <span v-else>—</span>
        </template>
        <template #cell-hits="{ row: rule }">
          <div class="mono text-ink">{{ rule.hitCount }}</div>
          <div v-if="rule.lastHitAt" class="text-[11px] text-ink-3" :title="t('blacklist.lastBlockTime')">
            {{ formatTime(rule.lastHitAt) }}
          </div>
        </template>
        <template #cell-expires="{ row: rule }">{{ formatExpiry(rule.expiresAt) }}</template>
        <template #cell-createdAt="{ row: rule }">{{ formatTime(rule.createdAt) }}</template>
        <template #cell-status="{ row: rule }">
          <div class="flex items-center gap-2">
            <UiSwitch
              :model-value="rule.enabled"
              :disabled="togglingIds.has(rule.id)"
              :label="rule.enabled ? t('blacklist.disableRule') : t('blacklist.enableRule')"
              @update:model-value="toggleRule(rule)"
            />
            <span class="hidden text-[11px] text-ink-3 sm:inline">{{ rule.enabled ? t("admin.enable") : t("admin.disable") }}</span>
          </div>
        </template>
        <template #cell-actions="{ row: rule }">
          <div class="st-table-cell-actions">
            <UiButton
              variant="danger-quiet"
              size="sm"
              :title="t('admin.deleteRule')"
              :aria-label="t('admin.deleteRule')"
              @click="requestRemove(rule)"
            >
              <Trash2 class="h-3.5 w-3.5" />
              {{ t("admin.deleteRule") }}
            </UiButton>
          </div>
        </template>
        <template #mobile="{ row: rule }">
          <MobileCard>
            <template #title>
              <el-tag class="st-pill shrink-0">{{ BLACKLIST_TYPE_META[rule.type].label }}</el-tag>
              <el-tag v-if="rule.createdBy === 'auto'" class="st-pill st-pill--warn shrink-0">{{ t("blacklist.automatic") }}</el-tag>
              <span class="st-mcard-primary break-all">{{ rule.pattern }}</span>
            </template>
            <template v-if="rule.reason" #subtitle>
              <BlacklistReason
                :reason="rule.reason"
                @open-log="emit('openLog', $event)"
                @open-subscription="emit('openSubscription', $event)"
              />
            </template>
            <div class="st-mcard-facts">
              <span class="st-mcard-facts__item">{{ t("common.blocked") }} <span class="mono">{{ t("admin.times", { count: rule.hitCount }) }}</span></span>
              <span v-if="rule.lastHitAt" class="st-mcard-facts__item">
                {{ t("admin.last") }} <span class="mono">{{ formatTime(rule.lastHitAt) }}</span>
              </span>
              <span class="st-mcard-facts__item">{{ t("blacklist.expiryExpiry", { expiry: formatExpiry(rule.expiresAt) }) }}</span>
            </div>
            <template #footer>
              <span class="st-mcard-foot-left">
                <UiSwitch
                  :model-value="rule.enabled"
                  :disabled="togglingIds.has(rule.id)"
                  :label="rule.enabled ? t('blacklist.disableRule') : t('blacklist.enableRule')"
                  @update:model-value="toggleRule(rule)"
                />
                {{ rule.enabled ? t("admin.enabled") : t("common.disabled") }}
              </span>
              <div class="st-mcard-actions">
                <UiButton
                  variant="danger-quiet"
                  size="sm"
                  :title="t('admin.deleteRule')"
                  :aria-label="t('admin.deleteRule')"
                  @click="requestRemove(rule)"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                  {{ t("admin.delete") }}
                </UiButton>
              </div>
            </template>
          </MobileCard>
        </template>
        <template #empty>
          <EmptyState
            :icon="ShieldBan"
            :title="emptyTitle"
            :description="
              filterType === 'all'
                ? t('blacklist.addRulesQuicklyRequestLogsOverview')
                : t('blacklist.switchAnotherCategoryClickAddRule')
            "
          />
        </template>
      </DataTable>
      <UiPagination
        :total="filteredRules.length"
        :page="page"
        :page-size="pageSize"
        :unit="t('blacklist.rules')"
        :disabled="loading"
        @update:page="page = $event"
        @update:page-size="onPageSizeChange"
      />
    </div>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('blacklist.deleteBlacklistRule')"
      :message="pendingDelete ? t('blacklist.confirmDelete', { pattern: pendingDelete.pattern }) : ''"
      :confirm-label="t('admin.deleteRule')"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmRemove"
    />
    </template>
  </div>
</template>
