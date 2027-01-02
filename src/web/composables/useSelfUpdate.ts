import { t } from "@shared/i18n";
import type { SelfUpdateCapability, SelfUpdateStatus } from "@shared/types";
import { computed, ref } from "vue";
import { ApiError, api } from "../api";
import { formatVersionLabel } from "../project";

const TERMINAL_PHASES = new Set(["idle", "committed", "rolled_back", "failed", "corrupted"]);
const BASE_POLL_MS = 1500;
const MAX_POLL_MS = 5000;
const TRACKED_RUN_STORAGE_KEY = "subgate.selfUpdate.trackedRun";

export interface SelfUpdateHooks {
  onNotify?: (msg: string, tone?: "ok" | "err") => void;
  onCommitted?: () => void;
  getLatestVersion?: () => string | null;
}

const loadingCapability = ref(false);
const capabilityError = ref("");
const startError = ref("");
const authExpired = ref(false);
const starting = ref(false);
const reconnecting = ref(false);
const capability = ref<SelfUpdateCapability | null>(null);
const status = ref<SelfUpdateStatus | null>(null);
const trackedRunKey = ref<string | null>(readStoredRunKey());
const nowTick = ref(Date.now());

let pollTimer: number | null = null;
let elapsedTimer: number | null = null;
let pollFailures = 0;
let pollingActive = false;
let lastTerminalNotifiedKey = "";
let conflictGracePolls = 0;
let preConflictTerminalKey = "";
let hooks: SelfUpdateHooks = {};

function readStoredRunKey(): string | null {
  try {
    const raw = window.sessionStorage.getItem(TRACKED_RUN_STORAGE_KEY)?.trim();
    return raw ? raw : null;
  } catch {
    return null;
  }
}

function persistRunKey(key: string | null) {
  trackedRunKey.value = key;
  try {
    if (key) window.sessionStorage.setItem(TRACKED_RUN_STORAGE_KEY, key);
    else window.sessionStorage.removeItem(TRACKED_RUN_STORAGE_KEY);
  } catch {
    // 忽略隐私模式下 sessionStorage 写入限制
  }
}

function clearStoredRunKey() {
  try {
    window.sessionStorage.removeItem(TRACKED_RUN_STORAGE_KEY);
  } catch {
    // 忽略隐私模式下 sessionStorage 写入限制
  }
}

function extractRunKey(st: SelfUpdateStatus | null): string | null {
  if (!st) return null;
  if (st.runId) return st.runId;
  return st.startedAt ? String(st.startedAt) : null;
}

function terminalStatusKey(st: SelfUpdateStatus | null): string {
  if (!st || !TERMINAL_PHASES.has(st.phase)) return "";
  return `${st.phase}:${st.startedAt ?? 0}:${st.updatedAt ?? 0}`;
}

const runKey = computed(() => extractRunKey(status.value));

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
  if (!pollingActive) return;
  if (pollTimer !== null) window.clearTimeout(pollTimer);
  pollTimer = window.setTimeout(() => {
    void pollOnce();
  }, delayMs);
}

function handleTerminalTransition(st: SelfUpdateStatus, fromBoot = false) {
  const key = terminalStatusKey(st);
  if (!key || lastTerminalNotifiedKey === key) return;
  lastTerminalNotifiedKey = key;

  if (fromBoot) {
    clearStoredRunKey();
  }

  if (st.phase === "committed") {
    const rawTarget = hooks.getLatestVersion?.() || capability.value?.targetVersion || "";
    const targetVer = rawTarget ? formatVersionLabel(rawTarget) : "";
    const toastMsg = targetVer
      ? t("updates.updatedVersionRefreshingVersionInfo", { version: targetVer })
      : t("updates.updateComplete");
    hooks.onNotify?.(toastMsg, "ok");
    hooks.onCommitted?.();
  } else if (st.phase === "rolled_back") {
    hooks.onNotify?.(t("updates.updateRolledBack"), "err");
  } else if (st.phase === "failed") {
    hooks.onNotify?.(t("updates.containerUpdateDidNotCompleteInspect"), "err");
  }
}

async function pollOnce() {
  if (!pollingActive) return;
  try {
    const st = await api.selfUpdateStatus();
    if (!pollingActive) return;
    pollFailures = 0;
    reconnecting.value = false;
    status.value = st;
    const key = extractRunKey(st);
    if (key && (!TERMINAL_PHASES.has(st.phase ?? "") || starting.value)) {
      persistRunKey(key);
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
      handleTerminalTransition(st, false);
      clearStoredRunKey();
    } else {
      conflictGracePolls = 0;
      startElapsedTicker();
      scheduleNextPoll(BASE_POLL_MS);
    }
  } catch (err) {
    if (!pollingActive) return;
    if (err instanceof ApiError && err.status === 401) {
      stopPolling();
      authExpired.value = true;
      hooks.onNotify?.(t("updates.sessionExpiredSignAgainCheckUpdate"), "err");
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

function configureHooks(nextHooks: SelfUpdateHooks) {
  hooks = { ...hooks, ...nextHooks };
}

async function syncOnBoot(nextHooks?: SelfUpdateHooks) {
  if (nextHooks) configureHooks(nextHooks);
  try {
    const st = await api.selfUpdateStatus();
    status.value = st;
    authExpired.value = false;
    reconnecting.value = false;
    const key = extractRunKey(st);
    if (st.phase && !TERMINAL_PHASES.has(st.phase)) {
      if (key) persistRunKey(key);
      beginPolling();
    } else if (
      st.phase &&
      st.phase !== "idle" &&
      TERMINAL_PHASES.has(st.phase) &&
      trackedRunKey.value &&
      key === trackedRunKey.value
    ) {
      handleTerminalTransition(st, true);
    } else if (trackedRunKey.value && (!st.phase || st.phase === "idle" || key !== trackedRunKey.value)) {
      persistRunKey(null);
    }
  } catch (err) {
    if (err instanceof ApiError && err.status === 401) {
      authExpired.value = true;
      stopPolling();
    } else if (trackedRunKey.value) {
      // Reload occurred while the upgraded container is restarting (502/503/504/network error).
      reconnecting.value = true;
      beginPolling();
    }
  }
}

async function probe(targetVersion?: string | null, showLoading = true) {
  if (showLoading) loadingCapability.value = true;
  capabilityError.value = "";
  try {
    const [capRes, statusRes] = await Promise.all([
      api.selfUpdateCapability(targetVersion ?? undefined),
      api.selfUpdateStatus(),
    ]);
    capability.value = capRes;
    status.value = statusRes;
    authExpired.value = false;
    reconnecting.value = false;
    const key = extractRunKey(statusRes);
    if (statusRes.phase && !TERMINAL_PHASES.has(statusRes.phase)) {
      if (key) persistRunKey(key);
      beginPolling();
    }
  } catch (err) {
    if (err instanceof ApiError && err.status === 401) {
      authExpired.value = true;
      stopPolling();
      return;
    }
    capabilityError.value = err instanceof Error ? err.message : String(err);
  } finally {
    if (showLoading) loadingCapability.value = false;
  }
}

async function startUpdate(): Promise<"started" | "attached" | "error"> {
  if (starting.value || isActivePhase.value) return "attached";
  const prevTerminalKey = terminalStatusKey(status.value);
  starting.value = true;
  startError.value = "";
  authExpired.value = false;
  lastTerminalNotifiedKey = "";
  conflictGracePolls = 0;
  preConflictTerminalKey = "";
  try {
    const started = await api.startSelfUpdate();
    status.value = started;
    const key = extractRunKey(started);
    if (key) persistRunKey(key);
    hooks.onNotify?.(t("updates.containerSelfUpdateStartedWaitingNew"), "ok");
    beginPolling();
    return "started";
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.status === 401) {
        stopPolling();
        authExpired.value = true;
        hooks.onNotify?.(t("updates.sessionExpiredSignAgain"), "err");
        return "error";
      }
      if (err.status === 409) {
        const msg = err.message || "";
        if (
          status.value?.phase === "corrupted" ||
          msg.includes("self-update.json") ||
          msg.toLowerCase().includes("corrupt")
        ) {
          startError.value = msg;
          return "error";
        }
        lastTerminalNotifiedKey = prevTerminalKey;
        preConflictTerminalKey = prevTerminalKey;
        conflictGracePolls = 12;
        hooks.onNotify?.(t("updates.selfUpdateAlreadyProgressAttachedLive"), "ok");
        beginPolling();
        return "attached";
      }
      if (err.status === 403) {
        startError.value = t("updates.dockerProxyPermissionDeniedHttp403");
        return "error";
      }
      startError.value = err.message;
      return "error";
    }
    startError.value = err instanceof Error ? err.message : String(err);
    return "error";
  } finally {
    starting.value = false;
  }
}

function pauseOnAuthExpired() {
  const wasBusy = isBusy.value || Boolean(trackedRunKey.value);
  stopPolling();
  authExpired.value = true;
  starting.value = false;
  if (wasBusy) {
    hooks.onNotify?.(t("updates.sessionExpiredSignAgainCheckUpdate"), "err");
  }
}

function resetOnLogout() {
  stopPolling();
  persistRunKey(null);
  authExpired.value = false;
  starting.value = false;
  startError.value = "";
  capabilityError.value = "";
  status.value = null;
  capability.value = null;
  lastTerminalNotifiedKey = "";
}

export function useSelfUpdate() {
  return {
    loadingCapability,
    capabilityError,
    startError,
    authExpired,
    starting,
    reconnecting,
    capability,
    status,
    trackedRunKey,
    nowTick,
    isActivePhase,
    isBusy,
    showProgress,
    elapsedSeconds,
    showElapsed,
    phaseLabelMap,
    currentPhaseText,
    configureHooks,
    syncOnBoot,
    probe,
    startUpdate,
    pauseOnAuthExpired,
    resetOnLogout,
  };
}
