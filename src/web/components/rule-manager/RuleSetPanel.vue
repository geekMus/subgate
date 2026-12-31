<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RuleSetBehavior,
  RuleSetDetail,
  RuleSetSummary,
  RuleSetValidation,
} from "@shared/types";
import { buildAbsolutePublicUrl, normalizeBaseUrl } from "@shared/urlScheme";
import {
  Globe,
  KeyRound,
  Layers,
  Lock,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
  Upload,
} from "lucide-vue-next";
import { computed, nextTick, reactive, ref, useTemplateRef } from "vue";
import { api, ApiError } from "../../api";
import { copyToClipboard } from "../../clipboard";
import { useCopyFeedback } from "../../composables/useCopyFeedback";
import { formatTime } from "../../format";
import AggUrlPreviewBar from "../AggUrlPreviewBar.vue";
import ConfirmDialog from "../ui/ConfirmDialog.vue";
import EmptyState from "../ui/EmptyState.vue";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiPageLoading from "../ui/UiPageLoading.vue";
import UiSelect from "../ui/UiSelect.vue";
import UiSwitch from "../ui/UiSwitch.vue";
import RuleSetCodeEditor from "./RuleSetCodeEditor.vue";
import RuleSetImportDialog from "./RuleSetImportDialog.vue";

const props = withDefaults(
  defineProps<{
    ruleSets: RuleSetSummary[];
    loading: boolean;
    loaded: boolean;
    publicBaseUrl?: string;
  }>(),
  { publicBaseUrl: "" },
);

const emit = defineEmits<{
  refresh: [];
  changed: [];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const searchQuery = ref("");
const behaviorFilter = ref<"all" | RuleSetBehavior>("all");
const visibilityFilter = ref<"all" | "public" | "private">("all");
const urlFormats = reactive<Record<string, "list" | "yaml">>({});
const { isCopied, markCopied } = useCopyFeedback();

const normalizedBaseUrl = computed(() => normalizeBaseUrl(props.publicBaseUrl));

const behaviorOptions = computed(() => [
  { value: "all", label: t("rules.allBehaviors") },
  { value: "classical", label: "Classical" },
  { value: "domain", label: "Domain" },
  { value: "ipcidr", label: "IP-CIDR" },
]);

const editBehaviorOptions = [
  { value: "classical", label: "Classical" },
  { value: "domain", label: "Domain" },
  { value: "ipcidr", label: "IP-CIDR" },
];

const visibilityOptions = computed(() => [
  { value: "all", label: t("rules.allVisibility") },
  { value: "public", label: t("rules.publicRuleSet") },
  { value: "private", label: t("rules.privateRuleSet") },
]);

const filtered = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  return props.ruleSets.filter((item) => {
    if (behaviorFilter.value !== "all" && item.behavior !== behaviorFilter.value) return false;
    if (visibilityFilter.value === "public" && !item.publicEnabled) return false;
    if (visibilityFilter.value === "private" && item.publicEnabled) return false;
    if (!q) return true;
    return [item.id, item.name, item.description].join(" ").toLowerCase().includes(q);
  });
});

function cardFormat(id: string): "list" | "yaml" {
  return urlFormats[id] === "yaml" ? "yaml" : "list";
}

function setCardFormat(id: string, fmt: "list" | "yaml"): void {
  urlFormats[id] = fmt;
}

function activeCardUrl(item: RuleSetSummary): string {
  const raw = cardFormat(item.id) === "yaml" ? item.publicYamlUrl : item.publicListUrl;
  return buildAbsolutePublicUrl(raw, props.publicBaseUrl);
}

async function copyUrl(key: string, url: string) {
  if (!url) return;
  try {
    await copyToClipboard(url);
  } catch {
    emit("notify", t("common.copyFailed"), "err");
    return;
  }
  markCopied(key);
  emit("notify", t("common.copied"), "ok");
}

// Import dialog state
const importOpen = ref(false);

function openImport() {
  importOpen.value = true;
}

function onImported(
  detail: RuleSetDetail,
  info: { behavior: string; skipped: number; overwritten: boolean },
) {
  const bLabel = behaviorLabel(info.behavior);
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
const formUrlFormat = ref<"list" | "yaml">("list");
const codeEditorRef = ref<InstanceType<typeof RuleSetCodeEditor> | null>(null);
const validationBoxRef = ref<HTMLElement | null>(null);

const form = reactive({
  id: "",
  name: "",
  description: "",
  behavior: "classical" as RuleSetBehavior,
  content: "",
  publicEnabled: false,
});

const contentPlaceholder = computed(() => {
  if (form.behavior === "domain") return "+.aki-game.com\n+.kurogame.com\nexact.example.com";
  if (form.behavior === "ipcidr") return "192.0.2.0/24\n2001:db8::/32";
  return "DOMAIN-SUFFIX,aki-game.com\nDOMAIN,api.example.com\nIP-CIDR,192.0.2.0/24,no-resolve";
});

const effectivePreviewSlug = computed(() => (editingId.value || form.id.trim().toLowerCase()));

const formPreviewUrl = computed(() => {
  const slug = effectivePreviewSlug.value;
  if (!slug || !form.publicEnabled) return "";
  return buildAbsolutePublicUrl(`/rulesets/${slug}.${formUrlFormat.value}`, props.publicBaseUrl);
});

const previewOriginPrefix = computed(() =>
  normalizedBaseUrl.value || (typeof window !== "undefined" ? window.location.origin : ""),
);

function openCreate() {
  editingId.value = "";
  form.id = "";
  form.name = "";
  form.description = "";
  form.behavior = "classical";
  form.content = "";
  form.publicEnabled = false;
  formUrlFormat.value = "list";
  validation.value = null;
  formError.value = "";
  editorOpen.value = true;
}

async function openEditById(id: string) {
  const existing = props.ruleSets.find((r) => r.id === id);
  if (existing) {
    await openEdit(existing);
    return;
  }
  editingId.value = id;
  form.id = id;
  form.name = "";
  form.description = "";
  form.behavior = "classical";
  form.content = "";
  form.publicEnabled = false;
  formUrlFormat.value = "list";
  validation.value = null;
  formError.value = "";
  loadingDetail.value = true;
  editorOpen.value = true;
  try {
    const detail = await api.ruleSet(id);
    form.name = detail.name;
    form.description = detail.description;
    form.behavior = (detail.behavior === "domain" || detail.behavior === "ipcidr"
      ? detail.behavior
      : "classical");
    form.content = detail.content;
    form.publicEnabled = detail.publicEnabled;
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    loadingDetail.value = false;
  }
}

async function openEdit(item: RuleSetSummary) {
  editingId.value = item.id;
  form.id = item.id;
  form.name = item.name;
  form.description = item.description;
  form.behavior = (item.behavior === "domain" || item.behavior === "ipcidr"
    ? item.behavior
    : "classical");
  form.content = "";
  form.publicEnabled = item.publicEnabled;
  formUrlFormat.value = cardFormat(item.id);
  validation.value = null;
  formError.value = "";
  loadingDetail.value = true;
  editorOpen.value = true;
  try {
    const detail = await api.ruleSet(item.id);
    form.name = detail.name;
    form.description = detail.description;
    form.behavior = (detail.behavior === "domain" || detail.behavior === "ipcidr"
      ? detail.behavior
      : "classical");
    form.content = detail.content;
    form.publicEnabled = detail.publicEnabled;
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    loadingDetail.value = false;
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
  validating.value = true;
  formError.value = "";
  try {
    validation.value = await api.validateRuleSet({
      behavior: form.behavior,
      content: form.content,
    });
    if (!validation.value.ok && validation.value.issues.length) {
      const firstLine = validation.value.issues[0]?.line ?? 0;
      await nextTick();
      if (firstLine > 0) codeEditorRef.value?.scrollToLine(firstLine);
      validationBoxRef.value?.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    validating.value = false;
  }
}

function locateIssueLine(line: number) {
  codeEditorRef.value?.scrollToLine(line);
}

async function saveRuleSet() {
  if (saving.value) return;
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
      publicEnabled: form.publicEnabled,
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

function canResetRuleSet(item: RuleSetSummary): boolean {
  return Boolean(item.isPreset && item.presetModified);
}

function resetDisabledTitle(item: RuleSetSummary): string {
  if (!item.isPreset) return t("rules.resetUnavailableNonPreset");
  if (!item.presetModified) return t("rules.resetUnavailableUnmodified");
  return t("admin.resetPreset");
}

function requestReset(item: RuleSetSummary) {
  if (!canResetRuleSet(item) || resettingId.value) return;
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

function behaviorLabel(behavior: string): string {
  if (behavior === "domain") return "Domain";
  if (behavior === "ipcidr") return "IP-CIDR";
  return "Classical";
}

defineExpose({ openCreate, openImport });
</script>

<template>
  <section class="st-card sg-rs-card">
    <div class="sg-rs-toolbar">
      <div class="sg-rs-search">
        <el-input
          v-model="searchQuery"
          clearable
          :aria-label="t('rules.searchRuleSets')"
          :placeholder="t('rules.searchRuleSetsPlaceholder')"
        >
          <template #prefix>
            <Search class="h-3.5 w-3.5" />
          </template>
        </el-input>
      </div>
      <div class="sg-rs-controls">
        <UiSelect
          v-model="behaviorFilter"
          :options="behaviorOptions"
          :aria-label="t('rules.ruleSetBehavior')"
          class="sg-rs-select"
        />
        <UiSelect
          v-model="visibilityFilter"
          :options="visibilityOptions"
          :aria-label="t('rules.filterVisibility')"
          class="sg-rs-select"
        />
        <UiButton
          type="button"
          variant="quiet"
          size="sm"
          class="sg-rs-refresh"
          :disabled="loading"
          :title="t('admin.refresh')"
          :aria-label="t('admin.refresh')"
          @click="emit('refresh')"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
        </UiButton>
      </div>
    </div>

    <div class="sg-rs-body">
      <UiPageLoading v-if="loading && !loaded" :label="t('rules.loadingRuleSets')" />
      <EmptyState
        v-else-if="!ruleSets.length"
        :icon="Layers"
        :title="t('rules.noRuleSetsYet')"
        :description="t('rules.noRuleSetsHint')"
      >
        <template #action>
          <div class="flex flex-wrap items-center justify-center gap-2">
            <UiButton type="button" variant="quiet" size="sm" @click="openImport">
              <Upload class="h-3.5 w-3.5" />
              {{ t("rules.importRuleSet") }}
            </UiButton>
            <UiButton type="button" variant="primary" size="sm" @click="openCreate">
              <Plus class="h-3.5 w-3.5" />
              {{ t("rules.newRuleSet") }}
            </UiButton>
          </div>
        </template>
      </EmptyState>
      <EmptyState
        v-else-if="!filtered.length"
        :icon="Search"
        :title="t('rules.noRuleSetsMatchFilter')"
        :description="t('rules.emptyHint')"
      />
      <div v-else class="sg-rs-grid">
        <article
          v-for="item in filtered"
          :key="item.id"
          class="sg-rs-item"
          :class="{ 'is-private': !item.publicEnabled }"
        >
          <div class="sg-rs-item__body">
            <div class="flex flex-wrap items-center gap-1.5">
              <button type="button" class="sg-rs-name" @click="openEdit(item)">
                {{ item.name }}
              </button>
              <span class="st-pill st-pill--compact mono">{{ item.id }}</span>
              <span class="st-pill st-pill--accent st-pill--compact">{{ behaviorLabel(item.behavior) }}</span>
              <span v-if="item.isPreset" class="sg-rs-badge-preset">{{ t("rules.ruleSetPresetBadge") }}</span>
              <span v-if="item.presetModified" class="st-pill st-pill--warn st-pill--compact">{{ t("rules.ruleSetPresetModified") }}</span>
              <span class="st-pill st-pill--compact" :class="item.publicEnabled ? 'st-pill--ok' : ''">
                <Globe v-if="item.publicEnabled" class="h-3 w-3" aria-hidden="true" />
                <Lock v-else class="h-3 w-3" aria-hidden="true" />
                {{ item.publicEnabled ? t("rules.publicRuleSet") : t("rules.privateRuleSet") }}
              </span>
            </div>
            <p v-if="item.description.trim()" class="sg-rs-desc">{{ item.description }}</p>
            <div class="flex flex-wrap items-center gap-x-3.5 gap-y-1 text-xs text-ink-3">
              <span>{{ t("rules.ruleSetEntriesCount", { count: item.ruleCount }) }}</span>
              <span>{{ t("rules.ruleSetRefCount", { count: item.referencedBy.length }) }}</span>
              <span>{{ t("rules.updatedTime", { time: formatTime(item.updatedAt) }) }}</span>
            </div>

            <div class="mt-auto pt-3">
              <AggUrlPreviewBar
                v-if="item.publicEnabled"
                :label="t('rules.ruleSetAccessUrl')"
                :url="activeCardUrl(item)"
                :copied="isCopied(`rs:${item.id}:${cardFormat(item.id)}`)"
                single-line
                @copy="copyUrl(`rs:${item.id}:${cardFormat(item.id)}`, activeCardUrl(item))"
              >
                <template #actions>
                  <div class="sg-rs-fmt" role="group">
                    <button
                      type="button"
                      class="sg-rs-fmt-btn mono"
                      :class="{ 'is-active': cardFormat(item.id) === 'list' }"
                      :aria-pressed="cardFormat(item.id) === 'list'"
                      @click="setCardFormat(item.id, 'list')"
                    >
                      .list
                    </button>
                    <button
                      type="button"
                      class="sg-rs-fmt-btn mono"
                      :class="{ 'is-active': cardFormat(item.id) === 'yaml' }"
                      :aria-pressed="cardFormat(item.id) === 'yaml'"
                      @click="setCardFormat(item.id, 'yaml')"
                    >
                      .yaml
                    </button>
                  </div>
                </template>
              </AggUrlPreviewBar>
              <p v-else class="sg-rs-private-bar">
                <Lock class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                <span>{{ t("rules.ruleSetPrivateHint") }}</span>
              </p>
            </div>
          </div>

          <footer class="sg-rs-item__foot">
            <div class="flex min-w-0 flex-wrap items-center gap-1.5 text-[11px] text-ink-3">
              <span v-if="item.referencedBy.length" class="truncate">
                {{ item.referencedBy.map((r) => r.ruleName).join(" · ") }}
              </span>
            </div>
            <div class="flex shrink-0 items-center gap-1">
              <UiButton
                type="button"
                variant="ghost"
                size="sm"
                :disabled="!canResetRuleSet(item) || resettingId === item.id"
                :title="resetDisabledTitle(item)"
                :aria-label="resetDisabledTitle(item)"
                @click="requestReset(item)"
              >
                <RotateCcw class="h-3.5 w-3.5" :class="{ 'animate-spin': resettingId === item.id }" />
                <span>{{ t("admin.resetPreset") }}</span>
              </UiButton>
              <UiButton type="button" variant="ghost" size="sm" @click="openEdit(item)">
                <Pencil class="h-3.5 w-3.5" />
                <span>{{ t("admin.edit") }}</span>
              </UiButton>
              <UiButton
                type="button"
                variant="ghost"
                size="sm"
                class="text-danger hover:text-danger"
                :title="t('admin.delete')"
                :aria-label="t('admin.delete')"
                @click="requestDelete(item)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("admin.delete") }}</span>
              </UiButton>
            </div>
          </footer>
        </article>
      </div>
    </div>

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
        <div class="sg-rs-editor-meta grid flex-none grid-cols-1 gap-2.5 sm:grid-cols-[minmax(0,4fr)_minmax(0,2fr)_minmax(0,5fr)]">
          <div>
            <label class="st-label st-label--required">{{ t("remoteConfig.name") }}</label>
            <el-input v-model="form.name" maxlength="120" :placeholder="t('rules.ruleSetNamePlaceholder')" />
          </div>
          <div>
            <label class="st-label">{{ t("rules.ruleSetBehavior") }}</label>
            <UiSelect v-model="form.behavior" :options="editBehaviorOptions" :aria-label="t('rules.ruleSetBehavior')" />
          </div>
          <div>
            <label class="st-label">{{ t("settings.description") }}</label>
            <el-input v-model="form.description" maxlength="240" :placeholder="t('rules.ruleSetDescriptionPlaceholder')" />
          </div>
        </div>

        <div class="sg-rs-editor-meta sg-rs-id-card flex-none">
          <div class="sg-rs-id-card__head">
            <div class="flex min-w-0 flex-wrap items-center gap-2">
              <span class="st-head-icon st-head-icon--violet sg-rs-id-icon" aria-hidden="true">
                <KeyRound class="h-3.5 w-3.5" />
              </span>
              <label class="sg-rs-id-card__label">{{ t("rules.ruleSetId") }}</label>
              <span
                v-if="!editingId && !form.id.trim()"
                class="st-pill st-pill--compact"
              >
                {{ t("profiles.auto") }}
              </span>
              <span
                v-else-if="!editingId && form.id.trim()"
                class="st-pill st-pill--accent st-pill--compact"
              >
                {{ t("profiles.customId") }}
              </span>
              <span class="hidden text-[11px] text-ink-3 lg:inline">{{ t("rules.exposePublicRuleSetHint") }}</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="text-xs font-medium text-ink-2">{{ t("rules.exposePublicRuleSet") }}</span>
              <UiSwitch v-model="form.publicEnabled" :label="t('rules.exposePublicRuleSet')" />
            </div>
          </div>

          <div class="grid grid-cols-1 gap-2 lg:grid-cols-[minmax(0,2fr)_minmax(0,3fr)] lg:items-center">
            <el-input
              v-model="form.id"
              class="mono"
              :disabled="Boolean(editingId)"
              maxlength="64"
              :placeholder="t('rules.ruleSetIdPlaceholder')"
            >
              <template #prepend>/rulesets/</template>
            </el-input>

            <AggUrlPreviewBar
              v-if="form.publicEnabled"
              :label="t('rules.ruleSetAccessUrl')"
              :url="formPreviewUrl"
              :copied="isCopied('rs:form-preview')"
              surface="base"
              single-line
              :disabled="!formPreviewUrl"
              @copy="copyUrl('rs:form-preview', formPreviewUrl)"
            >
              <template v-if="!formPreviewUrl" #url>
                {{ previewOriginPrefix }}/rulesets/<span class="sg-rs-url-placeholder">&lt;{{ t("profiles.autoGenerated") }}&gt;</span>.{{ formUrlFormat }}
              </template>
              <template #actions>
                <div class="sg-rs-fmt" role="group">
                  <button
                    type="button"
                    class="sg-rs-fmt-btn mono"
                    :class="{ 'is-active': formUrlFormat === 'list' }"
                    :aria-pressed="formUrlFormat === 'list'"
                    @click="formUrlFormat = 'list'"
                  >
                    .list
                  </button>
                  <button
                    type="button"
                    class="sg-rs-fmt-btn mono"
                    :class="{ 'is-active': formUrlFormat === 'yaml' }"
                    :aria-pressed="formUrlFormat === 'yaml'"
                    @click="formUrlFormat = 'yaml'"
                  >
                    .yaml
                  </button>
                </div>
              </template>
            </AggUrlPreviewBar>
            <p v-else class="sg-rs-private-bar !min-h-[38px]">
              <Lock class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>{{ t("rules.ruleSetPrivateHint") }}</span>
            </p>
          </div>
          <p class="sg-rs-id-card__hint lg:hidden">{{ t("rules.exposePublicRuleSetHint") }}</p>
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
        <UiButton type="button" variant="primary" size="sm" :loading="saving" @click="saveRuleSet">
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
      :busy="Boolean(resettingId)"
      @update:open="(val) => { if (!val && !resettingId) resetTarget = null; }"
      @confirm="confirmReset"
    />

    <ConfirmDialog
      :open="Boolean(deleteTarget)"
      :title="t('rules.deleteRuleSetTitle')"
      :message="deleteForce ? t('rules.deleteRuleSetForceMsg', { name: deleteTarget?.name ?? '' }) : t('rules.deleteRuleSetMsg', { name: deleteTarget?.name ?? '' })"
      :confirm-label="deleteForce ? t('rules.forceDelete') : t('admin.delete')"
      tone="danger"
      :busy="deleting"
      @update:open="(val) => { if (!val && !deleting) deleteTarget = null; }"
      @confirm="confirmDelete"
    />
  </section>
</template>

<style scoped>
.sg-rs-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
}

.sg-rs-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.sg-rs-search {
  flex: 1 1 220px;
  min-width: 180px;
}

.sg-rs-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.sg-rs-select {
  width: 132px;
}

.sg-rs-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(380px, 1fr));
  gap: 12px;
}

.sg-rs-item {
  display: flex;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
}

.sg-rs-item.is-private {
  background: color-mix(in srgb, var(--st-bg-soft) 55%, var(--st-bg));
}

.sg-rs-item__body {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  padding: 14px 16px 12px;
}

.sg-rs-item__foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
  padding: 8px 12px 8px 16px;
  border-top: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 55%, var(--st-bg));
}

.sg-rs-name {
  border: 0;
  padding: 0;
  background: transparent;
  font-size: 14.5px;
  font-weight: 600;
  color: var(--st-ink);
  cursor: pointer;
  text-align: left;
}

.sg-rs-name:hover {
  color: var(--st-brand-text);
}

.sg-rs-desc {
  margin: 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--st-ink-2);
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

.sg-rs-fmt {
  display: inline-flex;
  flex: none;
  align-items: center;
  padding: 2px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
}

.sg-rs-fmt-btn {
  height: 22px;
  padding: 0 6px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 500;
  line-height: 1;
  cursor: pointer;
  white-space: nowrap;
}

.sg-rs-fmt-btn.is-active {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.sg-rs-private-bar {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 42px;
  margin: 0;
  padding: 6px 10px;
  border: 1px dashed var(--st-line);
  border-radius: 9px;
  background: color-mix(in srgb, var(--st-bg-soft) 72%, var(--st-bg));
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
}

.sg-rs-id-card {
  display: flex;
  flex-direction: column;
  gap: 9px;
  min-width: 0;
  padding: 11px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-bg-soft) 72%, var(--st-bg));
}

.sg-rs-id-card__head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.sg-rs-id-icon {
  width: 24px;
  height: 24px;
  border-radius: 7px;
}

.sg-rs-id-card__label {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--st-ink);
}

.sg-rs-id-card__hint {
  margin: 0;
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--st-ink-3);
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

.sg-rs-url-placeholder {
  color: var(--st-ink-3);
  font-style: italic;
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

@media (max-width: 639px) {
  .sg-rs-card {
    padding: 12px;
  }

  .sg-rs-controls {
    display: contents;
  }

  .sg-rs-toolbar {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .sg-rs-search {
    order: 1;
    flex: 1 1 calc(100% - 48px);
    min-width: 0;
  }

  .sg-rs-refresh {
    order: 1;
    flex: none;
  }

  .sg-rs-select {
    order: 2;
    flex: 1 1 calc(50% - 4px);
    width: auto;
    min-width: 0;
  }

  .sg-rs-grid {
    grid-template-columns: 1fr;
  }

  .sg-rs-item__foot {
    padding: 8px 12px;
  }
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
