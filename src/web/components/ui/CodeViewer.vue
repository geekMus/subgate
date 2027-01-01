<script setup lang="ts">
import { t } from "@shared/i18n";
import { Check, Copy, FileCode2, WrapText } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { copyToClipboard } from "../../clipboard";
import { useCopyFeedback } from "../../composables/useCopyFeedback";
import {
  tokenizeByLanguage,
  type CodeLanguage,
  type CodeToken,
} from "./logCodeHighlight";

export interface CodeViewerLine {
  kind?: "normal" | "error" | "warn" | "success" | "add" | "del" | "ellipsis";
  text: string;
  oldNum?: number | null;
  newNum?: number | null;
}

const props = withDefaults(
  defineProps<{
    code?: string;
    lines?: readonly CodeViewerLine[];
    language?: CodeLanguage;
    title?: string;
    langBadge?: string;
    emptyText?: string;
    showHeader?: boolean;
    showLineNumbers?: boolean;
    highlightLineLimit?: number;
    showWrapToggle?: boolean;
    showCopy?: boolean;
    wrapDefault?: boolean;
    heightMode?: "fill" | "auto" | "capped";
    maxHeight?: string;
    tone?: "default" | "error";
    diffMode?: boolean;
    copyText?: string;
    copied?: boolean;
    externalCopy?: boolean;
    hideCount?: boolean;
    copyLabel?: string;
  }>(),
  {
    code: "",
    lines: undefined,
    language: "plain",
    title: "",
    langBadge: "",
    emptyText: "",
    showHeader: true,
    showLineNumbers: true,
    highlightLineLimit: 0,
    showWrapToggle: true,
    showCopy: true,
    wrapDefault: false,
    heightMode: "fill",
    maxHeight: "",
    tone: "default",
    diffMode: false,
    copyText: "",
    copied: false,
    externalCopy: false,
    hideCount: false,
    copyLabel: "",
  },
);

const emit = defineEmits<{
  copy: [];
  copied: [];
  "copy-error": [];
}>();

const { isCopied, markCopied } = useCopyFeedback();
const INTERNAL_COPY_KEY = "code-viewer";
const wrapLines = ref(props.wrapDefault);

watch(
  () => props.wrapDefault,
  (val) => {
    wrapLines.value = val;
  },
);

const isCopyActive = computed(() =>
  props.externalCopy ? props.copied : isCopied(INTERNAL_COPY_KEY),
);

const normalizedLines = computed<CodeViewerLine[]>(() => {
  if (props.lines) return [...props.lines];
  if (!props.code) return [];
  const raw = props.code.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  return raw.split("\n").map((text) => ({ kind: "normal", text }));
});

interface RenderedCodeLine {
  index: number;
  lineNum: number;
  oldNum: number | null;
  newNum: number | null;
  kind: NonNullable<CodeViewerLine["kind"]>;
  text: string;
  tokens: CodeToken[];
}

const renderedLines = computed<RenderedCodeLine[]>(() =>
  normalizedLines.value.map((line, index) => ({
    index,
    lineNum: index + 1,
    oldNum: line.oldNum ?? null,
    newNum: line.newNum ?? null,
    kind: line.kind ?? "normal",
    text: line.text,
    tokens:
      line.kind === "ellipsis"
        ? []
        : tokenizeByLanguage(line.text, props.language),
  })),
);

const codeLineCount = computed(() =>
  props.lines
    ? props.lines.filter((line) => line.kind !== "ellipsis").length
    : normalizedLines.value.length,
);
// A large inline export can contain tens of thousands of lines. Render it as one text node.
const plainText = computed(() =>
  !props.lines && props.highlightLineLimit > 0 && codeLineCount.value > props.highlightLineLimit,
);

const gutterDigits = computed(() => {
  if (props.diffMode) {
    let maxNum = 1;
    for (const line of normalizedLines.value) {
      if (line.oldNum && line.oldNum > maxNum) maxNum = line.oldNum;
      if (line.newNum && line.newNum > maxNum) maxNum = line.newNum;
    }
    return Math.max(2, String(maxNum).length);
  }
  return Math.max(2, String(normalizedLines.value.length || 1).length);
});

const bodyStyle = computed(() => {
  const style: Record<string, string> = {
    "--st-cv-gutter-ch": `${gutterDigits.value + 1.5}ch`,
  };
  if (props.heightMode === "capped" && props.maxHeight) {
    style.maxHeight = props.maxHeight;
  }
  return style;
});

const resolvedCopyText = computed(() => {
  if (props.copyText) return props.copyText;
  if (props.code && !props.lines) return props.code;
  return normalizedLines.value
    .filter((line) => line.kind !== "ellipsis")
    .map((line) => {
      if (props.diffMode) {
        const sign = line.kind === "add" ? "+" : line.kind === "del" ? "-" : " ";
        return `${sign}${line.text}`;
      }
      return line.text;
    })
    .join("\n");
});

async function handleCopy(): Promise<void> {
  if (props.externalCopy) {
    emit("copy");
    return;
  }
  const text = resolvedCopyText.value;
  if (!text) return;
  try {
    await copyToClipboard(text);
    markCopied(INTERNAL_COPY_KEY);
    emit("copied");
  } catch {
    emit("copy-error");
  }
}

function rowClass(kind: NonNullable<CodeViewerLine["kind"]>): string {
  if (kind === "error") return "is-error";
  if (kind === "warn") return "is-warn";
  if (kind === "success") return "is-success";
  if (kind === "add") return "is-diff-add";
  if (kind === "del") return "is-diff-del";
  return "";
}
</script>

<template>
  <div
    class="st-cv"
    :class="['is-mode-' + heightMode, { 'is-tone-error': tone === 'error', 'is-diff': diffMode }]"
  >
    <div v-if="showHeader" class="st-cv-head">
      <span class="st-cv-title">
        <slot name="icon">
          <FileCode2 class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        </slot>
        <span class="st-cv-title-text">{{ title }}</span>
        <span v-if="langBadge" class="st-cv-lang">{{ langBadge }}</span>
        <span v-if="!hideCount && codeLineCount > 0" class="st-cv-count">
          {{ t("admin.lineCount", { count: codeLineCount }) }}
        </span>
      </span>
      <span class="st-cv-actions">
        <slot name="head-actions" />
        <button
          v-if="showWrapToggle"
          type="button"
          class="st-cv-btn"
          :class="{ 'is-on': wrapLines }"
          :title="t('admin.wrapLines')"
          :aria-label="t('admin.wrapLines')"
          :aria-pressed="wrapLines"
          @click="wrapLines = !wrapLines"
        >
          <WrapText class="h-3 w-3" aria-hidden="true" />
          <span>{{ t("admin.wrapLines") }}</span>
        </button>
        <button
          v-if="showCopy"
          type="button"
          class="st-cv-btn"
          :class="{ 'is-copied': isCopyActive }"
          :title="isCopyActive ? t('common.copied') : (copyLabel || t('common.copy'))"
          :aria-label="isCopyActive ? t('common.copied') : (copyLabel || t('common.copy'))"
          :disabled="!resolvedCopyText"
          @click="handleCopy"
        >
          <Check v-if="isCopyActive" class="h-3 w-3" aria-hidden="true" />
          <Copy v-else class="h-3 w-3" aria-hidden="true" />
          <span>{{ isCopyActive ? t("common.copied") : (copyLabel || t("common.copy")) }}</span>
        </button>
      </span>
    </div>

    <div v-if="$slots.subhead" class="st-cv-subhead">
      <slot name="subhead" />
    </div>

    <div
      class="st-cv-body"
      :class="{ 'is-wrap': wrapLines }"
      :style="bodyStyle"
    >
      <pre v-if="plainText" class="st-cv-code mono">{{ code }}</pre>
      <p v-else-if="renderedLines.length === 0" class="st-cv-empty">
        {{ emptyText || t("admin.noContent") }}
      </p>
      <div v-else class="st-cv-rows">
        <template v-for="row in renderedLines" :key="row.index">
          <div v-if="row.kind === 'ellipsis'" class="st-cv-ellipsis">
            {{ row.text }}
          </div>
          <div v-else class="st-cv-row" :class="rowClass(row.kind)">
            <template v-if="diffMode">
              <span class="st-cv-diff-gutter" aria-hidden="true">
                <span class="st-cv-diff-num">{{ row.oldNum ?? "" }}</span>
                <span class="st-cv-diff-num">{{ row.newNum ?? "" }}</span>
                <span class="st-cv-diff-sign">{{ row.kind === "add" ? "+" : row.kind === "del" ? "-" : " " }}</span>
              </span>
            </template>
            <span v-else-if="showLineNumbers" class="st-cv-gutter" aria-hidden="true">
              {{ row.lineNum }}
            </span>
            <span class="st-cv-code">
              <template v-if="row.tokens.length">
                <template v-for="(tok, ti) in row.tokens" :key="ti">
                  <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                  <template v-else>{{ tok.text }}</template>
                </template>
              </template>
              <template v-else>&nbsp;</template>
            </span>
          </div>
        </template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.st-cv {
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

.st-cv.is-mode-auto,
.st-cv.is-mode-capped {
  flex: none;
}

.st-cv.is-tone-error {
  border-color: color-mix(in srgb, var(--st-danger) 32%, var(--st-line));
}

.st-cv-head {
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

.st-cv.is-tone-error .st-cv-head {
  border-bottom-color: color-mix(in srgb, var(--st-danger) 24%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger-soft) 72%, var(--st-bg-soft));
  color: var(--st-danger);
}

.st-cv-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-weight: 600;
  color: var(--st-ink);
}

.st-cv.is-tone-error .st-cv-title {
  color: var(--st-danger);
}

.st-cv-title-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-cv-lang {
  display: inline-flex;
  flex: none;
  align-items: center;
  padding: 0 5px;
  border: 1px solid var(--st-line);
  border-radius: 4px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.5;
  text-transform: uppercase;
}

.st-cv-count {
  flex: none;
  color: var(--st-ink-3);
  font-weight: 400;
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.st-cv-actions {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.st-cv-btn {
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
  .st-cv-btn:hover:not(:disabled):not(.is-on):not(.is-copied) {
    border-color: var(--st-line-2);
    background: color-mix(in srgb, var(--st-ink) 6%, var(--st-bg));
    color: var(--st-ink);
    box-shadow: 0 1px 2px rgba(15, 23, 42, 0.06);
  }
}

.st-cv-btn:active:not(:disabled):not(.is-on):not(.is-copied) {
  border-color: var(--st-line-2);
  background: color-mix(in srgb, var(--st-ink) 11%, var(--st-bg));
  color: var(--st-ink);
  transform: translateY(0.5px) scale(0.97);
}

.st-cv-btn.is-on {
  border-color: var(--st-brand);
  background: var(--st-brand);
  color: var(--st-brand-ink);
  font-weight: 600;
  box-shadow: 0 1px 3px color-mix(in srgb, var(--st-brand) 32%, transparent);
}

@media (hover: hover) and (pointer: fine) {
  .st-cv-btn.is-on:hover:not(:disabled) {
    border-color: color-mix(in srgb, var(--st-brand) 86%, var(--st-ink));
    background: color-mix(in srgb, var(--st-brand) 86%, var(--st-ink));
    color: var(--st-brand-ink);
  }
}

.st-cv-btn.is-on:active:not(:disabled) {
  border-color: color-mix(in srgb, var(--st-brand) 78%, var(--st-ink));
  background: color-mix(in srgb, var(--st-brand) 78%, var(--st-ink));
  color: var(--st-brand-ink);
  transform: translateY(0.5px) scale(0.97);
}

.st-cv-btn.is-copied,
.st-cv-btn.is-copied svg {
  border-color: color-mix(in srgb, var(--st-ok) 45%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
  font-weight: 600;
}

@media (hover: hover) and (pointer: fine) {
  .st-cv-btn.is-copied:hover:not(:disabled) {
    border-color: color-mix(in srgb, var(--st-ok) 58%, var(--st-line));
    background: color-mix(in srgb, var(--st-ok) 18%, var(--st-bg));
  }
}

.st-cv-btn.is-copied:active:not(:disabled) {
  transform: translateY(0.5px) scale(0.97);
}

.st-cv-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.st-cv-btn:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 1px;
}

.st-cv-subhead {
  flex: none;
  padding: 6px 10px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
  font-size: 11.5px;
}

.st-cv-body {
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

.st-cv.is-mode-auto .st-cv-body,
.st-cv.is-mode-capped .st-cv-body {
  flex: none;
  min-height: auto;
}

.st-cv.is-tone-error .st-cv-body {
  background: color-mix(in srgb, var(--st-danger-soft) 45%, var(--st-bg));
}

.st-cv-body.is-wrap {
  overflow-x: hidden;
}

.st-cv-empty {
  margin: 0;
  padding: 8px 12px;
  color: var(--st-ink-3);
}

.st-cv-rows {
  display: inline-flex;
  flex-direction: column;
  min-width: 100%;
}

.st-cv-body.is-wrap .st-cv-rows {
  display: flex;
  width: 100%;
}

.st-cv-row {
  display: flex;
  align-items: stretch;
  min-width: 100%;
}

.st-cv-row:hover {
  background: color-mix(in srgb, var(--st-brand-soft) 45%, transparent);
}

.st-cv-row.is-error {
  background: color-mix(in srgb, var(--st-danger-soft) 55%, transparent);
}

.st-cv-row.is-warn {
  background: color-mix(in srgb, var(--st-warn-soft) 45%, transparent);
}

.st-cv-row.is-success {
  background: color-mix(in srgb, var(--st-ok-soft) 35%, transparent);
}

.st-cv-row.is-diff-add {
  background: color-mix(in srgb, var(--st-ok-soft) 68%, transparent);
}

.st-cv-row.is-diff-del {
  background: color-mix(in srgb, var(--st-danger-soft) 68%, transparent);
}

.st-cv-gutter {
  position: sticky;
  left: 0;
  z-index: 1;
  flex: none;
  width: var(--st-cv-gutter-ch, 4ch);
  min-width: 38px;
  padding: 0 9px 0 8px;
  border-right: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  text-align: right;
  user-select: none;
  -webkit-user-select: none;
}

.st-cv-diff-gutter {
  position: sticky;
  left: 0;
  z-index: 1;
  display: inline-flex;
  flex: none;
  align-items: flex-start;
  border-right: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  user-select: none;
  -webkit-user-select: none;
}

.st-cv-row.is-diff-add .st-cv-diff-gutter {
  background: color-mix(in srgb, var(--st-ok-soft) 82%, var(--st-bg));
  color: var(--st-ok);
}

.st-cv-row.is-diff-del .st-cv-diff-gutter {
  background: color-mix(in srgb, var(--st-danger-soft) 82%, var(--st-bg));
  color: var(--st-danger);
}

.st-cv-diff-num {
  width: var(--st-cv-gutter-ch, 3.5ch);
  min-width: 30px;
  padding: 0 6px;
  text-align: right;
  opacity: 0.85;
}

.st-cv-diff-sign {
  width: 18px;
  text-align: center;
  font-weight: 700;
}

.st-cv-ellipsis {
  padding: 3px 12px;
  border-top: 1px dashed var(--st-line);
  border-bottom: 1px dashed var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11px;
  text-align: center;
  user-select: none;
}

.st-cv-code {
  min-width: 0;
  min-height: 1.65em;
  flex: 1 1 auto;
  padding: 0 12px;
  white-space: pre;
}

.st-cv-body.is-wrap .st-cv-code {
  white-space: pre-wrap;
  word-break: break-word;
  overflow-wrap: anywhere;
}

@media (prefers-reduced-motion: reduce) {
  .st-cv-btn {
    transition: none;
    transform: none !important;
  }
}

@media (max-width: 639px) {
  .st-cv-btn {
    min-height: 30px;
    padding: 0 9px;
  }
}
</style>
