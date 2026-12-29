<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { FileUp, Link2, Sparkles } from "lucide-vue-next";
import { t } from "@shared/i18n";
import type { ProjectRulesReport, RuleDetail, RuleSummary } from "@shared/types";
import {
  buildMergedPresetCards,
  buildProjectPresetRoute,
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
    (id, channel) => findExistingPresetRule(props.existingRules, id, channel)?.id ?? null,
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
    emit("notify", t("项目规则已刷新"), "ok");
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

async function copyPresetLink(payload: { id: string; channel: "stable" | "test" }): Promise<void> {
  try {
    await copyToClipboard(buildProjectPresetRoute(payload.id, payload.channel));
    emit("notify", t("规则链接已复制"), "ok");
  } catch {
    emit("notify", t("复制失败，请手动复制"), "err");
  }
}

async function submitUrlImport(): Promise<void> {
  const trimmed = importUrl.value.trim();
  if (!trimmed) {
    errorMessage.value = t("请填写规则导入地址");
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
    errorMessage.value = t("导入规则文件不能超过 2 MB");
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
      errorMessage.value = t("文件内容不是有效的 JSON");
      return;
    }
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      errorMessage.value = t("导入规则必须是 JSON 对象");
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
    :title="t('导入规则')"
    :description="t('从项目预设、远程链接或本地 JSON 导入，生成新草稿且不覆盖已有规则。')"
    @update:open="(val) => !val && closeDialog()"
  >
    <div class="sg-imp">
      <div class="sg-imp-tabs" role="tablist" :aria-label="t('导入方式')">
        <button
          type="button"
          role="tab"
          class="sg-imp-tab"
          :class="{ 'is-active': activeTab === 'preset' }"
          :aria-selected="activeTab === 'preset'"
          @click="activeTab = 'preset'; errorMessage = ''"
        >
          <Sparkles class="h-3.5 w-3.5" aria-hidden="true" />
          <span>{{ t("导入预设") }}</span>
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
          <span>{{ t("输入导入地址") }}</span>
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
          <span>{{ t("拖入导入文件") }}</span>
        </button>
      </div>

      <div v-if="activeTab === 'preset'" class="sg-imp-panel" role="tabpanel">
        <ProjectPresetImportList
          :report="presetReport"
          :loading="presetLoading"
          :refreshing="presetRefreshing"
          :cards="presetCards"
          :busy-action="busyAction"
          :hint="t('正式版跟随 main，测试版跟随 dev；导入后仅创建草稿，不自动发布。')"
          allow-open-existing
          @refresh="refreshPresets"
          @import="importPreset"
          @open-existing="openExistingRule"
          @copy-link="copyPresetLink"
        />
      </div>

      <div v-else-if="activeTab === 'url'" class="sg-imp-panel" role="tabpanel">
        <label class="st-label" for="sg-rule-import-url">{{ t("规则 JSON 地址") }}</label>
        <el-input
          id="sg-rule-import-url"
          v-model="importUrl"
          class="mono"
          spellcheck="false"
          clearable
          placeholder="https://example.com/subgate-rule.json"
          :aria-label="t('规则 JSON 地址')"
          @keyup.enter="submitUrlImport"
        >
          <template #prefix>
            <Link2 class="h-3.5 w-3.5" aria-hidden="true" />
          </template>
        </el-input>
        <p class="sg-imp-subhint">
          {{ t("支持「导出规则」生成的 subgate.rule JSON 文件（不超过 2 MB），导入后生成新草稿。") }}
        </p>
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
          <FileUp class="sg-imp-drop-icon h-6 w-6" aria-hidden="true" />
          <p class="sg-imp-drop-title">
            {{ fileImporting ? t("正在导入…") : t("拖拽 JSON 文件到此处，或点击选择文件") }}
          </p>
          <p class="sg-imp-subhint">{{ t("仅支持 subgate.rule JSON 格式，大小不超过 2 MB") }}</p>
        </div>
      </div>

      <p v-if="errorMessage" class="sg-imp-error" role="alert">{{ errorMessage }}</p>
    </div>

    <template #footer>
      <UiButton type="button" variant="quiet" size="sm" @click="closeDialog">{{ t("关闭") }}</UiButton>
      <UiButton
        v-if="activeTab === 'url'"
        type="button"
        variant="primary"
        size="sm"
        :loading="urlImporting"
        :disabled="!importUrl.trim()"
        @click="submitUrlImport"
      >
        {{ t("导入为新草稿") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.sg-imp {
  display: flex;
  flex-direction: column;
  gap: 12px;
  height: 400px;
  min-height: 0;
  overflow: hidden;
}
.sg-imp-tabs {
  flex: none;
  display: flex;
  gap: 6px;
  padding: 4px;
  border-radius: 10px;
  background: var(--st-bg-soft);
  border: 1px solid var(--st-line);
}
.sg-imp-tab {
  flex: 1;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 36px;
  padding: 0 10px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  transition: background-color 140ms ease, color 140ms ease, border-color 140ms ease;
}
.sg-imp-tab:hover {
  color: var(--st-ink);
}
.sg-imp-tab.is-active {
  background: var(--st-bg);
  color: var(--st-ink);
  border-color: var(--st-line);
  box-shadow: var(--st-shadow-1, 0 1px 2px rgba(0, 0, 0, 0.05));
}
.sg-imp-panel {
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  gap: 10px;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
}
.sg-imp-subhint {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-ink-3);
}
.sg-imp-dropzone {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-height: 200px;
  padding: 24px 16px;
  border: 1.5px dashed var(--st-line-strong, var(--st-line));
  border-radius: 12px;
  background: var(--st-bg-soft);
  text-align: center;
  cursor: pointer;
  transition: border-color 140ms ease, background-color 140ms ease;
}
.sg-imp-dropzone:hover,
.sg-imp-dropzone.is-drag {
  border-color: var(--st-brand);
  background: var(--st-brand-soft);
}
.sg-imp-drop-icon {
  color: var(--st-brand);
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
  .sg-imp {
    height: min(62dvh, 380px);
  }
  .sg-imp-tabs {
    flex-direction: column;
  }
}
</style>
