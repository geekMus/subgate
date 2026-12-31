<script setup lang="ts">
import { locale, t } from "@shared/i18n";
import type {
  ReleaseNoteItem,
  VersionNotesMode,
  VersionNotesResponse,
} from "@shared/types";
import {
  AlertTriangle,
  ExternalLink,
  Layers,
  List,
  RefreshCw,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { api } from "../api";
import { formatTime } from "../format";
import { formatVersionLabel } from "../project";
import {
  DEFAULT_REPO_URL,
  mergeReleaseNotes,
  normalizeRepoUrl,
  parseSingleRelease,
  sanitizeHttpUrl,
  type MarkdownTableBlock,
  type ReleaseAreaKey,
  type ReleaseGroupKey,
} from "../utils/releaseNotes";
import ReleaseInlineTokens from "./ReleaseInlineTokens.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect, { type SelectOption } from "./ui/UiSelect.vue";

type RangeKey = "pending" | "since_last" | "recent_10" | "recent_20";
type ViewMode = "merged" | "timeline";

const props = withDefaults(
  defineProps<{
    open: boolean;
    currentVersion?: string | null;
    latestVersion?: string | null;
    updateAvailable?: boolean;
    upgradedFrom?: string | null;
    initialMode?: VersionNotesMode | null;
    fallbackNotes?: string | null;
    fallbackTitle?: string | null;
    fallbackUrl?: string | null;
    repoUrl?: string;
  }>(),
  {
    currentVersion: null,
    latestVersion: null,
    updateAvailable: false,
    upgradedFrom: null,
    initialMode: null,
    fallbackNotes: null,
    fallbackTitle: null,
    fallbackUrl: null,
    repoUrl: DEFAULT_REPO_URL,
  },
);

const emit = defineEmits<{
  "update:open": [open: boolean];
  loaded: [payload: VersionNotesResponse];
}>();

const activeRange = ref<RangeKey>("recent_10");
const viewMode = ref<ViewMode>("merged");
const loading = ref(false);
const loadError = ref("");
const response = ref<VersionNotesResponse | null>(null);
const scrollContainerRef = ref<HTMLElement | null>(null);
const activeOutlineId = ref("");
const lastSinceLastFrom = ref<string | null>(null);

let requestSeq = 0;
let scrollRafId: number | null = null;

const safeRepoUrl = computed(() => normalizeRepoUrl(props.repoUrl));
const releasesPageUrl = computed(() => `${safeRepoUrl.value}/releases`);

const showSinceLastOption = computed(
  () =>
    Boolean(props.upgradedFrom) ||
    Boolean(lastSinceLastFrom.value) ||
    props.initialMode === "since_last",
);

const rangeSelectOptions = computed<SelectOption[]>(() => {
  const list: SelectOption[] = [];
  if (props.updateAvailable) {
    list.push({ value: "pending", label: t("shell.notesPendingChanges") });
  }
  if (showSinceLastOption.value) {
    list.push({ value: "since_last", label: t("shell.notesThisUpgrade") });
  }
  list.push({ value: "recent_10", label: t("shell.notesRecentTen") });
  list.push({ value: "recent_20", label: t("shell.notesRecentTwenty") });
  return list;
});

function pickDefaultRange(): RangeKey {
  if (props.initialMode === "since_last") return "since_last";
  if (props.initialMode === "pending" && props.updateAvailable) return "pending";
  if (props.initialMode === "recent") return "recent_10";
  if (props.updateAvailable) return "pending";
  if (props.upgradedFrom) return "since_last";
  return "recent_10";
}

function groupLabel(key: ReleaseGroupKey, rawTitle: string): string {
  switch (key) {
    case "breaking":
      return t("shell.notesGroupBreaking");
    case "feature":
      return t("shell.notesGroupFeature");
    case "perf":
      return t("shell.notesGroupPerf");
    case "fix":
      return t("shell.notesGroupFix");
    case "improvement":
      return t("shell.notesGroupImprovement");
    default:
      return rawTitle || t("shell.notesGroupOther");
  }
}

function areaLabel(key: ReleaseAreaKey, rawName: string): string {
  switch (key) {
    case "aggregation":
      return t("shell.notesAreaAggregation");
    case "rules":
      return t("shell.ruleManagement");
    case "backends":
      return t("shell.notesAreaBackends");
    case "public":
      return t("shell.notesAreaPublic");
    case "security":
      return t("shell.notesAreaSecurity");
    case "network":
      return t("shell.notesAreaNetwork");
    case "ops":
      return t("shell.notesAreaOps");
    case "ui":
      return t("shell.notesAreaUi");
    default:
      return rawName || t("common.other");
  }
}

const rawReleases = computed<ReleaseNoteItem[]>(() => response.value?.releases ?? []);

const fallbackRelease = computed<ReleaseNoteItem | null>(() => {
  const notes = props.fallbackNotes?.trim();
  if (!notes) return null;
  return {
    version: props.latestVersion || props.currentVersion || "latest",
    title: props.fallbackTitle?.trim() || t("shell.releaseNotes"),
    notes,
    url: sanitizeHttpUrl(props.fallbackUrl ?? "") ?? releasesPageUrl.value,
    publishedAt: null,
    pending: Boolean(props.updateAvailable),
    hasBreaking: false,
  };
});

const displayReleases = computed<ReleaseNoteItem[]>(() => {
  if (rawReleases.value.length > 0) return rawReleases.value;
  if (!loading.value && activeRange.value === "pending" && fallbackRelease.value) {
    return [fallbackRelease.value];
  }
  return [];
});

const isUsingFallback = computed(
  () =>
    rawReleases.value.length === 0 &&
    displayReleases.value.length > 0 &&
    Boolean(fallbackRelease.value),
);

const merged = computed(() =>
  mergeReleaseNotes(
    displayReleases.value,
    isUsingFallback.value ? 1 : response.value?.total,
    safeRepoUrl.value,
  ),
);

const timelineReleases = computed(() =>
  displayReleases.value.map((item) => parseSingleRelease(item, safeRepoUrl.value)),
);

const showViewToggle = computed(() => displayReleases.value.length > 1);
const effectiveView = computed<ViewMode>(() =>
  displayReleases.value.length > 1 ? viewMode.value : "timeline",
);

const showOutline = computed(
  () =>
    effectiveView.value === "merged" &&
    merged.value.outlineCount >= 5 &&
    merged.value.totalItems >= 10,
);

const outlineItems = computed(() => {
  const items: { id: string; label: string; count: number; sub: boolean; key: ReleaseGroupKey | "" }[] = [];
  for (const section of merged.value.sections) {
    items.push({
      id: section.id,
      label: groupLabel(section.key, section.rawTitle),
      count: section.count,
      sub: false,
      key: section.key,
    });
    if (section.hasExplicitAreas) {
      for (const area of section.areas) {
        items.push({
          id: area.id,
          label: areaLabel(area.key, area.rawName),
          count: area.items.length,
          sub: true,
          key: "",
        });
      }
    }
  }
  return items;
});

const dialogTitle = computed(() => {
  if (activeRange.value === "pending" && props.updateAvailable) {
    return t("shell.notesPendingChanges");
  }
  if (activeRange.value === "since_last") {
    return t("shell.notesThisUpgrade");
  }
  return t("shell.recentChangelogTitle");
});

const spanText = computed(() => {
  const { from, to, shownCount, totalCount } = merged.value.span;
  if (shownCount <= 1) {
    if (totalCount > 1) return t("shell.notesSingleRelease", { count: totalCount });
    const only = displayReleases.value[0];
    if (!only) return "";
    const ver = formatVersionLabel(only.version);
    const date = formatPublishedAt(only.publishedAt);
    return date ? `${ver} · ${date}` : ver;
  }
  const fromLabel = formatVersionLabel(from);
  const toLabel = formatVersionLabel(to);
  if (totalCount > shownCount) {
    return t("shell.notesSpanTruncated", {
      count: totalCount,
      shown: shownCount,
      from: fromLabel,
      to: toLabel,
    });
  }
  return t("shell.notesSpanReleases", {
    count: shownCount,
    from: fromLabel,
    to: toLabel,
  });
});

const dialogSubtitle = computed(() => spanText.value || t("shell.changelogDialogSubtitle"));

function tableAlignClass(table: MarkdownTableBlock, colIndex: number): string {
  const align = table.align[colIndex];
  if (align === "right") return "is-right";
  if (align === "center") return "is-center";
  return "";
}

function formatPublishedAt(raw: string | null): string {
  if (!raw) return "";
  const ms = Date.parse(raw);
  return Number.isFinite(ms) ? formatTime(ms) : raw;
}

function updateActiveOutlineFromScroll(): void {
  if (!showOutline.value) return;
  const container = scrollContainerRef.value;
  if (!container) return;
  const anchors = [...container.querySelectorAll<HTMLElement>("[data-rn-id]")];
  if (anchors.length === 0) return;

  const atBottom =
    container.scrollHeight > container.clientHeight + 2 &&
    container.scrollTop + container.clientHeight >= container.scrollHeight - 12;
  if (atBottom) {
    activeOutlineId.value = anchors[anchors.length - 1]?.dataset.rnId ?? activeOutlineId.value;
    return;
  }

  const threshold = container.getBoundingClientRect().top + 36;
  let current = anchors[0]?.dataset.rnId ?? "";
  for (const el of anchors) {
    if (el.getBoundingClientRect().top <= threshold) {
      current = el.dataset.rnId ?? current;
    } else {
      break;
    }
  }
  if (current) activeOutlineId.value = current;
}

function handleScroll(): void {
  if (!showOutline.value) return;
  if (scrollRafId !== null) return;
  scrollRafId = window.requestAnimationFrame(() => {
    scrollRafId = null;
    updateActiveOutlineFromScroll();
  });
}

async function loadNotes(refresh = false): Promise<void> {
  if (!props.open) return;
  const seq = ++requestSeq;
  loading.value = true;
  loadError.value = "";
  const range = activeRange.value;
  const params =
    range === "pending"
      ? { mode: "pending" as const, limit: 20, lang: locale.value, refresh }
      : range === "since_last"
        ? {
            mode: "since_last" as const,
            from: props.upgradedFrom || lastSinceLastFrom.value || undefined,
            limit: 20,
            lang: locale.value,
            refresh,
          }
        : {
            mode: "recent" as const,
            limit: range === "recent_20" ? 20 : 10,
            lang: locale.value,
            refresh,
          };

  try {
    const data = await api.getVersionNotes(params);
    if (seq !== requestSeq) return;
    response.value = data;
    if (!data.ok && data.releases.length === 0 && data.error) {
      loadError.value = data.error;
    }
    await nextTick();
    if (scrollContainerRef.value) scrollContainerRef.value.scrollTop = 0;
    activeOutlineId.value = outlineItems.value[0]?.id ?? "";
    emit("loaded", data);
  } catch (err) {
    if (seq !== requestSeq) return;
    loadError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    if (seq === requestSeq) loading.value = false;
  }
}

function handleRangeChange(value: string): void {
  const key = value as RangeKey;
  if (activeRange.value === key && response.value) return;
  activeRange.value = key;
  void loadNotes(false);
}

function jumpToAnchor(id: string): void {
  const container = scrollContainerRef.value;
  if (!container) return;
  const target = container.querySelector<HTMLElement>(`[data-rn-id="${id}"]`);
  if (!target) return;
  activeOutlineId.value = id;
  const prefersReduced =
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const top =
    container.scrollTop +
    target.getBoundingClientRect().top -
    container.getBoundingClientRect().top -
    12;
  container.scrollTo({ top: Math.max(0, top), behavior: prefersReduced ? "auto" : "smooth" });
}

watch(
  () => [props.open, props.initialMode, props.updateAvailable, props.upgradedFrom] as const,
  ([isOpen, , , upgradedFrom], prev) => {
    if (!isOpen) return;
    if (upgradedFrom) lastSinceLastFrom.value = upgradedFrom;
    const prevOpen = prev?.[0] ?? false;
    const prevMode = prev?.[1];
    if (!prevOpen || prevMode !== props.initialMode) {
      activeRange.value = pickDefaultRange();
      void loadNotes(false);
      return;
    }
    if (!rangeSelectOptions.value.some((item) => item.value === activeRange.value)) {
      activeRange.value = pickDefaultRange();
      void loadNotes(false);
    }
  },
  { immediate: true },
);

watch(
  () => locale.value,
  () => {
    if (props.open) void loadNotes(false);
  },
);

watch(
  () => effectiveView.value,
  async () => {
    await nextTick();
    activeOutlineId.value = outlineItems.value[0]?.id ?? "";
  },
);

onBeforeUnmount(() => {
  if (scrollRafId !== null) {
    window.cancelAnimationFrame(scrollRafId);
    scrollRafId = null;
  }
});
</script>

<template>
  <UiDialog
    :open="open"
    :title="dialogTitle"
    :description="dialogSubtitle"
    size="lg"
    fill-height
    dialog-class="st-rn-dialog"
    @update:open="emit('update:open', $event)"
  >
    <template #header-actions>
      <el-button
        class="st-el-icon-btn st-rn-head-icon-btn"
        :disabled="loading"
        :title="t('shell.notesRefresh')"
        :aria-label="t('shell.notesRefresh')"
        @click="loadNotes(true)"
      >
        <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" aria-hidden="true" />
      </el-button>
      <a
        class="st-el-icon-btn st-rn-head-icon-btn is-anchor"
        :href="releasesPageUrl"
        target="_blank"
        rel="noopener noreferrer"
        :title="t('shell.notesViewOnGitHub')"
        :aria-label="t('shell.notesViewOnGitHub')"
      >
        <ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
      </a>
    </template>

    <div class="st-rn-shell">
      <div class="st-rn-toolbar">
        <div class="st-rn-range-wrap">
          <UiSelect
            :model-value="activeRange"
            :options="rangeSelectOptions"
            :aria-label="t('shell.releaseNotes')"
            @update:model-value="handleRangeChange"
          />
        </div>

        <div v-if="showViewToggle" class="st-rn-view-switch" role="group">
          <button
            type="button"
            class="st-rn-seg-btn"
            :class="{ 'is-active': effectiveView === 'merged' }"
            :aria-pressed="effectiveView === 'merged'"
            @click="viewMode = 'merged'"
          >
            <Layers class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{{ t("shell.notesMergedView") }}</span>
          </button>
          <button
            type="button"
            class="st-rn-seg-btn"
            :class="{ 'is-active': effectiveView === 'timeline' }"
            :aria-pressed="effectiveView === 'timeline'"
            @click="viewMode = 'timeline'"
          >
            <List class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{{ t("shell.notesTimelineView") }}</span>
          </button>
        </div>
      </div>

      <div v-if="response?.stale && response.error" class="st-rn-stale" role="status">
        <AlertTriangle class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        <span>{{ t("shell.notesStaleHint", { error: response.error }) }}</span>
      </div>

      <div v-if="loading && displayReleases.length === 0" class="st-rn-state">
        <RefreshCw class="h-4 w-4 animate-spin shrink-0" aria-hidden="true" />
        <span>{{ t("shell.notesLoading") }}</span>
      </div>

      <div v-else-if="loadError && displayReleases.length === 0" class="st-rn-state is-error">
        <p class="st-rn-state-text">{{ t("shell.notesLoadFailed", { error: loadError }) }}</p>
        <div class="st-rn-state-actions">
          <UiButton variant="quiet" size="sm" @click="loadNotes(true)">
            <RefreshCw class="h-3.5 w-3.5" aria-hidden="true" />
            {{ t("common.reload") }}
          </UiButton>
          <a class="st-rn-text-link" :href="releasesPageUrl" target="_blank" rel="noopener noreferrer">
            <span>{{ t("shell.notesViewOnGitHub") }}</span>
            <ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
          </a>
        </div>
      </div>

      <div v-else-if="displayReleases.length === 0" class="st-rn-state">
        <p class="st-rn-state-text">{{ t("shell.notesEmpty") }}</p>
        <div class="st-rn-state-actions">
          <UiButton
            v-if="activeRange !== 'recent_10'"
            variant="quiet"
            size="sm"
            @click="handleRangeChange('recent_10')"
          >
            {{ t("shell.notesSwitchRecent") }}
          </UiButton>
          <a class="st-rn-text-link" :href="releasesPageUrl" target="_blank" rel="noopener noreferrer">
            <span>{{ t("shell.notesViewOnGitHub") }}</span>
            <ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
          </a>
        </div>
      </div>

      <div v-else class="st-rn-body-wrap" :class="{ 'has-outline': showOutline }">
        <nav v-if="showOutline" class="st-rn-outline" :aria-label="t('shell.notesOutlineTitle')">
          <p class="st-rn-outline-heading">{{ t("shell.notesOutlineTitle") }}</p>
          <button
            v-for="item in outlineItems"
            :key="item.id"
            type="button"
            class="st-rn-outline-btn"
            :class="{
              'is-sub': item.sub,
              'is-active': activeOutlineId === item.id,
              'is-breaking': item.key === 'breaking',
            }"
            @click="jumpToAnchor(item.id)"
          >
            <span class="st-rn-outline-label">{{ item.label }}</span>
            <span class="st-rn-outline-count mono">{{ item.count }}</span>
          </button>
        </nav>

        <div ref="scrollContainerRef" class="st-rn-scroll" @scroll="handleScroll">
          <template v-if="effectiveView === 'merged'">
            <section
              v-for="section in merged.sections"
              :key="section.id"
              :data-rn-id="section.id"
              class="st-rn-section"
              :class="[`is-${section.key}`, { 'is-breaking': section.key === 'breaking' }]"
            >
              <h3 class="st-rn-group-title">
                <span class="st-rn-group-dot" :class="`is-${section.key}`" aria-hidden="true" />
                <span>{{ groupLabel(section.key, section.rawTitle) }}</span>
                <span class="st-rn-group-count mono">{{ section.count }}</span>
              </h3>

              <div
                v-for="area in section.areas"
                :key="area.id"
                :data-rn-id="area.id"
                class="st-rn-area"
              >
                <h4 v-if="section.hasExplicitAreas" class="st-rn-area-title">
                  {{ areaLabel(area.key, area.rawName) }}
                </h4>
                <ul class="st-rn-list">
                  <li
                    v-for="entry in area.items"
                    :key="entry.key"
                    class="st-rn-item"
                    :class="{ 'is-table-only': entry.aloneTable }"
                  >
                    <template v-if="!entry.aloneTable">
                      <span class="st-rn-item-text">
                        <ReleaseInlineTokens :tokens="entry.tokens" />
                      </span>
                      <span v-if="displayReleases.length > 1" class="st-rn-ver-meta mono">
                        {{ formatVersionLabel(entry.version) }}
                      </span>
                    </template>
                    <div v-if="entry.table" class="st-rn-table-wrap">
                      <table class="st-rn-table">
                        <thead>
                          <tr>
                            <th
                              v-for="(headCell, cIdx) in entry.table.headers"
                              :key="cIdx"
                              :class="tableAlignClass(entry.table, cIdx)"
                            >
                              <ReleaseInlineTokens :tokens="headCell" />
                            </th>
                          </tr>
                        </thead>
                        <tbody>
                          <tr v-for="(row, rIdx) in entry.table.rows" :key="rIdx">
                            <td
                              v-for="(cell, cIdx) in row"
                              :key="cIdx"
                              :class="tableAlignClass(entry.table, cIdx)"
                            >
                              <ReleaseInlineTokens :tokens="cell" />
                            </td>
                          </tr>
                        </tbody>
                      </table>
                    </div>
                    <span v-if="entry.aloneTable && displayReleases.length > 1" class="st-rn-ver-meta mono">
                      {{ formatVersionLabel(entry.version) }}
                    </span>
                  </li>
                </ul>
              </div>
            </section>
          </template>

          <div v-else class="st-rn-timeline">
            <article
              v-for="rel in timelineReleases"
              :key="rel.version"
              class="st-rn-release"
              :class="{ 'is-pending': rel.pending, 'is-breaking': rel.hasBreaking }"
            >
              <span class="st-rn-release-dot" aria-hidden="true" />
              <header class="st-rn-release-head">
                <div class="st-rn-release-title-row">
                  <span class="st-rn-release-ver mono">{{ formatVersionLabel(rel.version) }}</span>
                  <span v-if="rel.pending" class="st-rn-status-tag is-pending">{{ t("shell.notesNotInstalled") }}</span>
                  <span v-if="rel.hasBreaking" class="st-rn-status-tag is-breaking">{{ t("shell.notesBreakingBadge") }}</span>
                </div>
                <div class="st-rn-release-meta">
                  <span v-if="rel.publishedAt" class="st-rn-date">{{ formatPublishedAt(rel.publishedAt) }}</span>
                  <a
                    v-if="rel.url"
                    class="st-rn-release-link"
                    :href="rel.url"
                    target="_blank"
                    rel="noopener noreferrer"
                  >
                    <span>GitHub</span>
                    <ExternalLink class="h-3 w-3 shrink-0" aria-hidden="true" />
                  </a>
                </div>
              </header>

              <template v-if="rel.hasStructuredSections">
                <section
                  v-for="section in rel.sections"
                  :key="section.id"
                  class="st-rn-section is-compact"
                  :class="[`is-${section.key}`, { 'is-breaking': section.key === 'breaking' }]"
                >
                  <h3 class="st-rn-group-title">
                    <span class="st-rn-group-dot" :class="`is-${section.key}`" aria-hidden="true" />
                    <span>{{ groupLabel(section.key, section.rawTitle) }}</span>
                    <span class="st-rn-group-count mono">{{ section.count }}</span>
                  </h3>
                  <div v-for="area in section.areas" :key="area.id" class="st-rn-area">
                    <h4 v-if="section.hasExplicitAreas" class="st-rn-area-title">
                      {{ areaLabel(area.key, area.rawName) }}
                    </h4>
                    <ul class="st-rn-list">
                      <li
                        v-for="entry in area.items"
                        :key="entry.key"
                        class="st-rn-item"
                        :class="{ 'is-table-only': entry.aloneTable }"
                      >
                        <span v-if="!entry.aloneTable" class="st-rn-item-text">
                          <ReleaseInlineTokens :tokens="entry.tokens" />
                        </span>
                        <div v-if="entry.table" class="st-rn-table-wrap">
                          <table class="st-rn-table">
                            <thead>
                              <tr>
                                <th
                                  v-for="(headCell, cIdx) in entry.table.headers"
                                  :key="cIdx"
                                  :class="tableAlignClass(entry.table, cIdx)"
                                >
                                  <ReleaseInlineTokens :tokens="headCell" />
                                </th>
                              </tr>
                            </thead>
                            <tbody>
                              <tr v-for="(row, rIdx) in entry.table.rows" :key="rIdx">
                                <td
                                  v-for="(cell, cIdx) in row"
                                  :key="cIdx"
                                  :class="tableAlignClass(entry.table, cIdx)"
                                >
                                  <ReleaseInlineTokens :tokens="cell" />
                                </td>
                              </tr>
                            </tbody>
                          </table>
                        </div>
                      </li>
                    </ul>
                  </div>
                </section>
              </template>

              <div v-else class="st-rn-fallback-blocks">
                <template v-for="(block, bIdx) in rel.fallbackBlocks" :key="bIdx">
                  <h3 v-if="block.type === 'heading'" class="st-rn-group-title">{{ block.text }}</h3>
                  <ul v-else-if="block.type === 'list'" class="st-rn-list">
                    <li v-for="(item, lIdx) in block.items" :key="lIdx" class="st-rn-item">
                      <span class="st-rn-item-text"><ReleaseInlineTokens :tokens="item.tokens" /></span>
                    </li>
                  </ul>
                  <div v-else-if="block.type === 'table'" class="st-rn-table-wrap">
                    <table class="st-rn-table">
                      <thead>
                        <tr>
                          <th
                            v-for="(headCell, cIdx) in block.headers"
                            :key="cIdx"
                            :class="tableAlignClass(block, cIdx)"
                          >
                            <ReleaseInlineTokens :tokens="headCell" />
                          </th>
                        </tr>
                      </thead>
                      <tbody>
                        <tr v-for="(row, rIdx) in block.rows" :key="rIdx">
                          <td
                            v-for="(cell, cIdx) in row"
                            :key="cIdx"
                            :class="tableAlignClass(block, cIdx)"
                          >
                            <ReleaseInlineTokens :tokens="cell" />
                          </td>
                        </tr>
                      </tbody>
                    </table>
                  </div>
                  <p v-else class="st-rn-paragraph">
                    <ReleaseInlineTokens :tokens="block.tokens" />
                  </p>
                </template>
              </div>
            </article>
          </div>
        </div>
      </div>
    </div>
  </UiDialog>
</template>

<style scoped>
:global(.st-rn-dialog .st-dialog-head) {
  padding-bottom: 12px;
}

:global(.st-rn-dialog .st-dialog-body) {
  padding: 0;
}

.st-rn-head-icon-btn {
  width: 28px;
  height: 28px;
  display: inline-grid;
  place-items: center;
  border-radius: 7px;
  color: var(--st-ink-2);
  text-decoration: none;
}

.st-rn-head-icon-btn.is-anchor:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.st-rn-shell {
  display: flex;
  flex-direction: column;
  flex: 1 1 auto;
  min-height: 0;
}

.st-rn-toolbar {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 18px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
}

.st-rn-range-wrap {
  width: 176px;
  max-width: 100%;
  min-width: 0;
}

.st-rn-view-switch {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border-radius: 8px;
  background: var(--st-bg-soft);
  flex: none;
}

.st-rn-seg-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 12px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: background-color 140ms ease, color 140ms ease;
}

.st-rn-seg-btn:hover {
  color: var(--st-ink);
}

.st-rn-seg-btn.is-active {
  background: var(--st-bg);
  color: var(--st-ink);
  box-shadow: var(--st-shadow-1);
}

.st-rn-stale {
  display: flex;
  flex: none;
  align-items: center;
  gap: 7px;
  padding: 8px 18px;
  border-bottom: 1px solid color-mix(in srgb, var(--st-warn) 22%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn) 7%, var(--st-bg));
  color: var(--st-warn);
  font-size: 12px;
  line-height: 1.45;
}

.st-rn-state {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  min-height: 200px;
  padding: 28px 20px;
  color: var(--st-ink-3);
  font-size: 13px;
  text-align: center;
}

.st-rn-state.is-error {
  color: var(--st-danger);
}

.st-rn-state-text {
  margin: 0;
  max-width: 420px;
  line-height: 1.55;
}

.st-rn-state-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: center;
  gap: 12px;
}

.st-rn-text-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--st-brand-text);
  font-size: 12.5px;
  font-weight: 500;
  text-decoration: none;
}

.st-rn-text-link:hover {
  text-decoration: underline;
}

.st-rn-body-wrap {
  display: flex;
  flex: 1 1 auto;
  min-height: 0;
  min-width: 0;
}

.st-rn-outline {
  display: none;
}

.st-rn-scroll {
  flex: 1 1 auto;
  min-width: 0;
  padding: 18px 22px 24px;
}

@media (min-width: 640px) and (min-height: 580px) {
  .st-rn-scroll {
    min-height: 0;
    overflow-y: auto;
  }
}

@media (min-width: 820px) {
  .st-rn-body-wrap.has-outline .st-rn-outline {
    display: flex;
    flex: none;
    flex-direction: column;
    gap: 2px;
    width: 172px;
    min-height: 0;
    padding: 16px 10px 20px 14px;
    border-right: 1px solid var(--st-line);
    overflow-y: auto;
  }
}

.st-rn-outline-heading {
  margin: 0 0 8px;
  padding: 0 8px;
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.04em;
}

.st-rn-outline-btn {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  width: 100%;
  padding: 5px 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 500;
  line-height: 1.35;
  text-align: left;
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}

.st-rn-outline-btn.is-sub {
  padding-left: 16px;
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 400;
}

.st-rn-outline-btn.is-breaking {
  color: var(--st-warn);
}

.st-rn-outline-btn:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.st-rn-outline-btn.is-active {
  background: color-mix(in srgb, var(--st-brand) 8%, transparent);
  color: var(--st-brand-text);
  font-weight: 600;
}

.st-rn-outline-btn.is-active::before {
  content: "";
  position: absolute;
  left: 0;
  top: 5px;
  bottom: 5px;
  width: 2px;
  border-radius: 999px;
  background: var(--st-brand);
}

.st-rn-outline-btn.is-breaking.is-active {
  background: color-mix(in srgb, var(--st-warn) 10%, transparent);
  color: var(--st-warn);
}

.st-rn-outline-btn.is-breaking.is-active::before {
  background: var(--st-warn);
}

.st-rn-outline-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-rn-outline-count {
  flex: none;
  color: var(--st-ink-3);
  font-size: 11px;
  opacity: 0.78;
  font-variant-numeric: tabular-nums;
}

/* 文档级排版：除破坏性变更外不使用四周边框卡片 */
.st-rn-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.st-rn-section + .st-rn-section {
  margin-top: 20px;
  padding-top: 18px;
  border-top: 1px solid var(--st-line);
}

.st-rn-section.is-compact {
  gap: 8px;
}

.st-rn-section.is-compact + .st-rn-section.is-compact {
  margin-top: 14px;
  padding-top: 12px;
}

.st-rn-section.is-breaking {
  padding: 12px 14px 13px;
  border-top: 0;
  border-left: 3px solid var(--st-warn);
  border-radius: 0 8px 8px 0;
  background: color-mix(in srgb, var(--st-warn) 8%, var(--st-bg));
}

.st-rn-section.is-breaking + .st-rn-section {
  border-top: 0;
  padding-top: 0;
  margin-top: 20px;
}

.st-rn-group-title {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  color: var(--st-ink);
  font-size: 13.5px;
  font-weight: 650;
  line-height: 1.4;
}

.st-rn-section.is-breaking .st-rn-group-title {
  color: var(--st-warn);
}

.st-rn-group-dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  flex: none;
  background: var(--st-ink-3);
}

.st-rn-group-dot.is-breaking {
  background: var(--st-warn);
}

.st-rn-group-dot.is-feature {
  background: var(--st-ok);
}

.st-rn-group-dot.is-perf {
  background: var(--st-brand);
}

.st-rn-group-dot.is-fix {
  background: var(--st-danger);
}

.st-rn-group-dot.is-improvement {
  background: var(--st-ink-3);
}

.st-rn-group-count {
  color: var(--st-ink-3);
  font-size: 12px;
  font-weight: 400;
  opacity: 0.78;
  font-variant-numeric: tabular-nums;
}

.st-rn-area {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.st-rn-area + .st-rn-area {
  margin-top: 8px;
}

.st-rn-area-title {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.35;
}

.st-rn-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.st-rn-item {
  position: relative;
  padding-left: 14px;
  color: var(--st-ink-2);
  font-size: 13.5px;
  line-height: 1.62;
  overflow-wrap: anywhere;
}

.st-rn-item::before {
  content: "";
  position: absolute;
  left: 2px;
  top: 0.66em;
  width: 4.5px;
  height: 4.5px;
  border-radius: 999px;
  background: var(--st-ink-3);
  opacity: 0.58;
}

.st-rn-section.is-breaking .st-rn-item::before {
  background: var(--st-warn);
  opacity: 0.85;
}

.st-rn-item.is-table-only {
  padding-left: 0;
}

.st-rn-item.is-table-only::before {
  display: none;
}

.st-rn-ver-meta {
  display: inline;
  margin-left: 8px;
  color: var(--st-ink-3);
  font-size: 11px;
  opacity: 0.72;
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}

/* 按版本时间线视图 */
.st-rn-timeline {
  display: flex;
  flex-direction: column;
  gap: 24px;
  margin-left: 4px;
  padding-left: 18px;
  border-left: 1px solid var(--st-line);
}

.st-rn-release {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.st-rn-release-dot {
  position: absolute;
  left: -22.5px;
  top: 6px;
  width: 8px;
  height: 8px;
  border: 2px solid var(--st-line-2);
  border-radius: 999px;
  background: var(--st-bg);
}

.st-rn-release.is-pending .st-rn-release-dot {
  border-color: var(--st-brand);
  background: var(--st-brand);
}

.st-rn-release.is-breaking .st-rn-release-dot {
  border-color: var(--st-warn);
  background: var(--st-warn);
}

.st-rn-release-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 6px 12px;
}

.st-rn-release-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 8px;
}

.st-rn-release-ver {
  color: var(--st-ink);
  font-size: 15px;
  font-weight: 700;
  letter-spacing: -0.015em;
  font-variant-numeric: tabular-nums;
}

.st-rn-status-tag {
  font-size: 11px;
  font-weight: 600;
}

.st-rn-status-tag.is-pending {
  color: var(--st-brand-text);
}

.st-rn-status-tag.is-breaking {
  color: var(--st-warn);
}

.st-rn-release-meta {
  display: flex;
  align-items: center;
  gap: 10px;
  color: var(--st-ink-3);
  font-size: 12px;
}

.st-rn-release-link {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  color: var(--st-ink-3);
  text-decoration: none;
  white-space: nowrap;
}

.st-rn-release-link:hover {
  color: var(--st-brand-text);
  text-decoration: underline;
}

.st-rn-fallback-blocks {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.st-rn-paragraph {
  margin: 0;
  color: var(--st-ink-2);
  font-size: 13.5px;
  line-height: 1.62;
  overflow-wrap: anywhere;
}

.st-rn-table-wrap {
  width: 100%;
  margin-top: 8px;
  overflow-x: auto;
}

.st-rn-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12.5px;
  line-height: 1.5;
}

.st-rn-table th,
.st-rn-table td {
  padding: 6px 10px;
  border-bottom: 1px solid var(--st-line);
  text-align: left;
  color: var(--st-ink-2);
}

.st-rn-table th {
  color: var(--st-ink);
  font-weight: 600;
  white-space: nowrap;
}

.st-rn-table .is-right {
  text-align: right;
}

.st-rn-table .is-center {
  text-align: center;
}

@media (prefers-reduced-motion: reduce) {
  .st-rn-seg-btn,
  .st-rn-outline-btn {
    transition: none;
  }
}

@media (max-width: 639px) {
  .st-rn-head-icon-btn {
    width: 34px;
    height: 34px;
  }
  .st-rn-toolbar {
    flex-wrap: wrap;
    padding: 10px 14px;
  }
  .st-rn-range-wrap {
    flex: 1 1 140px;
    width: auto;
  }
  .st-rn-seg-btn {
    height: 34px;
    padding: 0 11px;
  }
  .st-rn-scroll {
    padding: 14px 16px 22px;
  }
  .st-rn-item,
  .st-rn-paragraph {
    font-size: 13px;
  }
  .st-rn-timeline {
    padding-left: 14px;
    gap: 20px;
  }
  .st-rn-release-dot {
    left: -18.5px;
  }
}
</style>
