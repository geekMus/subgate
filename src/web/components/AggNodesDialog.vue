<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  AggFacetItem,
  AggNodeItem,
  AggRegionFacetItem,
  AggSourceFacetItem,
} from "@shared/types";
import { Check, Copy, RefreshCw, Search, Server } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, subscriptionFormatLabel } from "../format";
import { useTablePageSize } from "../tablePageSize";
import DataTable from "./ui/DataTable.vue";
import type { DataTableColumn } from "./ui/dataTable";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    mode: "source" | "profile";
    targetId: number | null;
    title: string;
    initialRegion?: string;
  }>(),
  { initialRegion: "" },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();

const loading = ref(false);
const error = ref("");
const nodes = ref<AggNodeItem[]>([]);
const protocols = ref<AggFacetItem[]>([]);
const regions = ref<AggRegionFacetItem[]>([]);
const sources = ref<AggSourceFacetItem[]>([]);

const sourceMeta = ref({
  format: "",
  lastFetchAt: null as number | null,
  total: 0,
  supportedCount: 0,
  infoCount: 0,
});
const profileMeta = ref({
  totalRaw: 0,
  total: 0,
  filteredOutCount: 0,
  dedupedCount: 0,
});

const search = ref("");
const selectedRegion = ref("");
const selectedProtocol = ref("");
const selectedSourceId = ref("");
const hideInfo = ref(false);
const onlyUnsupported = ref(false);
const page = ref(1);
const pageSize = useTablePageSize();

let loadSeq = 0;

function resetFilters() {
  search.value = "";
  selectedRegion.value = props.initialRegion || "";
  selectedProtocol.value = "";
  selectedSourceId.value = "";
  hideInfo.value = false;
  onlyUnsupported.value = false;
  page.value = 1;
}

async function load() {
  const id = props.targetId;
  if (!props.open || id == null) return;
  const seq = ++loadSeq;
  loading.value = true;
  error.value = "";
  try {
    if (props.mode === "source") {
      const res = await api.aggSourceNodes(id);
      if (seq !== loadSeq) return;
      nodes.value = res.nodes;
      protocols.value = res.protocols;
      regions.value = res.regions;
      sources.value = [];
      sourceMeta.value = {
        format: res.format,
        lastFetchAt: res.lastFetchAt,
        total: res.total,
        supportedCount: res.supportedCount,
        infoCount: res.infoCount,
      };
    } else {
      const res = await api.aggProfileNodes(id);
      if (seq !== loadSeq) return;
      nodes.value = res.nodes;
      protocols.value = res.protocols;
      regions.value = res.regions;
      sources.value = res.sources;
      profileMeta.value = {
        totalRaw: res.totalRaw,
        total: res.total,
        filteredOutCount: res.filteredOutCount,
        dedupedCount: res.dedupedCount,
      };
    }
  } catch (err) {
    if (seq !== loadSeq) return;
    error.value = err instanceof Error ? err.message : t("profiles.failedLoadNodes");
    nodes.value = [];
  } finally {
    if (seq === loadSeq) loading.value = false;
  }
}

watch(
  () => [props.open, props.mode, props.targetId, props.initialRegion] as const,
  ([open]) => {
    if (open) {
      resetFilters();
      void load();
    }
  },
);

watch([search, selectedRegion, selectedProtocol, selectedSourceId, hideInfo, onlyUnsupported], () => {
  page.value = 1;
});

const protocolOptions = computed(() => [
  { value: "", label: t("profiles.allProtocols") },
  ...protocols.value.map((item) => ({
    value: item.name,
    label: `${item.name.toUpperCase()} (${item.count})`,
  })),
]);

const sourceOptions = computed(() => [
  { value: "", label: t("profiles.allSources") },
  ...sources.value.map((item) => ({
    value: String(item.id),
    label: `${item.name} (${item.count})`,
  })),
]);

const filteredNodes = computed(() => {
  const q = search.value.trim().toLowerCase();
  const region = selectedRegion.value;
  const proto = selectedProtocol.value;
  const sid = selectedSourceId.value ? Number(selectedSourceId.value) : 0;
  return nodes.value.filter((node) => {
    if (region && node.region !== region) return false;
    if (proto && node.protocol !== proto) return false;
    if (sid > 0 && node.sourceId !== sid) return false;
    if (hideInfo.value && node.isInfoNode) return false;
    if (onlyUnsupported.value && node.clashSupported) return false;
    if (!q) return true;
    return (
      node.name.toLowerCase().includes(q) ||
      node.server.toLowerCase().includes(q) ||
      node.protocol.toLowerCase().includes(q) ||
      node.region.toLowerCase().includes(q) ||
      (node.sourceName && node.sourceName.toLowerCase().includes(q))
    );
  });
});

const pagedNodes = computed(() => {
  const start = (page.value - 1) * pageSize.value;
  return filteredNodes.value.slice(start, start + pageSize.value);
});

const hasActiveFilter = computed(
  () =>
    Boolean(search.value.trim()) ||
    Boolean(selectedRegion.value) ||
    Boolean(selectedProtocol.value) ||
    Boolean(selectedSourceId.value) ||
    hideInfo.value ||
    onlyUnsupported.value,
);

const dialogDescription = computed(() => {
  if (props.mode === "source") {
    const updated = sourceMeta.value.lastFetchAt
      ? t("profiles.lastFetchedTime", { time: formatFullTime(sourceMeta.value.lastFetchAt) })
      : t("profiles.notFetchedYet");
    return sourceMeta.value.format ? `${subscriptionFormatLabel(sourceMeta.value.format)} · ${updated}` : updated;
  }
  return t("profiles.finalOutputNodesAfterFilteringDedup");
});

function protocolPillClass(protocol: string): string {
  switch (protocol.toLowerCase()) {
    case "vless":
      return "st-pill--accent";
    case "trojan":
      return "st-pill--ok";
    case "hysteria2":
    case "hy2":
    case "tuic":
      return "st-pill--warn";
    case "ss":
    case "ssr":
      return "";
    default:
      return "";
  }
}

function endpointText(node: AggNodeItem): string {
  if (!node.server) return "—";
  if (node.port == null) return node.server;
  return node.server.includes(":") && !node.server.startsWith("[")
    ? `[${node.server}]:${node.port}`
    : `${node.server}:${node.port}`;
}

const nodeColumns = computed<DataTableColumn<AggNodeItem>[]>(() => [
  {
    key: "index",
    label: "#",
    align: "right",
    width: 48,
    maxWidth: 56,
    grow: 0,
    tdClass: "mono text-[11px] text-ink-3",
  },
  {
    key: "region",
    label: t("profiles.region"),
    width: 90,
    maxWidth: 112,
    grow: 0.2,
    tdClass: "whitespace-nowrap text-[12px] text-ink-2",
  },
  {
    key: "name",
    label: t("profiles.nodeName"),
    minWidth: 148,
    grow: 2.2,
    tdClass: "min-w-0",
  },
  {
    key: "protocol",
    label: t("admin.protocol"),
    width: 92,
    maxWidth: 112,
    grow: 0,
    tdClass: "whitespace-nowrap",
  },
  {
    key: "server",
    label: t("profiles.server"),
    minWidth: 136,
    maxWidth: 220,
    grow: 1.2,
    tdClass: "mono min-w-0 text-[12px] text-ink-2",
  },
  {
    key: "transport",
    label: t("profiles.transportTls"),
    width: 96,
    maxWidth: 112,
    grow: 0,
    tdClass: "whitespace-nowrap",
  },
  ...(props.mode === "profile"
    ? [
        {
          key: "sourceName",
          label: t("profiles.source"),
          width: 96,
          maxWidth: 128,
          grow: 0.4,
          tdClass: "min-w-0 text-[12px] text-ink-2",
        } satisfies DataTableColumn<AggNodeItem>,
      ]
    : []),
  {
    key: "actions",
    label: t("admin.actions"),
    align: "right",
    width: 84,
    maxWidth: 96,
    grow: 0,
    tdClass: "whitespace-nowrap",
  },
]);

function nodeRowKey(row: AggNodeItem): number {
  return row.index;
}

function nodeRowClass(row: AggNodeItem): string {
  return row.isInfoNode || !row.clashSupported ? "opacity-65" : "";
}

async function copyNode(node: AggNodeItem) {
  const text = `${node.name} (${endpointText(node)})`;
  try {
    await copyToClipboard(text);
    markCopied(`agg-node:${node.index}`);
    emit("notify", t("profiles.nodeInfoCopied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}
const regionsEl = ref<HTMLElement | null>(null);
const regionsCanScrollLeft = ref(false);
const regionsCanScrollRight = ref(false);
const regionsScrollable = computed(
  () => regionsCanScrollLeft.value || regionsCanScrollRight.value,
);
let regionsResizeObserver: ResizeObserver | null = null;

function updateRegionsScrollState() {
  const el = regionsEl.value;
  if (!el) {
    regionsCanScrollLeft.value = false;
    regionsCanScrollRight.value = false;
    return;
  }
  const maxScrollLeft = el.scrollWidth - el.clientWidth;
  if (maxScrollLeft <= 2) {
    regionsCanScrollLeft.value = false;
    regionsCanScrollRight.value = false;
    return;
  }
  regionsCanScrollLeft.value = el.scrollLeft > 2;
  regionsCanScrollRight.value = el.scrollLeft < maxScrollLeft - 2;
}

watch(
  [regionsEl, () => regions.value.length, () => props.open],
  async ([el]) => {
    regionsResizeObserver?.disconnect();
    regionsResizeObserver = null;
    if (!el) {
      regionsCanScrollLeft.value = false;
      regionsCanScrollRight.value = false;
      return;
    }
    await nextTick();
    updateRegionsScrollState();
    if (typeof ResizeObserver !== "undefined") {
      regionsResizeObserver = new ResizeObserver(() => updateRegionsScrollState());
      regionsResizeObserver.observe(el);
    }
  },
  { flush: "post" },
);

onBeforeUnmount(() => {
  regionsResizeObserver?.disconnect();
  regionsResizeObserver = null;
});
</script>

<template>
  <UiDialog
    :open="open"
    :title="title"
    :description="dialogDescription"
    size="xl"
    dialog-class="st-nodes-el-dialog"
    @update:open="emit('update:open', $event)"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--green" aria-hidden="true">
        <Server class="h-4 w-4" />
      </span>
    </template>

    <div class="st-nodes-dialog">
      <!-- Compact summary strip -->
      <div class="st-nodes-stats">
        <template v-if="mode === 'source'">
          <span class="st-nodes-stat">
            <span class="st-nodes-stat-dot" aria-hidden="true" />
            <span class="st-nodes-stat-label">{{ t("profiles.totalNodes") }}</span>
            <strong class="mono">{{ sourceMeta.total }}</strong>
          </span>
          <span class="st-nodes-stat is-ok">
            <span class="st-nodes-stat-dot" aria-hidden="true" />
            <span class="st-nodes-stat-label">{{ t("profiles.clashSupported") }}</span>
            <strong class="mono text-ok">{{ sourceMeta.supportedCount }}</strong>
          </span>
          <span v-if="sourceMeta.infoCount > 0" class="st-nodes-stat is-warn">
            <span class="st-nodes-stat-dot" aria-hidden="true" />
            <span class="st-nodes-stat-label">{{ t("profiles.infoNodes") }}</span>
            <strong class="mono text-warn">{{ sourceMeta.infoCount }}</strong>
          </span>
          <span v-if="sourceMeta.total - sourceMeta.supportedCount > 0" class="st-nodes-stat is-danger">
            <span class="st-nodes-stat-dot" aria-hidden="true" />
            <span class="st-nodes-stat-label">{{ t("profiles.unsupported") }}</span>
            <strong class="mono text-danger">{{ sourceMeta.total - sourceMeta.supportedCount }}</strong>
          </span>
        </template>
        <template v-else>
          <span class="st-nodes-stat is-ok">
            <span class="st-nodes-stat-dot" aria-hidden="true" />
            <span class="st-nodes-stat-label">{{ t("profiles.outputNodes") }}</span>
            <strong class="mono text-ok">{{ profileMeta.total }}</strong>
          </span>
          <span class="st-nodes-stat">
            <span class="st-nodes-stat-dot" aria-hidden="true" />
            <span class="st-nodes-stat-label">{{ t("profiles.rawNodes") }}</span>
            <strong class="mono">{{ profileMeta.totalRaw }}</strong>
          </span>
          <span v-if="profileMeta.filteredOutCount > 0" class="st-nodes-stat is-warn">
            <span class="st-nodes-stat-dot" aria-hidden="true" />
            <span class="st-nodes-stat-label">{{ t("profiles.filtered") }}</span>
            <strong class="mono">{{ profileMeta.filteredOutCount }}</strong>
          </span>
          <span v-if="profileMeta.dedupedCount > 0" class="st-nodes-stat is-brand">
            <span class="st-nodes-stat-dot" aria-hidden="true" />
            <span class="st-nodes-stat-label">{{ t("profiles.deduped") }}</span>
            <strong class="mono text-brand-text">{{ profileMeta.dedupedCount }}</strong>
          </span>
        </template>
        <span class="st-nodes-stat ml-auto" :class="hasActiveFilter ? 'is-brand is-highlight' : ''">
          <span class="st-nodes-stat-label">{{ hasActiveFilter ? t("profiles.matched") : t("profiles.shown") }}</span>
          <strong class="mono" :class="hasActiveFilter ? 'text-brand-text' : 'text-ink-2'">{{ filteredNodes.length }}</strong>
        </span>
      </div>

      <!-- Filter controls -->
      <div class="st-nodes-filters">
        <div class="w-full sm:w-auto sm:min-w-[200px] sm:flex-1">
          <el-input
            v-model="search"
            clearable
            :placeholder="t('profiles.searchNodeNameHostProtocol')"
            :aria-label="t('profiles.searchNodes')"
          >
            <template #prefix>
              <Search class="h-3.5 w-3.5 text-ink-3" />
            </template>
          </el-input>
        </div>
        <div class="w-full sm:w-[160px]">
          <UiSelect
            v-model="selectedProtocol"
            :options="protocolOptions"
            :aria-label="t('profiles.filterProtocol')"
          />
        </div>
        <div v-if="mode === 'profile' && sources.length > 1" class="w-full sm:w-[180px]">
          <UiSelect
            v-model="selectedSourceId"
            :options="sourceOptions"
            :aria-label="t('profiles.filterSource')"
          />
        </div>
        <div v-if="mode === 'source'" class="flex flex-wrap items-center gap-3 text-xs text-ink-2">
          <label class="flex cursor-pointer items-center gap-1.5 whitespace-nowrap">
            <UiSwitch v-model="hideInfo" :label="t('profiles.hideInfoNodes')" />
            <span>{{ t("profiles.hideInfoNodes") }}</span>
          </label>
          <label
            v-if="sourceMeta.total - sourceMeta.supportedCount > 0"
            class="flex cursor-pointer items-center gap-1.5 whitespace-nowrap"
          >
            <UiSwitch v-model="onlyUnsupported" :label="t('profiles.unsupportedOnly')" />
            <span>{{ t("profiles.unsupportedOnly") }}</span>
          </label>
        </div>
      </div>

      <!-- Region chips -->
      <div v-if="regions.length > 0" class="st-nodes-regions-block">
        <div
          class="st-nodes-regions-wrap"
          :class="{
            'has-fade-left': regionsCanScrollLeft,
            'has-fade-right': regionsCanScrollRight,
          }"
        >
          <div
            ref="regionsEl"
            class="st-nodes-regions"
            role="tablist"
            :aria-label="t('profiles.filterRegion')"
            @scroll.passive="updateRegionsScrollState"
          >
            <button
              type="button"
              class="st-nodes-chip"
              :class="{ 'is-active': selectedRegion === '' }"
              @click="selectedRegion = ''"
            >
              {{ t("profiles.allRegions") }}
              <span class="mono">{{ nodes.length }}</span>
            </button>
            <button
              v-for="region in regions"
              :key="region.name"
              type="button"
              class="st-nodes-chip"
              :class="{ 'is-active': selectedRegion === region.name }"
              @click="selectedRegion = selectedRegion === region.name ? '' : region.name"
            >
              {{ region.name }}
              <span class="mono">{{ region.count }}</span>
            </button>
          </div>
        </div>
        <p v-if="regionsScrollable" class="st-nodes-regions-hint">
          {{ t("profiles.swipeSeeMore") }}
        </p>
      </div>

      <!-- Body -->
      <div v-if="loading" class="st-nodes-state">
        <RefreshCw class="h-4 w-4 animate-spin text-ink-3" />
        <span>{{ t("profiles.loadingNodes") }}</span>
      </div>
      <div v-else-if="error" class="st-nodes-state text-danger">
        <span>{{ error }}</span>
        <UiButton variant="quiet" size="sm" @click="load">{{ t("admin.retry") }}</UiButton>
      </div>
      <div v-else-if="filteredNodes.length === 0" class="st-nodes-empty">
        <EmptyState
          :icon="Server"
          :title="nodes.length === 0 ? t('profiles.noNodesAvailable') : t('profiles.noMatchingNodes')"
          :description="nodes.length === 0 ? t('profiles.refreshSubscriptionSourceFirstViewNodes') : t('profiles.tryClearingSearchChangingFilters')"
        >
          <template v-if="hasActiveFilter" #action>
            <UiButton variant="quiet" size="sm" @click="resetFilters">{{ t("admin.resetFilters") }}</UiButton>
          </template>
        </EmptyState>
      </div>
      <template v-else>
        <div class="st-nodes-table-card">
          <DataTable
            :columns="nodeColumns"
            :rows="pagedNodes"
            :row-key="nodeRowKey"
            :row-class="nodeRowClass"
            :label="title"
            :fill="false"
            table-class="st-nodes-data-table"
          >
            <template #cell-name="{ row }">
              <div class="flex min-w-0 items-center gap-1.5">
                <span class="truncate font-medium text-ink" :title="row.name">{{ row.name }}</span>
                <el-tag v-if="row.isInfoNode" class="st-pill st-pill--compact st-pill--warn shrink-0">{{ t("profiles.info") }}</el-tag>
                <el-tag v-if="!row.clashSupported" class="st-pill st-pill--compact st-pill--danger shrink-0">{{ t("profiles.unsupported") }}</el-tag>
              </div>
            </template>
            <template #cell-protocol="{ row }">
              <el-tag
                class="st-pill st-pill--compact mono uppercase"
                :class="protocolPillClass(row.protocol)"
                :title="row.protocol.toUpperCase()"
              >
                {{ row.protocol }}
              </el-tag>
            </template>
            <template #cell-server="{ row }">
              <span class="block truncate" :title="endpointText(row)">{{ endpointText(row) }}</span>
            </template>
            <template #cell-transport="{ row }">
              <div class="flex flex-wrap items-center gap-1">
                <el-tag v-if="row.network" class="st-pill st-pill--compact mono uppercase">{{ row.network }}</el-tag>
                <el-tag v-if="row.tls" class="st-pill st-pill--compact st-pill--ok">TLS</el-tag>
                <span v-if="!row.network && !row.tls" class="text-[11px] text-ink-3">—</span>
              </div>
            </template>
            <template #cell-sourceName="{ row }">
              <span class="block truncate" :title="row.sourceName">{{ row.sourceName }}</span>
            </template>
            <template #cell-actions="{ row }">
              <UiButton
                variant="ghost"
                size="sm"
                class="st-nodes-copy-btn"
                :title="isCopied(`agg-node:${row.index}`) ? t('common.copied') : t('profiles.copyNodeInfo')"
                :aria-label="isCopied(`agg-node:${row.index}`) ? t('common.copied') : t('profiles.copyNodeInfo')"
                @click="copyNode(row)"
              >
                <Check v-if="isCopied(`agg-node:${row.index}`)" class="h-3.5 w-3.5 text-ok" />
                <Copy v-else class="h-3.5 w-3.5" />
                <span>{{ isCopied(`agg-node:${row.index}`) ? t("common.copied") : t("common.copy") }}</span>
              </UiButton>
            </template>
            <template #mobile="{ row }">
              <div
                class="st-nodes-mobile-card"
                :class="{ 'opacity-65': row.isInfoNode || !row.clashSupported }"
              >
                <div class="st-nodes-mobile-head">
                  <p class="min-w-0 flex-1 truncate text-[13px] font-medium leading-snug text-ink" :title="row.name">{{ row.name }}</p>
                  <span class="mono shrink-0 text-[11px] text-ink-3">#{{ row.index }}</span>
                  <UiButton
                    variant="ghost"
                    size="sm"
                    class="st-nodes-mobile-copy shrink-0"
                    :title="isCopied(`agg-node:${row.index}`) ? t('common.copied') : t('profiles.copyNodeInfo')"
                    :aria-label="isCopied(`agg-node:${row.index}`) ? t('common.copied') : t('profiles.copyNodeInfo')"
                    @click="copyNode(row)"
                  >
                    <Check v-if="isCopied(`agg-node:${row.index}`)" class="h-3.5 w-3.5 text-ok" />
                    <Copy v-else class="h-3.5 w-3.5" />
                    <span>{{ isCopied(`agg-node:${row.index}`) ? t("common.copied") : t("common.copy") }}</span>
                  </UiButton>
                </div>
                <p class="st-nodes-mobile-endpoint mono truncate" :title="endpointText(row)">{{ endpointText(row) }}</p>
                <div class="st-nodes-mobile-meta">
                  <span class="text-[11px] text-ink-2 whitespace-nowrap">{{ row.region }}</span>
                  <el-tag
                    class="st-pill st-pill--compact mono uppercase"
                    :class="protocolPillClass(row.protocol)"
                    :title="row.protocol.toUpperCase()"
                  >
                    {{ row.protocol }}
                  </el-tag>
                  <el-tag v-if="row.network" class="st-pill st-pill--compact mono uppercase">{{ row.network }}</el-tag>
                  <el-tag v-if="row.tls" class="st-pill st-pill--compact st-pill--ok">TLS</el-tag>
                  <el-tag v-if="row.isInfoNode" class="st-pill st-pill--compact st-pill--warn">{{ t("profiles.info") }}</el-tag>
                  <el-tag v-if="!row.clashSupported" class="st-pill st-pill--compact st-pill--danger">{{ t("profiles.unsupported") }}</el-tag>
                  <span v-if="mode === 'profile' && row.sourceName" class="text-[11px] text-ink-3 truncate max-w-[140px]" :title="row.sourceName">· {{ row.sourceName }}</span>
                </div>
              </div>
            </template>
          </DataTable>
        </div>

        <div class="st-nodes-pagination">
          <UiPagination
            v-model:page="page"
            v-model:page-size="pageSize"
            :total="filteredNodes.length"
          />
        </div>
      </template>
    </div>

    <template #footer>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("common.close") }}</UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-nodes-dialog {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}
.st-nodes-stats {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
  font-size: 12px;
}
.st-nodes-stat {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 30px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}
.st-nodes-stat-dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--st-ink-3);
  flex: none;
}
.st-nodes-stat.is-ok .st-nodes-stat-dot { background: var(--st-ok); }
.st-nodes-stat.is-warn .st-nodes-stat-dot { background: var(--st-warn); }
.st-nodes-stat.is-danger .st-nodes-stat-dot { background: var(--st-danger); }
.st-nodes-stat.is-brand .st-nodes-stat-dot { background: var(--st-brand); }
.st-nodes-stat.is-highlight {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
}
.st-nodes-stat-label {
  color: var(--st-ink-3);
  font-size: 11.5px;
}
.st-nodes-filters {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-nodes-regions {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}
.st-nodes-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-nodes-chip span {
  color: var(--st-ink-3);
  font-size: 11px;
}
@media (hover: hover) and (pointer: fine) {
  .st-nodes-chip:hover {
    border-color: var(--st-line-2);
    background: var(--st-bg-soft);
  }
}
.st-nodes-chip.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}
.st-nodes-chip.is-active span {
  color: var(--st-brand-text);
}
.st-nodes-state {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 160px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  color: var(--st-ink-3);
  font-size: 12.5px;
}
.st-nodes-empty {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: center;
  min-height: 160px;
  padding: 20px 16px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}
.st-nodes-table-card {
  display: flex;
  flex: none;
  flex-direction: column;
  min-width: 0;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  overflow-x: hidden;
}
.st-nodes-regions-block {
  flex: none;
  min-width: 0;
}
.st-nodes-regions-wrap {
  position: relative;
  min-width: 0;
}
.st-nodes-regions-hint {
  display: none;
}
.st-nodes-mobile-card {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 12px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  min-width: 0;
  transition:
    background-color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease);
}
.st-nodes-mobile-card:active {
  background: var(--st-bg-soft);
  border-color: var(--st-line-2);
}
.st-nodes-mobile-head {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.st-nodes-mobile-endpoint {
  margin: 0;
  font-size: 11.5px;
  line-height: 1.4;
  color: var(--st-ink-3);
}
.st-nodes-mobile-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}
.st-nodes-copy-btn.el-button {
  min-height: 28px;
  padding: 0 8px;
  font-size: 11.5px;
}
.st-nodes-mobile-copy.el-button {
  min-height: 32px;
  padding: 0 9px;
  font-size: 11.5px;
}
.st-nodes-pagination {
  flex: none;
  padding-top: 2px;
}
@media (min-width: 640px) and (min-height: 580px) {
  .st-nodes-dialog {
    flex: 1 1 auto;
    min-height: 0;
  }
  .st-nodes-table-card {
    flex: 0 1 auto;
    min-height: 0;
    max-height: none;
    overflow-y: auto;
    overflow-x: hidden;
  }
}
@media (min-width: 640px) and (max-height: 579px) {
  .st-nodes-table-card {
    max-height: clamp(200px, 50vh, 340px);
    overflow-y: auto;
  }
}
@media (max-width: 639px) {
  .st-nodes-stats {
    gap: 6px;
    padding: 0;
  }
  .st-nodes-regions-wrap::before,
  .st-nodes-regions-wrap::after {
    content: "";
    position: absolute;
    top: 0;
    bottom: 8px;
    width: 24px;
    pointer-events: none;
    opacity: 0;
    transition: opacity var(--st-t-fast) var(--st-ease);
    z-index: 1;
  }
  .st-nodes-regions-wrap::before {
    left: 0;
    background: linear-gradient(to right, var(--st-bg), transparent);
  }
  .st-nodes-regions-wrap::after {
    right: 0;
    background: linear-gradient(to left, var(--st-bg), transparent);
  }
  .st-nodes-regions-wrap.has-fade-left::before,
  .st-nodes-regions-wrap.has-fade-right::after {
    opacity: 1;
  }
  .st-nodes-regions {
    flex-wrap: nowrap;
    max-height: none;
    overflow-x: auto;
    overflow-y: hidden;
    -webkit-overflow-scrolling: touch;
    scrollbar-width: thin;
    scrollbar-color: var(--st-line-2) transparent;
    padding: 2px 4px 8px;
  }
  .st-nodes-regions::-webkit-scrollbar {
    height: 4px;
  }
  .st-nodes-regions::-webkit-scrollbar-track {
    background: transparent;
  }
  .st-nodes-regions::-webkit-scrollbar-thumb {
    background: var(--st-line-2);
    border-radius: 999px;
  }
  .st-nodes-regions-hint {
    display: block;
    margin: 2px 2px 0;
    font-size: 11px;
    line-height: 1.3;
    color: var(--st-ink-3);
  }
  .st-nodes-chip {
    flex: none;
    white-space: nowrap;
  }
  .st-nodes-table-card {
    flex: none;
    border: 0;
    border-radius: 0;
    background: transparent;
  }
  .st-nodes-table-card :deep(.st-mobile-list-items) {
    gap: 8px;
  }
  .st-nodes-table-card :deep(.st-mobile-list-item + .st-mobile-list-item) {
    border-top: 0;
  }
}
</style>

<style>
@media (min-width: 640px) and (min-height: 580px) {
  .st-el-dialog.el-dialog.st-nodes-el-dialog {
    max-height: 92dvh;
  }
  .st-el-dialog.el-dialog.st-nodes-el-dialog .st-dialog-body {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
}
</style>
