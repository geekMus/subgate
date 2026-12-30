<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { FileJson, FileUp, Link2, Sparkles, Upload } from "lucide-vue-next";
import { t } from "@shared/i18n";
import type { ProjectRulesReport, RuleDetail, RuleSummary } from "@shared/types";
import {
  buildMergedPresetCards,
  findExistingPresetRule,
  type MergedPresetCard,
} from "./presetMatch";
import ProjectPresetImportList from "./ProjectPresetImportList.vue";
import { api, ApiError } from "../../api";
import { copyToClipboard } from "../../clipboard";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";

const MAX_IMPORT_BYTES = 2 * 1024 * 1024;

const props = withDefaults(
  defineProps<{
    open: boolean;
    existingRules?: readonly Pick<RuleSummary, "id" | "source">[];
  }>(),
  { existingRules: () => [] },
);

const emit = defineEmits<{
  "update:open": [value: boolean];
  imported: [detail: RuleDetail];
  openExisting: [ruleId: string];
  notify: [message: string, kind?: "ok" | "err"];
}>();

type ImportTab = "preset" | "url" | "file";

const activeTab = ref<ImportTab>("preset");
const presetReport = ref<ProjectRulesReport | null>(null);
const presetLoading = ref(false);
const presetRefreshing = ref(false);
const busyAction = ref<string | null>(null);
const importUrl = ref("");
const urlImporting = ref(false);
const fileImporting = ref(false);
const dragActive = ref(false);
const errorMessage = ref("");
const fileInputRef = ref<HTMLInputElement | null>(null);

const presetCards = computed<MergedPresetCard[]>(() =>
  buildMergedPresetCards(
    presetReport.value,
    (id, channel, publicUrl) =>
      findExistingPresetRule(props.existingRules, id, channel, publicUrl)?.id ?? null,
  ),
);

async function loadPresets(): Promise<void> {
  presetLoading.value = true;
  errorMessage.value = "";
  try {
    presetReport.value = await api.projectRules();
  } catch (err) {
    errorMessage.value = err instanceof ApiError ? err.message : String(err);
  } finally {
    presetLoading.value = false;
  }
}

async function refreshPresets(): Promise<void> {
  presetRefreshing.value = true;
  errorMessage.value = "";
  try {
    const next = await api.refreshProjectRules();
    presetReport.value = presetReport.value ? { ...presetReport.value, ...next } : next;
    emit("notify", t("ruleHistory.projectRulesRefreshed"), "ok");
  } catch (err) {
    errorMessage.value = err instanceof ApiError ? err.message : String(err);
  } finally {
    presetRefreshing.value = false;
  }
}

watch(
  () => props.open,
  (open) => {
    if (!open) return;
    errorMessage.value = "";
    dragActive.value = false;
    if (!presetLoading.value) {
      void loadPresets();
    }
  },
);

function closeDialog(): void {
  emit("update:open", false);
}

function openExistingRule(ruleId: string): void {
  emit("openExisting", ruleId);
  closeDialog();
}

async function importPreset(payload: { card: MergedPresetCard; channel: "stable" | "test" }): Promise<void> {
  const { card, channel } = payload;
  const key = `${card.id}:${channel}`;
  busyAction.value = key;
  errorMessage.value = "";
  try {
    const detail = await api.importRule({ presetId: card.id, channel });
    emit("imported", detail);
    closeDialog();
  } catch (err) {
    errorMessage.value = err instanceof ApiError ? err.message : String(err);
  } finally {
    busyAction.value = null;
  }
}

async function copyPresetLink(payload: { id: string; channel: "stable" | "test"; url: string }): Promise<void> {
  if (!payload.url) return;
  try {
    await copyToClipboard(payload.url);
    emit("notify", t("ruleHistory.ruleLinkCopied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

async function submitUrlImport(): Promise<void> {
  const trimmed = importUrl.value.trim();
  if (!trimmed) {
    errorMessage.value = t("ruleHistory.enterRuleImportUrl");
    return;
  }
  urlImporting.value = true;
  errorMessage.value = "";
  try {
    const detail = await api.importRule({ url: trimmed });
    importUrl.value = "";
    emit("imported", detail);
    closeDialog();
  } catch (err) {
    errorMessage.value = err instanceof ApiError ? err.message : String(err);
  } finally {
    urlImporting.value = false;
  }
}

async function processFile(file: File | null | undefined): Promise<void> {
  if (!file) return;
  if (file.size > MAX_IMPORT_BYTES) {
    errorMessage.value = t("ruleHistory.importedRuleFileCannotExceed2");
    return;
  }
  fileImporting.value = true;
  errorMessage.value = "";
  try {
    const text = await file.text();
    let parsed: unknown;
    try {
      parsed = JSON.parse(text);
    } catch {
      errorMessage.value = t("admin.fileContentNotValidJson");
      return;
    }
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      errorMessage.value = t("ruleHistory.importedRuleMustJsonObject");
      return;
    }
    const detail = await api.importRule(parsed as Record<string, unknown>);
    emit("imported", detail);
    closeDialog();
  } catch (err) {
    errorMessage.value = err instanceof ApiError ? err.message : String(err);
  } finally {
    fileImporting.value = false;
    if (fileInputRef.value) fileInputRef.value.value = "";
  }
}

function onFileChange(event: Event): void {
  const input = event.target as HTMLInputElement | null;
  void processFile(input?.files?.[0]);
}

function onDropFile(event: DragEvent): void {
  dragActive.value = false;
  void processFile(event.dataTransfer?.files?.[0]);
}
</script>

<template>
  <UiDialog
    :open="open"
    size="lg"
    :title="t('admin.importRule')"
    :description="t('ruleHistory.importProjectPresetsRemoteUrlLocal')"
    @update:open="(val) => !val && closeDialog()"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--blue" aria-hidden="true">
        <Upload class="h-4 w-4" />
      </span>
    </template>
    <div class="sg-imp">
      <div class="sg-imp-tabs" role="tablist" :aria-label="t('admin.importMethod')">
        <button
          type="button"
          role="tab"
          class="sg-imp-tab"
          :class="{ 'is-active': activeTab === 'preset' }"
          :aria-selected="activeTab === 'preset'"
          @click="activeTab = 'preset'; errorMessage = ''"
        >
          <Sparkles class="h-3.5 w-3.5" aria-hidden="true" />
          <span>{{ t("admin.projectPresets") }}</span>
        </button>
        <button
          type="button"
          role="tab"
          class="sg-imp-tab"
          :class="{ 'is-active': activeTab === 'url' }"
          :aria-selected="activeTab === 'url'"
          @click="activeTab = 'url'; errorMessage = ''"
        >
          <Link2 class="h-3.5 w-3.5" aria-hidden="true" />
          <span>{{ t("ruleHistory.remoteUrl") }}</span>
        </button>
        <button
          type="button"
          role="tab"
          class="sg-imp-tab"
          :class="{ 'is-active': activeTab === 'file' }"
          :aria-selected="activeTab === 'file'"
          @click="activeTab = 'file'; errorMessage = ''"
        >
          <FileUp class="h-3.5 w-3.5" aria-hidden="true" />
          <span>{{ t("ruleHistory.localFile") }}</span>
        </button>
      </div>

      <div v-if="activeTab === 'preset'" class="sg-imp-panel" role="tabpanel">
        <ProjectPresetImportList
          :report="presetReport"
          :loading="presetLoading"
          :refreshing="presetRefreshing"
          :cards="presetCards"
          :busy-action="busyAction"
          :hint="t('ruleHistory.stableTracksMainTestTracksDev')"
          allow-open-existing
          @refresh="refreshPresets"
          @import="importPreset"
          @open-existing="openExistingRule"
          @copy-link="copyPresetLink"
        />
      </div>

      <div v-else-if="activeTab === 'url'" class="sg-imp-panel" role="tabpanel">
        <div class="sg-imp-panel-card">
          <label class="st-label !m-0" for="sg-rule-import-url">{{ t("ruleHistory.ruleJsonUrl") }}</label>
          <el-input
            id="sg-rule-import-url"
            v-model="importUrl"
            class="mono sg-imp-url-input"
            spellcheck="false"
            clearable
            placeholder="https://raw.githubusercontent.com/geekMus/subgate/main/rules/presets/subgate-online-full-cf.ini"
            :aria-label="t('ruleHistory.ruleJsonUrl')"
            @keyup.enter="submitUrlImport"
          >
            <template #prefix>
              <Link2 class="h-3.5 w-3.5" aria-hidden="true" />
            </template>
          </el-input>
          <p class="sg-imp-subhint">
            {{ t("ruleHistory.supportsJsonRuleFilesGeneratedExport") }}
          </p>
        </div>
      </div>

      <div v-else class="sg-imp-panel" role="tabpanel">
        <div
          class="sg-imp-dropzone"
          :class="{ 'is-drag': dragActive }"
          @dragenter.prevent="dragActive = true"
          @dragover.prevent="dragActive = true"
          @dragleave.prevent="dragActive = false"
          @drop.prevent="onDropFile"
          @click="fileInputRef?.click()"
        >
          <input
            ref="fileInputRef"
            type="file"
            accept=".json,application/json"
            class="sr-only"
            @change="onFileChange"
          />
          <span class="sg-imp-drop-icon-box" aria-hidden="true">
            <FileJson class="h-5 w-5" />
          </span>
          <p class="sg-imp-drop-title">
            {{ fileImporting ? t("ruleHistory.importing") : t("ruleHistory.dragJsonFileHereClickSelect") }}
          </p>
          <p class="sg-imp-subhint">{{ t("ruleHistory.onlyJsonRuleFilesGeneratedExport") }}</p>
          <span class="sg-imp-drop-action">
            <Upload class="h-3.5 w-3.5" aria-hidden="true" />
            <span>{{ t("admin.chooseJsonFile") }}</span>
          </span>
        </div>
      </div>

      <p v-if="errorMessage" class="sg-imp-error" role="alert">{{ errorMessage }}</p>
    </div>

    <template #footer>
      <UiButton type="button" variant="quiet" size="sm" @click="closeDialog">{{ t("common.close") }}</UiButton>
      <UiButton
        v-if="activeTab === 'url'"
        type="button"
        variant="primary"
        size="sm"
        :loading="urlImporting"
        :disabled="!importUrl.trim()"
        @click="submitUrlImport"
      >
        {{ t("ruleHistory.importNewDraft") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.sg-imp {
  display: flex;
  flex-direction: column;
  gap: 14px;
  height: auto;
  min-height: 0;
  overflow: visible;
}
.sg-imp-tabs {
  flex: none;
  display: flex;
  gap: 6px;
  padding: 5px;
  border-radius: 12px;
  background: var(--st-bg-soft);
  border: 1px solid var(--st-line);
}
.sg-imp-tab {
  flex: 1;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 38px;
  padding: 0 12px;
  border: 1px solid transparent;
  border-radius: 9px;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  transition: background-color 140ms ease, color 140ms ease, border-color 140ms ease, box-shadow 140ms ease;
}
.sg-imp-tab:hover {
  color: var(--st-ink);
}
.sg-imp-tab.is-active {
  background: var(--st-bg);
  color: var(--st-brand-text);
  border-color: var(--st-brand-line);
  font-weight: 600;
  box-shadow: var(--st-shadow-1);
}
.sg-imp-panel {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 10px;
  min-height: 0;
  overflow: visible;
}
.sg-imp-panel-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 16px;
  border: 1px solid var(--st-line);
  border-radius: 14px;
  background:
    radial-gradient(240px 100px at 96% 0%, color-mix(in srgb, var(--st-brand) 9%, transparent), transparent 72%),
    var(--st-bg);
  box-shadow: var(--st-shadow-1);
}
.sg-imp-url-input :deep(.el-input__wrapper) {
  min-height: 40px;
  border-radius: 10px;
}
.sg-imp-subhint {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-ink-3);
}
.sg-imp-dropzone {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 196px;
  padding: 28px 18px;
  border: 1.5px dashed var(--st-line-2);
  border-radius: 14px;
  background:
    radial-gradient(color-mix(in srgb, var(--st-brand) 14%, transparent) 1px, transparent 1px),
    var(--st-bg-soft);
  background-size: 16px 16px;
  text-align: center;
  cursor: pointer;
  box-shadow: var(--st-shadow-1);
  transition: border-color 140ms ease, background-color 140ms ease, box-shadow 140ms ease;
}
.sg-imp-dropzone:hover,
.sg-imp-dropzone.is-drag {
  border-color: var(--st-brand);
  background-color: var(--st-brand-soft);
}
.sg-imp-drop-icon-box {
  display: inline-grid;
  place-items: center;
  width: 48px;
  height: 48px;
  border: 1px solid var(--st-brand-line);
  border-radius: 14px;
  background: var(--st-bg);
  color: var(--st-brand-text);
  box-shadow: var(--st-shadow-1);
}
.sg-imp-drop-action {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 34px;
  margin-top: 4px;
  padding: 0 14px;
  border: 1px solid var(--st-brand-line);
  border-radius: 9px;
  background: color-mix(in srgb, var(--st-bg) 82%, var(--st-brand-soft));
  color: var(--st-brand-text);
  font-size: 12px;
  font-weight: 600;
}
.sg-imp-drop-title {
  margin: 0;
  font-size: 13.5px;
  font-weight: 600;
  color: var(--st-ink);
}
.sg-imp-error {
  flex: none;
  margin: 0;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--st-danger-soft, rgba(220, 38, 38, 0.08));
  color: var(--st-danger, #dc2626);
  font-size: 12.5px;
  line-height: 1.45;
}
@media (max-width: 639px) {
  .sg-imp-tabs {
    flex-direction: column;
  }
}
</style>
