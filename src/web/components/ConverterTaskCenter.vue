<script setup lang="ts">
import { t } from "@shared/i18n";
import type { ConverterTaskDetail, ConverterTaskSummary } from "@shared/types";
import { CheckCircle2, CircleX, FileText, RefreshCw, Terminal } from "lucide-vue-next";
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import {
  converterTaskActionLabel,
  converterTaskStatusClass,
  converterTaskStatusLabel,
  formatTaskDuration,
  isConverterTaskActive,
} from "../converterTasks";
import { formatClock, formatTime } from "../format";
import LogCodeViewer from "./ui/LogCodeViewer.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    tasks: ConverterTaskSummary[];
    activeCount: number;
    selectedId: number | null;
    detail: ConverterTaskDetail | null;
    detailLoading?: boolean;
  }>(),
  { detailLoading: false },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  select: [id: number];
  refresh: [];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const { isCopied, markCopied } = useCopyFeedback();
const logsCopyKey = computed(() => `converter-task:${props.detail?.id ?? "none"}:logs`);

const now = ref(Date.now());
const autoScroll = ref(true);
let tickTimer: number | null = null;

const detailActive = computed(() => isConverterTaskActive(props.detail));
const elapsedText = computed(() => {
  const task = props.detail;
  if (!task) return "";
  const start = task.startedAt ?? task.createdAt;
  const end = task.finishedAt ?? now.value;
  return formatTaskDuration(end - start);
});
const statusPillClass = computed(() => {
  const status = props.detail?.status;
  if (status === "success") return "st-pill--ok";
  if (status === "error") return "st-pill--danger";
  if (status === "queued") return "st-pill--warn";
  return "st-pill--accent";
});

function stopTick() {
  if (tickTimer !== null) {
    window.clearInterval(tickTimer);
    tickTimer = null;
  }
}

function startTick() {
  stopTick();
  now.value = Date.now();
  tickTimer = window.setInterval(() => {
    now.value = Date.now();
  }, 1000);
}

watch(
  () => props.open,
  (open) => {
    if (open) startTick();
    else stopTick();
  },
  { immediate: true },
);

watch(
  () => props.selectedId,
  () => {
    autoScroll.value = true;
  },
);

onBeforeUnmount(stopTick);

async function copyLogs() {
  if (!props.detail?.logs.length) return;
  const text = props.detail.logs
    .map((line) => formatTime(line.at) + " " + line.text)
    .join("\n");
  try {
    await copyToClipboard(text);
    markCopied(logsCopyKey.value);
    emit("notify", t("converters.taskLogCopiedClipboard"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="t('converters.taskHistory')"
    :description="t('converters.liveLogsInstallUpdateRollbackTasks')"
    size="xl"
    @update:open="emit('update:open', $event)"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--blue" aria-hidden="true">
        <Terminal class="h-4 w-4" />
      </span>
    </template>
    <div class="st-task-center">
      <aside class="st-task-sidebar">
        <div class="st-task-sidebar-head">
          <span class="st-task-sidebar-title">{{ t("converters.recentTasks") }}</span>
          <span class="st-task-sidebar-count">
            {{ activeCount > 0 ? t("converters.countRunning", { count: activeCount }) : t("converters.countRecord", { count: tasks.length }) }}
          </span>
        </div>
        <div v-if="tasks.length === 0" class="st-task-list-empty">
          <FileText class="h-5 w-5" />
          <p>{{ t("converters.noTaskRecordsYet") }}</p>
          <p>{{ t("converters.taskLogsHint") }}</p>
        </div>
        <div v-else class="st-task-list" role="listbox" :aria-label="t('converters.taskRecordList')">
          <el-button
            v-for="task in tasks"
            :key="task.id"
            native-type="button"
            text
            role="option"
            class="st-task-item"
            :class="{ 'is-active': task.id === selectedId }"
            :aria-selected="task.id === selectedId"
            @click="emit('select', task.id)"
          >
            <span class="st-task-item-icon" :class="converterTaskStatusClass(task.status)">
              <RefreshCw v-if="isConverterTaskActive(task)" class="h-3.5 w-3.5 animate-spin" />
              <CheckCircle2 v-else-if="task.status === 'success'" class="h-3.5 w-3.5" />
              <CircleX v-else class="h-3.5 w-3.5" />
            </span>
            <span class="st-task-item-content">
              <span class="st-task-item-head">
                <span class="st-task-item-action">{{ converterTaskActionLabel(task.action) }}</span>
                <span class="st-task-item-time">{{ formatClock(task.createdAt) }}</span>
              </span>
              <span class="st-task-item-name">{{ task.instanceName }}</span>
              <span class="st-task-item-meta">
                <span :class="converterTaskStatusClass(task.status)">
                  {{ converterTaskStatusLabel(task.status) }}
                </span>
                <template v-if="task.stageLabel && task.stageLabel !== converterTaskStatusLabel(task.status)">
                  · {{ task.stageLabel }}
                </template>
              </span>
            </span>
          </el-button>
        </div>
      </aside>

      <section class="st-task-detail">
        <div v-if="!detail && detailLoading" class="st-task-detail-empty">
          <RefreshCw class="h-4 w-4 animate-spin" />
          <p>{{ t("converters.loadingTaskDetails") }}</p>
        </div>
        <div v-else-if="!detail" class="st-task-detail-empty">
          <FileText class="h-5 w-5" />
          <p>{{ t("converters.selectTaskRecordLeftViewProgress") }}</p>
        </div>
        <template v-else>
          <header class="st-task-detail-head" :class="converterTaskStatusClass(detail.status)">
            <div class="st-task-detail-title-row">
              <div class="st-task-detail-main">
                <span class="st-task-detail-icon" :class="converterTaskStatusClass(detail.status)">
                  <RefreshCw v-if="detailActive" class="h-4 w-4 animate-spin" />
                  <CheckCircle2 v-else-if="detail.status === 'success'" class="h-4 w-4" />
                  <CircleX v-else class="h-4 w-4" />
                </span>
                <div class="min-w-0">
                  <h3 class="st-task-detail-title">
                    {{ converterTaskActionLabel(detail.action) }} · {{ detail.instanceName }}
                  </h3>
                  <p class="st-task-detail-sub">
                    <span class="st-task-stage">{{ detail.stageLabel }}</span>
                    <span v-if="detail.message"> · {{ detail.message }}</span>
                  </p>
                </div>
              </div>
              <div class="st-task-detail-meta">
                <el-tag class="st-pill st-pill--dot" :class="statusPillClass">
                  {{ converterTaskStatusLabel(detail.status) }}
                </el-tag>
                <span class="st-task-elapsed">{{ t("converters.durationDuration", { duration: elapsedText }) }}</span>
              </div>
            </div>
            <div v-if="detailActive" class="st-task-progress" aria-hidden="true">
              <span class="st-task-progress-bar" />
            </div>
            <p v-if="detail.error" class="st-task-error">{{ detail.error }}</p>
          </header>

          <LogCodeViewer
            v-model:auto-scroll="autoScroll"
            :lines="detail.logs"
            :title="t('admin.liveLogs')"
            :empty-text="t('converters.waitingLogOutput')"
            :copied="isCopied(logsCopyKey)"
            :active-key="detail.id"
            :open="open"
            @copy="copyLogs"
          />

          <footer class="st-task-detail-foot">
            <span class="mono">{{ t("converters.taskId", { id: detail.id }) }}</span>
            <span>{{ t("admin.createdTime", { time: formatTime(detail.createdAt) }) }}</span>
            <span v-if="detail.finishedAt">{{ t("converters.finishedTime", { time: formatTime(detail.finishedAt) }) }}</span>
            <span v-else-if="detail.startedAt">{{ t("converters.startedTime", { time: formatTime(detail.startedAt) }) }}</span>
          </footer>
        </template>
      </section>
    </div>
    <template #footer>
      <UiButton variant="quiet" size="sm" :loading="detailLoading" @click="emit('refresh')">
        <RefreshCw v-if="!detailLoading" class="h-3.5 w-3.5" />
        {{ t("admin.refresh") }}
      </UiButton>
      <UiButton variant="quiet" size="sm" @click="emit('update:open', false)">{{ t("common.close") }}</UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-task-center {
  display: grid;
  grid-template-columns: 260px minmax(0, 1fr);
  gap: 12px;
  height: clamp(400px, calc(min(94dvh, 860px) - 188px), 720px);
  min-height: 0;
}
.st-task-sidebar {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  min-height: 0;
}
.st-task-sidebar-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 0 2px;
}
.st-task-sidebar-title {
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 600;
}
.st-task-sidebar-count {
  color: var(--st-ink-3);
  font-size: 11px;
}
.st-task-list {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 5px;
  min-height: 0;
  max-height: none;
  overflow-y: auto;
  padding-right: 2px;
}
.st-task-list-empty {
  display: flex;
  flex: 1;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 5px;
  min-height: 0;
  padding: 16px 12px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  color: var(--st-ink-3);
  text-align: center;
  font-size: 11.5px;
  line-height: 1.55;
}
.st-task-list-empty p {
  margin: 0;
}
.st-task-item {
  display: flex;
  align-items: flex-start;
  justify-content: flex-start;
  gap: 7px;
  width: 100%;
  height: auto;
  margin: 0;
  padding: 8px 9px;
  font-weight: inherit;
  line-height: inherit;
  white-space: normal;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
  color: var(--st-ink);
  text-align: left;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-task-item:hover {
    border-color: var(--st-line-2);
    background: var(--st-bg-soft);
  }
}
.st-task-item:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}
.st-task-item.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  box-shadow: inset 3px 0 0 var(--st-brand), 0 0 0 1px var(--st-brand-line);
}
.st-task-item-icon,
.st-task-detail-icon {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}
.st-task-detail-icon {
  width: 32px;
  height: 32px;
  border-radius: 10px;
}
.st-task-item-icon.is-running,
.st-task-detail-icon.is-running {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.st-task-item-icon.is-queued,
.st-task-detail-icon.is-queued {
  border-color: color-mix(in srgb, var(--st-warn) 32%, transparent);
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.st-task-item-icon.is-success,
.st-task-detail-icon.is-success {
  border-color: color-mix(in srgb, var(--st-ok) 32%, transparent);
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-task-item-icon.is-error,
.st-task-detail-icon.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 32%, transparent);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.st-task-item-content {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.st-task-item-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
.st-task-item-action {
  overflow: hidden;
  color: var(--st-ink);
  font-size: 12px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-task-item-time {
  flex: none;
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 11px;
}
.st-task-item-name {
  overflow: hidden;
  color: var(--st-ink-2);
  font-size: 11.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-task-item-meta {
  overflow: hidden;
  color: var(--st-ink-3);
  font-size: 11px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.st-task-item-meta .is-running { color: var(--st-brand-text); }
.st-task-item-meta .is-queued { color: var(--st-warn); }
.st-task-item-meta .is-success { color: var(--st-ok); }
.st-task-item-meta .is-error { color: var(--st-danger); }
.st-task-detail {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  min-height: 0;
}
.st-task-detail-empty {
  display: flex;
  flex: 1;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 0;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  color: var(--st-ink-3);
  font-size: 12px;
}
.st-task-detail-empty p {
  margin: 0;
}
.st-task-detail-head {
  position: relative;
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 8px;
  padding: 12px 13px;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}
.st-task-detail-head::before {
  content: "";
  position: absolute;
  inset: 0;
  pointer-events: none;
  background: radial-gradient(220px 110px at 96% 0%, color-mix(in srgb, var(--st-ink-3) 8%, transparent), transparent 72%);
}
.st-task-detail-head.is-running {
  border-color: var(--st-brand-line);
}
.st-task-detail-head.is-running::before {
  background: radial-gradient(240px 120px at 96% 0%, color-mix(in srgb, var(--st-brand) 16%, transparent), transparent 72%);
}
.st-task-detail-head.is-success {
  border-color: color-mix(in srgb, var(--st-ok) 30%, var(--st-line));
}
.st-task-detail-head.is-success::before {
  background: radial-gradient(240px 120px at 96% 0%, color-mix(in srgb, var(--st-ok) 15%, transparent), transparent 72%);
}
.st-task-detail-head.is-error {
  border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
}
.st-task-detail-head.is-error::before {
  background: radial-gradient(240px 120px at 96% 0%, color-mix(in srgb, var(--st-danger) 15%, transparent), transparent 72%);
}
.st-task-detail-head.is-queued {
  border-color: color-mix(in srgb, var(--st-warn) 34%, var(--st-line));
}
.st-task-detail-head.is-queued::before {
  background: radial-gradient(240px 120px at 96% 0%, color-mix(in srgb, var(--st-warn) 16%, transparent), transparent 72%);
}
.st-task-detail-head > * {
  position: relative;
  z-index: 1;
}
.st-task-detail-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 6px 10px;
}
.st-task-detail-main {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.st-task-detail-title {
  margin: 0;
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 14px;
  font-weight: 650;
  line-height: 1.35;
}
.st-task-detail-sub {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
  word-break: break-word;
}
.st-task-stage {
  color: var(--st-ink);
  font-weight: 600;
}
.st-task-detail-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.st-task-elapsed {
  color: var(--st-ink-3);
  font-size: 11px;
  white-space: nowrap;
}
.st-task-progress {
  height: 4px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--st-bg);
  box-shadow: 0 0 0 1px var(--st-line) inset;
}
.st-task-progress-bar {
  display: block;
  width: 34%;
  height: 100%;
  border-radius: inherit;
  background: var(--st-brand);
  animation: st-task-progress 1.3s ease-in-out infinite;
}
@keyframes st-task-progress {
  0% { transform: translateX(-105%); }
  100% { transform: translateX(320%); }
}
.st-task-error {
  margin: 0;
  padding: 7px 9px;
  border-radius: 7px;
  background: var(--st-danger-soft);
  color: var(--st-danger);
  font-size: 11.5px;
  line-height: 1.5;
  word-break: break-word;
}
.st-task-detail-foot {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  color: var(--st-ink-3);
  font-size: 11px;
}
.st-task-detail-foot > span {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
}
@media (max-width: 767px) {
  .st-task-center {
    grid-template-columns: minmax(0, 1fr);
    gap: 10px;
    height: auto;
    min-height: 0;
  }
  .st-task-list {
    flex: none;
    max-height: clamp(220px, 32dvh, 320px);
  }
  .st-task-list-empty {
    min-height: 160px;
  }
  .st-task-detail-empty {
    min-height: 240px;
  }
}
</style>
