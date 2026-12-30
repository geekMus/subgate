<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { t } from "@shared/i18n";
import type { RuleParseResponse, RuleSourceOption } from "@shared/types";
import { api } from "../../api";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";

const sourceDialogOpen = defineModel<boolean>("open", { required: true });
const emit = defineEmits<{
  parsed: [response: RuleParseResponse];
  defaultGroup: [group: string];
}>();
const sources = ref<RuleSourceOption[]>([]);
const sourcesLoading = ref(false);
const sourcesError = ref("");
const sourceError = ref("");
const sourceSearch = ref("");
const sourceUrlInput = ref("");
const parsingKey = ref("");

function sourceKey(source: RuleSourceOption): string {
  return `remote:${source.url}`;
}

const filteredSources = computed(() => {
  const query = sourceSearch.value.trim().toLowerCase();
  if (!query) return sources.value;
  return sources.value.filter((source) =>
    [source.label, source.group, source.url].join(" ").toLowerCase().includes(query),
  );
});

async function loadSources() {
  sourcesLoading.value = true;
  sourcesError.value = "";
  try {
    const result = await api.ruleSources();
    sources.value = Array.isArray(result.sources) ? result.sources : [];
    if (result.defaultGroup) emit("defaultGroup", result.defaultGroup);
  } catch (err) {
    sourcesError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    sourcesLoading.value = false;
  }
}

watch(sourceDialogOpen, (open) => {
  if (!open) return;
  sourceError.value = "";
  sourceSearch.value = "";
  sourceUrlInput.value = "";
  void loadSources();
});

async function startFromSource(source: RuleSourceOption) {
  if (parsingKey.value) return;
  parsingKey.value = sourceKey(source);
  sourceError.value = "";
  try {
    const response = await api.parseRuleSource({
      kind: source.kind,
      label: source.label,
      group: source.group,
      url: source.url,
    });
    emit("parsed", response);
    sourceDialogOpen.value = false;
  } catch (err) {
    sourceError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    parsingKey.value = "";
  }
}

async function startFromUrl() {
  if (parsingKey.value) return;
  const url = sourceUrlInput.value.trim();
  if (!url) {
    sourceError.value = t("rules.enterSourceRuleUrl");
    return;
  }
  parsingKey.value = `url:${url}`;
  sourceError.value = "";
  try {
    const response = await api.parseRuleSource({ kind: "remote", url });
    emit("parsed", response);
    sourceDialogOpen.value = false;
    sourceUrlInput.value = "";
  } catch (err) {
    sourceError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    parsingKey.value = "";
  }
}
</script>

<template>
  <UiDialog
    :open="sourceDialogOpen"
    size="lg"
    :title="t('rules.newRuleChooseSource')"
    :description="t('rules.pickSourceRemoteConfigsEnterExternal')"
    @update:open="(value) => !value && !parsingKey && (sourceDialogOpen = false)"
  >
    <div class="space-y-3">
      <el-input
        v-model="sourceSearch"
        :aria-label="t('rules.searchSourceRules')"
        :placeholder="t('rules.searchNameGroupUrl')"
        clearable
      />
      <p v-if="sourceError" class="st-field-error" role="alert">{{ sourceError }}</p>
      <div v-if="sourcesLoading" class="py-8 text-center text-sm text-ink-3">
        {{ t("rules.loadingRuleSourcesRuleConfigs") }}
      </div>
      <div v-else-if="sourcesError" class="flex flex-col items-center gap-3 py-8 text-center">
        <p class="text-sm text-danger">{{ t("rules.failedLoadSourcesError", { error: sourcesError }) }}</p>
        <UiButton type="button" variant="quiet" size="sm" @click="loadSources">{{ t("common.reload") }}</UiButton>
      </div>
      <p v-else-if="!filteredSources.length" class="py-8 text-center text-sm text-ink-3">
        {{ t("rules.noMatchingSourceRules") }}
      </p>
      <div v-else class="space-y-2 max-h-64 overflow-y-auto">
        <button
          v-for="source in filteredSources"
          :key="sourceKey(source)"
          type="button"
          class="sg-source-opt"
          :disabled="Boolean(parsingKey)"
          @click="startFromSource(source)"
        >
          <div class="flex min-w-0 flex-1 flex-col gap-0.5 text-left">
            <div class="flex flex-wrap items-center gap-2">
              <strong class="truncate text-sm text-ink">{{ source.label }}</strong>
              <span v-if="source.group" class="st-rule-chip">{{ source.group }}</span>
            </div>
            <span class="truncate text-[11px] text-ink-3 mono">{{ source.url }}</span>
          </div>
          <span class="shrink-0 text-xs text-ink-3">
            {{ parsingKey === sourceKey(source) ? t("rules.parsing") : t("rules.parse") }}
          </span>
        </button>
      </div>
      <div class="pt-3 border-t border-line space-y-2">
        <label class="st-label">{{ t("rules.externalRuleUrl") }}</label>
        <div class="flex flex-col gap-2 sm:flex-row">
          <el-input
            v-model="sourceUrlInput"
            class="mono min-w-0 flex-1"
            :aria-label="t('rules.externalRuleUrl')"
            placeholder="https://example.com/rules.ini"
            clearable
          />
          <UiButton
            type="button"
            variant="quiet"
            size="sm"
            :loading="Boolean(parsingKey) && parsingKey === 'url:' + sourceUrlInput.trim()"
            :disabled="Boolean(parsingKey) || !sourceUrlInput.trim()"
            @click="startFromUrl"
          >
            {{ t("rules.parseUrl") }}
          </UiButton>
        </div>
      </div>
    </div>
    <template #footer>
      <UiButton type="button" variant="quiet" size="sm" :disabled="Boolean(parsingKey)" @click="sourceDialogOpen = false">
        {{ t("common.cancel") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-rule-chip {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11px;
}

.sg-source-opt {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  cursor: pointer;
  transition: border-color var(--st-t-fast) var(--st-ease);
}

.sg-source-opt:hover:not(:disabled) {
  border-color: var(--st-brand-line);
}
</style>
