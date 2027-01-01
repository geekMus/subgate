<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleEntrySpec, RuleIssue, RuleSetSummary } from "@shared/types";
import { ArrowRight, Check, ChevronDown, Copy, GripVertical, Lock, Pencil, Trash2 } from "lucide-vue-next";
import { computed } from "vue";
import { ruleIssueText, ruleTargetLabel } from "../../ruleCenterUi";
import { isFinalEntry } from "../../ruleGroups";

const props = defineProps<{
  entry: RuleEntrySpec;
  position: number;
  local?: RuleSetSummary;
  file: string;
  copied: boolean;
  selected: boolean;
  targetOpen: boolean;
  disabled: boolean;
  issue?: RuleIssue;
}>();
const emit = defineEmits<{
  drag: [event: PointerEvent];
  select: [];
  editSet: [];
  copyUrl: [url: string];
  openTarget: [event: MouseEvent];
  update: [patch: Partial<RuleEntrySpec>];
  validate: [];
  remove: [];
}>();

const isLocal = computed(() => props.entry.kind === "ruleset");
const isRemote = computed(() => props.entry.kind === "url");
const fieldLabel = computed(() => isRemote.value ? t("ruleEditor.rulesetUrl") : t("ruleEditor.ruleMatchValue"));
const target = computed(() => ruleTargetLabel(props.entry.target || "DIRECT"));

function onValueBlur(event: FocusEvent) {
  const input = event.target as HTMLInputElement;
  input.scrollLeft = 0;
  const next = event.relatedTarget as HTMLElement | null;
  if (next?.closest(".sg-rule-del-btn")) return;
  if (next?.closest(".sg-target-trigger") && !input.value.trim()) return;
  emit("validate");
}
</script>

<template>
  <article
    class="sg-rule-card"
    :class="{
      'is-disabled': !entry.enabled,
      'is-selected': selected,
      'is-inline': !isLocal && !isRemote,
      'is-readonly': disabled,
      'is-invalid': issue?.severity === 'error',
    }"
  >
    <div class="sg-row-controls">
      <span
        v-if="!disabled"
        class="sg-drag-handle"
        :title="t('admin.dragReorder')"
        :aria-label="t('admin.dragReorder')"
        @pointerdown="emit('drag', $event)"
      >
        <GripVertical class="h-4 w-4" />
      </span>
      <label class="sg-rule-number">
        <input
          v-if="!disabled"
          type="checkbox"
          class="sg-row-check"
          :checked="selected"
          :aria-label="t('ruleEditor.selectRuleIndex', { index: position })"
          @change="emit('select')"
        />
        <span class="sg-entry-index">{{ position }}</span>
      </label>
    </div>

    <div class="sg-rule-card-top">
      <template v-if="isLocal">
        <span class="sg-badge sg-badge--localset">{{ t("rules.localRuleSetTag") }}</span>
        <button
          type="button"
          class="sg-local-name"
          :class="{ 'is-missing': !local }"
          :disabled="disabled"
          :title="local?.name || entry.value"
          :aria-label="t('ruleEditor.changeLocalSet', { name: local?.name || entry.value })"
          aria-haspopup="dialog"
          @click="emit('editSet')"
        >
          <span class="sg-entry-summary truncate">{{ local?.name || entry.value || t("ruleEditor.selectLocalSet") }}</span>
          <ChevronDown v-if="!disabled" class="h-3.5 w-3.5 shrink-0" />
        </button>
      </template>
      <template v-else-if="isRemote">
        <span class="sg-badge sg-badge--url">{{ t("ruleEditor.remoteRuleset") }}</span>
        <span class="sg-entry-summary truncate" :title="file">{{ file }}</span>
      </template>
      <span v-else class="sg-badge sg-badge--inline" :class="{ 'is-final': isFinalEntry(entry) }">
        {{ isFinalEntry(entry) ? t("admin.fallbackRule") : t("ruleEditor.inline") }}
      </span>
    </div>

    <div v-if="isLocal" class="sg-rule-value">
      <span v-if="!local" class="sg-value-error">{{ t("rules.ruleSetMissing") }}</span>
      <span v-else-if="!local.iniUrl" class="sg-value-error">{{ t("rules.publicAddressUnavailable") }}</span>
      <button
        v-else
        type="button"
        class="sg-local-url"
        :class="{ 'is-copied': copied }"
        :title="local.iniUrl"
        :aria-label="[copied ? t('common.copied') : t('admin.copyUrl'), local.iniUrl].join(' ')"
        @click="emit('copyUrl', local.iniUrl)"
      >
        <span v-if="!local.publicEnabled" class="sg-local-private">
          <Lock class="h-3 w-3" />{{ t("rules.linkDisabled") }}
        </span>
        <span class="mono sg-local-address">{{ local.iniUrl }}</span>
        <Check v-if="copied" class="h-3.5 w-3.5 shrink-0" />
        <Copy v-else class="h-3 w-3 shrink-0" />
      </button>
    </div>
    <label v-else class="sg-rule-value sg-field" :title="entry.value">
      <input
        type="text"
        :value="entry.value"
        :readonly="disabled"
        class="mono sg-rule-input"
        :aria-label="fieldLabel"
        :aria-invalid="issue?.severity === 'error'"
        :placeholder="isRemote ? 'https://example.com/rules.list' : 'DOMAIN-SUFFIX,example.com'"
        spellcheck="false"
        @input="emit('update', { value: ($event.target as HTMLInputElement).value })"
        @keydown.enter="($event.target as HTMLInputElement).blur()"
        @blur="onValueBlur"
      />
      <Pencil v-if="!disabled" class="sg-edit-hint h-3 w-3 shrink-0" />
    </label>

    <div class="sg-rule-target-wrap">
      <ArrowRight class="sg-target-arrow h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      <span class="sg-foot-label">{{ t("common.target") }}</span>
      <button
        type="button"
        class="sg-target-trigger sg-rule-target"
        :class="{ 'is-open': targetOpen }"
        :disabled="disabled"
        :title="entry.target || target"
        :aria-label="[t('admin.destinationGroup'), target].join(' ')"
        aria-haspopup="listbox"
        :aria-expanded="targetOpen"
        @click="emit('openTarget', $event)"
      >
        <span class="sg-target-trigger-label truncate">{{ target }}</span>
        <ChevronDown v-if="!disabled" class="h-3.5 w-3.5 shrink-0 sg-target-caret" aria-hidden="true" />
      </button>
    </div>
    <div class="sg-rule-foot-actions">
      <button
        type="button"
        role="switch"
        class="sg-switch"
        :class="{ 'is-on': entry.enabled }"
        :disabled="disabled"
        :aria-checked="entry.enabled"
        :aria-label="t('ruleEditor.enableRule')"
        @click="emit('update', { enabled: !entry.enabled })"
      >
        <span class="sg-switch-thumb" aria-hidden="true" />
      </button>
      <button
        v-if="!disabled"
        type="button"
        class="sg-rule-del-btn"
        :title="t('admin.delete')"
        :aria-label="t('admin.delete')"
        @click="emit('remove')"
      >
        <Trash2 class="h-3.5 w-3.5" />
      </button>
    </div>
    <p v-if="issue" class="sg-entry-issue">{{ ruleIssueText(issue) }}</p>
  </article>
</template>

<style scoped>
.sg-rule-card {
  --row-control: 28px;
  --row-line: color-mix(in srgb, var(--st-line) 75%, transparent);
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) clamp(136px, 26%, 200px) auto;
  grid-template-areas: "controls meta target actions" "controls value target actions";
  align-items: center;
  gap: 0 10px;
  padding: 6px 12px;
  content-visibility: auto;
  contain-intrinsic-block-size: auto 56px;
  border-bottom: 1px solid var(--row-line);
  background: var(--st-bg);
  transition: background-color var(--st-t) var(--st-ease),
    box-shadow var(--st-t) var(--st-ease), opacity var(--st-t);
}
.sg-rule-card:hover,
.sg-rule-card:focus-within {
  background: color-mix(in srgb, var(--st-brand) 3%, var(--st-bg));
}
.sg-rule-card.is-disabled > :not(.sg-rule-foot-actions, .sg-row-controls) { opacity: .56; }
.sg-rule-card.is-selected, .sg-rule-card.is-highlight {
  background: color-mix(in srgb, var(--st-brand) 8%, var(--st-bg));
  box-shadow: inset 3px 0 var(--st-brand);
}
.sg-rule-card.is-invalid { box-shadow: inset 3px 0 var(--st-danger); }
.sg-rule-card.is-drag-ghost {
  opacity: .34;
  border-style: dashed;
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
}
.sg-row-controls,
.sg-drag-handle,
.sg-rule-number,
.sg-rule-card-top,
.sg-local-name,
.sg-field,
.sg-local-url,
.sg-local-private,
.sg-rule-target-wrap,
.sg-target-trigger,
.sg-rule-foot-actions {
  display: flex;
  align-items: center;
  min-width: 0;
  gap: 6px;
}
.sg-row-controls {
  grid-area: controls;
  gap: 3px;
  color: var(--st-ink-3);
}
.sg-drag-handle,
.sg-rule-number {
  justify-content: center;
  min-height: var(--row-control);
}
.sg-drag-handle {
  width: 24px;
  margin-left: -6px;
  border-radius: var(--st-r-sm);
  cursor: grab;
  touch-action: none;
}
.sg-drag-handle:hover {
  background: var(--st-bg-sink);
  color: var(--st-ink);
}
.sg-drag-handle:active { cursor: grabbing; }
.sg-rule-number:has(input) { cursor: pointer; }
.sg-row-check {
  width: 14px;
  height: 14px;
  accent-color: var(--st-brand);
}
.sg-entry-index {
  min-width: 18px;
  text-align: center;
  font-size: 11px;
  font-family: var(--st-font-mono);
  font-variant-numeric: tabular-nums;
}
.sg-rule-card-top {
  grid-area: meta;
  min-height: var(--row-control);
  gap: 8px;
}
.sg-badge {
  flex: none;
  padding: 2px 6px;
  border-radius: 5px;
  font-size: 11px;
  font-weight: 550;
  line-height: 16px;
  white-space: nowrap;
}
.sg-badge--inline { color: var(--st-brand-text); background: var(--st-brand-soft); }
.sg-badge--inline.is-final { color: var(--st-warn); background: var(--st-warn-soft); }
.sg-badge--url { color: var(--st-teal); background: var(--st-teal-soft); }
.sg-badge--localset { color: var(--st-violet); background: var(--st-violet-soft); }
.sg-entry-summary {
  font-size: 12.5px;
  font-weight: 600;
  text-align: left;
}
.sg-local-name { min-height: var(--row-control); gap: 3px; }
.sg-local-name svg { color: var(--st-ink-3); }
.sg-local-name.is-missing { color: var(--st-danger); }
.sg-local-name:hover:not(:disabled) { color: var(--st-violet); }
.sg-rule-value {
  grid-area: value;
  min-width: 0;
  font-size: 11.5px;
  color: var(--st-ink-3);
}
.sg-value-error {
  color: var(--st-warn);
  overflow-wrap: anywhere;
}
.sg-local-url,
.sg-field {
  min-height: var(--row-control);
  border-radius: var(--st-r-sm);
  padding-inline: 7px;
  margin-inline: -7px;
  transition: color var(--st-t-fast), background-color var(--st-t-fast), box-shadow var(--st-t-fast);
}
.sg-local-url {
  max-width: calc(100% + 14px);
  text-align: left;
}
.sg-local-address {
  overflow-wrap: anywhere;
  line-height: 1.45;
  text-wrap: balance;
}
.sg-local-url:hover,
.sg-local-url:focus-visible { color: var(--st-brand-text); background: var(--st-brand-soft); }
.sg-local-url.is-copied { color: var(--st-ok); }
.sg-local-private {
  flex: none;
  gap: 3px;
  color: var(--st-warn);
  font-size: 11px;
}
.sg-field { cursor: text; }
.sg-rule-input {
  height: var(--row-control);
  width: 100%;
  min-width: 0;
  padding: 0;
  background: transparent;
  color: inherit;
  font-size: inherit;
  outline: none;
}
.sg-rule-input::placeholder { color: var(--st-ink-3); text-overflow: ellipsis; }
.sg-rule-input:not(:focus) { mask-image: linear-gradient(to left, transparent, black 14px); }
.is-inline .sg-rule-value { color: var(--st-ink); font-size: 12.5px; }
.sg-rule-card:not(.is-readonly) .sg-field:hover,
.sg-field:has(.sg-rule-input:placeholder-shown) {
  background: var(--st-bg);
  box-shadow: inset 0 0 0 1px var(--st-line-2);
}
.sg-rule-card .sg-field:focus-within {
  color: var(--st-ink);
  background: var(--st-bg);
  box-shadow: inset 0 0 0 1px var(--st-brand), 0 0 0 2px var(--st-brand-soft);
}
.sg-edit-hint { color: var(--st-ink-3); transition: opacity var(--st-t-fast); }
.sg-field:focus-within .sg-edit-hint { display: none; }
@media (hover: hover) {
  .sg-rule-card:not(:hover) .sg-edit-hint { opacity: 0; }
}
.sg-rule-target-wrap {
  grid-area: target;
  color: var(--st-ink-3);
}
.sg-foot-label { display: none; font-size: 12px; }
.sg-target-trigger {
  flex: 1;
  justify-content: space-between;
  min-height: var(--row-control);
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-weight: 500;
  font-size: 12px;
  text-align: left;
  transition: border-color var(--st-t-fast), color var(--st-t-fast), box-shadow var(--st-t-fast);
}
.sg-target-trigger:not(:disabled):hover, .sg-target-trigger.is-open, .sg-target-trigger:focus-visible {
  border-color: var(--st-brand-line);
  color: var(--st-brand-text);
  background: var(--st-bg);
}
.sg-target-trigger.is-open, .sg-target-trigger:focus-visible {
  box-shadow: 0 0 0 2px var(--st-brand-soft);
  outline: none;
}
.sg-target-caret { color: var(--st-ink-3); transition: transform var(--st-t) var(--st-ease); }
.sg-target-trigger.is-open .sg-target-caret { transform: rotate(180deg); }
.sg-rule-foot-actions {
  grid-area: actions;
  justify-content: flex-end;
  gap: 4px;
}
.sg-switch,
.sg-rule-del-btn {
  display: grid;
  place-items: center;
  height: var(--row-control);
  width: 36px;
}
.sg-switch-thumb {
  display: flex;
  width: 30px;
  height: 17px;
  padding: 2px;
  border-radius: 999px;
  background: var(--st-line-2);
  transition: background-color var(--st-t) var(--st-ease);
}
.sg-switch.is-on .sg-switch-thumb { background: var(--st-brand); }
.sg-switch-thumb::before {
  content: "";
  width: 13px;
  height: 13px;
  border-radius: 50%;
  background: #fff;
  box-shadow: var(--st-shadow-1);
  transition: transform var(--st-t) var(--st-ease);
}
.sg-switch.is-on .sg-switch-thumb::before { transform: translateX(13px); }
.sg-rule-del-btn {
  width: var(--row-control);
  border-radius: var(--st-r-sm);
  color: var(--st-ink-3);
  transition: background-color var(--st-t-fast), color var(--st-t-fast);
}
.sg-rule-del-btn:hover, .sg-rule-del-btn:focus-visible {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
.sg-entry-issue {
  grid-column: 1 / -1;
  padding-top: 3px;
  font-size: 12px;
  overflow-wrap: anywhere;
  color: var(--st-warn);
}
.is-invalid .sg-entry-issue { color: var(--st-danger); }

@container (min-width: 770px) {
  .sg-rule-card {
    grid-template-columns: auto clamp(235px, 30%, 320px) minmax(0, 1fr) clamp(154px, 21%, 222px) auto;
    grid-template-areas: "controls meta value target actions";
    padding-block: 9px;
    gap: 0 12px;
    contain-intrinsic-block-size: auto 28px;
  }
  .sg-rule-card.is-inline {
    grid-template-columns: auto auto minmax(0, 1fr) clamp(154px, 21%, 222px) auto;
  }
  .sg-rule-card:has(.sg-local-address) {
    padding-block: 6px;
    min-height: 47px;
  }
}
@container (min-width: 570px) and (max-width: 769.99px) {
  .sg-rule-card.is-inline {
    grid-template-areas: "controls meta value target actions";
    grid-template-columns: auto auto minmax(0, 1fr) clamp(136px, 26%, 200px) auto;
    min-height: 54px;
    contain-intrinsic-block-size: auto 28px;
  }
}
@container (max-width: 569.99px) {
  .sg-rule-card {
    grid-template-columns: auto minmax(0, 1fr) 70px 76px;
    grid-template-areas: "controls meta meta actions" "value value target target";
    padding: 6px 10px 8px;
    gap: 3px 8px;
  }
  .sg-field, .sg-local-url {
    padding-inline: 8px;
    margin-inline: 0;
    background: var(--st-bg-soft);
    max-width: 100%;
  }
  .sg-local-url { width: 100%; justify-content: space-between; }
}
@container (max-width: 449.99px) {
  .sg-rule-card {
    grid-template-columns: auto minmax(0, 1fr) auto;
    grid-template-areas: "controls meta meta" "value value value" "target target actions";
    contain-intrinsic-block-size: auto 112px;
    gap: 3px 6px;
    padding: 4px 10px 8px;
  }
  .sg-rule-card-top { gap: 5px; }
  .sg-entry-summary { white-space: normal; overflow-wrap: anywhere; }
  .sg-target-arrow { display: none; }
  .sg-foot-label { display: inline; flex: none; }
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-rule-card { --row-control: 36px; }
  .sg-drag-handle { width: 36px; }
  .sg-entry-summary { font-size: 13px; }
  .sg-rule-value { font-size: 12px; }
  .sg-local-name { min-width: 36px; }
  .sg-local-url { padding-block: 4px; }
}
</style>
