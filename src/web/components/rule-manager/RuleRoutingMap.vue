<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleSetSummary, RuleSpec } from "@shared/types";
import { ArrowRight, ListEnd, ListOrdered, Network, Search, Waypoints } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { groupKindLabel, groupMemberLabel, ruleTargetLabel } from "../../ruleCenterUi";
import UiScrollArea from "../ui/UiScrollArea.vue";
import RuleGroupType from "./RuleGroupType.vue";
import RuleRoutingDiagram from "./RuleRoutingDiagram.vue";
import RuleTabs from "./RuleTabs.vue";
import { vRuleReveal } from "./ruleMotion";
import {
  buildRoutingMap, pathToGroup, ruleKindLabel,
  type RoutingPath, type RoutingRule,
} from "./ruleRouting";

const props = defineProps<{
  spec: RuleSpec;
  localSets: ReadonlyMap<string, RuleSetSummary>;
  initialFilter: string;
}>();

// UiDialog mounts a fresh map for each visit. Browsing never changes the editor's selection.
const map = buildRoutingMap(props.spec, props.localSets);
const startGroup = map.groups.has(props.initialFilter);
const mode = ref<"rules" | "groups">(startGroup ? "groups" : "rules");
const first = props.initialFilter === "__final__" ? map.fallback : map.rules[0] ?? map.fallback;
const path = shallowRef<RoutingPath>(startGroup
  ? pathToGroup(map.groups, props.initialFilter)
  : { rule: first, targets: first?.target ? [first.target] : [] });
const match = shallowRef(path.value.rule?.kind === "final" ? map.rules[0] : path.value.rule ?? map.rules[0]);
const selectedGroup = computed(() => path.value.targets.at(-1));
const list = useTemplateRef("list");
const query = ref("");
const search = computed(() => query.value.trim().toLowerCase());
function matchesSearch(text: string) {
  return text.toLowerCase().includes(search.value);
}

const visibleRules = computed(() => map.rules.filter((rule) =>
  !search.value || [rule.name, rule.source, rule.target, ruleTargetLabel(rule.target), ruleKindLabel(rule.kind)].some(matchesSearch),
));
const visibleGroups = computed(() => [...map.groups.values()].filter(({ spec, members }) => {
  if (!search.value || [spec.name, spec.kind, groupKindLabel(spec.kind)].some(matchesSearch)) return true;
  return members.some(({ name, pattern }) =>
    matchesSearch(name) || matchesSearch(pattern ? groupMemberLabel(name) : ruleTargetLabel(name)),
  );
}));

const narrow = window.matchMedia("(max-width: 799px)");
const compact = ref(narrow.matches);
const viewingPath = ref(true);
const tab = computed(() => compact.value && viewingPath.value ? "path" : mode.value);
const tabs = computed(() => [
  ...(compact.value ? [{ id: "path" as const, label: t("ruleEditor.flowPath"), icon: Waypoints }] : []),
  { id: "rules" as const, label: t("ruleEditor.matchOrder"), icon: ListOrdered, count: map.rules.length },
  { id: "groups" as const, label: t("rules.mobileGroups"), icon: Network, count: map.groups.size },
]);

function resize() {
  compact.value = narrow.matches;
  viewingPath.value = true;
}

function selectTab(id: "rules" | "groups" | "path") {
  viewingPath.value = id === "path";
  if (id !== "path" && id !== mode.value) {
    query.value = "";
    mode.value = id;
  }
}

function choose(next: RoutingPath) {
  path.value = next;
  if (next.rule && next.rule !== map.fallback) match.value = next.rule;
  viewingPath.value = true;
}

function selectRule(rule: RoutingRule) {
  choose({ rule, targets: rule.target ? [rule.target] : [] });
}

async function revealSelection() {
  await nextTick();
  const area = list.value?.element;
  const selected = area?.querySelector<HTMLElement>('[aria-current="true"]');
  if (!area || !selected || !area.clientHeight) return;
  const bounds = area.getBoundingClientRect();
  const row = selected.getBoundingClientRect();
  if (row.top < bounds.top || row.bottom > bounds.bottom) {
    area.scrollTop += row.top - bounds.top - (bounds.height - row.height) / 2;
  }
}

watch([tab, path], revealSelection);
watch(query, () => list.value?.scrollToTop());
onMounted(() => {
  narrow.addEventListener("change", resize);
  void revealSelection();
});
onBeforeUnmount(() => narrow.removeEventListener("change", resize));
</script>

<template>
  <div class="sg-map" :class="{ 'is-compact': compact }">
    <RuleTabs class="sg-map-tabs" :aria-label="t('ruleEditor.routingMap')">
      <button
        v-for="item in tabs"
        :key="item.id"
        type="button"
        role="tab"
        :tabindex="tab === item.id ? 0 : -1"
        :aria-selected="tab === item.id"
        @click="selectTab(item.id)"
      >
        <component :is="item.icon" aria-hidden="true" />{{ item.label }}
        <span v-if="'count' in item" class="sg-map-count">{{ item.count }}</span>
      </button>
    </RuleTabs>

    <div v-show="tab !== 'path'" class="sg-map-index" v-rule-reveal="tab">
      <div class="sg-map-search">
        <el-input
          v-model="query"
          clearable
          :aria-label="mode === 'rules' ? t('ruleEditor.searchRuleContentTarget') : t('ruleEditor.filterGroups')"
          :placeholder="mode === 'rules' ? t('ruleEditor.searchRoutes') : t('ruleEditor.filterGroups')"
        >
          <template #prefix><Search aria-hidden="true" /></template>
        </el-input>
      </div>
      <UiScrollArea ref="list" class="sg-map-list">
        <template v-if="mode === 'rules'">
          <p v-if="!visibleRules.length" class="sg-map-empty">
            {{ search ? t("ruleEditor.noRulesMatchCurrentFilter") : t("ruleEditor.noActiveRules") }}
          </p>
          <button
            v-for="rule in visibleRules"
            :key="rule.order"
            class="sg-map-row is-rule"
            type="button"
            :aria-current="path.rule === rule"
            :title="rule.source || rule.name"
            @click="selectRule(rule)"
          >
            <span class="sg-map-order">{{ rule.order }}</span>
            <span class="sg-map-row-body">
              <strong class="truncate">{{ rule.name }}</strong>
              <span class="sg-map-meta">
                <span class="sg-map-kind" :data-kind="rule.kind">{{ ruleKindLabel(rule.kind) }}</span>
                <ArrowRight aria-hidden="true" /><span class="truncate">{{ ruleTargetLabel(rule.target) }}</span>
              </span>
            </span>
          </button>
        </template>
        <template v-else>
          <p v-if="!visibleGroups.length" class="sg-map-empty">
            {{ search ? t("ruleEditor.noMatchingGroups") : t("ruleEditor.noGroupsYet") }}
          </p>
          <button
            v-for="group in visibleGroups"
            :key="group.spec.name"
            class="sg-map-row"
            type="button"
            :aria-current="selectedGroup === group.spec.name"
            @click="choose(pathToGroup(map.groups, group.spec.name))"
          >
            <span class="sg-map-row-body">
              <strong>{{ group.spec.name }}</strong>
              <span class="sg-map-meta">
                <RuleGroupType :kind="group.spec.kind" />
                <span v-if="!group.rules.length && group.parents.length">{{ t("ruleEditor.referencedBy", { count: group.parents.length }) }}</span>
                <span v-else>{{ t("rules.ruleSetEntriesCount", { count: group.rules.length }) }}</span>
              </span>
            </span>
          </button>
        </template>
      </UiScrollArea>
      <button
        type="button"
        class="sg-map-fallback"
        :disabled="!map.fallback"
        :aria-current="!!map.fallback && path.rule === map.fallback"
        :title="map.fallbackLabel"
        @click="map.fallback && selectRule(map.fallback)"
      >
        <ListEnd aria-hidden="true" />{{ t("admin.fallbackRule") }}
        <ArrowRight aria-hidden="true" /><strong class="truncate">{{ map.fallbackLabel }}</strong>
      </button>
    </div>

    <RuleRoutingDiagram
      v-show="!compact || viewingPath"
      :map="map"
      :path="path"
      :match="match"
      @choose="choose"
      @select-rule="selectRule"
    />
  </div>
</template>

<style scoped>
:global(.sg-routing-dialog.st-el-dialog.el-dialog:not(.is-fullscreen)) {
  width: min(1080px, 100vw - 24px);
  height: min(86dvh, 820px);
}
:global(.sg-routing-dialog.st-el-dialog .st-dialog-body.st-dialog-body--fill) {
  display: flex;
  flex-direction: column;
  padding: 0;
  overflow: hidden;
  scrollbar-gutter: auto;
}
:global(.sg-routing-dialog .st-dialog-description) {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
:global(.sg-routing-dialog .st-dialog-actions .st-dialog-close) { margin-right: 0; }
.sg-map {
  display: grid;
  grid-template-columns: clamp(296px, 32%, 390px) minmax(0, 1fr);
  grid-template-rows: auto minmax(0, 1fr);
  min-height: 0;
  flex: 1;
  color: var(--st-ink-2);
  font-size: 13px;
  line-height: 1.45;
}
.sg-map svg { flex: none; width: 15px; height: 15px; }
.sg-map-tabs { margin: 14px 14px 10px; }
.sg-map-count, .sg-map-order {
  color: var(--st-ink-3);
  font: 11px/1 var(--st-font-mono);
  background: var(--st-bg-sink);
  padding: 4px 5px;
  border-radius: 5px;
}
[aria-selected="true"] .sg-map-count { background: var(--st-brand-soft); color: var(--st-brand-text); }
.sg-map-index {
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
}
.sg-map-search { margin: 0 14px 10px; }
.sg-map-list {
  flex: 1;
  border-block: 1px solid var(--st-line);
  padding: 6px 4px 6px 10px;
}
.sg-map-row, .sg-map-meta, .sg-map-fallback {
  display: flex;
  align-items: center;
  min-width: 0;
  gap: 8px;
}
.sg-map-row, .sg-map-fallback {
  text-align: left;
  border-radius: var(--st-r-lg);
  border: 1px solid transparent;
  padding: 9px 10px;
  transition: color var(--st-t-fast), border-color var(--st-t-fast), background var(--st-t-fast);
}
.sg-map-row { width: 100%; gap: 11px; position: relative; }
.sg-map-row:hover { background: var(--st-bg-soft); }
.sg-map-row[aria-current="true"] { background: var(--st-brand-soft); border-color: var(--st-brand-line); }
.sg-map-row[aria-current="true"] strong { color: var(--st-brand-text); }
.sg-map-row:focus-visible, .sg-map-fallback:focus-visible { outline: 2px solid var(--st-brand); outline-offset: -2px; }
.sg-map-order {
  display: grid;
  place-items: center;
  flex: none;
  min-width: 26px;
  height: 26px;
  padding: 2px;
  border-radius: 50%;
  background: var(--st-bg);
  border: 1px solid var(--st-line-2);
}
.is-rule:not(:last-child)::after {
  content: "";
  position: absolute;
  top: calc(50% + 14px);
  left: 22.5px;
  height: calc(100% - 26px);
  border-left: 1px solid var(--st-line-2);
}
[aria-current="true"] .sg-map-order { background: var(--st-brand); color: var(--st-brand-ink); border-color: transparent; }
.sg-map-row-body { min-width: 0; display: grid; gap: 4px; }
.sg-map-row-body strong { font-weight: 600; color: var(--st-ink); overflow-wrap: anywhere; }
.sg-map-meta { font-size: 12px; color: var(--st-ink-3); gap: 6px; }
.sg-map-meta svg { width: 13px; height: 13px; }
.sg-map-kind {
  flex: none;
  border-radius: 4px;
  padding: 1px 5px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 11px;
  line-height: 16px;
}
.sg-map-kind[data-kind="url"] { background: var(--st-teal-soft); color: var(--st-teal); }
.sg-map-kind[data-kind="ruleset"] { background: var(--st-violet-soft); color: var(--st-violet); }
.sg-map-empty { margin: 20px 6px; text-align: center; color: var(--st-ink-3); }
.sg-map-fallback {
  margin: 10px 14px;
  flex: none;
  background: var(--st-warn-soft);
  color: var(--st-warn);
  white-space: nowrap;
  font-weight: 550;
}
.sg-map-fallback:hover:not(:disabled), .sg-map-fallback[aria-current="true"] { border-color: currentColor; }
.sg-map-fallback:disabled { cursor: default; }
.sg-map.is-compact { grid-template-columns: minmax(0, 1fr); }
@media (max-width: 1023px), (pointer: coarse) {
  :global(.sg-routing-dialog .st-dialog-actions .st-el-icon-btn.el-button) { min-width: 36px; min-height: 36px; }
  .sg-map-search :deep(.el-input__wrapper), .sg-map-fallback { min-height: 36px; }
}
@media (max-width: 799px), (max-height: 579px) {
  :global(.sg-routing-dialog.st-el-dialog.el-dialog:not(.is-fullscreen)) {
    height: calc(100dvh - 24px);
    max-height: calc(100dvh - 24px);
  }
  :global(.sg-routing-dialog.st-el-dialog .st-dialog-head) { padding-block: 12px; }
  .sg-map-tabs { margin: 10px; }
  .sg-map-search { margin-inline: 10px; }
  .sg-map-fallback { margin: 8px 10px; }
}
@media (max-width: 520px) {
  .sg-map-tabs svg { display: none; }
}
@media (max-width: 389px) {
  .sg-map-count { display: none; }
}
@media (max-height: 479px) {
  :global(.sg-routing-dialog .st-dialog-description) { display: none; }
  :global(.sg-routing-dialog.st-el-dialog .st-dialog-head) { padding-block: 8px; align-items: center; }
}
@media (prefers-reduced-motion: reduce) {
  .sg-map-row, .sg-map-fallback { transition: none; }
}
</style>
