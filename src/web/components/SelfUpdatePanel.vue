<script setup lang="ts">
import { locale, t } from "@shared/i18n";
import type { ReleaseNoteItem, SelfUpdateCapability, SelfUpdateStatus } from "@shared/types";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ChevronDown,
  Loader2,
  RefreshCw,
  RotateCcw,
  Server,
  ShieldAlert,
  Sparkles,
  Terminal,
} from "lucide-vue-next";
import { computed, onUnmounted, ref, watch } from "vue";
import { ApiError, api } from "../api";
import { formatVersionLabel } from "../project";
import {
  buildUpdateSummary,
  DEFAULT_REPO_URL,
  type ReleaseGroupKey,
} from "../utils/releaseNotes";
import DockerSocketGuide from "./DockerSocketGuide.vue";
import ReleaseInlineTokens from "./ReleaseInlineTokens.vue";
import CodeViewer from "./ui/CodeViewer.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import UiButton from "./ui/UiButton.vue";

const TERMINAL_PHASES = new Set(["idle", "committed", "rolled_back", "failed", "corrupted"]);
const BASE_POLL_MS = 1500;
const MAX_POLL_MS = 5000;

const props = withDefaults(
  defineProps<{
    open: boolean;
    currentVersion?: string | null;
    latestVersion?: string | null;
    updateAvailable?: boolean;
    pendingNotes?: readonly ReleaseNoteItem[] | null;
    pendingTotal?: number;
    hasBreakingChanges?: boolean;
    repoUrl?: string;
  }>(),
  {
    currentVersion: null,
    latestVersion: null,
    updateAvailable: false,
    pendingNotes: null,
    pendingTotal: 0,
    hasBreakingChanges: false,
    repoUrl: DEFAULT_REPO_URL,
  },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  updated: [];
  refresh: [];
  openChangelog: [];
}>();

const loading = ref(false);
const error = ref("");
const startError = ref("");
const authExpired = ref(false);
const starting = ref(false);
const reconnecting = ref(false);
const capability = ref<SelfUpdateCapability | null>(null);
const status = ref<SelfUpdateStatus | null>(null);
const copiedKey = ref<"compose" | "dockerRun" | "">("");

const expanded = ref(false);
const detailsExpanded = ref(false);

const confirmOpen = ref(false);
const confirmStep = ref<1 | 2>(1);
const confirmNotesLoading = ref(false);
const confirmNotesExpanded = ref(false);
const fetchedPendingNotes = ref<ReleaseNoteItem[] | null>(null);
const fetchedPendingTotal = ref(0);

const nowTick = ref(Date.now());
let pollTimer: number | null = null;
let elapsedTimer: number | null = null;
let pollFailures = 0;
let pollingActive = false;
let lastTerminalNotifiedKey = "";
let conflictGracePolls = 0;
let preConflictTerminalKey = "";

// 本页跟踪的更新轮次（内存态，刷新即复位）：
// 进行中的更新自动接管，终态只有在“本页跟踪的那一轮”才展示，刷新后不再回放。
const trackedRunKey = ref<string | null>(null);

const runKey = computed(() => {
  const st = status.value;
  if (!st) return null;
  if (st.runId) return st.runId;
  return st.startedAt ? String(st.startedAt) : null;
});

const isActivePhase = computed(() => {
  const phase = status.value?.phase;
  return Boolean(phase && !TERMINAL_PHASES.has(phase));
});

const isBusy = computed(() => starting.value || isActivePhase.value || reconnecting.value);

const showProgress = computed(() => {
  if (starting.value || reconnecting.value) return true;
  const st = status.value;
  if (!st || !st.phase || st.phase === "idle") return false;
  if (!TERMINAL_PHASES.has(st.phase)) return true;
  return trackedRunKey.value !== null && trackedRunKey.value === runKey.value;
});

// 更新进行中（非终态）自动展开且不可折叠，回到终态后恢复可折叠
const isLockedExpanded = computed(() => isBusy.value);
const effectiveExpanded = computed(() => isLockedExpanded.value || expanded.value);

const canStartUpdate = computed(
  () =>
    Boolean(capability.value?.available) &&
    Boolean(props.updateAvailable) &&
    !isBusy.value &&
    !authExpired.value,
);

const statusPill = computed(() => {
  if (authExpired.value) {
    return { label: t("updates.signAgain"), className: "st-pill--warn", dot: true };
  }
  if (reconnecting.value) {
    return { label: t("updates.reconnecting"), className: "st-pill--accent", dot: true };
  }
  if (starting.value || isActivePhase.value) {
    return { label: t("admin.updating"), className: "st-pill--accent", dot: true };
  }
  // 终态徽章属于「上一轮历史」：刷新后未跟踪该轮次时不展示
  if (
    !showProgress.value &&
    status.value?.phase &&
    TERMINAL_PHASES.has(status.value.phase)
  ) {
    return { label: t("updates.idle"), className: "", dot: false };
  }
  if (status.value?.phase === "committed") {
    return { label: t("updates.updated"), className: "st-pill--ok", dot: true };
  }
  if (status.value?.phase === "rolled_back") {
    return { label: t("updates.rolledBack"), className: "st-pill--warn", dot: true };
  }
  if (status.value?.phase === "failed") {
    return { label: t("updates.updateFailed"), className: "st-pill--err", dot: true };
  }
  if (status.value?.phase === "corrupted") {
    return { label: t("updates.updateStateCorrupted"), className: "st-pill--err", dot: true };
  }
  if (loading.value && !capability.value) {
    return { label: t("admin.checking"), className: "", dot: false };
  }
  if (error.value) {
    return { label: t("updates.checkFailed"), className: "st-pill--warn", dot: true };
  }
  if (!capability.value) {
    return { label: t("updates.notChecked"), className: "", dot: false };
  }
  if (capability.value.available) {
    return { label: t("updates.readyUpdate"), className: "st-pill--ok", dot: true };
  }
  if (!capability.value.inContainer && capability.value.mode === "host") {
    return { label: t("updates.nonContainer"), className: "", dot: false };
  }
  if (!capability.value.dockerConnected) {
    return { label: t("updates.manualUpdate"), className: "st-pill--warn", dot: true };
  }
  return { label: t("updates.unavailable"), className: "st-pill--warn", dot: true };
});

const modeLabel = computed(() => {
  const mode = capability.value?.mode;
  if (mode === "standalone") return t("updates.standaloneContainer");
  if (mode === "compose") {
    return capability.value?.composeProject
      ? `Compose (${capability.value.composeProject})`
      : "Docker Compose";
  }
  if (mode === "swarm") return "Docker Swarm";
  if (mode === "k8s") return "Kubernetes";
  if (mode === "container" || capability.value?.inContainer) return t("updates.containerIdUnknown");
  return t("updates.nonContainer");
});

const phaseLabelMap = computed<Record<string, string>>(() => ({
  idle: t("updates.idle"),
  preparing: t("updates.preparingUpdate"),
  inspecting: t("updates.inspectingContainer"),
  backing_up: t("updates.backingUpDatabase"),
  pulling: t("updates.pullingImage"),
  stopping: t("updates.stoppingOldContainer"),
  renaming: t("updates.backingUpOldContainer"),
  creating: t("updates.creatingNewContainer"),
  starting: t("updates.startingNewContainer"),
  health_checking: t("updates.runningHealthCheck"),
  committed: t("updates.updateSucceeded"),
  rolling_back: t("updates.rollingBackPreviousVersion"),
  rolled_back: t("updates.rolledBackPreviousVersion"),
  failed: t("updates.updateFailed"),
  corrupted: t("updates.updateStateCorrupted"),
}));

const currentPhaseText = computed(() => {
  if (reconnecting.value) {
    return t("updates.restartingContainerWaitingServiceRecover");
  }
  if (starting.value && !isActivePhase.value) {
    return t("updates.startingUpdate");
  }
  const phase = status.value?.phase;
  if (!phase) return t("updates.startingUpdate");
  return phaseLabelMap.value[phase] ?? phase;
});

const elapsedSeconds = computed(() => {
  const started = status.value?.startedAt;
  if (!started) return 0;
  const end =
    isActivePhase.value || reconnecting.value
      ? nowTick.value
      : (status.value?.updatedAt ?? nowTick.value);
  return Math.max(0, Math.floor((end - started) / 1000));
});

const showElapsed = computed(() =>
  Boolean(status.value?.startedAt && (!starting.value || isActivePhase.value)),
);

const versionTransitionText = computed(() => {
  const rawCurrent = props.currentVersion || capability.value?.currentVersion || "";
  const rawTarget = props.latestVersion || capability.value?.targetVersion || "";
  const current = rawCurrent ? formatVersionLabel(rawCurrent) : "";
  const target = rawTarget ? formatVersionLabel(rawTarget) : "";
  if (current && target && current !== target) return `${current} → ${target}`;
  if (current) return current;
  if (target) return target;
  return "";
});

const cardTone = computed<"actionable" | "busy" | "ok" | "err" | "warn" | "idle">(() => {
  if (isBusy.value) return "busy";
  if (capability.value?.available && props.updateAvailable) return "actionable";
  if (showProgress.value && status.value?.phase === "committed") return "ok";
  if (showProgress.value && (status.value?.phase === "failed" || status.value?.phase === "corrupted")) {
    return "err";
  }
  if (showProgress.value && status.value?.phase === "rolled_back") return "warn";
  if (error.value) return "warn";
  if (capability.value?.available) return "ok";
  if (capability.value && !capability.value.dockerConnected && capability.value.inContainer) return "warn";
  return "idle";
});

const summaryIconTone = computed<"busy" | "actionable" | "ok" | "err" | "warn" | "idle">(() => cardTone.value);

const summaryReason = computed(() => {
  if (isBusy.value) {
    return showElapsed.value
      ? `${currentPhaseText.value} · ${t("updates.elapsedSec", { sec: elapsedSeconds.value })}`
      : currentPhaseText.value;
  }
  if (showProgress.value && status.value?.phase && TERMINAL_PHASES.has(status.value.phase)) {
    return currentPhaseText.value;
  }
  if (loading.value && !capability.value) {
    return t("updates.checkingDockerContainerEnvironment");
  }
  if (capability.value?.reason) {
    return capability.value.reason;
  }
  return t("updates.containerInfoNotYetDetected");
});

const terminalStatusError = computed(() => {
  const st = status.value;
  if (!st || !st.error) return "";
  if (st.phase === "rolled_back" || st.phase === "failed" || st.phase === "corrupted") return st.error;
  return "";
});

const showManualCommands = computed(() => {
  if (!capability.value) return false;
  if (!capability.value.available) return true;
  if (startError.value) return true;
  const phase = status.value?.phase;
  return phase === "rolled_back" || phase === "failed" || phase === "corrupted";
});

const hasSecondaryDetails = computed(() => {
  if (!capability.value) return false;
  return Boolean(
    showManualCommands.value ||
      !capability.value.dockerConnected ||
      capability.value.dockerEndpoint ||
      capability.value.dockerFallbackNote ||
      capability.value.hostnameNote,
  );
});

const effectivePendingNotes = computed<readonly ReleaseNoteItem[]>(() => {
  if (props.pendingNotes && props.pendingNotes.length > 0) return props.pendingNotes;
  return fetchedPendingNotes.value ?? [];
});

const effectivePendingTotal = computed(() => {
  if (props.pendingNotes && props.pendingNotes.length > 0) {
    return props.pendingTotal || props.pendingNotes.length;
  }
  return fetchedPendingTotal.value || effectivePendingNotes.value.length;
});

const updateSummary = computed(() => {
  if (effectivePendingNotes.value.length === 0) return null;
  return buildUpdateSummary(
    effectivePendingNotes.value,
    effectivePendingTotal.value,
    props.repoUrl,
    5,
  );
});

function summaryGroupLabel(key: Exclude<ReleaseGroupKey, "breaking">): string {
  switch (key) {
    case "feature":
      return t("shell.notesGroupFeature");
    case "perf":
      return t("shell.notesGroupPerf");
    case "fix":
      return t("shell.notesGroupFix");
    case "improvement":
      return t("shell.notesGroupImprovement");
    default:
      return t("shell.notesGroupOther");
  }
}

const showConfirmNotes = computed(
  () =>
    confirmStep.value === 1 &&
    (confirmNotesLoading.value || Boolean(updateSummary.value && updateSummary.value.totalItems > 0)),
);

const confirmBreakingItems = computed(() => updateSummary.value?.breakingItems ?? []);
const confirmOtherItems = computed(() => updateSummary.value?.otherItems ?? []);
const confirmGroupCounts = computed(() => updateSummary.value?.groupCounts ?? []);
const confirmVisibleOtherItems = computed(() => {
  if (confirmNotesExpanded.value) return confirmOtherItems.value;
  return confirmBreakingItems.value.length > 0 ? [] : confirmOtherItems.value.slice(0, 3);
});
const hasExpandableOtherItems = computed(
  () => confirmOtherItems.value.length > (confirmBreakingItems.value.length > 0 ? 0 : 3),
);

const confirmDialogSize = computed<"sm" | "md">(() =>
  showConfirmNotes.value ? "md" : "sm",
);

const confirmTitle = computed(() => {
  if (confirmStep.value === 2) {
    return t("updates.confirmComposeImageTagSync");
  }
  return t("updates.confirmSubgateContainerUpdate");
});

const confirmMessage = computed(() => {
  const targetVer = props.latestVersion ? ` (${props.latestVersion})` : "";
  const targetImg = capability.value?.targetImage || "ghcr.io/geekmus/subgate:latest";
  if (confirmStep.value === 2) {
    const project = capability.value?.composeProject || "compose";
    return t(
      "updates.composeDetected",
      { project, image: targetImg },
    );
  }
  const base = t(
    "updates.updatingImage",
    { image: targetImg, version: targetVer },
  );
  if (capability.value?.mode === "compose") {
    return `${base} ${t("updates.composeModeRequiresSecondConfirmationNext")}`;
  }
  return base;
});

const confirmButtonLabel = computed(() => {
  if (capability.value?.mode === "compose" && confirmStep.value === 1) {
    return t("updates.nextConfirmation");
  }
  return t("updates.startUpdate");
});

function toggleExpanded() {
  if (isLockedExpanded.value) return;
  expanded.value = !expanded.value;
}

function toggleDetailsExpanded() {
  detailsExpanded.value = !detailsExpanded.value;
}

function stopPolling() {
  pollingActive = false;
  reconnecting.value = false;
  conflictGracePolls = 0;
  if (pollTimer !== null) {
    window.clearTimeout(pollTimer);
    pollTimer = null;
  }
  if (elapsedTimer !== null) {
    window.clearInterval(elapsedTimer);
    elapsedTimer = null;
  }
}

function startElapsedTicker() {
  if (elapsedTimer !== null) return;
  nowTick.value = Date.now();
  elapsedTimer = window.setInterval(() => {
    nowTick.value = Date.now();
  }, 1000);
}

function scheduleNextPoll(delayMs: number) {
  if (!pollingActive || !props.open) return;
  if (pollTimer !== null) window.clearTimeout(pollTimer);
  pollTimer = window.setTimeout(() => {
    void pollOnce();
  }, delayMs);
}

function handleTerminalTransition(st: SelfUpdateStatus) {
  const key = `${st.phase}:${st.startedAt ?? 0}:${st.updatedAt ?? 0}`;
  if (lastTerminalNotifiedKey === key) return;
  lastTerminalNotifiedKey = key;

  if (st.phase === "committed") {
    const rawTarget = props.latestVersion || capability.value?.targetVersion || "";
    const targetVer = rawTarget ? formatVersionLabel(rawTarget) : "";
    const toastMsg = targetVer
      ? t("updates.updatedVersionRefreshingVersionInfo", { version: targetVer })
      : t("updates.updateComplete");
    emit("notify", toastMsg, "ok");
    expanded.value = false;
    emit("updated");
    void probe(false);
  } else if (st.phase === "rolled_back") {
    emit("notify", t("updates.updateRolledBack"), "err");
  } else if (st.phase === "failed") {
    emit("notify", t("updates.containerUpdateDidNotCompleteInspect"), "err");
  }
}

function terminalStatusKey(st: SelfUpdateStatus | null): string {
  if (!st || !TERMINAL_PHASES.has(st.phase)) return "";
  return `${st.phase}:${st.startedAt ?? 0}:${st.updatedAt ?? 0}`;
}

async function pollOnce() {
  if (!pollingActive || !props.open) return;
  try {
    const st = await api.selfUpdateStatus();
    if (!pollingActive || !props.open) return;
    pollFailures = 0;
    reconnecting.value = false;
    status.value = st;
    // 进行中的更新自动接管；本页发起的更新在拿到 startedAt 后锁定到该轮次
    if (runKey.value && (!TERMINAL_PHASES.has(st.phase ?? "") || starting.value)) {
      trackedRunKey.value = runKey.value;
    }
    nowTick.value = Date.now();

    if (TERMINAL_PHASES.has(st.phase)) {
      const currentKey = terminalStatusKey(st);
      if (
        conflictGracePolls > 0 &&
        (st.phase === "idle" || (preConflictTerminalKey !== "" && currentKey === preConflictTerminalKey))
      ) {
        conflictGracePolls -= 1;
        startElapsedTicker();
        scheduleNextPoll(BASE_POLL_MS);
        return;
      }
      stopPolling();
      handleTerminalTransition(st);
    } else {
      conflictGracePolls = 0;
      startElapsedTicker();
      scheduleNextPoll(BASE_POLL_MS);
    }
  } catch (err) {
    if (!pollingActive || !props.open) return;
    if (err instanceof ApiError && err.status === 401) {
      stopPolling();
      authExpired.value = true;
      emit("notify", t("updates.sessionExpiredSignAgainCheckUpdate"), "err");
      return;
    }

    const isTransientDisconnect =
      !(err instanceof ApiError) ||
      err.status === 502 ||
      err.status === 503 ||
      err.status === 504;

    if (isTransientDisconnect) {
      reconnecting.value = true;
      startElapsedTicker();
      pollFailures += 1;
      const backoff = Math.min(
        MAX_POLL_MS,
        Math.round(BASE_POLL_MS * Math.pow(1.5, Math.min(pollFailures - 1, 6))),
      );
      scheduleNextPoll(backoff);
      return;
    }

    stopPolling();
    startError.value = err instanceof Error ? err.message : String(err);
  }
}

function beginPolling() {
  if (pollingActive) return;
  pollingActive = true;
  pollFailures = 0;
  startElapsedTicker();
  scheduleNextPoll(BASE_POLL_MS);
}

async function probe(showLoading = true) {
  if (showLoading) loading.value = true;
  error.value = "";
  try {
    const [capRes, statusRes] = await Promise.all([
      api.selfUpdateCapability(props.latestVersion ?? undefined),
      api.selfUpdateStatus(),
    ]);
    capability.value = capRes;
    status.value = statusRes;
    authExpired.value = false;
    reconnecting.value = false;
    if (statusRes.phase && !TERMINAL_PHASES.has(statusRes.phase)) {
      // 首次进入发现更新正在进行：立即锁定轮次，避免下次轮询前到达终态而丢失结果
      if (runKey.value) trackedRunKey.value = runKey.value;
      beginPolling();
    }
  } catch (err) {
    if (err instanceof ApiError && err.status === 401) {
      authExpired.value = true;
      stopPolling();
      return;
    }
    error.value = err instanceof Error ? err.message : String(err);
  } finally {
    if (showLoading) loading.value = false;
  }
}

async function loadConfirmNotesFallback() {
  if (props.pendingNotes && props.pendingNotes.length > 0) return;
  if (fetchedPendingNotes.value !== null || confirmNotesLoading.value) return;
  confirmNotesLoading.value = true;
  try {
    const res = await api.getVersionNotes({
      mode: "pending",
      limit: 20,
      lang: locale.value,
    });
    fetchedPendingNotes.value = res.releases ?? [];
    fetchedPendingTotal.value = res.total ?? res.releases?.length ?? 0;
  } catch {
    fetchedPendingNotes.value = [];
    fetchedPendingTotal.value = 0;
  } finally {
    confirmNotesLoading.value = false;
  }
}

function openConfirm() {
  if (!canStartUpdate.value) return;
  startError.value = "";
  confirmStep.value = 1;
  confirmNotesExpanded.value = false;
  confirmOpen.value = true;
  void loadConfirmNotesFallback();
}

async function handleConfirmUpdate() {
  if (capability.value?.mode === "compose" && confirmStep.value === 1) {
    confirmStep.value = 2;
    return;
  }
  confirmOpen.value = false;
  if (starting.value || isActivePhase.value) return;

  const prevTerminalKey = terminalStatusKey(status.value);
  starting.value = true;
  expanded.value = true;
  startError.value = "";
  authExpired.value = false;
  lastTerminalNotifiedKey = "";
  conflictGracePolls = 0;
  preConflictTerminalKey = "";
  try {
    const started = await api.startSelfUpdate();
    status.value = started;
    if (runKey.value) trackedRunKey.value = runKey.value;
    emit("notify", t("updates.containerSelfUpdateStartedWaitingNew"), "ok");
    beginPolling();
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.status === 401) {
        stopPolling();
        authExpired.value = true;
        emit("notify", t("updates.sessionExpiredSignAgain"), "err");
        return;
      }
      if (err.status === 409) {
        // Restore prior terminal key and grant a brief grace window while the concurrent /start
        // request finishes pulling the image and writes the new non-terminal state file.
        lastTerminalNotifiedKey = prevTerminalKey;
        preConflictTerminalKey = prevTerminalKey;
        conflictGracePolls = 12;
        emit("notify", t("updates.selfUpdateAlreadyProgressAttachedLive"), "ok");
        beginPolling();
        return;
      }
      if (err.status === 403) {
        startError.value = t(
          "updates.dockerProxyPermissionDeniedHttp403",
        );
        return;
      }
      startError.value = err.message;
      return;
    }
    startError.value = err instanceof Error ? err.message : String(err);
  } finally {
    starting.value = false;
  }
}

async function copyCommand(key: "compose" | "dockerRun", text: string) {
  if (!text) return;
  try {
    await navigator.clipboard.writeText(text);
    copiedKey.value = key;
    emit("notify", t("updates.updateCommandCopied"), "ok");
    window.setTimeout(() => {
      if (copiedKey.value === key) copiedKey.value = "";
    }, 1800);
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

watch(
  () => [props.open, props.latestVersion] as const,
  ([isOpen], prev) => {
    const prevOpen = prev?.[0] ?? false;
    const prevLatest = prev?.[1];
    if (!isOpen) {
      stopPolling();
      confirmOpen.value = false;
      expanded.value = false;
      detailsExpanded.value = false;
      fetchedPendingNotes.value = null;
      fetchedPendingTotal.value = 0;
      return;
    }
    if (!prevOpen || prevLatest !== props.latestVersion) {
      fetchedPendingNotes.value = null;
      fetchedPendingTotal.value = 0;
      void probe();
    }
  },
  { immediate: true },
);

watch(
  () => locale.value,
  () => {
    fetchedPendingNotes.value = null;
    fetchedPendingTotal.value = 0;
    if (confirmOpen.value) void loadConfirmNotesFallback();
  },
);

onUnmounted(() => {
  stopPolling();
});
</script>

<template>
  <section
    class="st-self-update-card"
    :class="[`is-${cardTone}`, { 'is-busy': isBusy }]"
    :aria-label="t('updates.containerSelfUpdate')"
  >
    <!-- 紧凑摘要行：始终可见，点击平滑展开/收起（更新中自动锁定展开） -->
    <button
      type="button"
      class="st-self-update-summary"
      :class="{ 'is-locked': isLockedExpanded }"
      :aria-expanded="effectiveExpanded"
      :aria-disabled="isLockedExpanded ? 'true' : undefined"
      aria-controls="st-self-update-body"
      @click="toggleExpanded"
    >
      <span class="st-su-icon-tile" :class="`is-${summaryIconTone}`" aria-hidden="true">
        <Loader2 v-if="summaryIconTone === 'busy'" class="h-4 w-4 animate-spin" />
        <Sparkles v-else-if="summaryIconTone === 'actionable'" class="h-4 w-4" />
        <CheckCircle2 v-else-if="summaryIconTone === 'ok'" class="h-4 w-4" />
        <ShieldAlert v-else-if="summaryIconTone === 'err' || summaryIconTone === 'warn'" class="h-4 w-4" />
        <Server v-else class="h-4 w-4" />
      </span>
      <div class="st-self-update-summary-main">
        <div class="st-self-update-summary-top">
          <span class="st-self-update-title">{{ t("updates.containerSelfUpdate") }}</span>
          <el-tag
            class="st-pill shrink-0"
            :class="[statusPill.className, { 'st-pill--dot': statusPill.dot }]"
          >
            {{ statusPill.label }}
          </el-tag>
        </div>
        <span class="st-self-update-summary-reason" :title="summaryReason">
          {{ summaryReason }}
        </span>
      </div>
      <span
        v-if="!isLockedExpanded"
        class="st-su-toggle-pill"
        :class="{ 'is-open': effectiveExpanded }"
        :aria-label="effectiveExpanded ? t('common.collapse') : t('common.expand')"
      >
        <span class="st-self-update-chevron-label">
          {{ effectiveExpanded ? t("common.collapse") : t("common.expand") }}
        </span>
        <ChevronDown
          class="st-self-update-chevron h-3.5 w-3.5 shrink-0"
          :class="{ 'is-open': effectiveExpanded }"
        />
      </span>
      <Loader2 v-else class="h-4 w-4 shrink-0 animate-spin st-self-update-lock-icon" />
    </button>

    <!-- 错误/告警提示保留在摘要区外显，不可被折叠隐藏 -->
    <div v-if="authExpired" class="st-self-update-alert st-self-update-warn" role="status">
      <ShieldAlert class="h-4 w-4 shrink-0" />
      <span>{{ t("updates.sessionExpiredPollingStoppedSignAgain") }}</span>
    </div>

    <div v-else-if="error" class="st-self-update-alert st-self-update-error" role="alert">
      <ShieldAlert class="h-4 w-4 shrink-0" />
      <span>{{ t("updates.failedCheckSelfUpdateCapabilityError", { error }) }}</span>
    </div>

    <div
      v-if="startError && !reconnecting"
      class="st-self-update-alert st-self-update-error"
      role="alert"
    >
      <ShieldAlert class="h-4 w-4 shrink-0" />
      <span class="break-words">{{ startError }}</span>
    </div>

    <div
      v-if="terminalStatusError && !effectiveExpanded"
      class="st-self-update-alert st-self-update-error"
      role="alert"
    >
      <ShieldAlert class="h-4 w-4 shrink-0" />
      <span class="break-words">{{ terminalStatusError }}</span>
    </div>

    <!-- 平滑折叠展开区（复用全局 .st-reveal：0.34s ease-out 高度+透明度过渡） -->
    <div
      id="st-self-update-body"
      class="st-reveal"
      :class="{ 'is-open': effectiveExpanded }"
      :inert="!effectiveExpanded"
    >
      <div class="st-reveal__inner">
        <div class="st-reveal__content st-self-update-body">
          <div v-if="loading && !capability" class="st-self-update-loading">
            {{ t("updates.checkingDockerContainerEnvironment") }}
          </div>

          <template v-else-if="capability">
            <!-- 第一层：单一 loading + 一行当前阶段提示（终态清晰展示结果与原因） -->
            <div
              v-if="showProgress"
              class="st-self-update-progress"
              role="status"
              aria-live="polite"
              :class="{
                'st-self-update-progress--ok': !isBusy && status?.phase === 'committed',
                'st-self-update-progress--warn':
                  (!isBusy && status?.phase === 'rolled_back') || status?.phase === 'rolling_back',
                'st-self-update-progress--err':
                  !isBusy && (status?.phase === 'failed' || status?.phase === 'corrupted'),
              }"
            >
              <div class="st-self-update-progress-head">
                <span class="st-self-update-progress-phase">
                  <Loader2 v-if="isBusy" class="h-4 w-4 animate-spin shrink-0 st-self-update-spinner" />
                  <CheckCircle2 v-else-if="status?.phase === 'committed'" class="h-4 w-4 shrink-0" />
                  <RotateCcw v-else-if="status?.phase === 'rolled_back'" class="h-4 w-4 shrink-0" />
                  <ShieldAlert v-else class="h-4 w-4 shrink-0" />
                  <span>{{ currentPhaseText }}</span>
                </span>
                <span v-if="showElapsed" class="st-self-update-elapsed mono">
                  {{ t("updates.elapsedSec", { sec: elapsedSeconds }) }}
                </span>
              </div>

              <p v-if="!isBusy && terminalStatusError" class="st-self-update-progress-err">
                {{ terminalStatusError }}
              </p>

              <p
                v-if="!isBusy && status?.phase === 'committed' && status?.composeMode"
                class="st-self-update-progress-tip"
              >
                {{ t("updates.composeNoteRememberSyncImageTag") }}
              </p>
            </div>

            <!-- 第一层：核心操作区（最突出主动作） -->
            <div
              class="st-su-action-panel"
              :class="{ 'is-actionable': capability.available && (updateAvailable || isBusy) }"
            >
              <div class="st-self-update-action-primary">
                <UiButton
                  v-if="capability.available && (updateAvailable || isBusy)"
                  variant="primary"
                  size="sm"
                  :loading="isBusy"
                  :disabled="!canStartUpdate"
                  @click="openConfirm"
                >
                  <Sparkles v-if="!isBusy" class="h-3.5 w-3.5" />
                  {{
                    reconnecting
                      ? t("updates.waitingNewContainer")
                      : isBusy
                        ? t("updates.updatingContainer")
                        : t("updates.updateContainer")
                  }}
                </UiButton>
                <span v-else-if="capability.available" class="st-self-update-action-hint is-ready">
                  <CheckCircle2 class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  <span>{{ t("updates.containerReadyOneClickUpdatesOnce") }}</span>
                </span>
                <span v-else class="st-self-update-action-hint">
                  {{ summaryReason }}
                </span>
              </div>

              <button
                type="button"
                class="st-self-update-refresh"
                :disabled="loading || isBusy"
                @click="probe()"
              >
                <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
                <span>{{ t("admin.recheck") }}</span>
              </button>
            </div>

            <!-- 第二层：结构化规格网格 -->
            <div class="st-su-specs">
              <div class="st-su-spec">
                <span class="st-su-spec-k">{{ t("updates.mode") }}</span>
                <span class="st-su-spec-v">{{ modeLabel }}</span>
              </div>
              <div v-if="versionTransitionText" class="st-su-spec">
                <span class="st-su-spec-k">{{ t("updates.version") }}</span>
                <span class="st-su-spec-v mono" :title="versionTransitionText">{{ versionTransitionText }}</span>
              </div>
              <div v-if="capability.targetImage" class="st-su-spec">
                <span class="st-su-spec-k">{{ t("updates.targetImage") }}</span>
                <span class="st-su-spec-v mono" :title="capability.targetImage">{{ capability.targetImage }}</span>
              </div>
            </div>

            <!-- 第二层：次级信息（手动命令、Docker 端点与回退提示），可二次折叠 -->
            <div v-if="hasSecondaryDetails" class="st-self-update-secondary">
              <button
                type="button"
                class="st-self-update-more-toggle"
                :aria-expanded="detailsExpanded"
                aria-controls="st-self-update-details"
                @click="toggleDetailsExpanded"
              >
                <span>{{ detailsExpanded ? t("updates.hideDetails") : t("updates.moreDetails") }}</span>
                <ChevronDown
                  class="st-self-update-chevron h-3.5 w-3.5 shrink-0"
                  :class="{ 'is-open': detailsExpanded }"
                />
              </button>

              <div
                id="st-self-update-details"
                class="st-reveal"
                :class="{ 'is-open': detailsExpanded }"
                :inert="!detailsExpanded"
              >
                <div class="st-reveal__inner">
                  <div class="st-reveal__content st-self-update-secondary-body">
                    <div v-if="capability.dockerEndpoint" class="st-self-update-endpoint">
                      <span class="st-self-update-endpoint-k">{{ t("updates.dockerEndpoint") }}</span>
                      <span class="st-self-update-endpoint-v mono">{{ capability.dockerEndpoint }}</span>
                    </div>

                    <p v-if="capability.dockerFallbackNote" class="st-self-update-note">
                      {{ capability.dockerFallbackNote }}
                    </p>

                    <p v-if="capability.hostnameNote" class="st-self-update-note">
                      {{ capability.hostnameNote }}
                    </p>

                    <div v-if="!capability.dockerConnected" class="st-self-update-guide">
                      <p class="st-self-update-reassure">
                        {{ t("updates.optionalUpdateHint") }}
                      </p>
                      <DockerSocketGuide compact />
                    </div>

                    <div v-if="showManualCommands" class="st-self-update-manual">
                      <div class="st-self-update-manual-head">
                        <Terminal class="h-3.5 w-3.5 shrink-0" />
                        <span>{{ t("updates.manualUpdateCommands") }}</span>
                      </div>

                      <CodeViewer
                        :code="capability.manualCommands.compose"
                        language="shell"
                        title="Docker Compose"
                        lang-badge="sh"
                        height-mode="auto"
                        :show-line-numbers="false"
                        :copied="copiedKey === 'compose'"
                        external-copy
                        @copy="copyCommand('compose', capability.manualCommands.compose)"
                      />

                      <CodeViewer
                        :code="capability.manualCommands.dockerRun"
                        language="shell"
                        title="Docker CLI"
                        lang-badge="sh"
                        height-mode="auto"
                        :show-line-numbers="false"
                        :copied="copiedKey === 'dockerRun'"
                        external-copy
                        @copy="copyCommand('dockerRun', capability.manualCommands.dockerRun)"
                      />
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </template>
        </div>
      </div>
    </div>
  </section>

  <ConfirmDialog
    :open="confirmOpen"
    :title="confirmTitle"
    :message="confirmMessage"
    :confirm-label="confirmButtonLabel"
    :loading="starting"
    :size="confirmDialogSize"
    tone="primary"
    @update:open="confirmOpen = $event"
    @confirm="handleConfirmUpdate"
  >
    <div v-if="showConfirmNotes" class="st-su-confirm-notes">
      <div v-if="confirmNotesLoading && !updateSummary" class="st-su-confirm-loading">
        <Loader2 class="h-3.5 w-3.5 animate-spin shrink-0" aria-hidden="true" />
        <span>{{ t("updates.upgradeSummaryLoading") }}</span>
      </div>
      <template v-else-if="updateSummary">
        <div
          v-if="confirmBreakingItems.length > 0 || hasBreakingChanges"
          class="st-su-breaking-box"
        >
          <div class="st-su-breaking-head">
            <AlertTriangle class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>
              {{
                t("updates.upgradeSummaryBreaking", {
                  count: Math.max(1, confirmBreakingItems.length),
                })
              }}
            </span>
          </div>
          <ul v-if="confirmBreakingItems.length > 0" class="st-su-confirm-list is-breaking">
            <li
              v-for="(item, idx) in confirmBreakingItems"
              :key="`brk:${item.version}:${idx}`"
              class="st-su-confirm-item is-breaking"
            >
              <span class="st-su-confirm-item-text">
                <span class="st-su-breaking-headline">
                  <ReleaseInlineTokens :tokens="item.tokens" />
                </span>
                <span v-if="updateSummary.shownCount > 1" class="st-su-confirm-ver mono">
                  {{ formatVersionLabel(item.version) }}
                </span>
              </span>
              <p v-if="item.detailTokens?.length" class="st-su-breaking-detail">
                <ReleaseInlineTokens :tokens="item.detailTokens" />
              </p>
            </li>
          </ul>
        </div>

        <div class="st-su-confirm-summary-bar">
          <div class="st-su-confirm-head">
            <span class="st-su-confirm-title">{{ t("updates.upgradeSummaryTitle") }}</span>
            <span class="st-su-confirm-total mono">
              {{ t("updates.upgradeSummaryCount", { count: updateSummary.totalItems }) }}
            </span>
          </div>

          <div v-if="confirmGroupCounts.length > 0" class="st-su-counts-row">
            <span
              v-for="entry in confirmGroupCounts"
              :key="entry.key"
              class="st-su-count-pill"
            >
              <span class="st-su-count-dot" :class="`is-${entry.key}`" aria-hidden="true" />
              <span>{{ summaryGroupLabel(entry.key) }}</span>
              <span class="st-su-count-num mono">{{ entry.count }}</span>
            </span>
          </div>

          <ul v-if="confirmVisibleOtherItems.length > 0" class="st-su-confirm-list">
            <li
              v-for="(item, idx) in confirmVisibleOtherItems"
              :key="`oth:${item.version}:${idx}`"
              class="st-su-confirm-item"
            >
              <span class="st-su-confirm-item-text">
                <ReleaseInlineTokens :tokens="item.tokens" />
              </span>
              <span v-if="updateSummary.shownCount > 1" class="st-su-confirm-ver mono">
                {{ formatVersionLabel(item.version) }}
              </span>
            </li>
          </ul>

          <div class="st-su-confirm-actions">
            <button
              v-if="hasExpandableOtherItems"
              type="button"
              class="st-su-confirm-link"
              @click="confirmNotesExpanded = !confirmNotesExpanded"
            >
              {{
                confirmNotesExpanded
                  ? t("updates.upgradeSummaryShowLess")
                  : t("updates.upgradeSummaryShowAll", { count: confirmOtherItems.length })
              }}
            </button>
            <button
              type="button"
              class="st-su-confirm-link is-primary"
              @click="emit('openChangelog')"
            >
              <span>{{ t("shell.viewFullChangelog") }}</span>
              <ArrowRight class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            </button>
          </div>
        </div>
      </template>
    </div>
  </ConfirmDialog>
</template>

<style scoped>
.st-su-confirm-notes {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 12px;
}

.st-su-confirm-loading {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 12px;
}

.st-su-breaking-box {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 10px 12px;
  border-left: 3px solid var(--st-warn);
  border-radius: 0 8px 8px 0;
  background: color-mix(in srgb, var(--st-warn) 8%, var(--st-bg));
}

.st-su-breaking-head {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--st-warn);
  font-size: 12px;
  font-weight: 650;
}

.st-su-breaking-headline {
  color: var(--st-ink);
  font-weight: 600;
}

.st-su-breaking-detail {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.48;
  font-weight: 400;
}

.st-su-confirm-summary-bar {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.st-su-confirm-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 6px;
}

.st-su-confirm-title {
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 650;
}

.st-su-confirm-total {
  color: var(--st-ink-3);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.st-su-counts-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.st-su-count-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
}

.st-su-count-dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--st-ink-3);
}

.st-su-count-dot.is-feature {
  background: var(--st-ok);
}

.st-su-count-dot.is-perf {
  background: var(--st-brand);
}

.st-su-count-dot.is-fix {
  background: var(--st-danger);
}

.st-su-count-num {
  color: var(--st-ink-3);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.st-su-confirm-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
  max-height: 200px;
  margin: 0;
  padding: 0;
  list-style: none;
  overflow-y: auto;
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.5;
}

.st-su-confirm-item {
  position: relative;
  padding-left: 13px;
  overflow-wrap: anywhere;
}

.st-su-confirm-item::before {
  content: "";
  position: absolute;
  left: 2px;
  top: 0.65em;
  width: 4.5px;
  height: 4.5px;
  border-radius: 999px;
  background: var(--st-ink-3);
  opacity: 0.6;
}

.st-su-confirm-item.is-breaking {
  color: var(--st-ink);
}

.st-su-confirm-item.is-breaking::before {
  background: var(--st-warn);
  opacity: 0.9;
}

.st-su-confirm-ver {
  margin-left: 6px;
  color: var(--st-ink-3);
  font-size: 10.5px;
  opacity: 0.72;
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}

.st-su-confirm-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.st-su-confirm-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 26px;
  padding: 0 4px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
}

.st-su-confirm-link:hover {
  color: var(--st-ink);
}

.st-su-confirm-link.is-primary {
  margin-left: auto;
  color: var(--st-brand-text);
}

.st-su-confirm-link.is-primary:hover {
  background: color-mix(in srgb, var(--st-brand) 8%, transparent);
}

@media (max-width: 639px) {
  .st-su-confirm-link {
    min-height: 34px;
    padding: 0 8px;
  }
}

.st-self-update-card {
  position: relative;
  margin-top: 12px;
  border-radius: 13px;
  border: 1px solid var(--st-line-2);
  border-left: 3px solid var(--st-line-2);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
  overflow: hidden;
}

.st-self-update-card.is-actionable,
.st-self-update-card.is-busy {
  border-color: var(--st-brand-line);
  border-left-color: var(--st-brand);
  background:
    radial-gradient(280px 120px at 96% 0%, color-mix(in srgb, var(--st-brand) 12%, transparent), transparent 72%),
    var(--st-bg);
}

.st-self-update-card.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 32%, var(--st-line));
  border-left-color: var(--st-ok);
  background:
    radial-gradient(260px 110px at 96% 0%, color-mix(in srgb, var(--st-ok) 11%, transparent), transparent 72%),
    var(--st-bg);
}

.st-self-update-card.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 36%, var(--st-line));
  border-left-color: var(--st-warn);
  background:
    radial-gradient(260px 110px at 96% 0%, color-mix(in srgb, var(--st-warn) 12%, transparent), transparent 72%),
    var(--st-bg);
}

.st-self-update-card.is-err {
  border-color: color-mix(in srgb, var(--st-danger) 36%, var(--st-line));
  border-left-color: var(--st-danger);
  background:
    radial-gradient(260px 110px at 96% 0%, color-mix(in srgb, var(--st-danger) 12%, transparent), transparent 72%),
    var(--st-bg);
}

.st-self-update-card.is-busy::before {
  content: "";
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  height: 2px;
  background: linear-gradient(90deg, transparent, var(--st-brand), transparent);
  background-size: 200% 100%;
  animation: st-su-shimmer 1.8s ease-in-out infinite;
  z-index: 2;
}

@keyframes st-su-shimmer {
  0% { background-position: 160% 0; }
  100% { background-position: -60% 0; }
}

.st-su-icon-tile {
  display: inline-grid;
  place-items: center;
  flex: none;
  width: 38px;
  height: 38px;
  border: 1px solid var(--st-line);
  border-radius: 11px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
}

.st-su-icon-tile.is-actionable {
  border-color: var(--st-brand);
  background: linear-gradient(135deg, var(--st-brand), color-mix(in srgb, var(--st-violet) 72%, var(--st-brand)));
  color: var(--st-brand-ink);
  box-shadow: 0 3px 10px color-mix(in srgb, var(--st-brand) 30%, transparent);
}

.st-su-icon-tile.is-busy {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-su-icon-tile.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 34%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-su-icon-tile.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 38%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-su-icon-tile.is-err {
  border-color: color-mix(in srgb, var(--st-danger) 36%, var(--st-line));
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.st-self-update-summary {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 14px;
  border: 0;
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
  transition: background-color 140ms ease;
}

.st-self-update-summary:hover:not(.is-locked) {
  background: color-mix(in srgb, var(--st-ink) 3%, transparent);
}

.st-self-update-summary.is-locked {
  cursor: default;
}

.st-self-update-summary-main {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  flex: 1;
}

.st-self-update-summary-top {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}

.st-self-update-title {
  font-size: 13.5px;
  font-weight: 700;
  color: var(--st-ink);
  flex-shrink: 0;
}

.st-self-update-summary-reason {
  font-size: 12px;
  line-height: 1.45;
  color: var(--st-ink-2);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-su-toggle-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  flex-shrink: 0;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}

.st-self-update-summary:hover:not(.is-locked) .st-su-toggle-pill {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.st-su-toggle-pill.is-open {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-self-update-chevron-label {
  line-height: 1;
}

.st-self-update-chevron {
  transition: transform 0.34s cubic-bezier(0.22, 1, 0.36, 1);
}

.st-self-update-chevron.is-open {
  transform: rotate(180deg);
}

.st-self-update-lock-icon {
  color: var(--st-brand);
}

.st-self-update-alert {
  margin: 0 12px 10px;
}

.st-self-update-body {
  padding: 10px 12px 12px;
  border-top: 1px solid var(--st-line);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.st-self-update-loading {
  font-size: 12.5px;
  color: var(--st-ink-3);
}

.st-self-update-warn {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border-radius: 9px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 32%, transparent);
  background: color-mix(in srgb, var(--st-warn) 10%, var(--st-bg));
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.5;
}

.st-self-update-error {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border-radius: 9px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 30%, transparent);
  background: color-mix(in srgb, var(--st-danger) 7%, var(--st-bg));
  color: var(--st-danger);
  font-size: 12px;
  line-height: 1.5;
}

.st-self-update-progress {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border-radius: 9px;
  border: 1px solid var(--st-line);
  background: var(--st-bg);
}

.st-self-update-progress--ok {
  border-color: color-mix(in srgb, var(--st-ok) 35%, transparent);
  background: color-mix(in srgb, var(--st-ok) 6%, var(--st-bg));
}

.st-self-update-progress--warn {
  border-color: color-mix(in srgb, var(--st-warn) 35%, transparent);
  background: color-mix(in srgb, var(--st-warn) 7%, var(--st-bg));
}

.st-self-update-progress--err {
  border-color: color-mix(in srgb, var(--st-danger) 32%, transparent);
  background: color-mix(in srgb, var(--st-danger) 6%, var(--st-bg));
}

.st-self-update-progress-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.st-self-update-progress-phase {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--st-ink);
  min-width: 0;
}

.st-self-update-spinner {
  color: var(--st-brand);
}

.st-self-update-elapsed {
  font-size: 11.5px;
  color: var(--st-ink-3);
  flex-shrink: 0;
}

.st-self-update-progress-err {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-danger);
  word-break: break-word;
}

.st-self-update-progress-tip {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-ink-2);
}

.st-self-update-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.st-self-update-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 8px;
  border-radius: 6px;
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  font-size: 11.5px;
  max-width: 100%;
}

.st-self-update-chip-k {
  color: var(--st-ink-3);
  flex-shrink: 0;
}

.st-self-update-chip-v {
  color: var(--st-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-su-action-panel {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg-soft) 72%, var(--st-bg));
}

.st-su-action-panel.is-actionable {
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand-soft) 75%, var(--st-bg));
}

.st-su-specs {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  gap: 8px;
}

.st-su-spec {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
}

.st-su-spec-k {
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 500;
}

.st-su-spec-v {
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-self-update-action-primary {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  flex: 1;
}

.st-self-update-action-hint {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  line-height: 1.45;
  color: var(--st-ink-2);
}

.st-self-update-action-hint.is-ready {
  color: var(--st-ok);
  font-weight: 500;
}

.st-self-update-refresh {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  min-height: 30px;
  border-radius: 7px;
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
  flex-shrink: 0;
  transition: border-color 140ms ease, color 140ms ease;
}

.st-self-update-refresh:hover:not(:disabled) {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.st-self-update-refresh:disabled {
  opacity: 0.6;
  cursor: not-allowed;
}

.st-self-update-secondary {
  border-top: 1px dashed var(--st-line);
  padding-top: 6px;
}

.st-self-update-more-toggle {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 4px 2px;
  min-height: 28px;
  border: 0;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
  transition: color 140ms ease;
}

.st-self-update-more-toggle:hover {
  color: var(--st-ink);
}

.st-self-update-secondary-body {
  padding-top: 8px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  font-size: 11.5px;
}

.st-self-update-endpoint {
  display: flex;
  align-items: baseline;
  gap: 6px;
  flex-wrap: wrap;
  padding: 5px 8px;
  border-radius: 7px;
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  font-size: 11.5px;
}

.st-self-update-endpoint-k {
  color: var(--st-ink-3);
  flex-shrink: 0;
}

.st-self-update-endpoint-v {
  color: var(--st-ink-2);
  word-break: break-all;
}

.st-self-update-note {
  margin: 0;
  padding: 6px 9px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-warn) 10%, var(--st-bg));
  border: 1px solid color-mix(in srgb, var(--st-warn) 26%, transparent);
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--st-ink-2);
}

.st-self-update-guide {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.st-self-update-reassure {
  margin: 0;
  font-size: 11.5px;
  color: var(--st-ink-3);
}

.st-self-update-manual {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.st-self-update-manual-head {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--st-ink-2);
}

@media (prefers-reduced-motion: reduce) {
  .st-self-update-card.is-busy::before {
    animation: none;
    background: var(--st-brand);
  }
  .st-self-update-chevron,
  .st-self-update-summary,
  .st-self-update-refresh,
  .st-self-update-more-toggle {
    transition: none;
  }
}

@media (max-width: 639px) {
  .st-self-update-summary {
    padding: 10px 11px;
    min-height: 44px;
  }
  .st-self-update-summary-reason {
    white-space: normal;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
  }
  .st-self-update-chevron-label {
    display: none;
  }
  .st-self-update-body {
    padding: 10px 11px 11px;
  }
  .st-self-update-refresh,
  .st-self-update-more-toggle,
  .st-self-update-copy {
    min-height: 36px;
  }
}
</style>
