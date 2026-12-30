<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AggProfileView, AggSourceInput, AggSourceView } from "@shared/types";
import {
  Check,
  ChevronRight,
  Clock,
  Copy,
  FileText,
  Pencil,
  Plus,
  RefreshCw,
  Rss,
  Search,
  Server,
  Trash2,
  Upload,
} from "lucide-vue-next";
import { computed, onMounted, reactive, ref } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatBytes, formatFullTime, formatTime } from "../format";
import AggNodesDialog from "./AggNodesDialog.vue";
import AggSourceLogsDialog from "./AggSourceLogsDialog.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiCollapse from "./ui/UiCollapse.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const REFRESH_MIN_MINUTES = 1;
const REFRESH_MAX_MINUTES = 525_600;
const REFRESH_CONCURRENCY = 6;

const { isCopied, markCopied } = useCopyFeedback();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const items = ref<AggSourceView[]>([]);
const profiles = ref<AggProfileView[]>([]);
const loading = ref(true);
const ready = ref(false);

// Concurrent per-source operation sets
const refreshingIds = reactive(new Set<number>());
const togglingIds = reactive(new Set<number>());

// Bounded-concurrency batch refresh progress
const batchRefreshing = ref(false);
const batchProgress = reactive({ done: 0, total: 0, ok: 0, failed: 0 });

// Search / filter / sort
const search = ref("");
const statusFilter = ref("all");
const sortMode = ref("default");

const defaultRefreshMinutes = ref(360);
const defaultDialogOpen = ref(false);
const defaultForm = reactive({ refreshInterval: "" });
const defaultFormError = ref("");
const savingDefault = ref(false);

const formOpen = ref(false);
const editing = ref<AggSourceView | null>(null);
const form = reactive({
  name: "",
  url: "",
  internalUrl: "",
  userAgent: "",
  note: "",
  refreshInterval: "",
  enabled: true,
  pauseRefresh: false,
});
const formError = ref("");
const saving = ref(false);

const importOpen = ref(false);
const importForm = reactive({ text: "", userAgent: "" });
const importError = ref("");
const importing = ref(false);

const pendingDelete = ref<AggSourceView | null>(null);
const deleting = ref(false);

const nodesDialog = reactive({
  open: false,
  sourceId: null as number | null,
  title: "",
});

const profileRefCountMap = computed(() => {
  const counts = new Map<number, number>();
  for (const profile of profiles.value) {
    for (const sid of profile.sourceIds) {
      counts.set(sid, (counts.get(sid) ?? 0) + 1);
    }
  }
  return counts;
});

const summary = computed(() => {
  const list = items.value;
  let remainingBytes = 0;
  let hasTraffic = false;
  for (const item of list) {
    if (!item.enabled || item.total == null || item.total <= 0) continue;
    hasTraffic = true;
    const used = (item.upload ?? 0) + (item.download ?? 0);
    remainingBytes += Math.max(0, item.total - used);
  }
  return {
    total: list.length,
    enabled: list.filter((item) => item.enabled).length,
    nodes: list.reduce((sum, item) => sum + (item.enabled ? item.nodeCount : 0), 0),
    remaining: hasTraffic ? formatBytes(remainingBytes) : "—",
    errors: list.filter((item) => item.enabled && item.lastStatus === "error").length,
  };
});

const batchPercent = computed(() => {
  if (batchProgress.total <= 0) return 0;
  return Math.min(100, Math.round((batchProgress.done / batchProgress.total) * 100));
});

const statusOptions = computed(() => [
  { label: t("admin.all"), value: "all" },
  { label: t("sources.healthy"), value: "ok" },
  { label: t("admin.error"), value: "error" },
  { label: t("common.disabled"), value: "disabled" },
]);

const sortOptions = computed(() => [
  { value: "default", label: t("sources.defaultOrder") },
  { value: "nodes", label: t("sources.mostNodes") },
  { value: "expire", label: t("sources.expiringSoon") },
  { value: "traffic", label: t("sources.trafficUsage") },
  { value: "recent", label: t("sources.lastRefreshed") },
]);

const filteredItems = computed(() => {
  const q = search.value.trim().toLowerCase();
  const list = items.value.filter((item) => {
    if (statusFilter.value === "ok" && (!item.enabled || item.lastStatus !== "ok")) return false;
    if (statusFilter.value === "error" && (!item.enabled || item.lastStatus !== "error")) return false;
    if (statusFilter.value === "disabled" && item.enabled) return false;
    if (!q) return true;
    return (
      item.name.toLowerCase().includes(q) ||
      item.host.toLowerCase().includes(q) ||
      item.note.toLowerCase().includes(q) ||
      item.format.toLowerCase().includes(q)
    );
  });
  const sorted = [...list];
  if (sortMode.value === "nodes") {
    sorted.sort((a, b) => b.nodeCount - a.nodeCount || a.id - b.id);
  } else if (sortMode.value === "expire") {
    sorted.sort((a, b) => {
      const ae = a.expireAt && a.expireAt > 0 ? a.expireAt : Number.MAX_SAFE_INTEGER;
      const be = b.expireAt && b.expireAt > 0 ? b.expireAt : Number.MAX_SAFE_INTEGER;
      return ae - be || a.id - b.id;
    });
  } else if (sortMode.value === "traffic") {
    sorted.sort((a, b) => (trafficPercent(b) ?? -1) - (trafficPercent(a) ?? -1) || a.id - b.id);
  } else if (sortMode.value === "recent") {
    sorted.sort((a, b) => (b.lastFetchAt ?? 0) - (a.lastFetchAt ?? 0) || a.id - b.id);
  }
  return sorted;
});

function formatCompactInterval(minutes: number): string {
  const safe = Number.isFinite(minutes) && minutes > 0 ? Math.round(minutes) : 360;
  if (safe >= 60 && safe % 60 === 0) {
    return `${safe / 60}h`;
  }
  return `${safe}m`;
}

function formatIntervalDuration(minutes: number): string {
  const safe = Number.isFinite(minutes) && minutes > 0 ? Math.round(minutes) : 360;
  if (safe >= 60 && safe % 60 === 0) {
    return t("sources.hoursH", { hours: safe / 60 });
  }
  return t("sources.minutesMin", { minutes: safe });
}

const defaultIntervalLabel = computed(() => formatIntervalDuration(defaultRefreshMinutes.value));

function metaLineText(item: AggSourceView): string {
  const parts: string[] = [];
  parts.push(item.lastFetchAt ? formatTime(item.lastFetchAt) : t("sources.notRefreshed"));
  const mins = item.refreshIntervalMinutes > 0 ? item.refreshIntervalMinutes : defaultRefreshMinutes.value;
  parts.push(t("sources.everyInterval", { interval: formatCompactInterval(mins) }));
  const refs = profileRefCountMap.value.get(item.id) ?? 0;
  if (refs > 0) parts.push(t("sources.usedCountGroup", { count: refs }));
  return parts.join(" · ");
}

function parseRefreshMinutes(raw: string): { ok: true; minutes: number } | { ok: false; error: string } {
  const trimmed = raw.trim();
  if (trimmed === "") return { ok: true, minutes: 0 };
  if (!/^\d+$/.test(trimmed)) {
    return { ok: false, error: t("sources.refreshIntervalMustIntegerBetween1") };
  }
  const minutes = Number(trimmed);
  if (!Number.isSafeInteger(minutes) || minutes < REFRESH_MIN_MINUTES || minutes > REFRESH_MAX_MINUTES) {
    return { ok: false, error: t("sources.refreshIntervalMustIntegerBetween1") };
  }
  return { ok: true, minutes };
}

function upsertSource(next: AggSourceView) {
  const idx = items.value.findIndex((row) => row.id === next.id);
  if (idx >= 0) {
    items.value = items.value.map((row) => (row.id === next.id ? next : row));
  } else {
    items.value = [...items.value, next];
  }
}

async function load() {
  loading.value = true;
  try {
    const [sourceRes, profileRes] = await Promise.all([
      api.aggSources(),
      api.aggProfiles().catch(() => ({ items: [] as AggProfileView[] })),
    ]);
    items.value = sourceRes.items;
    profiles.value = profileRes.items;
    defaultRefreshMinutes.value = sourceRes.defaultRefreshIntervalMinutes || 360;
  } catch (err) {
    emit(
      "notify",
      t("sources.failedLoadSourcesReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    loading.value = false;
    ready.value = true;
  }
}

function openNodes(item: AggSourceView) {
  nodesDialog.sourceId = item.id;
  nodesDialog.title = t("sources.nodesName", { name: item.name });
  nodesDialog.open = true;
}

const logsDialog = reactive<{ open: boolean; source: AggSourceView | null }>({
  open: false,
  source: null,
});

function openLogs(item: AggSourceView) {
  logsDialog.source = item;
  logsDialog.open = true;
}

function openCreate() {
  editing.value = null;
  Object.assign(form, { name: "", url: "", internalUrl: "", userAgent: "", note: "", refreshInterval: "", enabled: true, pauseRefresh: false });
  formError.value = "";
  formOpen.value = true;
}

function sourceHostText(item: AggSourceView): string {
  return item.host || t("sources.unknownDomain");
}

async function copySourceUrl(item: AggSourceView) {
  if (!item.url) return;
  try {
    await copyToClipboard(item.url);
    markCopied(`agg-source:${item.id}`);
    emit("notify", t("common.subscriptionUrlCopied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

function openEdit(item: AggSourceView) {
  editing.value = item;
  Object.assign(form, {
    name: item.name,
    url: item.url,
    internalUrl: item.internalUrl || "",
    userAgent: item.userAgent,
    note: item.note,
    pauseRefresh: item.pauseRefresh,
    refreshInterval: item.refreshIntervalMinutes > 0 ? String(item.refreshIntervalMinutes) : "",
    enabled: item.enabled,
  });
  formError.value = "";
  formOpen.value = true;
}

function openDefaultSettings() {
  defaultForm.refreshInterval = String(defaultRefreshMinutes.value || 360);
  defaultFormError.value = "";
  defaultDialogOpen.value = true;
}

function closeDefaultSettings() {
  if (savingDefault.value) return;
  defaultDialogOpen.value = false;
}

async function saveDefaultSettings() {
  if (savingDefault.value) return;
  const parsed = parseRefreshMinutes(defaultForm.refreshInterval);
  if (!parsed.ok || parsed.minutes < REFRESH_MIN_MINUTES) {
    defaultFormError.value = parsed.ok ? t("sources.refreshIntervalMustIntegerBetween1") : parsed.error;
    return;
  }
  savingDefault.value = true;
  defaultFormError.value = "";
  try {
    const settings = await api.getSettings();
    const saved = await api.saveSettings({
      ...settings,
      aggDefaultRefreshMinutes: parsed.minutes,
    });
    defaultRefreshMinutes.value = saved.aggDefaultRefreshMinutes || 360;
    defaultDialogOpen.value = false;
    emit(
      "notify",
      t("sources.defaultRefreshIntervalUpdatedInterval", {
        interval: formatIntervalDuration(defaultRefreshMinutes.value),
      }),
      "ok",
    );
  } catch (err) {
    defaultFormError.value = t("sources.failedSaveDefaultRefreshIntervalReason", {
      reason: err instanceof Error ? err.message : t("common.unknownError"),
    });
  } finally {
    savingDefault.value = false;
  }
}

function closeForm() {
  if (saving.value) return;
  formOpen.value = false;
}

async function submitForm() {
  if (saving.value) return;
  const url = form.url.trim();
  const internalUrl = form.internalUrl.trim();
  if (!url && !internalUrl) {
    formError.value = t("sources.enterLeastSubscriptionUrlInternalUrl");
    return;
  }
  const interval = parseRefreshMinutes(form.refreshInterval);
  if (!interval.ok) {
    formError.value = interval.error;
    return;
  }
  const prev = editing.value;
  const shouldTriggerFetch =
    !prev ||
    url !== prev.url ||
    internalUrl !== (prev.internalUrl ?? "") ||
    form.userAgent.trim() !== prev.userAgent;
  const payload: AggSourceInput = {
    name: form.name.trim() || undefined,
    url,
    internalUrl,
    userAgent: form.userAgent.trim(),
    note: form.note.trim(),
    enabled: form.enabled,
    pauseRefresh: form.pauseRefresh,
    refreshIntervalMinutes: interval.minutes,
    skipFetch: true,
  };
  saving.value = true;
  formError.value = "";
  try {
    const saved = prev
      ? await api.updateAggSource(prev.id, payload)
      : await api.createAggSource(payload);
    upsertSource(saved);
    formOpen.value = false;
    emit(
      "notify",
      prev
        ? t("sources.sourceNameSaved", { name: saved.name })
        : t("sources.sourceNameAddedFetchingBackground", { name: saved.name }),
      "ok",
    );
    if (shouldTriggerFetch && saved.enabled && !saved.pauseRefresh) {
      void refreshOne(saved, false);
    }
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("sources.failedSaveSource");
  } finally {
    saving.value = false;
  }
}

function parseImportLines(raw: string): Array<{ name?: string; url: string }> {
  const out: Array<{ name?: string; url: string }> = [];
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const pipeIdx = trimmed.indexOf("|");
    if (pipeIdx > 0) {
      const name = trimmed.slice(0, pipeIdx).trim();
      const url = trimmed.slice(pipeIdx + 1).trim();
      if (/^https?:\/\//i.test(url)) {
        out.push({ name: name || undefined, url });
        continue;
      }
    }
    const urlMatch = trimmed.match(/https?:\/\/\S+/i);
    if (urlMatch) {
      const url = urlMatch[0];
      const name = trimmed.replace(url, "").trim();
      out.push({ name: name || undefined, url });
    }
  }
  return out;
}

const parsedImportEntries = computed(() => parseImportLines(importForm.text));

function openImport() {
  importForm.text = "";
  importForm.userAgent = "";
  importError.value = "";
  importOpen.value = true;
}

async function runConcurrentPool<T>(
  list: T[],
  limit: number,
  worker: (item: T) => Promise<void>,
) {
  let index = 0;
  const count = Math.min(Math.max(1, limit), list.length);
  const runners = Array.from({ length: count }, async () => {
    while (index < list.length) {
      const current = list[index++]!;
      await worker(current);
    }
  });
  await Promise.all(runners);
}

async function submitImport() {
  if (importing.value) return;
  const entries = parsedImportEntries.value;
  if (entries.length === 0) {
    importError.value = t("sources.noValidHttpHttpsSubscriptionUrls");
    return;
  }
  importing.value = true;
  importError.value = "";
  const created: AggSourceView[] = [];
  let failed = 0;
  try {
    await runConcurrentPool(entries, REFRESH_CONCURRENCY, async (entry) => {
      try {
        const saved = await api.createAggSource({
          name: entry.name,
          url: entry.url,
          userAgent: importForm.userAgent.trim(),
          enabled: true,
          skipFetch: true,
        });
        created.push(saved);
        upsertSource(saved);
      } catch {
        failed += 1;
      }
    });
    importOpen.value = false;
    emit(
      "notify",
      failed > 0
        ? t("sources.importSummary", { created: created.length, failed })
        : t("sources.importedCreatedSourcesFetchingBackground", { created: created.length }),
      failed > 0 && created.length === 0 ? "err" : "ok",
    );
    if (created.length > 0) {
      void refreshSourcesBatch(created);
    }
  } finally {
    importing.value = false;
  }
}

async function toggleEnabled(item: AggSourceView, nextEnabled: boolean) {
  if (togglingIds.has(item.id)) return;
  togglingIds.add(item.id);
  try {
    const saved = await api.updateAggSource(item.id, { enabled: nextEnabled });
    upsertSource(saved);
    emit(
      "notify",
      nextEnabled
        ? t("sources.enabledName", { name: saved.name })
        : t("sources.disabledName", { name: saved.name }),
      "ok",
    );
  } catch (err) {
    emit(
      "notify",
      t("sources.failedUpdateStatusReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    togglingIds.delete(item.id);
  }
}

function cardToneClass(item: AggSourceView): string {
  if (refreshingIds.has(item.id)) return "is-syncing";
  if (!item.enabled) return "is-disabled";
  if (item.lastStatus === "error") return "is-error";
  if (item.lastStatus === "ok") return "is-ok";
  return "is-pending";
}

function rightBadge(item: AggSourceView): { label: string; className: string; title: string } {
  if (refreshingIds.has(item.id)) {
    return { label: t("admin.refreshing"), className: "st-pill--accent", title: "" };
  }
  if (!item.enabled) {
    return { label: t("common.disabled"), className: "", title: "" };
  }
  if (item.lastStatus === "error") {
    return { label: t("sources.fetchFailed"), className: "st-pill--danger", title: item.lastError };
  }
  if (item.expireAt != null && item.expireAt > 0) {
    const ms = item.expireAt * 1000;
    const diff = ms - Date.now();
    const title = formatFullTime(ms);
    if (diff <= 0) return { label: t("admin.expired"), className: "st-pill--danger", title };
    if (diff < 86_400_000) return { label: t("admin.lessThan1Day"), className: "st-pill--warn", title };
    const days = Math.ceil(diff / 86_400_000);
    if (days <= 7) return { label: t("admin.expiresCountDay", { count: days }), className: "st-pill--warn", title };
    return { label: t("admin.daysLeft", { count: days }), className: "st-pill--ok", title };
  }
  if (item.lastStatus === "ok") {
    return { label: t("sources.healthy"), className: "st-pill--ok", title: "" };
  }
  return { label: t("admin.pendingFetch"), className: "st-pill--warn", title: "" };
}

function trafficText(item: AggSourceView): string {
  if (item.total == null || item.total <= 0) return "";
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return `${formatBytes(used)} / ${formatBytes(item.total)}`;
}

function trafficRemaining(item: AggSourceView): string | null {
  if (item.total == null || item.total <= 0) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return formatBytes(Math.max(0, item.total - used));
}

function trafficPercent(item: AggSourceView): number | null {
  if (item.total == null || item.total <= 0) return null;
  const used = (item.upload ?? 0) + (item.download ?? 0);
  return Math.min(100, Math.round((used / item.total) * 100));
}

async function refreshOne(item: AggSourceView, quiet = false): Promise<boolean> {
  if (refreshingIds.has(item.id)) return false;
  if (item.pauseRefresh) {
    if (!quiet) emit("notify", t("sources.sourcePausedNotRefreshed"));
    return false;
  }
  refreshingIds.add(item.id);
  try {
    const res = await api.refreshAggSource(item.id);
    upsertSource(res.source);
    if (!quiet) {
      if (res.ok) {
        emit(
          "notify",
          t("sources.refreshedNameCountNode", {
            name: res.source.name,
            count: res.source.nodeCount,
          }),
          "ok",
        );
      } else {
        emit(
          "notify",
          t("sources.failedRefreshNameReason", {
            name: res.source.name,
            reason: res.error || t("common.unknownError"),
          }),
          "err",
        );
      }
    }
    return res.ok;
  } catch (err) {
    if (!quiet) {
      emit(
        "notify",
        t("sources.refreshFailedReason", {
          reason: err instanceof Error ? err.message : t("common.unknownError"),
        }),
        "err",
      );
    }
    return false;
  } finally {
    refreshingIds.delete(item.id);
  }
}

async function refreshSourcesBatch(targets: AggSourceView[]) {
  if (batchRefreshing.value) return;
  const active = targets.filter((item) => item.enabled && !refreshingIds.has(item.id));
  if (active.length === 0) return;
  batchRefreshing.value = true;
  Object.assign(batchProgress, { done: 0, total: active.length, ok: 0, failed: 0 });
  try {
    await runConcurrentPool(active, REFRESH_CONCURRENCY, async (source) => {
      const ok = await refreshOne(source, true);
      batchProgress.done += 1;
      if (ok) batchProgress.ok += 1;
      else batchProgress.failed += 1;
    });
    emit(
      "notify",
      batchProgress.failed > 0
        ? t("sources.concurrentRefreshDoneOkOkFailed", {
            ok: batchProgress.ok,
            failed: batchProgress.failed,
          })
        : t("sources.refreshedOkSourcesConcurrently", { ok: batchProgress.ok }),
      batchProgress.failed > 0 ? "err" : "ok",
    );
  } finally {
    batchRefreshing.value = false;
  }
}

function refreshAll() {
  const targets = items.value.filter((item) => item.enabled && !item.pauseRefresh);
  if (targets.length === 0) return;
  void refreshSourcesBatch(targets);
}

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  try {
    await api.deleteAggSource(target.id);
    items.value = items.value.filter((row) => row.id !== target.id);
    profiles.value = profiles.value.map((profile) => ({
      ...profile,
      sourceIds: profile.sourceIds.filter((sid) => sid !== target.id),
    }));
    pendingDelete.value = null;
    emit("notify", t("sources.sourceNameDeleted", { name: target.name }), "ok");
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

onMounted(() => {
  void load();
});
</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="!ready" :label="t('sources.loadingSources')" />
    <template v-else>
      <!-- Integrated top bar: KPI + 3 focused actions -->
      <div class="st-conv-top">
        <section class="st-card st-stats-card" :aria-label="t('sources.sourceStats')">
          <div class="st-stats-grid">
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("admin.sources") }}</p>
              <p class="st-stat-value">
                {{ summary.enabled }} <span class="st-stat-value__unit">/ {{ summary.total }}</span>
              </p>
              <p class="st-stat-meta">{{ t("admin.enabledTotal") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("sources.activeNodes") }}</p>
              <p class="st-stat-value">{{ summary.nodes }}</p>
              <p class="st-stat-meta">{{ t("sources.enabledSourcesTotal") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("sources.totalRemaining") }}</p>
              <p class="st-stat-value st-stat-value--compact">{{ summary.remaining }}</p>
              <p class="st-stat-meta">{{ t("sources.trackedEnabledSources") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("sources.failingSources") }}</p>
              <p class="st-stat-value" :class="summary.errors > 0 ? 'text-danger' : ''">{{ summary.errors }}</p>
              <p class="st-stat-meta">{{ summary.errors > 0 ? t("sources.clickRefreshRetry") : t("admin.allOk") }}</p>
            </div>
          </div>
        </section>
        <div v-if="items.length > 0" class="st-conv-top-actions">
          <UiButton
            :disabled="batchRefreshing || summary.enabled === 0"
            variant="quiet"
            size="sm"
            @click="refreshAll"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': batchRefreshing }" />
            {{ batchRefreshing ? t("admin.refreshing") : t("sources.refreshAll") }}
          </UiButton>
          <UiButton variant="quiet" size="sm" @click="openImport">
            <Upload class="h-3.5 w-3.5" />
            {{ t("sources.bulkImport") }}
          </UiButton>
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("sources.addSource") }}
          </UiButton>
        </div>
      </div>

      <!-- Compact filter & sort bar -->
      <section v-if="items.length > 0" class="st-agg-toolbar">
        <div class="min-w-[180px] flex-1">
          <el-input
            v-model="search"
            clearable
            :placeholder="t('sources.searchNameDomainNote')"
            :aria-label="t('sources.searchSources')"
          >
            <template #prefix>
              <Search class="h-3.5 w-3.5 text-ink-3" />
            </template>
          </el-input>
        </div>
        <div class="st-seg-scroll">
          <UiSegmented v-model="statusFilter" :options="statusOptions" />
        </div>
        <div class="w-[140px] shrink-0">
          <UiSelect v-model="sortMode" :options="sortOptions" :aria-label="t('admin.sortOrder')" />
        </div>
        <UiButton
          variant="ghost"
          size="sm"
          class="shrink-0"
          :title="t('sources.setGlobalDefaultAutoRefreshInterval')"
          @click="openDefaultSettings"
        >
          <Clock class="h-3.5 w-3.5 text-ink-3" />
          {{ t("sources.defaultInterval", { interval: formatCompactInterval(defaultRefreshMinutes) }) }}
        </UiButton>
      </section>

      <!-- Live concurrent refresh progress strip -->
      <UiCollapse :open="batchRefreshing">
        <div class="st-agg-progress-bar">
          <div class="flex items-center justify-between gap-2 text-[11.5px] text-ink-2">
            <span class="inline-flex items-center gap-1.5 font-medium text-ink">
              <RefreshCw class="h-3 w-3 animate-spin text-brand-text" />
              {{ t("sources.refreshingDoneTotalConcurrently", { done: batchProgress.done, total: batchProgress.total }) }}
            </span>
            <span class="mono text-ink-3">
              {{ t("sources.okOkFailedFailed", { ok: batchProgress.ok, failed: batchProgress.failed }) }}
            </span>
          </div>
          <div class="st-agg-progress-track">
            <div class="st-agg-progress-fill" :style="{ width: batchPercent + '%' }" />
          </div>
        </div>
      </UiCollapse>

      <UiPageLoading v-if="loading && items.length === 0" :label="t('sources.readingSources')" />
      <div v-else-if="items.length === 0" class="st-card">
        <EmptyState
          :icon="Rss"
          :title="t('sources.noSourcesYet')"
          :description="t('sources.addBatchImportUpstreamUrlsInspect')"
        >
          <template #action>
            <div class="flex flex-wrap items-center justify-center gap-2">
              <UiButton variant="quiet" size="sm" @click="openImport">
                <Upload class="h-3.5 w-3.5" />
                {{ t("sources.bulkImport") }}
              </UiButton>
              <UiButton variant="primary" size="sm" @click="openCreate">
                <Plus class="h-3.5 w-3.5" />
                {{ t("sources.addSource") }}
              </UiButton>
            </div>
          </template>
        </EmptyState>
      </div>
      <div v-else-if="filteredItems.length === 0" class="st-card">
        <EmptyState
          :icon="Search"
          :title="t('sources.noMatchingSources')"
          :description="t('admin.tryClearingSearchChangingStatusFilter')"
        >
          <template #action>
            <UiButton variant="quiet" size="sm" @click="search = ''; statusFilter = 'all'">
              {{ t("admin.resetFilters") }}
            </UiButton>
          </template>
        </EmptyState>
      </div>

      <!-- MiSub-inspired clean cards -->
      <div v-else class="st-auto-grid">
        <article
          v-for="item in filteredItems"
          :key="item.id"
          class="st-card st-agg-card"
          :class="cardToneClass(item)"
        >
          <div class="st-agg-card__body">
            <!-- Header: Icon + Name/Format/Host + Inline Switch -->
            <div class="flex items-start justify-between gap-3">
              <div class="flex min-w-0 items-center gap-2.5">
                <span class="st-agg-icon" :class="cardToneClass(item)">
                  <Rss class="h-4 w-4" />
                </span>
                <div class="min-w-0">
                  <div class="flex items-center gap-1.5">
                    <h3 class="truncate font-display text-[0.98rem] font-semibold text-ink">{{ item.name }}</h3>
                    <span v-if="item.format" class="st-agg-fmt">{{ item.format }}</span>
                  </div>
                  <p class="mono truncate text-[11px] text-ink-3" :title="item.host">{{ sourceHostText(item) }}</p>
                </div>
              </div>
              <div class="flex flex-col items-end gap-1">
                <UiSwitch
                  :model-value="item.enabled"
                  :disabled="togglingIds.has(item.id)"
                  :label="item.enabled ? t('sources.disableSource') : t('sources.enableSource')"
                  @update:model-value="(val) => toggleEnabled(item, Boolean(val))"
                />
                <span
                  class="text-[10.5px] font-medium leading-none"
                  :class="item.enabled ? 'text-ok' : 'text-ink-3'"
                >
                  {{ item.enabled ? t("admin.enabled") : t("common.disabled") }}
                </span>
              </div>
            </div>

            <!-- Hero metric row: clickable node count + semantic status/expiry badge -->
            <div class="mt-3.5 flex items-center justify-between gap-2">
              <button
                type="button"
                class="st-agg-node-btn"
                :title="t('admin.clickInspectNodes')"
                @click="openNodes(item)"
              >
                <Server class="h-3.5 w-3.5 shrink-0 text-brand-text" />
                <span class="mono text-[1.15rem] font-bold leading-none text-ink">{{ item.nodeCount }}</span>
                <span class="text-[11.5px] font-medium text-ink-2">{{ t("admin.nodes") }}</span>
                <ChevronRight class="h-3.5 w-3.5 text-ink-3" />
              </button>
              <div class="flex shrink-0 items-center gap-1">
                <el-tag
                  v-if="item.pauseRefresh"
                  class="st-pill st-pill--compact st-pill--warn"
                  :title="t('sources.updatesPaused')"
                >
                  {{ t("sources.pauseUpdates") }}
                </el-tag>
                <el-tag
                  class="st-pill st-pill--dot"
                  :class="rightBadge(item).className"
                  :title="rightBadge(item).title"
                >
                  {{ rightBadge(item).label }}
                </el-tag>
              </div>
            </div>

            <!-- Traffic bar -->
            <div v-if="trafficPercent(item) !== null" class="mt-3 space-y-1.5">
              <div class="flex items-baseline justify-between gap-2 text-[11.5px]">
                <span class="mono text-ink-3">{{ trafficText(item) }}</span>
                <span class="font-medium text-ink">
                  {{ t("admin.sizeLeft", { size: trafficRemaining(item) ?? "—" }) }}
                </span>
              </div>
              <div class="st-agg-meter">
                <div
                  class="st-agg-meter__fill"
                  :class="trafficPercent(item)! >= 90 ? 'is-danger' : trafficPercent(item)! >= 70 ? 'is-warn' : 'is-ok'"
                  :style="{ width: trafficPercent(item) + '%' }"
                />
              </div>
            </div>
            <p v-else class="mt-3 text-[11.5px] text-ink-3">{{ t("admin.noTrafficInfoProvided") }}</p>

            <!-- Single-line quiet metadata -->
            <p class="mt-2.5 truncate text-[11.5px] text-ink-3" :title="item.lastFetchAt ? formatFullTime(item.lastFetchAt) : ''">
              {{ metaLineText(item) }}
            </p>

            <p v-if="item.note" class="mt-1.5 line-clamp-1 text-[11.5px] text-ink-2" :title="item.note">
              {{ item.note }}
            </p>

            <p
              v-if="item.lastError && item.enabled"
              class="mt-2 max-h-24 overflow-y-auto rounded-field bg-danger-soft px-2.5 py-1.5 text-[11px] leading-relaxed whitespace-pre-wrap break-all text-danger"
              :title="item.lastError"
            >
              {{ item.lastError }}
            </p>

            <!-- Bottom-pinned source subscription URL bar -->
            <div class="mt-auto pt-3">
              <div class="st-agg-link-bar">
                <span class="st-agg-auto-badge">{{ t("sources.subUrl") }}</span>
                <code class="mono min-w-0 flex-1 truncate text-[11.5px] text-ink-2" :title="item.url || undefined">
                  {{ item.url || "—" }}
                </code>
                <button
                  v-if="item.url"
                  type="button"
                  class="st-agg-copy-btn"
                  :class="{ 'is-copied': isCopied(`agg-source:${item.id}`) }"
                  :title="isCopied(`agg-source:${item.id}`) ? t('common.copied') : t('common.copy')"
                  :aria-label="isCopied(`agg-source:${item.id}`) ? t('common.copied') : t('common.copy')"
                  @click="copySourceUrl(item)"
                >
                  <Check v-if="isCopied(`agg-source:${item.id}`)" class="h-3.5 w-3.5" />
                  <Copy v-else class="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          </div>

          <!-- Separated subtle footer -->
          <footer class="st-agg-card__foot">
            <div class="flex items-center gap-1.5">
              <UiButton
                variant="quiet"
                size="sm"
                :disabled="refreshingIds.has(item.id) || item.pauseRefresh"
                :title="item.pauseRefresh ? t('sources.sourcePausedNotRefreshed') : undefined"
                @click="refreshOne(item)"
              >
                <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': refreshingIds.has(item.id) }" />
                {{ t("admin.refresh") }}
              </UiButton>
              <UiButton
                variant="quiet"
                size="sm"
                :title="t('sources.viewFetchLogs')"
                @click="openLogs(item)"
              >
                <FileText class="h-3.5 w-3.5" />
                {{ t("admin.logs") }}
              </UiButton>
            </div>
            <div class="flex items-center gap-1">
              <el-button
                text
                class="st-el-icon-btn"
                :title="t('admin.edit')"
                :aria-label="t('admin.edit')"
                @click="openEdit(item)"
              >
                <Pencil class="h-3.5 w-3.5" />
              </el-button>
              <el-button
                text
                class="st-el-icon-btn text-danger hover:text-danger"
                :title="t('admin.delete')"
                :aria-label="t('admin.delete')"
                @click="pendingDelete = item"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </el-button>
            </div>
          </footer>
        </article>
      </div>
    </template>

    <AggSourceLogsDialog
      v-model:open="logsDialog.open"
      :source="logsDialog.source"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <AggNodesDialog
      :open="nodesDialog.open"
      mode="source"
      :target-id="nodesDialog.sourceId"
      :title="nodesDialog.title"
      @update:open="(val) => (nodesDialog.open = val)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <UiDialog
      :open="formOpen"
      :title="editing ? t('sources.editSource') : t('sources.addSource')"
      :description="t('sources.supportsClashYamlSingBoxBase64')"
      size="md"
      @update:open="(value) => !value && closeForm()"
    >
      <form id="agg-source-form" class="space-y-4" @submit.prevent="submitForm">
        <el-alert v-if="formError" :title="formError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label">{{ t("sources.sourceName") }}</label>
          <el-input v-model="form.name" maxlength="60" :placeholder="t('sources.leaveBlankUseDomain')" />
        </div>
        <div>
          <label class="st-label st-label--required">{{ t("common.subscriptionUrl") }}</label>
          <el-input
            v-model="form.url"
            class="mono"
            placeholder="https://sub.example.com/api/v1/client/subscribe?token=..."
            spellcheck="false"
            autocomplete="off"
          />
          <p class="st-hint">
            {{ t("sources.fetchHint") }}
          </p>
        </div>
        <div>
          <label class="st-label">{{ t("admin.internalUrlOptionalPreferred") }}</label>
          <el-input
            v-model="form.internalUrl"
            class="mono"
            placeholder="http://192.168.1.10:8080/sub"
            spellcheck="false"
            autocomplete="off"
          />
          <p class="st-hint">
            {{ t("sources.ifSourceSameLanContainerNetwork") }}
          </p>
        </div>
        <div>
          <label class="st-label">{{ t("sources.userAgentOptional") }}</label>
          <el-input v-model="form.userAgent" maxlength="256" :placeholder="t('sources.leaveBlankUseClashVergeV2')" spellcheck="false" />
        </div>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label">{{ t("sources.refreshIntervalMinutes") }}</label>
            <el-input
              v-model="form.refreshInterval"
              inputmode="numeric"
              autocomplete="off"
              spellcheck="false"
              class="mono"
              :placeholder="t('sources.inheritInterval', { interval: defaultIntervalLabel })"
            />
          </div>
          <div>
            <label class="st-label">{{ t("admin.note") }}</label>
            <el-input v-model="form.note" maxlength="120" :placeholder="t('sources.priceWebsiteEtcOptional')" />
          </div>
        </div>
        <div class="flex items-center justify-between gap-4 rounded-field border border-line bg-soft px-3 py-2.5">
          <div>
            <p class="text-xs font-medium text-ink">{{ t("sources.pauseUpdates") }}</p>
            <p class="st-hint !mb-0 !mt-0.5">{{ t("sources.pauseHint") }}</p>
          </div>
          <UiSwitch v-model="form.pauseRefresh" :label="t('sources.pauseUpdates')" />
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="saving" @click="closeForm">{{ t("common.cancel") }}</UiButton>
        <UiButton type="submit" form="agg-source-form" variant="primary" size="sm" :loading="saving">
          {{ saving ? t("admin.saving") : editing ? t("common.save") : t("admin.add") }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="importOpen"
      :title="t('sources.batchImportSources')"
      :description="t('sources.onePerLineSupportsName')"
      size="md"
      @update:open="(value) => !value && !importing && (importOpen = false)"
    >
      <form id="agg-import-form" class="space-y-4" @submit.prevent="submitImport">
        <el-alert v-if="importError" :title="importError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label st-label--required">{{ t("sources.subscriptionList") }}</label>
          <el-input
            v-model="importForm.text"
            type="textarea"
            :rows="6"
            class="mono"
            :placeholder="t('sources.sourcesExample')"
            spellcheck="false"
          />
          <p class="st-hint">
            {{ t("sources.detectedCountValidSubscriptionUrl", { count: parsedImportEntries.length }) }}
          </p>
        </div>
        <div>
          <label class="st-label">{{ t("sources.sharedUserAgentOptional") }}</label>
          <el-input v-model="importForm.userAgent" maxlength="256" :placeholder="t('sources.leaveBlankUseClashVergeV2')" spellcheck="false" />
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="importing" @click="importOpen = false">{{ t("common.cancel") }}</UiButton>
        <UiButton
          type="submit"
          form="agg-import-form"
          variant="primary"
          size="sm"
          :disabled="parsedImportEntries.length === 0"
          :loading="importing"
        >
          {{ importing ? t("admin.importing") : t("sources.importCount", { count: parsedImportEntries.length }) }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="defaultDialogOpen"
      :title="t('sources.defaultRefreshInterval')"
      :description="t('sources.appliesSourcesWithoutCustomIntervalTakes')"
      size="md"
      @update:open="(value) => !value && closeDefaultSettings()"
    >
      <form id="agg-default-refresh-form" class="space-y-4" @submit.prevent="saveDefaultSettings">
        <el-alert v-if="defaultFormError" :title="defaultFormError" type="error" :closable="false" show-icon class="st-el-alert" />
        <div>
          <label class="st-label st-label--required">{{ t("sources.defaultRefreshIntervalMinutes") }}</label>
          <el-input
            v-model="defaultForm.refreshInterval"
            inputmode="numeric"
            autocomplete="off"
            spellcheck="false"
            class="mono"
            :placeholder="t('sources.intervalPlaceholder')"
          />
          <p class="st-hint">{{ t("sources.minimum1MinuteCurrentInterval", { interval: defaultIntervalLabel }) }}</p>
        </div>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="savingDefault" @click="closeDefaultSettings">{{ t("common.cancel") }}</UiButton>
        <UiButton type="submit" form="agg-default-refresh-form" variant="primary" size="sm" :loading="savingDefault">
          {{ savingDefault ? t("admin.saving") : t("common.save") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('sources.deleteSource')"
      :message="pendingDelete ? t('sources.deleteSourceNameReferencesAggregateGroups', { name: pendingDelete.name }) : ''"
      :confirm-label="t('sources.deleteSource')"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>

<style scoped>
.st-agg-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-agg-progress-bar {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border: 1px solid var(--st-brand-line);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-brand-soft) 45%, var(--st-bg));
}
.st-agg-progress-track {
  height: 5px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--st-line);
}
.st-agg-progress-fill {
  height: 100%;
  border-radius: inherit;
  background: var(--st-brand);
  transition: width 220ms var(--st-ease);
}
.st-agg-card {
  position: relative;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border-top: 2px solid var(--st-line-2);
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
.st-agg-card.is-ok {
  border-top-color: var(--st-ok);
}
.st-agg-card.is-error {
  border-top-color: var(--st-danger);
}
.st-agg-card.is-syncing {
  border-top-color: var(--st-brand);
}
.st-agg-card.is-pending {
  border-top-color: var(--st-warn);
}
.st-agg-card.is-disabled {
  opacity: 0.72;
}
.st-agg-card__body {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  padding: 16px 16px 12px;
  min-width: 0;
}
.st-agg-card__foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 9px 12px 9px 14px;
  border-top: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 68%, var(--st-bg));
}
.st-agg-icon {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 34px;
  height: 34px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-agg-icon.is-error {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-agg-icon.is-disabled {
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}
.st-agg-fmt {
  flex: none;
  padding: 1px 5px;
  border: 1px solid var(--st-line);
  border-radius: 5px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.4;
  text-transform: uppercase;
}
.st-agg-node-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 32px;
  padding: 4px 9px 4px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-agg-node-btn:hover {
    border-color: var(--st-brand-line);
    background: var(--st-brand-soft);
  }
}
@media (max-width: 639px) {
  .st-agg-node-btn {
    min-height: 36px;
  }
}
.st-agg-meter {
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--st-bg-sink);
}
.st-agg-meter__fill {
  height: 100%;
  border-radius: inherit;
  transition: width 300ms var(--st-ease);
}
.st-agg-meter__fill.is-ok {
  background: linear-gradient(90deg, var(--st-brand), var(--st-teal));
}
.st-agg-meter__fill.is-warn {
  background: var(--st-warn);
}
.st-agg-meter__fill.is-danger {
  background: var(--st-danger);
}
.st-agg-link-bar {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 6px 6px 6px 9px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
}
.st-agg-auto-badge {
  flex: none;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
}
.st-agg-copy-btn {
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
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-agg-copy-btn:hover {
    border-color: var(--st-brand-line);
    color: var(--st-brand-text);
  }
}
.st-agg-copy-btn.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
@media (max-width: 639px) {
  .st-agg-copy-btn {
    width: 34px;
    height: 34px;
  }
}
</style>
