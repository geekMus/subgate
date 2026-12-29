<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { Copy, FileUp, Link2, RefreshCw, Sparkles } from "lucide-vue-next";
import { t } from "@shared/i18n";
import type { ProjectRuleItem, ProjectRulesReport, RuleDetail, RuleSummary } from "@shared/types";
import { findExistingPresetRule } from "./presetMatch";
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
interface MergedPresetCard {
  id: string;
  label: string;
  description: string;
  hasStable: boolean;
  hasTest: boolean;
  existingStableId: string | null;
  existingTestId: string | null;
}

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

const presetCards = computed<MergedPresetCard[]>(() => {
  const report = presetReport.value;
  if (!report || report.enabled === false) return [];
  const stableItems: ProjectRuleItem[] =
    report.channels.find((ch) => ch.channel === "stable")?.items ?? [];
  const allowTest = Boolean(report.includeTest && !report.testMatchesStable);
  const testItems: ProjectRuleItem[] = allowTest
    ? (report.channels.find((ch) => ch.channel === "test")?.items ?? [])
    : [];
  const map = new Map<string, MergedPresetCard>();
  for (const item of stableItems) {
    map.set(item.id, {
      id: item.id,
      label: item.label,
      description: item.description,
      hasStable: true,
      hasTest: false,
      existingStableId: findExistingPresetRule(props.existingRules, item.id, "stable")?.id ?? null,
      existingTestId: null,
    });
  }
  for (const item of testItems) {
    const existingTestId = findExistingPresetRule(props.existingRules, item.id, "test")?.id ?? null;
    const existing = map.get(item.id);
    if (existing) {
      existing.hasTest = true;
      existing.existingTestId = existingTestId;
    } else {
      map.set(item.id, {
        id: item.id,
        label: item.label,
        description: item.description,
        hasStable: false,
        hasTest: true,
        existingStableId: null,
        existingTestId,
      });
    }
  }
  return Array.from(map.values());
});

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
    if (!presetReport.value && !presetLoading.value) {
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

async function importPreset(id: string, channel: "stable" | "test"): Promise<void> {
  const key = `${id}:${channel}`;
  busyAction.value = key;
  errorMessage.value = "";
  try {
    const detail = await api.importRule({ presetId: id, channel });
    emit("imported", detail);
    closeDialog();
  } catch (err) {
    errorMessage.value = err instanceof ApiError ? err.message : String(err);
  } finally {
    busyAction.value = null;
  }
}

async function copyPresetLink(id: string, channel: "stable" | "test" = "stable"): Promise<void> {
  const suffix = channel === "test" ? "--dev" : "";
  try {
    await copyToClipboard(`/__sg/rules/${id}${suffix}.ini`);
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
        <div class="sg-imp-preset-bar">
          <span class="sg-imp-subhint">
            {{ t("正式版跟随 main，测试版跟随 dev；导入后仅创建草稿，不自动发布。") }}
          </span>
          <UiButton
            type="button"
            variant="quiet"
            size="sm"
            :loading="presetRefreshing"
            :title="t('立即刷新')"
            @click="refreshPresets"
          >
            <RefreshCw v-if="!presetRefreshing" class="h-3.5 w-3.5" aria-hidden="true" />
            <span>{{ presetRefreshing ? t("刷新中") : t("立即刷新") }}</span>
          </UiButton>
        </div>

        <p v-if="presetReport && presetReport.enabled === false" class="sg-imp-empty">
          {{ t("项目规则目录未启用，请在设置中开启后再试。") }}
        </p>
        <p v-else-if="presetLoading && !presetReport" class="sg-imp-empty">
          {{ t("正在读取项目规则…") }}
        </p>
        <p v-else-if="!presetCards.length" class="sg-imp-empty">
          {{ t("尚未拉取到项目规则，点击「立即刷新」重试。") }}
        </p>
        <ul v-else class="sg-imp-preset-list">
          <li v-for="card in presetCards" :key="card.id" class="sg-imp-preset-card">
            <div class="sg-imp-preset-copy">
              <div class="sg-imp-preset-head">
                <span class="sg-imp-preset-title">{{ card.label }}</span>
                <span class="sg-imp-badge is-repo">{{ t("仓库") }}</span>
                <span
                  v-if="card.existingStableId || (!card.hasStable && card.existingTestId)"
                  class="sg-imp-badge is-exists"
                >
                  {{ t("已存在") }}
                </span>
              </div>
              <p v-if="card.description" class="sg-imp-preset-desc">{{ card.description }}</p>
            </div>
            <div class="sg-imp-preset-actions">
              <template v-if="card.hasStable">
                <UiButton
                  v-if="card.existingStableId"
                  type="button"
                  variant="quiet"
                  size="sm"
                  class="sg-imp-act-btn"
                  @click="openExistingRule(card.existingStableId)"
                >
                  {{ t("打开已有规则") }}
                </UiButton>
                <UiButton
                  v-else
                  type="button"
                  variant="primary"
                  size="sm"
                  class="sg-imp-act-btn"
                  :loading="busyAction === `${card.id}:stable`"
                  @click="importPreset(card.id, 'stable')"
                >
                  {{ t("导入") }}
                </UiButton>
              </template>
              <template v-if="card.hasTest">
                <UiButton
                  v-if="card.existingTestId"
                  type="button"
                  variant="quiet"
                  size="sm"
                  class="sg-imp-act-btn"
                  @click="openExistingRule(card.existingTestId)"
                >
                  {{ t("打开测试版") }}
                </UiButton>
                <UiButton
                  v-else
                  type="button"
                  variant="quiet"
                  size="sm"
                  class="sg-imp-act-btn"
                  :loading="busyAction === `${card.id}:test`"
                  @click="importPreset(card.id, 'test')"
                >
                  {{ t("测试版") }}
                </UiButton>
              </template>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                class="sg-imp-act-btn"
                @click="copyPresetLink(card.id, card.hasStable ? 'stable' : 'test')"
              >
                <Copy class="h-3.5 w-3.5" aria-hidden="true" />
                <span>{{ t("复制链接") }}</span>
              </UiButton>
            </div>
          </li>
        </ul>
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
}
.sg-imp-tabs {
  display: flex;
  gap: 6px;
  padding: 4px;
  border-radius: 10px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  flex-wrap: wrap;
}
.sg-imp-tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 34px;
  padding: 0 12px;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  transition: background-color 0.15s ease, color 0.15s ease;
}
.sg-imp-tab:hover {
  color: var(--st-ink);
}
.sg-imp-tab.is-active {
  background: var(--st-seg-active-bg);
  color: var(--st-ink);
  box-shadow: var(--st-shadow-1);
}
.sg-imp-panel {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.sg-imp-preset-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}
.sg-imp-subhint {
  margin: 0;
  font-size: 12px;
  color: var(--st-ink-3);
  line-height: 1.5;
}
.sg-imp-empty {
  margin: 0;
  padding: 20px 12px;
  text-align: center;
  font-size: 13px;
  color: var(--st-ink-3);
  border: 1px dashed var(--st-line);
  border-radius: 10px;
}
.sg-imp-preset-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.sg-imp-preset-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px 16px;
  padding: 12px 16px;
  border-radius: 10px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  flex-wrap: wrap;
}
.sg-imp-preset-copy {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  flex: 1 1 240px;
}
.sg-imp-preset-head {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.sg-imp-preset-title {
  font-size: 13.5px;
  font-weight: 600;
  color: var(--st-ink);
  word-break: break-word;
}
.sg-imp-badge {
  display: inline-flex;
  align-items: center;
  flex-shrink: 0;
  font-size: 11px;
  font-weight: 600;
  line-height: 1.4;
  padding: 1px 7px;
  border-radius: 999px;
}
.sg-imp-badge.is-repo {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.sg-imp-badge.is-exists {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
.sg-imp-preset-desc {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: var(--st-ink-2);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  word-break: break-word;
}
.sg-imp-preset-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  flex-shrink: 0;
}
.sg-imp-act-btn {
  flex: 0 0 auto;
  width: auto;
}
.sg-imp-dropzone {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 28px 16px;
  border: 1.5px dashed var(--st-line-2);
  border-radius: 12px;
  background: var(--st-bg-soft);
  text-align: center;
  cursor: pointer;
  transition: border-color 0.15s ease, background-color 0.15s ease;
}
.sg-imp-dropzone:hover,
.sg-imp-dropzone.is-drag {
  border-color: var(--st-brand);
  background: var(--st-brand-soft);
}
.sg-imp-drop-icon {
  color: var(--st-ink-2);
}
.sg-imp-drop-title {
  margin: 0;
  font-size: 13.5px;
  font-weight: 500;
  color: var(--st-ink);
}
.sg-imp-error {
  margin: 0;
  font-size: 12px;
  color: var(--st-danger);
  background: var(--st-danger-soft);
  border: 1px solid color-mix(in srgb, var(--st-danger) 24%, transparent);
  border-radius: 8px;
  padding: 8px 12px;
}
@media (max-width: 639px) {
  .sg-imp-preset-card {
    align-items: flex-start;
    flex-direction: column;
    padding: 12px;
  }
  .sg-imp-preset-copy {
    flex: 0 0 auto;
    width: 100%;
  }
  .sg-imp-preset-actions {
    width: 100%;
  }
  .sg-imp-act-btn {
    min-height: 36px;
  }
}
</style>
