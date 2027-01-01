<script setup lang="ts">
import { ArrowLeft, Check, ChevronDown, FileInput, FileJson, FileUp, FolderInput, Layers, Link2, Loader2 } from "lucide-vue-next";
import UiDialog from "../ui/UiDialog.vue";
import UiButton from "../ui/UiButton.vue";
import UiSelect from "../ui/UiSelect.vue";
import UiCollapse from "../ui/UiCollapse.vue";
import { computed, ref } from "vue";
import { t } from "@shared/i18n";
import { copyRemoteConfigTags, internalRuleId, normalizeHexColor, tagStyle } from "@shared/remoteConfig";
import {
  REMOTE_CONFIG_MAX_ITEMS,
  REMOTE_CONFIG_TRANSFER_MAX_ITEMS,
  parseRemoteConfigTransferText,
  type RemoteConfigImportParseErrorCode,
  type RemoteConfigTransferGroup,
  type RemoteConfigTransferItem,
} from "@shared/remoteConfigTransfer";
import type { RemoteConfigItem, RemoteConfigPresetItem } from "@shared/types";
import { api } from "../../api";
import { POPUP_OFFSET } from "../../popupOffset";
import { remoteItemError, validateGroupName } from "./validation";

const props = defineProps<{ items: RemoteConfigItem[]; groups: { name: string }[] }>();
const emit = defineEmits<{
  apply: [items: RemoteConfigItem[], firstGroup?: string];
  notify: [message: string, tone: "ok" | "err"];
}>();

type ImportConflictMode = "skip" | "overwrite" | "append";
type ImportStep = "pick" | "preview";

interface ImportItemDraft extends RemoteConfigTransferItem {
  key: string;
  selected: boolean;
}

interface ImportGroupDraft {
  key: string;
  sourceGroup: string;
  items: ImportItemDraft[];
  destinationMode: string;
  customDestination: string;
  expanded: boolean;
}

type ImportAction = "unselected" | "invalid" | "new" | "overwrite" | "skip" | "append";

interface ImportPlan {
  actions: Map<string, ImportAction>;
  errors: Map<string, string>;
  selectable: number;
  selected: number;
  imported: number;
  newCount: number;
  overwriteCount: number;
  skipCount: number;
  appendCount: number;
  added: number;
  projected: number;
}

const importDialogOpen = ref(false);
const importStep = ref<ImportStep>("pick");
const importSourceMode = ref<"url" | "file">("url");
const importPasteText = ref("");
const importUrl = ref("");
const importUrlLoading = ref(false);
const importError = ref("");
const importDragging = ref(false);
const importFileInput = ref<HTMLInputElement | null>(null);
const importGroups = ref<ImportGroupDraft[]>([]);
const importConflictMode = ref<ImportConflictMode>("skip");
const importApplyDefault = ref(true);
const IMPORT_FILE_MAX_BYTES = 4 * 1024 * 1024;

const importDialogDescription = computed(() =>
  importStep.value === "pick"
    ? t("configTransfer.pickProjectPresetEnterRemoteUrl")
    : t("configTransfer.selectGroupsRuleConfigItemsImport"),
);

function importParseErrorMessage(code: RemoteConfigImportParseErrorCode) {
  switch (code) {
    case "invalid_json":
      return t("admin.fileContentNotValidJson");
    case "invalid_format":
      return t("configTransfer.importFileNotValidRuleConfig");
    case "empty":
      return t("configTransfer.importFileContainsNoRuleConfigs");
    case "too_many":
      return t("configTransfer.importFileContainsTooManyRule", {
        count: REMOTE_CONFIG_TRANSFER_MAX_ITEMS,
      });
  }
}

function buildImportDrafts(groups: RemoteConfigTransferGroup[]): ImportGroupDraft[] {
  return groups.map((group, groupIndex) => ({
    key: `import-group-${groupIndex}`,
    sourceGroup: group.name,
    destinationMode: "original",
    customDestination: "",
    expanded: false,
    items: group.items.map((item, itemIndex) => ({
      key: `import-item-${groupIndex}-${itemIndex}`,
      label: item.label,
      url: item.url,
      tags: copyRemoteConfigTags(item.tags),
      isDefault: item.isDefault,
      ...(item.builtinId ? { builtinId: item.builtinId } : {}),
      ...(item.dynamicRuleId ? { dynamicRuleId: item.dynamicRuleId } : {}),
      selected: true,
    })),
  }));
}

function parseImportText() {
  const text = importPasteText.value.trim();
  if (!text) {
    importError.value = t("configTransfer.chooseJsonFileEnterImportUrl");
    return;
  }
  const result = parseRemoteConfigTransferText(text);
  if (!result.ok) {
    importError.value = importParseErrorMessage(result.code);
    return;
  }
  importGroups.value = buildImportDrafts(result.groups);
  importConflictMode.value = "skip";
  importApplyDefault.value = true;
  importError.value = "";
  importStep.value = "preview";
}

async function loadImportFile(file: File) {
  importError.value = "";
  if (file.size > IMPORT_FILE_MAX_BYTES) {
    importError.value = t("configTransfer.importFileCannotExceed4Mb");
    return;
  }
  try {
    const text = await file.text();
    importPasteText.value = text;
    parseImportText();
  } catch {
    importError.value = t("configTransfer.failedReadImportFile");
  }
}

const REMOTE_CONFIG_PRESET_PREFIX = "/api/admin/remote-config-presets/";
const remoteConfigPresets = ref<RemoteConfigPresetItem[]>([]);
const remoteConfigPresetsLoading = ref(false);
const remoteConfigPresetsLoaded = ref(false);
const remoteConfigPresetsError = ref("");
let remoteConfigPresetsPromise: Promise<void> | null = null;

async function ensureRemoteConfigPresets(force = false): Promise<void> {
  if (remoteConfigPresetsLoaded.value && !force) return;
  if (remoteConfigPresetsPromise) return remoteConfigPresetsPromise;
  remoteConfigPresetsLoading.value = true;
  remoteConfigPresetsError.value = "";
  remoteConfigPresetsPromise = (async () => {
    try {
      const res = await api.remoteConfigPresets();
      remoteConfigPresets.value = Array.isArray(res.items) ? res.items : [];
      remoteConfigPresetsLoaded.value = true;
    } catch (err) {
      remoteConfigPresetsError.value =
        err instanceof Error ? err.message : t("configTransfer.failedLoadProjectPresets");
    } finally {
      remoteConfigPresetsLoading.value = false;
      remoteConfigPresetsPromise = null;
    }
  })();
  return remoteConfigPresetsPromise;
}

function findImportPresetByUrl(url: string): RemoteConfigPresetItem | undefined {
  const trimmed = (url ?? "").trim();
  if (!trimmed) return undefined;
  return remoteConfigPresets.value.find((item) => item.url === trimmed);
}

const customImportUrl = computed(() => {
  const trimmed = importUrl.value.trim();
  if (!trimmed) return "";
  return findImportPresetByUrl(trimmed) ? "" : trimmed;
});

async function loadImportFromUrl() {
  if (importUrlLoading.value) return;
  importError.value = "";
  const raw = importUrl.value.trim();
  const isPresetUrl = raw.startsWith(REMOTE_CONFIG_PRESET_PREFIX);
  if (!isPresetUrl && !/^https?:\/\//i.test(raw)) {
    importError.value = t("configTransfer.chooseProjectPresetEnterRuleConfig");
    return;
  }
  importUrlLoading.value = true;
  try {
    const result = await api.fetchRemoteConfigImport(raw);
    importPasteText.value = result.text;
    parseImportText();
  } catch (err) {
    importError.value =
      err instanceof Error ? err.message : t("configTransfer.failedReadRuleConfigUrl");
  } finally {
    importUrlLoading.value = false;
  }
}

function triggerImportFile() {
  importFileInput.value?.click();
}

function onImportFileChange(event: Event) {
  const input = event.target as HTMLInputElement | null;
  const file = input?.files?.[0];
  if (input) input.value = "";
  if (file) void loadImportFile(file);
}

function onImportDragOver(event: DragEvent) {
  if (event.dataTransfer?.types?.includes("Files")) importDragging.value = true;
}

function onImportDrop(event: DragEvent) {
  importDragging.value = false;
  const file = event.dataTransfer?.files?.[0];
  if (file) void loadImportFile(file);
}

function setImportSourceMode(mode: "url" | "file") {
  if (importSourceMode.value === mode) return;
  importSourceMode.value = mode;
  importError.value = "";
}

function resetImportState() {
  importStep.value = "pick";
  importSourceMode.value = "url";
  importPasteText.value = "";
  importUrl.value = "";
  importUrlLoading.value = false;
  importError.value = "";
  importDragging.value = false;
  importGroups.value = [];
  importConflictMode.value = "skip";
  importApplyDefault.value = true;
}

function openImportDialog() {
  resetImportState();
  importDialogOpen.value = true;
  importFileInput.value = null;
  void ensureRemoteConfigPresets();
}

function closeImportDialog() {
  resetImportState();
  importDialogOpen.value = false;
}

function backToImportPick() {
  importStep.value = "pick";
  importError.value = "";
  importGroups.value = [];
}

function effectiveImportDestination(group: ImportGroupDraft) {
  if (group.destinationMode === "original") return group.sourceGroup.trim();
  if (group.destinationMode === "new") return group.customDestination.trim();
  if (group.destinationMode.startsWith("existing:")) {
    return group.destinationMode.slice("existing:".length);
  }
  return group.sourceGroup.trim();
}

function importDestinationOptions(group: ImportGroupDraft) {
  const source = group.sourceGroup.trim();
  const options = [
    {
      value: "original",
      label: t("configTransfer.keepOriginalGroupName", { name: source || t("configTransfer.untitledGroup") }),
    },
  ];
  for (const existing of props.groups) {
    if (existing.name === source) continue;
    options.push({
      value: `existing:${existing.name}`,
      label: t("configTransfer.mergeIntoExistingGroupName", { name: existing.name }),
    });
  }
  options.push({ value: "new", label: t("configTransfer.createSpecifyGroup") });
  return options;
}

function importDestinationHint(group: ImportGroupDraft) {
  const dest = effectiveImportDestination(group);
  const groupError = validateGroupName(dest);
  if (groupError) return groupError;
  const exists = props.items.some((item) => item.group === dest);
  return exists
    ? t("configTransfer.mergePreview", { name: dest })
    : t("configTransfer.createNewGroupName", { name: dest });
}

function importDestinationValid(group: ImportGroupDraft) {
  return !validateGroupName(effectiveImportDestination(group));
}

function importConflictIndex(dest: string, url: string, items: RemoteConfigItem[] = props.items) {
  const trimmedUrl = url.trim();
  return items.findIndex((item) => item.group === dest && item.url.trim() === trimmedUrl);
}

const importPlan = computed<ImportPlan>(() => {
  const actions = new Map<string, ImportAction>();
  const errors = new Map<string, string>();
  let selectable = 0;
  let selected = 0;
  let imported = 0;
  let newCount = 0;
  let overwriteCount = 0;
  let skipCount = 0;
  let appendCount = 0;
  let added = 0;
  for (const group of importGroups.value) {
    const dest = effectiveImportDestination(group);
    for (const item of group.items) {
      if (item.builtinId || item.dynamicRuleId || internalRuleId(item.url)) {
        actions.set(item.key, "invalid");
        errors.set(item.key, t("remoteConfig.managedImportForbidden"));
        continue;
      }
      const error = remoteItemError({
        group: dest,
        label: item.label,
        url: item.url,
        tags: item.tags,
        isDefault: item.isDefault,
      });
      if (error) {
        actions.set(item.key, "invalid");
        errors.set(item.key, error);
        continue;
      }
      selectable += 1;
      if (!item.selected) {
        actions.set(item.key, "unselected");
        continue;
      }
      selected += 1;
      const conflict = importConflictIndex(dest, item.url);
      if (conflict >= 0) {
        if (importConflictMode.value === "skip") {
          actions.set(item.key, "skip");
          skipCount += 1;
          continue;
        }
        if (importConflictMode.value === "overwrite") {
          actions.set(item.key, "overwrite");
          overwriteCount += 1;
          imported += 1;
          continue;
        }
        actions.set(item.key, "append");
        appendCount += 1;
        imported += 1;
        added += 1;
        continue;
      }
      actions.set(item.key, "new");
      newCount += 1;
      imported += 1;
      added += 1;
    }
  }
  return {
    actions,
    errors,
    selectable,
    selected,
    imported,
    newCount,
    overwriteCount,
    skipCount,
    appendCount,
    added,
    projected: props.items.length + added,
  };
});

function importItemError(item: ImportItemDraft) {
  return importPlan.value.errors.get(item.key) ?? "";
}

function importItemAction(item: ImportItemDraft) {
  return importPlan.value.actions.get(item.key) ?? "unselected";
}

function importGroupSelectableItems(group: ImportGroupDraft) {
  return group.items.filter((item) => !importPlan.value.errors.has(item.key));
}

function importGroupSelectedCount(group: ImportGroupDraft) {
  return importGroupSelectableItems(group).filter((item) => item.selected).length;
}

function isImportGroupAll(group: ImportGroupDraft) {
  const items = importGroupSelectableItems(group);
  return items.length > 0 && items.every((item) => item.selected);
}

function isImportGroupPartial(group: ImportGroupDraft) {
  const items = importGroupSelectableItems(group);
  const count = items.filter((item) => item.selected).length;
  return count > 0 && count < items.length;
}

function toggleImportGroup(group: ImportGroupDraft, checked: boolean) {
  for (const item of importGroupSelectableItems(group)) item.selected = checked;
}

function toggleImportItem(item: ImportItemDraft, checked: boolean) {
  item.selected = checked;
}

function selectAllImport() {
  for (const group of importGroups.value) {
    for (const item of importGroupSelectableItems(group)) item.selected = true;
  }
}

function clearImportSelection() {
  for (const group of importGroups.value) {
    for (const item of group.items) item.selected = false;
  }
}

function expandAllImport() {
  for (const group of importGroups.value) group.expanded = true;
}

function collapseAllImport() {
  for (const group of importGroups.value) group.expanded = false;
}

function importActionLabel(action: ImportAction) {
  switch (action) {
    case "new":
      return t("configTransfer.new");
    case "overwrite":
      return t("configTransfer.overwriteExisting");
    case "skip":
      return t("configTransfer.skipExisting");
    case "append":
      return t("configTransfer.appendDuplicate");
    case "invalid":
      return t("configTransfer.cannotImport");
    default:
      return "";
  }
}

function importActionClass(action: ImportAction) {
  switch (action) {
    case "new":
      return "is-new";
    case "overwrite":
      return "is-overwrite";
    case "append":
      return "is-append";
    case "invalid":
      return "is-invalid";
    case "skip":
      return "is-skip";
    default:
      return "";
  }
}

function applyImport() {
  const plan = importPlan.value;
  if (plan.imported <= 0) {
    emit("notify", t("configTransfer.selectLeastOneImportableRuleConfig"), "err");
    return;
  }
  if (plan.projected > REMOTE_CONFIG_MAX_ITEMS) {
    emit("notify", t("configTransfer.importingWouldExceedMaximumCountItems", {
      count: REMOTE_CONFIG_MAX_ITEMS,
    }), "err");
    return;
  }
  let merged: RemoteConfigItem[] = props.items.map((item) => ({
    ...item,
    tags: copyRemoteConfigTags(item.tags),
  }));
  const importedTargets: RemoteConfigItem[] = [];
  const touchedGroups: string[] = [];
  let importedCount = 0;
  for (const group of importGroups.value) {
    const dest = effectiveImportDestination(group);
    for (const item of group.items) {
      const action = plan.actions.get(item.key);
      if (action !== "new" && action !== "overwrite" && action !== "append") continue;
      const tags = copyRemoteConfigTags(item.tags).map((tag) => ({
        text: tag.text.trim(),
        color: normalizeHexColor(tag.color) ?? tag.color.trim(),
      }));
      if (!touchedGroups.includes(dest)) touchedGroups.push(dest);
      if (action === "overwrite") {
        const index = importConflictIndex(dest, item.url, merged);
        if (index >= 0) {
          const existing = merged[index]!;
          const next: RemoteConfigItem = {
            group: dest,
            label: item.label.trim(),
            url: item.url.trim(),
            tags,
            isDefault: importApplyDefault.value ? item.isDefault : existing.isDefault,
          };
          merged[index] = next;
          importedTargets.push(next);
          importedCount += 1;
          continue;
        }
      }
      const next: RemoteConfigItem = {
        group: dest,
        label: item.label.trim(),
        url: item.url.trim(),
        tags,
        isDefault: importApplyDefault.value ? item.isDefault : false,
      };
      merged.push(next);
      importedTargets.push(next);
      importedCount += 1;
    }
  }
  if (importApplyDefault.value) {
    const defaultTarget = importedTargets.find((item) => item.isDefault && merged.includes(item));
    if (defaultTarget) {
      merged = merged.map((item) => ({ ...item, isDefault: item === defaultTarget }));
    }
  }
  emit("apply", merged, touchedGroups[0]);
  const skipped = plan.skipCount;
  closeImportDialog();
  emit(
    "notify",
    skipped > 0
      ? t("configTransfer.importedCountRuleConfigSkippedSkipped", {
          count: importedCount,
          skipped,
        })
      : t("configTransfer.importedCountRuleConfigSaveApply", { count: importedCount }),
    "ok",
  );
}

defineExpose({ open: openImportDialog, close: closeImportDialog });
</script>

<template>
  <UiDialog
    :open="importDialogOpen"
    size="xl"
    :title="t('publicPage.importRuleConfigurations')"
    :description="importDialogDescription"
    @update:open="(value) => !value && closeImportDialog()"
  >
    <template #icon>
      <span class="st-transfer-dialog-icon st-transfer-dialog-icon--import" aria-hidden="true"><FileInput class="h-4 w-4" /></span>
    </template>
    <div class="st-transfer-shell st-transfer-shell--import" :class="{ 'is-preview': importStep === 'preview' }">
      <div
        class="st-transfer-steps"
        role="list"
        :aria-label="t('configTransfer.importSteps')"
      >
        <button
          type="button"
          class="st-transfer-step"
          :class="{ 'is-active': importStep === 'pick', 'is-done': importStep === 'preview', 'is-clickable': importStep === 'preview' }"
          role="listitem"
          :aria-current="importStep === 'pick' ? 'step' : undefined"
          :disabled="importStep !== 'preview'"
          @click="importStep === 'preview' && backToImportPick()"
        >
          <span class="st-transfer-step-index">
            <Check v-if="importStep === 'preview'" class="h-3 w-3" aria-hidden="true" />
            <template v-else>1</template>
          </span>
          <span>{{ t("configTransfer.chooseSource") }}</span>
        </button>
        <span
          class="st-transfer-step-line"
          :class="{ 'is-done': importStep === 'preview' }"
          aria-hidden="true"
        ></span>
        <div
          class="st-transfer-step"
          :class="{ 'is-active': importStep === 'preview' }"
          role="listitem"
          :aria-current="importStep === 'preview' ? 'step' : undefined"
        >
          <span class="st-transfer-step-index">2</span>
          <span>{{ t("configTransfer.previewConfirm") }}</span>
        </div>
      </div>

      <div v-if="importStep === 'pick'" class="st-import-pick">
        <div class="st-import-source-tabs" role="tablist" :aria-label="t('admin.importMethod')">
          <button
            id="import-tab-url"
            type="button"
            role="tab"
            class="st-import-source-tab"
            :class="{ 'is-active': importSourceMode === 'url' }"
            :aria-selected="importSourceMode === 'url'"
            aria-controls="import-panel-url"
            @click="setImportSourceMode('url')"
          >
            <span class="st-import-source-tab-icon" aria-hidden="true"><Link2 class="h-4 w-4" /></span>
            <span class="st-import-source-tab-copy">
              <strong>{{ t("configTransfer.importUrl") }}</strong>
              <small>{{ t("configTransfer.presetsRemoteJson") }}</small>
            </span>
          </button>
          <button
            id="import-tab-file"
            type="button"
            role="tab"
            class="st-import-source-tab"
            :class="{ 'is-active': importSourceMode === 'file' }"
            :aria-selected="importSourceMode === 'file'"
            aria-controls="import-panel-file"
            @click="setImportSourceMode('file')"
          >
            <span class="st-import-source-tab-icon" aria-hidden="true"><FileUp class="h-4 w-4" /></span>
            <span class="st-import-source-tab-copy">
              <strong>{{ t("configTransfer.importFile") }}</strong>
              <small>{{ t("configTransfer.dropChooseFile") }}</small>
            </span>
          </button>
        </div>

        <div class="st-import-pick-stage">
          <div
            v-if="importSourceMode === 'url'"
            id="import-panel-url"
            role="tabpanel"
            aria-labelledby="import-tab-url"
            class="st-import-pick-panel"
          >
            <div class="st-import-panel-card">
              <div class="st-import-panel-head">
                <label class="st-label !m-0" for="remote-config-import-url">{{ t("configTransfer.ruleConfigUrl") }}</label>
                <div v-if="remoteConfigPresetsLoading" class="st-import-preset-status" role="status" aria-live="polite">
                  <Loader2 class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                  <span>{{ t("configTransfer.loadingProjectPresets") }}</span>
                </div>
                <div v-else-if="remoteConfigPresetsError" class="st-import-preset-status is-error" role="status">
                  <span>{{ t("configTransfer.failedLoadProjectPresetsStillEnter") }}</span>
                  <button type="button" class="st-import-preset-retry" @click="ensureRemoteConfigPresets(true)">
                    {{ t("admin.retry") }}
                  </button>
                </div>
                <span v-else-if="remoteConfigPresets.length" class="st-import-preset-count">
                  {{ t("configTransfer.countPresets", { count: remoteConfigPresets.length }) }}
                </span>
              </div>

              <el-select
                id="remote-config-import-url"
                v-model="importUrl"
                class="st-el-select st-import-url-select w-full"
                popper-class="st-rc-url-popper st-import-url-popper"
                fit-input-width
                filterable
                allow-create
                default-first-option
                clearable
                :loading="remoteConfigPresetsLoading"
                :show-arrow="false"
                :offset="POPUP_OFFSET"
                :placeholder="t('configTransfer.chooseProjectPresetEnterRemoteJson')"
                :aria-label="t('configTransfer.ruleConfigImportUrl')"
                @change="importError = ''"
                @visible-change="(vis: boolean) => vis && ensureRemoteConfigPresets()"
                @keyup.enter="loadImportFromUrl"
              >
                <template #prefix>
                  <Loader2 v-if="remoteConfigPresetsLoading" class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                  <Link2 v-else class="h-3.5 w-3.5" aria-hidden="true" />
                </template>
                <template #label="{ value }">
                  <span class="st-import-url-selected">
                    <span
                      class="st-rc-url-opt-badge"
                      :class="findImportPresetByUrl(value) ? 'is-stable' : 'is-user'"
                    >
                      {{ findImportPresetByUrl(value) ? t("remoteConfig.repo") : t("configTransfer.customUrl") }}
                    </span>
                    <span
                      class="st-import-url-selected-text"
                      :class="{ mono: !findImportPresetByUrl(value) }"
                    >
                      {{ findImportPresetByUrl(value)?.label || value }}
                    </span>
                  </span>
                </template>
                <el-option
                  v-if="customImportUrl"
                  :label="customImportUrl"
                  :value="customImportUrl"
                >
                  <div class="st-rc-url-opt">
                    <div class="st-rc-url-opt-head">
                      <span class="st-rc-url-opt-badge is-user">{{ t("configTransfer.customUrl") }}</span>
                      <span class="st-rc-url-opt-label mono">{{ customImportUrl }}</span>
                    </div>
                  </div>
                </el-option>
                <el-option-group v-if="remoteConfigPresets.length" :label="t('admin.projectPresets')">
                  <el-option
                    v-for="item in remoteConfigPresets"
                    :key="item.url"
                    :label="item.label"
                    :value="item.url"
                  >
                    <div class="st-rc-url-opt">
                      <div class="st-rc-url-opt-head">
                        <span class="st-rc-url-opt-badge is-stable">{{ t("remoteConfig.repo") }}</span>
                        <span class="st-rc-url-opt-label">{{ item.label }}</span>
                      </div>
                      <span class="st-rc-url-opt-path mono">{{ item.url }}</span>
                    </div>
                  </el-option>
                </el-option-group>
              </el-select>

              <p class="st-hint !m-0">
                {{ t("configTransfer.clickInputPickProjectPresetPaste") }}
              </p>
            </div>
            <p v-if="importError" class="st-field-error st-import-error" role="alert">{{ importError }}</p>
          </div>
          <div
            v-else
            id="import-panel-file"
            role="tabpanel"
            aria-labelledby="import-tab-file"
            class="st-import-pick-panel"
          >
            <div
              class="st-transfer-drop"
              :class="{ 'is-dragging': importDragging }"
              role="button"
              tabindex="0"
              :aria-label="t('admin.chooseJsonFile')"
              @click="triggerImportFile"
              @keydown.enter.prevent="triggerImportFile"
              @keydown.space.prevent="triggerImportFile"
              @dragover.prevent="onImportDragOver"
              @dragleave.prevent="importDragging = false"
              @drop.prevent="onImportDrop"
            >
              <span class="st-transfer-drop-icon" aria-hidden="true"><FileJson class="h-5 w-5" /></span>
              <p class="st-transfer-drop-title">{{ t("configTransfer.dropJsonFileHereClickChoose") }}</p>
              <p class="st-transfer-drop-desc">{{ t("configTransfer.supportsJsonBackupsGeneratedExportConfig") }}</p>
              <span class="st-transfer-drop-action">
                <FileUp class="h-3.5 w-3.5" aria-hidden="true" />
                {{ t("admin.chooseJsonFile") }}
              </span>
              <input ref="importFileInput" id="remote-config-import-file" class="hidden" type="file" accept=".json,application/json" @change="onImportFileChange" />
            </div>
            <p v-if="importError" class="st-field-error st-import-error" role="alert">{{ importError }}</p>
          </div>
        </div>
      </div>

      <template v-else>
        <p v-if="importGroups.length === 0" class="st-transfer-empty">{{ t("configTransfer.importFileContainsNoRuleConfigs") }}</p>
        <div v-else class="st-import-workspace">
          <div class="st-import-main">
            <section class="st-import-summary">
              <div class="st-import-summary-head">
                <div class="min-w-0">
                  <p class="st-import-summary-eyebrow">{{ t("configTransfer.importedContent") }}</p>
                  <p class="st-import-summary-title">
                    {{ t("configTransfer.selectedSelectedItemImportedImport", { selected: importPlan.selected, imported: importPlan.imported }) }}
                  </p>
                </div>
                <div class="st-transfer-summary-actions">
                  <UiButton type="button" variant="quiet" size="sm" :disabled="importPlan.selectable === 0" @click="selectAllImport">{{ t("configTransfer.selectAllImportable") }}</UiButton>
                  <UiButton type="button" variant="ghost" size="sm" :disabled="importPlan.selected === 0" @click="clearImportSelection">{{ t("remoteConfig.clearAll") }}</UiButton>
                </div>
              </div>
              <div class="st-import-stats">
                <span class="st-import-stat is-new" :class="{ 'is-zero': importPlan.newCount === 0 }">
                  <span>{{ t("configTransfer.new") }}</span><strong>{{ importPlan.newCount }}</strong>
                </span>
                <span class="st-import-stat is-overwrite" :class="{ 'is-zero': importPlan.overwriteCount === 0 }">
                  <span>{{ t("configTransfer.overwriteExisting") }}</span><strong>{{ importPlan.overwriteCount }}</strong>
                </span>
                <span class="st-import-stat is-append" :class="{ 'is-zero': importPlan.appendCount === 0 }">
                  <span>{{ t("configTransfer.appendDuplicate") }}</span><strong>{{ importPlan.appendCount }}</strong>
                </span>
                <span class="st-import-stat is-skip" :class="{ 'is-zero': importPlan.skipCount === 0 }">
                  <span>{{ t("configTransfer.skipExisting") }}</span><strong>{{ importPlan.skipCount }}</strong>
                </span>
                <span v-if="importPlan.errors.size > 0" class="st-import-stat is-invalid">
                  <span>{{ t("configTransfer.cannotImport") }}</span><strong>{{ importPlan.errors.size }}</strong>
                </span>
              </div>
            </section>

            <div class="st-transfer-listbar">
              <div class="st-transfer-listbar-title">
                <span>{{ t("configTransfer.groupsRuleConfigs") }}</span>
                <span class="st-transfer-listbar-meta">{{ t("configTransfer.countGroup", { count: importGroups.length }) }}</span>
              </div>
              <div class="st-transfer-listbar-actions">
                <UiButton type="button" variant="ghost" size="sm" @click="backToImportPick">
                  <ArrowLeft class="h-3.5 w-3.5" />
                  {{ t("configTransfer.chooseAgain") }}
                </UiButton>
                <UiButton type="button" variant="ghost" size="sm" @click="expandAllImport">{{ t("configTransfer.expandAll") }}</UiButton>
                <UiButton type="button" variant="ghost" size="sm" @click="collapseAllImport">{{ t("configTransfer.collapseAll") }}</UiButton>
              </div>
            </div>

            <div class="st-transfer-scroll st-import-groups">
              <article
                v-for="group in importGroups"
                :key="group.key"
                class="st-transfer-card st-import-group"
                :class="{
                  'is-selected': importGroupSelectedCount(group) > 0,
                  'is-expanded': group.expanded,
                }"
              >
                <header class="st-transfer-card-head">
                  <el-checkbox
                    :model-value="isImportGroupAll(group)"
                    :indeterminate="isImportGroupPartial(group)"
                    :disabled="importGroupSelectableItems(group).length === 0"
                    :aria-label="t('configTransfer.selectGroupName', { name: group.sourceGroup || t('configTransfer.untitledGroup') })"
                    @change="(value: unknown) => toggleImportGroup(group, Boolean(value))"
                  />
                  <button
                    type="button"
                    class="st-transfer-card-toggle"
                    :aria-expanded="group.expanded"
                    @click="group.expanded = !group.expanded"
                  >
                    <span class="st-transfer-folder" aria-hidden="true"><Layers class="h-3.5 w-3.5" /></span>
                    <span class="st-transfer-card-name">{{ group.sourceGroup || t("configTransfer.untitledGroup") }}</span>
                    <span class="st-transfer-card-count" :class="{ 'is-selected': importGroupSelectedCount(group) > 0 }">
                      {{ t("configTransfer.selectedTotalItems", { selected: importGroupSelectedCount(group), total: group.items.length }) }}
                    </span>
                    <ChevronDown class="st-transfer-card-chevron" :class="{ 'is-open': group.expanded }" aria-hidden="true" />
                  </button>
                </header>
                <div class="st-import-destination">
                  <div class="st-import-destination-row">
                    <span class="st-import-destination-label">
                      <FolderInput class="h-3.5 w-3.5" aria-hidden="true" />
                      {{ t("configTransfer.importDestination") }}
                    </span>
                    <UiSelect
                      :model-value="group.destinationMode"
                      :options="importDestinationOptions(group)"
                      :aria-label="t('admin.destinationGroup')"
                      @update:model-value="(value: string) => (group.destinationMode = value)"
                    />
                    <el-input
                      v-if="group.destinationMode === 'new'"
                      v-model="group.customDestination"
                      maxlength="40"
                      :placeholder="t('configTransfer.enterNewGroupName')"
                      :aria-label="t('configTransfer.newGroupName')"
                    />
                  </div>
                  <p class="st-import-destination-hint" :class="{ 'is-error': !importDestinationValid(group) }">
                    {{ importDestinationHint(group) }}
                  </p>
                </div>
                <UiCollapse :open="group.expanded">
                  <ul class="st-transfer-items">
                    <li
                      v-for="item in group.items"
                      :key="item.key"
                      class="st-transfer-item st-import-item"
                      :class="{ 'is-invalid': Boolean(importItemError(item)), 'is-unselected': !item.selected && !importItemError(item) }"
                    >
                      <el-checkbox
                        :model-value="item.selected"
                        :disabled="Boolean(importItemError(item))"
                        :aria-label="t('configTransfer.selectLabel', { label: item.label || t('configTransfer.untitledRuleConfig') })"
                        @change="(value: unknown) => toggleImportItem(item, Boolean(value))"
                      />
                      <div class="st-transfer-item-main">
                        <div class="st-transfer-item-title">
                          <span class="st-transfer-item-label">{{ item.label || t("configTransfer.untitledRuleConfig") }}</span>
                          <el-tag v-if="item.isDefault" class="st-pill st-pill--compact">{{ t("publicPage.default") }}</el-tag>
                          <span v-for="(tag, tagIndex) in item.tags" :key="tagIndex" class="st-rc-tag" :style="tagStyle(tag.color)">{{ tag.text }}</span>
                        </div>
                        <p
                          v-if="internalRuleId(item.url)"
                          class="st-transfer-item-url"
                          :title="t('publicPage.internalRuleReferenceNoAddressExposed')"
                        >
                          {{ t("common.internalRuleReferenceId", { id: internalRuleId(item.url) }) }}
                        </p>
                        <p v-else class="st-transfer-item-url mono">{{ item.url || t("configTransfer.noUrlProvided") }}</p>
                        <p v-if="importItemError(item)" class="st-field-error st-transfer-item-error" role="alert">{{ importItemError(item) }}</p>
                      </div>
                      <span
                        v-if="importItemAction(item) !== 'unselected'"
                        class="st-import-status"
                        :class="importActionClass(importItemAction(item))"
                      >
                        {{ importActionLabel(importItemAction(item)) }}
                      </span>
                    </li>
                  </ul>
                </UiCollapse>
              </article>
            </div>
          </div>

          <aside class="st-import-side">
            <section class="st-import-side-card">
              <header class="st-import-side-card-head">
                <h4>{{ t("configTransfer.duplicateHandling") }}</h4>
                <p>{{ t("configTransfer.ruleConfigsSameGroupUrlTreated") }}</p>
              </header>
              <div class="st-import-radio-list">
                <label class="st-import-radio" :class="{ 'is-checked': importConflictMode === 'skip' }">
                  <input v-model="importConflictMode" type="radio" value="skip" />
                  <span class="st-import-radio-copy">
                    <span class="st-import-radio-title">{{ t("configTransfer.skipExisting") }}</span>
                    <span class="st-import-radio-desc">{{ t("configTransfer.keepExistingItemsSameGroupUrl") }}</span>
                  </span>
                </label>
                <label class="st-import-radio" :class="{ 'is-checked': importConflictMode === 'overwrite' }">
                  <input v-model="importConflictMode" type="radio" value="overwrite" />
                  <span class="st-import-radio-copy">
                    <span class="st-import-radio-title">{{ t("configTransfer.overwriteExisting") }}</span>
                    <span class="st-import-radio-desc">{{ t("configTransfer.updateNameTagsDefaultFlag") }}</span>
                  </span>
                </label>
                <label class="st-import-radio" :class="{ 'is-checked': importConflictMode === 'append' }">
                  <input v-model="importConflictMode" type="radio" value="append" />
                  <span class="st-import-radio-copy">
                    <span class="st-import-radio-title">{{ t("configTransfer.appendDuplicate") }}</span>
                    <span class="st-import-radio-desc">{{ t("configTransfer.addAnotherRuleConfigDuplicate") }}</span>
                  </span>
                </label>
              </div>
            </section>
            <label class="st-import-side-card st-import-default-option">
              <input v-model="importApplyDefault" type="checkbox" />
              <span class="st-import-radio-copy">
                <strong>{{ t("configTransfer.applyDefaultFlagsImportFile") }}</strong>
                <small>{{ t("configTransfer.onlyOneDefaultItemKeptLeave") }}</small>
              </span>
            </label>
            <div class="st-import-capacity" :class="{ 'is-error': importPlan.projected > REMOTE_CONFIG_MAX_ITEMS }">
              <div class="st-import-capacity-row">
                <span class="st-import-capacity-label">{{ t("configTransfer.totalAfterImport") }}</span>
                <span class="st-import-capacity-value">{{ importPlan.projected }} / {{ REMOTE_CONFIG_MAX_ITEMS }}</span>
              </div>
              <div class="st-import-capacity-track" aria-hidden="true">
                <span
                  class="st-import-capacity-fill"
                  :class="importPlan.projected > REMOTE_CONFIG_MAX_ITEMS ? 'is-error' : importPlan.projected / REMOTE_CONFIG_MAX_ITEMS > 0.85 ? 'is-warn' : 'is-ok'"
                  :style="{ width: `${Math.min(100, Math.round((importPlan.projected / REMOTE_CONFIG_MAX_ITEMS) * 100))}%` }"
                />
              </div>
              <p v-if="importPlan.projected > REMOTE_CONFIG_MAX_ITEMS" class="st-field-error" role="alert">
                {{ t("configTransfer.importLimitDetails", { count: REMOTE_CONFIG_MAX_ITEMS, current: props.items.length, projected: importPlan.projected }) }}
              </p>
              <p v-else class="st-hint !m-0">{{ t("configTransfer.currentItemCurrentlyAddedAdded", { current: props.items.length, added: importPlan.added }) }}</p>
            </div>
          </aside>
        </div>
      </template>
    </div>
    <template #footer>
      <template v-if="importStep === 'pick'">
        <span class="st-transfer-foot-summary">
          {{
            importSourceMode === "url"
              ? t("configTransfer.previewBeforeImport")
              : t("configTransfer.filePreviewHint")
          }}
        </span>
        <UiButton type="button" variant="quiet" size="sm" @click="closeImportDialog">{{ t("common.cancel") }}</UiButton>
        <UiButton
          v-if="importSourceMode === 'url'"
          type="button"
          variant="primary"
          size="sm"
          :loading="importUrlLoading"
          :disabled="!importUrl.trim() || importUrlLoading"
          @click="loadImportFromUrl"
        >
          <Link2 class="h-3.5 w-3.5" />
          {{ t("configTransfer.fetchParse") }}
        </UiButton>
        <UiButton v-else type="button" variant="primary" size="sm" @click="triggerImportFile">
          <FileUp class="h-3.5 w-3.5" aria-hidden="true" />
          {{ t("admin.chooseJsonFile") }}
        </UiButton>
      </template>
      <template v-else>
        <span class="st-transfer-foot-summary">
          {{ t("configTransfer.importedItemsAddedDraftTakeEffect") }}
        </span>
        <UiButton type="button" variant="quiet" size="sm" @click="closeImportDialog">{{ t("common.cancel") }}</UiButton>
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          :disabled="importPlan.imported <= 0 || importPlan.projected > REMOTE_CONFIG_MAX_ITEMS"
          @click="applyImport"
        >
          <FileInput class="h-3.5 w-3.5" aria-hidden="true" />
          {{ t("configTransfer.importSelectedCount", { count: importPlan.imported }) }}
        </UiButton>
      </template>
    </template>
  </UiDialog>
</template>

<style scoped src="./transfer.css"></style>
<style scoped src="./import.css"></style>
