<script setup lang="ts">
import { t } from "@shared/i18n";
import LocalRuleSetPicker from "./LocalRuleSetPicker.vue";
import RuleEntryRow from "./RuleEntryRow.vue";
import { vRuleReveal } from "./ruleMotion";
import type { RuleEntrySpec, RuleGroupSpec, RuleIssue, RuleSetSummary } from "@shared/types";
import {
  Check,
  ChevronDown,
  ClipboardPaste,
  GripVertical,
  Layers,
  LayoutTemplate,
  Link2,
  ListPlus,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  Trash2,
  X,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, reactive, ref, watch } from "vue";
import { POPUP_OFFSET } from "../../popupOffset";
import { isFinalEntry } from "../../ruleGroups";
import { copyToClipboard } from "../../clipboard";
import { useCopyFeedback } from "../../composables/useCopyFeedback";
import {
  type RuleKindFilter,
  createEmptyEntry,
  matchesRuleGroup,
  matchesRuleKind,
  parseBulkRuleText,
  remoteRuleSetName,
  suggestTemplateTarget,
} from "./ruleStudio";
import {
  useRuleTemplates,
  type EditableTemplatePack,
  type TemplateTargetHint,
} from "./useRuleTemplates";
import { moveItemForPreview, useSortableDrag } from "../../composables/useSortableDrag";
import type { GroupFilterKey } from "./RuleGroupSidebar.vue";
import UiButton from "../ui/UiButton.vue";
import UiConfirmPopover from "../ui/UiConfirmPopover.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiScrollArea from "../ui/UiScrollArea.vue";
import UiSelect from "../ui/UiSelect.vue";

const props = withDefaults(
  defineProps<{
    entries: RuleEntrySpec[];
    groups: RuleGroupSpec[];
    localSets: ReadonlyMap<string, RuleSetSummary>;
    kindFilter: RuleKindFilter;
    selectedFilter: GroupFilterKey;
    targetOptions: Array<{ label: string; value: string }>;
    issues: RuleIssue[];
    highlightedEntryId?: string;
    focusEntryId?: string;
    disabled?: boolean;
  }>(),
  {
    highlightedEntryId: "",
    focusEntryId: "",
    disabled: false,
  },
);

const emit = defineEmits<{
  clearGroup: [];
  addEntry: [entry: RuleEntrySpec];
  copyError: [];
  removeEntry: [index: number];
  moveEntry: [fromIndex: number, toIndex: number];
  updateEntry: [index: number, patch: Partial<RuleEntrySpec>];
  bulkInsert: [entries: RuleEntrySpec[]];
  batchTarget: [ids: string[], target: string];
  batchEnable: [ids: string[], enabled: boolean];
  batchDelete: [ids: string[]];
  focusConsumed: [];
  validate: [];
}>();

const searchQuery = ref("");
const setPickerOpen = ref(false);
const replacingEntry = ref<RuleEntrySpec | null>(null);
const { isCopied, markCopied } = useCopyFeedback();
const selectedIds = ref<string[]>([]);
const batchTargetValue = ref("");
const isFinalView = computed(() => props.selectedFilter === "__final__");
const hasFinalEntry = computed(() => props.entries.some((entry) => isFinalEntry(entry)));

const bulkOpen = ref(false);
const bulkText = ref("");
const bulkDefaultTarget = ref("DIRECT");

const entryRowRefs = new Map<string, HTMLElement>();

function setEntryRef(id: string, el: unknown) {
  if (el instanceof HTMLElement) entryRowRefs.set(id, el);
  else entryRowRefs.delete(id);
}

function revealEntry(el: HTMLElement | null) {
  if (!el) return;
  const panel = entryScrollRef.value?.element?.getBoundingClientRect();
  const viewport = el.closest(".st-main")?.getBoundingClientRect();
  const row = el.getBoundingClientRect();
  const top = Math.max(panel?.top ?? 0, viewport?.top ?? 0, 0);
  const bottom = Math.min(panel?.bottom ?? innerHeight, viewport?.bottom ?? innerHeight, innerHeight);
  if (row.top >= top && row.bottom <= bottom) return;
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  el.scrollIntoView({ behavior: reduced ? "instant" : "smooth", block: "center" });
}

watch(
  () => props.highlightedEntryId,
  async (id) => {
    if (!id) return;
    if (!filteredEntries.value.some(({ entry }) => entry.id === id)) searchQuery.value = "";
    await nextTick();
    requestAnimationFrame(() => {
      revealEntry(entryRowRefs.get(id) ?? null);
    });
  },
);

function prefersFinePointer(): boolean {
  return (
    typeof window !== "undefined" &&
    Boolean(window.matchMedia?.("(hover: hover) and (pointer: fine)").matches)
  );
}

watch(
  () => props.focusEntryId,
  async (id) => {
    if (!id) return;
    await nextTick();
    const container = entryScrollRef.value?.element ?? null;
    if (container && container.scrollTop > 0) container.scrollTop = 0;
    const input = entryRowRefs.get(id)?.querySelector<HTMLInputElement>(".sg-rule-input");
    if (input && prefersFinePointer()) {
      input.focus({ preventScroll: true });
    }
    emit("focusConsumed");
  },
);

const selectedIdSet = computed(() => new Set(selectedIds.value));

// ---------------------------------------------------------------------------
// Single shared target group picker popover (eliminates N * M el-option mounts)
// ---------------------------------------------------------------------------

interface TargetPickerState {
  index: number;
  currentValue: string;
}

const targetPickerOpen = ref(false);
const targetAnchorEl = ref<HTMLElement | null>(null);
const targetMenu = ref<HTMLElement | null>(null);
const targetPicker = ref<TargetPickerState | null>(null);

function closeTargetPicker() {
  if (targetMenu.value?.contains(document.activeElement)) targetAnchorEl.value?.focus({ preventScroll: true });
  targetPickerOpen.value = false;
  targetPicker.value = null;
}

function openTargetPicker(index: number, currentValue: string, event: MouseEvent) {
  if (props.disabled) return;
  const trigger = event.currentTarget as HTMLElement | null;
  if (targetPickerOpen.value && targetPicker.value?.index === index) {
    closeTargetPicker();
    return;
  }
  targetAnchorEl.value = trigger;
  targetPicker.value = { index, currentValue };
  targetPickerOpen.value = true;
}

function focusTarget(option?: HTMLButtonElement | null) {
  const menu = targetMenu.value;
  if (!menu || !targetPickerOpen.value) return;
  const button = option ?? menu.querySelector<HTMLButtonElement>(".is-selected") ?? menu.querySelector("button");
  if (!button) return;
  button.focus({ preventScroll: true });
  if (button.offsetTop < menu.scrollTop) menu.scrollTop = button.offsetTop;
  const bottom = button.offsetTop + button.offsetHeight;
  if (bottom > menu.scrollTop + menu.clientHeight) menu.scrollTop = bottom - menu.clientHeight;
}

function pickTargetOption(value: string) {
  const ctx = targetPicker.value;
  if (!ctx) return;
  emit("updateEntry", ctx.index, { target: value });
  closeTargetPicker();
}

function onWindowPointerDownForPicker(event: PointerEvent) {
  if (!targetPickerOpen.value) return;
  const target = event.target as HTMLElement | null;
  if (!target) return;
  if (targetAnchorEl.value?.contains(target)) return;
  if (target.closest(".sg-target-popper")) return;
  closeTargetPicker();
}

function onWindowKeydownForPicker(event: KeyboardEvent) {
  if (!targetPickerOpen.value) return;
  if (event.key === "Tab") {
    closeTargetPicker();
    return;
  }
  if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    closeTargetPicker();
    return;
  }
  const menu = targetMenu.value;
  if (!menu || !["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
  event.preventDefault();
  const options = Array.from(menu.querySelectorAll("button"));
  const current = options.findIndex((button) => button === document.activeElement);
  let index = current + (event.key === "ArrowUp" ? -1 : 1);
  if (event.key === "Home") index = 0;
  if (event.key === "End") index = options.length - 1;
  focusTarget(options[(index + options.length) % options.length]);
}

watch(targetPickerOpen, (open) => {
  if (open) {
    window.addEventListener("pointerdown", onWindowPointerDownForPicker, true);
    window.addEventListener("keydown", onWindowKeydownForPicker, true);
  } else {
    window.removeEventListener("pointerdown", onWindowPointerDownForPicker, true);
    window.removeEventListener("keydown", onWindowKeydownForPicker, true);
  }
});

watch([() => props.kindFilter, () => props.selectedFilter, searchQuery], () => {
  entryScrollRef.value?.scrollToTop();
  selectedIds.value = [];
  batchTargetValue.value = "";
  if (targetPickerOpen.value) closeTargetPicker();
});

onBeforeUnmount(() => {
  window.removeEventListener("pointerdown", onWindowPointerDownForPicker, true);
  window.removeEventListener("keydown", onWindowKeydownForPicker, true);
});

const issuesByEntryId = computed(() => {
  const map = new Map<string, RuleIssue>();
  for (const issue of props.issues) {
    if (issue.entryId && (!map.has(issue.entryId) || issue.severity === "error")) {
      map.set(issue.entryId, issue);
    }
  }
  return map;
});

interface VisibleRule {
  entry: RuleEntrySpec;
  index: number;
  file: string;
  local?: RuleSetSummary;
}

const filteredEntries = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  const out: VisibleRule[] = [];
  for (let index = 0; index < props.entries.length; index += 1) {
    const entry = props.entries[index]!;
    if (!matchesRuleGroup(entry, props.selectedFilter) || !matchesRuleKind(entry, props.kindFilter)) continue;
    const local = entry.kind === "ruleset" ? props.localSets.get(entry.value.trim().toLowerCase()) : undefined;
    const file = entry.kind === "url" ? remoteRuleSetName(entry.value) : "";
    if (q && ![entry.value, entry.target, local?.name, local?.iniUrl, file]
      .some((text) => text?.toLowerCase().includes(q))) continue;
    out.push({ entry, index, local, file });
  }
  return out;
});

watch(filteredEntries, (visible) => {
  if (!selectedIds.value.length) return;
  const ids = new Set(visible.map(({ entry }) => entry.id));
  selectedIds.value = selectedIds.value.filter((id) => ids.has(id));
});

const allVisibleSelected = computed(() => {
  const list = filteredEntries.value;
  if (!list.length) return false;
  const set = selectedIdSet.value;
  return list.every(({ entry }) => set.has(entry.id));
});

function toggleSelectAll() {
  selectedIds.value = allVisibleSelected.value ? [] : filteredEntries.value.map(({ entry }) => entry.id);
}

function toggleSelectOne(id: string) {
  const idx = selectedIds.value.indexOf(id);
  if (idx >= 0) selectedIds.value.splice(idx, 1);
  else selectedIds.value.push(id);
}

function applyBatchTarget() {
  if (!batchTargetValue.value || !selectedIds.value.length) return;
  emit("batchTarget", [...selectedIds.value], batchTargetValue.value);
}

function applyBatchEnable(enabled: boolean) {
  if (!selectedIds.value.length) return;
  emit("batchEnable", [...selectedIds.value], enabled);
}

function applyBatchDelete() {
  if (!selectedIds.value.length) return;
  emit("batchDelete", [...selectedIds.value]);
  selectedIds.value = [];
}

function defaultAddTarget(): string {
  if (props.selectedFilter !== "__all__" && !isFinalView.value) {
    return props.selectedFilter;
  }
  return props.groups[0]?.name.trim() || "DIRECT";
}

// ---------------------------------------------------------------------------
// Drag reorder (unified Pointer Events: works in ALL tabs & filters)
// ---------------------------------------------------------------------------

const entryScrollRef = ref<InstanceType<typeof UiScrollArea> | null>(null);
const entryDrag = useSortableDrag({
  getContainer: () => entryScrollRef.value?.element ?? null,
  getItemElement: (visIdx) => {
    const item = filteredEntries.value[visIdx];
    return item ? entryRowRefs.get(item.entry.id) ?? null : null;
  },
  getItemCount: () => filteredEntries.value.length,
  onCommit: (fromVis, toVis) => {
    const fromItem = filteredEntries.value[fromVis];
    const toItem = filteredEntries.value[toVis];
    if (!fromItem || !toItem || fromItem.index === toItem.index) return;
    emit("moveEntry", fromItem.index, toItem.index);
  },
  edgePx: 76,
  maxSpeedPx: 22,
});

const displayedEntries = computed(() => {
  const indexed = filteredEntries.value.map((item, visIdx) => ({ ...item, visIdx }));
  return moveItemForPreview(indexed, entryDrag.dragFrom.value, entryDrag.dragTo.value);
});

function openSetPicker(entry: RuleEntrySpec | null = null) {
  if (props.disabled) return;
  replacingEntry.value = entry;
  setPickerOpen.value = true;
}

function selectLocalSet(id: string) {
  if (props.disabled || !props.localSets.has(id)) return;
  const previous = replacingEntry.value;
  if (previous) {
    const index = props.entries.findIndex((item) => item.id === previous.id);
    if (index < 0 || previous.value === id) return;
    searchQuery.value = "";
    emit("updateEntry", index, { value: id });
    return;
  }
  searchQuery.value = "";
  emit("addEntry", { ...createEmptyEntry("ruleset", defaultAddTarget()), value: id });
}

function handleAddStatic(kind: "inline" | "url" | "ruleset" | "final") {
  if (kind === "ruleset") {
    openSetPicker();
    return;
  }
  searchQuery.value = "";
  const entry = createEmptyEntry(kind === "final" ? "inline" : kind, defaultAddTarget());
  if (kind === "final") entry.value = "FINAL";
  emit("addEntry", entry);
}

async function copySetLink(entryId: string, url: string) {
  try {
    await copyToClipboard(url);
    markCopied(entryId + ":" + url);
  } catch {
    emit("copyError");
  }
}

// ---------------------------------------------------------------------------
// Bulk paste dialog
// ---------------------------------------------------------------------------

const bulkPreview = computed(() => {
  if (!bulkOpen.value || !bulkText.value.trim()) {
    return { entries: [], skipped: 0 };
  }
  return parseBulkRuleText(bulkText.value, bulkDefaultTarget.value, props.entries);
});

function openBulkDialog() {
  bulkDefaultTarget.value = defaultAddTarget();
  bulkText.value = "";
  bulkOpen.value = true;
}

function confirmBulkInsert() {
  if (!bulkPreview.value.entries.length) return;
  emit("bulkInsert", bulkPreview.value.entries);
  bulkOpen.value = false;
  bulkText.value = "";
}

// ---------------------------------------------------------------------------
// Template packs CRUD + deleted preset recovery
// ---------------------------------------------------------------------------

const {
  packs: templatePacks,
  deletedPresets,
  createPack,
  updatePack,
  deletePack,
  restorePreset,
  restoreAllPresets,
} = useRuleTemplates();

const templateOpen = ref(false);
const showRecoverPanel = ref(false);
const templateTargetMap = ref<Record<string, string>>({});

const templateEditorOpen = ref(false);
const editingPackId = ref<string | null>(null);
const templateFormError = ref("");
const templateForm = reactive({
  label: "",
  description: "",
  defaultTargetHint: "proxy" as TemplateTargetHint,
  rulesText: "",
});

const targetHintOptions = computed(() => [
  { value: "proxy", label: t("ruleEditor.proxyGroup") },
  { value: "direct", label: t("ruleEditor.directDirect") },
  { value: "reject", label: t("ruleEditor.rejectReject") },
]);

function syncTemplateTargets() {
  const next: Record<string, string> = { ...templateTargetMap.value };
  for (const pack of templatePacks.value) {
    if (!next[pack.id]) {
      next[pack.id] = suggestTemplateTarget(pack.defaultTargetHint, props.groups);
    }
  }
  templateTargetMap.value = next;
}

function openTemplateDialog() {
  syncTemplateTargets();
  showRecoverPanel.value = false;
  templateOpen.value = true;
}

function insertPack(pack: EditableTemplatePack) {
  const target =
    templateTargetMap.value[pack.id] ||
    suggestTemplateTarget(pack.defaultTargetHint, props.groups);
  const parsed = parseBulkRuleText(pack.rules.join("\n"), target, props.entries);
  if (parsed.entries.length) emit("bulkInsert", parsed.entries);
  templateOpen.value = false;
}

function openCreateTemplate() {
  editingPackId.value = null;
  templateFormError.value = "";
  templateForm.label = "";
  templateForm.description = "";
  templateForm.defaultTargetHint = "proxy";
  templateForm.rulesText = "";
  templateEditorOpen.value = true;
}

function openEditTemplate(pack: EditableTemplatePack) {
  editingPackId.value = pack.id;
  templateFormError.value = "";
  templateForm.label = pack.label;
  templateForm.description = pack.description;
  templateForm.defaultTargetHint = pack.defaultTargetHint;
  templateForm.rulesText = pack.rules.join("\n");
  templateEditorOpen.value = true;
}

function saveTemplatePack() {
  const label = templateForm.label.trim();
  const rules = templateForm.rulesText
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  if (!label) {
    templateFormError.value = t("ruleEditor.enterTemplateName");
    return;
  }
  if (!rules.length) {
    templateFormError.value = t("ruleEditor.enterLeastOneRule");
    return;
  }
  const payload = {
    label,
    description: templateForm.description.trim(),
    defaultTargetHint: templateForm.defaultTargetHint,
    rules,
  };
  if (editingPackId.value) {
    updatePack(editingPackId.value, payload);
  } else {
    createPack(payload);
  }
  syncTemplateTargets();
  templateEditorOpen.value = false;
}

function handleDeletePack(pack: EditableTemplatePack) {
  deletePack(pack.id);
}

function handleRestorePreset(id: string) {
  restorePreset(id);
  syncTemplateTargets();
}

function handleRestoreAllPresets() {
  restoreAllPresets();
  syncTemplateTargets();
  showRecoverPanel.value = false;
}
</script>

<template>
  <section class="sg-entry-panel">
    <div class="sg-entry-toolbar">
      <div class="sg-entry-search">
        <el-input
          v-model="searchQuery"
          size="small"
          clearable
          :aria-label="t('ruleEditor.searchRuleContentTarget')"
          :placeholder="t('ruleEditor.search')"
        >
          <template #prefix>
            <Search class="h-3.5 w-3.5" />
          </template>
        </el-input>
      </div>

      <div v-if="!disabled && (!isFinalView || !hasFinalEntry)" class="sg-entry-actions">
        <UiButton v-if="isFinalView" variant="primary" size="sm" @click="handleAddStatic('final')">
          <Plus class="h-3.5 w-3.5" />{{ t("ruleEditor.addFallbackRule") }}
        </UiButton>
        <template v-else>
          <UiButton
            v-if="kindFilter !== 'ruleset'"
            class="sg-action-template"
            size="sm"
            :title="t('ruleEditor.ruleTemplates')"
            :aria-label="t('ruleEditor.ruleTemplates')"
            @click="openTemplateDialog"
          >
            <LayoutTemplate class="h-3.5 w-3.5" />
            <span class="sg-action-label">{{ t("ruleEditor.templates") }}</span>
          </UiButton>
          <UiButton
            class="sg-action-paste"
            size="sm"
            :title="t('ruleEditor.bulkPaste')"
            :aria-label="t('ruleEditor.bulkPaste')"
            @click="openBulkDialog"
          >
            <ClipboardPaste class="h-3.5 w-3.5" />
            <span class="sg-action-label">{{ t("ruleEditor.bulkPaste") }}</span>
          </UiButton>
          <UiButton
            v-if="kindFilter === 'inline'"
            variant="primary"
            size="sm"
            :aria-label="t('ruleEditor.addInlineRule')"
            @click="handleAddStatic('inline')"
          >
            <Plus class="h-3.5 w-3.5" />{{ t("admin.add") }}
          </UiButton>
          <el-dropdown
            v-else
            trigger="click"
            placement="bottom-end"
            popper-class="sg-rule-menu-popper"
            :popper-options="{ modifiers: [{ name: 'offset', options: { offset: [0, POPUP_OFFSET] } }] }"
            @command="handleAddStatic"
          >
            <UiButton size="sm" variant="primary" :aria-label="t('admin.addRule')">
              <Plus class="h-3.5 w-3.5" />{{ t("admin.add") }}<ChevronDown class="sg-add-arrow h-3.5 w-3.5" />
            </UiButton>
            <template #dropdown>
              <el-dropdown-menu>
                <el-dropdown-item v-if="kindFilter === 'all'" command="inline">
                  <ListPlus class="h-4 w-4" />{{ t("ruleEditor.addInlineRule") }}
                </el-dropdown-item>
                <el-dropdown-item command="url">
                  <Link2 class="h-4 w-4" />{{ t("ruleEditor.addRuleset") }}
                </el-dropdown-item>
                <el-dropdown-item command="ruleset">
                  <Layers class="h-4 w-4" />{{ t("ruleEditor.addLocalRuleSet") }}
                </el-dropdown-item>
              </el-dropdown-menu>
            </template>
          </el-dropdown>
        </template>
      </div>
    </div>

    <div v-if="selectedFilter !== '__all__' || (!disabled && filteredEntries.length)" class="sg-entry-subbar">
      <label v-if="!disabled && filteredEntries.length" class="sg-select-all">
        <input
          type="checkbox"
          :checked="allVisibleSelected"
          :indeterminate="selectedIds.length > 0 && !allVisibleSelected"
          @change="toggleSelectAll"
        />
        <span>{{ t("admin.selectAll") }} ({{ filteredEntries.length }})</span>
      </label>
      <button
        v-if="selectedFilter !== '__all__'"
        type="button"
        class="sg-active-filter"
        :title="t('ruleEditor.clearGroupFilter')"
        :aria-label="t('ruleEditor.clearGroupFilter')"
        @click="emit('clearGroup')"
      >
        <span class="truncate">{{ isFinalView ? t("admin.fallbackRule") : selectedFilter }}</span>
        <X class="h-3.5 w-3.5 shrink-0" />
      </button>
      <span v-else-if="filteredEntries.length > 1" class="sg-drag-hint">
        <GripVertical class="h-3.5 w-3.5" />{{ t("ruleEditor.dragTopLeftHandleReorder") }}
      </span>
    </div>

    <div v-if="!disabled && selectedIds.length" class="sg-batch-bar">
      <span class="sg-batch-count">
        {{ t("ruleEditor.countSelected", { count: selectedIds.length }) }}
      </span>
      <div class="sg-batch-actions">
        <UiSelect
          v-model="batchTargetValue"
          :options="targetOptions"
          class="sg-batch-select"
          :placeholder="t('admin.destinationGroup')"
          :aria-label="t('ruleEditor.batchChangeTargetGroup')"
        />
        <UiButton type="button" variant="quiet" size="sm" :disabled="!batchTargetValue" @click="applyBatchTarget">
          {{ t("ruleEditor.setTarget") }}
        </UiButton>
        <UiButton type="button" variant="quiet" size="sm" @click="applyBatchEnable(true)">
          {{ t("admin.enable") }}
        </UiButton>
        <UiButton type="button" variant="quiet" size="sm" @click="applyBatchEnable(false)">
          {{ t("admin.disable") }}
        </UiButton>
        <UiConfirmPopover
          :width="256"
          placement="top-end"
          tone="danger"
          :confirm-label="t('ruleEditor.confirmDelete')"
          :text="t('ruleEditor.deleteCountSelectedRules', { count: selectedIds.length })"
          @confirm="applyBatchDelete"
        >
          <template #reference="{ open: confirmOpen }">
            <UiButton
              type="button"
              :variant="confirmOpen ? 'danger' : 'danger-quiet'"
              size="sm"
              :aria-expanded="confirmOpen"
            >
              <Trash2 class="h-3.5 w-3.5" />
              {{ t("admin.delete") }}
            </UiButton>
          </template>
        </UiConfirmPopover>
        <button type="button" class="sg-clear-btn" :aria-label="t('ruleEditor.clearSelection')" @click="selectedIds = []">
          <X class="h-3.5 w-3.5" />
          <span>{{ t("ruleEditor.clearSelection") }}</span>
        </button>
      </div>
    </div>

    <UiScrollArea ref="entryScrollRef" v-rule-reveal="kindFilter + selectedFilter" class="sg-entry-scroll">
      <div v-if="!displayedEntries.length" class="sg-entry-empty">
        <p class="text-sm text-ink-3">
          {{ t("ruleEditor.noRulesMatchCurrentFilter") }}
        </p>
      </div>
      <div v-else class="sg-entries-list">
        <div
          v-for="({ entry, index, visIdx, file, local }, position) in displayedEntries"
          :key="entry.id"
          :ref="(el) => setEntryRef(entry.id, el)"
          class="sg-entry-row"
        >
          <RuleEntryRow
            :class="{
              'is-highlight': highlightedEntryId === entry.id,
              'is-drag-ghost': entryDrag.dragFrom.value === visIdx,
            }"
            :entry="entry"
            :position="position + 1"
            :file="file"
            :local="local"
            :copied="Boolean(local && isCopied(entry.id + ':' + local.iniUrl))"
            :selected="selectedIdSet.has(entry.id)"
            :disabled="disabled"
            :issue="issuesByEntryId.get(entry.id)"
            :target-open="targetPickerOpen && targetPicker?.index === index"
            @drag="entryDrag.startDrag(visIdx, $event)"
            @select="toggleSelectOne(entry.id)"
            @edit-set="openSetPicker(entry)"
            @copy-url="copySetLink(entry.id, $event)"
            @open-target="openTargetPicker(index, entry.target, $event)"
            @update="emit('updateEntry', index, $event)"
            @validate="emit('validate')"
            @remove="emit('removeEntry', index)"
          />
        </div>
      </div>
    </UiScrollArea>

    <LocalRuleSetPicker
      v-model:open="setPickerOpen"
      :sets="localSets"
      :current-id="replacingEntry?.value.trim().toLowerCase()"
      @pick="selectLocalSet"
    />

    <!-- Single shared target-group popover (fast virtual-ref anchored to clicked trigger) -->
    <el-popover
      :visible="targetPickerOpen"
      :virtual-ref="targetAnchorEl ?? undefined"
      virtual-triggering
      placement="bottom-start"
      :offset="POPUP_OFFSET"
      :show-arrow="false"
      :width="228"
      popper-class="sg-target-popper"
      @show="focusTarget()"
    >
      <div ref="targetMenu" class="sg-target-menu" role="listbox" :aria-label="t('admin.destinationGroup')">
        <button
          v-for="opt in targetOptions"
          :key="opt.value"
          type="button"
          role="option"
          tabindex="-1"
          class="sg-target-opt"
          :class="{ 'is-selected': targetPicker?.currentValue === opt.value }"
          :aria-selected="targetPicker?.currentValue === opt.value"
          @click="pickTargetOption(opt.value)"
        >
          <span class="truncate">{{ opt.label }}</span>
          <Check v-if="targetPicker?.currentValue === opt.value" class="h-3.5 w-3.5 shrink-0" />
        </button>
      </div>
    </el-popover>

    <!-- Bulk paste dialog -->
    <UiDialog
      :open="bulkOpen"
      size="lg"
      :title="t('ruleEditor.bulkPasteRules')"
      :description="t('ruleEditor.onePerLineSupportsClashRules')"
      @update:open="(val) => !val && (bulkOpen = false)"
    >
      <div class="space-y-3">
        <div class="flex flex-wrap items-center gap-3">
          <label class="st-label mb-0">{{ t("ruleEditor.defaultTargetGroup") }}</label>
          <UiSelect
            v-model="bulkDefaultTarget"
            :options="targetOptions"
            class="w-48"
            :aria-label="t('ruleEditor.defaultTargetGroup')"
          />
        </div>
        <el-input
          v-model="bulkText"
          type="textarea"
          :rows="8"
          class="mono"
          :aria-label="t('ruleEditor.pasteRuleLines')"
          placeholder="example.com&#10;DOMAIN-SUFFIX,openai.com,PROXY&#10;https://example.com/rules.list&#10;192.168.0.0/16"
        />
        <p class="st-hint">
          {{
            t("ruleEditor.countNewRulesDetectedSkippedDuplicates", {
              count: bulkPreview.entries.length,
              skipped: bulkPreview.skipped,
            })
          }}
        </p>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="bulkOpen = false">
          {{ t("common.cancel") }}
        </UiButton>
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          :disabled="!bulkPreview.entries.length"
          @click="confirmBulkInsert"
        >
          {{ t("ruleEditor.insertCountRules", { count: bulkPreview.entries.length }) }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Template packs manager dialog (CRUD + preset recovery) -->
    <UiDialog
      :open="templateOpen"
      size="lg"
      :title="t('ruleEditor.ruleTemplates')"
      :description="t('ruleEditor.insertPresetPacksManageCustomTemplates')"
      @update:open="(val) => !val && (templateOpen = false)"
    >
      <div class="space-y-3">
        <div class="sg-tpl-bar">
          <UiButton type="button" variant="primary" size="sm" @click="openCreateTemplate">
            <Plus class="h-3.5 w-3.5" />
            <span>{{ t("ruleEditor.newTemplate") }}</span>
          </UiButton>
          <UiButton
            v-if="deletedPresets.length"
            type="button"
            variant="quiet"
            size="sm"
            @click="showRecoverPanel = !showRecoverPanel"
          >
            <RotateCcw class="h-3.5 w-3.5" />
            <span>{{ t("ruleEditor.restoreDeletedCount", { count: deletedPresets.length }) }}</span>
          </UiButton>
        </div>

        <div v-if="showRecoverPanel && deletedPresets.length" class="sg-recover-box">
          <div class="flex flex-wrap items-center justify-between gap-2 mb-2">
            <span class="text-xs font-semibold text-ink">{{ t("ruleEditor.deletedPresetTemplates") }}</span>
            <UiButton type="button" variant="quiet" size="sm" @click="handleRestoreAllPresets">
              <RotateCcw class="h-3 w-3" />
              {{ t("ruleEditor.restoreAll") }}
            </UiButton>
          </div>
          <div class="space-y-1.5">
            <div v-for="dp in deletedPresets" :key="dp.id" class="sg-recover-row">
              <div class="min-w-0 flex-1">
                <p class="text-xs font-medium text-ink truncate">{{ dp.label }}</p>
                <p class="text-[11px] text-ink-3 truncate">{{ dp.description }}</p>
              </div>
              <UiButton type="button" variant="quiet" size="sm" @click="handleRestorePreset(dp.id)">
                <RotateCcw class="h-3 w-3" />
                <span>{{ t("admin.restore") }}</span>
              </UiButton>
            </div>
          </div>
        </div>

        <div v-if="!templatePacks.length" class="sg-entry-empty">
          <p class="text-sm text-ink-3">{{ t("ruleEditor.noTemplatesAvailableCreateOneRestore") }}</p>
        </div>

        <div v-else class="space-y-2.5">
          <article v-for="pack in templatePacks" :key="pack.id" class="sg-pack-card">
            <div class="sg-pack-main">
              <div class="flex flex-wrap items-center gap-2">
                <strong class="text-sm text-ink">{{ pack.label }}</strong>
                <span class="sg-badge" :class="pack.isPreset ? 'sg-badge--inline' : 'sg-badge--custom'">
                  {{ pack.isPreset ? t("common.preset") : t("admin.custom") }}
                </span>
                <span class="sg-badge sg-badge--muted">
                  {{ t("common.countRules", { count: pack.rules.length }) }}
                </span>
              </div>
              <p v-if="pack.description" class="mt-1 text-xs text-ink-3">{{ pack.description }}</p>
            </div>

            <div class="sg-pack-foot">
              <div class="sg-pack-insert">
                <UiSelect
                  :model-value="templateTargetMap[pack.id] ?? 'DIRECT'"
                  :options="targetOptions"
                  class="sg-pack-select"
                  :aria-label="t('admin.destinationGroup')"
                  @update:model-value="(val: string) => (templateTargetMap[pack.id] = val)"
                />
                <UiButton type="button" variant="primary" size="sm" @click="insertPack(pack)">
                  {{ t("ruleEditor.insert") }}
                </UiButton>
              </div>
              <div class="sg-pack-ops">
                <button type="button" class="sg-pack-action" @click="openEditTemplate(pack)">
                  <Pencil class="h-3 w-3" />
                  <span>{{ t("admin.edit") }}</span>
                </button>
                <button
                  v-if="pack.isPreset"
                  type="button"
                  class="sg-pack-action"
                  :disabled="!pack.isModified"
                  :title="pack.isModified ? t('admin.resetPreset') : t('ruleEditor.alreadyDefaultPreset')"
                  @click="handleRestorePreset(pack.id)"
                >
                  <RotateCcw class="h-3 w-3" />
                  <span>{{ t("admin.resetPreset") }}</span>
                </button>
                <button
                  type="button"
                  class="sg-pack-action sg-pack-action--danger"
                  @click="handleDeletePack(pack)"
                >
                  <Trash2 class="h-3 w-3" />
                  <span>{{ t("admin.delete") }}</span>
                </button>
              </div>
            </div>
          </article>
        </div>
      </div>

      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="templateOpen = false">
          {{ t("common.close") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Create / edit template dialog -->
    <UiDialog
      :open="templateEditorOpen"
      size="md"
      :title="editingPackId ? t('ruleEditor.editRuleTemplate') : t('ruleEditor.newRuleTemplate')"
      :description="t('ruleEditor.oneRulePerLineSaveInsert')"
      @update:open="(val) => !val && (templateEditorOpen = false)"
    >
      <div class="space-y-3">
        <p v-if="templateFormError" class="st-field-error" role="alert">{{ templateFormError }}</p>
        <div>
          <label class="st-label st-label--required">{{ t("ruleEditor.templateName") }}</label>
          <el-input v-model="templateForm.label" :aria-label="t('ruleEditor.templateName')" maxlength="40" />
        </div>
        <div>
          <label class="st-label">{{ t("ruleEditor.description") }}</label>
          <el-input v-model="templateForm.description" :aria-label="t('ruleEditor.description')" maxlength="120" />
        </div>
        <div>
          <label class="st-label">{{ t("ruleEditor.defaultTargetType") }}</label>
          <UiSelect
            v-model="templateForm.defaultTargetHint"
            :options="targetHintOptions"
            :aria-label="t('ruleEditor.defaultTargetType')"
          />
        </div>
        <div>
          <label class="st-label st-label--required">{{ t("ruleEditor.ruleList") }}</label>
          <el-input
            v-model="templateForm.rulesText"
            type="textarea"
            :rows="7"
            class="mono"
            :aria-label="t('ruleEditor.ruleList')"
            placeholder="DOMAIN-SUFFIX,example.com&#10;IP-CIDR,10.0.0.0/8,no-resolve"
          />
        </div>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="templateEditorOpen = false">
          {{ t("common.cancel") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="saveTemplatePack">
          {{ t("ruleEditor.saveTemplate") }}
        </UiButton>
      </template>
    </UiDialog>
  </section>
</template>

<style scoped>
.sg-entry-panel {
  display: flex;
  flex-direction: column;
  flex: 1 1 0;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  container-type: inline-size;
}

.sg-entry-toolbar,
.sg-entry-actions,
.sg-entry-subbar,
.sg-active-filter,
.sg-select-all {
  display: flex;
  align-items: center;
}

.sg-entry-toolbar {
  flex: none;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--st-line);
}

.sg-entry-search {
  flex: 1;
  min-width: 0;
}

.sg-entry-actions {
  flex: none;
  gap: 6px;
}

.sg-entry-subbar {
  flex: none;
  justify-content: space-between;
  gap: 8px;
  padding: 0 12px;
  min-height: 32px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  font-size: 12px;
}

.sg-active-filter {
  min-width: 0;
  min-height: 30px;
  gap: 5px;
  color: var(--st-brand-text);
}

.sg-select-all {
  flex: none;
  gap: 7px;
  min-height: 30px;
  color: var(--st-ink-2);
  cursor: pointer;
}

.sg-drag-hint {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  font-size: 11.5px;
  font-weight: 450;
  color: var(--st-ink-3);
}

.sg-batch-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--st-brand-line);
  background: var(--st-brand-soft);
}

.sg-batch-count {
  font-size: 12px;
  font-weight: 600;
  color: var(--st-brand-text);
}

.sg-batch-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-batch-select {
  width: 140px;
}

.sg-clear-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-sm);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  white-space: nowrap;
  cursor: pointer;
}

.sg-entry-scroll {
  flex: 1 1 0;
  min-height: 0;
}

.sg-entry-empty {
  margin: 12px;
  border: 1px dashed var(--st-line-2);
  border-radius: var(--st-r-lg);
  padding: 36px 16px;
  text-align: center;
  background: var(--st-bg-soft);
}

.sg-entry-row {
  container-type: inline-size;
}

.sg-select-all input {
  width: 14px;
  height: 14px;
  accent-color: var(--st-brand);
}

.sg-badge {
  display: inline-flex;
  align-items: center;
  flex-shrink: 0;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 500;
}

.sg-badge--inline {
  background: var(--st-info-soft);
  color: var(--st-info);
}

.sg-badge--custom {
  background: var(--st-violet-soft);
  color: var(--st-violet);
}

.sg-badge--muted {
  background: var(--st-bg-sink);
  color: var(--st-ink-3);
}

/* Template manager */
.sg-tpl-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.sg-recover-box {
  padding: 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-brand-line);
  background: var(--st-brand-soft);
}

.sg-recover-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-pack-card {
  display: flex;
  flex-direction: column;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  overflow: hidden;
}

.sg-pack-main {
  padding: 12px 14px;
}

.sg-pack-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 10px;
  padding: 9px 14px;
  border-top: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-pack-insert {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  flex: 1 1 220px;
}

.sg-pack-select {
  min-width: 148px;
  flex: 1 1 160px;
  max-width: 240px;
}

.sg-pack-ops {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-pack-action {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-height: 30px;
  padding: 0 9px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-sm);
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
}

.sg-pack-action:hover:not(:disabled) {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.sg-pack-action:disabled {
  opacity: 0.42;
  cursor: not-allowed;
}

.sg-pack-action--danger:hover {
  border-color: var(--st-danger);
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

@media (max-width: 1023px) {
  .sg-entry-panel {
    flex: none;
    height: auto;
    overflow: visible;
  }

  .sg-entry-scroll.st-scroll-area {
    flex: none;
    overflow: visible;
    scrollbar-gutter: auto;
  }
}

@container (max-width: 519px) {
  .sg-action-label {
    display: none;
  }
  .sg-entry-actions .sg-action-template,
  .sg-entry-actions .sg-action-paste {
    width: 32px;
    padding: 0;
  }
}

@container (max-width: 449px) {
  .sg-entry-toolbar,
  .sg-entry-subbar { padding-inline: 10px; }
}

@container (max-width: 359px) {
  .sg-entry-search :deep(.el-input__prefix),
  .sg-add-arrow { display: none; }
  .sg-entry-toolbar { gap: 6px; }
  .sg-entry-actions { gap: 4px; }
}

@media (max-width: 1023px), (pointer: coarse) {
  .sg-entry-toolbar :deep(.el-button),
  .sg-entry-toolbar :deep(.el-input__wrapper),
  .sg-batch-bar :deep(.el-button),
  .sg-clear-btn,
  .sg-select-all,
  .sg-active-filter {
    min-height: 36px;
  }
  .sg-entry-actions .sg-action-template,
  .sg-entry-actions .sg-action-paste { min-width: 36px; }
}

@media (max-width: 639px) {
  .sg-pack-action {
    min-height: 36px;
  }

  .sg-pack-insert {
    flex: 1 1 100%;
    width: 100%;
  }

  .sg-pack-select {
    max-width: none;
  }

  .sg-pack-ops {
    width: 100%;
  }

  .sg-pack-action {
    flex: 1 1 0;
    justify-content: center;
  }

  .sg-batch-bar { position: relative; }
  .sg-batch-count { min-height: 24px; display: flex; align-items: center; }
  .sg-batch-actions {
    width: 100%;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .sg-batch-select {
    grid-column: span 2;
    width: auto;
  }
  .sg-batch-actions :deep(.el-button) { padding-inline: 4px; }
  .sg-batch-actions .sg-clear-btn {
    position: absolute;
    right: 8px;
    top: 2px;
    border: none;
    background: transparent;
  }

}
</style>

<style>
.sg-target-popper.el-popper {
  padding: 4px !important;
  border-color: var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}

.sg-target-menu {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 1px;
  max-height: min(300px, 50dvh);
  overflow-y: auto;
}

.sg-target-opt {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  width: 100%;
  min-height: 32px;
  padding: 0 10px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12px;
  text-align: left;
  cursor: pointer;
  transition: background var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-target-opt:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: -2px;
}

.sg-target-opt:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

@media (max-width: 1023px), (pointer: coarse) {
  .sg-target-opt { min-height: 36px; }
}

.sg-target-opt.is-selected {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

</style>
