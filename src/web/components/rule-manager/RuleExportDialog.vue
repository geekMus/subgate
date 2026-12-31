<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RuleExportFormat,
  RuleExportPreviewResponse,
  RulePostprocessProfile,
  RuleSetExportMode,
  RuleSpec,
} from "@shared/types";
import { Check, Copy, Download, Info, ShieldAlert } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../../api";
import { copyToClipboard } from "../../clipboard";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiPageLoading from "../ui/UiPageLoading.vue";
import UiSwitch from "../ui/UiSwitch.vue";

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
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const format = ref<RuleExportFormat>("ini");
const rulesetMode = ref<RuleSetExportMode>("inline");
const bakeStatic = ref(true);
const loading = ref(false);
const error = ref("");
const preview = ref<RuleExportPreviewResponse | null>(null);
const copied = ref(false);

const formatTabs = computed<Array<{ value: RuleExportFormat; label: string }>>(() => [
  { value: "ini", label: t("rules.exportFormatIni") },
  { value: "clash", label: t("rules.exportFormatClash") },
  { value: "json", label: t("rules.exportFormatJson") },
]);

const modeTabs = computed<Array<{ value: RuleSetExportMode; label: string }>>(() => [
  { value: "inline", label: t("rules.exportRuleSetInline") },
  { value: "url", label: t("rules.exportRuleSetUrl") },
]);

async function loadPreview() {
  if (!props.open) return;
  loading.value = true;
  error.value = "";
  try {
    preview.value = await api.exportRulePreview({
      id: props.ruleId || undefined,
      name: props.name,
      description: props.description,
      spec: props.spec,
      profile: props.profile,
      format: format.value,
      rulesetMode: rulesetMode.value,
      bakeStatic: bakeStatic.value,
    });
  } catch (err) {
    error.value = err instanceof Error ? err.message : t("rules.failedExportRule");
  } finally {
    loading.value = false;
  }
}

watch(
  () => [props.open, format.value, rulesetMode.value, bakeStatic.value],
  ([isOpen]) => {
    if (isOpen) void loadPreview();
  },
);

async function copyContent() {
  if (!preview.value?.content) return;
  try {
    await copyToClipboard(preview.value.content);
  } catch {
    emit("notify", t("common.copyFailed"), "err");
    return;
  }
  copied.value = true;
  emit("notify", t("common.copied"), "ok");
  setTimeout(() => {
    copied.value = false;
  }, 1800);
}

function downloadFile() {
  if (!preview.value) return;
  const blob = new Blob([preview.value.content], { type: preview.value.contentType });
  const url = URL.createObjectURL(blob);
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
    size="lg"
    :title="t('rules.exportRule')"
    :description="t('rules.exportStandaloneDesc')"
    @update:open="(val) => emit('update:open', val)"
  >
    <div class="space-y-3">
      <div class="sg-exp-controls">
        <div class="sg-exp-seg" role="tablist" :aria-label="t('rules.exportFormatLabel')">
          <button
            v-for="tab in formatTabs"
            :key="tab.value"
            type="button"
            role="tab"
            class="sg-exp-seg__btn"
            :class="{ 'is-active': format === tab.value }"
            :aria-selected="format === tab.value"
            @click="format = tab.value"
          >
            {{ tab.label }}
          </button>
        </div>

        <div v-if="format !== 'json'" class="sg-exp-options">
          <div class="sg-exp-seg" role="group" :aria-label="t('rules.exportRuleSetModeLabel')">
            <button
              v-for="tab in modeTabs"
              :key="tab.value"
              type="button"
              class="sg-exp-seg__btn"
              :class="{ 'is-active': rulesetMode === tab.value }"
              @click="rulesetMode = tab.value"
            >
              {{ tab.label }}
            </button>
          </div>
          <label class="sg-exp-switch">
            <span>{{ t("rules.exportBakeStatic") }}</span>
            <UiSwitch v-model="bakeStatic" :label="t('rules.exportBakeStatic')" />
          </label>
        </div>
      </div>

      <UiPageLoading v-if="loading && !preview" :label="t('rules.exportLoading')" />
      <p v-else-if="error" class="text-xs text-danger">{{ error }}</p>

      <template v-else-if="preview">
        <div v-if="preview.bakedNotes.length || preview.omittedDynamicPolicies.length" class="sg-exp-notes">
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

        <div class="sg-exp-code-wrap">
          <div class="sg-exp-code-head">
            <span class="mono text-xs text-ink-3 truncate">{{ preview.filename }}</span>
            <span class="text-[11px] text-ink-3">{{ preview.content.length }} B</span>
          </div>
          <pre class="sg-exp-code mono"><code>{{ preview.content }}</code></pre>
        </div>
      </template>
    </div>

    <template #footer>
      <UiButton type="button" variant="quiet" size="sm" @click="emit('update:open', false)">
        {{ t("common.close") }}
      </UiButton>
      <UiButton type="button" variant="quiet" size="sm" :disabled="!preview" @click="copyContent">
        <Check v-if="copied" class="h-3.5 w-3.5" />
        <Copy v-else class="h-3.5 w-3.5" />
        {{ copied ? t("common.copied") : t("common.copy") }}
      </UiButton>
      <UiButton type="button" variant="primary" size="sm" :disabled="!preview" @click="downloadFile">
        <Download class="h-3.5 w-3.5" />
        {{ t("rules.downloadFile") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.sg-exp-controls {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sg-exp-options {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.sg-exp-seg {
  display: inline-flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 3px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.sg-exp-seg__btn {
  min-height: 30px;
  padding: 0 12px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
}

.sg-exp-seg__btn.is-active {
  background: var(--st-bg);
  color: var(--st-brand-text);
  box-shadow: var(--st-shadow-1);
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
  grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
  gap: 10px;
}

.sg-exp-note-box {
  padding: 10px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.sg-exp-note-box.is-ok {
  border-color: color-mix(in srgb, var(--st-brand) 30%, var(--st-line));
}

.sg-exp-note-box.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 45%, var(--st-line));
}

.sg-exp-note-title {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0 0 6px;
  font-size: 12px;
  font-weight: 600;
  color: var(--st-ink);
}

.sg-exp-note-list {
  margin: 0;
  padding-left: 16px;
  font-size: 11px;
  line-height: 1.55;
  color: var(--st-ink-2);
}

.sg-exp-code-wrap {
  border: 1px solid var(--st-line);
  border-radius: 10px;
  overflow: hidden;
  background: var(--st-bg-soft);
}

.sg-exp-code-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-exp-code {
  margin: 0;
  padding: 12px;
  max-height: 360px;
  overflow: auto;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--st-ink);
  white-space: pre-wrap;
  word-break: break-word;
}
</style>
