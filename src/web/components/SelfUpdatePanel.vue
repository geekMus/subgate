<script setup lang="ts">
import { t } from "@shared/i18n";
import type { SelfUpdateCapability, SelfUpdateStatus } from "@shared/types";
import {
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
import DockerSocketGuide from "./DockerSocketGuide.vue";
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
  }>(),
  {
    currentVersion: null,
    latestVersion: null,
    updateAvailable: false,
  },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  updated: [];
  refresh: [];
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
    return { label: t("需重新登录"), className: "st-pill--warn", dot: true };
  }
  if (reconnecting.value) {
    return { label: t("等待重连"), className: "st-pill--accent", dot: true };
  }
  if (starting.value || isActivePhase.value) {
    return { label: t("更新中"), className: "st-pill--accent", dot: true };
  }
  // 终态徽章属于「上一轮历史」：刷新后未跟踪该轮次时不展示
  if (
    !showProgress.value &&
    status.value?.phase &&
    TERMINAL_PHASES.has(status.value.phase)
  ) {
    return { label: t("空闲"), className: "", dot: false };
  }
  if (status.value?.phase === "committed") {
    return { label: t("更新完成"), className: "st-pill--ok", dot: true };
  }
  if (status.value?.phase === "rolled_back") {
    return { label: t("已回滚"), className: "st-pill--warn", dot: true };
  }
  if (status.value?.phase === "failed") {
    return { label: t("更新失败"), className: "st-pill--err", dot: true };
  }
  if (status.value?.phase === "corrupted") {
    return { label: t("更新状态异常"), className: "st-pill--err", dot: true };
  }
  if (loading.value && !capability.value) {
    return { label: t("检测中"), className: "", dot: false };
  }
  if (error.value) {
    return { label: t("检测失败"), className: "st-pill--warn", dot: true };
  }
  if (!capability.value) {
    return { label: t("未检测"), className: "", dot: false };
  }
  if (capability.value.available) {
    return { label: t("可一键更新"), className: "st-pill--ok", dot: true };
  }
  if (!capability.value.inContainer && capability.value.mode === "host") {
    return { label: t("非容器环境"), className: "", dot: false };
  }
  if (!capability.value.dockerConnected) {
    return { label: t("需手动更新"), className: "st-pill--warn", dot: true };
  }
  return { label: t("暂不可用"), className: "st-pill--warn", dot: true };
});

const modeLabel = computed(() => {
  const mode = capability.value?.mode;
  if (mode === "standalone") return t("独立容器");
  if (mode === "compose") {
    return capability.value?.composeProject
      ? `Compose (${capability.value.composeProject})`
      : "Docker Compose";
  }
  if (mode === "swarm") return "Docker Swarm";
  if (mode === "k8s") return "Kubernetes";
  if (mode === "container" || capability.value?.inContainer) return t("容器环境（未识别 ID）");
  return t("非容器环境");
});

const phaseLabelMap = computed<Record<string, string>>(() => ({
  idle: t("空闲"),
  preparing: t("正在准备更新…"),
  inspecting: t("正在检查容器环境…"),
  backing_up: t("正在备份数据库…"),
  pulling: t("正在拉取镜像…"),
  stopping: t("正在停止旧容器…"),
  renaming: t("正在备份旧容器…"),
  creating: t("正在创建新容器…"),
  starting: t("正在启动新容器…"),
  health_checking: t("正在进行健康检查…"),
  committed: t("更新成功"),
  rolling_back: t("正在回滚到旧版本…"),
  rolled_back: t("已回滚到旧版本"),
  failed: t("更新失败"),
  corrupted: t("更新状态异常"),
}));

const currentPhaseText = computed(() => {
  if (reconnecting.value) {
    return t("正在重启新容器，等待服务恢复…");
  }
  if (starting.value && !isActivePhase.value) {
    return t("正在启动更新…");
  }
  const phase = status.value?.phase;
  if (!phase) return t("正在启动更新…");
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
      ? `${currentPhaseText.value} · ${t("耗时 {sec} 秒", { sec: elapsedSeconds.value })}`
      : currentPhaseText.value;
  }
  if (showProgress.value && status.value?.phase && TERMINAL_PHASES.has(status.value.phase)) {
    return currentPhaseText.value;
  }
  if (loading.value && !capability.value) {
    return t("正在检测 Docker 与容器环境...");
  }
  if (capability.value?.reason) {
    return capability.value.reason;
  }
  return t("暂未检测到容器信息");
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

const confirmTitle = computed(() => {
  if (confirmStep.value === 2) {
    return t("确认 Compose 镜像标签提醒");
  }
  return t("确认更新 Subgate 容器");
});

const confirmMessage = computed(() => {
  const targetVer = props.latestVersion ? ` (${props.latestVersion})` : "";
  const targetImg = capability.value?.targetImage || "ghcr.io/geekmus/subgate:latest";
  if (confirmStep.value === 2) {
    const project = capability.value?.composeProject || "compose";
    return t(
      "检测到当前为 Docker Compose 部署（{project}）。一键更新会直接重建运行中的容器，但不会自动修改宿主机上的 docker-compose.yml；后续执行 docker compose up -d 前请同步更新镜像标签，以免版本回退。确认继续更新到 {image}？",
      { project, image: targetImg },
    );
  }
  const base = t(
    "即将把容器更新到 {image}{version}。更新前会自动备份数据库；切换容器期间管理后台和订阅服务会短暂断开数秒，若新容器健康检查失败将自动回滚并恢复旧容器。",
    { image: targetImg, version: targetVer },
  );
  if (capability.value?.mode === "compose") {
    return `${base} ${t("（Compose 模式将在下一步进行二次确认）")}`;
  }
  return base;
});

const confirmButtonLabel = computed(() => {
  if (capability.value?.mode === "compose" && confirmStep.value === 1) {
    return t("下一步确认");
  }
  return t("开始更新");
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
      ? t("已更新到 {version}，正在刷新版本信息", { version: targetVer })
      : t("容器自更新已完成，正在刷新版本信息");
    emit("notify", toastMsg, "ok");
    expanded.value = false;
    emit("updated");
    void probe(false);
  } else if (st.phase === "rolled_back") {
    emit("notify", t("容器更新失败，已自动回滚到旧版本"), "err");
  } else if (st.phase === "failed") {
    emit("notify", t("容器更新未能完成，请检查状态与手动恢复命令"), "err");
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
      emit("notify", t("登录已过期，请重新登录后查看更新状态"), "err");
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

function openConfirm() {
  if (!canStartUpdate.value) return;
  startError.value = "";
  confirmStep.value = 1;
  confirmOpen.value = true;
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
    emit("notify", t("已启动容器自更新，请等待新容器就绪"), "ok");
    beginPolling();
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.status === 401) {
        stopPolling();
        authExpired.value = true;
        emit("notify", t("登录已过期，请重新登录"), "err");
        return;
      }
      if (err.status === 409) {
        // Restore prior terminal key and grant a brief grace window while the concurrent /start
        // request finishes pulling the image and writes the new non-terminal state file.
        lastTerminalNotifiedKey = prevTerminalKey;
        preConflictTerminalKey = prevTerminalKey;
        conflictGracePolls = 12;
        emit("notify", t("已有自更新任务正在进行中，已自动接入进度监控"), "ok");
        beginPolling();
        return;
      }
      if (err.status === 403) {
        startError.value = t(
          "Docker 代理权限不足（HTTP 403），无法自动重建容器，请检查代理权限或使用下方命令手动更新。",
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
    emit("notify", t("已复制更新命令"), "ok");
    window.setTimeout(() => {
      if (copiedKey.value === key) copiedKey.value = "";
    }, 1800);
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

watch(
  () => [props.open, props.latestVersion] as const,
  ([isOpen], prev) => {
    if (!isOpen) {
      stopPolling();
      confirmOpen.value = false;
      expanded.value = false;
      detailsExpanded.value = false;
      return;
    }
    const prevOpen = prev?.[0] ?? false;
    const prevLatest = prev?.[1];
    if (!prevOpen || prevLatest !== props.latestVersion) {
      void probe();
    }
  },
  { immediate: true },
);

onUnmounted(() => {
  stopPolling();
});
</script>

<template>
  <section
    class="st-self-update-card"
    :class="[`is-${cardTone}`, { 'is-busy': isBusy }]"
    :aria-label="t('容器自更新')"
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
          <span class="st-self-update-title">{{ t("容器自更新") }}</span>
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
        :aria-label="effectiveExpanded ? t('收起') : t('展开')"
      >
        <span class="st-self-update-chevron-label">
          {{ effectiveExpanded ? t("收起") : t("展开") }}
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
      <span>{{ t("登录状态已过期，已停止进度轮询。请重新登录后再查看更新状态。") }}</span>
    </div>

    <div v-else-if="error" class="st-self-update-alert st-self-update-error" role="alert">
      <ShieldAlert class="h-4 w-4 shrink-0" />
      <span>{{ t("无法检测容器更新能力：{error}", { error }) }}</span>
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
            {{ t("正在检测 Docker 与容器环境...") }}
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
                  {{ t("耗时 {sec} 秒", { sec: elapsedSeconds }) }}
                </span>
              </div>

              <p v-if="!isBusy && terminalStatusError" class="st-self-update-progress-err">
                {{ terminalStatusError }}
              </p>

              <p
                v-if="!isBusy && status?.phase === 'committed' && status?.composeMode"
                class="st-self-update-progress-tip"
              >
                {{ t("Compose 模式提示：请记得同步更新宿主机 docker-compose.yml 中的镜像标签。") }}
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
                      ? t("等待新容器启动…")
                      : isBusy
                        ? t("正在更新容器…")
                        : t("更新容器")
                  }}
                </UiButton>
                <span v-else-if="capability.available" class="st-self-update-action-hint is-ready">
                  <CheckCircle2 class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                  <span>{{ t("当前容器已满足一键更新条件，检测到新版本后可在此直接更新。") }}</span>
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
                <span>{{ t("重新检测") }}</span>
              </button>
            </div>

            <!-- 第二层：结构化规格网格 -->
            <div class="st-su-specs">
              <div class="st-su-spec">
                <span class="st-su-spec-k">{{ t("运行模式") }}</span>
                <span class="st-su-spec-v">{{ modeLabel }}</span>
              </div>
              <div v-if="versionTransitionText" class="st-su-spec">
                <span class="st-su-spec-k">{{ t("版本变更") }}</span>
                <span class="st-su-spec-v mono" :title="versionTransitionText">{{ versionTransitionText }}</span>
              </div>
              <div v-if="capability.targetImage" class="st-su-spec">
                <span class="st-su-spec-k">{{ t("目标镜像") }}</span>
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
                <span>{{ detailsExpanded ? t("收起详情") : t("更多详情") }}</span>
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
                      <span class="st-self-update-endpoint-k">{{ t("Docker 端点") }}</span>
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
                        {{ t("未挂载 Docker socket 不影响核心订阅转换功能。") }}
                      </p>
                      <DockerSocketGuide compact />
                    </div>

                    <div v-if="showManualCommands" class="st-self-update-manual">
                      <div class="st-self-update-manual-head">
                        <Terminal class="h-3.5 w-3.5 shrink-0" />
                        <span>{{ t("手动更新命令") }}</span>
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
    tone="primary"
    @update:open="confirmOpen = $event"
    @confirm="handleConfirmUpdate"
  />
</template>

<style scoped>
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
