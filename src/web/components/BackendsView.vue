<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  BackendExchange,
  BackendHourBucket,
  BackendListResponse,
  BackendUpsert,
  BackendView,
  CacheStats,
  ConverterInstanceView,
  RoutingSettings,
} from "@shared/types";
import {
  ArrowLeftRight,
  ChevronDown,
  Eraser,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Save,
  Server,
  SlidersHorizontal,
  Trash2,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { parseSurgeVersions, summarizeTargets } from "../backendExchange";
import { exchangeFailureTitle, exchangeReasonLabel } from "../exchangeReason";
import { useDraft } from "../composables/useDraft";
import { formatBytes, formatLatencyMs, formatTime, routingStrategyLabel } from "../format";
import { converterStatusMeta } from "../converterTasks";
import BackendExchangeDialog from "./BackendExchangeDialog.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiHelpTip from "./ui/UiHelpTip.vue";
import UiSegmented from "./ui/UiSegmented.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{
  pool: BackendListResponse | null;
  cacheStats?: CacheStats | null;
  loading?: boolean;
}>();

const emit = defineEmits<{
  refresh: [];
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  manageConverters: [];
}>();

const strategyOptions = computed(() => [
  { value: "weighted_rr", label: routingStrategyLabel("weighted_rr"), hint: t("backends.weightedHint") },
  { value: "least_latency", label: routingStrategyLabel("least_latency"), hint: t("backends.latencyHint") },
  { value: "sticky", label: routingStrategyLabel("sticky"), hint: t("backends.affinityHint") },
]);
const STICKY_KEY_OPTIONS = computed(() => [
  { value: "sub_id", label: t("admin.subscriptionId") },
  { value: "url", label: t("common.subscriptionUrl") },
  { value: "ip", label: t("admin.clientIp") },
]);
const showRouting = ref(false);
const savingRouting = ref(false);
const cacheStats = ref<CacheStats | null>(null);
watch(
  () => props.cacheStats,
  (value) => {
    if (value) cacheStats.value = value;
  },
  { immediate: true },
);
const probingId = ref<number | null>(null);
const probingAll = ref(false);
const togglingFields = reactive(new Set<string>());

const DEFAULT_ROUTING: RoutingSettings = {
  strategy: "weighted_rr",
  maxAttempts: 2,
  attemptTimeoutMs: 10000,
  totalTimeoutMs: 25000,
  probeIntervalSec: 15,
  failureThreshold: 3,
  cooldownSec: 30,
  stickyKey: "sub_id",
  canaryBackendId: null,
  canaryPercent: 0,
  cacheEnabled: false,
  cacheTtlSec: 60,
  cacheMaxEntries: 512,
  cacheMaxBodyBytes: 2 * 1024 * 1024,
  cacheStaleIfError: true,
};

const {
  draft: routingForm,
  dirty: routingDirty,
  dirtyCount: routingDirtyCount,
  commit: commitRouting,
  reset: resetRoutingForm,
  rebase: rebaseRouting,
} = useDraft<RoutingSettings>(DEFAULT_ROUTING);

watch(
  () => props.pool?.routing,
  (routing) => {
    if (!routing) return;
    // Never overwrite local edits when the pool refreshes (e.g. after a probe).
    if (routingDirty.value) rebaseRouting(routing);
    else commitRouting(routing);
  },
  { immediate: true },
);

watch(
  [routingDirty, routingDirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => emit("dirtyChange", false, 0));

const summary = computed(() => props.pool?.summary ?? null);
const backends = computed(() => props.pool?.items ?? []);
const exchangeId = ref<number | null>(null);
const exchangeBackend = computed(() => backends.value.find((b) => b.id === exchangeId.value));
const exchangeMap = ref<Record<number, BackendExchange>>({});

async function loadExchangeBackends() {
  try {
    const res = await api.exchangeBackends();
    const next: Record<number, BackendExchange> = {};
    for (const item of res?.items ?? []) {
      next[item.id] = item;
    }
    exchangeMap.value = next;
  } catch {
    // Keep last known snapshot silently; backend pool still remains usable.
  }
}

watch(
  () => props.pool?.items,
  (items) => {
    if (items && items.length > 0) void loadExchangeBackends();
  },
);

onMounted(() => {
  void loadExchangeBackends();
});

function exchangeFor(id: number): BackendExchange | null {
  return exchangeMap.value[id] ?? null;
}

function exchangeBadge(id: number): { label: string; cls: string } {
  const ex = exchangeFor(id);
  const failure = exchangeFailureTitle(ex);
  if (failure) return { label: failure, cls: "st-ex-badge--warn" };
  if (!ex || ex.transport === "unknown") {
    return { label: t("exchange.badgeUnchecked"), cls: "st-ex-badge--muted" };
  }
  if (ex.transport === "native_push") {
    return { label: t("exchange.nativePush"), cls: "st-ex-badge--native" };
  }
  if (ex.transport === "private_pull") {
    return { label: t("exchange.privatePull"), cls: "st-ex-badge--private" };
  }
  return { label: t("exchange.thirdParty"), cls: "st-ex-badge--third-party" };
}

function exchangeModeLabel(ex: BackendExchange): string {
  if (ex.allowLegacy) return t("exchange.thirdParty");
  switch (ex.autoTransport) {
    case "private_pull": return t("exchange.privatePull");
    case "native_push": return t("exchange.nativePush");
    default: return t("exchange.thirdParty");
  }
}

function exchangeTransportTitle(ex: BackendExchange): string {
  const failure = exchangeFailureTitle(ex);
  if (failure) return failure;
  if (ex.transport === "native_push") return t("exchange.nativePush");
  if (ex.transport === "private_pull") return t("exchange.privatePull");
  if (ex.transport === "legacy") return t("exchange.thirdParty");
  return t("exchange.uncheckedTitle", { mode: exchangeModeLabel(ex) });
}

function exchangeCapabilities(ex: BackendExchange): Array<{ key: string; label: string; cls: string; title?: string }> {
  const list: Array<{ key: string; label: string; cls: string; title?: string }> = [];
  if (ex.transport === "native_push") {
    if (ex.mask) list.push({ key: "mask", label: t("nodeMask.mask"), cls: "st-ex-chip--ok" });
    if (ex.ruleSnapshot) {
      const hasLocalRules = ex.features?.includes("local-rules");
      list.push({
        key: "rule",
        label: hasLocalRules ? t("exchange.capLocalRulesShort") : t("exchange.ruleSnapshot"),
        cls: "st-ex-chip--ok",
      });
    }
    if (ex.features?.includes("cascade-v2")) {
      list.push({ key: "cascade", label: t("exchange.capCascadeShort"), cls: "st-ex-chip--accent" });
    }
    const surgeRange = parseSurgeVersions(ex.features);
    if (surgeRange) {
      list.push({ key: "surge", label: surgeRange, cls: "" });
    }
    if (ex.targets?.length) {
      const summary = summarizeTargets(ex.targets, 3);
      const preview = summary.more > 0 ? `${summary.items.join(" · ")} +${summary.more}` : summary.items.join(" · ");
      list.push({
        key: "targets",
        label: t("exchange.capFormatsPreview", { count: ex.targets.length, preview }),
        cls: "",
        title: summary.full,
      });
    }
    if (ex.protocols?.length) {
      list.push({
        key: "protocols",
        label: t("exchange.capProtocolsCount", { count: ex.protocols.length }),
        cls: "",
        title: ex.protocols.join(", "),
      });
    }
  } else if (ex.transport === "private_pull") {
    list.push({
      key: "mask",
      label: `${t("nodeMask.mask")} · ${ex.mask ? t("exchange.supported") : t("exchange.unsupported")}`,
      cls: ex.mask ? "st-ex-chip--ok" : "st-ex-chip--warn",
    });
    list.push({
      key: "rule",
      label: `${t("exchange.ruleSnapshot")} · ${ex.ruleSnapshot ? t("exchange.supported") : t("exchange.unsupported")}`,
      cls: ex.ruleSnapshot ? "st-ex-chip--ok" : "st-ex-chip--warn",
    });
    if (ex.callbackBase) {
      list.push({
        key: "cb",
        label: t("exchange.customCallbackSet"),
        cls: "",
        title: ex.callbackBase,
      });
    }
  }
  return list;
}

function exchangeReasonText(ex: BackendExchange): string {
  return exchangeReasonLabel(ex.reason);
}

const strategyLabel = computed(() => routingStrategyLabel(routingForm.strategy));
const usesSourceKey = computed(() => routingForm.strategy === "sticky" || routingForm.canaryPercent > 0);
const sourceKeyLabel = computed(() =>
  STICKY_KEY_OPTIONS.value.find((option) => option.value === routingForm.stickyKey)?.label ?? t("admin.subscriptionId"),
);

const timeoutSummary = computed(() => {
  const ms = routingForm.totalTimeoutMs;
  return ms >= 1000 && ms % 1000 === 0
    ? t("admin.secondsCount", { count: ms / 1000 })
    : t("backends.countMs", { count: ms });
});

const canaryOptions = computed(() => [
  { value: "0", label: t("backends.disabled") },
  ...backends.value.map((b) => ({ value: String(b.id), label: b.name })),
]);
const canaryValue = computed({
  get: () => (routingForm.canaryBackendId ? String(routingForm.canaryBackendId) : "0"),
  set: (value: string) => {
    routingForm.canaryBackendId = value === "0" ? null : Number(value);
  },
});

function statusMeta(b: BackendView): { label: string; className: string } {
  if (!b.enabled) return { label: t("common.disabled"), className: "" };
  if (b.drain) return { label: t("admin.drainingPaused"), className: "st-pill--warn" };
  if (b.circuit === "open") return { label: t("admin.autoPaused"), className: "st-pill--danger" };
  if (b.circuit === "half_open") return { label: t("admin.attemptingRecovery"), className: "st-pill--warn" };
  if (!b.online) return { label: t("admin.offline"), className: "st-pill--danger" };
  return { label: t("admin.online"), className: "st-pill--ok" };
}

function maxHourly(b: BackendView): number {
  return Math.max(1, ...b.hourly.slice(-12).map((h) => h.requests));
}

function hourlySlots(b: BackendView): BackendHourBucket[] {
  const recent = b.hourly.slice(-12);
  const slots: BackendHourBucket[] = [];
  for (let i = 0; i < 12 - recent.length; i++) {
    slots.push({ ts: 0, requests: 0, failures: 0 });
  }
  return [...slots, ...recent];
}

function formatLatency(b: BackendView): string {
  return formatLatencyMs(b.ewmaLatencyMs ?? b.probeLatencyMs);
}

function displayTags(b: BackendView): string {
  const skip = new Set(["managed", "subconverter", "subgate"]);
  return b.tags
    .split(/[,\s，]+/)
    .map((tag) => tag.trim())
    .filter((tag) => tag && !skip.has(tag.toLowerCase()))
    .join(", ");
}

function friendlyBackendError(raw: string): string {
  const text = raw.trim();
  if (!text) return "";
  if (/error sending request/i.test(text)) return t("backends.connectionFailedNoResponseBackend");
  if (/connection refused/i.test(text)) return t("backends.connectionRefusedPortNotListening");
  if (/timed?\s*out|timeout/i.test(text)) return t("backends.connectionTimedOut");
  if (/dns error|failed to lookup/i.test(text)) return t("backends.dnsResolutionFailed");
  if (/certificate|unknown issuer/i.test(text)) return t("backends.tlsCertificateVerificationFailed");
  const redirectMatch = text.match(/^HTTP\s+(30[12378])\s+redirect(?:\s*->\s*(.+))?$/i);
  if (redirectMatch) {
    const status = redirectMatch[1];
    const target = redirectMatch[2]?.trim();
    if (target) {
      return t("backends.backendRedirectedHttpStatusTargetCheck", { status, target });
    }
    return t("backends.backendRedirectedHttpStatusCheckProtocol", { status });
  }
  const legacyRedirectMatch = text.match(/^HTTP\s+(30[12378])\b/i);
  if (legacyRedirectMatch) {
    return t("backends.backendRedirectedHttpStatusCheckProtocol", {
      status: legacyRedirectMatch[1],
    });
  }
  return text;
}

function inRange(value: unknown, min: number, max: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
}

const routingErrors = reactive<Record<string, string>>({});
const routingError = ref("");
const ROUTING_FIELDS = [
  "maxAttempts",
  "attemptTimeoutMs",
  "totalTimeoutMs",
  "probeIntervalSec",
  "failureThreshold",
  "cooldownSec",
  "canaryPercent",
  "canaryBackendId",
  "cacheTtlSec",
  "cacheMaxEntries",
  "cacheMaxBodyBytes",
] as const;

function clearRoutingErrors() {
  for (const key of Object.keys(routingErrors)) delete routingErrors[key];
}

async function scrollToRoutingError() {
  await nextTick();
  const form = document.getElementById("routing-form");
  const target = form?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

for (const key of ROUTING_FIELDS) {
  watch(
    () => routingForm[key],
    () => {
      delete routingErrors[key];
      if (key === "canaryPercent") delete routingErrors.canaryBackendId;
      routingError.value = "";
    },
  );
}
watch(
  () => routingForm.cacheEnabled,
  (enabled) => {
    if (!enabled) {
      delete routingErrors.cacheTtlSec;
      delete routingErrors.cacheMaxEntries;
      delete routingErrors.cacheMaxBodyBytes;
    }
    routingError.value = "";
  },
);

function collectRoutingErrors(): Record<string, string> {
  const f = routingForm;
  const errors: Record<string, string> = {};
  if (!inRange(f.maxAttempts, 1, 5)) errors.maxAttempts = t("backends.maxAttemptsMustInteger15");
  if (!inRange(f.attemptTimeoutMs, 500, 120000)) {
    errors.attemptTimeoutMs = t("backends.attemptTimeoutMustInteger500120000");
  }
  if (!inRange(f.totalTimeoutMs, 500, 600000)) {
    errors.totalTimeoutMs = t("backends.totalWaitLimitMustInteger500");
  } else if (
    !errors.attemptTimeoutMs &&
    inRange(f.attemptTimeoutMs, 500, 120000) &&
    f.totalTimeoutMs < f.attemptTimeoutMs
  ) {
    errors.totalTimeoutMs = t("backends.waitLimitTooLow");
  }
  if (!inRange(f.probeIntervalSec, 5, 3600)) errors.probeIntervalSec = t("backends.probeIntervalMustInteger53600");
  if (!inRange(f.failureThreshold, 1, 100)) errors.failureThreshold = t("backends.failureThresholdMustInteger1100");
  if (!inRange(f.cooldownSec, 1, 3600)) errors.cooldownSec = t("backends.recoveryWaitMustInteger13600");
  if (!inRange(f.canaryPercent, 0, 100)) {
    errors.canaryPercent = t("backends.canaryPercentageMustInteger0100");
  } else if (f.canaryPercent > 0 && f.canaryBackendId == null) {
    errors.canaryBackendId = t("backends.canaryRequired");
  }
  if (f.cacheEnabled) {
    if (!inRange(f.cacheTtlSec, 1, 86400)) errors.cacheTtlSec = t("backends.cacheTtlMustInteger186400");
    if (!inRange(f.cacheMaxEntries, 1, 10000)) errors.cacheMaxEntries = t("backends.maxCacheEntriesMustInteger1");
    if (!inRange(f.cacheMaxBodyBytes, 1024, 67108864)) {
      errors.cacheMaxBodyBytes = t("backends.maxCachedResultSizeMustInteger");
    }
  }
  return errors;
}

function routingServerField(message: string): string | null {
  if (/尝试次数|max attempts/i.test(message)) return "maxAttempts";
  if (/单次请求超时|attempt timeout/i.test(message)) return "attemptTimeoutMs";
  if (/总等待|总超时|total timeout|total wait/i.test(message)) return "totalTimeoutMs";
  if (/检测间隔|probe interval/i.test(message)) return "probeIntervalSec";
  if (/连续失败|失败阈值|failure threshold|consecutive failures/i.test(message)) {
    return "failureThreshold";
  }
  if (/暂停.*恢复|恢复等待|冷却|cooldown|pause|recover/i.test(message)) return "cooldownSec";
  if (/试用后端|canary backend/i.test(message)) return "canaryBackendId";
  if (/试用比例|canary percent/i.test(message)) return "canaryPercent";
  if (/缓存有效期|cache ttl/i.test(message)) return "cacheTtlSec";
  if (/缓存条数|cache.*entries|max entries/i.test(message)) return "cacheMaxEntries";
  if (/结果.*体积|最大体积|cache.*body|body.*bytes/i.test(message)) return "cacheMaxBodyBytes";
  return null;
}

async function loadCacheStats() {
  try {
    cacheStats.value = await api.getCache();
  } catch {
    cacheStats.value = null;
  }
}

async function saveRouting() {
  if (savingRouting.value || !routingDirty.value) return;
  const errors = collectRoutingErrors();
  clearRoutingErrors();
  Object.assign(routingErrors, errors);
  routingError.value = "";
  if (Object.keys(errors).length > 0) {
    await scrollToRoutingError();
    return;
  }
  savingRouting.value = true;
  try {
    const payload: RoutingSettings = {
      ...routingForm,
      cacheTtlSec: inRange(routingForm.cacheTtlSec, 1, 86400)
        ? routingForm.cacheTtlSec
        : DEFAULT_ROUTING.cacheTtlSec,
      cacheMaxEntries: inRange(routingForm.cacheMaxEntries, 1, 10000)
        ? routingForm.cacheMaxEntries
        : DEFAULT_ROUTING.cacheMaxEntries,
      cacheMaxBodyBytes: inRange(routingForm.cacheMaxBodyBytes, 1024, 67108864)
        ? routingForm.cacheMaxBodyBytes
        : DEFAULT_ROUTING.cacheMaxBodyBytes,
    };
    const saved = await api.saveRouting(payload);
    commitRouting(saved);
    emit("notify", t("backends.routingCacheSettingsSavedApplied"), "ok");
    emit("refresh");
    await loadCacheStats();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    const field = routingServerField(message);
    if (field) {
      clearRoutingErrors();
      routingErrors[field] = message;
      await scrollToRoutingError();
    } else {
      routingError.value = message;
      await nextTick();
      document.getElementById("routing-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    savingRouting.value = false;
  }
}

function resetRouting() {
  if (savingRouting.value || !routingDirty.value) return;
  resetRoutingForm();
  clearRoutingErrors();
  routingError.value = "";
  emit("notify", t("backends.discardedUnsavedRoutingCacheChanges"), "ok");
}

async function purgeCache() {
  try {
    const res = await api.purgeCache();
    emit("notify", t("backends.clearedCountCachedResult", { count: res.purged }), "ok");
    await loadCacheStats();
  } catch (err) {
    emit(
      "notify",
      t("backends.failedClearResultCacheReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  }
}

async function toggleField(backend: BackendView, field: "enabled" | "drain") {
  const key = `${field}:${backend.id}`;
  if (togglingFields.has(key)) return;
  togglingFields.add(key);
  try {
    await api.updateBackend(backend.id, { [field]: !backend[field] });
    emit("notify", t("backends.backendNameUpdated", { name: backend.name }), "ok");
    emit("refresh");
    void loadExchangeBackends();
  } catch (err) {
    emit(
      "notify",
      t("backends.failedUpdateBackendReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    togglingFields.delete(key);
  }
}

async function probe(backend: BackendView) {
  probingId.value = backend.id;
  try {
    const res = await api.probeBackend(backend.id);
    if (res.ok) {
      emit(
        "notify",
        t("backends.nameConnectedVersionLatencyMs", {
          name: backend.name,
          version: res.version ?? t("backends.unknownVersion"),
          latency: res.latencyMs ?? 0,
        }),
        "ok",
      );
    } else {
      emit(
        "notify",
        t("backends.nameConnectionFailedReason", {
          name: backend.name,
          reason: res.error ?? t("common.unknownError"),
        }),
        "err",
      );
    }
    emit("refresh");
    void loadExchangeBackends();
  } catch (err) {
    emit(
      "notify",
      t("backends.connectionCheckFailedReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    probingId.value = null;
  }
}

async function probeAll() {
  if (probingAll.value || backends.value.length === 0) return;
  probingAll.value = true;
  try {
    const results = await Promise.all(
      backends.value.map(async (backend) => {
        try {
          const res = await api.probeBackend(backend.id);
          return { backend, ok: res.ok === true, error: res.error };
        } catch (err) {
          return { backend, ok: false, error: err instanceof Error ? err.message : t("common.unknownError") };
        }
      }),
    );
    const failed = results.filter((item) => !item.ok);
    if (failed.length === 0) {
      emit("notify", t("backends.allCountBackendsConnected", { count: results.length }), "ok");
    } else {
      const names = failed
        .slice(0, 2)
        .map((item) => item.backend.name)
        .join(t("admin.listSeparator"));
      emit(
        "notify",
        t("backends.checkCompleteHealthyHealthyFailedFailed", {
          healthy: results.length - failed.length,
          failed: failed.length,
          names,
          more: failed.length > 2 ? t("backends.etAl") : "",
        }),
        "err",
      );
    }
    emit("refresh");
    void loadExchangeBackends();
  } finally {
    probingAll.value = false;
  }
}

const converterInstances = ref<ConverterInstanceView[]>([]);
const loadingConverters = ref(false);
const convertersError = ref("");

const ADD_MODE_OPTIONS = computed(() => [
  { value: "converter", label: t("backends.linkDeployedConverter") },
  { value: "manual", label: t("backends.enterExternalBackendManually") },
]);

const modal = reactive({
  open: false,
  mode: "create" as "create" | "edit",
  id: null as number | null,
  addMode: "converter" as "converter" | "manual",
  converterId: null as number | null,
  bindWeight: 100,
  bindEnabled: true,
  bindDrain: false,
  bindTimeoutMs: 0,
  bindTags: "",
  binding: false,
  name: "",
  url: "",
  internalUrl: "",
  token: "",
  clearToken: false,
  hasToken: false,
  weight: 1,
  enabled: true,
  drain: false,
  timeoutMs: 0,
  tags: "",
  isManaged: false,
  submitting: false,
  error: "",
});
const modalErrors = reactive<Record<string, string>>({});

function clearModalErrors() {
  for (const key of Object.keys(modalErrors)) delete modalErrors[key];
}

async function scrollToModalError() {
  await nextTick();
  const form = document.getElementById("backend-modal-form");
  const target = form?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

async function scrollModalTop() {
  await nextTick();
  document.getElementById("backend-modal-form")?.closest<HTMLElement>(".st-dialog-body")?.scrollTo({ top: 0, behavior: "smooth" });
}

function validateBackendUrl(raw: string): string | null {
  const value = raw.trim();
  if (!value) return t("backends.enterBackendUrl");
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    return t("backends.invalidBackendUrlFormat");
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return t("backends.backendUrlOnlySupportsHttpHttps");
  if (!parsed.hostname) return t("backends.backendUrlMissingHostname");
  if (parsed.username || parsed.password) return t("backends.backendUrlCannotContainUsernamePassword");
  if (parsed.search || parsed.hash) return t("backends.backendUrlCannotContainQueryParameters");
  return null;
}

watch(() => modal.name, () => {
  delete modalErrors.name;
  modal.error = "";
});
watch([() => modal.url, () => modal.isManaged], () => {
  delete modalErrors.url;
  modal.error = "";
});
watch([() => modal.addMode, () => modal.converterId], () => {
  delete modalErrors.converter;
  modal.error = "";
});
watch([() => modal.weight, () => modal.timeoutMs], () => {
  delete modalErrors.weight;
  delete modalErrors.timeoutMs;
  modal.error = "";
});
watch([() => modal.bindWeight, () => modal.bindTimeoutMs], () => {
  delete modalErrors.bindWeight;
  delete modalErrors.bindTimeoutMs;
  modal.error = "";
});

const converterOptions = computed(() =>
  converterInstances.value.map((inst) => {
    const linked = inst.backendId != null && backends.value.some((b) => b.id === inst.backendId);
    return {
      value: String(inst.id),
      label: t("backends.nameStatusLinked", {
        name: inst.name,
        status: converterStatusMeta(inst.status).label,
        linked: linked ? t("backends.linkedBackend") : "",
      }),
    };
  }),
);

const selectedConverter = computed(
  () => converterInstances.value.find((inst) => inst.id === modal.converterId) ?? null,
);
const selectedConverterLinkedBackend = computed(() => {
  const inst = selectedConverter.value;
  if (!inst?.backendId) return null;
  return backends.value.find((b) => b.id === inst.backendId) ?? null;
});

async function loadConverters() {
  loadingConverters.value = true;
  convertersError.value = "";
  try {
    const res = await api.converters();
    const available = res.items.filter((inst) => inst.driver === "docker");
    converterInstances.value = available;
    const stillExists =
      modal.converterId != null && available.some((inst) => inst.id === modal.converterId);
    if (!stillExists) {
      const firstUnlinked = available.find(
        (inst) => inst.backendId == null || !backends.value.some((b) => b.id === inst.backendId),
      );
      modal.converterId = (firstUnlinked ?? available[0])?.id ?? null;
    }
  } catch (err) {
    convertersError.value = err instanceof Error ? err.message : t("backends.failedLoadConverterInstances");
    converterInstances.value = [];
    modal.converterId = null;
  } finally {
    loadingConverters.value = false;
  }
}

function selectConverter(value: string) {
  const id = Number(value);
  modal.converterId = Number.isInteger(id) && id > 0 ? id : null;
  delete modalErrors.converter;
  modal.error = "";
}

function goManageConverters() {
  modal.open = false;
  emit("manageConverters");
}

function editLinkedConverterBackend() {
  const backend = selectedConverterLinkedBackend.value;
  if (backend) openEdit(backend);
}

function openCreate() {
  Object.assign(modal, {
    open: true,
    mode: "create",
    id: null,
    addMode: "converter",
    converterId: null,
    bindWeight: 100,
    bindEnabled: true,
    bindDrain: false,
    bindTimeoutMs: 0,
    bindTags: "",
    binding: false,
    name: "",
    url: "http://127.0.0.1:25500",
    internalUrl: "",
    token: "",
    clearToken: false,
    hasToken: false,
    weight: 1,
    enabled: true,
    drain: false,
    timeoutMs: 0,
    tags: "",
    isManaged: false,
    submitting: false,
    error: "",
  });
  clearModalErrors();
  void loadConverters();
}

function openEdit(backend: BackendView) {
  Object.assign(modal, {
    open: true,
    mode: "edit",
    id: backend.id,
    name: backend.name,
    url: backend.url,
    internalUrl: backend.internalUrl ?? "",
    token: "",
    clearToken: false,
    hasToken: backend.hasToken,
    weight: backend.weight,
    enabled: backend.enabled,
    drain: backend.drain,
    timeoutMs: backend.timeoutMs ?? 0,
    tags: backend.tags,
    isManaged: backend.source === "managed",
    submitting: false,
    error: "",
  });
  clearModalErrors();
}

async function submitModal() {
  const errors: Record<string, string> = {};
  if (!modal.name.trim()) errors.name = t("backends.enterBackendName");
  if (!modal.isManaged) {
    const urlError = validateBackendUrl(modal.url);
    if (urlError) errors.url = urlError;
  }
  const weight = Number(modal.weight);
  if (!Number.isInteger(weight) || weight < 1 || weight > 100) {
    errors.weight = t("backends.weightMustInteger1100");
  }
  const timeoutMs = Number(modal.timeoutMs);
  if (!Number.isInteger(timeoutMs) || timeoutMs < 0 || timeoutMs > 120000) {
    errors.timeoutMs = t("backends.requestTimeoutMustInteger0120000");
  }
  clearModalErrors();
  Object.assign(modalErrors, errors);
  if (Object.keys(errors).length > 0) {
    modal.error = "";
    await scrollToModalError();
    return;
  }
  modal.submitting = true;
  modal.error = "";
  try {
    const payload: BackendUpsert = {
      name: modal.name.trim(),
      weight,
      enabled: modal.enabled,
      drain: modal.drain,
      timeoutMs,
      tags: modal.tags.trim(),
    };
    if (!modal.isManaged) {
      payload.url = modal.url.trim();
      payload.internalUrl = modal.internalUrl.trim();
      if (modal.mode === "create") {
        if (modal.token.trim()) payload.token = modal.token.trim();
      } else if (modal.clearToken) {
        payload.token = "";
      } else if (modal.token.trim()) {
        payload.token = modal.token.trim();
      }
    }
    if (modal.mode === "create") {
      await api.createBackend(payload);
      emit("notify", t("backends.backendAddedName", { name: payload.name }), "ok");
    } else if (modal.id !== null) {
      await api.updateBackend(modal.id, payload);
      emit("notify", t("backends.backendUpdatedName", { name: payload.name }), "ok");
    }
    modal.open = false;
    emit("refresh");
    void loadExchangeBackends();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("backends.saveFailed");
    const field = /地址|url|address/i.test(message)
      ? "url"
      : /名称|name/i.test(message)
        ? "name"
        : null;
    if (field) {
      clearModalErrors();
      modalErrors[field] = message;
      await scrollToModalError();
    } else {
      modal.error = message;
      await scrollModalTop();
    }
  } finally {
    modal.submitting = false;
  }
}

async function submitConverterBind() {
  if (modal.binding) return;
  const inst = selectedConverter.value;
  if (!inst) {
    clearModalErrors();
    modalErrors.converter = t("backends.selectDeployedConverterInstance");
    await scrollToModalError();
    return;
  }
  if (selectedConverterLinkedBackend.value) {
    clearModalErrors();
    modalErrors.converter = t("backends.converterAlreadyLinkedManagedBackendEdit");
    await scrollToModalError();
    return;
  }
  const weight = Number(modal.bindWeight);
  const timeoutMs = Number(modal.bindTimeoutMs);
  const errors: Record<string, string> = {};
  if (!Number.isInteger(weight) || weight < 1 || weight > 100) {
    errors.bindWeight = t("backends.weightMustInteger1100");
  }
  if (!Number.isInteger(timeoutMs) || timeoutMs < 0 || timeoutMs > 120000) {
    errors.bindTimeoutMs = t("backends.requestTimeoutMustInteger0120000");
  }
  if (Object.keys(errors).length > 0) {
    clearModalErrors();
    Object.assign(modalErrors, errors);
    modal.error = "";
    await scrollToModalError();
    return;
  }
  modal.binding = true;
  modal.error = "";
  try {
    const res = await api.bindConverterBackend(inst.id, {
      weight,
      enabled: modal.bindEnabled,
      drain: modal.bindDrain,
      timeoutMs,
      tags: modal.bindTags.trim(),
    });
    modal.open = false;
    emit("notify", res.message || t("backends.converterLinkedName", { name: inst.name }), "ok");
    await loadConverters();
    emit("refresh");
    void loadExchangeBackends();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("backends.failedLinkConverter");
    if (/转换器|实例|后端地址|关联|converter|instance|bind/i.test(message)) {
      clearModalErrors();
      modalErrors.converter = message;
      await scrollToModalError();
    } else {
      modal.error = message;
      await scrollModalTop();
    }
  } finally {
    modal.binding = false;
  }
}

function submitBackendForm() {
  if (modal.mode === "create" && modal.addMode === "converter") {
    void submitConverterBind();
  } else {
    void submitModal();
  }
}

const pendingDelete = ref<BackendView | null>(null);
const deleting = ref(false);

async function confirmDelete() {
  const target = pendingDelete.value;
  if (!target) return;
  deleting.value = true;
  try {
    await api.deleteBackend(target.id);
    pendingDelete.value = null;
    emit("notify", t("backends.backendDeletedName", { name: target.name }), "ok");
    emit("refresh");
    void loadExchangeBackends();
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

</script>

<template>
  <div class="st-page">
    <DraftSaveBar
      :dirty="routingDirty"
      :dirty-count="routingDirtyCount"
      :saving="savingRouting"
      :hint="t('admin.takesEffectImmediatelyAfterSavingPress')"
      :compact-hint="t('admin.takesEffectImmediatelyAfterSaving')"
      :save-label="t('backends.saveRoutingSettings')"
      @save="saveRouting"
      @reset="resetRouting"
    />

    <div class="st-backends-top">
      <section class="st-card st-stats-card" :aria-label="t('backends.backendPoolMetrics')">
      <div class="st-stats-grid">
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("backends.onlineBackends") }}</p>
          <p class="st-stat-value">
            {{ summary?.healthy ?? 0 }}
            <span class="st-stat-value__unit">/ {{ summary?.enabled ?? 0 }}</span>
          </p>
          <p class="st-stat-meta">{{ t("backends.countBackend", { count: summary?.total ?? 0 }) }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("backends.distributionStrategy") }}</p>
          <p class="st-stat-value st-stat-value--compact">{{ strategyLabel }}</p>
          <p class="st-stat-meta">
            {{ t("backends.upCountAttemptsTotalTimeoutTimeout", { count: routingForm.maxAttempts, timeout: timeoutSummary }) }}
          </p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("backends.pauseBackend") }}</p>
          <p class="st-stat-value">
            {{ summary?.openCircuit ?? 0 }}
            <span class="st-stat-value__unit">/ {{ summary?.draining ?? 0 }}</span>
          </p>
          <p class="st-stat-meta">{{ t("backends.autoPausedManualPause") }}</p>
        </div>
        <div class="st-stat-cell">
          <p class="st-stat-label">{{ t("admin.processing") }}</p>
          <p class="st-stat-value">{{ summary?.activeRequests ?? 0 }}</p>
          <p class="st-stat-meta">
            {{ t("backends.cacheStatusCountEntries", { status: routingForm.cacheEnabled ? t("admin.switchedOn") : t("admin.off"), count: cacheStats ? cacheStats.entries : "—" }) }}
          </p>
        </div>
      </div>
      </section>
      <div class="st-backends-actions">
        <UiButton :disabled="loading" @click="emit('refresh')" variant="quiet" size="sm">
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
          {{ t("admin.refresh") }}
        </UiButton>
        <UiButton
          :disabled="probingAll || backends.length === 0"
          @click="probeAll"
          variant="quiet"
          size="sm"
          :title="t('backends.testConnectivityAllBackends')"
        >
          <Play class="h-3.5 w-3.5" :class="{ 'animate-pulse': probingAll }" />
          {{ probingAll ? t("admin.checking") : t("backends.checkAll") }}
        </UiButton>
        <UiButton @click="openCreate" variant="primary" size="sm">
          <Plus class="h-3.5 w-3.5" />
          {{ t("admin.addBackend") }}
        </UiButton>
      </div>
    </div>

    <!-- Routing & cache -->
    <section class="st-card st-zone-card st-zone-card--blue p-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="st-card-head-main">
          <span class="st-head-icon st-head-icon--blue"><SlidersHorizontal class="h-3.5 w-3.5" /></span>
          <h3 class="st-section-title">{{ t("admin.routingCacheSettings") }}</h3>
          <el-tag v-if="routingDirty" class="st-pill st-pill--warn">{{ t("admin.unsaved") }}</el-tag>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <UiButton @click="purgeCache" variant="quiet" size="sm" :title="t('backends.onlyClearsGatewayMemoryResultCache')">
            <Eraser class="h-3.5 w-3.5" />
            {{ t("admin.clearResultCache") }}
          </UiButton>
          <UiButton
            :aria-expanded="showRouting"
            aria-controls="routing-form"
            @click="showRouting = !showRouting"
            variant="quiet"
            size="sm"
          >
            {{ showRouting ? t("admin.collapseSettings") : t("admin.expandSettings") }}
            <ChevronDown
              class="h-3.5 w-3.5 transition-transform duration-300 ease-out"
              :class="{ 'rotate-180': showRouting }"
              aria-hidden="true"
            />
          </UiButton>
        </div>
      </div>

      <div
        v-if="cacheStats && (routingForm.cacheEnabled || cacheStats.entries > 0)"
        class="mt-4 flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-field border border-line bg-soft px-3 py-2 text-[11px] text-ink-3"
      >
        <span>{{ t("backends.cached") }} <strong class="mono text-ink">{{ cacheStats.entries }}</strong> / {{ cacheStats.maxEntries }} {{ t("admin.entries") }}</span>
        <span>{{ t("admin.cacheHit") }} <strong class="mono text-ok">{{ cacheStats.hits }}</strong></span>
        <span>{{ t("backends.cacheMiss") }} <strong class="mono text-ink">{{ cacheStats.misses }}</strong></span>
        <span>{{ t("admin.requestCoalesced") }} <strong class="mono text-brand-text">{{ cacheStats.coalesced }}</strong></span>
        <span>{{ t("admin.staleCacheFallback") }} <strong class="mono text-warn">{{ cacheStats.staleHits }}</strong></span>
        <span>{{ t("backends.exceededCapacity") }} <strong class="mono text-ink">{{ cacheStats.evictions }}</strong></span>
      </div>

      <div
        class="st-reveal"
        :class="{ 'is-open': showRouting }"
        :inert="!showRouting"
        :aria-hidden="!showRouting"
      >
        <div class="st-reveal__inner">
          <form
            id="routing-form"
            class="st-reveal__content mt-5 space-y-5 border-t border-line pt-5"
            @submit.prevent="saveRouting"
          >
            <el-alert
              v-if="routingError"
              :title="t('backends.failedSaveRoutingCacheSettingsError', { error: routingError })"
              type="error"
              :closable="false"
              show-icon
              class="st-el-alert"
            />
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
              <div>
                <div class="st-label st-label--required st-label--help">
                  {{ t("backends.distributionStrategy") }}
                  <UiHelpTip :title="t('backends.distributionStrategy')" :width="312">
                    <div v-for="option in strategyOptions" :key="option.value">
                      <strong class="text-brand-text">{{ option.label }}</strong>
                      <p>{{ option.hint }}</p>
                    </div>
                  </UiHelpTip>
                </div>
                <UiSelect v-model="routingForm.strategy" :options="strategyOptions" :aria-label="t('backends.distributionStrategy')" />
              </div>
              <div>
                <div class="st-label st-label--help" :class="{ 'st-label--required': usesSourceKey }">
                  {{ t("backends.stickyKey") }}
                  <UiHelpTip :title="t('backends.stickyKey')" :text="t('backends.stickyKeyHint')" />
                </div>
                <UiSelect
                  v-model="routingForm.stickyKey"
                  :options="STICKY_KEY_OPTIONS"
                  :aria-label="t('backends.stickyKey')"
                  :disabled="!usesSourceKey"
                />
              </div>
              <div>
                <div class="st-label st-label--required st-label--help">
                  {{ t("backends.maxAttempts") }}
                  <UiHelpTip :title="t('common.failover')" :text="t('backends.failoverHelp')" />
                </div>
                <el-input-number
                  v-model="routingForm.maxAttempts"
                  :aria-label="t('backends.maxAttempts')"
                  :min="1"
                  :max="5"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.maxAttempts) }"
                  :aria-invalid="Boolean(routingErrors.maxAttempts)"
                />
                <p v-if="routingErrors.maxAttempts" class="st-field-error" role="alert">{{ routingErrors.maxAttempts }}</p>
                <p v-else class="st-hint">{{ t("backends.includingFirstRequestDefault2") }}</p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("backends.attemptTimeoutMs") }}</label>
                <el-input-number
                  v-model="routingForm.attemptTimeoutMs"
                  :aria-label="t('backends.attemptTimeoutMs')"
                  :min="500"
                  :max="120000"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.attemptTimeoutMs) }"
                  :aria-invalid="Boolean(routingErrors.attemptTimeoutMs)"
                />
                <p v-if="routingErrors.attemptTimeoutMs" class="st-field-error" role="alert">
                  {{ routingErrors.attemptTimeoutMs }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("backends.totalWaitLimitMs") }}</label>
                <el-input-number
                  v-model="routingForm.totalTimeoutMs"
                  :aria-label="t('backends.totalWaitLimitMs')"
                  :min="500"
                  :max="600000"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.totalTimeoutMs) }"
                  :aria-invalid="Boolean(routingErrors.totalTimeoutMs)"
                />
                <p v-if="routingErrors.totalTimeoutMs" class="st-field-error" role="alert">
                  {{ routingErrors.totalTimeoutMs }}
                </p>
                <p v-else class="st-hint">{{ t("backends.sharedAllAttempts") }}</p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("backends.probeIntervalSeconds") }}</label>
                <el-input-number
                  v-model="routingForm.probeIntervalSec"
                  :aria-label="t('backends.probeIntervalSeconds')"
                  :min="5"
                  :max="3600"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.probeIntervalSec) }"
                  :aria-invalid="Boolean(routingErrors.probeIntervalSec)"
                />
                <p v-if="routingErrors.probeIntervalSec" class="st-field-error" role="alert">
                  {{ routingErrors.probeIntervalSec }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("backends.consecutiveFailuresBeforeAutoPausing") }}</label>
                <el-input-number
                  v-model="routingForm.failureThreshold"
                  :aria-label="t('backends.consecutiveFailuresBeforeAutoPausing')"
                  :min="1"
                  :max="100"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.failureThreshold) }"
                  :aria-invalid="Boolean(routingErrors.failureThreshold)"
                />
                <p v-if="routingErrors.failureThreshold" class="st-field-error" role="alert">
                  {{ routingErrors.failureThreshold }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("backends.cooldownBeforeRecoverySeconds") }}</label>
                <el-input-number
                  v-model="routingForm.cooldownSec"
                  :aria-label="t('backends.cooldownBeforeRecoverySeconds')"
                  :min="1"
                  :max="3600"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.cooldownSec) }"
                  :aria-invalid="Boolean(routingErrors.cooldownSec)"
                />
                <p v-if="routingErrors.cooldownSec" class="st-field-error" role="alert">{{ routingErrors.cooldownSec }}</p>
              </div>
              <div>
                <div class="st-label st-label--help" :class="{ 'st-label--required': routingForm.canaryPercent > 0 }">
                  {{ t("backends.canaryBackend") }}
                  <UiHelpTip :title="t('backends.canaryBackend')" :text="t('backends.canaryHelp')" />
                </div>
                <UiSelect
                  v-model="canaryValue"
                  :options="canaryOptions"
                  :aria-label="t('backends.canaryBackend')"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.canaryBackendId) }"
                  :aria-invalid="Boolean(routingErrors.canaryBackendId)"
                />
                <p v-if="routingErrors.canaryBackendId" class="st-field-error" role="alert">
                  {{ routingErrors.canaryBackendId }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("backends.canaryPercentage") }}</label>
                <el-input-number
                  v-model="routingForm.canaryPercent"
                  :aria-label="t('backends.canaryPercentage')"
                  :min="0"
                  :max="100"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.canaryPercent) }"
                  :aria-invalid="Boolean(routingErrors.canaryPercent)"
                />
                <p v-if="routingErrors.canaryPercent" class="st-field-error" role="alert">
                  {{ routingErrors.canaryPercent }}
                </p>
                <p v-else class="st-hint">{{ t("backends.canaryHint", { key: sourceKeyLabel }) }}</p>
              </div>
            </div>

            <div class="grid grid-cols-1 gap-4 border-t border-line pt-5 sm:grid-cols-2 lg:grid-cols-4">
              <div class="flex items-start justify-between gap-3 sm:col-span-2 lg:col-span-1">
                <div>
                  <div class="text-[0.82rem] font-medium text-ink">{{ t("backends.cacheConversionResults") }}</div>
                  <p class="st-hint mt-1">{{ t("backends.storedMemoryOnlyClearedRestart") }}</p>
                </div>
                <UiSwitch v-model="routingForm.cacheEnabled" :label="t('backends.cacheConversionResults')" />
              </div>
              <div>
                <label class="st-label" :class="{ 'st-label--required': routingForm.cacheEnabled }">{{ t("backends.cacheTtlSeconds") }}</label>
                <el-input-number
                  v-model="routingForm.cacheTtlSec"
                  :aria-label="t('backends.cacheTtlSeconds')"
                  :min="1"
                  :max="86400"
                  :disabled="!routingForm.cacheEnabled"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.cacheTtlSec) }"
                  :aria-invalid="Boolean(routingErrors.cacheTtlSec)"
                />
                <p v-if="routingErrors.cacheTtlSec" class="st-field-error" role="alert">{{ routingErrors.cacheTtlSec }}</p>
              </div>
              <div>
                <label class="st-label" :class="{ 'st-label--required': routingForm.cacheEnabled }">{{ t("backends.maxCacheEntries") }}</label>
                <el-input-number
                  v-model="routingForm.cacheMaxEntries"
                  :aria-label="t('backends.maxCacheEntries')"
                  :min="1"
                  :max="10000"
                  :disabled="!routingForm.cacheEnabled"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.cacheMaxEntries) }"
                  :aria-invalid="Boolean(routingErrors.cacheMaxEntries)"
                />
                <p v-if="routingErrors.cacheMaxEntries" class="st-field-error" role="alert">
                  {{ routingErrors.cacheMaxEntries }}
                </p>
              </div>
              <div>
                <label class="st-label" :class="{ 'st-label--required': routingForm.cacheEnabled }">{{ t("backends.maxCachedResultSizeBytes") }}</label>
                <el-input-number
                  v-model="routingForm.cacheMaxBodyBytes"
                  :aria-label="t('backends.maxCachedResultSizeBytes')"
                  :min="1024"
                  :max="67108864"
                  :disabled="!routingForm.cacheEnabled"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(routingErrors.cacheMaxBodyBytes) }"
                  :aria-invalid="Boolean(routingErrors.cacheMaxBodyBytes)"
                />
                <p v-if="routingErrors.cacheMaxBodyBytes" class="st-field-error" role="alert">
                  {{ routingErrors.cacheMaxBodyBytes }}
                </p>
              </div>
              <div class="flex items-start justify-between gap-3 sm:col-span-2 lg:col-span-4">
                <div>
                  <div class="text-[0.82rem] font-medium text-ink">{{ t("backends.serveLastSuccessfulCacheAllBackends") }}</div>
                  <p class="st-hint mt-1">{{ t("backends.serveStaleCacheAllBackendsFail") }}</p>
                </div>
                <UiSwitch
                  v-model="routingForm.cacheStaleIfError"
                  :disabled="!routingForm.cacheEnabled"
                  :label="t('backends.serveStaleCacheFailure')"
                />
              </div>
            </div>

          </form>
        </div>
      </div>
    </section>

    <!-- Backend cards -->
    <div v-if="backends.length > 0" class="st-auto-grid st-backends-grid">
      <div v-for="b in backends" :key="b.id" class="st-card st-backend-card st-zone-card st-zone-card--teal flex flex-col p-4">
        <div class="flex items-start gap-2.5">
          <span class="st-head-icon st-head-icon--teal mt-2"><Server class="h-3.5 w-3.5" /></span>
          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-3">
              <h3 class="min-w-0 break-words font-display text-[0.98rem] font-semibold text-ink">
                {{ b.name }}
              </h3>
              <el-tag class="st-pill st-pill--dot shrink-0" :class="statusMeta(b).className">
                {{ statusMeta(b).label }}
              </el-tag>
            </div>
            <p
              class="mono mt-0.5 line-clamp-2 break-all text-[11px] leading-relaxed text-ink-3"
              :title="b.url"
            >
              {{ b.url }}
            </p>
          </div>
        </div>
        <div class="mt-2 flex items-center justify-between gap-2">
          <div class="flex min-w-0 flex-1 flex-wrap items-center gap-1.5">
            <el-tag class="st-pill">subconverter</el-tag>
            <el-tag v-if="b.source === 'managed'" class="st-pill st-pill--accent">{{ t("backends.managedBackend") }}</el-tag>
            <span class="st-ex-badge" :class="exchangeBadge(b.id).cls">{{ exchangeBadge(b.id).label }}</span>
            <el-tag v-if="displayTags(b)" class="st-pill">{{ displayTags(b) }}</el-tag>
          </div>
          <span class="flex shrink-0 items-center gap-1.5">
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              :title="t('admin.editBackend')"
              :aria-label="t('admin.editBackend')"
              @click="openEdit(b)"
            >
              <Pencil class="h-3.5 w-3.5" />
              <span>{{ t("admin.edit") }}</span>
            </UiButton>
            <UiButton
              type="button"
              variant="danger-quiet"
              size="sm"
              :title="t('admin.deleteBackend')"
              :aria-label="t('admin.deleteBackend')"
              @click="pendingDelete = b"
            >
              <Trash2 class="h-3.5 w-3.5" />
              <span>{{ t("admin.delete") }}</span>
            </UiButton>
          </span>
        </div>

        <div class="st-backend-stats mt-3 grid grid-cols-4 gap-2 p-2.5 text-center">
          <div>
            <div class="text-[11px] text-ink-3">{{ t("admin.requests") }}</div>
            <div class="mono mt-0.5 text-sm font-medium text-ink">{{ b.requests }}</div>
          </div>
          <div>
            <div class="text-[11px] text-ink-3">{{ t("admin.failed") }}</div>
            <div class="mono mt-0.5 text-sm font-medium" :class="b.failures > 0 ? 'text-danger' : 'text-ink'">
              {{ b.failures }}
            </div>
          </div>
          <div :title="t('backends.failoverCountHint')">
            <div class="text-[11px] text-ink-3">{{ t("common.failover") }}</div>
            <div class="mono mt-0.5 text-sm font-medium text-ink">{{ b.failoversIn }}</div>
          </div>
          <div>
            <div class="text-[11px] text-ink-3">{{ t("backends.latency") }}</div>
            <div class="mono mt-0.5 text-sm font-medium text-ink">{{ formatLatency(b) }}</div>
          </div>
        </div>

        <div class="mt-3 flex flex-wrap items-end gap-x-3 gap-y-2">
          <div
            class="flex h-[26px] min-w-[120px] max-w-[420px] flex-1 items-end justify-between gap-[3px]"
          >
            <div
              v-for="(h, idx) in hourlySlots(b)"
              :key="h.ts || 'empty-' + idx"
              class="w-[5px] shrink-0 rounded-t-[2px]"
              :class="
                h.requests === 0
                  ? 'bg-line'
                  : h.failures > 0
                    ? 'bg-danger/70'
                    : 'bg-[var(--st-chart-1)] opacity-75'
              "
              :style="{ height: (h.requests === 0 ? 2 : Math.max(4, Math.round((h.requests / maxHourly(b)) * 26))) + 'px' }"
              :title="h.requests > 0 ? t('backends.timeRequestsRequestsFailuresFailures', { time: formatTime(h.ts), requests: h.requests, failures: h.failures }) : undefined"
            />
          </div>
          <span
            class="shrink-0 whitespace-nowrap text-[11px] text-ink-3"
            :title="t('backends.higherWeightReceivesMoreRequests')"
          >
            {{ t("admin.weightLabel", { weight: b.weight }) }}
            <template v-if="b.timeoutMs">{{ t("backends.timeoutTimeoutMs", { timeout: b.timeoutMs }) }}</template>
          </span>
        </div>

        <div class="mt-3 space-y-2 border-t border-line pt-3 text-[11px] leading-relaxed text-ink-3">
          <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
            <span class="flex items-center gap-2">
              <UiSwitch
                :model-value="b.enabled"
                :disabled="togglingFields.has('enabled:' + b.id)"
                :label="b.enabled ? t('backends.disableBackend') : t('backends.enableBackend')"
                @update:model-value="toggleField(b, 'enabled')"
              />
              {{ t("admin.enable") }}
            </span>
            <span class="flex items-center gap-2">
              <UiSwitch
                :model-value="b.drain"
                :disabled="!b.enabled || togglingFields.has('drain:' + b.id)"
                :label="t('admin.draining')"
                @update:model-value="toggleField(b, 'drain')"
              />
              {{ t("admin.draining") }}
            </span>
          </div>
          <div v-if="b.version || b.checkedAt" class="flex flex-wrap items-start gap-x-4 gap-y-1">
            <span v-if="b.version" class="min-w-0 break-words">
              {{ t("backends.version") }} <span class="mono break-words">{{ b.version }}</span>
            </span>
            <span v-if="b.checkedAt" class="shrink-0">{{ t("backends.lastCheckedTime", { time: formatTime(b.checkedAt) }) }}</span>
          </div>
        </div>

        <div v-if="exchangeFor(b.id)" class="st-ex-summary">
          <div class="st-ex-summary-head">
            <span class="st-ex-summary-title">
              <ArrowLeftRight class="h-3 w-3" aria-hidden="true" />
              {{ exchangeTransportTitle(exchangeFor(b.id)!) }}
            </span>
            <span class="st-ex-summary-meta">
              <span v-if="exchangeFor(b.id)!.maxBytes != null" class="mono">
                {{ t("exchange.maxSizeInline", { size: formatBytes(exchangeFor(b.id)!.maxBytes!) }) }}
              </span>
              <span v-if="exchangeFor(b.id)!.hasCredential" class="st-ex-cred-tag">
                {{ t("exchange.credConfigured") }}
              </span>
            </span>
          </div>
          <div v-if="exchangeCapabilities(exchangeFor(b.id)!).length" class="st-ex-chips">
            <span
              v-for="chip in exchangeCapabilities(exchangeFor(b.id)!)"
              :key="chip.key"
              class="st-ex-chip"
              :class="chip.cls"
              :title="chip.title"
            >
              {{ chip.label }}
            </span>
          </div>
          <p v-else-if="exchangeFor(b.id)!.transport === 'legacy'" class="st-ex-hint">
            {{ t("exchange.thirdPartyHint") }}
          </p>
          <p v-else-if="!exchangeFor(b.id)!.reason" class="st-ex-hint">
            {{ t("exchange.uncheckedHint") }}
          </p>
          <p v-if="exchangeReasonText(exchangeFor(b.id)!)" class="st-ex-warn" role="status">
            {{ exchangeReasonText(exchangeFor(b.id)!) }}
          </p>
        </div>

        <p
          v-if="b.lastError"
          class="mt-3 max-h-24 overflow-y-auto rounded-field bg-danger-soft px-3 py-2 text-[11px] leading-relaxed whitespace-pre-wrap break-all text-danger"
          :title="b.lastError"
        >
          {{ t("backends.lastErrorDetails", { error: friendlyBackendError(b.lastError) }) }}
        </p>

        <div class="st-backend-card-actions mt-auto flex flex-wrap items-center gap-1.5 pt-4">
          <UiButton :disabled="probingId === b.id || probingAll" @click="probe(b)" variant="quiet" size="sm" class="h-8 px-2.5">
            <Play class="h-3 w-3" />
            {{ probingId === b.id ? t("admin.checking") : t("backends.testConnection") }}
          </UiButton>
          <UiButton size="sm" :aria-label="t('exchange.backendTitle', { name: b.name })" @click="exchangeId = b.id">
            <ArrowLeftRight class="h-3.5 w-3.5" />{{ t("exchange.diagnostics") }}
          </UiButton>
        </div>
      </div>
    </div>
    <div v-else class="st-card st-zone-card st-zone-card--amber"><EmptyState :icon="Server" :title="t('admin.noBackendsConfiguredYet')" /></div>

    <BackendExchangeDialog
      v-if="exchangeBackend"
      :key="exchangeBackend.id"
      :backend-id="exchangeBackend.id"
      :name="exchangeBackend.name"
      :https="exchangeBackend.url.startsWith('https://')"
      @close="exchangeId = null"
      @updated="loadExchangeBackends"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <!-- Add/Edit modal -->
    <UiDialog
      :open="modal.open"
      :title="modal.mode === 'create' ? t('admin.addBackend') : t('backends.editBackendName', { name: modal.name })"
      :description="modal.mode === 'create' && modal.addMode === 'converter' ? t('backends.linkConverterHint') : t('admin.takesEffectImmediatelyAfterSaving')"
      size="md"
      @update:open="(value) => !value && (modal.open = false)"
    >
      <form id="backend-modal-form" class="space-y-4" @submit.prevent="submitBackendForm">
        <el-alert
          v-if="modal.error"
          :title="modal.error"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert"
        />
        <div v-if="modal.mode === 'create'">
          <label class="st-label">{{ t("backends.addMethod") }}</label>
          <UiSegmented v-model="modal.addMode" :options="ADD_MODE_OPTIONS" :aria-label="t('backends.addMethod')" />
        </div>

        <template v-if="modal.mode === 'create' && modal.addMode === 'converter'">
          <div class="space-y-4">
            <div
              v-if="loadingConverters && converterInstances.length === 0"
              class="flex items-center gap-2 rounded-card border border-line bg-soft px-3 py-4 text-xs text-ink-3"
            >
              <el-icon class="is-loading"><RefreshCw class="h-3.5 w-3.5" /></el-icon>
              {{ t("backends.loadingDeployedConverters") }}
            </div>
            <div
              v-else-if="converterOptions.length === 0"
              class="rounded-card border border-line bg-soft p-4 text-center"
            >
              <p class="text-xs font-medium text-ink">{{ t("backends.noDeployedConverterYet") }}</p>
              <p class="st-hint !mt-1">
                {{ t("backends.managedDeploymentHint") }}
              </p>
              <UiButton class="mt-3" variant="quiet" size="sm" @click="goManageConverters">
                <Server class="h-3.5 w-3.5" />
                {{ t("backends.goManagedConvertersInstall") }}
              </UiButton>
            </div>
            <template v-else>
              <div>
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <label class="st-label st-label--required">{{ t("backends.selectDeployedConverter") }}</label>
                  <el-button
                    link
                    class="st-link-btn"
                    :aria-label="t('backends.refreshInstances')"
                    :disabled="loadingConverters"
                    @click="loadConverters"
                  >
                    <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': loadingConverters }" />
                    {{ t("admin.refresh") }}
                  </el-button>
                </div>
                <UiSelect
                  :model-value="modal.converterId !== null ? String(modal.converterId) : ''"
                  :options="converterOptions"
                  :placeholder="t('backends.selectConverterInstance')"
                  :aria-label="t('backends.selectDeployedConverter')"
                  :class="{ 'st-field-invalid': Boolean(modalErrors.converter) }"
                  :aria-invalid="Boolean(modalErrors.converter)"
                  @update:model-value="selectConverter"
                />
                <p v-if="modalErrors.converter" class="st-field-error" role="alert">{{ modalErrors.converter }}</p>
                <p v-else class="st-hint">{{ t("backends.reuseInstanceHint") }}</p>
                <p v-if="convertersError" class="st-hint text-warn">{{ convertersError }}</p>
              </div>

              <div v-if="selectedConverter" class="rounded-card border border-line bg-soft p-3">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="font-medium text-ink">{{ selectedConverter.name }}</span>
                  <el-tag class="st-pill">subconverter</el-tag>
                  <el-tag class="st-pill">{{ t("admin.dockerContainer") }}</el-tag>
                  <el-tag
                    class="st-pill"
                    :class="converterStatusMeta(selectedConverter.status).className"
                  >
                    {{ converterStatusMeta(selectedConverter.status).label }}
                  </el-tag>
                  <el-tag v-if="selectedConverterLinkedBackend" class="st-pill st-pill--accent">
                    {{ t("backends.managedBackendId", { id: selectedConverterLinkedBackend.id }) }}
                  </el-tag>
                  <el-tag v-else class="st-pill st-pill--warn">{{ t("backends.backendNotRegisteredYet") }}</el-tag>
                </div>
                <p class="mono mt-1.5 truncate text-[11px] text-ink-3" :title="selectedConverter.url">
                  {{ selectedConverter.url || t("backends.instanceUrlHint") }}
                </p>
              </div>

              <template v-if="selectedConverter">
                <template v-if="selectedConverterLinkedBackend">
                  <div class="rounded-field bg-ok-soft px-3 py-2 text-[11px] leading-relaxed text-ok">
                    {{ t("backends.converterUrlTokenAlreadySyncedManaged") }}
                  </div>
                  <div class="flex flex-wrap items-center gap-2">
                    <UiButton variant="quiet" size="sm" @click="goManageConverters">{{ t("backends.manageConverterInstances") }}</UiButton>
                    <span class="st-hint !mt-0">{{ t("backends.switchManualModeAddOtherExternal") }}</span>
                  </div>
                </template>
                <template v-else>
                  <div class="rounded-field bg-warn-soft px-3 py-2 text-[11px] leading-relaxed text-warn">
                    {{
                      selectedConverter.status === "running"
                        ? t("backends.managedSaveHint")
                        : t("backends.instanceNotRunningStartConvertersPage")
                    }}
                  </div>
                  <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                    <div>
                      <label class="st-label st-label--required">{{ t("backends.weight1100") }}</label>
                      <el-input-number
                        v-model="modal.bindWeight"
                        :aria-label="t('backends.weight1100')"
                        :min="1"
                        :max="100"
                        class="st-el-number mono"
                        :class="{ 'st-field-invalid': Boolean(modalErrors.bindWeight) }"
                        :aria-invalid="Boolean(modalErrors.bindWeight)"
                      />
                      <p v-if="modalErrors.bindWeight" class="st-field-error" role="alert">{{ modalErrors.bindWeight }}</p>
                      <p v-else class="st-hint">{{ t("backends.weightHint") }}</p>
                    </div>
                    <div>
                      <label class="st-label st-label--required">{{ t("backends.requestTimeoutMs") }}</label>
                      <el-input-number
                        v-model="modal.bindTimeoutMs"
                        :aria-label="t('backends.requestTimeoutMs')"
                        :min="0"
                        :max="120000"
                        class="st-el-number mono"
                        :class="{ 'st-field-invalid': Boolean(modalErrors.bindTimeoutMs) }"
                        :aria-invalid="Boolean(modalErrors.bindTimeoutMs)"
                      />
                      <p v-if="modalErrors.bindTimeoutMs" class="st-field-error" role="alert">{{ modalErrors.bindTimeoutMs }}</p>
                      <p v-else class="st-hint">{{ t("backends.globalTimeoutHint") }}</p>
                    </div>
                    <div class="sm:col-span-2">
                      <label class="st-label">{{ t("backends.tags") }}</label>
                      <el-input v-model="modal.bindTags"
                        :aria-label="t('backends.tags')" :placeholder="t('backends.tagsPlaceholder')" />
                      <p class="st-hint">{{ t("backends.managedTagsHint") }}</p>
                    </div>
                  </div>
                  <div class="flex flex-wrap items-center gap-6 border-t border-line pt-4">
                    <label class="flex items-center gap-2.5 text-xs text-ink-2">
                      <UiSwitch v-model="modal.bindEnabled" :label="t('backends.enableBackend')" />
                      {{ t("admin.enable") }}
                    </label>
                    <label class="flex items-center gap-2.5 text-xs text-ink-2">
                      <UiSwitch v-model="modal.bindDrain" :disabled="!modal.bindEnabled" :label="t('admin.draining')" />
                      {{ t("admin.draining") }}
                    </label>
                  </div>
                </template>
              </template>
            </template>
          </div>
        </template>

        <template v-else>
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div>
            <label class="st-label st-label--required">{{ t("backends.backendName") }}</label>
            <el-input
              v-model="modal.name"
              :aria-label="t('backends.backendName')"
              :placeholder="t('backends.namePlaceholder')"
              :disabled="modal.isManaged"
              :class="{ 'st-field-invalid': Boolean(modalErrors.name) }"
              :aria-invalid="Boolean(modalErrors.name)"
            />
            <p v-if="modalErrors.name" class="st-field-error" role="alert">{{ modalErrors.name }}</p>
          </div>
          <div>
            <label class="st-label st-label--required">{{ t("backends.weight1100") }}</label>
            <el-input-number
              v-model="modal.weight"
              :aria-label="t('backends.weight1100')"
              :min="1"
              :max="100"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(modalErrors.weight) }"
              :aria-invalid="Boolean(modalErrors.weight)"
            />
            <p v-if="modalErrors.weight" class="st-field-error" role="alert">{{ modalErrors.weight }}</p>
            <p v-else class="st-hint">{{ t("backends.higherValuesReceiveMoreRequests") }}</p>
          </div>
          <div class="sm:col-span-2">
            <label class="st-label" :class="{ 'st-label--required': !modal.isManaged }">{{ t("backends.backendUrl") }}</label>
            <el-input
              v-model="modal.url"
              :aria-label="t('backends.backendUrl')"
              :disabled="modal.isManaged"
              placeholder="http://127.0.0.1:25500"
              class="mono"
              :class="{ 'st-field-invalid': Boolean(modalErrors.url) && !modal.isManaged }"
              :aria-invalid="Boolean(modalErrors.url) && !modal.isManaged"
            />
            <p v-if="modalErrors.url && !modal.isManaged" class="st-field-error" role="alert">{{ modalErrors.url }}</p>
            <p v-if="modal.isManaged" class="st-hint">
              {{ t("backends.managedCredentialsHint") }}
            </p>
            <UiButton
              v-if="modal.isManaged"
              type="button"
              variant="quiet"
              size="sm"
              class="mt-2 h-7 px-2.5"
              @click="goManageConverters"
            >
              {{ t("backends.goManagedConvertersManageInstances") }}
            </UiButton>
          </div>
          <div class="sm:col-span-2">
            <label class="st-label">{{ t("admin.internalUrlOptionalPreferred") }}</label>
            <el-input
              v-model="modal.internalUrl"
              :aria-label="t('admin.internalUrlOptionalPreferred')"
              :disabled="modal.isManaged"
              placeholder="http://subconverter:25500"
              class="mono"
            />
            <p class="st-hint">
              {{
                modal.isManaged
                  ? t("backends.managedUrlHint")
                  : t("backends.usesDirectInternalConnectionFirstLan")
              }}
            </p>
          </div>
          <div class="sm:col-span-2">
            <div class="st-label st-label--help">
              <label for="backend-access-token">{{ t("backends.accessToken") }}</label>
              <UiHelpTip :title="t('backends.accessToken')" :text="t('backends.accessTokenHelp')" />
            </div>
            <el-input
              id="backend-access-token"
              v-model="modal.token"
              type="password"
              show-password
              autocomplete="new-password"
              :disabled="modal.clearToken || modal.isManaged"
              :placeholder="
                modal.mode === 'edit' && modal.hasToken && !modal.clearToken
                  ? t('backends.leaveBlankKeepExistingTokenUnchanged')
                  : t('backends.enterBackendAccessTokenLeaveBlank')
              "
              class="mono"
            />
            <div v-if="modal.mode === 'edit' && modal.hasToken && !modal.isManaged" class="mt-2 flex items-center justify-between gap-2">
              <p class="st-hint !mt-0">{{ t("backends.tokensStoredOnlyServerNeverDisplayed") }}</p>
              <UiButton @click="modal.clearToken = !modal.clearToken" variant="ghost" size="sm" class="h-7 px-2 text-[0.72rem]">
                {{ modal.clearToken ? t("backends.cancelClear") : t("backends.clearSavedToken") }}
              </UiButton>
            </div>
          </div>
          <div>
            <label class="st-label st-label--required">{{ t("backends.requestTimeoutMs") }}</label>
            <el-input-number
              v-model="modal.timeoutMs"
              :aria-label="t('backends.requestTimeoutMs')"
              :min="0"
              :max="120000"
              class="st-el-number mono"
              :class="{ 'st-field-invalid': Boolean(modalErrors.timeoutMs) }"
              :aria-invalid="Boolean(modalErrors.timeoutMs)"
            />
            <p v-if="modalErrors.timeoutMs" class="st-field-error" role="alert">{{ modalErrors.timeoutMs }}</p>
            <p v-else class="st-hint">{{ t("backends.globalTimeoutHint") }}</p>
          </div>
          <div>
            <label class="st-label">{{ t("backends.tags") }}</label>
            <el-input v-model="modal.tags"
              :aria-label="t('backends.tags')" :placeholder="t('backends.tagsPlaceholder')" />
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-6 border-t border-line pt-4">
          <label class="flex items-center gap-2.5 text-xs text-ink-2">
            <UiSwitch v-model="modal.enabled" :label="t('backends.enableBackend')" />
            {{ t("admin.enable") }}
          </label>
          <label class="flex items-center gap-2.5 text-xs text-ink-2">
            <UiSwitch v-model="modal.drain" :disabled="!modal.enabled" :label="t('admin.draining')" />
            {{ t("admin.draining") }}
          </label>
        </div>
        </template>

      </form>
      <template #footer>
        <UiButton
          variant="quiet"
          size="sm"
          :disabled="modal.submitting || modal.binding"
          @click="modal.open = false"
        >
          {{ t("common.cancel") }}
        </UiButton>
        <template v-if="modal.mode === 'create' && modal.addMode === 'converter'">
          <UiButton
            v-if="selectedConverterLinkedBackend"
            variant="primary"
            size="sm"
            @click="editLinkedConverterBackend"
          >
            <Pencil class="h-3.5 w-3.5" />
            {{ t("backends.editManagedBackend") }}
          </UiButton>
          <UiButton
            v-else-if="converterOptions.length > 0"
            type="submit"
            form="backend-modal-form"
            variant="primary"
            size="sm"
            :loading="modal.binding"
            :disabled="!selectedConverter || selectedConverter.status !== 'running'"
          >
            <Plus v-if="!modal.binding" class="h-3.5 w-3.5" />
            {{ modal.binding ? t("backends.linking") : t("backends.linkBackend") }}
          </UiButton>
        </template>
        <UiButton
          v-else
          type="submit"
          form="backend-modal-form"
          variant="primary"
          size="sm"
          :loading="modal.submitting"
        >
          <Save v-if="!modal.submitting" class="h-3.5 w-3.5" />
          {{ modal.submitting ? t("admin.saving") : modal.mode === "create" ? t("admin.addBackend") : t("admin.saveChanges") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="t('admin.deleteBackend')"
      :message="pendingDelete ? t('backends.deleteBackendNameUrlRemovedBackend', { name: pendingDelete.name, url: pendingDelete.url }) : ''"
      :confirm-label="t('admin.deleteBackend')"
      :loading="deleting"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />
  </div>
</template>

<style scoped>
.st-backends-top .st-stat-value--compact {
  font-size: clamp(14px, 1.6vw, 19px);
  overflow-wrap: anywhere;
  white-space: normal;
}
.st-ex-badge {
  display: inline-flex;
  align-items: center;
  height: 22px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
}
.st-ex-badge--native,
.st-ex-badge--private {
  border-color: color-mix(in srgb, var(--st-teal) 36%, transparent);
  background: color-mix(in srgb, var(--st-teal) 12%, var(--st-bg));
  color: var(--st-teal);
}
.st-ex-badge--warn {
  border-color: color-mix(in srgb, var(--st-warn) 38%, transparent);
  background: color-mix(in srgb, var(--st-warn) 12%, var(--st-bg));
  color: var(--st-warn);
}
.st-ex-badge--third-party,
.st-ex-badge--muted {
  color: var(--st-ink-3);
}
.st-ex-summary {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-top: 10px;
  padding: 9px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
}
.st-ex-summary-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 4px 8px;
}
.st-ex-summary-title {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--st-ink);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.35;
}
.st-ex-summary-title svg {
  color: var(--st-teal);
}
.st-ex-summary-meta {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  color: var(--st-ink-3);
  font-size: 10.5px;
  line-height: 1.35;
}
.st-ex-cred-tag {
  padding: 1px 6px;
  border: 1px solid color-mix(in srgb, var(--st-brand) 30%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-brand) 10%, var(--st-bg));
  color: var(--st-brand-text);
  font-weight: 550;
}
.st-ex-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}
.st-ex-chip {
  padding: 1.5px 6px;
  border: 1px solid var(--st-line);
  border-radius: 5px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 10.5px;
  font-weight: 500;
  line-height: 1.45;
  max-width: 100%;
  overflow-wrap: anywhere;
}
.st-ex-chip--ok {
  border-color: color-mix(in srgb, var(--st-ok) 32%, transparent);
  background: color-mix(in srgb, var(--st-ok) 9%, var(--st-bg));
  color: var(--st-ok);
}
.st-ex-chip--accent {
  border-color: color-mix(in srgb, var(--st-teal) 32%, transparent);
  background: color-mix(in srgb, var(--st-teal) 9%, var(--st-bg));
  color: var(--st-teal);
}
.st-ex-chip--warn {
  border-color: color-mix(in srgb, var(--st-warn) 36%, transparent);
  background: color-mix(in srgb, var(--st-warn) 10%, var(--st-bg));
  color: var(--st-warn);
}
.st-ex-hint {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.45;
}
.st-ex-warn {
  margin: 0;
  padding: 4px 7px;
  border-radius: 6px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 34%, transparent);
  background: color-mix(in srgb, var(--st-warn) 10%, var(--st-bg));
  color: var(--st-warn);
  font-size: 11px;
  line-height: 1.4;
}
</style>
