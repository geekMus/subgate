<script setup lang="ts">
import { t } from "@shared/i18n";
import { Check, Copy, Download, Layers, LoaderCircle, Pencil, RefreshCw, Route } from "lucide-vue-next";
import { computed, reactive } from "vue";
import { copyToClipboard } from "../../clipboard";
import { useCopyFeedback } from "../../composables/useCopyFeedback";
import RuleTabs from "./RuleTabs.vue";
import UiButton from "../ui/UiButton.vue";
import { presetName, type MergedPresetCard, type PresetChannel, type PresetReport } from "./presetMatch";
import { ruleSetBehaviorLabel } from "./ruleLibrary";

const props = defineProps<{
  report: PresetReport | null;
  cards: MergedPresetCard[];
  loading: boolean;
  busyKey: string;
}>();
const emit = defineEmits<{
  refresh: [];
  import: [id: string, channel: PresetChannel];
  openExisting: [id: string];
  copyError: [];
  select: [];
}>();
const selected = reactive(new Map<string, PresetChannel>());
const { isCopied, markCopied } = useCopyFeedback();
const stale = computed(() => props.report?.channels.some((entry) => entry.stale || entry.error));
const versions = computed(() => [
  { value: "stable", label: t("remoteConfig.stableChannel") },
  { value: "test", label: t("admin.testChannel") },
] as const);
const rows = computed(() => props.cards.map((card) => {
  const dev = card.hasTest && (!card.hasStable || selected.get(card.id) === "test");
  const channel: PresetChannel = dev ? "test" : "stable";
  const item = dev ? card.testItem : card.stableItem;
  const url = dev ? card.testUrl : card.stableUrl;
  return {
    id: card.id,
    channel,
    item,
    routeId: dev ? card.id + "--dev" : card.id,
    hasChoice: card.hasStable && card.hasTest,
    existingId: dev ? card.existingTestId : card.existingStableId,
    sourceUrl: /^https?:\/\//i.test(url) ? url : "",
  };
}));

async function copySource(url: string) {
  try {
    await copyToClipboard(url);
    markCopied(url);
  } catch {
    emit("copyError");
  }
}
</script>

<template>
  <div class="sg-presets">
    <div v-if="loading && !report" class="sg-preset-loading" role="status">
      <LoaderCircle class="h-4 w-4 animate-spin" />{{ t("rules.loadingPresets") }}
    </div>
    <template v-else>
      <div v-if="report?.enabled || !report" class="sg-preset-tools">
        <p v-if="stale" class="sg-preset-warning">{{ t("rules.usingCachedPresets") }}</p>
        <UiButton
          variant="ghost"
          size="sm"
          :loading="loading"
          :disabled="Boolean(busyKey)"
          @click="emit('refresh')"
        >
          <RefreshCw v-if="!loading" class="h-3.5 w-3.5" />{{ t("rules.refreshPresets") }}
        </UiButton>
      </div>
      <p v-if="report && !rows.length" class="sg-preset-empty">{{ t("rules.noPresets") }}</p>
      <ul v-else class="sg-preset-list">
        <li v-for="row in rows" :key="row.id">
          <article v-if="row.item" class="sg-preset-card">
            <div class="sg-preset-head">
              <span class="st-head-icon" :class="'behavior' in row.item ? 'st-head-icon--violet' : 'st-head-icon--blue'">
                <Layers v-if="'behavior' in row.item" class="h-4 w-4" />
                <Route v-else class="h-4 w-4" />
              </span>
              <div class="min-w-0">
                <h3>{{ presetName(row.item) }}</h3>
                <code class="mono">{{ row.routeId }}</code>
              </div>
              <UiButton
                v-if="row.sourceUrl"
                variant="ghost"
                icon-only
                class="sg-preset-source"
                :title="isCopied(row.sourceUrl) ? t('common.copied') : t('rules.copyPresetSource')"
                :aria-label="t('rules.copyPresetSource')"
                @click="copySource(row.sourceUrl)"
              >
                <Check v-if="isCopied(row.sourceUrl)" class="h-4 w-4 text-ok" />
                <Copy v-else class="h-4 w-4" />
              </UiButton>
            </div>
            <p v-if="row.item.description" class="sg-preset-description">{{ row.item.description }}</p>
            <div class="sg-preset-meta">
              <span v-if="'behavior' in row.item">
                {{ ruleSetBehaviorLabel(row.item.behavior) }} · {{ t("rules.ruleSetEntriesCount", { count: row.item.ruleCount }) }}
              </span>
              <span v-else-if="row.item.dependencies?.length">
                {{ t("rules.setCount", { count: row.item.dependencies.length }) }}
              </span>
              <span v-if="row.existingId" class="sg-preset-present">
                <Check class="h-3.5 w-3.5" />{{ t("rules.inLibrary") }}
              </span>
            </div>
            <div class="sg-preset-actions">
              <RuleTabs v-if="row.hasChoice" class="sg-versions" role="group" :aria-label="t('rules.presetEdition')">
                <button
                  v-for="version in versions"
                  :key="version.value"
                  type="button"
                  :aria-pressed="row.channel === version.value"
                  :disabled="Boolean(busyKey) || loading"
                  @click="selected.set(row.id, version.value); emit('select')"
                >{{ version.label }}</button>
              </RuleTabs>
              <span v-else class="sg-edition" :class="{ 'is-dev': row.channel === 'test' }">{{ row.channel === "test" ? t("admin.testChannel") : t("remoteConfig.stableChannel") }}</span>
              <UiButton
                v-if="row.existingId"
                variant="quiet"
                :disabled="Boolean(busyKey) || loading"
                @click="emit('openExisting', row.existingId)"
              >
                <Pencil class="h-4 w-4" />{{ t("admin.edit") }}
              </UiButton>
              <UiButton
                v-else
                variant="primary"
                :loading="busyKey === row.id"
                :disabled="Boolean(busyKey) || loading"
                @click="emit('import', row.id, row.channel)"
              >
                <Download v-if="busyKey !== row.id" class="h-4 w-4" />{{ t("ruleHistory.import") }}
              </UiButton>
            </div>
          </article>
        </li>
      </ul>
    </template>
  </div>
</template>

<style scoped>
.sg-presets {
  font-size: 13px;
  color: var(--st-ink-2);
  line-height: 1.6;
  overflow-wrap: anywhere;
}
.sg-preset-tools,
.sg-preset-head,
.sg-preset-actions,
.sg-preset-loading,
.sg-preset-meta,
.sg-preset-present {
  display: flex;
  align-items: center;
  gap: 8px;
}
.sg-preset-tools {
  margin-bottom: 4px;
  justify-content: flex-end;
}
.sg-preset-warning {
  flex: 1;
  color: var(--st-warn);
  font-size: 12px;
}
.sg-preset-loading,
.sg-preset-empty {
  justify-content: center;
  padding: 36px 0;
  text-align: center;
  color: var(--st-ink-3);
}
.sg-preset-list li + li {
  border-top: 1px solid var(--st-line);
  margin-top: 16px;
  padding-top: 16px;
}
.sg-preset-card {
  display: grid;
  gap: 9px;
}
.sg-preset-head {
  gap: 10px;
}
.sg-preset-head h3 {
  color: var(--st-ink);
  font-size: 14px;
  font-weight: 650;
}
.sg-preset-head code {
  font-size: 12px;
  color: var(--st-ink-3);
}
.sg-preset-head .sg-preset-source {
  margin-left: auto;
  flex: none;
}
.sg-preset-meta {
  flex-wrap: wrap;
  color: var(--st-ink-3);
  font-size: 12px;
  column-gap: 14px;
}
.sg-preset-meta:empty {
  display: none;
}
.sg-preset-present {
  color: var(--st-ok);
  gap: 3px;
}
.sg-preset-actions {
  justify-content: space-between;
  flex-wrap: wrap;
  padding-top: 4px;
}
.sg-versions.sg-rule-tabs button {
  font-size: 12px;
  min-height: 30px;
  padding-inline: 10px;
}
.sg-versions:has(:last-child[aria-pressed="true"]) { --tab-color: var(--st-warn); }
.sg-edition {
  font-size: 11.5px;
  line-height: 1.4;
  border-radius: 5px;
  font-weight: 550;
  padding: 3px 7px;
  color: var(--st-brand-text);
  background: var(--st-brand-soft);
}
.sg-edition.is-dev {
  color: var(--st-warn);
  background: var(--st-warn-soft);
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-presets :deep(.el-button),
  .sg-versions.sg-rule-tabs button {
    min-height: 36px;
    min-width: 36px;
  }
}
@media (max-width: 399px) {
  .sg-versions,
  .sg-versions + :deep(.el-button) {
    width: 100%;
  }
}
</style>
