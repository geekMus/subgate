<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RuleSetBehavior,
  RuleSetDetail,
  RuleSetSummary,
  RuleSetValidation,
} from "@shared/types";
import { computed, nextTick, reactive, ref, useTemplateRef, watch } from "vue";
import { api, ApiError } from "../../api";
import ConfirmDialog from "../ui/ConfirmDialog.vue";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiPageLoading from "../ui/UiPageLoading.vue";
import UiSelect from "../ui/UiSelect.vue";
import { ruleSetBehaviorLabel, ruleSetBehaviors } from "./ruleLibrary";
import RuleSetCodeEditor from "./RuleSetCodeEditor.vue";
import RuleSetImportDialog from "./RuleSetImportDialog.vue";

defineProps<{ publicBaseUrl: string }>();

const emit = defineEmits<{
  changed: [];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const editBehaviorOptions = computed(ruleSetBehaviors);

// Import dialog state
const importOpen = ref(false);

function openImport() {
  importOpen.value = true;
}

function onImported(
  detail: RuleSetDetail,
  info: { behavior: string; skipped: number; overwritten: boolean },
) {
  const bLabel = ruleSetBehaviorLabel(info.behavior);
  if (info.overwritten) {
    emit("notify", t("rules.ruleSetPresetReset", { name: detail.name }), "ok");
  } else if (info.skipped > 0) {
    emit(
      "notify",
      t("rules.ruleSetImportedWithSkipped", {
        name: detail.name,
        behavior: bLabel,
        count: info.skipped,
      }),
      "ok",
    );
  } else {
    emit("notify", t("rules.ruleSetImported", { name: detail.name, behavior: bLabel }), "ok");
  }
  emit("changed");
}

// Editor dialog state
const editorDialog = useTemplateRef("editorDialog");
const editorOpen = ref(false);
const editingId = ref("");
const saving = ref(false);
const loadingDetail = ref(false);
const validating = ref(false);
const validation = ref<RuleSetValidation | null>(null);
const formError = ref("");
let editorRequest = 0;
let validationRequest = 0;
const codeEditorRef = ref<InstanceType<typeof RuleSetCodeEditor> | null>(null);
const validationBoxRef = ref<HTMLElement | null>(null);

const form = reactive({
  id: "",
  name: "",
  description: "",
  behavior: "classical" as RuleSetBehavior,
  content: "",
});

const contentPlaceholder = computed(() => {
  if (form.behavior === "domain") return "+.aki-game.com\n+.kurogame.com\nexact.example.com";
  if (form.behavior === "ipcidr") return "192.0.2.0/24\n2001:db8::/32";
  return "DOMAIN-SUFFIX,aki-game.com\nDOMAIN,api.example.com\nIP-CIDR,192.0.2.0/24,no-resolve";
});

watch([() => form.content, () => form.behavior], () => {
  validationRequest++;
  validating.value = false;
  validation.value = null;
});

function startEditor(id = "") {
  editorRequest++;
  validationRequest++;
  validating.value = false;
  editingId.value = id;
  form.id = id;
  form.name = "";
  form.description = "";
  form.behavior = "classical";
  form.content = "";
  validation.value = null;
  formError.value = "";
  loadingDetail.value = Boolean(id);
  editorOpen.value = true;
}

function openCreate() {
  startEditor();
}

async function openEditById(id: string) {
  startEditor(id);
  const request = editorRequest;
  try {
    const detail = await api.ruleSet(id);
    if (request !== editorRequest || !editorOpen.value) return;
    form.name = detail.name;
    form.description = detail.description;
    form.behavior = detail.behavior === "domain" || detail.behavior === "ipcidr"
      ? detail.behavior
      : "classical";
    form.content = detail.content;
  } catch (err) {
    if (request !== editorRequest || !editorOpen.value) return;
    editorOpen.value = false;
    emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
  } finally {
    if (request === editorRequest) loadingDetail.value = false;
  }
}

function dedupeContent() {
  const seen = new Set<string>();
  const kept: string[] = [];
  for (const raw of form.content.split(/\r?\n/)) {
    const trimmed = raw.trim();
    if (!trimmed || trimmed.startsWith("#") || trimmed.startsWith(";") || trimmed.startsWith("//")) {
      kept.push(raw);
      continue;
    }
    const key = trimmed.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    kept.push(trimmed);
  }
  form.content = kept.join("\n");
}

async function runValidate() {
  const request = ++validationRequest;
  validating.value = true;
  formError.value = "";
  try {
    const result = await api.validateRuleSet({
      behavior: form.behavior,
      content: form.content,
    });
    if (request !== validationRequest || !editorOpen.value) return;
    validation.value = result;
    if (!result.ok && result.issues.length) {
      const firstLine = validation.value.issues[0]?.line ?? 0;
      await nextTick();
      if (firstLine > 0) codeEditorRef.value?.scrollToLine(firstLine);
      validationBoxRef.value?.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  } catch (err) {
    if (request === validationRequest) {
      formError.value = err instanceof Error ? err.message : t("common.unknownError");
    }
  } finally {
    if (request === validationRequest) validating.value = false;
  }
}

function locateIssueLine(line: number) {
  codeEditorRef.value?.scrollToLine(line);
}

async function saveRuleSet() {
  if (saving.value || loadingDetail.value) return;
  formError.value = "";
  if (!form.name.trim()) {
    editorDialog.value?.restore();
    formError.value = t("rules.ruleSetNameRequired");
    return;
  }
  saving.value = true;
  try {
    const payload = {
      id: editingId.value ? undefined : form.id.trim() || undefined,
      name: form.name.trim(),
      description: form.description.trim(),
      behavior: form.behavior,
      content: form.content,
    };
    if (editingId.value) {
      await api.updateRuleSet(editingId.value, payload);
      emit("notify", t("rules.ruleSetSaved"), "ok");
    } else {
      await api.createRuleSet(payload);
      emit("notify", t("rules.ruleSetCreated"), "ok");
    }
    editorOpen.value = false;
    emit("changed");
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    saving.value = false;
  }
}

// Reset confirm
const resetTarget = ref<RuleSetSummary | null>(null);
const resettingId = ref("");

function requestReset(item: RuleSetSummary) {
  if (!item.isPreset || !item.presetModified || resettingId.value) return;
  resetTarget.value = item;
}

async function confirmReset() {
  const target = resetTarget.value;
  if (!target || resettingId.value) return;
  resettingId.value = target.id;
  try {
    const detail = await api.resetRuleSet(target.id);
    emit("notify", t("rules.ruleSetPresetReset", { name: detail.name }), "ok");
    resetTarget.value = null;
    emit("changed");
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
  } finally {
    resettingId.value = "";
  }
}

// Delete confirm
const deleteTarget = ref<RuleSetSummary | null>(null);
const deleting = ref(false);
const deleteForce = ref(false);

function requestDelete(item: RuleSetSummary) {
  deleteTarget.value = item;
  deleteForce.value = false;
}

async function confirmDelete() {
  const target = deleteTarget.value;
  if (!target || deleting.value) return;
  deleting.value = true;
  try {
    await api.deleteRuleSet(target.id, deleteForce.value);
    emit("notify", t("rules.ruleSetDeleted"), "ok");
    deleteTarget.value = null;
    emit("changed");
  } catch (err) {
    if (err instanceof ApiError && err.status === 409) {
      deleteForce.value = true;
      emit("notify", err.message, "err");
    } else {
      emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
    }
  } finally {
    deleting.value = false;
  }
}

defineExpose({ openCreate, openImport, openEditById, requestReset, requestDelete });
</script>

<template>
  <UiDialog
    ref="editorDialog"
    :open="editorOpen"
    size="xl"
    fullscreenable
    fill-height
    dialog-class="sg-rs-editor-dialog"
    :title="editingId ? t('rules.editRuleSet') : t('rules.newRuleSet')"
    :description="t('rules.ruleSetDialogDesc')"
    @update:open="(val) => { if (!val && !saving) editorOpen = false; }"
  >
    <UiPageLoading v-if="loadingDetail" :label="t('rules.loadingRuleSets')" />
    <div v-else class="sg-rs-editor-shell">
      <div class="sg-rs-editor-meta sg-rs-fields">
        <div>
          <label class="st-label st-label--required">{{ t("remoteConfig.name") }}</label>
          <el-input
            v-model="form.name"
            :aria-label="t('remoteConfig.name')"
            maxlength="120"
            :placeholder="t('rules.ruleSetNamePlaceholder')"
          />
        </div>
        <div>
          <label class="st-label">{{ t("rules.ruleSetBehavior") }}</label>
          <UiSelect v-model="form.behavior" :options="editBehaviorOptions" :aria-label="t('rules.ruleSetBehavior')" />
        </div>
      </div>
      <div class="sg-rs-editor-meta sg-rs-fields">
        <div>
          <label class="st-label">{{ t("settings.description") }}</label>
          <el-input
            v-model="form.description"
            :aria-label="t('settings.description')"
            maxlength="240"
            :placeholder="t('rules.ruleSetDescriptionPlaceholder')"
          />
        </div>
        <div>
          <label class="st-label">{{ editingId ? 'ID' : t("rules.ruleSetId") }}</label>
          <el-input
            v-model="form.id"
            class="mono"
            aria-label="ID"
            :disabled="Boolean(editingId)"
            maxlength="64"
            :placeholder="t('rules.ruleSetIdPlaceholder')"
          />
        </div>
      </div>

      <div class="sg-rs-editor-grow">
        <RuleSetCodeEditor
          ref="codeEditorRef"
          v-model="form.content"
          :behavior="form.behavior"
          :issues="validation?.issues ?? []"
          :placeholder="contentPlaceholder"
          :validating="validating"
          :title="t('rules.ruleSetContent')"
          fill-height
          @dedupe="dedupeContent"
          @validate="runValidate"
          @copy-error="emit('notify', t('common.copyFailed'), 'err')"
        />
        <p class="sg-rs-editor-meta st-hint mt-1 flex-none">{{ t("rules.ruleSetContentHint") }}</p>
      </div>

      <div v-if="validation" ref="validationBoxRef" class="sg-rs-validation flex-none" :class="validation.ok ? 'is-ok' : 'is-err'">
        <p class="text-xs font-medium">
          {{ validation.ok ? t("rules.ruleSetValidSummary", { count: validation.count }) : t("rules.ruleSetInvalidSummary", { count: validation.issues.length }) }}
        </p>
        <ul v-if="validation.issues.length" class="mt-1.5 space-y-1 text-xs mono">
          <li v-for="(iss, idx) in validation.issues.slice(0, 12)" :key="idx">
            <button
              type="button"
              class="sg-rs-issue-btn"
              @click="locateIssueLine(iss.line)"
            >
              L{{ iss.line }}: {{ iss.message }}<span v-if="iss.sample"> ({{ iss.sample }})</span>
            </button>
          </li>
        </ul>
      </div>
      <p v-if="formError" class="flex-none text-xs text-danger">{{ formError }}</p>
    </div>
    <template #footer>
      <UiButton type="button" variant="quiet" size="sm" :disabled="saving" @click="editorOpen = false">
        {{ t("common.cancel") }}
      </UiButton>
      <UiButton type="button" variant="primary" size="sm" :disabled="loadingDetail" :loading="saving" @click="saveRuleSet">
        {{ t("common.save") }}
      </UiButton>
    </template>
  </UiDialog>

  <RuleSetImportDialog
    :open="importOpen"
    :public-base-url="publicBaseUrl"
    @update:open="(val) => (importOpen = val)"
    @imported="onImported"
    @open-existing="openEditById"
    @notify="(msg, tone) => emit('notify', msg, tone)"
  />

  <ConfirmDialog
    :open="Boolean(resetTarget)"
    :title="t('rules.ruleSetResetTitle')"
    :message="t('rules.confirmResetPresetRuleSet', { name: resetTarget?.name ?? '', id: resetTarget?.id ?? '' })"
    :confirm-label="t('admin.resetPreset')"
    tone="primary"
    :loading="Boolean(resettingId)"
    @update:open="(val) => { if (!val && !resettingId) resetTarget = null; }"
    @confirm="confirmReset"
  />

  <ConfirmDialog
    :open="Boolean(deleteTarget)"
    :title="t('rules.deleteRuleSetTitle')"
    :message="deleteForce ? t('rules.deleteRuleSetForceMsg', { name: deleteTarget?.name ?? '' }) : t('rules.deleteRuleSetMsg', { name: deleteTarget?.name ?? '' })"
    :confirm-label="deleteForce ? t('rules.forceDelete') : t('admin.delete')"
    tone="danger"
    :loading="deleting"
    @update:open="(val) => { if (!val && !deleting) deleteTarget = null; }"
    @confirm="confirmDelete"
  />
</template>

<style scoped>
.sg-rs-fields {
  display: grid;
  grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
  gap: 10px;
  flex: none;
}
.sg-rs-fields > div {
  min-width: 0;
}
@media (max-width: 479px) {
  .sg-rs-fields {
    grid-template-columns: minmax(0, 1fr);
  }
}
.sg-rs-editor-shell {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.sg-rs-editor-grow {
  display: flex;
  flex-direction: column;
  min-height: 0;
}

@media (min-width: 640px) and (min-height: 580px) {
  :global(.sg-rs-editor-dialog.el-dialog:not(.is-fullscreen)) {
    width: min(1000px, calc(100vw - 48px)) !important;
    height: min(90dvh, 840px) !important;
    max-height: min(90dvh, 840px) !important;
  }

  :global(.sg-rs-editor-dialog.el-dialog:not(.is-fullscreen) .st-dialog-body.st-dialog-body--fill) {
    display: flex;
    flex-direction: column;
    padding: 14px 20px;
    overflow-y: auto;
    scrollbar-gutter: auto;
  }

  .sg-rs-editor-shell {
    flex: 1 1 auto;
    min-height: min-content;
  }

  .sg-rs-editor-grow {
    flex: 1 1 auto;
    min-height: 220px;
  }
}

.sg-rs-validation {
  max-height: min(25dvh, 200px);
  overflow-y: auto;
  overflow-wrap: anywhere;
  padding: 10px 12px;
  border-radius: 10px;
  border: 1px solid var(--st-line);
}

.sg-rs-validation.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 45%, var(--st-line));
  background: color-mix(in srgb, var(--st-ok) 8%, transparent);
  color: var(--st-ok);
}

.sg-rs-validation.is-err {
  border-color: color-mix(in srgb, var(--st-danger) 45%, var(--st-line));
  background: color-mix(in srgb, var(--st-danger) 8%, transparent);
  color: var(--st-danger);
}

.sg-rs-issue-btn {
  padding: 0;
  border: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
  text-decoration: underline;
  text-decoration-style: dotted;
  text-underline-offset: 2px;
}

</style>

<style>
.sg-rs-editor-dialog.is-fullscreen .sg-rs-editor-meta {
  display: none;
}

.sg-rs-editor-dialog.is-fullscreen .sg-rs-editor-shell,
.sg-rs-editor-dialog.is-fullscreen .sg-rs-editor-grow,
.sg-rs-editor-dialog.is-fullscreen .sg-ce,
.sg-rs-editor-dialog.is-fullscreen .sg-ce-body {
  flex: 1 1 0;
  min-height: 0;
  height: auto;
}
</style>
