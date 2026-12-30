<script setup lang="ts">
import { t } from "@shared/i18n";
import { Check, Copy } from "lucide-vue-next";
import { computed } from "vue";
import { copyToClipboard } from "../../clipboard";
import { useCopyFeedback } from "../../composables/useCopyFeedback";
import { tokenizeByLanguage, type CodeLanguage } from "./logCodeHighlight";

const props = withDefaults(
  defineProps<{
    value: string;
    badge?: string;
    language?: CodeLanguage;
    copyLabel?: string;
    copiedMessage?: string;
    showCopy?: boolean;
    breakAll?: boolean;
  }>(),
  {
    badge: "",
    language: "plain",
    copyLabel: "",
    copiedMessage: "",
    showCopy: true,
    breakAll: true,
  },
);

const emit = defineEmits<{
  copied: [];
  "copy-error": [];
}>();

const { isCopied, markCopied } = useCopyFeedback();
const COPY_KEY = "code-snippet";

const tokens = computed(() => tokenizeByLanguage(props.value, props.language));

async function onCopy(): Promise<void> {
  if (!props.value) return;
  try {
    await copyToClipboard(props.value);
    markCopied(COPY_KEY);
    emit("copied");
  } catch {
    emit("copy-error");
  }
}
</script>

<template>
  <div class="st-snippet">
    <span v-if="badge" class="st-snippet-badge">{{ badge }}</span>
    <code class="st-snippet-code mono" :class="{ 'is-break-all': breakAll }">
      <template v-for="(tok, ti) in tokens" :key="ti">
        <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
        <template v-else>{{ tok.text }}</template>
      </template>
    </code>
    <div class="st-snippet-actions">
      <slot name="actions" />
      <button
        v-if="showCopy"
        type="button"
        class="st-snippet-copy"
        :class="{ 'is-copied': isCopied(COPY_KEY) }"
        :title="isCopied(COPY_KEY) ? t('common.copied') : (copyLabel || t('common.copy'))"
        :aria-label="isCopied(COPY_KEY) ? t('common.copied') : (copyLabel || t('common.copy'))"
        :disabled="!value"
        @click="onCopy"
      >
        <Check v-if="isCopied(COPY_KEY)" class="h-3.5 w-3.5" aria-hidden="true" />
        <Copy v-else class="h-3.5 w-3.5" aria-hidden="true" />
        <span>{{ isCopied(COPY_KEY) ? t("common.copied") : (copyLabel || t("common.copy")) }}</span>
      </button>
    </div>
  </div>
</template>

<style scoped>
.st-snippet {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 6px 8px 6px 10px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: color-mix(in srgb, var(--st-bg-soft) 72%, var(--st-bg));
}

.st-snippet-badge {
  flex: none;
  padding: 1px 6px;
  border: 1px solid var(--st-line);
  border-radius: 4px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.5;
  text-transform: uppercase;
  user-select: none;
}

.st-snippet-code {
  min-width: 0;
  flex: 1 1 auto;
  color: var(--st-ink);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.st-snippet-code.is-break-all {
  word-break: break-all;
}

.st-snippet-actions {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
}

.st-snippet-copy {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 4px;
  height: 28px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-family: inherit;
  font-size: 11.5px;
  font-weight: 550;
  cursor: pointer;
  white-space: nowrap;
  transition:
    color var(--st-t-fast) var(--st-ease),
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease);
}

@media (hover: hover) and (pointer: fine) {
  .st-snippet-copy:hover:not(:disabled) {
    border-color: var(--st-line-2);
    color: var(--st-ink);
  }
}

.st-snippet-copy.is-copied,
.st-snippet-copy.is-copied svg {
  border-color: color-mix(in srgb, var(--st-ok) 35%, var(--st-line));
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-snippet-copy:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

@media (max-width: 639px) {
  .st-snippet-copy {
    height: 32px;
  }
}
</style>
