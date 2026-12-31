<script setup lang="ts">
import { locale, t } from "@shared/i18n";
import type {
  ReleaseNoteItem,
  VersionNotesMode,
  VersionNotesResponse,
} from "@shared/types";
import {
  AlertTriangle,
  ChevronDown,
  ChevronUp,
  ExternalLink,
  Layers,
  List,
  RefreshCw,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../api";
import { formatTime } from "../format";
import { formatVersionLabel } from "../project";
import ReleaseInlineTokens from "./ReleaseInlineTokens.vue";
import UiButton from "./ui/UiButton.vue";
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
  loaded: [payload: VersionNotesResponse];
}>();

const activeRange = ref<RangeKey>("recent_10");
const viewMode = ref<ViewMode>("merged");
const heightExpanded = ref(false);
const loading = ref(false);
const loadError = ref("");
const response = ref<VersionNotesResponse | null>(null);
const scrollContainerRef = ref<HTMLElement | null>(null);
const activeOutlineId = ref("");

let requestSeq = 0;

const safeRepoUrl = computed(() => normalizeRepoUrl(props.repoUrl));
const releasesPageUrl = computed(() => `${safeRepoUrl.value}/releases`);

const showSinceLastTab = computed(
  () => Boolean(props.upgradedFrom) || props.initialMode === "since_last",
);

const rangeOptions = computed<{ key: RangeKey; label: string }[]>(() => {
  const list: { key: RangeKey; label: string }[] = [];
  if (props.updateAvailable) {
    list.push({ key: "pending", label: t("shell.notesPendingChanges") });
  }
  if (showSinceLastTab.value) {
    list.push({ key: "since_last", label: t("shell.notesThisUpgrade") });
  }
  list.push({ key: "recent_10", label: t("shell.notesRecentTen") });
  list.push({ key: "recent_20", label: t("shell.notesRecentTwenty") });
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
  if (
    !loading.value &&
    activeRange.value === "pending" &&
    fallbackRelease.value
  ) {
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
    merged.value.outlineCount >= 6 &&
    merged.value.totalItems >= 15,
);

const outlineItems = computed(() => {
  const items: { id: string; label: string; count: number; sub: boolean }[] = [];
  for (const section of merged.value.sections) {
    items.push({
      id: section.id,
      label: groupLabel(section.key, section.rawTitle),
      count: section.count,
      sub: false,
    });
    if (section.hasExplicitAreas) {
      for (const area of section.areas) {
        items.push({
          id: area.id,
          label: areaLabel(area.key, area.rawName),
          count: area.items.length,
          sub: true,
        });
      }
    }
  }
  return items;
});

const spanText = computed(() => {
  const { from, to, shownCount, totalCount } = merged.value.span;
  if (shownCount <= 1) {
    return totalCount > 1
      ? t("shell.notesSingleRelease", { count: totalCount })
      : "";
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
            from: props.upgradedFrom || undefined,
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
    activeOutlineId.value = outlineItems.value[0]?.id ?? "";
    emit("loaded", data);
  } catch (err) {
    if (seq !== requestSeq) return;
    loadError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    if (seq === requestSeq) loading.value = false;
  }
}

function selectRange(key: RangeKey): void {
  if (activeRange.value === key && response.value) return;
  activeRange.value = key;
  void loadNotes(false);
}

function jumpToAnchor(id: string): void {
  const container = scrollContainerRef.value;
  if (!container) return;
  const target = container.querySelector(`[data-rn-id="${id}"]`) as HTMLElement | null;
  if (!target) return;
  activeOutlineId.value = id;
  const prefersReduced =
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const top =
    container.scrollTop +
    target.getBoundingClientRect().top -
    container.getBoundingClientRect().top -
    8;
  container.scrollTo({ top: Math.max(0, top), behavior: prefersReduced ? "auto" : "smooth" });
}

watch(
  () => [props.open, props.initialMode, props.updateAvailable, props.upgradedFrom] as const,
  ([isOpen], prev) => {
    if (!isOpen) {
      heightExpanded.value = false;
      return;
    }
    const prevOpen = prev?.[0] ?? false;
    const prevMode = prev?.[1];
    if (!prevOpen || prevMode !== props.initialMode) {
      activeRange.value = pickDefaultRange();
      void loadNotes(false);
      return;
    }
    if (!rangeOptions.value.some((item) => item.key === activeRange.value)) {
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
</script>

<template>
  <section class="st-rn-card" :aria-label="t('shell.releaseNotes')">
    <header class="st-rn-head">
      <div class="st-rn-head-title">
        <span class="st-rn-title">{{ t("shell.releaseNotes") }}</span>
        <span v-if="showViewToggle" class="st-rn-view-switch" role="group">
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
        </span>
      </div>

      <div class="st-rn-head-actions">
        <button
          type="button"
          class="st-rn-icon-btn"
          :disabled="loading"
          :title="t('shell.notesRefresh')"
          :aria-label="t('shell.notesRefresh')"
          @click="loadNotes(true)"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loading }" aria-hidden="true" />
        </button>
        <button
          v-if="displayReleases.length > 0"
          type="button"
          class="st-rn-action-btn"
          @click="heightExpanded = !heightExpanded"
        >
          <ChevronUp v-if="heightExpanded" class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <ChevronDown v-else class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{{ heightExpanded ? t("shell.notesCollapseHeight") : t("shell.notesExpandHeight") }}</span>
        </button>
        <a
          class="st-rn-action-btn is-link"
          :href="releasesPageUrl"
          target="_blank"
          rel="noopener noreferrer"
        >
          <ExternalLink class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>GitHub</span>
        </a>
      </div>
    </header>

    <div class="st-rn-ranges" role="group">
      <button
        v-for="opt in rangeOptions"
        :key="opt.key"
        type="button"
        class="st-rn-range-btn"
        :class="{ 'is-active': activeRange === opt.key }"
        :aria-pressed="activeRange === opt.key"
        @click="selectRange(opt.key)"
      >
        {{ opt.label }}
      </button>
    </div>

    <div v-if="merged.hasBreaking && displayReleases.length > 0" class="st-rn-alert is-breaking" role="alert">
      <AlertTriangle class="h-4 w-4 shrink-0" aria-hidden="true" />
      <span>{{ t("shell.notesBreakingWarning") }}</span>
    </div>

    <div v-if="response?.stale && response.error" class="st-rn-alert is-stale" role="status">
      <AlertTriangle class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      <span>{{ t("shell.notesStaleHint", { error: response.error }) }}</span>
    </div>

    <div v-if="spanText && displayReleases.length > 0" class="st-rn-span mono">
      {{ spanText }}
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
        <a class="st-rn-action-btn is-link" :href="releasesPageUrl" target="_blank" rel="noopener noreferrer">
          <ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
          <span>{{ t("shell.notesViewOnGitHub") }}</span>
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
          @click="selectRange('recent_10')"
        >
          {{ t("shell.notesSwitchRecent") }}
        </UiButton>
        <a class="st-rn-action-btn is-link" :href="releasesPageUrl" target="_blank" rel="noopener noreferrer">
          <ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
          <span>{{ t("shell.notesViewOnGitHub") }}</span>
        </a>
      </div>
    </div>

    <div v-else class="st-rn-body-wrap" :class="{ 'has-outline': showOutline }">
      <nav v-if="showOutline" class="st-rn-outline" :aria-label="t('shell.notesOutlineTitle')">
        <button
          v-for="item in outlineItems"
          :key="item.id"
          type="button"
          class="st-rn-outline-btn"
          :class="{ 'is-sub': item.sub, 'is-active': activeOutlineId === item.id }"
          @click="jumpToAnchor(item.id)"
        >
          <span class="st-rn-outline-label">{{ item.label }}</span>
          <span class="st-rn-count">{{ item.count }}</span>
        </button>
      </nav>

      <div
        ref="scrollContainerRef"
        class="st-rn-scroll"
        :class="{ 'is-expanded': heightExpanded }"
      >
        <template v-if="effectiveView === 'merged'">
          <section
            v-for="section in merged.sections"
            :key="section.id"
            :data-rn-id="section.id"
            class="st-rn-section"
            :class="{ 'is-breaking': section.key === 'breaking' }"
          >
            <h4 class="st-rn-group-title">
              <span>{{ groupLabel(section.key, section.rawTitle) }}</span>
              <span class="st-rn-count">{{ section.count }}</span>
            </h4>

            <div
              v-for="area in section.areas"
              :key="area.id"
              :data-rn-id="area.id"
              class="st-rn-area"
            >
              <h5 v-if="section.hasExplicitAreas" class="st-rn-area-title">
                {{ areaLabel(area.key, area.rawName) }}
              </h5>
              <ul class="st-rn-list">
                <li v-for="entry in area.items" :key="entry.key" class="st-rn-item">
                  <template v-if="!entry.aloneTable">
                    <span class="st-rn-item-text">
                      <ReleaseInlineTokens :tokens="entry.tokens" />
                    </span>
                    <span class="st-rn-ver-chip mono">{{ formatVersionLabel(entry.version) }}</span>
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
                  <span v-if="entry.aloneTable" class="st-rn-ver-chip mono">
                    {{ formatVersionLabel(entry.version) }}
                  </span>
                </li>
              </ul>
            </div>
          </section>
        </template>

        <template v-else>
          <article
            v-for="rel in timelineReleases"
            :key="rel.version"
            class="st-rn-release"
            :class="{ 'is-breaking': rel.hasBreaking }"
          >
            <div class="st-rn-release-head">
              <div class="st-rn-release-title-row">
                <span class="st-rn-release-ver mono">{{ formatVersionLabel(rel.version) }}</span>
                <span v-if="rel.pending" class="st-rn-pill is-pending">{{ t("shell.notesNotInstalled") }}</span>
                <span v-if="rel.hasBreaking" class="st-rn-pill is-breaking">{{ t("shell.notesBreakingBadge") }}</span>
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
                  <ExternalLink class="h-3 w-3 shrink-0" aria-hidden="true" />
                  <span>GitHub</span>
                </a>
              </div>
            </div>

            <template v-if="rel.hasStructuredSections">
              <section
                v-for="section in rel.sections"
                :key="section.id"
                class="st-rn-section"
                :class="{ 'is-breaking': section.key === 'breaking' }"
              >
                <h4 class="st-rn-group-title">
                  <span>{{ groupLabel(section.key, section.rawTitle) }}</span>
                  <span class="st-rn-count">{{ section.count }}</span>
                </h4>
                <div v-for="area in section.areas" :key="area.id" class="st-rn-area">
                  <h5 v-if="section.hasExplicitAreas" class="st-rn-area-title">
                    {{ areaLabel(area.key, area.rawName) }}
                  </h5>
                  <ul class="st-rn-list">
                    <li v-for="entry in area.items" :key="entry.key" class="st-rn-item">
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
                <h4 v-if="block.type === 'heading'" class="st-rn-group-title">{{ block.text }}</h4>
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
        </template>
      </div>
    </div>
  </section>
</template>

<style scoped>
.st-rn-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 12px;
  padding: 12px 13px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
}

.st-rn-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.st-rn-head-title {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.st-rn-title {
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 650;
}

.st-rn-view-switch {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg-soft);
}

.st-rn-seg-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
}

.st-rn-seg-btn.is-active {
  background: var(--st-bg);
  color: var(--st-ink);
  box-shadow: var(--st-shadow-1);
}

.st-rn-head-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.st-rn-icon-btn,
.st-rn-action-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 26px;
  padding: 0 8px;
  border: 1px solid var(--st-line);
  border-radius: 7px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  text-decoration: none;
  cursor: pointer;
}

.st-rn-icon-btn {
  width: 26px;
  padding: 0;
}

.st-rn-icon-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}

.st-rn-action-btn.is-link {
  color: var(--st-brand-text);
}

.st-rn-ranges {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.st-rn-range-btn {
  display: inline-flex;
  align-items: center;
  height: 26px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
}

.st-rn-range-btn.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.st-rn-alert {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  border: 1px solid transparent;
  border-radius: 9px;
  font-size: 12px;
  line-height: 1.45;
}

.st-rn-alert.is-breaking {
  border-color: color-mix(in srgb, var(--st-warn) 38%, var(--st-line));
  background: var(--st-warn-soft);
  color: var(--st-warn);
  font-weight: 500;
}

.st-rn-alert.is-stale {
  border-color: var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11.5px;
}

.st-rn-span {
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.35;
}

.st-rn-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 108px;
  padding: 16px 12px;
  border: 1px dashed var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 12.5px;
  text-align: center;
}

.st-rn-state.is-error {
  border-color: color-mix(in srgb, var(--st-warn) 34%, var(--st-line));
  color: var(--st-warn);
}

.st-rn-state-text {
  margin: 0;
  max-width: 460px;
  word-break: break-word;
}

.st-rn-state-actions {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 8px;
}

.st-rn-body-wrap {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 10px;
}

.st-rn-body-wrap.has-outline {
  grid-template-columns: 156px minmax(0, 1fr);
}

.st-rn-outline {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: 360px;
  padding-right: 8px;
  overflow-y: auto;
  border-right: 1px solid var(--st-line);
}

.st-rn-outline-btn {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  width: 100%;
  padding: 4px 7px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  text-align: left;
  cursor: pointer;
}

.st-rn-outline-btn.is-sub {
  padding-left: 16px;
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 400;
}

.st-rn-outline-btn.is-active {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.st-rn-outline-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-rn-scroll {
  display: flex;
  flex-direction: column;
  gap: 10px;
  max-height: 360px;
  padding: 2px 4px 2px 0;
  overflow-y: auto;
}

.st-rn-scroll.is-expanded {
  max-height: 560px;
}

.st-rn-section {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 11px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}

.st-rn-section.is-breaking {
  border-color: color-mix(in srgb, var(--st-warn) 38%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn-soft) 55%, var(--st-bg));
}

.st-rn-group-title {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 650;
}

.st-rn-section.is-breaking .st-rn-group-title {
  color: var(--st-warn);
}

.st-rn-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  min-width: 18px;
  height: 17px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.st-rn-area {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.st-rn-area-title {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.01em;
}

.st-rn-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin: 0;
  padding-left: 16px;
  color: var(--st-ink-2);
  font-size: 12.5px;
  line-height: 1.5;
}

.st-rn-item {
  word-break: break-word;
}

.st-rn-item-text {
  color: var(--st-ink-2);
}

.st-rn-ver-chip {
  display: inline-flex;
  align-items: center;
  margin-left: 6px;
  padding: 0 6px;
  height: 17px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 10px;
  vertical-align: middle;
  white-space: nowrap;
}

.st-rn-release {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 11px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
}

.st-rn-release.is-breaking {
  border-color: color-mix(in srgb, var(--st-warn) 34%, var(--st-line));
}

.st-rn-release-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
  padding-bottom: 6px;
  border-bottom: 1px dashed var(--st-line);
}

.st-rn-release-title-row,
.st-rn-release-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.st-rn-release-ver {
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 700;
}

.st-rn-pill {
  display: inline-flex;
  align-items: center;
  height: 19px;
  padding: 0 7px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 600;
}

.st-rn-pill.is-pending {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-rn-pill.is-breaking {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-rn-date {
  color: var(--st-ink-3);
  font-size: 11px;
}

.st-rn-release-link {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  color: var(--st-brand-text);
  font-size: 11px;
  text-decoration: none;
}

.st-rn-fallback-blocks {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.st-rn-paragraph {
  margin: 0;
  color: var(--st-ink-2);
  font-size: 12.5px;
  line-height: 1.5;
}

.st-rn-table-wrap {
  margin-top: 6px;
  overflow-x: auto;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
}

.st-rn-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12px;
}

.st-rn-table th,
.st-rn-table td {
  padding: 6px 8px;
  border-bottom: 1px solid var(--st-line);
  text-align: left;
  white-space: nowrap;
}

.st-rn-table th {
  background: var(--st-bg-soft);
  color: var(--st-ink);
  font-weight: 600;
}

.st-rn-table tr:last-child td {
  border-bottom: 0;
}

.st-rn-table th.is-right,
.st-rn-table td.is-right {
  text-align: right;
}

.st-rn-table th.is-center,
.st-rn-table td.is-center {
  text-align: center;
}

:deep(.st-rn-strong) {
  color: var(--st-ink);
  font-weight: 650;
}

:deep(.st-rn-code) {
  padding: 1px 4px;
  border: 1px solid var(--st-line);
  border-radius: 4px;
  background: var(--st-bg);
  font-size: 0.92em;
}

:deep(.st-rn-link) {
  color: var(--st-brand-text);
  text-decoration: none;
  overflow-wrap: anywhere;
}

@media (hover: hover) and (pointer: fine) {
  .st-rn-icon-btn:hover:not(:disabled),
  .st-rn-action-btn:hover,
  .st-rn-range-btn:hover,
  .st-rn-outline-btn:hover {
    border-color: var(--st-line-2);
    color: var(--st-ink);
  }
  .st-rn-outline-btn:hover {
    background: var(--st-bg-soft);
  }
  :deep(.st-rn-link:hover),
  .st-rn-release-link:hover {
    text-decoration: underline;
  }
}

@media (max-width: 767px) {
  .st-rn-body-wrap.has-outline {
    grid-template-columns: minmax(0, 1fr);
  }
  .st-rn-outline {
    display: none;
  }
}

@media (max-width: 639px) {
  .st-rn-card {
    padding: 11px;
  }
  .st-rn-seg-btn,
  .st-rn-icon-btn,
  .st-rn-action-btn,
  .st-rn-range-btn {
    min-height: 34px;
    height: auto;
    padding-top: 5px;
    padding-bottom: 5px;
  }
  .st-rn-icon-btn {
    min-width: 34px;
  }
  .st-rn-scroll {
    max-height: 300px;
  }
  .st-rn-scroll.is-expanded {
    max-height: 460px;
  }
}
</style>
