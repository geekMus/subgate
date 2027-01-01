<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleDetail, RuleSetImportInput, RuleSetImportResponse, RuleSummary } from "@shared/types";
import { CircleAlert, FileCheck2, FileUp, Import, Link2, Package, RefreshCw, Upload } from "lucide-vue-next";
import { computed, nextTick, ref, shallowRef, useId, useTemplateRef, watch } from "vue";
import { api } from "../../api";
import { formatBytes } from "../../format";
import UiButton from "../ui/UiButton.vue";
import UiCheckbox from "../ui/UiCheckbox.vue";
import UiDialog from "../ui/UiDialog.vue";
import RuleSetBehaviorField from "./RuleSetBehaviorField.vue";
import RuleTabs from "./RuleTabs.vue";
import { vRuleReveal } from "./ruleMotion";
import ProjectPresetImportList from "./ProjectPresetImportList.vue";
import { buildMergedPresetCards, findExistingPresetRule, type PresetChannel, type PresetReport } from "./presetMatch";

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
const panelId = useId();
const panel = useTemplateRef("panel");
const importAlert = useTemplateRef("importAlert");
const report = ref<PresetReport | null>(null);
const loading = ref(false);
const busyKey = ref("");
const error = ref("");
const catalogError = ref("");
const visibleError = computed(() => error.value || (activeTab.value === "preset" && !loading.value ? catalogError.value : ""));
const url = ref("");
const urlId = useId();
const name = ref("");
const nameId = useId();
const behavior = ref("auto");
const skipInvalid = ref(false);
const fileInput = useTemplateRef("fileInput");
const file = ref<File | null>(null);
const dragging = ref(false);
const sizeLimitMb = computed(() => props.ruleSet ? 1 : 2);
const accepted = computed(() => props.ruleSet ? ".list,.txt,.yaml,.yml,.json" : ".ini,.json");
const formats = computed(() => props.ruleSet ? t("rules.setImportFormats") : t("rules.ruleImportFormats"));
const presetCards = computed(() => buildMergedPresetCards(
  report.value,
  (id, channel, sourceUrl) => findExistingPresetRule(props.existingRules, id, channel, sourceUrl)?.id ?? null,
  true,
));

const resizeAnimation = shallowRef<Animation>();

function stopResize() {
  resizeAnimation.value?.cancel();
  resizeAnimation.value = undefined;
}

let requestId = 0;
async function loadPresets(refresh = false) {
  const request = ++requestId;
  loading.value = true;
  if (!refresh) catalogError.value = "";
  error.value = "";
  try {
    const fetchReport = props.ruleSet
      ? (refresh ? api.refreshRuleSetPresets : api.ruleSetPresets)
      : (refresh ? api.refreshProjectRules : api.projectRules);
    const result = await fetchReport();
    if (request === requestId) {
      report.value = result;
      catalogError.value = "";
    }
  } catch (err) {
    if (request === requestId) catalogError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    if (request === requestId) loading.value = false;
  }
}

watch(() => props.open, (open) => {
  if (!open) {
    requestId++;
    stopResize();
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

watch(visibleError, (message) => {
  if (message) importAlert.value?.scrollIntoView({ block: "nearest" });
}, { flush: "post" });

async function selectTab(tab: ImportTab) {
  if (tab === activeTab.value) return;
  const dialog = panel.value?.closest<HTMLElement>(".sg-import-dialog");
  const previousHeight = dialog?.offsetHeight;
  stopResize();
  panel.value?.closest(".st-dialog-body")?.scrollTo({ top: 0 });
  activeTab.value = tab;
  error.value = "";
  dragging.value = false;

  if (!previousHeight || !dialog?.animate || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  await nextTick();
  if (!props.open || tab !== activeTab.value) return;
  const nextHeight = dialog.offsetHeight;
  if (nextHeight === previousHeight) return;
  const animation = dialog.animate(
    [{ height: previousHeight + "px" }, { height: nextHeight + "px" }],
    { duration: 240, easing: "cubic-bezier(.22, 1, .36, 1)" },
  );
  resizeAnimation.value = animation;
  animation.onfinish = animation.oncancel = () => {
    if (resizeAnimation.value === animation) resizeAnimation.value = undefined;
  };
}

function selectFile(input?: File) {
  dragging.value = false;
  if (!input || busyKey.value) return;
  error.value = "";
  file.value = null;
  if (input.size > sizeLimitMb.value * 1024 * 1024) {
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
    :dialog-class="resizeAnimation ? 'sg-import-dialog is-resizing' : 'sg-import-dialog'"
    :title="ruleSet ? t('rules.importRuleSet') : t('rules.importRouting')"
    @update:open="(value) => !value && !busyKey && emit('update:open', false)"
  >
    <template #icon>
      <span class="st-head-icon" :class="ruleSet ? 'st-head-icon--violet' : 'st-head-icon--blue'" aria-hidden="true">
        <Upload class="h-4 w-4" />
      </span>
    </template>
    <template v-if="activeTab === 'preset' && (report?.enabled || catalogError)" #header-actions>
      <div class="sg-preset-tools">
        <UiButton
          variant="ghost"
          size="sm"
          :aria-label="t('rules.refreshPresets')"
          :loading="loading"
          :disabled="Boolean(busyKey)"
          @click="loadPresets(true)"
        >
          <RefreshCw v-if="!loading" class="h-3.5 w-3.5" aria-hidden="true" />{{ t("admin.refresh") }}
        </UiButton>
      </div>
    </template>
    <div class="sg-imp-methods">
      <RuleTabs class="sg-imp-tabs" :class="{ 'is-set': ruleSet }" :aria-label="t('admin.importMethod')">
        <button
          v-for="tab in tabs"
          :id="panelId + '-' + tab.id"
          :key="tab.id"
          type="button"
          role="tab"
          class="sg-imp-tab"
          :tabindex="activeTab === tab.id ? 0 : -1"
          :aria-selected="activeTab === tab.id"
          :aria-controls="panelId"
          :disabled="Boolean(busyKey)"
          @click="selectTab(tab.id)"
        >
          <component :is="tab.icon" class="h-4 w-4" aria-hidden="true" />{{ tab.label }}
        </button>
      </RuleTabs>
    </div>
    <div
      :id="panelId"
      ref="panel"
      v-rule-reveal="activeTab"
      class="sg-imp-panel"
      role="tabpanel"
      :aria-labelledby="panelId + '-' + activeTab"
    >
      <div v-if="activeTab !== 'preset'" class="sg-imp-source">
        <template v-if="activeTab === 'url'">
          <label :for="urlId" class="st-label">{{ ruleSet ? t("ruleEditor.rulesetUrl") : t("admin.ruleUrl") }}</label>
          <el-input
            :id="urlId"
            v-model="url"
            class="mono"
            clearable
            spellcheck="false"
            inputmode="url"
            :placeholder="ruleSet ? 'https://example.org/games.list' : 'https://example.org/rules.ini'"
            :disabled="Boolean(busyKey)"
            @input="error = ''"
            @keydown.enter.prevent="submit()"
          >
            <template #prefix><Link2 class="h-4 w-4" aria-hidden="true" /></template>
          </el-input>
        </template>
        <template v-else>
          <input ref="fileInput" type="file" hidden :accept="accepted" @change="chooseFile" />
          <button
            type="button"
            class="sg-imp-drop"
            :class="{ 'is-active': dragging, 'has-file': file }"
            :title="file?.name"
            :disabled="Boolean(busyKey)"
            @dragover.prevent="dragging = true"
            @dragleave="dragging = false"
            @drop.prevent="selectFile($event.dataTransfer?.files[0])"
            @click="fileInput?.click()"
          >
            <FileCheck2 v-if="file" class="h-6 w-6 shrink-0" aria-hidden="true" />
            <FileUp v-else class="h-6 w-6 shrink-0" aria-hidden="true" />
            <span class="min-w-0">
              <strong>{{ file?.name || t("rules.chooseImportFile") }}</strong>
              <span v-if="file" class="block">{{ formatBytes(file.size) }}</span>
            </span>
            <span v-if="file" class="sg-imp-replace">{{ t("rules.chooseAnotherFile") }}</span>
          </button>
        </template>
        <p class="sg-imp-formats">
          <span>{{ formats }}</span>
          <span class="shrink-0">{{ t("rules.importSizeLimit", { size: sizeLimitMb }) }}</span>
        </p>
      </div>
      <p v-if="visibleError" ref="importAlert" class="sg-imp-error" role="alert">
        <CircleAlert class="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />{{ visibleError }}
      </p>
      <ProjectPresetImportList
        v-show="activeTab === 'preset' && (report !== null || loading)"
        :report="report"
        :cards="presetCards"
        :loading="loading"
        :busy-key="busyKey"
        @select="error = ''"
        @import="submit"
        @open-existing="openExisting"
        @copy-error="emit('notify', t('common.copyFailed'), 'err')"
      />
      <div v-if="ruleSet && activeTab !== 'preset'" class="sg-imp-options">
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
        <RuleSetBehaviorField v-model="behavior" auto-detect :disabled="Boolean(busyKey)" />
        <UiCheckbox v-model="skipInvalid" :label="t('rules.ruleSetSkipInvalid')" :disabled="Boolean(busyKey)" />
      </div>
    </div>
    <template v-if="activeTab !== 'preset'" #footer>
      <UiButton :disabled="Boolean(busyKey)" @click="emit('update:open', false)">{{ t("common.cancel") }}</UiButton>
      <UiButton
        variant="primary"
        :loading="Boolean(busyKey)"
        :disabled="activeTab === 'url' ? !url.trim() : !file"
        @click="submit()"
      >
        <Import v-if="!busyKey" class="h-4 w-4" aria-hidden="true" />{{ t("ruleHistory.import") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
:global(.sg-import-dialog.st-el-dialog .st-dialog-head),
:global(.sg-import-dialog .st-dialog-heading) {
  align-items: center;
  gap: 8px;
}
:global(.sg-import-dialog .el-button.st-dialog-close) { margin-top: 0; }
:global(.sg-import-dialog.st-el-dialog .st-dialog-body) {
  padding-top: 0;
  scroll-padding-top: 80px;
}
/* The new panel is at full height before the dialog has finished growing. */
:global(.sg-import-dialog.is-resizing .st-dialog-body) {
  overflow-y: hidden;
}
.sg-preset-tools :deep(.el-button.st-btn) {
  padding-inline: 6px;
  color: var(--st-brand-text);
}
.sg-imp-methods {
  position: sticky;
  top: 0;
  z-index: 1;
  background: var(--st-bg);
  padding-block: 16px;
}
.sg-imp-tabs.sg-rule-tabs.is-set { --tab-color: var(--st-violet); }
.sg-imp-tabs .sg-imp-tab {
  min-height: 36px;
  font-size: 13px;
}
.sg-imp-panel {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 16px;
}
.sg-imp-formats {
  display: flex;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 2px 8px;
  margin-top: 7px;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
  text-wrap: pretty;
}
.sg-imp-drop {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 12px;
  width: 100%;
  min-height: 84px;
  padding: 14px 16px;
  border: 1px dashed var(--st-line-2);
  border-radius: var(--st-r-lg);
  background: var(--st-bg-soft);
  text-align: left;
  font-size: 12px;
  line-height: 1.6;
  color: var(--st-ink-3);
  overflow-wrap: anywhere;
  transition: background-color var(--st-t), border-color var(--st-t);
}
.sg-imp-drop > * {
  pointer-events: none;
}
.sg-imp-drop strong {
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
}
.sg-imp-drop.has-file strong {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.sg-imp-drop svg,
.sg-imp-replace {
  color: var(--st-brand-text);
}
.sg-imp-replace {
  flex: none;
  margin-left: auto;
  font-weight: 550;
}
.sg-imp-drop.has-file {
  border-style: solid;
  border-color: var(--st-line);
}
.sg-imp-drop.has-file svg { color: var(--st-ok); }
.sg-imp-drop.is-active,
.sg-imp-drop:focus-visible,
.sg-imp-drop:hover:not(:disabled) {
  background: var(--st-brand-soft);
  border-color: var(--st-brand);
}
.sg-imp-options {
  display: grid;
  grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
  gap: 10px 12px;
  padding-top: 14px;
  border-top: 1px solid var(--st-line);
}
.sg-imp-options :deep(.el-checkbox) {
  grid-column: 1 / -1;
  height: auto;
  min-height: 36px;
  white-space: normal;
}
.sg-imp-error {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 10px 12px;
  border-radius: var(--st-r-md);
  background: var(--st-danger-soft);
  color: var(--st-danger);
  font-size: 13px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-preset-tools :deep(.el-button) { min-height: 36px; }
}
@media (max-width: 519px) {
  .sg-imp-methods { padding-block: 12px; }
  .sg-imp-panel { gap: 12px; }
  .sg-imp-options { grid-template-columns: minmax(0, 1fr); padding-top: 12px; }
  .sg-imp-drop { min-height: 72px; padding: 12px; gap: 8px; }
}
@media (max-width: 429px) {
  .sg-imp-tabs.sg-rule-tabs .sg-imp-tab {
    flex-direction: column;
    gap: 4px;
    padding: 6px 2px;
    font-size: 12px;
  }
}
@media (max-width: 379px) {
  :global(.sg-import-dialog .st-dialog-heading .st-head-icon) { display: none; }
  :global(.sg-import-dialog .st-dialog-title) { font-size: 15px; }
}
@media (max-height: 620px) {
  :global(.sg-import-dialog.st-el-dialog .st-dialog-head),
  :global(.sg-import-dialog.st-el-dialog .st-dialog-foot) { padding-block: 8px; }
  :global(.sg-import-dialog.st-el-dialog .st-dialog-body) { padding-bottom: 8px; }
  .sg-imp-methods { padding-block: 8px; }
  .sg-imp-panel { gap: 10px; }
  .sg-imp-options { padding-top: 10px; row-gap: 8px; }
  .sg-imp-drop { min-height: 56px; padding: 8px 10px; }
}
@media (min-width: 520px) and (max-height: 440px) {
  .sg-imp-panel { gap: 8px; }
  .sg-imp-formats { margin-top: 4px; }
  .sg-imp-options { padding-top: 0; border-top: 0; row-gap: 4px; }
}
</style>
