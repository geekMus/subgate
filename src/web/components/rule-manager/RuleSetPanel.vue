<script setup lang="ts">
import { t } from "@shared/i18n";
import type {
  RuleSetBehavior,
  RuleSetSummary,
  RuleSetValidation,
} from "@shared/types";
import {
  Check,
  Copy,
  Globe,
  Layers,
  Lock,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Trash2,
} from "lucide-vue-next";
import { computed, reactive, ref } from "vue";
import { api, ApiError } from "../../api";
import { copyToClipboard } from "../../clipboard";
import { formatTime } from "../../format";
import ConfirmDialog from "../ui/ConfirmDialog.vue";
import EmptyState from "../ui/EmptyState.vue";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiPageLoading from "../ui/UiPageLoading.vue";
import UiSelect from "../ui/UiSelect.vue";
import UiSwitch from "../ui/UiSwitch.vue";

const props = defineProps<{
  ruleSets: RuleSetSummary[];
  loading: boolean;
  loaded: boolean;
}>();

const emit = defineEmits<{
  refresh: [];
  changed: [];
  notify: [msg: string, tone?: "ok" | "err"];
}>();

const searchQuery = ref("");
const behaviorFilter = ref<"all" | RuleSetBehavior>("all");
const visibilityFilter = ref<"all" | "public" | "private">("all");
const copiedKey = ref("");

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

function fullPublicUrl(raw: string): string {
  if (!raw) return "";
  if (/^https?:\/\//i.test(raw)) return raw;
  return `${window.location.origin}${raw}`;
}

async function copyUrl(key: string, url: string) {
  try {
    await copyToClipboard(fullPublicUrl(url));
  } catch {
    emit("notify", t("common.copyFailed"), "err");
    return;
  }
  copiedKey.value = key;
  emit("notify", t("common.copied"), "ok");
  setTimeout(() => {
    if (copiedKey.value === key) copiedKey.value = "";
  }, 1800);
}

// Editor dialog state
const editorOpen = ref(false);
const editingId = ref("");
const saving = ref(false);
const loadingDetail = ref(false);
const validating = ref(false);
const validation = ref<RuleSetValidation | null>(null);
const formError = ref("");

const form = reactive({
  id: "",
  name: "",
  description: "",
  behavior: "classical" as RuleSetBehavior,
  content: "",
  publicEnabled: true,
});

const contentPlaceholder = computed(() => {
  if (form.behavior === "domain") return "+.aki-game.com\n+.kurogame.com\nexact.example.com";
  if (form.behavior === "ipcidr") return "192.0.2.0/24\n2001:db8::/32";
  return "DOMAIN-SUFFIX,aki-game.com\nDOMAIN,api.example.com\nIP-CIDR,192.0.2.0/24,no-resolve";
});

function openCreate() {
  editingId.value = "";
  form.id = "";
  form.name = "";
  form.description = "";
  form.behavior = "classical";
  form.content = "";
  form.publicEnabled = true;
  validation.value = null;
  formError.value = "";
  editorOpen.value = true;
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
  } catch (err) {
    formError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    validating.value = false;
  }
}

async function saveRuleSet() {
  if (saving.value) return;
  formError.value = "";
  if (!form.name.trim()) {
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
          :disabled="loading"
          :title="t('admin.refresh')"
          :aria-label="t('admin.refresh')"
          @click="emit('refresh')"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="openCreate">
          <Plus class="h-3.5 w-3.5" />
          {{ t("rules.newRuleSet") }}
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
          <UiButton type="button" variant="primary" size="sm" @click="openCreate">
            <Plus class="h-3.5 w-3.5" />
            {{ t("rules.newRuleSet") }}
          </UiButton>
        </template>
      </EmptyState>
      <EmptyState
        v-else-if="!filtered.length"
        :icon="Search"
        :title="t('rules.noRuleSetsMatchFilter')"
        :description="t('rules.emptyHint')"
      />
      <ul v-else class="sg-rs-list" role="list">
        <li v-for="item in filtered" :key="item.id" class="sg-rs-row">
          <div class="min-w-0 flex-1 space-y-1.5">
            <div class="flex flex-wrap items-center gap-2">
              <button type="button" class="sg-rs-name" @click="openEdit(item)">
                {{ item.name }}
              </button>
              <span class="st-pill st-pill--compact mono">{{ item.id }}</span>
              <span class="st-pill st-pill--accent st-pill--compact">{{ behaviorLabel(item.behavior) }}</span>
              <span class="st-pill st-pill--compact" :class="item.publicEnabled ? 'st-pill--ok' : ''">
                <Globe v-if="item.publicEnabled" class="h-3 w-3" aria-hidden="true" />
                <Lock v-else class="h-3 w-3" aria-hidden="true" />
                {{ item.publicEnabled ? t("rules.publicRuleSet") : t("rules.privateRuleSet") }}
              </span>
            </div>
            <p v-if="item.description.trim()" class="text-xs text-ink-2">{{ item.description }}</p>
            <div class="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-ink-3">
              <span>{{ t("rules.ruleSetEntriesCount", { count: item.ruleCount }) }}</span>
              <span>{{ t("rules.ruleSetRefCount", { count: item.referencedBy.length }) }}</span>
              <span>{{ t("rules.updatedTime", { time: formatTime(item.updatedAt) }) }}</span>
            </div>
            <div v-if="item.publicEnabled" class="sg-rs-urls">
              <button
                type="button"
                class="sg-rs-url-btn mono"
                :title="fullPublicUrl(item.publicListUrl)"
                @click="copyUrl(`${item.id}:list`, item.publicListUrl)"
              >
                <Check v-if="copiedKey === `${item.id}:list`" class="h-3 w-3 shrink-0" />
                <Copy v-else class="h-3 w-3 shrink-0" />
                <span>.list</span>
              </button>
              <button
                type="button"
                class="sg-rs-url-btn mono"
                :title="fullPublicUrl(item.publicYamlUrl)"
                @click="copyUrl(`${item.id}:yaml`, item.publicYamlUrl)"
              >
                <Check v-if="copiedKey === `${item.id}:yaml`" class="h-3 w-3 shrink-0" />
                <Copy v-else class="h-3 w-3 shrink-0" />
                <span>.yaml</span>
              </button>
            </div>
          </div>
          <div class="sg-rs-actions">
            <UiButton type="button" variant="quiet" size="sm" @click="openEdit(item)">
              <Pencil class="h-3.5 w-3.5" />
              {{ t("admin.edit") }}
            </UiButton>
            <UiButton
              type="button"
              variant="danger-quiet"
              size="sm"
              :title="t('admin.delete')"
              :aria-label="t('admin.delete')"
              @click="requestDelete(item)"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </UiButton>
          </div>
        </li>
      </ul>
    </div>

    <UiDialog
      :open="editorOpen"
      size="lg"
      :title="editingId ? t('rules.editRuleSet') : t('rules.newRuleSet')"
      :description="t('rules.ruleSetDialogDesc')"
      @update:open="(val) => { if (!val && !saving) editorOpen = false; }"
    >
      <UiPageLoading v-if="loadingDetail" :label="t('rules.loadingRuleSets')" />
      <div v-else class="space-y-3">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label st-label--required">{{ t("remoteConfig.name") }}</label>
            <el-input v-model="form.name" maxlength="120" :placeholder="t('rules.ruleSetNamePlaceholder')" />
          </div>
          <div>
            <label class="st-label">{{ t("rules.ruleSetId") }}</label>
            <el-input
              v-model="form.id"
              class="mono"
              :disabled="Boolean(editingId)"
              maxlength="64"
              :placeholder="t('rules.ruleSetIdPlaceholder')"
            />
          </div>
        </div>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label">{{ t("rules.ruleSetBehavior") }}</label>
            <UiSelect v-model="form.behavior" :options="editBehaviorOptions" :aria-label="t('rules.ruleSetBehavior')" />
          </div>
          <div class="sg-rs-switch-box">
            <div class="min-w-0">
              <p class="text-xs font-medium text-ink">{{ t("rules.exposePublicRuleSet") }}</p>
              <p class="text-[11px] text-ink-3">{{ t("rules.exposePublicRuleSetHint") }}</p>
            </div>
            <UiSwitch v-model="form.publicEnabled" :label="t('rules.exposePublicRuleSet')" />
          </div>
        </div>
        <div>
          <label class="st-label">{{ t("settings.description") }}</label>
          <el-input v-model="form.description" maxlength="240" :placeholder="t('rules.ruleSetDescriptionPlaceholder')" />
        </div>
        <div>
          <div class="flex flex-wrap items-center justify-between gap-2 mb-1">
            <label class="st-label mb-0">{{ t("rules.ruleSetContent") }}</label>
            <div class="flex items-center gap-1.5">
              <UiButton type="button" variant="quiet" size="sm" @click="dedupeContent">
                {{ t("rules.dedupeLines") }}
              </UiButton>
              <UiButton type="button" variant="quiet" size="sm" :loading="validating" @click="runValidate">
                {{ t("rules.validateContent") }}
              </UiButton>
            </div>
          </div>
          <el-input
            v-model="form.content"
            type="textarea"
            :rows="10"
            class="mono sg-rs-textarea"
            :placeholder="contentPlaceholder"
            spellcheck="false"
          />
          <p class="st-hint mt-1">{{ t("rules.ruleSetContentHint") }}</p>
        </div>
        <div v-if="validation" class="sg-rs-validation" :class="validation.ok ? 'is-ok' : 'is-err'">
          <p class="text-xs font-medium">
            {{ validation.ok ? t("rules.ruleSetValidSummary", { count: validation.count }) : t("rules.ruleSetInvalidSummary", { count: validation.issues.length }) }}
          </p>
          <ul v-if="validation.issues.length" class="mt-1.5 space-y-1 text-xs mono">
            <li v-for="(iss, idx) in validation.issues.slice(0, 8)" :key="idx">
              L{{ iss.line }}: {{ iss.message }} ({{ iss.sample }})
            </li>
          </ul>
        </div>
        <p v-if="formError" class="text-xs text-danger">{{ formError }}</p>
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

.sg-rs-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.sg-rs-row {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}

.sg-rs-name {
  border: 0;
  padding: 0;
  background: transparent;
  font-size: 14px;
  font-weight: 600;
  color: var(--st-ink);
  cursor: pointer;
  text-align: left;
}

.sg-rs-name:hover {
  color: var(--st-brand-text);
}

.sg-rs-urls {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.sg-rs-url-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 26px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 6px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  cursor: pointer;
}

.sg-rs-url-btn:hover {
  border-color: var(--st-brand);
  color: var(--st-brand-text);
}

.sg-rs-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.sg-rs-switch-box {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.sg-rs-validation {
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

@media (max-width: 639px) {
  .sg-rs-card {
    padding: 12px;
  }

  .sg-rs-select {
    flex: 1 1 120px;
    width: auto;
  }

  .sg-rs-actions {
    width: 100%;
    justify-content: flex-end;
  }
}
</style>
