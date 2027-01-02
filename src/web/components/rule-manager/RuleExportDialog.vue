<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RuleExportFormat,
  RuleExportPreviewResponse,
  RulePostprocessProfile,
  RuleSetExportMode,
  RuleSpec,
} from "@shared/types";
import { Check, Copy, Download, FileOutput, Info, ShieldAlert } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../../api";
import { copyToClipboard } from "../../clipboard";
import { useCopyFeedback } from "../../composables/useCopyFeedback";
import { formatBytes } from "../../format";
import CodeViewer from "../ui/CodeViewer.vue";
import { RULE_HIGHLIGHT_LINE_LIMIT } from "../ui/logCodeHighlight";
import UiButton from "../ui/UiButton.vue";
import UiCollapse from "../ui/UiCollapse.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiPageLoading from "../ui/UiPageLoading.vue";
import UiSwitch from "../ui/UiSwitch.vue";
import RuleTabs from "./RuleTabs.vue";
import { vRuleReveal } from "./ruleMotion";

const props = defineProps<{
  open: boolean;
  ruleId?: string;
  name: string;
  description: string;
  spec: RuleSpec;
  profile: RulePostprocessProfile;
}>();

const emit = defineEmits<{
  "update:open": [value: boolean];
  closed: [];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const format = ref<RuleExportFormat>("ini");
const rulesetMode = ref<RuleSetExportMode>("url");
const bakeStatic = ref(false);
const loading = ref(false);
const error = ref("");
const notesOpen = ref(false);
const preview = ref<RuleExportPreviewResponse | null>(null);
const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();
const copied = computed(() => isCopied("export"));
const file = computed(() => preview.value && new Blob([preview.value.content], { type: preview.value.contentType }));
const hasLocalSets = computed(() => props.spec.entries.some((entry) => entry.enabled && entry.kind === "ruleset"));
const inlinedFallback = computed(() => rulesetMode.value === "url" && !loading.value && !!preview.value?.inlinedRuleSets);

const hasNotes = computed(() => Boolean(preview.value?.bakedNotes.length || preview.value?.omittedDynamicPolicies.length));
const previewLanguage = computed(() => {
  if (preview.value?.format === "ini") return "ini";
  if (preview.value?.format === "json") return "json";
  return "rule";
});
const formatTabs = computed(() => [
  { value: "ini", label: t("inspection.subconverterIni"), short: "INI" },
  { value: "clash", label: t("rules.exportFormatClash"), short: "YAML" },
  { value: "json", label: t("rules.exportFormatJson"), short: "JSON" },
] as const);
const modeTabs = computed(() => [
  { value: "url", label: t("rules.exportRuleSetUrl") },
  { value: "inline", label: t("rules.exportRuleSetInline") },
] as const);

watch(
  [() => props.open, () => props.spec, format, rulesetMode, bakeStatic],
  async ([open], _, onCleanup) => {
    if (!open) return;
    let cancelled = false;
    onCleanup(() => { cancelled = true; });
    clearCopyFeedback();
    loading.value = true;
    error.value = "";
    try {
      const result = await api.exportRulePreview({
        id: props.ruleId || undefined,
        name: props.name,
        description: props.description,
        spec: props.spec,
        profile: props.profile,
        format: format.value,
        rulesetMode: rulesetMode.value,
        bakeStatic: bakeStatic.value,
      });
      if (!cancelled) preview.value = result;
    } catch (err) {
      if (cancelled) return;
      preview.value = null;
      error.value = err instanceof Error ? err.message : t("rules.failedExportRule");
    } finally {
      if (!cancelled) loading.value = false;
    }
  },
  { immediate: true },
);

async function copyContent() {
  const current = preview.value;
  if (loading.value || !current) return;
  try {
    await copyToClipboard(current.content);
    if (current === preview.value) markCopied("export");
    emit("notify", t("common.copied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

function downloadFile() {
  if (loading.value || !preview.value || !file.value) return;
  const url = URL.createObjectURL(file.value);
  const link = document.createElement("a");
  link.href = url;
  link.download = preview.value.filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  URL.revokeObjectURL(url);
  emit("notify", t("rules.ruleExported"), "ok");
}
</script>

<template>
  <UiDialog
    :open="open"
    size="xl"
    fullscreenable
    dialog-class="sg-exp-dialog"
    :title="t('rules.exportRule')"
    :description="t('rules.exportStandaloneDesc')"
    @update:open="(val) => emit('update:open', val)"
    @closed="emit('closed')"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--blue" aria-hidden="true"><FileOutput class="h-4 w-4" /></span>
    </template>
    <template #header-actions>
      <button
        v-if="hasNotes"
        class="sg-exp-more"
        type="button"
        :title="t('rules.exportDetails')"
        :aria-label="t('rules.exportDetails')"
        :aria-expanded="notesOpen"
        @click="notesOpen = !notesOpen"
      >
        <Info class="h-4 w-4" /><span>{{ t("rules.exportDetails") }}</span>
      </button>
    </template>
    <div class="sg-exp-shell" :aria-busy="loading">
      <div class="sg-exp-controls">
        <RuleTabs class="sg-exp-formats" :aria-label="t('rules.exportFormatLabel')">
          <button
            v-for="tab in formatTabs"
            :key="tab.value"
            type="button"
            role="tab"
            :aria-label="tab.label"
            :tabindex="format === tab.value ? 0 : -1"
            :aria-selected="format === tab.value"
            @click="format = tab.value"
          >
            <span>{{ tab.label }}</span><span class="mono">{{ tab.short }}</span>
          </button>
        </RuleTabs>
        <UiCollapse :open="format !== 'json'">
          <div class="sg-exp-options">
            <RuleTabs v-if="hasLocalSets" class="sg-exp-mode" role="group" :aria-label="t('rules.exportRuleSetModeLabel')">
              <button
                v-for="tab in modeTabs"
                :key="tab.value"
                type="button"
                :aria-pressed="rulesetMode === tab.value"
                @click="rulesetMode = tab.value"
              >{{ tab.label }}</button>
            </RuleTabs>
            <label class="sg-exp-switch">
              {{ t("rules.exportBakeStatic") }}
              <UiSwitch v-model="bakeStatic" :label="t('rules.exportBakeStatic')" />
            </label>
          </div>
          <p v-if="inlinedFallback" class="st-hint mt-2">{{ t("rules.exportPrivateSet") }}</p>
        </UiCollapse>
      </div>
      <UiPageLoading v-if="loading && !preview" :label="t('rules.exportLoading')" />
      <p v-else-if="error" class="st-field-error" role="alert">{{ error }}</p>
      <template v-else-if="preview && file">
        <UiCollapse v-if="hasNotes" class="sg-exp-details" :open="notesOpen">
          <div class="sg-exp-notes">
            <div v-if="preview.bakedNotes.length" class="sg-exp-note-box is-ok">
              <p class="sg-exp-note-title">
                <Info class="h-3.5 w-3.5 shrink-0" />
                <span>{{ t("rules.exportBakedTitle") }}</span>
              </p>
              <ul class="sg-exp-note-list">
                <li v-for="(note, idx) in preview.bakedNotes" :key="idx">{{ note }}</li>
              </ul>
            </div>
            <div v-if="preview.omittedDynamicPolicies.length" class="sg-exp-note-box is-warn">
              <p class="sg-exp-note-title">
                <ShieldAlert class="h-3.5 w-3.5 shrink-0" />
                <span>{{ t("rules.exportOmittedTitle") }}</span>
              </p>
              <ul class="sg-exp-note-list">
                <li v-for="(note, idx) in preview.omittedDynamicPolicies" :key="idx">{{ note }}</li>
              </ul>
            </div>
          </div>
        </UiCollapse>
        <div v-rule-reveal="preview.filename" class="sg-exp-code-wrap" :inert="loading">
          <CodeViewer
            :key="preview.filename"
            class="sg-exp-code"
            :title="preview.filename"
            :code="preview.content"
            :language="previewLanguage"
            :highlight-line-limit="RULE_HIGHLIGHT_LINE_LIMIT"
            :show-copy="false"
            hide-count
            wrap-default
          >
            <template #head-actions>
              <span class="shrink-0">{{ formatBytes(file.size) }}</span>
            </template>
          </CodeViewer>
        </div>
      </template>
    </div>

    <template #footer>
      <UiButton type="button" variant="quiet" size="sm" :disabled="loading || !preview" @click="copyContent">
        <Check v-if="copied" class="h-3.5 w-3.5" />
        <Copy v-else class="h-3.5 w-3.5" />
        {{ copied ? t("common.copied") : t("common.copy") }}
      </UiButton>
      <UiButton type="button" variant="primary" size="sm" :disabled="loading || !preview" @click="downloadFile">
        <Download class="h-3.5 w-3.5" />
        {{ t("rules.downloadFile") }}
      </UiButton>
      <UiButton type="button" class="sg-exp-close" variant="quiet" size="sm" @click="emit('update:open', false)">
        {{ t("common.close") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.sg-exp-shell {
  display: flex;
  flex-direction: column;
  min-width: 0;
  --exp-gap: 10px;
}
.sg-exp-shell > :not(.sg-exp-controls, .sg-exp-details) { margin-top: var(--exp-gap); }
.sg-exp-formats .mono { display: none; }
.sg-exp-options {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
  padding-top: 10px;
}
.sg-exp-mode { min-width: 0; }
.sg-exp-more {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-width: 34px;
  min-height: 34px;
  margin-top: -4px;
  padding-inline: 8px;
  border-radius: var(--st-r-md);
  font-size: 12px;
  color: var(--st-ink-2);
  transition: color var(--st-t-fast), background-color var(--st-t-fast);
}
.sg-exp-more:hover, .sg-exp-more[aria-expanded="true"] {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}
.sg-exp-switch {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  color: var(--st-ink-2);
}

.sg-exp-notes {
  display: grid;
  padding-top: var(--exp-gap);
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 230px), 1fr));
  gap: 10px;
}

.sg-exp-note-box {
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.sg-exp-note-box.is-ok {
  color: var(--st-teal);
  border-color: color-mix(in srgb, var(--st-teal) 28%, var(--st-line));
  background: color-mix(in srgb, var(--st-teal) 5%, var(--st-bg));
}

.sg-exp-note-box.is-warn {
  color: var(--st-warn);
  border-color: color-mix(in srgb, var(--st-warn) 28%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn) 5%, var(--st-bg));
}

.sg-exp-note-title {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0 0 6px;
  font-size: 12px;
  font-weight: 600;
}

.sg-exp-note-list {
  margin: 0;
  padding-left: 16px;
  font-size: 12px;
  overflow-wrap: anywhere;
  line-height: 1.55;
  color: var(--st-ink-2);
}

.sg-exp-code-wrap[inert] { opacity: 0.55; }
.sg-exp-code-wrap {
  display: flex;
  height: clamp(235px, 48dvh, 500px);
  transition: opacity var(--st-t-fast);
}
.sg-exp-code :deep(.st-cv-head) { flex-wrap: nowrap; }
.sg-exp-code :deep(.st-cv-title) { overflow: hidden; }
.sg-exp-code :deep(.st-cv-actions) { flex: none; }
.sg-exp-code :deep(.st-cv-body.is-wrap .st-cv-code) { word-break: keep-all; }
.sg-exp-code :deep(.st-tok-url) { word-break: break-all; }
@media (max-width: 1023px), (pointer: coarse) {
  .sg-exp-switch { min-height: 36px; }
  .sg-exp-code :deep(.st-cv-btn) { min-height: 34px; }
}
@media (max-width: 639px), (max-height: 520px) {
  .sg-exp-formats span:first-child { display: none; }
  .sg-exp-formats .mono { display: inline; }
  .sg-exp-more span { display: none; }
}
@media (max-height: 640px), (max-width: 399px) {
  :global(.sg-exp-dialog .st-dialog-description) { display: none; }
  .sg-exp-shell { --exp-gap: 6px; }
}
@media (max-height: 520px) and (min-width: 640px) {
  .sg-exp-controls { display: flex; align-items: center; gap: 12px; }
  .sg-exp-formats { flex: 1; }
  .sg-exp-options { gap: 12px; padding: 0; }
  .sg-exp-code :deep(.st-cv-head) { padding-block: 3px; }
  :global(.sg-exp-dialog.st-el-dialog .st-dialog-body) { padding-block: 10px; }
}
@media (max-width: 639px) {
  .sg-exp-mode { width: 100%; }
  .sg-exp-switch { width: 100%; justify-content: space-between; }
  .sg-exp-code :deep(.st-cv-code) { padding-inline: 8px; font-size: 12px; }
  .sg-exp-code :deep(.st-cv-title-text) { white-space: normal; overflow-wrap: anywhere; }
  .sg-exp-code :deep(.st-cv-btn) { justify-content: center; min-width: 34px; }
  .sg-exp-code :deep(.st-cv-btn span) { display: none; }
}
@media (max-width: 399px) {
  .sg-exp-close.el-button, .sg-exp-code :deep(.st-cv-title svg) { display: none; }
}
:global(.sg-exp-dialog.is-fullscreen .sg-exp-more),
:global(.sg-exp-dialog.is-fullscreen .sg-exp-controls),
:global(.sg-exp-dialog.is-fullscreen .sg-exp-details) { display: none; }
:global(.sg-exp-dialog.is-fullscreen .st-dialog-body),
:global(.sg-exp-dialog.is-fullscreen .sg-exp-shell),
:global(.sg-exp-dialog.is-fullscreen .sg-exp-code-wrap) {
  display: flex;
  flex-direction: column;
  flex: 1 1 0;
  min-height: 0;
  max-height: none;
  --exp-gap: 0px;
}
</style>
