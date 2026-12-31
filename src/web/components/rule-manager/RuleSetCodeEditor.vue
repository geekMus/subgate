<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleSetBehavior, RuleSetIssue } from "@shared/types";
import {
  Check,
  Copy,
  FileCode2,
  Maximize2,
  Minimize2,
  ShieldCheck,
  Sparkles,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { copyToClipboard } from "../../clipboard";
import { useCopyFeedback } from "../../composables/useCopyFeedback";
import { tokenizeRuleSetLine } from "../ui/logCodeHighlight";

const HIGHLIGHT_LINE_LIMIT = 2500;
const LINE_HEIGHT_PX = 21;
const STAGE_PAD_Y_PX = 10;

const props = withDefaults(
  defineProps<{
    modelValue: string;
    behavior: RuleSetBehavior;
    issues?: readonly RuleSetIssue[];
    placeholder?: string;
    validating?: boolean;
    disabled?: boolean;
    title?: string;
    fillHeight?: boolean;
  }>(),
  {
    issues: () => [],
    placeholder: "",
    validating: false,
    disabled: false,
    title: "",
    fillHeight: false,
  },
);

const emit = defineEmits<{
  "update:modelValue": [value: string];
  dedupe: [];
  validate: [];
  "copy-error": [];
}>();

const textareaEl = ref<HTMLTextAreaElement | null>(null);
const backdropEl = ref<HTMLElement | null>(null);
const gutterEl = ref<HTMLElement | null>(null);
const expanded = ref(false);
const activeLine = ref(1);
const activeCol = ref(1);
const { isCopied, markCopied } = useCopyFeedback();

const normalizedLines = computed(() => {
  const raw = (props.modelValue || "").replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  return raw.split("\n");
});

const totalLines = computed(() => normalizedLines.value.length);

const validEntryCount = computed(() => {
  let count = 0;
  for (const line of normalizedLines.value) {
    const trimmed = line.trim();
    if (
      !trimmed ||
      trimmed.startsWith("#") ||
      trimmed.startsWith(";") ||
      trimmed.startsWith("//")
    ) {
      continue;
    }
    count += 1;
  }
  return count;
});

const isLargeFile = computed(() => totalLines.value > HIGHLIGHT_LINE_LIMIT);

const issueByLine = computed(() => {
  const map = new Map<number, string>();
  for (const iss of props.issues) {
    if (iss.line <= 0) continue;
    const prev = map.get(iss.line);
    map.set(iss.line, prev ? `${prev}; ${iss.message}` : iss.message);
  }
  return map;
});

const renderedLines = computed(() => {
  if (isLargeFile.value) return [];
  return normalizedLines.value.map((line, index) => ({
    lineNum: index + 1,
    hasError: issueByLine.value.has(index + 1),
    tokens: tokenizeRuleSetLine(line, props.behavior),
  }));
});

const gutterDigits = computed(() => Math.max(2, String(totalLines.value).length));

const behaviorBadge = computed(() => {
  if (props.behavior === "domain") return "DOMAIN";
  if (props.behavior === "ipcidr") return "IP-CIDR";
  return "CLASSICAL";
});

const syntaxHint = computed(() => {
  if (props.behavior === "domain") return "+.example.com | exact.example.com";
  if (props.behavior === "ipcidr") return "192.0.2.0/24 | 2001:db8::/32";
  return "DOMAIN-SUFFIX,example.com | IP-CIDR,192.0.2.0/24,no-resolve";
});

function syncScroll(): void {
  const ta = textareaEl.value;
  if (!ta) return;
  if (backdropEl.value) {
    backdropEl.value.scrollTop = ta.scrollTop;
    backdropEl.value.scrollLeft = ta.scrollLeft;
  }
  if (gutterEl.value) {
    gutterEl.value.scrollTop = ta.scrollTop;
  }
}

function updateCursor(): void {
  const ta = textareaEl.value;
  if (!ta) return;
  const pos = ta.selectionStart ?? 0;
  const before = ta.value.slice(0, pos);
  const parts = before.split("\n");
  activeLine.value = parts.length;
  activeCol.value = (parts[parts.length - 1]?.length ?? 0) + 1;
}

function onInput(event: Event): void {
  const ta = event.target as HTMLTextAreaElement;
  emit("update:modelValue", ta.value);
  updateCursor();
  syncScroll();
}

function toggleCommentLines(event: KeyboardEvent): void {
  const mod = event.metaKey || event.ctrlKey;
  if (!mod || event.key !== "/" || props.disabled) return;
  const ta = textareaEl.value;
  if (!ta) return;
  event.preventDefault();
  const value = ta.value;
  const selStart = ta.selectionStart ?? 0;
  const selEnd = ta.selectionEnd ?? selStart;
  const lineStart = value.lastIndexOf("\n", Math.max(0, selStart - 1)) + 1;
  const rawEndIdx = value.indexOf("\n", selEnd);
  const lineEnd = rawEndIdx === -1 ? value.length : rawEndIdx;
  const block = value.slice(lineStart, lineEnd);
  const lines = block.split("\n");
  const nonEmpty = lines.filter((line) => line.trim().length > 0);
  const allCommented =
    nonEmpty.length > 0 && nonEmpty.every((line) => line.trimStart().startsWith("#"));
  const transformed = lines.map((line) => {
    if (!line.trim()) return line;
    if (allCommented) {
      return line.replace(/^(\s*)#\s?/, "$1");
    }
    return `# ${line}`;
  });
  const nextBlock = transformed.join("\n");
  const nextValue = value.slice(0, lineStart) + nextBlock + value.slice(lineEnd);
  emit("update:modelValue", nextValue);
  requestAnimationFrame(() => {
    if (!textareaEl.value) return;
    textareaEl.value.setSelectionRange(lineStart, lineStart + nextBlock.length);
    updateCursor();
    syncScroll();
  });
}

async function handleCopy(): Promise<void> {
  if (!props.modelValue) return;
  try {
    await copyToClipboard(props.modelValue);
    markCopied("ruleset-editor");
  } catch {
    emit("copy-error");
  }
}

/**
 * Scroll editor viewport to a 1-indexed line WITHOUT calling `.focus()`,
 * obeying the mobile no-autofocus / no-keyboard-popup rule.
 */
function scrollToLine(line: number): void {
  const ta = textareaEl.value;
  if (!ta || !Number.isFinite(line) || line < 1) return;
  const target = Math.max(1, Math.min(totalLines.value, Math.floor(line)));
  activeLine.value = target;
  const targetTop = Math.max(
    0,
    (target - 1) * LINE_HEIGHT_PX + STAGE_PAD_Y_PX - Math.floor(ta.clientHeight / 3),
  );
  ta.scrollTop = targetTop;
  syncScroll();
}

watch(
  () => props.modelValue,
  () => {
    if (activeLine.value > totalLines.value) {
      activeLine.value = totalLines.value;
    }
  },
);

defineExpose({ scrollToLine });
</script>

<template>
  <div
    class="sg-ce"
    :class="{ 'is-expanded': expanded, 'is-plain': isLargeFile, 'is-fill': fillHeight }"
    :style="{ '--sg-ce-gutter-ch': `${gutterDigits + 2}ch` }"
  >
    <div class="sg-ce-head">
      <span class="sg-ce-title">
        <FileCode2 class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        <span class="sg-ce-title-text">{{ title || t("rules.ruleSetContent") }}</span>
        <span class="sg-ce-lang">{{ behaviorBadge }}</span>
        <span class="sg-ce-count">
          {{ t("rules.ruleSetEditorLines", { total: totalLines, rules: validEntryCount }) }}
        </span>
      </span>
      <span class="sg-ce-actions">
        <button
          type="button"
          class="sg-ce-btn"
          :disabled="disabled || !modelValue"
          @click="emit('dedupe')"
        >
          <Sparkles class="h-3 w-3" aria-hidden="true" />
          <span>{{ t("rules.dedupeLines") }}</span>
        </button>
        <button
          type="button"
          class="sg-ce-btn"
          :disabled="disabled || validating"
          @click="emit('validate')"
        >
          <ShieldCheck class="h-3 w-3" aria-hidden="true" />
          <span>{{ validating ? t("ruleHistory.validating") : t("rules.validateContent") }}</span>
        </button>
        <button
          type="button"
          class="sg-ce-btn"
          :class="{ 'is-copied': isCopied('ruleset-editor') }"
          :disabled="!modelValue"
          :title="isCopied('ruleset-editor') ? t('common.copied') : t('common.copy')"
          :aria-label="isCopied('ruleset-editor') ? t('common.copied') : t('common.copy')"
          @click="handleCopy"
        >
          <Check v-if="isCopied('ruleset-editor')" class="h-3 w-3" aria-hidden="true" />
          <Copy v-else class="h-3 w-3" aria-hidden="true" />
          <span>{{ isCopied("ruleset-editor") ? t("common.copied") : t("common.copy") }}</span>
        </button>
        <button
          type="button"
          class="sg-ce-btn"
          :class="{ 'is-on': expanded }"
          :aria-pressed="expanded"
          :title="expanded ? t('rules.ruleSetEditorCollapse') : t('rules.ruleSetEditorExpand')"
          :aria-label="expanded ? t('rules.ruleSetEditorCollapse') : t('rules.ruleSetEditorExpand')"
          @click="expanded = !expanded"
        >
          <Minimize2 v-if="expanded" class="h-3 w-3" aria-hidden="true" />
          <Maximize2 v-else class="h-3 w-3" aria-hidden="true" />
        </button>
      </span>
    </div>

    <div v-if="isLargeFile" class="sg-ce-notice">
      {{ t("rules.ruleSetEditorLargeHint") }}
    </div>

    <div class="sg-ce-body">
      <div ref="gutterEl" class="sg-ce-gutter" aria-hidden="true">
        <div
          v-for="n in totalLines"
          :key="n"
          class="sg-ce-gutter-row"
          :class="{
            'is-active': n === activeLine,
            'is-error': issueByLine.has(n),
          }"
          :title="issueByLine.get(n) || undefined"
        >
          <span v-if="issueByLine.has(n)" class="sg-ce-err-dot" />
          <span class="sg-ce-gutter-num">{{ n }}</span>
        </div>
      </div>

      <div class="sg-ce-stage">
        <pre
          v-if="!isLargeFile"
          ref="backdropEl"
          class="sg-ce-backdrop"
          aria-hidden="true"
        ><div
          v-for="row in renderedLines"
          :key="row.lineNum"
          class="sg-ce-line"
          :class="{
            'is-active': row.lineNum === activeLine,
            'is-error': row.hasError,
          }"
        ><template v-if="row.tokens.length"><template v-for="(tok, ti) in row.tokens" :key="ti"><span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span><template v-else>{{ tok.text }}</template></template></template><template v-else>&nbsp;</template></div></pre>

        <textarea
          ref="textareaEl"
          class="sg-ce-input"
          :value="modelValue"
          :placeholder="placeholder"
          :disabled="disabled"
          spellcheck="false"
          autocapitalize="off"
          autocomplete="off"
          autocorrect="off"
          wrap="off"
          :aria-label="title || t('rules.ruleSetContent')"
          @input="onInput"
          @scroll="syncScroll"
          @click="updateCursor"
          @keyup="updateCursor"
          @select="updateCursor"
          @keydown="toggleCommentLines"
        />
      </div>
    </div>

    <div class="sg-ce-foot">
      <span class="sg-ce-foot-left mono">
        <span>{{ t("rules.ruleSetEditorCursor", { line: activeLine, col: activeCol }) }}</span>
        <span class="sg-ce-foot-sep" aria-hidden="true">·</span>
        <span class="sg-ce-foot-shortcut">{{ t("rules.ruleSetEditorShortcut") }}</span>
      </span>
      <span class="sg-ce-foot-hint mono" :title="syntaxHint">{{ syntaxHint }}</span>
    </div>
  </div>
</template>

<style scoped>
.sg-ce {
  display: flex;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  transition: border-color var(--st-t-fast) var(--st-ease), box-shadow var(--st-t-fast) var(--st-ease);
}

.sg-ce:focus-within {
  border-color: var(--st-brand);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--st-brand) 16%, transparent);
}

.sg-ce-head {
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

.sg-ce-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-weight: 600;
  color: var(--st-ink);
}

.sg-ce-title-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-ce-lang {
  display: inline-flex;
  flex: none;
  align-items: center;
  padding: 0 5px;
  border: 1px solid var(--st-line);
  border-radius: 4px;
  background: var(--st-bg);
  color: var(--st-brand-text);
  font-family: var(--st-font-mono);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.5;
  text-transform: uppercase;
}

.sg-ce-count {
  flex: none;
  color: var(--st-ink-3);
  font-weight: 400;
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.sg-ce-actions {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-ce-btn {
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
    border-color var(--st-t-fast) var(--st-ease);
}

@media (hover: hover) and (pointer: fine) {
  .sg-ce-btn:hover:not(:disabled):not(.is-on):not(.is-copied) {
    border-color: var(--st-line-2);
    background: color-mix(in srgb, var(--st-ink) 6%, var(--st-bg));
    color: var(--st-ink);
  }
}

.sg-ce-btn.is-on {
  border-color: var(--st-brand);
  background: var(--st-brand);
  color: var(--st-brand-ink);
}

.sg-ce-btn.is-copied,
.sg-ce-btn.is-copied svg {
  border-color: color-mix(in srgb, var(--st-ok) 45%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
  font-weight: 600;
}

.sg-ce-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.sg-ce-notice {
  padding: 5px 10px;
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-warn-soft) 70%, var(--st-bg));
  color: var(--st-warn);
  font-size: 11.5px;
}

.sg-ce-body {
  position: relative;
  display: flex;
  height: 280px;
  min-height: 200px;
  overflow: hidden;
  background: color-mix(in srgb, var(--st-bg-soft) 36%, var(--st-bg));
}

.sg-ce.is-expanded .sg-ce-body {
  height: 440px;
}

@media (min-width: 640px) and (min-height: 580px) {
  .sg-ce.is-fill {
    flex: 1 1 auto;
    min-height: 220px;
  }

  .sg-ce.is-fill .sg-ce-body {
    flex: 1 1 0;
    height: auto;
    min-height: 180px;
  }
}

.sg-ce-gutter {
  flex: none;
  width: var(--sg-ce-gutter-ch, 4ch);
  min-width: 42px;
  overflow: hidden;
  padding: 10px 0;
  border-right: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 12.5px;
  line-height: 21px;
  font-variant-numeric: tabular-nums;
  text-align: right;
  user-select: none;
  -webkit-user-select: none;
}

.sg-ce-gutter-row {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 4px;
  height: 21px;
  padding: 0 8px 0 6px;
}

.sg-ce-gutter-row.is-active {
  background: color-mix(in srgb, var(--st-brand-soft) 72%, transparent);
  color: var(--st-brand-text);
  font-weight: 600;
}

.sg-ce-gutter-row.is-error {
  background: color-mix(in srgb, var(--st-danger-soft) 85%, transparent);
  color: var(--st-danger);
  font-weight: 600;
}

.sg-ce-err-dot {
  width: 5px;
  height: 5px;
  border-radius: 999px;
  background: var(--st-danger);
  flex: none;
}

.sg-ce-stage {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  height: 100%;
  overflow: hidden;
}

.sg-ce .sg-ce-stage pre.sg-ce-backdrop,
.sg-ce .sg-ce-stage textarea.sg-ce-input {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  margin: 0;
  padding: 10px 14px;
  border: 0;
  outline: 0;
  font-family: var(--st-font-mono);
  font-size: 12.5px;
  line-height: 21px;
  letter-spacing: 0;
  tab-size: 2;
  white-space: pre;
  overflow-wrap: normal;
  word-break: normal;
  box-sizing: border-box;
  font-variant-numeric: tabular-nums;
}

.sg-ce .sg-ce-stage pre.sg-ce-backdrop {
  overflow: hidden;
  pointer-events: none;
  color: var(--st-ink);
  background: transparent;
  font-synthesis: none;
  -webkit-font-smoothing: antialiased;
}

.sg-ce-backdrop :deep(.st-tok-comment) {
  color: #527262;
  font-style: normal;
  font-weight: 400;
}

:global(.dark) .sg-ce-backdrop :deep(.st-tok-comment) {
  color: #8fb39e;
}

.sg-ce-line {
  height: 21px;
  min-width: max-content;
}

.sg-ce-line.is-active {
  margin: 0 -14px;
  padding: 0 14px;
  background: color-mix(in srgb, var(--st-brand-soft) 45%, transparent);
}

.sg-ce-line.is-error {
  margin: 0 -14px;
  padding: 0 14px;
  background: color-mix(in srgb, var(--st-danger-soft) 62%, transparent);
}

.sg-ce-input {
  overflow: auto;
  resize: none;
  background: transparent;
  color: transparent;
  -webkit-text-fill-color: transparent;
  caret-color: var(--st-brand);
}

.sg-ce-input::placeholder {
  color: var(--st-ink-3);
  -webkit-text-fill-color: var(--st-ink-3);
  opacity: 0.65;
}

.sg-ce-input::selection {
  background: color-mix(in srgb, var(--st-brand) 28%, transparent);
}

.sg-ce.is-plain .sg-ce-input {
  color: var(--st-ink);
  -webkit-text-fill-color: var(--st-ink);
}

.sg-ce-foot {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 12px;
  padding: 5px 10px;
  border-top: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11px;
}

.sg-ce-foot-left {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-variant-numeric: tabular-nums;
}

.sg-ce-foot-hint {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  opacity: 0.85;
}

@media (max-width: 639px) {
  .sg-ce-body {
    height: 250px;
  }

  .sg-ce.is-expanded .sg-ce-body {
    height: 360px;
  }

  .sg-ce-btn {
    min-height: 30px;
    padding: 0 9px;
  }

  .sg-ce-foot-shortcut,
  .sg-ce-foot-sep {
    display: none;
  }
}

@media (prefers-reduced-motion: reduce) {
  .sg-ce,
  .sg-ce-btn {
    transition: none;
  }
}
</style>
