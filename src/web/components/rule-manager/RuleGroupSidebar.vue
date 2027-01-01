<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleEntrySpec, RuleGroupSpec } from "@shared/types";
import {
  GripVertical,
  ListEnd,
  ListFilter,
  Network,
  Pencil,
  Plus,
  Search,
  Trash2,
} from "lucide-vue-next";
import { computed, reactive, ref } from "vue";
import { isFinalEntry } from "../../ruleGroups";
import { groupKindLabel, groupMemberLabel, ruleTargetLabel } from "../../ruleCenterUi";
import {
  BUILTIN_GROUP_TARGETS,
  createEmptyGroup,
  serializeGroupRaw,
} from "./ruleStudio";
import { moveItemForPreview, useSortableDrag } from "../../composables/useSortableDrag";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiScrollArea from "../ui/UiScrollArea.vue";
import UiHelpTip from "../ui/UiHelpTip.vue";
import RuleGroupHelp from "./RuleGroupHelp.vue";
import RuleGroupMethod from "./RuleGroupMethod.vue";
import RuleGroupType from "./RuleGroupType.vue";

export type GroupFilterKey = "__all__" | "__final__" | string;

const props = withDefaults(
  defineProps<{
    groups: RuleGroupSpec[];
    entries: RuleEntrySpec[];
    selectedFilter: GroupFilterKey;
    disabled?: boolean;
  }>(),
  { disabled: false },
);

const emit = defineEmits<{
  "update:selectedFilter": [key: GroupFilterKey];
  createGroup: [group: RuleGroupSpec];
  updateGroup: [oldName: string, group: RuleGroupSpec];
  moveGroup: [fromIndex: number, toIndex: number];
  requestRemoveGroup: [group: RuleGroupSpec];
}>();

const searchQuery = ref("");

const finalCount = computed(() => props.entries.filter(isFinalEntry).length);

const groupCounts = computed(() => {
  const counts = new Map<string, number>();
  for (const entry of props.entries) {
    const key = entry.target.trim();
    if (!key) continue;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return counts;
});

const filteredGroups = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  if (!q) return props.groups.map((group, index) => ({ group, index }));
  return props.groups
    .map((group, index) => ({ group, index }))
    .filter(
      ({ group }) => [group.name, group.kind, groupKindLabel(group.kind)]
        .some((value) => value.toLowerCase().includes(q)),
    );
});

const canDragGroup = computed(() => !props.disabled);

// ---------------------------------------------------------------------------
// Drag reorder (unified Pointer Events: lifted card + live ghost echo)
// ---------------------------------------------------------------------------

const groupListRef = ref<InstanceType<typeof UiScrollArea> | null>(null);
const memberListRef = ref<HTMLElement | null>(null);
const groupItemRefs = new Map<number, HTMLElement>();

function setGroupRef(index: number, el: unknown) {
  if (el instanceof HTMLElement) groupItemRefs.set(index, el);
  else groupItemRefs.delete(index);
}

const groupDrag = useSortableDrag({
  getContainer: () => groupListRef.value?.element ?? null,
  getItemElement: (visIdx) => {
    const item = filteredGroups.value[visIdx];
    return item ? groupItemRefs.get(item.index) ?? null : null;
  },
  getItemCount: () => filteredGroups.value.length,
  onCommit: (fromVis, toVis) => {
    const fromItem = filteredGroups.value[fromVis];
    const toItem = filteredGroups.value[toVis];
    if (!fromItem || !toItem || fromItem.index === toItem.index) return;
    emit("moveGroup", fromItem.index, toItem.index);
  },
  edgePx: 68,
  maxSpeedPx: 18,
});

const displayedGroups = computed(() => {
  const indexed = filteredGroups.value.map((item, visIdx) => ({ ...item, visIdx }));
  return canDragGroup.value
    ? moveItemForPreview(indexed, groupDrag.dragFrom.value, groupDrag.dragTo.value)
    : indexed;
});

function onGroupHandlePointerDown(visIdx: number, event: PointerEvent) {
  if (!canDragGroup.value) return;
  groupDrag.startDrag(visIdx, event);
}

// ---------------------------------------------------------------------------
// Group CRUD dialog
// ---------------------------------------------------------------------------

const dialogOpen = ref(false);
const editingOriginalName = ref<string | null>(null);
const formError = ref("");
const memberDraft = ref("");
const form = reactive({
  name: "",
  kind: "select",
  members: [] as string[],
  testUrl: "",
  interval: "",
  timeout: "",
  tolerance: "",
});

const memberRowRefs = new Map<number, HTMLElement>();

function setMemberRef(idx: number, el: unknown) {
  if (el instanceof HTMLElement) memberRowRefs.set(idx, el);
  else memberRowRefs.delete(idx);
}

const memberDrag = useSortableDrag({
  getContainer: () => memberListRef.value,
  getItemElement: (origIndex) => memberRowRefs.get(origIndex) ?? null,
  getItemCount: () => form.members.length,
  onCommit: (from, to) => {
    const [moved] = form.members.splice(from, 1);
    if (moved !== undefined) form.members.splice(to, 0, moved);
  },
  edgePx: 44,
  maxSpeedPx: 14,
});

const displayedMembers = computed(() => {
  const indexed = form.members.map((value, index) => ({ value, index }));
  return moveItemForPreview(indexed, memberDrag.dragFrom.value, memberDrag.dragTo.value);
});

const availableMemberOptions = computed(() => {
  const current = form.name.trim();
  const seen = new Set<string>();
  const items: Array<{ label: string; value: string }> = [];
  for (const builtin of BUILTIN_GROUP_TARGETS) {
    const val = `[]${builtin}`;
    if (seen.has(val)) continue;
    seen.add(val);
    items.push({ label: ruleTargetLabel(builtin), value: val });
  }
  for (const g of props.groups) {
    const name = g.name.trim();
    if (!name || name === current || name === editingOriginalName.value) continue;
    const val = `[]${name}`;
    if (seen.has(val)) continue;
    seen.add(val);
    items.push({ label: name, value: val });
  }
  return items;
});

function openCreateDialog() {
  if (props.disabled) return;
  editingOriginalName.value = null;
  formError.value = "";
  memberDraft.value = "";
  const fresh = createEmptyGroup();
  form.name = fresh.name;
  form.kind = fresh.kind;
  form.members = [];
  form.testUrl = "";
  form.interval = "";
  form.timeout = "";
  form.tolerance = "";
  dialogOpen.value = true;
}

function openEditDialog(group: RuleGroupSpec) {
  if (props.disabled) return;
  editingOriginalName.value = group.name;
  formError.value = "";
  memberDraft.value = "";
  form.name = group.name;
  form.kind = group.kind || "select";
  form.members = [...(group.members ?? [])];
  form.testUrl = group.testUrl || "";
  form.interval = group.interval != null ? String(group.interval) : "";
  form.timeout = group.timeout != null ? String(group.timeout) : "";
  form.tolerance = group.tolerance != null ? String(group.tolerance) : "";
  dialogOpen.value = true;
}

function toggleMemberChip(value: string) {
  const idx = form.members.indexOf(value);
  if (idx >= 0) form.members.splice(idx, 1);
  else form.members.push(value);
}

function addCustomMember() {
  const val = memberDraft.value.trim();
  if (!val) return;
  if (!form.members.includes(val)) form.members.push(val);
  memberDraft.value = "";
}

function removeMemberAt(index: number) {
  form.members.splice(index, 1);
}

function parseOptionalInt(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const num = Number(trimmed);
  if (!Number.isFinite(num) || num <= 0) return null;
  return Math.round(num);
}

function parseOptionalNonNegativeInt(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const num = Number(trimmed);
  if (!Number.isFinite(num) || num < 0) return null;
  return Math.round(num);
}

function saveGroup() {
  const name = form.name.trim();
  if (!name) {
    formError.value = t("ruleEditor.enterGroupName");
    return;
  }
  const duplicate = props.groups.some(
    (g) => g.name.trim() === name && g.name !== editingOriginalName.value,
  );
  if (duplicate) {
    formError.value = t("ruleEditor.groupNameAlreadyExists");
    return;
  }
  const needsTest = form.kind !== "select";
  const group: RuleGroupSpec = {
    name,
    kind: form.kind,
    members: [...form.members],
    testUrl: needsTest ? form.testUrl.trim() || "http://www.gstatic.com/generate_204" : "",
    interval: needsTest ? parseOptionalInt(form.interval) ?? 300 : null,
    timeout: needsTest ? parseOptionalInt(form.timeout) : null,
    tolerance: form.kind === "url-test" ? parseOptionalNonNegativeInt(form.tolerance) : null,
    raw: "",
  };
  group.raw = serializeGroupRaw(group);
  if (editingOriginalName.value === null) {
    emit("createGroup", group);
  } else {
    emit("updateGroup", editingOriginalName.value, group);
  }
  dialogOpen.value = false;
}

function selectFilter(key: GroupFilterKey) {
  emit("update:selectedFilter", key);
}
</script>

<template>
  <aside class="sg-group-sidebar" :aria-label="t('ruleEditor.policyGroupNavigation')">
    <div class="sg-sidebar-head">
      <div class="sg-sidebar-title">
        <span class="st-head-icon st-head-icon--teal"><Network class="h-3.5 w-3.5" /></span>
        <span>{{ t("rules.mobileGroups") }}</span>
        <span class="sg-chip-count">{{ groups.length }}</span>
        <RuleGroupHelp :include-relay="groups.some(group => group.kind === 'relay')" />
      </div>
      <UiButton
        v-if="!disabled"
        type="button"
        variant="quiet"
        size="sm"
        class="sg-sidebar-add"
        :title="t('ruleEditor.newGroup')"
        :aria-label="t('ruleEditor.newGroup')"
        @click="openCreateDialog"
      >
        <Plus class="h-3.5 w-3.5" aria-hidden="true" />{{ t("ruleEditor.new") }}
      </UiButton>
    </div>

    <div class="sg-sidebar-views">
      <button
        type="button"
        class="sg-nav-item"
        :class="{ 'is-active': selectedFilter === '__all__' }"
        :aria-pressed="selectedFilter === '__all__'"
        @click="selectFilter('__all__')"
      >
        <ListFilter class="h-3.5 w-3.5 shrink-0" />
        <span class="flex-1 truncate text-left">{{ t("ruleEditor.allRules") }}</span>
        <span class="sg-chip-count">{{ entries.length }}</span>
      </button>
      <button
        v-if="finalCount > 0 || !disabled"
        type="button"
        class="sg-nav-item"
        :class="{ 'is-active': selectedFilter === '__final__' }"
        :aria-pressed="selectedFilter === '__final__'"
        @click="selectFilter('__final__')"
      >
        <ListEnd class="h-3.5 w-3.5 shrink-0 text-warn" aria-hidden="true" />
        <span class="flex-1 truncate text-left">{{ t("admin.fallbackRule") }}</span>
        <span class="sg-chip-count">{{ finalCount }}</span>
      </button>
    </div>

    <div v-if="groups.length > 5" class="sg-sidebar-search">
      <el-input
        v-model="searchQuery"
        size="small"
        clearable
        :aria-label="t('ruleEditor.filterGroups')"
        :placeholder="t('ruleEditor.filterGroups')"
      >
        <template #prefix>
          <Search class="h-3 w-3" />
        </template>
      </el-input>
    </div>

    <UiScrollArea ref="groupListRef" class="sg-sidebar-list">
      <p v-if="!displayedGroups.length" class="sg-empty-tip">
        {{ groups.length ? t("ruleEditor.noMatchingGroups") : t("ruleEditor.noGroupsYet") }}
      </p>
      <article
        v-for="{ group, index, visIdx } in displayedGroups"
        :key="group.name"
        :ref="(el) => setGroupRef(index, el)"
        class="sg-group-card"
        :class="{
          'is-active': selectedFilter === group.name,
          'is-drag-ghost': groupDrag.dragFrom.value === visIdx,
        }"
      >
        <span
          v-if="canDragGroup"
          class="sg-drag-handle"
          :title="t('admin.dragReorder')"
          :aria-label="t('admin.dragReorder')"
          @pointerdown="onGroupHandlePointerDown(visIdx, $event)"
        >
          <GripVertical class="h-4 w-4" />
        </span>
        <button
          type="button"
          class="sg-group-card-info"
          :aria-pressed="selectedFilter === group.name"
          @click="selectFilter(group.name)"
        >
          <span class="sg-group-card-name">{{ group.name }}</span>
          <RuleGroupType :kind="group.kind" />
        </button>
        <div class="sg-group-card-foot">
          <span class="sg-group-card-meta">{{ t("rules.ruleSetEntriesCount", { count: groupCounts.get(group.name) ?? 0 }) }}</span>
          <button
            v-if="!disabled"
            type="button"
            class="sg-card-action"
            :aria-label="[t('admin.edit'), group.name].join(' ')"
            @click="openEditDialog(group)"
          >
            <Pencil class="h-3.5 w-3.5" aria-hidden="true" />{{ t("admin.edit") }}
          </button>
          <button
            v-if="!disabled"
            type="button"
            class="sg-card-action sg-card-action--danger"
            :aria-label="[t('admin.delete'), group.name].join(' ')"
            @click="emit('requestRemoveGroup', group)"
          >
            <Trash2 class="h-3.5 w-3.5" aria-hidden="true" />{{ t("admin.delete") }}
          </button>
        </div>
      </article>
    </UiScrollArea>

    <UiDialog
      :open="dialogOpen"
      size="md"
      :title="editingOriginalName === null ? t('ruleEditor.newGroup') : t('ruleEditor.editGroup')"
      :description="editingOriginalName === null ? undefined : t('ruleEditor.renameGroupHint')"
      @update:open="(val) => !val && (dialogOpen = false)"
    >
      <div class="space-y-3">
        <p v-if="formError" class="st-field-error" role="alert">{{ formError }}</p>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label st-label--required">{{ t("admin.groupName") }}</label>
            <el-input
              v-model="form.name"
              :aria-label="t('admin.groupName')"
              :placeholder="t('ruleEditor.groupPlaceholder')"
              maxlength="60"
            />
          </div>
          <RuleGroupMethod v-model="form.kind" required />
        </div>

        <div>
          <div class="st-label st-label--help">
            {{ t("ruleEditor.quickAddMembers") }}
            <UiHelpTip :title="t('ruleEditor.builtinAction')" :text="t('ruleEditor.builtinActionsHelp')" />
          </div>
          <div class="flex flex-wrap gap-1.5">
            <button
              v-for="opt in availableMemberOptions"
              :key="opt.value"
              type="button"
              class="sg-member-pick"
              :aria-pressed="form.members.includes(opt.value)"
              @click="toggleMemberChip(opt.value)"
            >
              {{ opt.label }}
            </button>
          </div>
        </div>

        <div>
          <div class="st-label st-label--help">
            {{ t("ruleEditor.customMemberNodeRegex") }}
            <UiHelpTip
              :title="t('ruleEditor.memberFilterTitle')"
              :text="t('ruleEditor.memberFilterHelp')"
              :example="t('ruleEditor.memberFilterExample')"
            />
          </div>
          <div class="flex gap-2">
            <el-input
              v-model="memberDraft"
              class="mono flex-1"
              :aria-label="t('ruleEditor.customMemberNodeRegex')"
              :placeholder="t('ruleEditor.membersPlaceholder')"
              @keyup.enter="addCustomMember"
            />
            <UiButton type="button" variant="quiet" class="sg-member-add" @click="addCustomMember">
              <Plus class="h-3.5 w-3.5" aria-hidden="true" />{{ t("admin.add") }}
            </UiButton>
          </div>
        </div>

        <div>
          <label class="st-label">{{ t("ruleEditor.memberOrder") }} ({{ form.members.length }})</label>
          <p v-if="!form.members.length" class="st-hint">
            {{ form.kind === "select" ? t("ruleEditor.addMemberHint") : t("ruleEditor.defaultAllNodes") }}
          </p>
          <p v-if="form.kind !== 'select' && form.members.length > 1" class="st-hint mb-1">
            {{ t("ruleEditor.firstMemberOnly") }}
          </p>
          <div v-if="form.members.length" ref="memberListRef" class="sg-member-list">
            <div
              v-for="item in displayedMembers"
              :key="item.value + '-' + item.index"
              :ref="(el) => setMemberRef(item.index, el)"
              class="sg-member-row"
              :class="{ 'is-drag-ghost': memberDrag.dragFrom.value === item.index }"
            >
              <span
                class="sg-drag-handle sg-drag-handle--sm"
                :title="t('admin.dragReorder')"
                @pointerdown="memberDrag.startDrag(item.index, $event)"
              >
                <GripVertical class="h-3.5 w-3.5" />
              </span>
              <span class="text-xs truncate flex-1" :title="item.value">{{ groupMemberLabel(item.value) }}</span>
              <button
                type="button"
                class="sg-card-action sg-card-action--danger"
                :aria-label="[t('admin.remove'), groupMemberLabel(item.value)].join(' ')"
                @click="removeMemberAt(item.index)"
              >
                <Trash2 class="h-3.5 w-3.5" aria-hidden="true" />{{ t("admin.remove") }}
              </button>
            </div>
          </div>
        </div>

        <div
          v-if="form.kind !== 'select'"
          class="grid grid-cols-1 gap-3 sm:grid-cols-2 pt-2 sg-divider-top"
        >
          <div class="sm:col-span-2">
            <div class="st-label st-label--help">
              {{ t("ruleEditor.testUrl") }}
              <UiHelpTip :title="t('ruleEditor.testUrl')" :text="t('ruleEditor.healthCheckHelp')" />
            </div>
            <el-input
              v-model="form.testUrl"
              class="mono"
              :aria-label="t('ruleEditor.testUrl')"
              placeholder="http://www.gstatic.com/generate_204"
            />
          </div>
          <div>
            <label class="st-label">{{ t("ruleEditor.testIntervalSeconds") }}</label>
            <el-input v-model="form.interval" class="mono" :aria-label="t('ruleEditor.testIntervalSeconds')" placeholder="300" />
          </div>
          <div v-if="form.kind === 'url-test'">
            <div class="st-label st-label--help">
              {{ t("ruleEditor.toleranceMs") }}
              <UiHelpTip :title="t('ruleEditor.toleranceMs')" :text="t('ruleEditor.toleranceHelp')" />
            </div>
            <el-input v-model="form.tolerance" class="mono" :aria-label="t('ruleEditor.toleranceMs')" placeholder="50" />
          </div>
          <div>
            <label class="st-label">{{ t("ruleEditor.testTimeoutSeconds") }}</label>
            <el-input v-model="form.timeout" class="mono" :aria-label="t('ruleEditor.testTimeoutSeconds')" placeholder="5" />
          </div>
        </div>
      </div>

      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="dialogOpen = false">
          {{ t("common.cancel") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="saveGroup">
          {{ editingOriginalName === null ? t("ruleEditor.createGroup") : t("ruleEditor.saveGroup") }}
        </UiButton>
      </template>
    </UiDialog>
  </aside>
</template>

<style scoped>
.sg-group-sidebar {
  container-type: inline-size;
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
  height: 100%;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
  padding: 10px 10px 0;
  box-shadow: var(--st-shadow-1);
  overflow: hidden;
}

.sg-sidebar-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-bottom: 8px;
  border-bottom: 1px solid var(--st-line);
}

.sg-sidebar-title {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
}

.sg-sidebar-title .st-head-icon {
  width: 24px;
  height: 24px;
}

.sg-sidebar-add {
  min-height: 28px;
  padding: 0 9px;
  font-size: 12px;
}

.sg-sidebar-views {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.sg-nav-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  min-height: 34px;
  padding: 0 10px;
  border: 1px solid transparent;
  border-radius: var(--st-r-md);
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12.5px;
  cursor: pointer;
  transition: background var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-nav-item:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.sg-nav-item.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.sg-sidebar-list {
  display: flex;
  flex-direction: column;
  flex: 1 1 0%;
  min-height: 0;
  margin-inline: -10px;
  border-top: 1px solid var(--st-line);
}

.sg-empty-tip {
  padding: 16px 8px;
  text-align: center;
  font-size: 12px;
  color: var(--st-ink-3);
}

.sg-group-card {
  position: relative;
  container-type: inline-size;
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  align-items: center;
  padding: 9px 10px 6px 4px;
  gap: 3px 4px;
  flex: none;
  content-visibility: auto;
  contain-intrinsic-block-size: auto 51px;
  border-bottom: 1px solid color-mix(in srgb, var(--st-line) 75%, transparent);
  transition: background-color var(--st-t), box-shadow var(--st-t), opacity var(--st-t-fast);
}

.sg-group-card:hover,
.sg-group-card:focus-within {
  background: var(--st-bg-soft);
}

.sg-group-card.is-active {
  box-shadow: inset 3px 0 var(--st-brand);
  background: var(--st-brand-soft);
}

.sg-group-card.is-active .sg-group-card-name { color: var(--st-brand-text); }

.sg-group-card.is-drag-ghost {
  opacity: 0.34;
  border-style: dashed;
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand) 6%, var(--st-bg));
  filter: saturate(0.65);
}

.sg-drag-handle {
  position: relative;
  z-index: 1;
  grid-row: 1 / 3;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  width: 24px;
  height: 24px;
  border-radius: var(--st-r-sm);
  color: var(--st-ink-3);
  cursor: grab;
  touch-action: none;
}

.sg-drag-handle:hover {
  background: var(--st-bg-sink);
  color: var(--st-ink);
}

.sg-drag-handle:active {
  cursor: grabbing;
}

.sg-drag-handle--sm {
  width: 22px;
  height: 22px;
  margin: 0;
}

.sg-group-card-info,
.sg-group-card-foot {
  grid-column: 2;
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.sg-group-card-info {
  justify-content: space-between;
  text-align: left;
  overflow-wrap: anywhere;
}

/* The whole row selects the group, with the handle and actions above it. */
.sg-group-card-info::after {
  content: "";
  position: absolute;
  inset: 0;
}

.sg-group-card-info:focus-visible::after {
  outline: 2px solid var(--st-brand);
  outline-offset: -2px;
}

.sg-group-card-name {
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
  line-height: 1.5;
}

.sg-group-card-meta {
  margin-right: auto;
  color: var(--st-ink-3);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  line-height: 1.45;
}

.sg-card-action {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  gap: 4px;
  padding: 0 6px;
  min-height: 28px;
  font-size: 12px;
  font-weight: 500;
  border-radius: var(--st-r-sm);
  color: var(--st-brand-text);
  transition: color var(--st-t-fast), background var(--st-t-fast);
}

.sg-card-action:hover,
.sg-card-action:focus-visible {
  background: var(--st-brand-soft);
}

.sg-card-action--danger {
  color: var(--st-ink-2);
}

.sg-card-action--danger:hover,
.sg-card-action--danger:focus-visible {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.sg-chip-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  height: 18px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--st-bg-sink);
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-family: var(--st-font-mono);
}

.sg-member-pick {
  max-width: 100%;
  overflow-wrap: anywhere;
  padding: 4px 10px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
}

.sg-member-pick[aria-pressed="true"] {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 500;
}

.sg-member-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 180px;
  overflow-y: auto;
}

.sg-member-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.sg-member-row.is-drag-ghost {
  opacity: 0.34;
  border-style: dashed;
  border-color: var(--st-brand-line);
  background: color-mix(in srgb, var(--st-brand) 6%, var(--st-bg));
}

.sg-divider-top {
  border-top: 1px solid var(--st-line);
}

@container (max-width: 246px) {
  .sg-sidebar-title { gap: 4px; font-size: 12.5px; }
  .sg-sidebar-head .sg-sidebar-add { padding-inline: 7px; }
  .sg-group-card-foot { gap: 3px; }
  .sg-group-card-foot .sg-card-action { padding-inline: 3px; }
}

@media (max-width: 1023px) {
  .sg-sidebar-list {
    flex: none;
    max-height: none;
  }
}

@media (max-width: 1023px), (pointer: coarse) {
  .sg-group-card {
    padding-block: 4px;
    row-gap: 0;
    contain-intrinsic-block-size: auto 72px;
  }
  .sg-sidebar-search :deep(.el-input__wrapper),
  .sg-sidebar-head .sg-sidebar-add,
  .sg-nav-item,
  .sg-group-card-info,
  .sg-member-pick,
  .sg-member-add.el-button,
  .sg-drag-handle,
  .sg-card-action {
    min-height: 36px;
    min-width: 36px;
  }
}

@media (min-width: 640px) and (max-width: 1023px) {
  .sg-group-card {
    grid-template-columns: auto minmax(0, 1fr) auto;
    padding-block: 8px;
    contain-intrinsic-block-size: auto 36px;
  }
  .sg-drag-handle { grid-row: 1; }
  .sg-group-card-info { justify-content: flex-start; gap: 12px; }
  .sg-group-card-foot { grid-column: 3; gap: 12px; }
}
</style>
