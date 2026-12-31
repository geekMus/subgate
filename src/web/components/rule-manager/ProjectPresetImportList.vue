<script setup lang="ts">
import { Copy, Loader2, RefreshCw } from "lucide-vue-next";
import { t } from "@shared/i18n";
import type { ProjectRulesReport } from "@shared/types";
import type { MergedPresetCard } from "./presetMatch";
import UiButton from "../ui/UiButton.vue";

withDefaults(
  defineProps<{
    report: ProjectRulesReport | null;
    loading: boolean;
    refreshing: boolean;
    cards: readonly MergedPresetCard[];
    busyAction?: string | null;
    hint: string;
    allowOpenExisting?: boolean;
  }>(),
  {
    busyAction: null,
    allowOpenExisting: false,
  },
);

const emit = defineEmits<{
  refresh: [];
  import: [payload: { card: MergedPresetCard; channel: "stable" | "test" }];
  openExisting: [ruleId: string];
  copyLink: [payload: { id: string; channel: "stable" | "test"; url: string }];
}>();
</script>

<template>
  <div class="sg-preset-panel">
    <div class="sg-preset-bar">
      <span class="sg-preset-hint">{{ hint }}</span>
      <UiButton
        type="button"
        variant="quiet"
        size="sm"
        :loading="refreshing"
        :disabled="loading || refreshing"
        :title="t('ruleHistory.refreshNow')"
        @click="emit('refresh')"
      >
        <RefreshCw v-if="!refreshing" class="h-3.5 w-3.5" aria-hidden="true" />
        <span>{{ refreshing ? t("admin.refreshing") : t("ruleHistory.refreshNow") }}</span>
      </UiButton>
    </div>

    <p v-if="report && report.enabled === false" class="sg-preset-empty">
      {{ t("ruleHistory.catalogDisabledHint") }}
    </p>
    <div
      v-else-if="(loading || refreshing) && !cards.length"
      class="sg-preset-loading"
      role="status"
      aria-live="polite"
    >
      <div class="sg-preset-loading-head">
        <Loader2 class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
        <span>{{ t("ruleHistory.loadingProjectRules") }}</span>
      </div>
      <div v-for="n in 2" :key="n" class="sg-preset-skeleton" aria-hidden="true">
        <div class="sg-preset-skeleton-copy">
          <span class="sg-preset-skeleton-bar is-title" />
          <span class="sg-preset-skeleton-bar is-desc" />
        </div>
        <div class="sg-preset-skeleton-actions">
          <span class="sg-preset-skeleton-pill" />
          <span class="sg-preset-skeleton-pill is-wide" />
        </div>
      </div>
    </div>
    <p v-else-if="!cards.length" class="sg-preset-empty">
      {{ t("ruleHistory.noProjectRulesFetchedYetChoose") }}
    </p>
    <ul v-else class="sg-preset-list">
      <li v-for="card in cards" :key="card.id" class="sg-preset-card">
        <div class="sg-preset-copy">
          <div class="sg-preset-head">
            <span class="sg-preset-title">{{ card.label }}</span>
            <span class="sg-preset-badge is-repo">{{ t("ruleHistory.repository") }}</span>
            <span
              v-if="card.existingStableId || (!card.hasStable && card.existingTestId)"
              class="sg-preset-badge is-exists"
            >
              {{ t("ruleHistory.exists") }}
            </span>
          </div>
          <p v-if="card.description" class="sg-preset-desc">{{ card.description }}</p>
          <p
            v-if="card.stableUrl || card.testUrl"
            class="sg-preset-url mono"
            :title="card.stableUrl || card.testUrl"
          >
            {{ card.stableUrl || card.testUrl }}
          </p>
        </div>
        <div class="sg-preset-actions">
          <template v-if="card.hasStable">
            <UiButton
              v-if="card.existingStableId && allowOpenExisting"
              type="button"
              variant="quiet"
              size="sm"
              class="sg-preset-act-btn"
              @click="emit('openExisting', card.existingStableId)"
            >
              {{ t("ruleHistory.openExisting") }}
            </UiButton>
            <UiButton
              v-else-if="card.existingStableId"
              type="button"
              variant="quiet"
              size="sm"
              class="sg-preset-act-btn"
              disabled
            >
              {{ t("ruleHistory.exists") }}
            </UiButton>
            <UiButton
              v-else
              type="button"
              variant="primary"
              size="sm"
              class="sg-preset-act-btn"
              :loading="busyAction === `${card.id}:stable`"
              @click="emit('import', { card, channel: 'stable' })"
            >
              {{ card.hasTest ? t("ruleHistory.importStable") : t("ruleHistory.import") }}
            </UiButton>
          </template>
          <template v-if="card.hasTest">
            <UiButton
              v-if="card.existingTestId && allowOpenExisting"
              type="button"
              variant="quiet"
              size="sm"
              class="sg-preset-act-btn"
              @click="emit('openExisting', card.existingTestId)"
            >
              {{ t("ruleHistory.openTest") }}
            </UiButton>
            <UiButton
              v-else-if="card.existingTestId"
              type="button"
              variant="quiet"
              size="sm"
              class="sg-preset-act-btn"
              disabled
            >
              {{ t("ruleHistory.testExists") }}
            </UiButton>
            <UiButton
              v-else
              type="button"
              variant="quiet"
              size="sm"
              class="sg-preset-act-btn"
              :loading="busyAction === `${card.id}:test`"
              @click="emit('import', { card, channel: 'test' })"
            >
              {{ t("ruleHistory.importTest") }}
            </UiButton>
          </template>
          <UiButton
            type="button"
            variant="quiet"
            size="sm"
            class="sg-preset-act-btn"
            @click="
              emit('copyLink', {
                id: card.id,
                channel: card.hasStable ? 'stable' : 'test',
                url: card.hasStable ? card.stableUrl : card.testUrl,
              })
            "
          >
            <Copy class="h-3.5 w-3.5" aria-hidden="true" />
            <span>{{ t("common.copyLink") }}</span>
          </UiButton>
        </div>
      </li>
    </ul>
  </div>
</template>

<style scoped>
.sg-preset-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.sg-preset-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}
.sg-preset-hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-ink-3);
}
.sg-preset-loading {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.sg-preset-loading-head {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--st-ink-3);
}
.sg-preset-skeleton {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}
.sg-preset-skeleton-copy {
  display: flex;
  flex-direction: column;
  gap: 7px;
  flex: 1;
  min-width: 0;
}
.sg-preset-skeleton-bar,
.sg-preset-skeleton-pill {
  display: block;
  border-radius: 6px;
  background: color-mix(in srgb, var(--st-line) 70%, var(--st-bg));
  animation: sg-preset-pulse 1.4s ease-in-out infinite;
}
.sg-preset-skeleton-bar.is-title {
  width: 44%;
  height: 14px;
}
.sg-preset-skeleton-bar.is-desc {
  width: 78%;
  height: 11px;
}
.sg-preset-skeleton-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}
.sg-preset-skeleton-pill {
  width: 56px;
  height: 28px;
}
.sg-preset-skeleton-pill.is-wide {
  width: 76px;
}
@keyframes sg-preset-pulse {
  0%, 100% { opacity: 0.55; }
  50% { opacity: 1; }
}
.sg-preset-empty {
  margin: 0;
  padding: 20px 14px;
  text-align: center;
  font-size: 13px;
  color: var(--st-ink-3);
  border: 1px dashed var(--st-line);
  border-radius: 10px;
}
.sg-preset-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
  max-height: 360px;
  overflow-y: auto;
}
.sg-preset-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}
.sg-preset-copy {
  min-width: 0;
  flex: 1;
}
.sg-preset-head {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.sg-preset-title {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--st-ink);
  word-break: break-word;
}
.sg-preset-badge {
  display: inline-flex;
  align-items: center;
  height: 19px;
  padding: 0 7px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
}
.sg-preset-badge.is-repo {
  color: var(--st-brand-text, var(--st-brand));
  background: var(--st-brand-soft);
  border: 1px solid var(--st-brand-line);
}
.sg-preset-badge.is-exists {
  color: var(--st-ink-2);
  background: var(--st-bg);
  border: 1px solid var(--st-line);
}
.sg-preset-desc {
  margin: 3px 0 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--st-ink-3);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.sg-preset-url {
  margin: 4px 0 0;
  font-size: 11px;
  line-height: 1.4;
  color: var(--st-ink-3);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.sg-preset-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  flex-wrap: wrap;
}
@media (max-width: 639px) {
  .sg-preset-card {
    flex-direction: column;
    align-items: stretch;
  }
  .sg-preset-actions {
    width: 100%;
    justify-content: flex-start;
  }
  .sg-preset-act-btn {
    min-height: 36px;
  }
}
</style>
