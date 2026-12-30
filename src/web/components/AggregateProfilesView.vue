<script setup lang="ts">
import { t } from "@shared/i18n";
import { buildAbsolutePublicUrl, normalizeBaseUrl } from "@shared/urlScheme";
import type {
  AggNodeSort,
  AggProfileInput,
  AggProfileView,
  AggSourceView,
  RemoteConfigItem,
} from "@shared/types";
import {
  BarChart3,
  Check,
  ChevronRight,
  CircleAlert,
  Copy,
  FileCode2,
  KeyRound,
  Layers,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Server,
  Share2,
  Shuffle,
  Trash2,
} from "lucide-vue-next";
import { computed, onMounted, reactive, ref } from "vue";
import { internalRuleId, sameRuleConfigUrl } from "@shared/remoteConfig";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { formatBytes, formatFullTime } from "../format";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import AggExportDialog from "./AggExportDialog.vue";
import AggNodesDialog from "./AggNodesDialog.vue";
import AggProfileStatsDialog from "./AggProfileStatsDialog.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiHelpTip from "./ui/UiHelpTip.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSelect from "./ui/UiSelect.vue";
import RuleConfigSelect from "./RuleConfigSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err" | "warn"];
  openPublicSettings: [section?: "services" | "shortlink" | "base-url"];
  openSources: [];
}>();

const { isCopied, markCopied } = useCopyFeedback();

const profiles = ref<AggProfileView[]>([]);
const sources = ref<AggSourceView[]>([]);
const publicAggregationEnabled = ref(true);
const publicConvertEnabled = ref(true);
const publicBaseUrl = ref("");
const remoteConfigs = ref<RemoteConfigItem[]>([]);
const loading = ref(true);
const ready = ref(false);

const refreshingProfileIds = reactive(new Set<number>());
const togglingProfileIds = reactive(new Set<number>());

const search = ref("");
const statusFilter = ref("all");


const formOpen = ref(false);
const editing = ref<AggProfileView | null>(null);
const form = reactive({
  name: "",
  description: "",
  token: "",
  sourceIds: [] as number[],
  includeKeywords: "",
  excludeKeywords: "",
  regionGroups: true,
  prefixSourceName: false,
  dedupNodes: false,
  renameNodes: false,
  hideTraffic: false,
  hideExpire: false,
  blockBrowser: true,
  nodeSort: "default" as AggNodeSort,
  ruleConfigUrl: "",
  enabled: true,
  maxAccessCount: "",
});

const MAX_ACCESS_COUNT_LIMIT = 1_000_000;
const AGG_TOKEN_ALPHABET = "23456789abcdefghjkmnpqrstuvwxyz";
const AGG_TOKEN_RANDOM_LEN = 24;
const AGG_TOKEN_MIN_LEN = 4;
const AGG_TOKEN_MAX_LEN = 64;
const AGG_RESERVED_TOKENS = new Set([
  "api",
  "admin",
  "agg",
  "sub",
  "d",
  "ui",
  "assets",
  "static",
  "healthz",
  "metrics",
  "version",
  "convert",
  "getprofile",
  "getruleset",
  "render",
  "preview",
  "new",
  "create",
  "edit",
  "delete",
  "reset",
  "logs",
  "stats",
  "nodes",
  "export",
  "import",
  "default",
  "public",
  "private",
  "raw",
  "short",
  "token",
  "null",
  "undefined",
  "none",
]);

function generateRandomAggToken(): string {
  const bytes = new Uint8Array(AGG_TOKEN_RANDOM_LEN);
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i++) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  let out = "";
  for (let i = 0; i < AGG_TOKEN_RANDOM_LEN; i++) {
    out += AGG_TOKEN_ALPHABET[bytes[i]! % AGG_TOKEN_ALPHABET.length]!;
  }
  return out;
}

function validateAggTokenInput(raw: string): string {
  const trimmed = raw.trim().toLowerCase();
  if (!trimmed) {
    return "";
  }
  if (trimmed.length < AGG_TOKEN_MIN_LEN || trimmed.length > AGG_TOKEN_MAX_LEN) {
    return t("profiles.subscriptionIdMust464Characters");
  }
  if (!/^[a-z0-9_-]+$/.test(trimmed)) {
    return t("profiles.subscriptionIdMayOnlyContainLetters");
  }
  if (!/^[a-z0-9].*[a-z0-9]$/.test(trimmed)) {
    return t("profiles.subscriptionIdMustStartEndLetter");
  }
  if (AGG_RESERVED_TOKENS.has(trimmed)) {
    return t("profiles.subscriptionIdReservedChooseAnother");
  }
  return "";
}

function parseMaxAccessCountInput(raw: string): { valid: boolean; value: number | null } {
  const trimmed = raw.trim();
  if (!trimmed) return { valid: true, value: null };
  if (!/^\d+$/.test(trimmed)) return { valid: false, value: null };
  const parsed = Number(trimmed);
  if (!Number.isSafeInteger(parsed) || parsed < 1 || parsed > MAX_ACCESS_COUNT_LIMIT) {
    return { valid: false, value: null };
  }
  return { valid: true, value: parsed };
}
const formError = ref("");
const saving = ref(false);

const nodesDialog = reactive({
  open: false,
  profileId: null as number | null,
  title: "",
});

const exportDialog = reactive({
  open: false,
  profile: null as AggProfileView | null,
});

const statsDialog = reactive({
  open: false,
  profile: null as AggProfileView | null,
});

const pendingDelete = ref<AggProfileView | null>(null);
const confirming = ref(false);
const resetEditingTokenOpen = ref(false);
const resettingEditingToken = ref(false);

const sourceMap = computed(() => new Map(sources.value.map((source) => [source.id, source])));

const summary = computed(() => {
  const uniqueSources = new Set<number>();
  for (const profile of profiles.value) {
    if (profile.enabled) {
      for (const sid of profile.sourceIds) {
        if (sourceMap.value.has(sid)) uniqueSources.add(sid);
      }
    }
  }
  return {
    total: profiles.value.length,
    enabled: profiles.value.filter((item) => item.enabled).length,
    nodes: profiles.value.reduce((sum, item) => sum + (item.enabled ? item.nodeCount : 0), 0),
    sources: uniqueSources.size,
    access: profiles.value.reduce((sum, item) => sum + item.accessCount, 0),
  };
});

const statusOptions = computed(() => [
  { label: t("admin.all"), value: "all" },
  { label: t("admin.enabling"), value: "enabled" },
  { label: t("common.disabled"), value: "disabled" },
]);

const sortOptions = computed(() => [
  { value: "default", label: t("profiles.sourceOrder") },
  { value: "region", label: t("profiles.sortRegion") },
  { value: "name", label: t("profiles.sortName") },
]);

const filteredProfiles = computed(() => {
  const q = search.value.trim().toLowerCase();
  return profiles.value.filter((profile) => {
    if (statusFilter.value === "enabled" && !profile.enabled) return false;
    if (statusFilter.value === "disabled" && profile.enabled) return false;
    if (!q) return true;
    return (
      profile.name.toLowerCase().includes(q) ||
      profile.description.toLowerCase().includes(q) ||
      profile.sourceIds.some((id) => sourceMap.value.get(id)?.name.toLowerCase().includes(q))
    );
  });
});

const normalizedBaseUrl = computed(() => normalizeBaseUrl(publicBaseUrl.value));
const baseHostLabel = computed(() => {
  if (!normalizedBaseUrl.value) return "";
  try {
    return new URL(normalizedBaseUrl.value).host;
  } catch {
    return normalizedBaseUrl.value;
  }
});

const pendingDeleteMessage = computed(() =>
  pendingDelete.value
    ? t("profiles.deleteAggregateGroupNameSourcesKept", {
        name: pendingDelete.value.name,
      })
    : "",
);

async function load(silent = false) {
  if (!silent && !ready.value) loading.value = true;
  try {
    const [profileRes, sourceRes, settings] = await Promise.all([
      api.aggProfiles(),
      api.aggSources(),
      api.getSettings().catch(() => null),
    ]);
    profiles.value = profileRes.items;
    sources.value = sourceRes.items;
    if (settings) {
      publicAggregationEnabled.value = settings.publicAggregationEnabled !== false;
      publicConvertEnabled.value = settings.publicConvertEnabled !== false;
      publicBaseUrl.value = (settings.publicBaseUrl || settings.shortLinkPublicBaseUrl || "").trim();
      remoteConfigs.value = Array.isArray(settings.remoteConfigs) ? settings.remoteConfigs : [];
    }
    if (exportDialog.open && exportDialog.profile) {
      const fresh = profileRes.items.find((item) => item.id === exportDialog.profile!.id);
      if (fresh) exportDialog.profile = fresh;
    }
    if (statsDialog.open && statsDialog.profile) {
      const fresh = profileRes.items.find((item) => item.id === statsDialog.profile!.id);
      if (fresh) statsDialog.profile = fresh;
    }
  } catch (err) {
    emit(
      "notify",
      t("profiles.failedLoadAggregateGroupsReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    loading.value = false;
    ready.value = true;
  }
}

function ruleDisplayLabel(url: string): string {
  const trimmed = url.trim();
  if (!trimmed) return "";
  const matched = remoteConfigs.value.find((item) => sameRuleConfigUrl(item.url, trimmed));
  if (matched) return matched.label;
  const id = internalRuleId(trimmed);
  if (id) return t("common.internalRuleReferenceId", { id });
  return t("admin.customRule");
}

function profileTraffic(profile: AggProfileView): {
  used: number;
  total: number;
  remaining: number;
  percent: number;
} | null {
  let total = 0;
  let used = 0;
  for (const source of linkedSources(profile)) {
    if (source.total != null && source.total > 0) {
      total += source.total;
      used += (source.upload ?? 0) + (source.download ?? 0);
    }
  }
  if (total <= 0) return null;
  const remaining = Math.max(0, total - used);
  return { used, total, remaining, percent: Math.min(100, Math.round((used / total) * 100)) };
}

function profileExpirePill(
  profile: AggProfileView,
): { label: string; className: string; title: string } | null {
  let earliest: number | null = null;
  for (const source of linkedSources(profile)) {
    if (source.expireAt != null && source.expireAt > 0) {
      earliest = earliest == null ? source.expireAt : Math.min(earliest, source.expireAt);
    }
  }
  if (earliest == null) return null;
  const ms = earliest * 1000;
  const diff = ms - Date.now();
  const title = formatFullTime(ms);
  if (diff <= 0) return { label: t("admin.expired"), className: "st-pill--danger", title };
  const days = Math.ceil(diff / 86_400_000);
  if (days <= 1) return { label: t("admin.lessThan1Day"), className: "st-pill--warn", title };
  if (days <= 7) {
    return { label: t("admin.expiresCountDay", { count: days }), className: "st-pill--warn", title };
  }
  if (days > 3650) return { label: t("profiles.longTerm"), className: "st-pill--ok", title };
  return { label: t("admin.daysLeft", { count: days }), className: "st-pill--ok", title };
}

function trafficTone(percent: number): string {
  if (percent >= 90) return "is-danger";
  if (percent >= 75) return "is-warn";
  return "";
}

function quickProfileUrl(profile: AggProfileView): string {
  return buildAbsolutePublicUrl(profile.link, normalizedBaseUrl.value);
}

function linkedSources(profile: AggProfileView): AggSourceView[] {
  return profile.sourceIds
    .map((id) => sourceMap.value.get(id))
    .filter((source): source is AggSourceView => Boolean(source));
}

function sourceMissingCount(profile: AggProfileView): number {
  return profile.sourceIds.filter((id) => !sourceMap.value.has(id)).length;
}

function sourceDotClass(source: AggSourceView): string {
  if (!source.enabled) return "bg-ink-3";
  if (source.lastStatus === "error") return "bg-danger";
  if (source.lastStatus === "ok") return "bg-ok";
  return "bg-warn";
}

function nodeSortLabel(sort: AggNodeSort): string {
  if (sort === "region") return t("profiles.sortRegion");
  if (sort === "name") return t("profiles.sortName");
  return "";
}

function openExport(profile: AggProfileView) {
  exportDialog.profile = profile;
  exportDialog.open = true;
}

function openStats(profile: AggProfileView) {
  statsDialog.profile = profile;
  statsDialog.open = true;
}

function openNodes(profile: AggProfileView) {
  nodesDialog.profileId = profile.id;
  nodesDialog.title = t("profiles.outputNodesName", { name: profile.name });
  nodesDialog.open = true;
}

function goAddSources() {
  closeForm();
  emit("openSources");
}

async function toggleEnabled(profile: AggProfileView, nextEnabled: boolean) {
  if (togglingProfileIds.has(profile.id)) return;
  togglingProfileIds.add(profile.id);
  try {
    const updated = await api.updateAggProfile(profile.id, { enabled: nextEnabled });
    profiles.value = profiles.value.map((item) => (item.id === updated.id ? updated : item));
    emit(
      "notify",
      nextEnabled
        ? t("admin.enabledGroupName", { name: updated.name })
        : t("admin.disabledGroupName", { name: updated.name }),
      "ok",
    );
  } catch (err) {
    emit(
      "notify",
      t("admin.failedUpdateGroupStatusReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    togglingProfileIds.delete(profile.id);
  }
}

async function refreshProfileSources(profile: AggProfileView) {
  if (refreshingProfileIds.has(profile.id)) return;
  const targetIds = profile.sourceIds.filter((id) => sourceMap.value.get(id)?.enabled);
  if (targetIds.length === 0) {
    emit("notify", t("profiles.groupHasNoEnabledSourcesRefresh"), "err");
    return;
  }
  refreshingProfileIds.add(profile.id);
  try {
    const res = await api.refreshAllAggSources(targetIds);
    sources.value = res.items;
    const profileRes = await api.aggProfiles();
    profiles.value = profileRes.items;
    emit(
      "notify",
      res.failed > 0
        ? t("profiles.refreshedSourcesNameOkOkFailed", {
            name: profile.name,
            ok: res.refreshed,
            failed: res.failed,
          })
        : t("profiles.refreshedOkSourcesNameConcurrently", {
            name: profile.name,
            ok: res.refreshed,
          }),
      res.failed > 0 ? "err" : "ok",
    );
  } catch (err) {
    emit(
      "notify",
      t("profiles.failedRefreshLinkedSourcesReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    refreshingProfileIds.delete(profile.id);
  }
}

function openCreate() {
  editing.value = null;
  const fallbackRule =
    remoteConfigs.value.find((item) => item.isDefault)?.url ?? remoteConfigs.value[0]?.url ?? "";
  Object.assign(form, {
    name: "",
    description: "",
    token: "",
    sourceIds: sources.value.filter((source) => source.enabled).map((source) => source.id),
    includeKeywords: "",
    excludeKeywords: "",
    regionGroups: false,
    prefixSourceName: false,
    dedupNodes: false,
    renameNodes: false,
    hideTraffic: false,
    hideExpire: false,
    blockBrowser: true,
    nodeSort: "default",
    ruleConfigUrl: fallbackRule,
    enabled: true,
    maxAccessCount: "",
  });
  formError.value = "";
  formOpen.value = true;
}

function openEdit(profile: AggProfileView) {
  editing.value = profile;
  Object.assign(form, {
    name: profile.name,
    description: profile.description,
    token: profile.token,
    sourceIds: [...profile.sourceIds],
    includeKeywords: profile.includeKeywords,
    excludeKeywords: profile.excludeKeywords,
    regionGroups: profile.regionGroups,
    prefixSourceName: profile.prefixSourceName,
    dedupNodes: profile.dedupNodes,
    renameNodes: profile.renameNodes === true,
    hideTraffic: profile.hideTraffic === true,
    hideExpire: profile.hideExpire === true,
    blockBrowser: profile.blockBrowser !== false,
    nodeSort: profile.nodeSort || "default",
    ruleConfigUrl: profile.ruleConfigUrl || "",
    enabled: profile.enabled,
    maxAccessCount:
      profile.maxAccessCount !== null && profile.maxAccessCount !== undefined
        ? String(profile.maxAccessCount)
        : "",
  });
  formError.value = "";
  formOpen.value = true;
}

function closeForm() {
  if (saving.value) return;
  formOpen.value = false;
}

function selectAllSources() {
  form.sourceIds = sources.value.map((source) => source.id);
}

function selectEnabledSources() {
  form.sourceIds = sources.value.filter((source) => source.enabled).map((source) => source.id);
}

function clearSources() {
  form.sourceIds = [];
}

const formPreviewUrl = computed(() => {
  const token = form.token.trim().toLowerCase();
  return token ? `${normalizedBaseUrl.value}/agg/${token}` : "";
});

function randomizeFormToken() {
  form.token = generateRandomAggToken();
  formError.value = "";
}

async function copyFormPreviewUrl() {
  const url = formPreviewUrl.value;
  if (!url) return;
  try {
    await copyToClipboard(url);
    markCopied("form:url");
    emit("notify", t("common.subscriptionUrlCopied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

function handleProfileUpdated(updated: AggProfileView) {
  profiles.value = profiles.value.map((item) => (item.id === updated.id ? updated : item));
  if (exportDialog.profile?.id === updated.id) {
    exportDialog.profile = updated;
  }
  if (statsDialog.profile?.id === updated.id) {
    statsDialog.profile = updated;
  }
  if (editing.value?.id === updated.id) {
    editing.value = updated;
    form.token = updated.token;
  }
}

async function confirmResetEditingToken() {
  const target = editing.value;
  if (!target || resettingEditingToken.value) return;
  resettingEditingToken.value = true;
  try {
    const updated = await api.resetAggProfileToken(target.id);
    resetEditingTokenOpen.value = false;
    handleProfileUpdated(updated);
    emit("notify", t("admin.idReset"), "ok");
    await load(true);
  } catch (err) {
    emit(
      "notify",
      t("profiles.failedResetSubscriptionIdReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    resettingEditingToken.value = false;
  }
}

async function submitForm() {
  if (saving.value) return;
  const name = form.name.trim();
  if (!name) {
    formError.value = t("profiles.enterAggregateGroupName");
    return;
  }
  if (!form.ruleConfigUrl.trim()) {
    formError.value = t("profiles.defaultRoutingRequired");
    return;
  }
  const tokenErr = validateAggTokenInput(form.token);
  if (tokenErr) {
    formError.value = tokenErr;
    return;
  }
  const normalizedToken = form.token.trim().toLowerCase();
  const parsedMax = parseMaxAccessCountInput(form.maxAccessCount);
  if (!parsedMax.valid) {
    formError.value = t("admin.accessLimitRange");
    return;
  }
  const payload: AggProfileInput = {
    name,
    description: form.description.trim(),
    sourceIds: [...form.sourceIds],
    includeKeywords: form.includeKeywords,
    excludeKeywords: form.excludeKeywords,
    regionGroups: form.regionGroups,
    prefixSourceName: form.prefixSourceName,
    dedupNodes: form.dedupNodes,
    renameNodes: form.renameNodes,
    hideTraffic: form.hideTraffic,
    hideExpire: form.hideExpire,
    blockBrowser: form.blockBrowser,
    nodeSort: form.nodeSort,
    ruleConfigUrl: form.ruleConfigUrl.trim(),
    enabled: form.enabled,
    maxAccessCount: parsedMax.value,
  };
  if (!editing.value) {
    if (normalizedToken) {
      payload.token = normalizedToken;
    }
  } else if (normalizedToken && normalizedToken !== editing.value.token.toLowerCase()) {
    payload.token = normalizedToken;
  }
  saving.value = true;
  formError.value = "";
  try {
    const saved = editing.value
      ? await api.updateAggProfile(editing.value.id, payload)
      : await api.createAggProfile(payload);
    formOpen.value = false;
    emit(
      "notify",
      editing.value
        ? t("profiles.aggregateGroupNameUpdated", { name: saved.name })
        : t("profiles.aggregateGroupNameCreated", { name: saved.name }),
      "ok",
    );
    await load();
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("profiles.failedSaveAggregateGroup");
  } finally {
    saving.value = false;
  }
}

async function copyQuickLink(profile: AggProfileView) {
  const link = quickProfileUrl(profile);
  try {
    await copyToClipboard(link);
    markCopied(`agg-quick:${profile.id}`);
    emit("notify", t("common.subscriptionUrlCopied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target || confirming.value) return;
  confirming.value = true;
  try {
    await api.deleteAggProfile(target.id);
    profiles.value = profiles.value.filter((item) => item.id !== target.id);
    pendingDelete.value = null;
    emit("notify", t("profiles.aggregateGroupNameDeleted", { name: target.name }), "ok");
  } catch (err) {
    emit(
      "notify",
      t("profiles.failedDeleteGroupReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    confirming.value = false;
  }
}

onMounted(() => {
  void load();
});

</script>

<template>
  <div class="st-page">
    <UiPageLoading v-if="!ready" :label="t('profiles.loadingAggregateGroups')" />
    <template v-else>
      <!-- Integrated top bar -->
      <div class="st-conv-top">
        <section class="st-card st-stats-card" :aria-label="t('profiles.aggregateGroupStats')">
          <div class="st-stats-grid">
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("admin.aggregateGroups") }}</p>
              <p class="st-stat-value">
                {{ summary.enabled }} <span class="st-stat-value__unit">/ {{ summary.total }}</span>
              </p>
              <p class="st-stat-meta">{{ t("admin.enabledTotal") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("profiles.outputNodes") }}</p>
              <p class="st-stat-value">{{ summary.nodes }}</p>
              <p class="st-stat-meta">{{ t("profiles.enabledGroupsTotal") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("profiles.linkedSources") }}</p>
              <p class="st-stat-value">{{ summary.sources }}</p>
              <p class="st-stat-meta">{{ t("profiles.uniqueCount") }}</p>
            </div>
            <div class="st-stat-cell">
              <p class="st-stat-label">{{ t("admin.totalFetches") }}</p>
              <p class="st-stat-value">{{ summary.access }}</p>
              <p class="st-stat-meta">{{ t("profiles.totalAcrossAllGroups") }}</p>
            </div>
          </div>
        </section>
        <div v-if="profiles.length > 0" class="st-conv-top-actions">
          <UiButton variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("profiles.newGroups") }}
          </UiButton>
        </div>
      </div>

      <section v-if="!publicAggregationEnabled" class="st-service-banner" role="status">
        <div class="st-service-banner-main">
          <span class="st-head-icon st-head-icon--amber"><CircleAlert class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h3 class="st-service-banner-title">{{ t("profiles.aggregationSubscriptionsDisabled") }}</h3>
            <p class="st-service-banner-desc">
              {{ t("profiles.allAggTokenPublicLinksCurrently") }}
            </p>
          </div>
        </div>
        <UiButton variant="quiet" size="sm" @click="emit('openPublicSettings', 'services')">
          {{ t("admin.viewPublicServiceSettings") }}
        </UiButton>
      </section>

      <section v-if="!normalizedBaseUrl" class="st-service-banner" role="status">
        <div class="st-service-banner-main">
          <span class="st-head-icon st-head-icon--amber"><CircleAlert class="h-3.5 w-3.5" /></span>
          <div class="min-w-0">
            <h3 class="st-service-banner-title">{{ t("profiles.publicBaseUrlNotConfigured") }}</h3>
            <p class="st-service-banner-desc">
              {{ t("profiles.setPublicBaseUrlFirstCopy") }}
            </p>
          </div>
        </div>
        <UiButton variant="primary" size="sm" @click="emit('openPublicSettings', 'base-url')">
          {{ t("profiles.configure") }}
        </UiButton>
      </section>

      <!-- Compact filter + public base URL status pill -->
      <section v-if="profiles.length > 0" class="st-agg-toolbar">
        <div class="st-agg-search">
          <el-input
            v-model="search"
            clearable
            :placeholder="t('profiles.searchGroupNameNoteSource')"
            :aria-label="t('profiles.searchGroups')"
          >
            <template #prefix>
              <Search class="h-3.5 w-3.5 text-ink-3" />
            </template>
          </el-input>
        </div>
        <div class="st-seg-scroll">
          <UiSegmented v-model="statusFilter" :options="statusOptions" />
        </div>
        <button
          v-if="normalizedBaseUrl"
          type="button"
          class="st-agg-base-pill is-ready"
          @click="emit('openPublicSettings', 'base-url')"
        >
          <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-ok" />
          <span class="mono truncate">{{ baseHostLabel }}</span>
        </button>
      </section>

      <UiPageLoading v-if="loading && profiles.length === 0" :label="t('profiles.readingProfiles')" />
      <div v-else-if="profiles.length === 0" class="st-card">
        <EmptyState
          v-if="sources.length === 0"
          :icon="Layers"
          :title="t('profiles.addSubscriptionSourceFirst')"
          :description="t('profiles.aggregateGroupsCombineOneMoreSources')"
        >
          <template #action>
            <UiButton variant="primary" size="sm" @click="emit('openSources')">
              {{ t("profiles.goSources") }}
            </UiButton>
          </template>
        </EmptyState>
        <EmptyState
          v-else
          :icon="Layers"
          :title="t('profiles.noAggregateGroupsYet')"
          :description="t('profiles.createGroupSelectSourcesGenerateAuto')"
        >
          <template #action>
            <UiButton variant="primary" size="sm" @click="openCreate">
              <Plus class="h-3.5 w-3.5" />
              {{ t("profiles.newGroups") }}
            </UiButton>
          </template>
        </EmptyState>
      </div>
      <div v-else-if="filteredProfiles.length === 0" class="st-card">
        <EmptyState
          :icon="Search"
          :title="t('profiles.noMatchingGroups')"
          :description="t('admin.tryClearingSearchChangingStatusFilter')"
        >
          <template #action>
            <UiButton variant="quiet" size="sm" @click="search = ''; statusFilter = 'all'">
              {{ t("admin.resetFilters") }}
            </UiButton>
          </template>
        </EmptyState>
      </div>

      <!-- MiSub-inspired profile cards -->
      <div v-else class="st-auto-grid">
        <article
          v-for="profile in filteredProfiles"
          :key="profile.id"
          class="st-card st-agg-card"
          :class="profile.enabled ? 'is-enabled' : 'is-disabled'"
        >
          <div class="st-agg-card__body">
            <!-- Header -->
            <div class="flex items-start justify-between gap-3">
              <div class="flex min-w-0 items-center gap-2.5">
                <span class="st-agg-icon" :class="profile.enabled ? 'is-violet' : 'is-disabled'">
                  <Layers class="h-4 w-4" />
                </span>
                <div class="min-w-0">
                  <h3 class="truncate font-display text-[0.98rem] font-semibold text-ink">{{ profile.name }}</h3>
                  <p class="text-[11.5px] text-ink-3">
                    {{
                      profile.maxAccessCount !== null && profile.maxAccessCount !== undefined
                        ? t("profiles.sourcesSourcesVisitsCountLimit", {
                            sources: profile.sourceIds.length,
                            count: profile.accessCount.toLocaleString(),
                            limit: profile.maxAccessCount.toLocaleString(),
                          })
                        : t("profiles.sourcesSourcesVisitsCountUnlimited", {
                            sources: profile.sourceIds.length,
                            count: profile.accessCount.toLocaleString(),
                          })
                    }}
                  </p>
                </div>
              </div>
              <UiSwitch
                class="mt-0.5 shrink-0"
                :model-value="profile.enabled"
                :disabled="togglingProfileIds.has(profile.id)"
                :label="profile.enabled ? t('admin.disableGroup') : t('admin.enableGroup')"
                @update:model-value="(val) => toggleEnabled(profile, Boolean(val))"
              />
            </div>

            <p v-if="profile.description" class="mt-2 truncate text-[11.5px] text-ink-2" :title="profile.description">
              {{ profile.description }}
            </p>
            <div
              class="st-agg-traffic mt-2.5"
              :title="profileTraffic(profile) ? t('profiles.summedAcrossLinkedSources') : t('admin.noTrafficInfoProvided')"
            >
              <div class="st-agg-traffic__head">
                <span v-if="profileTraffic(profile)" class="mono">
                  {{ formatBytes(profileTraffic(profile)?.used ?? 0) }} /
                  {{ formatBytes(profileTraffic(profile)?.total ?? 0) }}
                </span>
                <span v-else class="st-agg-traffic__idle">{{ t("admin.noTrafficInfoProvided") }}</span>
                <span class="st-agg-traffic__tail">
                  <span v-if="profileTraffic(profile)">
                    {{ t("admin.sizeLeft", { size: formatBytes(profileTraffic(profile)?.remaining ?? 0) }) }}
                  </span>
                  <el-tag
                    v-if="profileExpirePill(profile)"
                    class="st-pill st-pill--compact"
                    :class="profileExpirePill(profile)?.className"
                    :title="profileExpirePill(profile)?.title"
                  >
                    {{ profileExpirePill(profile)?.label }}
                  </el-tag>
                </span>
              </div>
              <div class="st-agg-traffic-bar" :class="{ 'is-idle': !profileTraffic(profile) }">
                <span
                  v-if="profileTraffic(profile)"
                  :style="{ width: `${profileTraffic(profile)?.percent ?? 0}%` }"
                  :class="trafficTone(profileTraffic(profile)?.percent ?? 0)"
                />
              </div>
            </div>

            <!-- Hero metric row -->
            <div class="mt-3.5 flex flex-wrap items-center justify-between gap-2">
              <button
                type="button"
                class="st-agg-node-btn"
                :title="t('admin.clickInspectNodes')"
                @click="openNodes(profile)"
              >
                <Server class="h-3.5 w-3.5 shrink-0 text-brand-text" />
                <span class="mono text-[1.15rem] font-bold leading-none text-ink">{{ profile.nodeCount }}</span>
                <span class="text-[11.5px] font-medium text-ink-2">{{ t("admin.nodes") }}</span>
                <ChevronRight class="h-3.5 w-3.5 text-ink-3" />
              </button>
              <div class="flex flex-wrap items-center gap-1">
                <el-tag v-if="profile.prefixSourceName" class="st-pill st-pill--compact">{{ t("profiles.prefix") }}</el-tag>
                <el-tag v-if="profile.dedupNodes" class="st-pill st-pill--compact">{{ t("profiles.dedup") }}</el-tag>
                <el-tag v-if="nodeSortLabel(profile.nodeSort)" class="st-pill st-pill--compact">{{ nodeSortLabel(profile.nodeSort) }}</el-tag>
              </div>
            </div>

            <p
              v-if="profile.ruleConfigUrl"
              class="st-agg-rule-line"
              :title="ruleDisplayLabel(profile.ruleConfigUrl) || profile.ruleConfigUrl"
            >
              <FileCode2 class="h-3 w-3 shrink-0" aria-hidden="true" />
              <span class="truncate">{{ ruleDisplayLabel(profile.ruleConfigUrl) }}</span>
            </p>

            <!-- Compact source composition -->
            <div class="mt-2.5 flex flex-wrap items-center gap-1.5">
              <span
                v-for="source in linkedSources(profile).slice(0, 4)"
                :key="source.id"
                class="inline-flex items-center gap-1.5 rounded-full border border-line bg-soft px-2 py-0.5 text-[11px] text-ink-2"
              >
                <span class="h-1.5 w-1.5 rounded-full" :class="sourceDotClass(source)" />
                <span class="max-w-[120px] truncate">{{ source.name }}</span>
              </span>
              <span
                v-if="linkedSources(profile).length > 4"
                class="rounded-full border border-line bg-soft px-2 py-0.5 text-[11px] text-ink-3"
              >
                +{{ linkedSources(profile).length - 4 }}
              </span>
              <el-tag v-if="sourceMissingCount(profile) > 0" class="st-pill st-pill--warn st-pill--compact">
                {{ t("profiles.countMissing", { count: sourceMissingCount(profile) }) }}
              </el-tag>
              <span v-if="profile.sourceIds.length === 0" class="text-[11px] text-warn">{{ t("profiles.noSourcesSelected") }}</span>
            </div>

            <!-- Bottom-pinned quick-copy bar -->
            <div v-if="normalizedBaseUrl" class="mt-auto pt-3">
              <div v-if="profile.enabled" class="st-agg-link-bar">
                <span class="st-agg-auto-badge">
                  {{ profile.ruleConfigUrl && publicConvertEnabled ? t("admin.ruleConvert") : t("admin.autoDetect") }}
                </span>
                <code class="mono min-w-0 flex-1 truncate text-[11.5px] text-ink-2" :title="quickProfileUrl(profile)">
                  {{ quickProfileUrl(profile) }}
                </code>
                <button
                  type="button"
                  class="st-agg-copy-btn"
                  :class="{ 'is-copied': isCopied(`agg-quick:${profile.id}`) }"
                  :title="isCopied(`agg-quick:${profile.id}`) ? t('common.copied') : t('common.copy')"
                  :aria-label="isCopied(`agg-quick:${profile.id}`) ? t('common.copied') : t('common.copy')"
                  @click="copyQuickLink(profile)"
                >
                  <Check v-if="isCopied(`agg-quick:${profile.id}`)" class="h-3.5 w-3.5" />
                  <Copy v-else class="h-3.5 w-3.5" />
                </button>
              </div>
              <p v-else class="st-agg-paused">
                {{ t("profiles.groupDisabledEnableRestoreAccess") }}
              </p>
            </div>
          </div>

          <!-- Separated subtle footer -->
          <footer class="st-agg-card__foot">
            <UiButton variant="soft" size="sm" @click="openExport(profile)">
              <Share2 class="h-3.5 w-3.5" />
              {{ t("profiles.export") }}
            </UiButton>
            <div class="flex items-center gap-0.5">
              <el-button
                text
                class="st-el-icon-btn"
                :title="t('profiles.statsLogs')"
                :aria-label="t('profiles.statsLogs')"
                @click="openStats(profile)"
              >
                <BarChart3 class="h-3.5 w-3.5" />
              </el-button>
              <el-button
                text
                class="st-el-icon-btn"
                :disabled="refreshingProfileIds.has(profile.id) || profile.sourceIds.length === 0"
                :title="t('profiles.refreshLinkedSources')"
                :aria-label="t('profiles.refreshLinkedSources')"
                @click="refreshProfileSources(profile)"
              >
                <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': refreshingProfileIds.has(profile.id) }" />
              </el-button>
              <el-button
                text
                class="st-el-icon-btn"
                :title="t('admin.edit')"
                :aria-label="t('admin.edit')"
                @click="openEdit(profile)"
              >
                <Pencil class="h-3.5 w-3.5" />
              </el-button>
              <el-button
                text
                class="st-el-icon-btn text-danger hover:text-danger"
                :title="t('admin.delete')"
                :aria-label="t('admin.delete')"
                @click="pendingDelete = profile"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </el-button>
            </div>
          </footer>
        </article>
      </div>
    </template>

    <AggExportDialog
      :open="exportDialog.open"
      :profile="exportDialog.profile"
      :public-base-url="publicBaseUrl"
      :public-convert-enabled="publicConvertEnabled"
      :remote-configs="remoteConfigs"
      @update:open="(val) => (exportDialog.open = val)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
      @open-public-settings="(section) => emit('openPublicSettings', section)"
    />

    <AggProfileStatsDialog
      :open="statsDialog.open"
      :profile="statsDialog.profile"
      :public-base-url="publicBaseUrl"
      @update:open="(val) => (statsDialog.open = val)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
      @changed="load(true)"
      @updated="handleProfileUpdated"
      @open-public-settings="(section) => emit('openPublicSettings', section)"
    />

    <AggNodesDialog
      :open="nodesDialog.open"
      mode="profile"
      :target-id="nodesDialog.profileId"
      :title="nodesDialog.title"
      @update:open="(val) => (nodesDialog.open = val)"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <UiDialog
      :open="formOpen"
      :title="editing ? t('profiles.editAggregateGroup') : t('profiles.newAggregateGroup')"
      :description="t('profiles.pickSourcesPipelineRulesSelectedRouting')"
      size="lg"
      @update:open="(value) => !value && closeForm()"
    >
      <form id="agg-profile-form" class="st-agg-form" @submit.prevent="submitForm">
        <el-alert v-if="formError" :title="formError" type="error" :closable="false" show-icon class="st-el-alert" />

        <!-- 区块 1：基础信息 -->
        <section class="st-agg-form-section">
          <div class="st-agg-form-section__head">
            <h3 class="st-agg-form-section__title">{{ t("profiles.basicInfo") }}</h3>
          </div>
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="st-label st-label--required">{{ t("admin.groupName") }}</label>
              <el-input v-model="form.name" maxlength="60" :placeholder="t('profiles.profileNamePlaceholder')" />
            </div>
            <div>
              <label class="st-label">{{ t("profiles.descriptionOptional") }}</label>
              <el-input v-model="form.description" maxlength="200" :placeholder="t('profiles.purposeIncludedProviders')" />
            </div>
          </div>
          <div class="st-agg-id-card">
            <div class="st-agg-id-card__head">
              <div class="st-agg-id-card__title-wrap">
                <span class="st-head-icon st-head-icon--violet st-agg-id-icon" aria-hidden="true">
                  <KeyRound class="h-3.5 w-3.5" />
                </span>
                <label class="st-agg-id-card__label">{{ t("admin.subscriptionId") }}</label>
                <span
                  v-if="!editing && !form.token.trim()"
                  class="st-pill st-pill--compact st-agg-id-pill"
                >
                  {{ t("profiles.auto") }}
                </span>
                <span
                  v-else-if="editing && form.token.trim().toLowerCase() !== editing.token.toLowerCase()"
                  class="st-pill st-pill--warn st-pill--compact st-agg-id-pill"
                >
                  {{ t("profiles.pendingSave") }}
                </span>
                <span
                  v-else-if="!editing && form.token.trim()"
                  class="st-pill st-pill--compact st-agg-id-pill is-brand"
                >
                  {{ t("profiles.customId") }}
                </span>
              </div>
              <div class="st-agg-id-card__actions" :class="{ 'is-editing': Boolean(editing) }">
                <UiButton
                  type="button"
                  variant="quiet"
                  size="sm"
                  @click="randomizeFormToken"
                >
                  <Shuffle class="h-3.5 w-3.5" />
                  {{ t("profiles.randomize") }}
                </UiButton>
                <UiButton
                  v-if="editing"
                  type="button"
                  variant="danger-quiet"
                  size="sm"
                  @click="resetEditingTokenOpen = true"
                >
                  <RotateCcw class="h-3.5 w-3.5" />
                  {{ t("admin.resetId") }}
                </UiButton>
              </div>
            </div>
            <el-input
              v-model="form.token"
              class="mono st-agg-id-card__input"
              maxlength="64"
              :placeholder="editing ? t('profiles.idPlaceholder') : t('profiles.leaveBlankAutoGenerateEnter4')"
            >
              <template #prepend>/agg/</template>
            </el-input>
            <div class="st-agg-id-preview">
              <span class="st-agg-id-preview__label">{{ t("profiles.urlPreview") }}</span>
              <code class="mono st-agg-id-preview__url" :title="formPreviewUrl || undefined"><template v-if="formPreviewUrl">{{ formPreviewUrl }}</template><template v-else>{{ normalizedBaseUrl }}/agg/<span class="st-agg-url-placeholder">&lt;{{ t("profiles.autoGenerated") }}&gt;</span></template></code>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                class="st-agg-id-preview__copy shrink-0"
                :disabled="!formPreviewUrl"
                @click="copyFormPreviewUrl"
              >
                <Check v-if="isCopied('form:url')" class="h-3.5 w-3.5 text-ok" />
                <Copy v-else class="h-3.5 w-3.5" />
                {{ isCopied("form:url") ? t("common.copied") : t("common.copy") }}
              </UiButton>
            </div>
            <p class="st-agg-id-card__hint">
              {{
                editing
                  ? t("profiles.changeIdHint")
                  : t("profiles.createIdHint")
              }}
            </p>
          </div>
        </section>

        <!-- 区块 2：订阅源 -->
        <section class="st-agg-form-section">
          <div class="st-agg-form-section__head">
            <div class="flex min-w-0 items-center gap-2">
              <h3 class="st-agg-form-section__title">{{ t("admin.sources") }}</h3>
              <span class="st-agg-form-count mono">
                {{ t("profiles.selectedTotalSelected", { selected: form.sourceIds.length, total: sources.length }) }}
              </span>
            </div>
            <div class="flex shrink-0 items-center gap-1">
              <UiButton type="button" variant="ghost" size="sm" class="h-7 px-2 text-[11px]" :disabled="sources.length === 0" @click="selectAllSources">{{ t("admin.selectAll") }}</UiButton>
              <UiButton type="button" variant="ghost" size="sm" class="h-7 px-2 text-[11px]" :disabled="sources.length === 0" @click="selectEnabledSources">{{ t("profiles.enabledOnly") }}</UiButton>
              <UiButton type="button" variant="ghost" size="sm" class="h-7 px-2 text-[11px]" :disabled="sources.length === 0 || form.sourceIds.length === 0" @click="clearSources">{{ t("common.clear") }}</UiButton>
            </div>
          </div>
          <div
            v-if="sources.length === 0"
            class="flex flex-wrap items-center justify-between gap-2 rounded-field border border-line bg-soft px-3 py-3 text-xs text-ink-2"
          >
            <span>{{ t("profiles.noSourcesYetAddOneSources") }}</span>
            <UiButton type="button" variant="quiet" size="sm" @click="goAddSources">
              {{ t("profiles.goSources") }}
            </UiButton>
          </div>
          <div v-else class="st-scroll-stable st-agg-source-grid grid max-h-48 grid-cols-1 gap-2 overflow-y-auto pr-1 sm:grid-cols-2">
            <label
              v-for="source in sources"
              :key="source.id"
              class="st-agg-source-item"
              :class="{ 'is-selected': form.sourceIds.includes(source.id) }"
            >
              <input
                v-model="form.sourceIds"
                type="checkbox"
                :value="source.id"
                class="mt-0.5 h-4 w-4 shrink-0 accent-[var(--st-brand)]"
              />
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-1.5 text-xs font-medium text-ink">
                  <span class="h-1.5 w-1.5 shrink-0 rounded-full" :class="sourceDotClass(source)" />
                  <span class="truncate">{{ source.name }}</span>
                </span>
                <span class="mt-0.5 block text-[11px] text-ink-3">
                  {{ t("profiles.countNodesStatus", { count: source.nodeCount, status: source.enabled ? source.format || t("admin.pendingFetch") : t("common.disabled") }) }}
                </span>
              </span>
            </label>
          </div>
        </section>

        <!-- 区块 3：节点筛选与处理 -->
        <section class="st-agg-form-section">
          <div class="st-agg-form-section__head">
            <h3 class="st-agg-form-section__title">{{ t("profiles.nodeFilteringProcessing") }}</h3>
          </div>
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="st-label">{{ t("profiles.includeKeywordsOptional") }}</label>
              <el-input
                v-model="form.includeKeywords"
                type="textarea"
                :rows="2"
                :placeholder="t('profiles.includePlaceholder')"
                spellcheck="false"
              />
              <p class="st-hint">{{ t("profiles.includeFilterHint") }}</p>
            </div>
            <div>
              <label class="st-label">{{ t("profiles.excludeKeywordsOptional") }}</label>
              <el-input
                v-model="form.excludeKeywords"
                type="textarea"
                :rows="2"
                :placeholder="t('profiles.excludePlaceholder')"
                spellcheck="false"
              />
              <p class="st-hint">{{ t("profiles.excludeFilterHint") }}</p>
            </div>
          </div>

          <div class="st-agg-toggle-group">
            <div class="st-agg-toggle-row" :class="{ 'is-active': form.prefixSourceName }">
              <div class="min-w-0 flex-1">
                <p class="st-agg-toggle-row__title">{{ t("profiles.sourcePrefix") }}</p>
                <p class="st-agg-toggle-row__desc">{{ t("profiles.prependSourceNameNodes") }}</p>
              </div>
              <UiSwitch v-model="form.prefixSourceName" :label="t('profiles.sourcePrefix')" />
            </div>

            <div class="st-agg-toggle-row" :class="{ 'is-active': form.dedupNodes }">
              <div class="min-w-0 flex-1">
                <p class="st-agg-toggle-row__title">{{ t("profiles.smartDedup") }}</p>
                <p class="st-agg-toggle-row__desc">{{ t("profiles.deduplicateProtocolHostPort") }}</p>
              </div>
              <UiSwitch v-model="form.dedupNodes" :label="t('profiles.smartDedup')" />
            </div>

            <div class="st-agg-toggle-row is-column-desc" :class="{ 'is-active': form.renameNodes }">
              <div class="min-w-0 flex-1">
                <div class="flex items-start justify-between gap-3">
                  <div class="min-w-0 flex-1">
                    <p class="st-agg-toggle-row__title">{{ t("profiles.autoRenameNodes") }}</p>
                    <p class="st-agg-toggle-row__desc">
                      {{ t("profiles.rewritesNodeNamesRegionIndexTrait") }}
                    </p>
                  </div>
                  <UiSwitch v-model="form.renameNodes" :label="t('profiles.autoRenameNodes')" />
                </div>
                <div class="st-agg-rename-preview" :class="{ 'is-active': form.renameNodes }">
                  <span class="st-agg-rename-preview__label">{{ t("profiles.example") }}</span>
                  <span class="st-agg-rename-preview__chip">{{ t("profiles.hk01ResidentialFast") }}</span>
                  <span class="st-agg-rename-preview__fallback">{{ t("profiles.shownNode02RegionUnrecognized") }}</span>
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- 区块 4：输出与分流 -->
        <section class="st-agg-form-section">
          <div class="st-agg-form-section__head">
            <h3 class="st-agg-form-section__title">{{ t("profiles.outputRouting") }}</h3>
          </div>
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="st-label">{{ t("profiles.nodeSort") }}</label>
              <UiSelect
                :model-value="form.nodeSort"
                :options="sortOptions"
                :aria-label="t('profiles.nodeSort')"
                @update:model-value="(val) => (form.nodeSort = val === 'region' || val === 'name' ? val : 'default')"
              />
            </div>
            <div>
              <label class="st-label st-label--required">{{ t("profiles.defaultRoutingRules") }}</label>
              <RuleConfigSelect
                v-model="form.ruleConfigUrl"
                :items="remoteConfigs"
                :placeholder="t('common.selectEnterRuleUrl')"
                :aria-label="t('profiles.defaultRoutingRules')"
              />
            </div>
          </div>

          <div class="st-agg-toggle-group">
            <div class="st-agg-toggle-row" :class="{ 'is-active': form.hideTraffic }">
              <div class="min-w-0 flex-1">
                <p class="st-agg-toggle-row__title">{{ t("profiles.hideTrafficUsage") }}</p>
                <p class="st-agg-toggle-row__desc">{{ t("profiles.omitUploadDownloadTotalTrafficResponse") }}</p>
              </div>
              <UiSwitch v-model="form.hideTraffic" :label="t('profiles.hideTrafficUsage')" />
            </div>

            <div class="st-agg-toggle-row" :class="{ 'is-active': form.hideExpire }">
              <div class="min-w-0 flex-1">
                <p class="st-agg-toggle-row__title">{{ t("profiles.hideExpirationTime") }}</p>
                <p class="st-agg-toggle-row__desc">{{ t("profiles.hideExpirationHint") }}</p>
              </div>
              <UiSwitch v-model="form.hideExpire" :label="t('profiles.hideExpirationTime')" />
            </div>

            <div class="st-agg-toggle-row" :class="{ 'is-active': form.blockBrowser }">
              <div class="min-w-0 flex-1">
                <p class="st-agg-toggle-row__title">{{ t("profiles.blockBrowserAccess") }}</p>
                <p class="st-agg-toggle-row__desc">{{ t("profiles.return404OpenedBrowserWithoutAffecting") }}</p>
              </div>
              <UiSwitch v-model="form.blockBrowser" :label="t('profiles.blockBrowserAccess')" />
            </div>

            <div class="pt-1">
              <label class="st-label inline-flex items-center gap-1">
                <span>{{ t("admin.maxAccessCount") }}</span>
                <UiHelpTip
                  :title="t('admin.maxAccessCount')"
                  :text="t('profiles.returns410ReachedDisabledProfilesReturn')"
                  :label="t('admin.viewMaxAccessCountInfo')"
                />
              </label>
              <el-input
                v-model="form.maxAccessCount"
                class="mono"
                inputmode="numeric"
                clearable
                maxlength="7"
                :placeholder="t('admin.leaveBlankUnlimited11000')"
              />
            </div>
          </div>
        </section>
      </form>
      <template #footer>
        <UiButton variant="quiet" size="sm" :disabled="saving" @click="closeForm">{{ t("common.cancel") }}</UiButton>
        <UiButton type="submit" form="agg-profile-form" variant="primary" size="sm" :loading="saving">
          {{ saving ? t("admin.saving") : editing ? t("admin.saveChanges") : t("admin.createGroup") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('profiles.deleteAggregateGroup')"
      :message="pendingDeleteMessage"
      :confirm-label="t('admin.deleteGroup')"
      :loading="confirming"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />

    <ConfirmDialog
      :open="resetEditingTokenOpen"
      :title="t('profiles.resetSubscriptionId')"
      :message="editing ? t('profiles.resetLinkWarning', { name: editing.name }) : ''"
      :confirm-label="t('common.confirmReset')"
      :loading="resettingEditingToken"
      @update:open="(value) => !value && (resetEditingTokenOpen = false)"
      @confirm="confirmResetEditingToken"
    />
  </div>
</template>

<style scoped>

.st-agg-traffic {
  display: grid;
  gap: 5px;
  min-width: 0;
}

.st-agg-traffic__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.35;
}

.st-agg-traffic__head > .mono {
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.st-agg-traffic__idle {
  color: var(--st-ink-3);
}

.st-agg-traffic__tail {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  color: var(--st-ink-3);
}

.st-agg-traffic-bar {
  position: relative;
  height: 5px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--st-bg-soft);
}

.st-agg-traffic-bar.is-idle {
  background: color-mix(in srgb, var(--st-line-2) 45%, var(--st-bg));
}

.st-agg-paused {
  display: flex;
  align-items: center;
  min-height: 42px;
  color: var(--st-ink-3);
  font-size: 11.5px;
}

@media (max-width: 639px) {
  .st-agg-paused {
    min-height: 48px;
  }
}

.st-agg-rule-line {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  margin-top: 6px;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.4;
}

.st-agg-traffic-bar > span {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--st-brand);
  transition: width 0.3s var(--st-ease);
}

.st-agg-traffic-bar > span.is-warn {
  background: var(--st-warn);
}

.st-agg-traffic-bar > span.is-danger {
  background: var(--st-danger);
}
.st-agg-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.st-agg-toolbar > * {
  min-width: 0;
}

.st-agg-search {
  flex: 1 1 220px;
  min-width: 0;
}
.st-agg-base-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  max-width: 240px;
  height: 34px;
  padding: 0 11px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease);
}
.st-agg-base-pill.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 35%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn) 8%, var(--st-bg));
  color: var(--st-warn);
}
@media (hover: hover) and (pointer: fine) {
  .st-agg-base-pill:hover {
    border-color: var(--st-brand-line);
  }
}
.st-agg-card {
  position: relative;
  display: flex;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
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
  gap: 6px;
  padding: 9px 10px 9px 14px;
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
}
.st-agg-icon.is-violet {
  background: var(--st-violet-soft);
  color: var(--st-violet);
}
.st-agg-icon.is-disabled {
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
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
.st-agg-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.st-agg-form-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 13px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}
.st-agg-form-section__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.st-agg-form-section__title {
  margin: 0;
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 650;
  line-height: 1.3;
}
.st-agg-form-count {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 10.5px;
  font-weight: 500;
  line-height: 1;
}
.st-agg-source-item {
  display: flex;
  align-items: flex-start;
  gap: 9px;
  padding: 9px 11px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-agg-source-item:hover {
    border-color: var(--st-line-2);
  }
}
.st-agg-source-item.is-selected {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 68%, var(--st-bg));
}
.st-agg-toggle-group {
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}
.st-agg-toggle-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 11px 13px;
  border-bottom: 1px solid var(--st-line);
  transition: background-color var(--st-t-fast) var(--st-ease);
}
.st-agg-toggle-row:last-child {
  border-bottom: 0;
}
.st-agg-toggle-row.is-column-desc {
  align-items: flex-start;
}
.st-agg-toggle-row.is-active {
  background: color-mix(in srgb, var(--st-brand-soft) 36%, var(--st-bg-soft));
}
.st-agg-toggle-row__title {
  margin: 0;
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.35;
}
.st-agg-toggle-row__desc {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.48;
}
.st-agg-rename-preview {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  margin-top: 8px;
  padding: 7px 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.4;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-agg-rename-preview.is-active {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 45%, var(--st-bg));
  color: var(--st-ink-2);
}
.st-agg-rename-preview__label {
  flex: none;
  font-weight: 600;
  color: var(--st-ink-3);
}
.st-agg-rename-preview.is-active .st-agg-rename-preview__label {
  color: var(--st-brand-text);
}
.st-agg-rename-preview__chip {
  display: inline-flex;
  align-items: center;
  padding: 1px 7px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 500;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}
.st-agg-rename-preview.is-active .st-agg-rename-preview__chip {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-agg-rename-preview__fallback {
  color: var(--st-ink-3);
}
.st-agg-id-card {
  display: flex;
  flex-direction: column;
  gap: 9px;
  min-width: 0;
  margin-top: 2px;
  padding: 11px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg-soft) 72%, var(--st-bg));
}
.st-agg-id-card__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 10px;
  min-width: 0;
}
.st-agg-id-card__title-wrap {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.st-agg-id-icon {
  width: 22px;
  height: 22px;
  border-radius: 6px;
}
.st-agg-id-card__label {
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.3;
}
.st-agg-id-pill {
  font-size: 10.5px;
}
.st-agg-id-pill.is-brand {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-agg-id-card__actions {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  flex: none;
}
.st-agg-id-card__actions :deep(.el-button + .el-button) {
  margin-left: 0;
}
.st-agg-id-card__input {
  width: 100%;
  min-width: 0;
}
.st-agg-id-card__input :deep(.el-input-group__prepend) {
  padding: 0 10px;
  font-family: var(--st-font-mono);
  font-size: 12px;
  color: var(--st-ink-2);
}
.st-agg-id-preview {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 6px 6px 6px 10px;
  border: 1px solid var(--st-line);
  border-left: 3px solid color-mix(in srgb, var(--st-brand) 65%, transparent);
  border-radius: 8px;
  background: var(--st-bg);
}
.st-agg-id-preview__label {
  flex: none;
  padding: 1px 6px;
  border-radius: 5px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.45;
  white-space: nowrap;
}
.st-agg-id-preview__url {
  min-width: 0;
  flex: 1 1 auto;
  overflow-wrap: anywhere;
  font-size: 11.5px;
  line-height: 1.5;
}
.st-agg-url-placeholder {
  color: var(--st-ink-3);
}
.st-agg-id-card__hint {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.5;
}
@media (max-width: 639px) {
  .st-agg-id-card {
    gap: 8px;
    padding: 10px 11px;
  }
  .st-agg-id-card__actions {
    width: auto;
  }
  .st-agg-id-card__actions.is-editing {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    width: 100%;
    gap: 6px;
  }
  .st-agg-id-card__actions :deep(.el-button) {
    min-width: 0;
    min-height: 34px;
    padding: 0 10px;
    font-size: 11.5px;
    white-space: nowrap;
  }
  .st-agg-id-card__actions.is-editing :deep(.el-button) {
    width: 100%;
    padding: 0 6px;
  }
  .st-agg-id-card__actions :deep(.el-button > span) {
    gap: 4px;
  }
  .st-agg-id-preview {
    flex-direction: row;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 8px;
    padding: 8px 9px;
  }
  .st-agg-id-preview__label {
    order: 1;
  }
  .st-agg-id-preview__copy {
    order: 2;
    margin-left: auto;
    min-height: 34px;
  }
  .st-agg-id-preview__url {
    order: 3;
    flex: 1 0 100%;
    width: 100%;
  }
  .st-agg-form {
    gap: 10px;
  }
  .st-agg-form-section {
    padding: 11px 12px;
  }
  .st-agg-toggle-row {
    padding: 10px 11px;
  }
}
</style>