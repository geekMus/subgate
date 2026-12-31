<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RuleSetChannelItem,
  RuleSetDetail,
  RuleSetPresetsReport,
} from "@shared/types";
import { buildAbsolutePublicUrl } from "@shared/urlScheme";
import {
  Copy,
  FileCode2,
  FileUp,
  Link2,
  Loader2,
  RefreshCw,
  RotateCcw,
  Sparkles,
  Upload,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api, ApiError } from "../../api";
import { copyToClipboard } from "../../clipboard";
import UiButton from "../ui/UiButton.vue";
import UiCheckbox from "../ui/UiCheckbox.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiSelect from "../ui/UiSelect.vue";
import UiSwitch from "../ui/UiSwitch.vue";

const MAX_IMPORT_BYTES = 1_048_576;

const props = withDefaults(
  defineProps<{
    open: boolean;
    publicBaseUrl?: string;
  }>(),
  { publicBaseUrl: "" },
);

const emit = defineEmits<{
  "update:open": [value: boolean];
  imported: [detail: RuleSetDetail, info: { behavior: string; skipped: number; overwritten: boolean }];
  openExisting: [id: string];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

type ImportTab = "preset" | "url" | "file";

interface MergedRuleSetPresetCard {
  id: string;
  name: string;
  description: string;
  behavior: string;
  hasStable: boolean;
  hasTest: boolean;
  stableItem: RuleSetChannelItem | null;
  testItem: RuleSetChannelItem | null;
}

const activeTab = ref<ImportTab>("preset");
const report = ref<RuleSetPresetsReport | null>(null);
const presetLoading = ref(false);
const presetRefreshing = ref(false);
const busyKey = ref("");
const errorMessage = ref("");

const importUrl = ref("");
const importName = ref("");
const importBehavior = ref<string>("auto");
const importPublic = ref(true);
const importSkipInvalid = ref(false);
const urlImporting = ref(false);
const fileImporting = ref(false);
const dragActive = ref(false);
const fileInputRef = ref<HTMLInputElement | null>(null);

const behaviorOptions = computed(() => [
  { value: "auto", label: t("admin.autoDetect") },
  { value: "classical", label: "Classical" },
  { value: "domain", label: "Domain" },
  { value: "ipcidr", label: "IP-CIDR" },
]);

const presetCards = computed<MergedRuleSetPresetCard[]>(() => {
  const data = report.value;
  if (!data || data.enabled === false) return [];
  const stableItems = data.channels.find((ch) => ch.channel === "stable")?.items ?? [];
  const allowTest = Boolean(data.includeTest && !data.testMatchesStable);
  const testItems = allowTest
    ? (data.channels.find((ch) => ch.channel === "test")?.items ?? [])
    : [];
  const map = new Map<string, MergedRuleSetPresetCard>();
  for (const item of stableItems) {
    map.set(item.id, {
      id: item.id,
      name: item.name,
      description: item.description,
      behavior: item.behavior,
      hasStable: true,
      hasTest: false,
      stableItem: item,
      testItem: null,
    });
  }
  for (const item of testItems) {
    const existing = map.get(item.id);
    if (existing) {
      const stable = existing.stableItem;
      const identical = Boolean(
        stable &&
          stable.sha256 === item.sha256 &&
          stable.name === item.name &&
          stable.description === item.description &&
          stable.behavior === item.behavior &&
          stable.file === item.file,
      );
      if (identical) continue;
      existing.hasTest = true;
      existing.testItem = item;
    } else {
      map.set(item.id, {
        id: item.id,
        name: item.name,
        description: item.description,
        behavior: item.behavior,
        hasStable: false,
        hasTest: true,
        stableItem: null,
        testItem: item,
      });
    }
  }
  return Array.from(map.values());
});

function behaviorLabel(raw: string): string {
  if (raw === "domain") return "Domain";
  if (raw === "ipcidr") return "IP-CIDR";
  return "Classical";
}

function fullUrl(path: string): string {
  return buildAbsolutePublicUrl(path, props.publicBaseUrl);
}

async function loadPresets(): Promise<void> {
  presetLoading.value = true;
  errorMessage.value = "";
  try {
    report.value = await api.ruleSetPresets();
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
    report.value = await api.refreshRuleSetPresets();
    emit("notify", t("rules.ruleSetPresetsRefreshed"), "ok");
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
    void loadPresets();
  },
);

function closeDialog(): void {
  emit("update:open", false);
}

async function importPreset(
  card: MergedRuleSetPresetCard,
  channel: "stable" | "test",
  overwrite = false,
): Promise<void> {
  busyKey.value = `${card.id}:${channel}:${overwrite ? "reset" : "import"}`;
  errorMessage.value = "";
  try {
    const res = await api.importRuleSet({
      kind: "preset",
      presetId: card.id,
      channel,
      overwrite,
    });
    emit("imported", res.ruleSet, {
      behavior: res.detectedBehavior,
      skipped: res.skippedCount,
      overwritten: res.overwritten,
    });
    closeDialog();
  } catch (err) {
    errorMessage.value = err instanceof ApiError ? err.message : String(err);
  } finally {
    busyKey.value = "";
  }
}

async function copyPresetLink(card: MergedRuleSetPresetCard): Promise<void> {
  const url = card.stableItem?.url || card.testItem?.url || "";
  if (!url) return;
  try {
    await copyToClipboard(url);
    emit("notify", t("common.copied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

function openExisting(id: string): void {
  emit("openExisting", id);
  closeDialog();
}

async function submitUrlImport(): Promise<void> {
  const url = importUrl.value.trim();
  if (!url) {
    errorMessage.value = t("rules.importRuleSetUrlLabel");
    return;
  }
  urlImporting.value = true;
  errorMessage.value = "";
  try {
    const res = await api.importRuleSet({
      kind: "url",
      url,
      name: importName.value.trim() || undefined,
      behavior: importBehavior.value,
      publicEnabled: importPublic.value,
      skipInvalid: importSkipInvalid.value,
    });
    importUrl.value = "";
    importName.value = "";
    emit("imported", res.ruleSet, {
      behavior: res.detectedBehavior,
      skipped: res.skippedCount,
      overwritten: false,
    });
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
    errorMessage.value = t("rules.ruleSetFileTooLarge");
    return;
  }
  fileImporting.value = true;
  errorMessage.value = "";
  try {
    const content = await file.text();
    const res = await api.importRuleSet({
      kind: "file",
      filename: file.name,
      content,
      name: importName.value.trim() || undefined,
      behavior: importBehavior.value,
      publicEnabled: importPublic.value,
      skipInvalid: importSkipInvalid.value,
    });
    importName.value = "";
    emit("imported", res.ruleSet, {
      behavior: res.detectedBehavior,
      skipped: res.skippedCount,
      overwritten: false,
    });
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
    :title="t('rules.importRuleSet')"
    :description="t('rules.importRuleSetDesc')"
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
        <div class="sg-preset-bar">
          <span class="sg-preset-hint">{{ t("ruleHistory.stableTracksMainTestTracksDev") }}</span>
          <UiButton
            type="button"
            variant="quiet"
            size="sm"
            :loading="presetRefreshing"
            :disabled="presetLoading || presetRefreshing"
            @click="refreshPresets"
          >
            <RefreshCw v-if="!presetRefreshing" class="h-3.5 w-3.5" aria-hidden="true" />
            <span>{{ presetRefreshing ? t("admin.refreshing") : t("ruleHistory.refreshNow") }}</span>
          </UiButton>
        </div>

        <p v-if="report && report.enabled === false" class="sg-preset-empty">
          {{ t("ruleHistory.catalogDisabledHint") }}
        </p>
        <div v-else-if="(presetLoading || presetRefreshing) && !presetCards.length" class="sg-preset-loading" role="status">
          <Loader2 class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          <span>{{ t("rules.ruleSetLoadingPresets") }}</span>
        </div>
        <p v-else-if="!presetCards.length" class="sg-preset-empty">
          {{ t("rules.ruleSetNoPresets") }}
        </p>
        <ul v-else class="sg-preset-list">
          <li v-for="card in presetCards" :key="card.id" class="sg-preset-card">
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="sg-preset-title">{{ card.name }}</span>
                <span class="st-pill st-pill--compact mono">{{ card.id }}</span>
                <span class="st-pill st-pill--accent st-pill--compact">{{ behaviorLabel(card.behavior) }}</span>
                <span class="sg-rs-badge-preset">{{ t("rules.ruleSetPresetBadge") }}</span>
                <span
                  v-if="card.stableItem?.exists || (!card.hasStable && card.testItem?.exists)"
                  class="st-pill st-pill--compact"
                >
                  {{ t("ruleHistory.exists") }}
                </span>
                <span
                  v-if="card.stableItem?.modified || card.testItem?.modified"
                  class="st-pill st-pill--warn st-pill--compact"
                >
                  {{ t("rules.ruleSetPresetModified") }}
                </span>
              </div>
              <p class="sg-preset-desc">{{ card.description }}</p>
              <p class="sg-preset-meta mono">
                {{ t("rules.ruleSetEntriesCount", { count: card.stableItem?.ruleCount ?? card.testItem?.ruleCount ?? 0 }) }}
                <span v-if="card.stableItem?.publicListUrl || card.testItem?.publicListUrl">
                  · {{ fullUrl(card.stableItem?.publicListUrl || card.testItem?.publicListUrl || "") }}
                </span>
              </p>
            </div>
            <div class="sg-preset-actions">
              <template v-if="card.hasStable && card.stableItem">
                <template v-if="card.stableItem.exists">
                  <UiButton
                    type="button"
                    variant="quiet"
                    size="sm"
                    @click="openExisting(card.stableItem.routeId)"
                  >
                    {{ t("rules.ruleSetOpenExisting") }}
                  </UiButton>
                  <UiButton
                    type="button"
                    variant="quiet"
                    size="sm"
                    :disabled="!card.stableItem.modified || Boolean(busyKey)"
                    :loading="busyKey === `${card.id}:stable:reset`"
                    :title="card.stableItem.modified ? t('rules.ruleSetResetDefault') : t('rules.resetUnavailableUnmodified')"
                    @click="importPreset(card, 'stable', true)"
                  >
                    <RotateCcw v-if="busyKey !== `${card.id}:stable:reset`" class="h-3.5 w-3.5" aria-hidden="true" />
                    <span>{{ t("rules.ruleSetResetDefault") }}</span>
                  </UiButton>
                </template>
                <UiButton
                  v-else
                  type="button"
                  variant="primary"
                  size="sm"
                  :disabled="Boolean(busyKey)"
                  :loading="busyKey === `${card.id}:stable:import`"
                  @click="importPreset(card, 'stable', false)"
                >
                  {{ card.hasTest ? t("ruleHistory.importStable") : t("ruleHistory.import") }}
                </UiButton>
              </template>

              <template v-if="card.hasTest && card.testItem">
                <template v-if="card.testItem.exists">
                  <UiButton
                    type="button"
                    variant="quiet"
                    size="sm"
                    @click="openExisting(card.testItem.routeId)"
                  >
                    {{ t("ruleHistory.openTest") }}
                  </UiButton>
                  <UiButton
                    type="button"
                    variant="quiet"
                    size="sm"
                    :disabled="!card.testItem.modified || Boolean(busyKey)"
                    :loading="busyKey === `${card.id}:test:reset`"
                    :title="card.testItem.modified ? t('rules.ruleSetResetTestDefault') : t('rules.resetUnavailableUnmodified')"
                    @click="importPreset(card, 'test', true)"
                  >
                    <RotateCcw v-if="busyKey !== `${card.id}:test:reset`" class="h-3.5 w-3.5" aria-hidden="true" />
                    <span>{{ t("rules.ruleSetResetTestDefault") }}</span>
                  </UiButton>
                </template>
                <UiButton
                  v-else
                  type="button"
                  variant="quiet"
                  size="sm"
                  :disabled="Boolean(busyKey)"
                  :loading="busyKey === `${card.id}:test:import`"
                  @click="importPreset(card, 'test', false)"
                >
                  {{ t("ruleHistory.importTest") }}
                </UiButton>
              </template>

              <UiButton
                v-if="card.stableItem?.url || card.testItem?.url"
                type="button"
                variant="quiet"
                size="sm"
                @click="copyPresetLink(card)"
              >
                <Copy class="h-3.5 w-3.5" aria-hidden="true" />
                <span>{{ t("common.copyLink") }}</span>
              </UiButton>
            </div>
          </li>
        </ul>
      </div>

      <div v-else-if="activeTab === 'url'" class="sg-imp-panel" role="tabpanel">
        <div class="sg-imp-panel-card">
          <div>
            <label class="st-label" for="sg-rs-import-url">{{ t("rules.importRuleSetUrlLabel") }}</label>
            <el-input
              id="sg-rs-import-url"
              v-model="importUrl"
              class="mono sg-imp-url-input"
              spellcheck="false"
              clearable
              placeholder="https://raw.githubusercontent.com/example/rules/main/direct.list"
              @keyup.enter="submitUrlImport"
            >
              <template #prefix>
                <Link2 class="h-3.5 w-3.5" aria-hidden="true" />
              </template>
            </el-input>
            <p class="sg-imp-subhint mt-1.5">{{ t("rules.importRuleSetUrlHint") }}</p>
          </div>
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="st-label">{{ t("rules.ruleSetImportNameOptional") }}</label>
              <el-input v-model="importName" maxlength="120" :placeholder="t('rules.ruleSetNamePlaceholder')" />
            </div>
            <div>
              <label class="st-label">{{ t("rules.ruleSetBehavior") }}</label>
              <UiSelect v-model="importBehavior" :options="behaviorOptions" :aria-label="t('rules.ruleSetBehavior')" />
            </div>
          </div>
          <div class="sg-imp-opts">
            <div class="sg-imp-switch">
              <span class="text-xs font-medium text-ink">{{ t("rules.exposePublicRuleSet") }}</span>
              <UiSwitch v-model="importPublic" :label="t('rules.exposePublicRuleSet')" />
            </div>
            <UiCheckbox v-model="importSkipInvalid" :label="t('rules.ruleSetSkipInvalid')" />
          </div>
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
            accept=".list,.txt,.yaml,.yml,.json,text/plain,text/yaml,application/json"
            class="sr-only"
            @change="onFileChange"
          />
          <span class="sg-imp-drop-icon-box" aria-hidden="true">
            <FileCode2 class="h-5 w-5" />
          </span>
          <p class="sg-imp-drop-title">
            {{ fileImporting ? t("ruleHistory.importing") : t("rules.importRuleSetDropTitle") }}
          </p>
          <p class="sg-imp-subhint">{{ t("rules.importRuleSetFileHint") }}</p>
          <span class="sg-imp-drop-action">
            <Upload class="h-3.5 w-3.5" aria-hidden="true" />
            <span>{{ t("rules.chooseRuleSetFile") }}</span>
          </span>
        </div>
        <div class="sg-imp-panel-card">
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="st-label">{{ t("rules.ruleSetImportNameOptional") }}</label>
              <el-input v-model="importName" maxlength="120" :placeholder="t('rules.ruleSetNamePlaceholder')" />
            </div>
            <div>
              <label class="st-label">{{ t("rules.ruleSetBehavior") }}</label>
              <UiSelect v-model="importBehavior" :options="behaviorOptions" :aria-label="t('rules.ruleSetBehavior')" />
            </div>
          </div>
          <div class="sg-imp-opts">
            <div class="sg-imp-switch">
              <span class="text-xs font-medium text-ink">{{ t("rules.exposePublicRuleSet") }}</span>
              <UiSwitch v-model="importPublic" :label="t('rules.exposePublicRuleSet')" />
            </div>
            <UiCheckbox v-model="importSkipInvalid" :label="t('rules.ruleSetSkipInvalid')" />
          </div>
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
        {{ t("ruleHistory.import") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.sg-imp {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.sg-imp-tabs {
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

.sg-imp-panel-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 14px 16px;
  border: 1px solid var(--st-line);
  border-radius: 14px;
  background: var(--st-bg);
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

.sg-imp-opts {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
  padding-top: 4px;
  border-top: 1px dashed var(--st-line);
}

.sg-imp-switch {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.sg-preset-loading {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 16px;
  font-size: 12.5px;
  color: var(--st-ink-3);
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
}

.sg-preset-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 13px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}

.sg-preset-title {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--st-ink);
}

.sg-rs-badge-preset {
  display: inline-flex;
  align-items: center;
  height: 19px;
  padding: 0 7px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
  line-height: 1;
  color: var(--st-brand-text, var(--st-brand));
  background: var(--st-brand-soft);
  border: 1px solid var(--st-brand-line);
}

.sg-preset-desc {
  margin: 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--st-ink-2);
}

.sg-preset-meta {
  margin: 0;
  font-size: 11px;
  color: var(--st-ink-3);
  overflow-wrap: anywhere;
}

.sg-preset-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  flex-wrap: wrap;
}

.sg-imp-dropzone {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 168px;
  padding: 22px 18px;
  border: 1.5px dashed var(--st-line-2);
  border-radius: 14px;
  background:
    radial-gradient(color-mix(in srgb, var(--st-brand) 14%, transparent) 1px, transparent 1px),
    var(--st-bg-soft);
  background-size: 16px 16px;
  text-align: center;
  cursor: pointer;
  box-shadow: var(--st-shadow-1);
  transition: border-color 140ms ease, background-color 140ms ease;
}

.sg-imp-dropzone:hover,
.sg-imp-dropzone.is-drag {
  border-color: var(--st-brand);
  background-color: var(--st-brand-soft);
}

.sg-imp-drop-icon-box {
  display: inline-grid;
  place-items: center;
  width: 44px;
  height: 44px;
  border: 1px solid var(--st-brand-line);
  border-radius: 12px;
  background: var(--st-bg);
  color: var(--st-brand-text);
  box-shadow: var(--st-shadow-1);
}

.sg-imp-drop-action {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 32px;
  margin-top: 2px;
  padding: 0 13px;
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

  .sg-preset-card {
    flex-direction: column;
    align-items: stretch;
  }

  .sg-preset-actions {
    width: 100%;
    justify-content: flex-start;
  }
}
</style>
