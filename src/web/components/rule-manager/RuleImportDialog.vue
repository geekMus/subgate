<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleDetail, RuleSetImportInput, RuleSetImportResponse, RuleSummary } from "@shared/types";
import { FileCheck2, FileUp, Link2, Package, Upload } from "lucide-vue-next";
import { computed, ref, useId, useTemplateRef, watch } from "vue";
import { api } from "../../api";
import UiButton from "../ui/UiButton.vue";
import UiCheckbox from "../ui/UiCheckbox.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiSelect from "../ui/UiSelect.vue";
import ProjectPresetImportList from "./ProjectPresetImportList.vue";
import { buildMergedPresetCards, findExistingPresetRule, type PresetChannel, type PresetReport } from "./presetMatch";
import { ruleSetBehaviors } from "./ruleLibrary";

type ImportTab = "preset" | "url" | "file";
const props = withDefaults(defineProps<{
  open: boolean;
  ruleSet?: boolean;
  existingRules?: readonly Pick<RuleSummary, "id" | "source">[];
}>(), { existingRules: () => [] });
const emit = defineEmits<{
  "update:open": [value: boolean];
  imported: [detail: RuleDetail];
  setImported: [result: RuleSetImportResponse];
  openExisting: [id: string];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const tabs = computed(() => [
  { id: "preset", label: t("admin.projectPresets"), icon: Package },
  { id: "url", label: t("ruleHistory.remoteUrl"), icon: Link2 },
  { id: "file", label: t("ruleHistory.localFile"), icon: FileUp },
] as const);
const activeTab = ref<ImportTab>("preset");
const report = ref<PresetReport | null>(null);
const loading = ref(false);
const busyKey = ref("");
const error = ref("");
const catalogError = ref("");
const url = ref("");
const urlId = useId();
const name = ref("");
const nameId = useId();
const behavior = ref("auto");
const skipInvalid = ref(false);
const fileInput = useTemplateRef("fileInput");
const file = ref<File | null>(null);
const dragging = ref(false);
const accepted = computed(() => props.ruleSet ? ".list,.txt,.yaml,.yml,.json" : ".ini,.json");
const formats = computed(() => props.ruleSet ? t("rules.setImportFormats") : t("rules.ruleImportFormats"));
const behaviorOptions = computed(() => [
  { value: "auto", label: t("admin.autoDetect") },
  ...ruleSetBehaviors(),
]);
const presetCards = computed(() => buildMergedPresetCards(
  report.value,
  (id, channel, sourceUrl) => findExistingPresetRule(props.existingRules, id, channel, sourceUrl)?.id ?? null,
  true,
));

let requestId = 0;
async function loadPresets(refresh = false) {
  const request = ++requestId;
  loading.value = true;
  catalogError.value = "";
  error.value = "";
  try {
    const fetchReport = props.ruleSet
      ? (refresh ? api.refreshRuleSetPresets : api.ruleSetPresets)
      : (refresh ? api.refreshProjectRules : api.projectRules);
    const result = await fetchReport();
    if (request === requestId) report.value = result;
  } catch (err) {
    if (request === requestId) catalogError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    if (request === requestId) loading.value = false;
  }
}

watch(() => props.open, (open) => {
  if (!open) {
    requestId++;
    return;
  }
  activeTab.value = "preset";
  report.value = null;
  url.value = "";
  name.value = "";
  behavior.value = "auto";
  file.value = null;
  skipInvalid.value = false;
  dragging.value = false;
  void loadPresets();
}, { immediate: true });

function selectTab(tab: ImportTab) {
  activeTab.value = tab;
  error.value = "";
  dragging.value = false;
}

function selectFile(input?: File) {
  dragging.value = false;
  if (!input || busyKey.value) return;
  error.value = "";
  file.value = null;
  if (input.size > (props.ruleSet ? 1 : 2) * 1024 * 1024) {
    error.value = props.ruleSet ? t("rules.ruleSetFileTooLarge") : t("ruleHistory.importedRuleFileCannotExceed2");
    return;
  }
  file.value = input;
}

function chooseFile(event: Event) {
  const input = event.target as HTMLInputElement;
  selectFile(input.files?.[0]);
  input.value = "";
}

function openExisting(id: string) {
  emit("update:open", false);
  emit("openExisting", id);
}

async function submit(presetId?: string, channel?: PresetChannel) {
  if (busyKey.value) return;
  const kind = activeTab.value;
  const selectedFile = file.value;
  const address = url.value.trim();
  if (kind === "file" && !selectedFile) return;
  if (kind === "url" && !address) return;
  if (kind === "preset" && !presetId) return;
  busyKey.value = presetId || kind;
  error.value = "";
  try {
    if (props.ruleSet) {
      const payload: RuleSetImportInput = { kind };
      if (kind === "preset") {
        payload.presetId = presetId;
        payload.channel = channel;
      } else {
        payload.name = name.value.trim() || undefined;
        payload.behavior = behavior.value;
        payload.skipInvalid = skipInvalid.value;
        if (kind === "file" && selectedFile) {
          payload.filename = selectedFile.name;
          payload.content = await selectedFile.text();
        } else {
          payload.url = address;
        }
      }
      emit("setImported", await api.importRuleSet(payload));
    } else {
      const detail = kind === "file" && selectedFile
        ? await api.importRuleFile(selectedFile)
        : await api.importRule(kind === "preset" ? { presetId, channel } : { url: address });
      emit("imported", detail);
    }
    emit("update:open", false);
  } catch (err) {
    error.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    busyKey.value = "";
  }
}
</script>

<template>
  <UiDialog
    :open="open"
    size="md"
    dialog-class="sg-import-dialog"
    :title="ruleSet ? t('rules.importRuleSet') : t('rules.importRouting')"
    @update:open="(value) => !value && !busyKey && emit('update:open', false)"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--blue" aria-hidden="true"><Upload class="h-4 w-4" /></span>
    </template>
    <div class="sg-imp-tabs" role="tablist" :aria-label="t('admin.importMethod')">
      <button
        v-for="tab in tabs"
        :key="tab.id"
        type="button"
        role="tab"
        class="sg-imp-tab"
        :aria-selected="activeTab === tab.id"
        :disabled="Boolean(busyKey)"
        @click="selectTab(tab.id)"
      >
        <component :is="tab.icon" class="h-4 w-4" aria-hidden="true" />{{ tab.label }}
      </button>
    </div>
    <div class="sg-imp-panel" role="tabpanel">
      <ProjectPresetImportList
        v-show="activeTab === 'preset'"
        :report="report"
        :cards="presetCards"
        :loading="loading"
        :busy-key="busyKey"
        @refresh="loadPresets(true)"
        @select="error = ''"
        @import="submit"
        @open-existing="openExisting"
        @copy-error="emit('notify', t('common.copyFailed'), 'err')"
      />
      <template v-if="activeTab !== 'preset'">
        <div v-if="activeTab === 'url'">
          <label :for="urlId" class="st-label">{{ t("ruleHistory.remoteUrl") }}</label>
          <el-input
            :id="urlId"
            v-model="url"
            class="mono"
            clearable
            spellcheck="false"
            inputmode="url"
            :placeholder="ruleSet ? 'https://example.org/rulesets/games.list' : 'https://example.org/rules/streaming.ini'"
            :disabled="Boolean(busyKey)"
            @input="error = ''"
            @keydown.enter.prevent="submit()"
          />
          <p class="st-hint mt-1.5">{{ formats }}</p>
        </div>
        <div v-else>
          <input ref="fileInput" type="file" hidden :accept="accepted" @change="chooseFile" />
          <button
            type="button"
            class="sg-imp-drop"
            :class="{ 'is-active': dragging, 'has-file': file }"
            :disabled="Boolean(busyKey)"
            @dragover.prevent="dragging = true"
            @dragleave="dragging = false"
            @drop.prevent="selectFile($event.dataTransfer?.files[0])"
            @click="fileInput?.click()"
          >
            <FileCheck2 v-if="file" class="h-6 w-6" />
            <FileUp v-else class="h-6 w-6" />
            <strong>{{ file?.name || t("rules.chooseImportFile") }}</strong>
            <span v-if="file">{{ Math.ceil(file.size / 1024) }} KB · {{ t("rules.chooseAnotherFile") }}</span>
            <span v-else>{{ formats }}</span>
          </button>
        </div>
        <div v-if="ruleSet" class="sg-imp-options">
          <div>
            <label class="st-label" :for="nameId">{{ t("remoteConfig.name") }}</label>
            <el-input
              :id="nameId"
              v-model="name"
              maxlength="120"
              :disabled="Boolean(busyKey)"
              :placeholder="t('rules.automaticName')"
            />
          </div>
          <div>
            <label class="st-label">{{ t("rules.ruleSetBehavior") }}</label>
            <UiSelect
              v-model="behavior"
              :options="behaviorOptions"
              :disabled="Boolean(busyKey)"
              :aria-label="t('rules.ruleSetBehavior')"
            />
          </div>
          <UiCheckbox v-model="skipInvalid" :label="t('rules.ruleSetSkipInvalid')" :disabled="Boolean(busyKey)" />
        </div>
      </template>
      <p v-if="activeTab === 'preset' && catalogError" class="sg-imp-error" role="alert">{{ catalogError }}</p>
      <p v-if="error" class="sg-imp-error" role="alert">{{ error }}</p>
    </div>
    <template v-if="activeTab !== 'preset'" #footer>
      <UiButton :disabled="Boolean(busyKey)" @click="emit('update:open', false)">{{ t("common.cancel") }}</UiButton>
      <UiButton
        variant="primary"
        :loading="Boolean(busyKey)"
        :disabled="activeTab === 'url' ? !url.trim() : !file"
        @click="submit()"
      >{{ t("ruleHistory.import") }}</UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.sg-imp-tabs {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 3px;
  padding: 4px;
  border-radius: var(--st-r-lg);
  background: var(--st-bg-soft);
  border: 1px solid var(--st-line);
}
.sg-imp-tab {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 36px;
  color: var(--st-ink-2);
  border-radius: var(--st-r-md);
  font-size: 13px;
  font-weight: 550;
}
.sg-imp-tab[aria-selected="true"] {
  color: var(--st-brand-text);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}
.sg-imp-panel {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 16px;
  padding-top: 16px;
}
.sg-imp-drop {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  width: 100%;
  min-height: 146px;
  padding: 18px 12px;
  border: 1px dashed var(--st-line-2);
  border-radius: var(--st-r-lg);
  background: var(--st-bg-soft);
  font-size: 12px;
  line-height: 1.6;
  color: var(--st-ink-3);
  overflow-wrap: anywhere;
}
.sg-imp-drop > * {
  pointer-events: none;
}
.sg-imp-drop strong {
  font-size: 14px;
  font-weight: 600;
  color: var(--st-ink);
  max-width: 100%;
}
.sg-imp-drop svg {
  color: var(--st-brand-text);
}
.sg-imp-drop.is-active,
.sg-imp-drop:hover,
.sg-imp-drop.has-file {
  background: var(--st-brand-soft);
  border-color: var(--st-brand);
}
.sg-imp-options {
  display: grid;
  grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
  gap: 10px 12px;
}
.sg-imp-options :deep(.el-checkbox) {
  grid-column: 1 / -1;
  height: auto;
  min-height: 36px;
  white-space: normal;
}
.sg-imp-error {
  color: var(--st-danger);
  font-size: 13px;
  overflow-wrap: anywhere;
}
@media (max-width: 519px) {
  .sg-imp-options {
    grid-template-columns: minmax(0, 1fr);
  }
  .sg-imp-tab {
    font-size: 12.5px;
  }
  .sg-imp-tab svg {
    display: none;
  }
  .sg-imp-panel {
    padding-top: 12px;
    gap: 12px;
  }
  .sg-imp-drop {
    min-height: 108px;
    padding: 12px;
  }
}
@media (max-height: 620px) {
  .sg-imp-drop {
    min-height: 80px;
    gap: 3px;
    padding: 8px 10px;
  }
  .sg-imp-drop svg {
    display: none;
  }
}
</style>
