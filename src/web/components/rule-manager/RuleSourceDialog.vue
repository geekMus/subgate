<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleParseResponse, RuleSourceOption } from "@shared/types";
import { ArrowRight, FilePenLine, FolderOpen, Link2, Route, Search } from "lucide-vue-next";
import { computed, ref, useId, watch } from "vue";
import { api } from "../../api";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import RuleTabs from "./RuleTabs.vue";
import { vRuleReveal } from "./ruleMotion";

const open = defineModel<boolean>("open", { required: true });
const emit = defineEmits<{
  parsed: [response: RuleParseResponse];
  defaultGroup: [group: string];
}>();
const tabs = computed(() => [
  { value: "manual", label: t("rules.writeRule"), icon: FilePenLine },
  { value: "existing", label: t("rules.existingConfigs"), icon: FolderOpen },
  { value: "remote", label: t("ruleHistory.remoteUrl"), icon: Link2 },
] as const);
const tab = ref<"manual" | "existing" | "remote">("manual");
const inputId = useId();
const name = ref("");
const url = ref("");
const query = ref("");
const sources = ref<RuleSourceOption[]>([]);
const loading = ref(false);
const loadError = ref("");
const error = ref("");
const parsingKey = ref("");
const filteredSources = computed(() => {
  const term = query.value.trim().toLowerCase();
  return term ? sources.value.filter((source) =>
    [source.label, source.group, source.url].join(" ").toLowerCase().includes(term),
  ) : sources.value;
});

async function loadSources() {
  if (loading.value) return;
  loading.value = true;
  loadError.value = "";
  try {
    const result = await api.ruleSources();
    sources.value = result.sources;
    if (result.defaultGroup) emit("defaultGroup", result.defaultGroup);
  } catch (err) {
    loadError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    loading.value = false;
  }
}

watch(open, (visible) => {
  if (!visible) return;
  tab.value = "manual";
  name.value = "";
  url.value = "";
  query.value = "";
  error.value = "";
});

watch(tab, (kind) => {
  error.value = "";
  if (kind === "existing") void loadSources();
});

async function startEditing(source?: RuleSourceOption) {
  if (parsingKey.value) return;
  const manual = tab.value === "manual";
  if (!source && !(manual ? name.value : url.value).trim()) {
    error.value = manual ? t("inspection.enterRuleName") : t("rules.enterSourceRuleUrl");
    return;
  }
  parsingKey.value = source?.url || tab.value;
  error.value = "";
  try {
    // Parse the starter locally on the gateway so it inherits this installation's profile defaults.
    const input = source ?? (manual
      ? { kind: "manual", label: name.value.trim(), content: "[custom]\nruleset=DIRECT,[]FINAL" }
      : { kind: "remote", url: url.value.trim() });
    const result = await api.parseRuleSource(input);
    emit("parsed", result);
    open.value = false;
  } catch (err) {
    error.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    parsingKey.value = "";
  }
}
</script>

<template>
  <UiDialog
    :open="open"
    size="md"
    dialog-class="sg-source-dialog"
    :title="t('rules.newRule')"
    @update:open="(value) => !value && !parsingKey && (open = false)"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--blue" aria-hidden="true"><Route class="h-4 w-4" /></span>
    </template>
    <RuleTabs class="sg-source-tabs" :aria-label="t('rules.newRule')">
      <button
        v-for="item in tabs"
        :key="item.value"
        type="button"
        role="tab"
        :tabindex="tab === item.value ? 0 : -1"
        :aria-selected="tab === item.value"
        :disabled="Boolean(parsingKey)"
        @click="tab = item.value"
      >
        <component :is="item.icon" class="h-4 w-4" aria-hidden="true" />{{ item.label }}
      </button>
    </RuleTabs>
    <div v-rule-reveal="tab" class="sg-source-panel" role="tabpanel">
      <template v-if="tab === 'manual'">
        <div>
          <label :for="inputId" class="st-label">{{ t("inspection.ruleName") }}</label>
          <el-input
            :id="inputId"
            v-model="name"
            maxlength="200"
            clearable
            :placeholder="t('inspection.enterRuleName')"
            :disabled="Boolean(parsingKey)"
            @input="error = ''"
            @keydown.enter.prevent="startEditing()"
          />
        </div>
        <div class="sg-starter">
          <span>{{ t("admin.fallbackRule") }}</span>
          <code class="mono">FINAL</code><ArrowRight class="h-3.5 w-3.5" /><strong>{{ t("common.direct") }}</strong>
          <p>{{ t("rules.initialFallback") }}</p>
        </div>
      </template>
      <template v-else-if="tab === 'existing'">
        <el-input
          v-model="query"
          :aria-label="t('rules.searchSourceRules')"
          :placeholder="t('rules.searchNameGroupUrl')"
          :disabled="Boolean(parsingKey)"
          clearable
        >
          <template #prefix><Search class="h-4 w-4" /></template>
        </el-input>
        <p v-if="loading" class="sg-source-state" role="status">{{ t("rules.loadingRuleSourcesRuleConfigs") }}</p>
        <div v-else-if="loadError" class="sg-source-state">
          <p class="st-field-error" role="alert">{{ t("rules.failedLoadSourcesError", { error: loadError }) }}</p>
          <UiButton class="mt-2" size="sm" @click="loadSources">{{ t("common.reload") }}</UiButton>
        </div>
        <p v-else-if="!filteredSources.length" class="sg-source-state" role="status">{{ t("rules.noMatchingSourceRules") }}</p>
        <div v-else class="sg-source-options">
          <button
            v-for="source in filteredSources"
            :key="source.url"
            type="button"
            class="sg-source-opt"
            :disabled="Boolean(parsingKey)"
            @click="startEditing(source)"
          >
            <span class="min-w-0">
              <strong>{{ source.label }}</strong>
              <span v-if="source.group" class="sg-source-group">{{ source.group }}</span>
              <span class="mono mt-1 block truncate text-xs text-ink-3" :title="source.url">{{ source.url }}</span>
            </span>
            <span class="shrink-0 text-xs text-brand-text">
              {{ parsingKey === source.url ? t("rules.parsing") : t("rules.parse") }}
            </span>
          </button>
        </div>
      </template>
      <div v-else>
        <label :for="inputId" class="st-label">{{ t("rules.externalRuleUrl") }}</label>
        <el-input
          :id="inputId"
          v-model="url"
          class="mono"
          inputmode="url"
          placeholder="https://example.org/rules/streaming.ini"
          :disabled="Boolean(parsingKey)"
          clearable
          @input="error = ''"
          @keydown.enter.prevent="startEditing()"
        />
      </div>
      <p v-if="error" class="st-field-error" role="alert">{{ error }}</p>
    </div>
    <template #footer>
      <UiButton :disabled="Boolean(parsingKey)" @click="open = false">{{ t("common.cancel") }}</UiButton>
      <UiButton
        v-if="tab !== 'existing'"
        variant="primary"
        :loading="Boolean(parsingKey)"
        :disabled="tab === 'manual' ? !name.trim() : !url.trim()"
        @click="startEditing()"
      >{{ tab === 'manual' ? t("rules.startEditing") : t("rules.parseUrl") }}</UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.sg-source-tabs.sg-rule-tabs button { min-height: 36px; }
.sg-source-panel {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
  padding-top: 16px;
}
.sg-starter,
.sg-source-opt {
  display: flex;
  align-items: center;
  gap: 6px 8px;
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  color: var(--st-ink-2);
}
.sg-starter {
  flex-wrap: wrap;
  font-size: 12px;
  background: var(--st-bg-soft);
}
.sg-starter p { flex: 1 1 100%; }
.sg-starter span,
.sg-source-group {
  border-radius: 5px;
  padding: 2px 6px;
  font-size: 11px;
  font-weight: 550;
}
.sg-starter span { color: var(--st-warn); background: var(--st-warn-soft); }
.sg-source-group { margin-left: 6px; color: var(--st-teal); background: var(--st-teal-soft); }
.sg-source-state { padding-block: 20px; color: var(--st-ink-3); font-size: 13px; text-align: center; }
.sg-source-options { max-height: min(40dvh, 340px); overflow: auto; }
.sg-source-opt {
  width: 100%;
  justify-content: space-between;
  text-align: left;
  overflow-wrap: anywhere;
  font-size: 13px;
  transition: background-color var(--st-t-fast);
}
.sg-source-opt strong { color: var(--st-ink); font-weight: 600; }
.sg-source-opt:hover:not(:disabled), .sg-source-opt:focus-visible { background: var(--st-brand-soft); }
@media (max-width: 465px) {
  .sg-source-tabs svg { display: none; }
  .sg-source-tabs.sg-rule-tabs button { padding-inline: 2px; font-size: 12px; }
}
</style>
