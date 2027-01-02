<script setup lang="ts">
import { t } from "@shared/i18n";
import { Check, CircleAlert, Copy, FileInput, Layers, List, LoaderCircle, Pencil, Route } from "lucide-vue-next";
import { computed, reactive } from "vue";
import { copyToClipboard } from "../../clipboard";
import { useCopyFeedback } from "../../composables/useCopyFeedback";
import RuleTabs from "./RuleTabs.vue";
import RuleSetType from "./RuleSetType.vue";
import UiButton from "../ui/UiButton.vue";
import { presetName, type MergedPresetCard, type PresetChannel, type PresetReport } from "./presetMatch";

const props = defineProps<{
  report: PresetReport | null;
  cards: MergedPresetCard[];
  loading: boolean;
  busyKey: string;
}>();
const emit = defineEmits<{
  import: [id: string, channel: PresetChannel];
  openExisting: [id: string];
  copyError: [];
  select: [];
}>();
const selected = reactive(new Map<string, PresetChannel>());
const { isCopied, markCopied } = useCopyFeedback();
const stale = computed(() => props.report?.enabled && props.report.channels.some((entry) => entry.stale || entry.error));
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
      <p v-if="stale" class="sg-preset-warning" role="status">
        <CircleAlert class="h-4 w-4 shrink-0" aria-hidden="true" />{{ t("rules.usingCachedPresets") }}
      </p>
      <p v-if="report && !rows.length" class="sg-preset-empty">{{ t("rules.noPresets") }}</p>
      <ul v-if="rows.length" class="sg-preset-list">
        <li v-for="row in rows" :key="row.id">
          <article
            v-if="row.item"
            class="st-card sg-preset-card"
            :class="{ 'is-set': 'behavior' in row.item }"
            :aria-label="presetName(row.item)"
          >
            <div class="sg-preset-head">
              <span class="st-head-icon" :class="'behavior' in row.item ? 'st-head-icon--violet' : 'st-head-icon--blue'" aria-hidden="true">
                <Layers v-if="'behavior' in row.item" class="h-4 w-4" />
                <Route v-else class="h-4 w-4" />
              </span>
              <div class="sg-preset-identity">
                <div class="sg-preset-title">
                  <h3>{{ presetName(row.item) }}</h3>
                  <span v-if="row.existingId" class="sg-preset-present">
                    <Check class="h-3 w-3" aria-hidden="true" />{{ t("rules.inLibrary") }}
                  </span>
                </div>
                <div class="sg-preset-id">
                  <code class="mono">{{ row.routeId }}</code>
                  <span v-if="!row.hasChoice" class="sg-edition" :class="{ 'is-dev': row.channel === 'test' }">
                    {{ row.channel === "test" ? t("admin.testChannel") : t("remoteConfig.stableChannel") }}
                  </span>
                </div>
              </div>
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
            </div>
            <p v-if="row.item.description" class="sg-preset-description">{{ row.item.description }}</p>
            <footer class="sg-preset-bottom">
              <div v-if="'behavior' in row.item" class="sg-preset-meta">
                <RuleSetType :behavior="row.item.behavior" />
                <span><List class="h-3.5 w-3.5" aria-hidden="true" />{{ t("rules.ruleSetEntriesCount", { count: row.item.ruleCount }) }}</span>
              </div>
              <div v-else-if="row.item.dependencies?.length" class="sg-preset-meta">
                <span><Layers class="h-3.5 w-3.5" aria-hidden="true" />{{ t("rules.setCount", { count: row.item.dependencies.length }) }}</span>
              </div>
              <div class="sg-preset-actions">
                <UiButton
                  v-if="row.sourceUrl"
                  variant="quiet"
                  class="sg-preset-source"
                  :class="{ 'is-copied': isCopied(row.sourceUrl) }"
                  :title="row.sourceUrl"
                  @click="copySource(row.sourceUrl)"
                >
                  <Check v-if="isCopied(row.sourceUrl)" class="h-3.5 w-3.5" aria-hidden="true" />
                  <Copy v-else class="h-3.5 w-3.5" aria-hidden="true" />
                  {{ isCopied(row.sourceUrl) ? t("common.copied") : t("rules.copyPresetSource") }}
                </UiButton>
                <UiButton
                  v-if="row.existingId"
                  variant="soft"
                  :disabled="Boolean(busyKey) || loading"
                  @click="emit('openExisting', row.existingId)"
                >
                  <Pencil class="h-3.5 w-3.5" aria-hidden="true" />{{ t("admin.edit") }}
                </UiButton>
                <UiButton
                  v-else
                  variant="primary"
                  :loading="busyKey === row.id"
                  :disabled="Boolean(busyKey) || loading"
                  @click="emit('import', row.id, row.channel)"
                >
                  <FileInput v-if="busyKey !== row.id" class="h-3.5 w-3.5" aria-hidden="true" />{{ t("ruleHistory.import") }}
                </UiButton>
              </div>
            </footer>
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
.sg-preset-warning,
.sg-preset-head,
.sg-preset-title,
.sg-preset-id,
.sg-preset-bottom,
.sg-preset-actions,
.sg-preset-loading,
.sg-preset-meta,
.sg-preset-meta > span {
  display: flex;
  align-items: center;
  gap: 8px;
}
.sg-preset-warning {
  margin-bottom: 14px;
  padding: 8px 10px;
  border-radius: var(--st-r-md);
  background: var(--st-warn-soft);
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
.sg-preset-list {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
}
.sg-preset-card {
  --preset-accent: var(--st-brand-text);
  --preset-inset: 14px;
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 10px;
  overflow: hidden;
  padding-top: var(--preset-inset);
  border-radius: var(--st-r-xl);
  border-color: color-mix(in srgb, var(--preset-accent) 12%, var(--st-line));
  box-shadow: var(--st-shadow-1);
  transition: border-color var(--st-t), box-shadow var(--st-t);
}
.sg-preset-card.is-set { --preset-accent: var(--st-violet); }
.sg-preset-card:focus-within {
  border-color: var(--preset-accent);
}
@media (hover: hover) {
  .sg-preset-card:hover {
    border-color: color-mix(in srgb, var(--preset-accent) 45%, var(--st-line));
    box-shadow: var(--st-shadow-2);
  }
}
.sg-preset-head,
.sg-preset-description {
  padding-inline: var(--preset-inset);
}
.sg-preset-head {
  gap: 10px;
}
.sg-preset-head .st-head-icon {
  width: 34px;
  height: 34px;
  flex: none;
}
.sg-preset-identity {
  flex: 1;
  min-width: 0;
}
.sg-preset-title,
.sg-preset-id {
  flex-wrap: wrap;
  row-gap: 4px;
}
.sg-preset-title h3 {
  color: var(--st-ink);
  font-size: 14px;
  line-height: 1.5;
  font-weight: 650;
}
.sg-preset-id {
  margin-top: 3px;
  font-size: 12px;
  color: var(--st-ink-3);
}
.sg-versions { flex: none; }
.sg-versions.sg-rule-tabs button {
  font-size: 12px;
  min-height: 30px;
  padding-inline: 10px;
}
.sg-versions.sg-rule-tabs:has(:last-child[aria-pressed="true"]) { --tab-color: var(--st-warn); }
.sg-preset-present,
.sg-edition {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  font-size: 11px;
  line-height: 16px;
  border-radius: 5px;
  font-weight: 550;
  padding: 2px 7px;
  white-space: nowrap;
}
.sg-preset-present {
  color: var(--st-ok);
  background: var(--st-ok-soft);
}
.sg-edition {
  color: var(--st-brand-text);
  background: var(--st-brand-soft);
}
.sg-edition.is-dev {
  color: var(--st-warn);
  background: var(--st-warn-soft);
}
.sg-preset-description {
  font-size: 12.5px;
  text-wrap: pretty;
}
.sg-preset-bottom {
  flex-wrap: wrap;
  gap: 10px;
  padding: 9px var(--preset-inset);
  border-top: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--preset-accent) 3%, var(--st-bg));
}
.sg-preset-meta {
  flex-wrap: wrap;
  font-size: 12px;
  color: var(--st-ink-2);
}
.sg-preset-meta > span { gap: 5px; }
.sg-preset-meta svg { color: var(--st-violet); }
.sg-preset-actions {
  margin-left: auto;
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-presets :deep(.el-button),
  .sg-versions.sg-rule-tabs button {
    min-height: 36px;
    min-width: 36px;
  }
}
@media (max-width: 519px) {
  .sg-preset-list { gap: 10px; }
  .sg-preset-card { --preset-inset: 12px; }
  .sg-preset-head { flex-wrap: wrap; align-items: flex-start; }
  .sg-preset-head .st-head-icon { margin-top: 4px; }
  .sg-preset-description { text-wrap: balance; }
  .sg-versions { flex-basis: 100%; }
  .sg-preset-actions {
    flex-basis: 100%;
    gap: 8px;
  }
  .sg-preset-actions :deep(.el-button.st-btn) {
    flex: 1 0 auto;
    padding-inline: 8px;
    min-height: 38px;
  }
}
@media (max-width: 359px) {
  .sg-preset-card { --preset-inset: 10px; }
  .sg-preset-head { gap: 8px; }
  .sg-preset-head .st-head-icon { width: 28px; height: 28px; }
  .sg-preset-actions :deep(.el-button.st-btn) {
    padding-inline: 5px;
    font-size: 12.5px;
  }
}
</style>
