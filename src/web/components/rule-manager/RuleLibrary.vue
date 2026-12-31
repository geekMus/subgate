<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { RuleSetSummary, RuleSummary } from "@shared/types";
import { CircleAlert, Layers, Plus, RefreshCw, Route, Search, SlidersHorizontal, Upload } from "lucide-vue-next";
import { computed, reactive, ref, useTemplateRef, watch } from "vue";
import { TABLE_PAGE_SIZES, useTablePageSize } from "../../tablePageSize";
import EmptyState from "../ui/EmptyState.vue";
import UiButton from "../ui/UiButton.vue";
import UiPageLoading from "../ui/UiPageLoading.vue";
import UiPagination from "../ui/UiPagination.vue";
import UiScrollArea from "../ui/UiScrollArea.vue";
import UiSelect from "../ui/UiSelect.vue";
import RuleTabs from "./RuleTabs.vue";
import { vRuleReveal } from "./ruleMotion";
import RuleLibraryCard from "./RuleLibraryCard.vue";
import RuleSetDialogs from "./RuleSetDialogs.vue";
import {
  blockedRuleSetIds, enabledCount, isRoutingRule, ruleSetBehaviors,
  type LibraryAction, type LibraryItem,
} from "./ruleLibrary";

const props = defineProps<{
  rules: RuleSummary[];
  ruleSets: RuleSetSummary[];
  publicSetIds: ReadonlySet<string>;
  loading: boolean;
  errors: { rules: string; sets: string };
  publicBaseUrl: string;
  inspecting: boolean;
  restoring: boolean;
}>();
const emit = defineEmits<{
  refresh: [];
  createRule: [];
  importRule: [];
  ruleAction: [command: LibraryAction, rule: RuleSummary];
  share: [item: LibraryItem];
  notify: [msg: string, tone?: "ok" | "err"];
}>();
const tab = ref<"rules" | "sets">("rules");
const routing = computed(() => tab.value === "rules");
const setDialogs = useTemplateRef("setDialogs");
const scroller = useTemplateRef("scroller");
const showFilters = ref(false);
const pageSize = useTablePageSize();
const minPageSize = Math.min(...TABLE_PAGE_SIZES);

function initialFilters() {
  return { query: "", kind: "all", visibility: "all", sort: "updated", page: 1 };
}
const filters = reactive({ rules: initialFilters(), sets: initialFilters() });
const current = computed(() => filters[tab.value]);
const items = computed<LibraryItem[]>(() => routing.value ? props.rules : props.ruleSets);
const activeFilters = computed(() =>
  Number(current.value.kind !== "all") + Number(current.value.visibility !== "all") +
  Number(current.value.sort !== "updated"),
);
const kindOptions = computed(() => routing.value ? [
  { value: "all", label: t("rules.allStatuses") },
  { value: "published", label: t("inspection.published") },
  { value: "draft", label: t("inspection.drafts") },
] : [{ value: "all", label: t("rules.allBehaviors") }, ...ruleSetBehaviors()]);
const visibilityOptions = computed(() => {
  const options = [
    { value: "all", label: t("rules.allVisibility") },
    { value: "shared", label: t("rules.linkShared") },
    { value: "private", label: t("rules.linkDisabled") },
  ];
  if (routing.value) {
    options.push(
      { value: "paused", label: t("rules.sharePaused") },
      { value: "listed", label: t("rules.onPublicPage") },
      { value: "unlisted", label: t("rules.offPublicPage") },
    );
  }
  return options;
});
const sortOptions = computed(() => [
  { value: "updated", label: t("admin.lastUpdated") },
  { value: "entries", label: t("rules.mostRuleEntries") },
  { value: "name", label: t("rules.nameZ") },
]);

function isPaused(item: LibraryItem): boolean {
  return item.publicEnabled && blockedRuleSetIds(item, props.publicSetIds).length > 0;
}

function matchesVisibility(item: LibraryItem, visibility: string): boolean {
  switch (visibility) {
    case "shared": return item.publicEnabled && !isPaused(item);
    case "private": return !item.publicEnabled;
    case "paused": return isPaused(item);
    case "listed": return isRoutingRule(item) && item.publicGroups.length > 0;
    case "unlisted": return isRoutingRule(item) && item.publicGroups.length === 0;
    default: return true;
  }
}

const filtered = computed(() => {
  const { query, kind, visibility, sort } = current.value;
  const term = query.trim().toLowerCase();
  const matches = items.value.filter((item) => {
    if (kind !== "all" && kind !== (isRoutingRule(item) ? item.status : item.behavior)) return false;
    if (!matchesVisibility(item, visibility)) return false;
    if (!term) return true;
    const related = isRoutingRule(item)
      ? [item.source.label, item.source.group, item.source.url, ...item.publicGroups, ...item.ruleSetIds]
      : item.referencedBy.flatMap((ref) => [ref.ruleName, ref.ruleId]);
    return [item.id, item.name, item.description, ...related].join(" ").toLowerCase().includes(term);
  });
  const locale = localeTag();
  return matches.sort((a, b) => {
    if (sort === "name") return a.name.localeCompare(b.name, locale);
    const diff = sort === "entries" ? enabledCount(b) - enabledCount(a) : 0;
    return diff || b.updatedAt - a.updatedAt || a.name.localeCompare(b.name, locale);
  });
});
const visibleItems = computed(() => {
  const start = (current.value.page - 1) * pageSize.value;
  return filtered.value.slice(start, start + pageSize.value);
});

for (const key of ["rules", "sets"] as const) {
  watch(() => [filters[key].query, filters[key].kind, filters[key].visibility, filters[key].sort], () => {
    filters[key].page = 1;
    if (tab.value === key) scroller.value?.scrollToTop();
  });
}
watch([tab, () => filtered.value.length], ([, total]) => {
  current.value.page = Math.min(current.value.page, Math.max(1, Math.ceil(total / pageSize.value)));
});
watch([tab, () => current.value.page], () => {
  const list = scroller.value?.element;
  if (list && list.getBoundingClientRect().top < 0) {
    list.scrollIntoView({ block: "start" });
  } else {
    scroller.value?.scrollToTop();
  }
});
watch(pageSize, () => {
  filters.rules.page = 1;
  filters.sets.page = 1;
});

function runAction(command: LibraryAction, item: LibraryItem) {
  if (command === "share") {
    emit("share", item);
  } else if (isRoutingRule(item)) {
    emit("ruleAction", command, item);
  } else if (command === "edit") {
    void setDialogs.value?.openEditById(item.id);
  } else if (command === "reset") {
    setDialogs.value?.requestReset(item);
  } else if (command === "delete") {
    setDialogs.value?.requestDelete(item);
  }
}
</script>

<template>
  <section class="sg-library" :aria-label="t('rules.library')">
    <div class="st-card sg-library-header">
      <div class="sg-library-nav">
        <RuleTabs class="sg-center-tabs" :class="{ 'is-sets': !routing }" :aria-label="t('rules.library')">
          <button
            type="button"
            role="tab"
            class="sg-center-tab"
            :tabindex="routing ? 0 : -1"
            :aria-selected="routing"
            @click="tab = 'rules'"
          >
            <Route class="h-4 w-4" />{{ t("common.routingRules") }}<span>{{ rules.length }}</span>
          </button>
          <button
            type="button"
            role="tab"
            class="sg-center-tab"
            :tabindex="routing ? -1 : 0"
            :aria-selected="!routing"
            @click="tab = 'sets'"
          >
            <Layers class="h-4 w-4" />{{ t("rules.localRuleSets") }}<span>{{ ruleSets.length }}</span>
          </button>
        </RuleTabs>
        <div class="st-page-intro-actions">
          <UiButton size="sm" @click="routing ? emit('importRule') : setDialogs?.openImport()">
            <Upload class="h-4 w-4" />{{ t("ruleHistory.import") }}
          </UiButton>
          <UiButton size="sm" variant="primary" @click="routing ? emit('createRule') : setDialogs?.openCreate()">
            <Plus class="h-4 w-4 shrink-0" />{{ routing ? t("rules.newRule") : t("rules.newRuleSet") }}
          </UiButton>
        </div>
      </div>
      <div class="sg-library-bar">
        <el-input
          v-model="current.query"
          :aria-label="routing ? t('admin.searchRules') : t('rules.searchRuleSets')"
          :placeholder="t('rules.librarySearch')"
          clearable
        >
          <template #prefix><Search class="h-4 w-4" /></template>
        </el-input>
        <UiButton
          class="sg-filters-toggle"
          :aria-label="t('admin.filter')"
          :aria-expanded="showFilters"
          aria-controls="rule-library-filters"
          :variant="activeFilters ? 'soft' : 'quiet'"
          @click="showFilters = !showFilters"
        >
          <SlidersHorizontal class="h-4 w-4" /><span class="sg-filter-text">{{ t("admin.filter") }}</span>
          <span v-if="activeFilters">{{ activeFilters }}</span>
        </UiButton>
        <div id="rule-library-filters" class="st-mobile-reveal" :class="{ 'is-open': showFilters }">
          <div class="st-mobile-reveal__inner">
            <div class="st-mobile-reveal__content">
              <UiSelect
                v-model="current.kind"
                :options="kindOptions"
                :aria-label="routing ? t('rules.filterStatus') : t('rules.ruleSetBehavior')"
              />
              <UiSelect v-model="current.visibility" :options="visibilityOptions" :aria-label="t('rules.filterVisibility')" />
              <UiSelect v-model="current.sort" :options="sortOptions" :aria-label="t('admin.sortOrder')" />
            </div>
          </div>
        </div>
        <UiButton
          class="sg-library-refresh"
          icon-only
          :disabled="loading"
          :title="t('admin.refresh')"
          :aria-label="t('admin.refresh')"
          @click="emit('refresh')"
        >
          <RefreshCw class="h-4 w-4" :class="{ 'animate-spin': loading }" />
        </UiButton>
      </div>
    </div>

    <UiScrollArea ref="scroller" v-rule-reveal="tab" class="sg-library-list" role="tabpanel" :aria-busy="loading">
      <UiPageLoading v-if="loading && !items.length" :label="routing ? t('rules.loadingRules') : t('rules.loadingRuleSets')" />
      <EmptyState v-else-if="errors[tab]" :icon="CircleAlert" :title="t('rules.failedLoadRules')" :description="errors[tab]">
        <template #action><UiButton @click="emit('refresh')">{{ t("common.reload") }}</UiButton></template>
      </EmptyState>
      <EmptyState
        v-else-if="!items.length"
        :icon="routing ? Route : Layers"
        :title="routing ? t('rules.noRulesYet') : t('rules.noRuleSetsYet')"
        :description="routing ? t('rules.useImportRuleAboveImportProject') : t('rules.noRuleSetsHint')"
      />
      <EmptyState v-else-if="!filtered.length" :icon="Search" :title="t('rules.noMatches')">
        <template #action>
          <UiButton @click="filters[tab] = initialFilters()">{{ t("admin.resetFilters") }}</UiButton>
        </template>
      </EmptyState>
      <template v-else>
        <RuleLibraryCard
          v-for="item in visibleItems"
          :key="tab + ':' + item.id"
          :item="item"
          :public-base-url="publicBaseUrl"
          :paused="isPaused(item)"
          :inspecting="inspecting"
          :restoring="restoring"
          @action="runAction($event, item)"
          @copy-error="emit('notify', t('common.copyFailed'), 'err')"
        />
      </template>
    </UiScrollArea>
    <UiPagination
      v-if="filtered.length > minPageSize"
      v-model:page="current.page"
      v-model:page-size="pageSize"
      class="st-card sg-library-pagination"
      :total="filtered.length"
    />
    <RuleSetDialogs
      ref="setDialogs"
      @changed="emit('refresh')"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />
  </section>
</template>

<style scoped>
.sg-library {
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  gap: 12px;
  min-height: 0;
}
.sg-library-header,
.sg-library-pagination {
  flex: none;
}
.sg-library-header {
  container-type: inline-size;
}
.sg-library-nav {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 16px;
  border-bottom: 1px solid var(--st-line);
}
.sg-center-tabs {
  flex: 0 1 320px;
}
.sg-center-tabs.is-sets {
  --tab-color: var(--st-violet);
}
.sg-center-tabs .sg-center-tab {
  min-height: 32px;
  gap: 7px;
  font-size: 13px;
}
.sg-center-tab span {
  min-width: 21px;
  padding-inline: 5px;
  color: var(--st-ink-3);
  background: var(--st-bg-sink);
  border-radius: 5px;
  font-size: 11px;
  line-height: 18px;
  font-variant-numeric: tabular-nums;
  transition: background-color var(--st-t), color var(--st-t);
}
.sg-center-tab[aria-selected="true"] span {
  background: color-mix(in srgb, var(--tab-color) 10%, transparent);
  color: var(--tab-color);
}
.sg-library-bar {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 136px 158px 152px auto;
  align-items: center;
  gap: 8px;
  padding: 10px 16px;
}
.sg-library-bar :deep(.el-select),
.sg-library-bar :deep(.el-input) {
  min-width: 0;
}
.sg-library-header .sg-library-refresh {
  width: 36px;
  min-width: 36px;
  padding: 0;
}
.sg-library-list {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.sg-library-list.st-scroll-area {
  scrollbar-gutter: auto;
}
.sg-library-list > * {
  flex: none;
}
.sg-library-pagination {
  padding: 10px 14px;
}
@media (min-width: 640px) {
  .sg-library-bar .sg-filters-toggle {
    display: none;
  }
  @container (max-width: 690px) {
    .sg-library-bar {
      grid-template-columns: minmax(0, 1fr) auto;
    }
    .sg-library-bar .st-mobile-reveal {
      grid-row: 2;
      grid-column: 1 / -1;
      display: block;
    }
    .sg-library-bar .st-mobile-reveal__content {
      display: grid;
      grid-template-columns: repeat(3, minmax(0, 1fr));
      padding-top: 0;
    }
  }
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-library-header .sg-center-tab,
  .sg-library-header :deep(.el-button),
  .sg-library-header :deep(.el-input__wrapper),
  .sg-library-header :deep(.el-select__wrapper) {
    min-height: 36px;
  }
}
@media (max-height: 559px), (max-width: 639px) {
  .sg-library,
  .sg-library-list.st-scroll-area {
    flex: none;
    overflow: visible;
  }
}
@media (max-width: 639px) {
  .sg-library,
  .sg-library-list {
    gap: 8px;
  }
  .sg-library-header {
    border-radius: 12px;
  }
  .sg-library-nav {
    flex-direction: column;
    align-items: stretch;
    gap: 10px;
    padding: 10px 12px 0;
    border: none;
  }
  .sg-center-tabs { flex: none; }
  .sg-center-tabs .sg-center-tab { gap: 5px; }
  .st-page-intro-actions {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.4fr);
  }
  .sg-library-bar {
    padding: 8px 12px 10px;
    grid-template-columns: minmax(0, 1fr) auto auto;
    row-gap: 0;
  }
  .sg-library-bar .sg-filters-toggle {
    min-width: 38px;
    padding: 0 9px;
  }
  .sg-library-bar .st-mobile-reveal {
    grid-column: 1 / -1;
    grid-row: 2;
  }
  .sg-library-bar .st-mobile-reveal__content {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 154px), 1fr));
  }
  .st-mobile-reveal__content :deep(.el-select:last-child) {
    grid-column: 1 / -1;
  }
  .sg-library-pagination {
    padding-inline: 10px;
  }
}
@media (max-width: 359px) {
  .sg-filter-text {
    display: none;
  }
  .st-page-intro-actions :deep(.el-button) {
    padding-inline: 8px;
  }
  .sg-center-tabs .sg-center-tab {
    font-size: 12px;
    gap: 4px;
  }
  .sg-center-tab svg,
  .st-page-intro-actions :deep(svg) {
    display: none;
  }
}
</style>
