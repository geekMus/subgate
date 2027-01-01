<script setup lang="ts">
import { t } from "@shared/i18n";
import { Check, Copy } from "lucide-vue-next";

withDefaults(
  defineProps<{
    url?: string;
    label?: string;
    copied?: boolean;
    disabled?: boolean;
    singleLine?: boolean;
    emptyText?: string;
    surface?: "soft" | "base";
    hideCopyWhenEmpty?: boolean;
  }>(),
  {
    url: "",
    label: "",
    copied: false,
    disabled: false,
    singleLine: false,
    emptyText: "—",
    surface: "soft",
    hideCopyWhenEmpty: false,
  },
);

const emit = defineEmits<{
  copy: [];
}>();
</script>

<template>
  <div
    class="st-agg-url-bar"
    :class="{
      'is-single-line': singleLine,
      'is-surface-base': surface === 'base',
      'has-actions': Boolean($slots.actions),
    }"
  >
    <span class="st-agg-url-bar__label">{{ label || t("sources.subUrl") }}</span>
    <code class="mono st-agg-url-bar__url" :title="url || undefined">
      <slot name="url">{{ url || emptyText }}</slot>
    </code>
    <span v-if="$slots.actions" class="st-agg-url-bar__actions">
      <slot name="actions" />
    </span>
    <button
      v-if="url || !hideCopyWhenEmpty"
      type="button"
      class="st-agg-url-bar__copy"
      :class="{ 'is-copied': copied }"
      :disabled="disabled || !url"
      :title="copied ? t('common.copied') : t('common.copy')"
      :aria-label="copied ? t('common.copied') : t('common.copy')"
      @click="emit('copy')"
    >
      <Check v-if="copied" class="h-3.5 w-3.5" />
      <Copy v-else class="h-3.5 w-3.5" />
      <span>{{ copied ? t("common.copied") : t("common.copy") }}</span>
    </button>
  </div>
</template>

<style scoped>
.st-agg-url-bar {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
  padding: 6px 6px 6px 9px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg-soft);
}
.st-agg-url-bar.is-surface-base {
  background: var(--st-bg);
}
.st-agg-url-bar__label {
  flex: none;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.5;
  white-space: nowrap;
}
.st-agg-url-bar__url {
  min-width: 0;
  flex: 1 1 auto;
  overflow-wrap: anywhere;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
}
.st-agg-url-bar.is-single-line .st-agg-url-bar__url {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  overflow-wrap: normal;
}
.st-agg-url-bar__actions {
  display: inline-flex;
  flex: none;
  align-items: center;
}
.st-agg-url-bar__copy {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}
@media (hover: hover) and (pointer: fine) {
  .st-agg-url-bar__copy:not(:disabled):hover {
    border-color: var(--st-brand-line);
    color: var(--st-brand-text);
  }
}
.st-agg-url-bar__copy.is-copied {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.st-agg-url-bar__copy:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
@media (max-width: 639px) {
  .st-agg-url-bar__copy {
    width: auto;
    min-height: 34px;
    padding: 0 10px;
  }
  .st-agg-url-bar:not(.is-single-line),
  .st-agg-url-bar.has-actions {
    flex-wrap: wrap;
    gap: 6px 8px;
    padding: 8px 9px;
  }
  .st-agg-url-bar:not(.is-single-line) .st-agg-url-bar__label,
  .st-agg-url-bar.has-actions .st-agg-url-bar__label {
    order: 1;
  }
  .st-agg-url-bar.has-actions .st-agg-url-bar__actions {
    order: 2;
    margin-left: auto;
  }
  .st-agg-url-bar:not(.is-single-line) .st-agg-url-bar__copy,
  .st-agg-url-bar.has-actions .st-agg-url-bar__copy {
    order: 3;
  }
  .st-agg-url-bar:not(.is-single-line):not(.has-actions) .st-agg-url-bar__copy {
    margin-left: auto;
  }
  .st-agg-url-bar:not(.is-single-line) .st-agg-url-bar__url,
  .st-agg-url-bar.has-actions .st-agg-url-bar__url {
    order: 4;
    flex: 1 0 100%;
    width: 100%;
    white-space: normal;
    overflow: visible;
    text-overflow: clip;
    overflow-wrap: anywhere;
  }
}
</style>
