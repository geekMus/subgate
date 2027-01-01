<script setup lang="ts">
import { t } from "@shared/i18n";
import type { DynamicRule, RuleSetSummary, RuleSummary } from "@shared/types";
import { RefreshCw, Waypoints } from "lucide-vue-next";
import { ref, shallowRef, watch } from "vue";
import { api } from "../../api";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import RuleRoutingMap from "./RuleRoutingMap.vue";
import { expandLegacyEntries } from "./ruleStudio";

defineProps<{
  localSets: ReadonlyMap<string, RuleSetSummary>;
  initialFilter: string;
}>();
const rule = defineModel<RuleSummary | DynamicRule>("rule");
const content = shallowRef<DynamicRule>();
const error = ref("");
const retry = ref(0);

watch([rule, retry], async ([source], _, onCleanup) => {
  if (!source) return;
  error.value = "";
  // Editor drafts already contain unsaved changes and expanded legacy entries.
  if ("spec" in source) {
    content.value = source;
    return;
  }

  content.value = undefined;
  let cancelled = false;
  onCleanup(() => { cancelled = true; });
  try {
    const detail = await api.ruleDetail(source.id);
    if (cancelled) return;
    expandLegacyEntries(detail.spec, detail.profile);
    content.value = detail;
  } catch (err) {
    if (cancelled) return;
    error.value = err instanceof Error && err.message ? err.message : t("rules.failedLoadRules");
  }
}, { immediate: true });
</script>

<template>
  <UiDialog
    :open="Boolean(rule)"
    size="xl"
    fullscreenable
    fill-height
    dialog-class="sg-routing-dialog"
    :title="t('ruleEditor.routingMap')"
    :description="t('ruleEditor.routingSource', { name: content?.name || rule?.name || t('inspection.unnamedRule') })"
    @update:open="open => { if (!open) rule = undefined; }"
    @closed="content = undefined"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--blue"><Waypoints class="h-4 w-4" aria-hidden="true" /></span>
    </template>
    <RuleRoutingMap
      v-if="content"
      :spec="content.spec"
      :local-sets="localSets"
      :initial-filter="initialFilter"
    />
    <div v-else-if="error" class="sg-map-state" role="alert">
      <p class="text-danger">{{ error }}</p>
      <UiButton @click="retry++"><RefreshCw class="h-4 w-4" />{{ t("common.reload") }}</UiButton>
    </div>
    <div v-else class="sg-map-state" role="status">
      <RefreshCw class="h-4 w-4 motion-safe:animate-spin" aria-hidden="true" />{{ t("rules.loadingRules") }}
    </div>
  </UiDialog>
</template>

<style scoped>
:global(.sg-routing-dialog.st-el-dialog.el-dialog:not(.is-fullscreen)) {
  width: min(1080px, 100vw - 24px);
  height: min(86dvh, 820px);
}
:global(.sg-routing-dialog.st-el-dialog .st-dialog-body.st-dialog-body--fill) {
  display: flex;
  flex-direction: column;
  padding: 0;
  overflow: hidden;
  scrollbar-gutter: auto;
}
:global(.sg-routing-dialog .st-dialog-description) {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
:global(.sg-routing-dialog .st-dialog-actions .st-dialog-close) { margin-right: 0; }
.sg-map-state {
  display: flex;
  flex: 1;
  flex-direction: column;
  align-items: center;
  justify-content: safe center;
  gap: 10px;
  padding: 16px;
  overflow-y: auto;
  text-align: center;
  overflow-wrap: anywhere;
  color: var(--st-ink-3);
  font-size: 13px;
}
@media (max-width: 1023px), (pointer: coarse) {
  :global(.sg-routing-dialog .st-dialog-actions .st-el-icon-btn.el-button) { min-width: 36px; min-height: 36px; }
}
@media (max-width: 799px), (max-height: 579px) {
  :global(.sg-routing-dialog.st-el-dialog.el-dialog:not(.is-fullscreen)) {
    height: calc(100dvh - 24px);
    max-height: calc(100dvh - 24px);
  }
  :global(.sg-routing-dialog.st-el-dialog .st-dialog-head) { padding-block: 12px; }
}
@media (max-width: 519px) {
  :global(.sg-routing-dialog .st-dialog-description) {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    white-space: normal;
    overflow-wrap: anywhere;
  }
}
@media (max-height: 479px) {
  :global(.sg-routing-dialog .st-dialog-description) { display: none; }
  :global(.sg-routing-dialog.st-el-dialog .st-dialog-head) { padding-block: 8px; align-items: center; }
}
</style>
