<script setup lang="ts">
import { t } from "@shared/i18n";
import type { SelfUpdateCapability, SelfUpdateStatus } from "@shared/types";
import { Check, Copy, RefreshCw, ShieldAlert, Sparkles, Terminal } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../api";
import DockerSocketGuide from "./DockerSocketGuide.vue";
import UiButton from "./ui/UiButton.vue";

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
}>();

const loading = ref(false);
const error = ref("");
const capability = ref<SelfUpdateCapability | null>(null);
const status = ref<SelfUpdateStatus | null>(null);
const copiedKey = ref<"compose" | "dockerRun" | "">("");

const statusPill = computed(() => {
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
  return t("非容器环境");
});

const showManualCommands = computed(
  () => Boolean(capability.value && !capability.value.available),
);

async function probe() {
  loading.value = true;
  error.value = "";
  try {
    const [capRes, statusRes] = await Promise.all([
      api.selfUpdateCapability(props.latestVersion ?? undefined),
      api.selfUpdateStatus(),
    ]);
    capability.value = capRes;
    status.value = statusRes;
  } catch (err) {
    error.value = err instanceof Error ? err.message : String(err);
  } finally {
    loading.value = false;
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
    if (!isOpen) return;
    const prevOpen = prev?.[0] ?? false;
    const prevLatest = prev?.[1];
    if (!prevOpen || prevLatest !== props.latestVersion) {
      void probe();
    }
  },
  { immediate: true },
);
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
        :disabled="loading"
        @click="probe"
      >
        <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
        <span>{{ t("重新检测") }}</span>
      </button>
    </header>

    <div v-if="error" class="st-self-update-error" role="alert">
      <ShieldAlert class="h-4 w-4 shrink-0" />
      <span>{{ t("无法检测容器更新能力：{error}", { error }) }}</span>
    </div>

    <div v-else-if="loading && !capability" class="st-self-update-loading">
      {{ t("正在检测 Docker 与容器环境...") }}
    </div>

    <template v-else-if="capability">
      <p class="st-self-update-reason">{{ capability.reason }}</p>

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
        <span v-if="status && status.phase && status.phase !== 'idle'" class="st-self-update-chip">
          <span class="st-self-update-chip-k">{{ t("更新状态") }}</span>
          <span class="st-self-update-chip-v mono">{{ status.phase }}</span>
        </span>
      </div>

      <div v-if="capability.available" class="st-self-update-action">
        <UiButton variant="primary" size="sm" disabled>
          <Sparkles class="h-3.5 w-3.5" />
          {{
            updateAvailable
              ? t("一键更新到最新版本（即将支持）")
              : t("一键更新容器（即将支持）")
          }}
        </UiButton>
        <span class="st-self-update-action-hint">
          {{ t("当前阶段仅提供只读环境检测，自动更新执行将在后续版本启用。") }}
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
}
</style>
