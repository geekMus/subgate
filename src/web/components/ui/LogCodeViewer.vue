<script setup lang="ts">
import { t } from "@shared/i18n";
import { Check, Copy, FileText, WrapText } from "lucide-vue-next";
import { computed, nextTick, ref, watch } from "vue";
import { formatClock } from "../../format";
import {
  formatLogLevelTag,
  normalizeLogLevel,
  tokenizeLogLine,
  type LogToken,
} from "./logCodeHighlight";

export interface LogCodeLine {
  at?: number | string;
  level?: string;
  text: string;
}

const props = withDefaults(
  defineProps<{
    lines: readonly LogCodeLine[];
    title?: string;
    emptyText?: string;
    autoScroll?: boolean;
    showAutoScroll?: boolean;
    showLevel?: boolean;
    live?: boolean;
    heightMode?: "fill" | "auto" | "capped";
    maxHeight?: string;
    copied?: boolean;
    wrapDefault?: boolean;
    activeKey?: string | number | null;
    open?: boolean;
  }>(),
  {
    title: "",
    emptyText: "",
    autoScroll: true,
    showAutoScroll: true,
    showLevel: true,
    live: true,
    heightMode: "fill",
    maxHeight: "",
    copied: false,
    wrapDefault: false,
    activeKey: null,
    open: true,
  },
);

const emit = defineEmits<{
  "update:autoScroll": [value: boolean];
  copy: [];
}>();

const wrapLines = ref(props.wrapDefault);
const bodyEl = ref<HTMLElement | null>(null);

watch(
  () => props.wrapDefault,
  (val) => {
    wrapLines.value = val;
  },
);

interface RenderedLogLine {
  num: number;
  timeLabel: string;
  levelNorm: "info" | "success" | "warn" | "error" | "none";
  levelTag: string;
  tokens: LogToken[];
}

const renderedLines = computed<RenderedLogLine[]>(() =>
  props.lines.map((line, index) => {
    const hasLevel = Boolean(line.level && line.level.trim());
    const levelNorm = hasLevel ? normalizeLogLevel(line.level) : "none";
    let timeLabel = "";
    if (typeof line.at === "number" && Number.isFinite(line.at)) {
      timeLabel = formatClock(line.at);
    } else if (typeof line.at === "string" && line.at.trim()) {
      timeLabel = line.at.trim();
    }
    return {
      num: index + 1,
      timeLabel,
      levelNorm,
      levelTag: hasLevel ? formatLogLevelTag(line.level) : "",
      tokens: tokenizeLogLine(line.text),
    };
  }),
);

const gutterDigits = computed(() => Math.max(2, String(props.lines.length || 1).length));

const bodyStyle = computed(() => {
  const style: Record<string, string> = {
    "--st-log-gutter-ch": `${gutterDigits.value + 2}ch`,
  };
  if (props.heightMode === "capped" && props.maxHeight) {
    style.maxHeight = props.maxHeight;
  }
  return style;
});

function scrollToBottom(): void {
  const el = bodyEl.value;
  if (el) el.scrollTop = el.scrollHeight;
}

watch(
  () => [props.activeKey, props.lines.length, props.open] as const,
  async () => {
    if (!props.open || !props.autoScroll) return;
    await nextTick();
    scrollToBottom();
  },
  { immediate: true },
);

function onScroll(): void {
  const el = bodyEl.value;
  if (!el || !props.autoScroll || !props.showAutoScroll) return;
  if (el.scrollHeight - el.scrollTop - el.clientHeight > 32) {
    emit("update:autoScroll", false);
  }
}

function toggleAutoScroll(): void {
  const next = !props.autoScroll;
  emit("update:autoScroll", next);
  if (next) {
    void nextTick(scrollToBottom);
  }
}
</script>

<template>
  <div class="st-code-log" :class="'is-mode-' + heightMode">
    <div class="st-code-log-head">
      <span class="st-code-log-title">
        <FileText class="h-3.5 w-3.5" aria-hidden="true" />
        <span>{{ title || t("admin.liveLogs") }}</span>
        <span class="st-code-log-count">{{ t("admin.lineCount", { count: lines.length }) }}</span>
      </span>
      <span class="st-code-log-actions">
        <slot name="head-actions" />
        <button
          type="button"
          class="st-code-log-btn"
          :class="{ 'is-on': wrapLines }"
          :aria-pressed="wrapLines"
          @click="wrapLines = !wrapLines"
        >
          <WrapText class="h-3 w-3" aria-hidden="true" />
          <span>{{ t("admin.wrapLines") }}</span>
        </button>
        <button
          v-if="showAutoScroll"
          type="button"
          class="st-code-log-btn"
          :class="{ 'is-on': autoScroll }"
          :aria-pressed="autoScroll"
          @click="toggleAutoScroll"
        >
          <span>{{ t("admin.autoScroll") }}</span>
        </button>
        <button
          type="button"
          class="st-code-log-btn"
          :class="{ 'is-copied': copied }"
          :title="copied ? t('common.copied') : t('admin.copyAll')"
          :aria-label="copied ? t('common.copied') : t('admin.copyAll')"
          :disabled="lines.length === 0"
          @click="emit('copy')"
        >
          <Check v-if="copied" class="h-3 w-3" aria-hidden="true" />
          <Copy v-else class="h-3 w-3" aria-hidden="true" />
          <span>{{ copied ? t("common.copied") : t("admin.copyAll") }}</span>
        </button>
      </span>
    </div>

    <div
      ref="bodyEl"
      class="st-code-log-body"
      :class="{ 'is-wrap': wrapLines }"
      :style="bodyStyle"
      :role="live ? 'log' : undefined"
      :aria-live="live ? 'polite' : undefined"
      @scroll.passive="onScroll"
    >
      <p v-if="lines.length === 0" class="st-code-log-empty">
        {{ emptyText || t("admin.waitingLogOutput") }}
      </p>
      <div v-else class="st-code-log-rows">
        <div
          v-for="row in renderedLines"
          :key="row.num"
          class="st-code-log-row"
          :class="row.levelNorm !== 'none' ? 'is-' + row.levelNorm : ''"
        >
          <span class="st-code-log-gutter" aria-hidden="true">{{ row.num }}</span>
          <span class="st-code-log-code">
            <span v-if="row.timeLabel" class="st-tok-time">{{ row.timeLabel }}</span>
            <span
              v-if="showLevel && row.levelTag"
              class="st-code-level"
              :class="'is-' + row.levelNorm"
            >{{ row.levelTag }}</span>
            <span class="st-code-msg">
              <template v-if="row.tokens.length">
                <template v-for="(tok, ti) in row.tokens" :key="ti">
                  <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                  <template v-else>{{ tok.text }}</template>
                </template>
              </template>
              <template v-else>&nbsp;</template>
            </span>
          </span>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.st-code-log {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}

.st-code-log.is-mode-auto,
.st-code-log.is-mode-capped {
  flex: none;
}

.st-code-log-head {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
  padding: 7px 10px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11.5px;
}

.st-code-log-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-weight: 600;
  color: var(--st-ink);
}

.st-code-log-count {
  color: var(--st-ink-3);
  font-weight: 400;
  font-size: 11px;
}

.st-code-log-actions {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.st-code-log-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  margin: 0;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-family: inherit;
  font-size: 11px;
  font-weight: 500;
  line-height: 1;
  cursor: pointer;
  white-space: nowrap;
  transition:
    background-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease),
    transform 90ms ease;
}

@media (hover: hover) and (pointer: fine) {
  .st-code-log-btn:hover:not(:disabled):not(.is-on):not(.is-copied) {
    border-color: var(--st-line-2);
    background: color-mix(in srgb, var(--st-ink) 6%, var(--st-bg));
    color: var(--st-ink);
    box-shadow: 0 1px 2px rgba(15, 23, 42, 0.06);
  }
}

.st-code-log-btn:active:not(:disabled):not(.is-on):not(.is-copied) {
  border-color: var(--st-line-2);
  background: color-mix(in srgb, var(--st-ink) 11%, var(--st-bg));
  color: var(--st-ink);
  transform: translateY(0.5px) scale(0.97);
}

.st-code-log-btn.is-on {
  border-color: var(--st-brand);
  background: var(--st-brand);
  color: var(--st-brand-ink);
  font-weight: 600;
  box-shadow: 0 1px 3px color-mix(in srgb, var(--st-brand) 32%, transparent);
}

@media (hover: hover) and (pointer: fine) {
  .st-code-log-btn.is-on:hover:not(:disabled) {
    border-color: color-mix(in srgb, var(--st-brand) 86%, var(--st-ink));
    background: color-mix(in srgb, var(--st-brand) 86%, var(--st-ink));
    color: var(--st-brand-ink);
  }
}

.st-code-log-btn.is-on:active:not(:disabled) {
  border-color: color-mix(in srgb, var(--st-brand) 78%, var(--st-ink));
  background: color-mix(in srgb, var(--st-brand) 78%, var(--st-ink));
  color: var(--st-brand-ink);
  transform: translateY(0.5px) scale(0.97);
}

.st-code-log-btn.is-copied,
.st-code-log-btn.is-copied svg {
  border-color: color-mix(in srgb, var(--st-ok) 45%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
  font-weight: 600;
}

@media (hover: hover) and (pointer: fine) {
  .st-code-log-btn.is-copied:hover:not(:disabled) {
    border-color: color-mix(in srgb, var(--st-ok) 58%, var(--st-line));
    background: color-mix(in srgb, var(--st-ok) 18%, var(--st-bg));
  }
}

.st-code-log-btn.is-copied:active:not(:disabled) {
  transform: translateY(0.5px) scale(0.97);
}

.st-code-log-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.st-code-log-btn:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}

.st-code-log-body {
  flex: 1 1 0;
  min-height: 0;
  overflow: auto;
  padding: 6px 0;
  background: color-mix(in srgb, var(--st-bg-soft) 45%, var(--st-bg));
  color: var(--st-ink);
  font-family: var(--st-font-mono);
  font-size: 11.5px;
  line-height: 1.65;
  font-variant-numeric: tabular-nums;
}

.st-code-log.is-mode-auto .st-code-log-body,
.st-code-log.is-mode-capped .st-code-log-body {
  flex: none;
  min-height: auto;
}

.st-code-log-body.is-wrap {
  overflow-x: hidden;
}

.st-code-log-empty {
  margin: 0;
  padding: 8px 12px;
  color: var(--st-ink-3);
}

.st-code-log-rows {
  display: inline-flex;
  flex-direction: column;
  min-width: 100%;
}

.st-code-log-body.is-wrap .st-code-log-rows {
  display: flex;
  width: 100%;
}

.st-code-log-row {
  display: flex;
  align-items: stretch;
  min-width: 100%;
}

.st-code-log-row:hover {
  background: color-mix(in srgb, var(--st-brand-soft) 45%, transparent);
}

.st-code-log-row.is-error {
  background: color-mix(in srgb, var(--st-danger-soft) 55%, transparent);
}

.st-code-log-row.is-warn {
  background: color-mix(in srgb, var(--st-warn-soft) 45%, transparent);
}

.st-code-log-row.is-success {
  background: color-mix(in srgb, var(--st-ok-soft) 35%, transparent);
}

.st-code-log-gutter {
  position: sticky;
  left: 0;
  z-index: 1;
  flex: none;
  width: var(--st-log-gutter-ch, 4ch);
  min-width: 38px;
  padding: 0 10px 0 8px;
  border-right: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  text-align: right;
  user-select: none;
  -webkit-user-select: none;
}

.st-code-log-code {
  display: inline-flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
  min-height: 1.65em;
  flex: 1 1 auto;
  padding: 0 12px;
  white-space: pre;
}

.st-code-log-body.is-wrap .st-code-log-code {
  display: block;
  white-space: pre-wrap;
  word-break: break-word;
  overflow-wrap: anywhere;
}

.st-code-log-body.is-wrap .st-tok-time,
.st-code-log-body.is-wrap .st-code-level {
  margin-right: 8px;
}

.st-tok-time {
  flex: none;
}

.st-code-level {
  display: inline-flex;
  flex: none;
  align-items: center;
  padding: 0 5px;
  border-radius: 4px;
  font-size: 10px;
  font-weight: 600;
  line-height: 1.5;
  letter-spacing: 0.02em;
}

.st-code-level.is-info {
  background: var(--st-info-soft);
  color: var(--st-info);
}

.st-code-level.is-success {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-code-level.is-warn {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-code-level.is-error {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.st-code-msg {
  min-width: 0;
  color: var(--st-ink);
}

@media (max-width: 767px) {
  .st-code-log.is-mode-fill {
    flex: none;
  }
  .st-code-log.is-mode-fill .st-code-log-body {
    flex: none;
    height: clamp(320px, 46dvh, 460px);
    min-height: 280px;
  }
}

@media (prefers-reduced-motion: reduce) {
  .st-code-log-btn {
    transition: none;
    transform: none !important;
  }
}

@media (max-width: 639px) {
  .st-code-log-btn {
    min-height: 30px;
    padding: 0 9px;
  }
}
</style>
