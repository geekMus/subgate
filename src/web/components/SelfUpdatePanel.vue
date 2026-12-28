<script setup lang="ts">
import { t } from "@shared/i18n";
import type { SelfUpdateCapability, SelfUpdateStatus } from "@shared/types";
import {
  Check,
  CheckCircle2,
  Copy,
  Loader2,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  Sparkles,
  Terminal,
  WifiOff,
} from "lucide-vue-next";
import { computed, onUnmounted, ref, watch } from "vue";
import { ApiError, api } from "../api";
import DockerSocketGuide from "./DockerSocketGuide.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import UiButton from "./ui/UiButton.vue";

const TERMINAL_PHASES = new Set(["idle", "committed", "rolled_back", "failed"]);
const BASE_POLL_MS = 1500;
const MAX_POLL_MS = 5000;

const props = withDefaults(
  defineProps<{
    open: boolean;
    latestVersion?: string | null;
    updateAvailable?: boolean;
  }>(),
  {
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

const isActivePhase = computed(() => {
  const phase = status.value?.phase;
  return Boolean(phase && !TERMINAL_PHASES.has(phase));
});

const isBusy = computed(() => starting.value || isActivePhase.value || reconnecting.value);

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
  if (isActivePhase.value) {
    return { label: t("更新中"), className: "st-pill--accent", dot: true };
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
  preparing: t("准备更新"),
  inspecting: t("检查容器环境"),
  stopping: t("停止旧容器"),
  renaming: t("备份旧容器"),
  creating: t("创建新容器"),
  starting: t("启动新容器"),
  health_checking: t("健康检查中"),
  committed: t("更新完成"),
  rolling_back: t("正在回滚"),
  rolled_back: t("已自动回滚"),
  failed: t("更新失败"),
}));

function formatPhase(phase?: string): string {
  if (!phase) return "—";
  return phaseLabelMap.value[phase] ?? phase;
}

const elapsedSeconds = computed(() => {
  const started = status.value?.startedAt;
  if (!started) return 0;
  const end = isActivePhase.value || reconnecting.value
    ? nowTick.value
    : (status.value?.updatedAt ?? nowTick.value);
  return Math.max(0, Math.floor((end - started) / 1000));
});

const showManualCommands = computed(() => {
  if (!capability.value) return false;
  if (!capability.value.available) return true;
  if (startError.value) return true;
  const phase = status.value?.phase;
  return phase === "rolled_back" || phase === "failed";
});

const confirmTitle = computed(() => {
  if (confirmStep.value === 2) {
    return t("二次确认 Compose 标签漂移");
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
    "即将把容器更新到 {image}{version}。更新前会自动进行 SQLite 在线备份；切换容器期间管理后台和订阅服务会短暂断开数秒，若新容器健康检查失败将自动回滚并恢复旧容器。",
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

function formatStepTime(ts: number): string {
  try {
    return new Date(ts).toLocaleTimeString([], {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    });
  } catch {
    return "";
  }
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
    emit("notify", t("容器自更新已完成，正在刷新版本信息"), "ok");
    emit("updated");
    emit("refresh");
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
  startError.value = "";
  authExpired.value = false;
  lastTerminalNotifiedKey = "";
  conflictGracePolls = 0;
  preConflictTerminalKey = "";
  try {
    const started = await api.startSelfUpdate();
    status.value = started;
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
  <section class="st-self-update-card" aria-label="Container Self-Update">
    <header class="st-self-update-head">
      <div class="st-self-update-title-wrap">
        <span class="st-self-update-title">{{ t("容器自更新") }}</span>
        <el-tag
          class="st-pill shrink-0"
          :class="[statusPill.className, { 'st-pill--dot': statusPill.dot }]"
        >
          {{ statusPill.label }}
        </el-tag>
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
    </header>

    <div v-if="authExpired" class="st-self-update-warn" role="status">
      <ShieldAlert class="h-4 w-4 shrink-0" />
      <span>{{ t("登录状态已过期，已停止进度轮询。请重新登录后再查看更新状态。") }}</span>
    </div>

    <div v-else-if="error" class="st-self-update-error" role="alert">
      <ShieldAlert class="h-4 w-4 shrink-0" />
      <span>{{ t("无法检测容器更新能力：{error}", { error }) }}</span>
    </div>

    <div v-else-if="loading && !capability" class="st-self-update-loading">
      {{ t("正在检测 Docker 与容器环境...") }}
    </div>

    <template v-else-if="capability">
      <p class="st-self-update-reason">{{ capability.reason }}</p>

      <p v-if="capability.dockerFallbackNote" class="st-self-update-note">
        {{ capability.dockerFallbackNote }}
      </p>

      <p v-if="capability.hostnameNote" class="st-self-update-note">
        {{ capability.hostnameNote }}
      </p>

      <div class="st-self-update-meta">
        <span class="st-self-update-chip">
          <span class="st-self-update-chip-k">{{ t("运行模式") }}</span>
          <span class="st-self-update-chip-v">{{ modeLabel }}</span>
        </span>
        <span v-if="capability.targetImage" class="st-self-update-chip">
          <span class="st-self-update-chip-k">{{ t("目标镜像") }}</span>
          <span class="st-self-update-chip-v mono">{{ capability.targetImage }}</span>
        </span>
      </div>

      <!-- Transient disconnect / reconnecting notice (calm, never red error) -->
      <div v-if="reconnecting" class="st-self-update-reconnect" role="status">
        <WifiOff class="h-4 w-4 shrink-0" />
        <div class="min-w-0">
          <p class="st-self-update-reconnect-title">
            {{ t("页面可能短暂断开，正在等待新容器启动…") }}
          </p>
          <p class="st-self-update-reconnect-sub">
            {{ t("已耗时 {sec} 秒，服务恢复后将自动显示最终结果。", { sec: elapsedSeconds }) }}
          </p>
        </div>
      </div>

      <!-- Active or terminal status progress panel -->
      <div
        v-if="status && status.phase && status.phase !== 'idle'"
        class="st-self-update-progress"
        :class="{
          'st-self-update-progress--ok': status.phase === 'committed',
          'st-self-update-progress--warn': status.phase === 'rolled_back',
          'st-self-update-progress--err': status.phase === 'failed',
        }"
      >
        <div class="st-self-update-progress-head">
          <span class="st-self-update-progress-phase">
            <Loader2 v-if="isActivePhase" class="h-3.5 w-3.5 animate-spin shrink-0" />
            <CheckCircle2 v-else-if="status.phase === 'committed'" class="h-3.5 w-3.5 shrink-0" />
            <RotateCcw v-else-if="status.phase === 'rolled_back'" class="h-3.5 w-3.5 shrink-0" />
            <ShieldAlert v-else class="h-3.5 w-3.5 shrink-0" />
            <span>{{ formatPhase(status.phase) }}</span>
          </span>
          <span v-if="status.startedAt" class="st-self-update-elapsed mono">
            {{ t("耗时 {sec}s", { sec: elapsedSeconds }) }}
          </span>
        </div>

        <p v-if="status.error && (status.phase === 'rolled_back' || status.phase === 'failed')" class="st-self-update-progress-err">
          {{ status.error }}
        </p>

        <p
          v-if="status.phase === 'committed' && status.composeMode"
          class="st-self-update-progress-tip"
        >
          {{ t("Compose 模式提示：请记得同步更新宿主机 docker-compose.yml 中的镜像标签。") }}
        </p>

        <ol v-if="status.steps && status.steps.length" class="st-self-update-steps">
          <li v-for="(step, idx) in status.steps" :key="`${step.at}-${idx}`" class="st-self-update-step">
            <span class="st-self-update-step-time mono">{{ formatStepTime(step.at) }}</span>
            <span class="st-self-update-step-msg">{{ step.message }}</span>
          </li>
        </ol>
      </div>

      <!-- Start failure alert -->
      <div v-if="startError && !reconnecting" class="st-self-update-error" role="alert">
        <ShieldAlert class="h-4 w-4 shrink-0" />
        <span class="break-words">{{ startError }}</span>
      </div>

      <!-- Action button area -->
      <div v-if="capability.available" class="st-self-update-action">
        <UiButton
          v-if="updateAvailable || isBusy"
          variant="primary"
          size="sm"
          :loading="starting || isActivePhase || reconnecting"
          :disabled="!canStartUpdate"
          @click="openConfirm"
        >
          <Sparkles v-if="!isBusy" class="h-3.5 w-3.5" />
          {{
            reconnecting
              ? t("等待新容器启动…")
              : isActivePhase
                ? t("正在更新容器…")
                : t("更新容器")
          }}
        </UiButton>
        <span v-else class="st-self-update-action-hint">
          {{ t("当前容器已满足一键更新条件，检测到新版本后可在此直接更新。") }}
        </span>
      </div>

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

        <div class="st-self-update-cmd">
          <div class="st-self-update-cmd-bar">
            <span class="st-self-update-cmd-label">Docker Compose</span>
            <button
              type="button"
              class="st-self-update-copy"
              @click="copyCommand('compose', capability.manualCommands.compose)"
            >
              <Check v-if="copiedKey === 'compose'" class="h-3 w-3" />
              <Copy v-else class="h-3 w-3" />
              <span>{{ copiedKey === "compose" ? t("已复制") : t("复制") }}</span>
            </button>
          </div>
          <pre class="st-self-update-code mono">{{ capability.manualCommands.compose }}</pre>
        </div>

        <div class="st-self-update-cmd">
          <div class="st-self-update-cmd-bar">
            <span class="st-self-update-cmd-label">Docker CLI</span>
            <button
              type="button"
              class="st-self-update-copy"
              @click="copyCommand('dockerRun', capability.manualCommands.dockerRun)"
            >
              <Check v-if="copiedKey === 'dockerRun'" class="h-3 w-3" />
              <Copy v-else class="h-3 w-3" />
              <span>{{ copiedKey === "dockerRun" ? t("已复制") : t("复制") }}</span>
            </button>
          </div>
          <pre class="st-self-update-code mono">{{ capability.manualCommands.dockerRun }}</pre>
        </div>
      </div>
    </template>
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
  margin-top: 16px;
  padding: 14px;
  border-radius: 12px;
  border: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-surface-2) 60%, var(--st-surface));
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.st-self-update-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}

.st-self-update-title-wrap {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.st-self-update-title {
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
}

.st-self-update-refresh {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  min-height: 28px;
  border-radius: 7px;
  border: 1px solid var(--st-line);
  background: var(--st-surface);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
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

.st-self-update-loading {
  font-size: 12.5px;
  color: var(--st-ink-3);
}

.st-self-update-warn {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 9px 11px;
  border-radius: 9px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 32%, transparent);
  background: color-mix(in srgb, var(--st-warn) 10%, var(--st-surface));
  color: var(--st-ink-2);
  font-size: 12.5px;
  line-height: 1.5;
}

.st-self-update-error {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 9px 11px;
  border-radius: 9px;
  border: 1px solid color-mix(in srgb, var(--st-err) 30%, transparent);
  background: color-mix(in srgb, var(--st-err) 7%, var(--st-surface));
  color: var(--st-err);
  font-size: 12.5px;
  line-height: 1.5;
}

.st-self-update-reconnect {
  display: flex;
  align-items: flex-start;
  gap: 9px;
  padding: 10px 12px;
  border-radius: 9px;
  border: 1px solid color-mix(in srgb, var(--st-accent) 28%, transparent);
  background: color-mix(in srgb, var(--st-accent) 8%, var(--st-surface));
  color: var(--st-ink);
}

.st-self-update-reconnect-title {
  margin: 0;
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.45;
}

.st-self-update-reconnect-sub {
  margin: 2px 0 0;
  font-size: 11.5px;
  color: var(--st-ink-3);
}

.st-self-update-progress {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border-radius: 9px;
  border: 1px solid var(--st-line);
  background: var(--st-surface);
}

.st-self-update-progress--ok {
  border-color: color-mix(in srgb, var(--st-ok) 35%, transparent);
  background: color-mix(in srgb, var(--st-ok) 6%, var(--st-surface));
}

.st-self-update-progress--warn {
  border-color: color-mix(in srgb, var(--st-warn) 35%, transparent);
  background: color-mix(in srgb, var(--st-warn) 7%, var(--st-surface));
}

.st-self-update-progress--err {
  border-color: color-mix(in srgb, var(--st-err) 32%, transparent);
  background: color-mix(in srgb, var(--st-err) 6%, var(--st-surface));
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
  gap: 6px;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--st-ink);
}

.st-self-update-elapsed {
  font-size: 11.5px;
  color: var(--st-ink-3);
}

.st-self-update-progress-err {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-err);
  word-break: break-word;
}

.st-self-update-progress-tip {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-ink-2);
}

.st-self-update-steps {
  margin: 0;
  padding: 6px 0 0;
  list-style: none;
  border-top: 1px dashed var(--st-line);
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 148px;
  overflow-y: auto;
}

.st-self-update-step {
  display: flex;
  align-items: baseline;
  gap: 8px;
  font-size: 11.5px;
  line-height: 1.45;
}

.st-self-update-step-time {
  color: var(--st-ink-3);
  flex-shrink: 0;
}

.st-self-update-step-msg {
  color: var(--st-ink-2);
  word-break: break-word;
}

.st-self-update-reason {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--st-ink-2);
}

.st-self-update-note {
  margin: 0;
  padding: 7px 10px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-warn) 10%, var(--st-surface));
  border: 1px solid color-mix(in srgb, var(--st-warn) 26%, transparent);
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
  background: var(--st-surface);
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

.st-self-update-action {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
  padding-top: 2px;
}

.st-self-update-action-hint {
  font-size: 12px;
  line-height: 1.45;
  color: var(--st-ink-3);
}

.st-self-update-guide {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.st-self-update-reassure {
  margin: 0;
  font-size: 12px;
  color: var(--st-ink-3);
}

.st-self-update-manual {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 4px;
  border-top: 1px dashed var(--st-line);
}

.st-self-update-manual-head {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  font-weight: 600;
  color: var(--st-ink-2);
}

.st-self-update-cmd {
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-surface);
  overflow: hidden;
}

.st-self-update-cmd-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 5px 10px;
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-surface-2) 70%, var(--st-surface));
}

.st-self-update-cmd-label {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--st-ink-3);
}

.st-self-update-copy {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 3px 8px;
  min-height: 26px;
  border-radius: 6px;
  border: 1px solid var(--st-line);
  background: var(--st-surface);
  color: var(--st-ink-2);
  font-size: 11.5px;
  cursor: pointer;
}

.st-self-update-copy:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.st-self-update-code {
  margin: 0;
  padding: 8px 10px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--st-ink);
  white-space: pre-wrap;
  word-break: break-all;
}

@media (max-width: 639px) {
  .st-self-update-card {
    padding: 12px;
  }
  .st-self-update-refresh,
  .st-self-update-copy {
    min-height: 30px;
  }
  .st-self-update-step {
    flex-direction: column;
    gap: 2px;
  }
}
</style>
