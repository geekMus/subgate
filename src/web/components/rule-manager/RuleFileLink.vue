<script setup lang="ts">
import { t } from "@shared/i18n";
import { buildAbsolutePublicUrl } from "@shared/urlScheme";
import { computed, ref } from "vue";
import { copyToClipboard } from "../../clipboard";
import { useCopyFeedback } from "../../composables/useCopyFeedback";
import AggUrlPreviewBar from "../AggUrlPreviewBar.vue";
import { isRoutingRule, type LibraryItem } from "./ruleLibrary";

const props = defineProps<{
  item: LibraryItem;
  publicBaseUrl: string;
}>();
const emit = defineEmits<{ copyError: [] }>();
const format = ref<"list" | "yaml">("list");
const { isCopied, markCopied } = useCopyFeedback();
const url = computed(() => {
  const item = props.item;
  const path = isRoutingRule(item) ? item.rawUrl
    : format.value === "yaml" ? item.publicYamlUrl : item.publicListUrl;
  // A relative address must wait for the public listener's origin.
  const absolute = buildAbsolutePublicUrl(path, props.publicBaseUrl, "");
  return /^https?:\/\//i.test(absolute) ? absolute : "";
});

async function copyLink() {
  const value = url.value;
  if (!value) return;
  try {
    await copyToClipboard(value);
    markCopied(value);
  } catch {
    emit("copyError");
  }
}
</script>

<template>
  <AggUrlPreviewBar
    class="sg-file-link"
    :label="isRoutingRule(item) ? 'INI' : t('rules.rawLink')"
    :url="url"
    :empty-text="t('rules.publicAddressUnavailable')"
    :copied="isCopied(url)"
    @copy="copyLink"
  >
    <template v-if="!isRoutingRule(item)" #actions>
      <div class="sg-file-formats" role="group" :aria-label="t('rules.linkFormat')">
        <button
          v-for="ext in (['list', 'yaml'] as const)"
          :key="ext"
          type="button"
          class="mono"
          :aria-pressed="format === ext"
          @click="format = ext"
        >.{{ ext }}</button>
      </div>
    </template>
  </AggUrlPreviewBar>
</template>

<style scoped>
.sg-file-formats {
  display: flex;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  background: var(--st-bg);
}
.sg-file-formats button {
  padding: 3px 7px;
  border-radius: 5px;
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.5;
}
.sg-file-formats button[aria-pressed="true"] {
  color: var(--st-brand-text);
  font-weight: 600;
  background: var(--st-brand-soft);
}
.sg-file-link :deep(.st-agg-url-bar__url) {
  user-select: all;
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-file-formats button,
  .sg-file-link :deep(.st-agg-url-bar__copy) {
    min-height: 36px;
  }
}
@media (max-width: 399px) {
  .sg-file-link.has-actions :deep(.st-agg-url-bar__label) {
    display: none;
  }
  .sg-file-link.has-actions :deep(.st-agg-url-bar__actions) {
    margin-right: auto;
    margin-left: 0;
  }
}
</style>
