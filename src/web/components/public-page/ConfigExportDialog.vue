<script setup lang="ts">
import { CheckCheck, ChevronDown, ChevronsDownUp, ChevronsUpDown, FileOutput, Info, PackageOpen, X } from "lucide-vue-next";
import UiDialog from "../ui/UiDialog.vue";
import UiButton from "../ui/UiButton.vue";
import UiCollapse from "../ui/UiCollapse.vue";
import { computed, ref } from "vue";
import { t } from "@shared/i18n";
import { copyRemoteConfigTags, internalRuleId, tagStyle } from "@shared/remoteConfig";
import { buildRemoteConfigTransferBundle, remoteConfigTransferFilename } from "@shared/remoteConfigTransfer";
import type { RemoteConfigItem } from "@shared/types";
import type { RemoteConfigEntry } from "./validation";

const props = defineProps<{
  items: RemoteConfigItem[];
  groups: { name: string; entries: RemoteConfigEntry[] }[];
  defaultIndex: number;
}>();
const emit = defineEmits<{ notify: [message: string, tone: "ok" | "err"] }>();

const exportDialogOpen = ref(false);
const exportSelected = ref<number[]>([]);
const exportExpanded = ref<string[]>([]);
const exportSelectedSet = computed(() => new Set(exportSelected.value));
const exportTree = computed(() =>
  props.groups
    .map((group) => ({
      name: group.name,
      entries: group.entries.filter(
        (entry) => !entry.item.builtinId && !entry.item.dynamicRuleId && !internalRuleId(entry.item.url),
      ),
    }))
    .filter((group) => group.entries.length > 0),
);
const exportableIndexes = computed(() =>
  exportTree.value.flatMap((group) => group.entries.map((entry) => entry.index)),
);
const exportSelectedGroupCount = computed(() => {
  const selected = exportSelectedSet.value;
  return exportTree.value.filter((group) => group.entries.some((entry) => selected.has(entry.index))).length;
});
const exportSelectionState = computed<"none" | "partial" | "all">(() => {
  const total = exportableIndexes.value.length;
  const selected = exportSelected.value.length;
  if (selected <= 0) return "none";
  if (total > 0 && selected >= total) return "all";
  return "partial";
});
const exportSelectionStateLabel = computed(() => {
  if (exportSelectionState.value === "all") return t("configTransfer.allSelected");
  if (exportSelectionState.value === "partial") return t("configTransfer.partiallySelected");
  return t("configTransfer.noneSelected");
});
const exportSelectionPercent = computed(() => {
  const total = exportableIndexes.value.length;
  return total > 0 ? Math.min(100, Math.round((exportSelected.value.length / total) * 100)) : 0;
});

function openExportDialog() {
  if (exportableIndexes.value.length === 0) {
    emit("notify", t("configTransfer.noRuleConfigsExport"), "err");
    return;
  }
  exportSelected.value = [...exportableIndexes.value];
  exportExpanded.value = [];
  exportDialogOpen.value = true;
}

function exportGroupSelectedCount(group: { entries: RemoteConfigEntry[] }) {
  const selected = exportSelectedSet.value;
  return group.entries.filter((entry) => selected.has(entry.index)).length;
}

function isExportGroupAll(group: { entries: RemoteConfigEntry[] }) {
  return group.entries.length > 0 && exportGroupSelectedCount(group) === group.entries.length;
}

function isExportGroupPartial(group: { entries: RemoteConfigEntry[] }) {
  const count = exportGroupSelectedCount(group);
  return count > 0 && count < group.entries.length;
}

function exportGroupStatusText(group: { entries: RemoteConfigEntry[] }) {
  if (exportGroupSelectedCount(group) === 0) return t("configTransfer.noneSelected");
  if (isExportGroupAll(group)) return t("configTransfer.allSelected");
  return t("configTransfer.partiallySelected");
}

function exportGroupTone(index: number) {
  return `tone-${index % 5}`;
}

function exportGroupInitial(name: string) {
  const chars = Array.from(name.trim());
  return chars[0]?.toUpperCase() ?? "·";
}

function toggleExportGroup(group: { entries: RemoteConfigEntry[] }, checked: boolean) {
  const next = new Set(exportSelected.value);
  for (const entry of group.entries) {
    if (checked) next.add(entry.index);
    else next.delete(entry.index);
  }
  exportSelected.value = [...next].sort((a, b) => a - b);
}

function toggleExportItem(index: number, checked: boolean) {
  const next = new Set(exportSelected.value);
  if (checked) next.add(index);
  else next.delete(index);
  exportSelected.value = [...next].sort((a, b) => a - b);
}

function selectAllExport() {
  exportSelected.value = [...exportableIndexes.value];
}

function clearExportSelection() {
  exportSelected.value = [];
}

function toggleExportExpanded(name: string) {
  exportExpanded.value = exportExpanded.value.includes(name)
    ? exportExpanded.value.filter((item) => item !== name)
    : [...exportExpanded.value, name];
}

function expandAllExport() {
  exportExpanded.value = exportTree.value.map((group) => group.name);
}

function collapseAllExport() {
  exportExpanded.value = [];
}

function exportSelectedConfigs() {
  const indexes = exportSelectedSet.value;
  if (indexes.size === 0) return;
  const chosen = props.items
    .filter((_, index) => indexes.has(index))
    .map((item) => ({ ...item, tags: copyRemoteConfigTags(item.tags) }));
  const hasExplicitDefault = chosen.some((item) => item.isDefault);
  if (!hasExplicitDefault && props.defaultIndex >= 0 && indexes.has(props.defaultIndex)) {
    const target = props.items[props.defaultIndex];
    const match = chosen.find(
      (item) =>
        item.group === target?.group && item.url === target?.url && item.label === target?.label,
    );
    if (match) match.isDefault = true;
  }
  const bundle = buildRemoteConfigTransferBundle(chosen);
  const groupCount = bundle.groups.length;
  const itemCount = bundle.groups.reduce((sum, group) => sum + group.items.length, 0);
  if (itemCount === 0) {
    emit("notify", t("configTransfer.selectRuleConfigsExport"), "err");
    return;
  }
  const blob = new Blob([`${JSON.stringify(bundle, null, 2)}\n`], {
    type: "application/json;charset=utf-8",
  });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = remoteConfigTransferFilename();
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  exportDialogOpen.value = false;
  emit("notify", t("configTransfer.exportedGroupsGroupItemsRuleConfig", { groups: groupCount, items: itemCount }), "ok");
}

defineExpose({ open: openExportDialog, close: () => { exportDialogOpen.value = false; } });
</script>

<template>
  <UiDialog
    :open="exportDialogOpen"
    size="xl"
    :title="t('publicPage.exportRuleConfigurations')"
    :description="t('configTransfer.selectGroupsRuleConfigItemsExport')"
    @update:open="(value) => !value && (exportDialogOpen = false)"
  >
    <template #icon>
      <span class="st-transfer-dialog-icon st-transfer-dialog-icon--export" aria-hidden="true"><FileOutput class="h-4 w-4" /></span>
    </template>
    <div class="st-transfer-shell st-transfer-shell--export st-export-shell">
      <section class="st-export-hero" aria-labelledby="export-hero-title">
        <div class="st-export-hero-main">
          <span class="st-export-hero-icon" aria-hidden="true"><PackageOpen class="h-5 w-5" /></span>
          <div class="st-export-hero-copy">
            <div class="st-export-hero-head">
              <p id="export-hero-title" class="st-export-hero-eyebrow">{{ t("configTransfer.currentExportSelection") }}</p>
              <span class="st-export-state" :class="'is-' + exportSelectionState" aria-live="polite">
                {{ exportSelectionStateLabel }}
              </span>
            </div>
            <div class="st-export-metrics">
              <div class="st-export-metric">
                <span class="st-export-metric-label">{{ t("configTransfer.groupsExport") }}</span>
                <span class="st-export-metric-value">{{ exportSelectedGroupCount }}<small> / {{ exportTree.length }}</small></span>
              </div>
              <span class="st-export-metric-sep" aria-hidden="true"></span>
              <div class="st-export-metric">
                <span class="st-export-metric-label">{{ t("configTransfer.ruleConfigItems") }}</span>
                <span class="st-export-metric-value">{{ exportSelected.length }}<small> / {{ exportableIndexes.length }}</small></span>
              </div>
            </div>
            <p class="st-export-hero-note">
              <Info class="h-3 w-3" aria-hidden="true" />
              {{ t("configTransfer.includesUnsavedChanges") }}
            </p>
          </div>
          <div class="st-export-select-group" role="group" :aria-label="t('configTransfer.bulkSelection')">
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              class="st-export-select-btn"
              :disabled="exportSelected.length === exportableIndexes.length"
              @click="selectAllExport"
            >
              <CheckCheck class="h-3.5 w-3.5" aria-hidden="true" />
              {{ t("admin.selectAll") }}
            </UiButton>
            <span class="st-export-select-divider" aria-hidden="true"></span>
            <UiButton
              type="button"
              variant="ghost"
              size="sm"
              class="st-export-select-btn"
              :disabled="exportSelected.length === 0"
              @click="clearExportSelection"
            >
              <X class="h-3.5 w-3.5" aria-hidden="true" />
              {{ t("configTransfer.clearSelection") }}
            </UiButton>
          </div>
        </div>
        <div
          class="st-export-progress"
          role="progressbar"
          :aria-label="t('configTransfer.selectionProgress')"
          aria-valuemin="0"
          aria-valuemax="100"
          :aria-valuenow="exportSelectionPercent"
        >
          <span class="st-export-progress-fill" :style="{ width: exportSelectionPercent + '%' }"></span>
        </div>
      </section>
      <div v-if="exportTree.length === 0" class="st-export-empty">
        <span class="st-export-empty-icon" aria-hidden="true"><PackageOpen class="h-5 w-5" /></span>
        <p class="st-transfer-empty">{{ t("configTransfer.noRuleConfigsExport") }}</p>
      </div>
      <template v-else>
        <div class="st-transfer-listbar st-export-toolbar">
          <div class="st-transfer-listbar-title st-export-toolbar-title">
            <span>{{ t("configTransfer.selectExportContent") }}</span>
            <span class="st-transfer-listbar-meta">{{ t("configTransfer.groupsGroupItemsExportableHostedRules", { groups: exportTree.length, items: exportableIndexes.length }) }}</span>
          </div>
          <div class="st-transfer-listbar-actions st-export-toolbar-actions">
            <UiButton type="button" variant="ghost" size="sm" @click="expandAllExport">
              <ChevronsUpDown class="h-3.5 w-3.5" aria-hidden="true" />
              {{ t("configTransfer.expandAll") }}
            </UiButton>
            <UiButton type="button" variant="ghost" size="sm" @click="collapseAllExport">
              <ChevronsDownUp class="h-3.5 w-3.5" aria-hidden="true" />
              {{ t("configTransfer.collapseAll") }}
            </UiButton>
          </div>
        </div>
        <div class="st-transfer-scroll st-export-scroll">
          <article
            v-for="(group, groupIndex) in exportTree"
            :key="group.name"
            class="st-transfer-card st-export-group"
            :class="{
              'is-selected': exportGroupSelectedCount(group) > 0,
              'is-expanded': exportExpanded.includes(group.name),
            }"
          >
            <header class="st-transfer-card-head st-export-group-head">
              <el-checkbox
                :model-value="isExportGroupAll(group)"
                :indeterminate="isExportGroupPartial(group)"
                :aria-label="t('configTransfer.selectGroupName', { name: group.name })"
                @change="(value: unknown) => toggleExportGroup(group, Boolean(value))"
              />
              <button
                type="button"
                class="st-transfer-card-toggle st-export-group-toggle"
                :aria-expanded="exportExpanded.includes(group.name)"
                @click="toggleExportExpanded(group.name)"
              >
                <span class="st-export-group-avatar" :class="exportGroupTone(groupIndex)" aria-hidden="true">
                  {{ exportGroupInitial(group.name) }}
                </span>
                <span class="st-export-group-copy">
                  <span class="st-transfer-card-name">{{ group.name }}</span>
                  <span class="st-export-group-sub">{{ exportGroupStatusText(group) }}</span>
                </span>
                <span
                  class="st-transfer-card-count st-export-group-count"
                  :class="{ 'is-selected': isExportGroupAll(group), 'is-partial': isExportGroupPartial(group) }"
                >
                  {{ t("configTransfer.selectedTotalItems", { selected: exportGroupSelectedCount(group), total: group.entries.length }) }}
                </span>
                <span class="st-export-expand" :class="{ 'is-open': exportExpanded.includes(group.name) }" aria-hidden="true">
                  <ChevronDown class="h-4 w-4" />
                </span>
              </button>
            </header>
            <UiCollapse :open="exportExpanded.includes(group.name)">
              <ul class="st-export-items">
                <li v-for="entry in group.entries" :key="entry.index" class="st-export-item-row">
                  <button
                    type="button"
                    class="st-export-item"
                    :class="exportSelectedSet.has(entry.index) ? 'is-selected' : 'is-unselected'"
                    role="checkbox"
                    :aria-checked="exportSelectedSet.has(entry.index)"
                    :aria-label="t('configTransfer.selectLabel', { label: entry.item.label })"
                    @click="toggleExportItem(entry.index, !exportSelectedSet.has(entry.index))"
                  >
                    <span class="st-export-item-main">
                      <span class="st-export-item-title">
                        <span class="st-export-item-label">{{ entry.item.label }}</span>
                        <el-tag v-if="entry.item.isDefault || entry.index === props.defaultIndex" class="st-pill st-pill--compact">{{ t("publicPage.default") }}</el-tag>
                        <span v-for="(tag, tagIndex) in entry.item.tags ?? []" :key="tagIndex" class="st-rc-tag" :style="tagStyle(tag.color)">{{ tag.text }}</span>
                      </span>
                      <span
                        v-if="internalRuleId(entry.item.url)"
                        class="st-export-item-url"
                        :title="t('publicPage.internalRuleReferenceNoAddressExposed')"
                      >
                        {{ t("common.internalRuleReferenceId", { id: internalRuleId(entry.item.url) }) }}
                      </span>
                      <span v-else class="st-export-item-url mono" :title="entry.item.url">{{ entry.item.url }}</span>
                    </span>
                  </button>
                </li>
              </ul>
            </UiCollapse>
          </article>
        </div>
      </template>
    </div>
    <template #footer>
      <span class="st-transfer-foot-summary st-export-foot-summary">
        <span class="st-export-foot-icon" aria-hidden="true"><FileOutput class="h-3.5 w-3.5" /></span>
        <span>{{ t("configTransfer.exportGroupsGroupItemsRuleConfig", { groups: exportSelectedGroupCount, items: exportSelected.length }) }}</span>
      </span>
      <UiButton type="button" variant="quiet" size="sm" @click="exportDialogOpen = false">{{ t("common.cancel") }}</UiButton>
      <UiButton type="button" variant="primary" size="sm" :disabled="exportSelected.length === 0" @click="exportSelectedConfigs">
        <FileOutput class="h-3.5 w-3.5" aria-hidden="true" />
        {{ t("configTransfer.exportSelectedCount", { count: exportSelected.length }) }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped src="./transfer.css"></style>
<style scoped src="./export.css"></style>
