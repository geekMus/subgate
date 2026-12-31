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
import { formatFullTime } from "../format";
import { formatVersionLabel } from "../project";
import {
  DEFAULT_REPO_URL,
  mergeReleaseNotes,
  normalizeRepoUrl,
  parseSingleRelease,
  sameReleaseVersion,
  sanitizeHttpUrl,
  type MarkdownTableBlock,
  type ReleaseAreaKey,
  type ReleaseGroupKey,
} from "../utils/releaseNotes";
import ReleaseInlineTokens from "./ReleaseInlineTokens.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";

type ScopeKey = "pending" | "since_last" | "recent";
type ViewMode = "merged" | "timeline";

const props = withDefaults(
  defineProps<{
    open: boolean;
    currentVersion?: string | null;
    latestVersion?: string | null;
    updateAvailable?: boolean;
    hasBreakingChanges?: boolean;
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
    hasBreakingChanges: false,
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

const activeScope = ref<ScopeKey>("recent");
const viewMode = ref<ViewMode>("timeline");
const loading = ref(false);
const loadError = ref("");
const response = ref<VersionNotesResponse | null>(null);
const scrollContainerRef = ref<HTMLElement | null>(null);
const activeRailId = ref("");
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

const scopeTabs = computed<{ key: ScopeKey; label: string; count?: number }[]>(() => {
  const list: { key: ScopeKey; label: string; count?: number }[] = [];
  if (props.updateAvailable) {
    const count =
      activeScope.value === "pending" && response.value
        ? response.value.total || response.value.releases.length
        : undefined;
    list.push({
      key: "pending",
      label: t("shell.notesPendingTab"),
      count: count && count > 0 ? count : undefined,
    });
  }
  if (showSinceLastOption.value) {
    list.push({ key: "since_last", label: t("shell.notesThisUpgrade") });
  }
  list.push({ key: "recent", label: t("shell.notesAllVersions") });
  return list;
});

function pickDefaultScope(): ScopeKey {
  if (props.initialMode === "since_last") return "since_last";
  if (props.initialMode === "pending" && props.updateAvailable) return "pending";
  if (props.initialMode === "recent") return "recent";
  if (props.updateAvailable) return "pending";
  if (props.upgradedFrom) return "since_last";
  return "recent";
}

function defaultViewForScope(scope: ScopeKey): ViewMode {
  return scope === "recent" ? "timeline" : "merged";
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
    hasBreaking: Boolean(props.hasBreakingChanges),
  };
});

const displayReleases = computed<ReleaseNoteItem[]>(() => {
  if (rawReleases.value.length > 0) return rawReleases.value;
  if (!loading.value && activeScope.value === "pending" && fallbackRelease.value) {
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
const showToolbar = computed(() => scopeTabs.value.length > 1 || showViewToggle.value);
const effectiveView = computed<ViewMode>(() =>
  displayReleases.value.length > 1 ? viewMode.value : "merged",
);
const isDocumentMode = computed(
  () => displayReleases.value.length === 1 || effectiveView.value === "merged",
);

const showCategoryRail = computed(
  () => isDocumentMode.value && merged.value.sections.length >= 2 && merged.value.totalItems >= 6,
);

const showVersionRail = computed(
  () => !isDocumentMode.value && timelineReleases.value.length > 1,
);

const showRail = computed(() => showCategoryRail.value || showVersionRail.value);

const singleRelease = computed(() =>
  displayReleases.value.length === 1 ? timelineReleases.value[0] ?? null : null,
);

const categoryRailItems = computed(() => {
  const items: {
    id: string;
    label: string;
    count: number;
    sub: boolean;
    key: ReleaseGroupKey | "";
  }[] = [];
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
          count: area.itemCount,
          sub: true,
          key: "",
        });
      }
    }
  }
  return items;
});

function isCurrentRelease(version: string): boolean {
  return sameReleaseVersion(version, props.currentVersion);
}

function formatReleaseDate(raw: string | null): string {
  if (!raw) return "";
  const ms = Date.parse(raw);
  if (!Number.isFinite(ms)) return raw;
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

function formatReleaseFullDate(raw: string | null): string {
  if (!raw) return "";
  const ms = Date.parse(raw);
  return Number.isFinite(ms) ? formatFullTime(ms) : raw;
}

const dialogSubtitle = computed(() => {
  if (activeScope.value === "pending") {
    const from = response.value?.fromVersion || props.currentVersion;
    const to =
      response.value?.toVersion || props.latestVersion || displayReleases.value[0]?.version;
    const count = Math.max(
      displayReleases.value.length,
      isUsingFallback.value ? 1 : response.value?.total ?? 0,
    );
    if (from && to && count > 0) {
      return t("shell.notesSubtitlePending", {
        from: formatVersionLabel(from),
        to: formatVersionLabel(to),
        count,
      });
    }
  }
  if (activeScope.value === "since_last") {
    const from =
      response.value?.fromVersion || props.upgradedFrom || lastSinceLastFrom.value;
    const to =
      response.value?.toVersion || props.currentVersion || displayReleases.value[0]?.version;
    if (from && to) {
      return t("shell.notesSubtitleUpgrade", {
        from: formatVersionLabel(from),
        to: formatVersionLabel(to),
      });
    }
  }
  const { from, to, shownCount, totalCount } = merged.value.span;
  if (shownCount === 1 && displayReleases.value[0]) {
    return t("shell.notesSubtitleSingle", {
      version: formatVersionLabel(displayReleases.value[0].version),
      count: merged.value.totalItems,
    });
  }
  if (totalCount > shownCount && shownCount > 0) {
    return t("shell.notesSubtitleRecentTruncated", {
      total: totalCount,
      shown: shownCount,
    });
  }
  if (shownCount > 1 && from && to) {
    return t("shell.notesSubtitleRecentRange", {
      count: shownCount,
      from: formatVersionLabel(from),
      to: formatVersionLabel(to),
    });
  }
  return t("shell.changelogDialogSubtitle");
});

const heroRangeTitle = computed(() => {
  const { from, to } = merged.value.span;
  if (activeScope.value === "pending") {
    const start = response.value?.fromVersion || props.currentVersion || from;
    const end = response.value?.toVersion || props.latestVersion || to;
    if (start && end) return `${formatVersionLabel(start)} → ${formatVersionLabel(end)}`;
  }
  if (activeScope.value === "since_last") {
    const start =
      response.value?.fromVersion || props.upgradedFrom || lastSinceLastFrom.value || from;
    const end = response.value?.toVersion || props.currentVersion || to;
    if (start && end) return `${formatVersionLabel(start)} → ${formatVersionLabel(end)}`;
  }
  if (from && to && from !== to) {
    return `${formatVersionLabel(from)} ~ ${formatVersionLabel(to)}`;
  }
  return to ? formatVersionLabel(to) : "";
});

const hasMoreReleases = computed(
  () => Boolean(response.value && response.value.total > displayReleases.value.length),
);

function tableAlignClass(table: MarkdownTableBlock, colIndex: number): string {
  const align = table.align[colIndex];
  if (align === "right") return "is-right";
  if (align === "center") return "is-center";
  return "";
}

function defaultRailId(): string {
  if (showCategoryRail.value) return categoryRailItems.value[0]?.id ?? "";
  if (showVersionRail.value) {
    const first = timelineReleases.value[0];
    return first ? `rel-${first.version}` : "";
  }
  return "";
}

function updateActiveRailFromScroll(): void {
  if (!showRail.value) return;
  const container = scrollContainerRef.value;
  if (!container) return;
  const anchors = [...container.querySelectorAll<HTMLElement>("[data-rn-id]")];
  if (anchors.length === 0) return;

  const atBottom =
    container.scrollHeight > container.clientHeight + 2 &&
    container.scrollTop + container.clientHeight >= container.scrollHeight - 12;
  if (atBottom) {
    activeRailId.value = anchors[anchors.length - 1]?.dataset.rnId ?? activeRailId.value;
    return;
  }

  const threshold = container.getBoundingClientRect().top + 48;
  let current = anchors[0]?.dataset.rnId ?? "";
  for (const el of anchors) {
    if (el.getBoundingClientRect().top <= threshold) {
      current = el.dataset.rnId ?? current;
    } else {
      break;
    }
  }
  if (current) activeRailId.value = current;
}

function handleScroll(): void {
  if (!showRail.value) return;
  if (scrollRafId !== null) return;
  scrollRafId = window.requestAnimationFrame(() => {
    scrollRafId = null;
    updateActiveRailFromScroll();
  });
}

async function resetScrollAndRail(): Promise<void> {
  await nextTick();
  if (scrollContainerRef.value) scrollContainerRef.value.scrollTop = 0;
  activeRailId.value = defaultRailId();
}

async function loadNotes(refresh = false): Promise<void> {
  if (!props.open) return;
  const seq = ++requestSeq;
  loading.value = true;
  loadError.value = "";
  const scope = activeScope.value;
  const params =
    scope === "pending"
      ? { mode: "pending" as const, limit: 20, lang: locale.value, refresh }
      : scope === "since_last"
        ? {
            mode: "since_last" as const,
            from: props.upgradedFrom || lastSinceLastFrom.value || undefined,
            limit: 20,
            lang: locale.value,
            refresh,
          }
        : {
            mode: "recent" as const,
            limit: 20,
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
    await resetScrollAndRail();
    emit("loaded", data);
  } catch (err) {
    if (seq !== requestSeq) return;
    loadError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    if (seq === requestSeq) loading.value = false;
  }
}

function selectScope(scope: ScopeKey): void {
  if (activeScope.value === scope && response.value) return;
  activeScope.value = scope;
  viewMode.value = defaultViewForScope(scope);
  void loadNotes(false);
}

function switchViewMode(mode: ViewMode): void {
  if (viewMode.value === mode) return;
  viewMode.value = mode;
  void resetScrollAndRail();
}

function jumpToAnchor(id: string): void {
  const container = scrollContainerRef.value;
  if (!container) return;
  const target = container.querySelector<HTMLElement>(`[data-rn-id="${id}"]`);
  if (!target) return;
  activeRailId.value = id;
  const prefersReduced =
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const top =
    container.scrollTop +
    target.getBoundingClientRect().top -
    container.getBoundingClientRect().top -
    14;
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
      const scope = pickDefaultScope();
      activeScope.value = scope;
      viewMode.value = defaultViewForScope(scope);
      void loadNotes(false);
      return;
    }
    if (!scopeTabs.value.some((tab) => tab.key === activeScope.value)) {
      const scope = pickDefaultScope();
      activeScope.value = scope;
      viewMode.value = defaultViewForScope(scope);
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
    :title="t('shell.changelogTitle')"
    :description="dialogSubtitle"
    size="xl"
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
      <div v-if="showToolbar" class="st-rn-toolbar">
        <div v-if="scopeTabs.length > 1" class="st-rn-tabs" role="tablist">
          <button
            v-for="tab in scopeTabs"
            :key="tab.key"
            type="button"
            role="tab"
            class="st-rn-tab"
            :class="{ 'is-active': activeScope === tab.key }"
            :aria-selected="activeScope === tab.key"
            @click="selectScope(tab.key)"
          >
            <span>{{ tab.label }}</span>
            <span v-if="tab.count" class="st-rn-tab-count mono">{{ tab.count }}</span>
          </button>
        </div>

        <div v-if="showViewToggle" class="st-rn-view-switch" role="group">
          <button
            type="button"
            class="st-rn-seg-btn"
            :class="{ 'is-active': effectiveView === 'merged' }"
            :aria-pressed="effectiveView === 'merged'"
            @click="switchViewMode('merged')"
          >
            <Layers class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{{ t("shell.notesMergedView") }}</span>
          </button>
          <button
            type="button"
            class="st-rn-seg-btn"
            :class="{ 'is-active': effectiveView === 'timeline' }"
            :aria-pressed="effectiveView === 'timeline'"
            @click="switchViewMode('timeline')"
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
        <p class="st-rn-state-text">
          {{ activeScope === "pending" ? t("shell.notesPendingEmpty") : t("shell.notesEmpty") }}
        </p>
        <div class="st-rn-state-actions">
          <UiButton
            v-if="activeScope !== 'recent'"
            variant="quiet"
            size="sm"
            @click="selectScope('recent')"
          >
            {{ t("shell.notesSwitchAll") }}
          </UiButton>
          <a class="st-rn-text-link" :href="releasesPageUrl" target="_blank" rel="noopener noreferrer">
            <span>{{ t("shell.notesViewOnGitHub") }}</span>
            <ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
          </a>
        </div>
      </div>

      <div v-else class="st-rn-body-wrap" :class="{ 'has-rail': showRail }">
        <aside
          v-if="showCategoryRail"
          class="st-rn-rail"
          :aria-label="t('shell.notesOutlineTitle')"
        >
          <p class="st-rn-rail-heading">{{ t("shell.notesOutlineTitle") }}</p>
          <button
            v-for="item in categoryRailItems"
            :key="item.id"
            type="button"
            class="st-rn-outline-btn"
            :class="{
              'is-sub': item.sub,
              'is-active': activeRailId === item.id,
              'is-breaking': item.key === 'breaking',
            }"
            @click="jumpToAnchor(item.id)"
          >
            <span v-if="!item.sub && item.key" class="st-rn-rail-dot" :class="`is-${item.key}`" aria-hidden="true" />
            <span class="st-rn-outline-label">{{ item.label }}</span>
            <span class="st-rn-outline-count mono">{{ item.count }}</span>
          </button>
        </aside>

        <aside
          v-else-if="showVersionRail"
          class="st-rn-rail is-versions"
          :aria-label="t('shell.notesVersionList')"
        >
          <p class="st-rn-rail-heading">{{ t("shell.notesVersionList") }}</p>
          <button
            v-for="rel in timelineReleases"
            :key="rel.version"
            type="button"
            class="st-rn-ver-tile"
            :class="{ 'is-active': activeRailId === `rel-${rel.version}` }"
            @click="jumpToAnchor(`rel-${rel.version}`)"
          >
            <span class="st-rn-ver-tile-top">
              <span class="st-rn-ver-tile-name mono">{{ formatVersionLabel(rel.version) }}</span>
              <span v-if="rel.hasBreaking" class="st-rn-ver-tile-dot" aria-hidden="true" />
            </span>
            <span class="st-rn-ver-tile-meta">
              <span v-if="isCurrentRelease(rel.version)" class="st-rn-tile-tag is-current">
                {{ t("shell.notesCurrentRunning") }}
              </span>
              <span v-else-if="rel.pending" class="st-rn-tile-tag is-pending">
                {{ t("shell.notesPendingTab") }}
              </span>
              <span v-if="rel.publishedAt" class="mono">{{ formatReleaseDate(rel.publishedAt) }}</span>
              <span class="st-rn-ver-tile-count mono">{{ t("shell.notesItemCount", { count: rel.itemCount }) }}</span>
            </span>
          </button>
        </aside>

        <div ref="scrollContainerRef" class="st-rn-scroll" @scroll="handleScroll">
          <template v-if="isDocumentMode">
            <header class="st-rn-hero" :class="{ 'is-breaking': merged.hasBreaking }">
              <div class="st-rn-hero-top">
                <div class="st-rn-hero-title-group">
                  <span class="st-rn-hero-version mono">
                    {{ singleRelease ? formatVersionLabel(singleRelease.version) : heroRangeTitle }}
                  </span>
                  <span
                    v-if="singleRelease && isCurrentRelease(singleRelease.version)"
                    class="st-rn-status-pill is-current"
                  >
                    {{ t("shell.notesCurrentRunning") }}
                  </span>
                  <span
                    v-else-if="singleRelease && singleRelease.pending"
                    class="st-rn-status-pill is-pending"
                  >
                    {{ t("shell.notesPendingTab") }}
                  </span>
                  <span v-if="merged.hasBreaking" class="st-rn-status-pill is-breaking">
                    <AlertTriangle class="h-3 w-3 shrink-0" aria-hidden="true" />
                    <span>{{ t("shell.notesBreakingBadge") }}</span>
                  </span>
                </div>

                <div class="st-rn-hero-meta">
                  <template v-if="singleRelease">
                    <span
                      v-if="singleRelease.publishedAt"
                      class="st-rn-meta-text"
                      :title="formatReleaseFullDate(singleRelease.publishedAt)"
                    >
                      {{ t("shell.notesPublishedOn", { date: formatReleaseDate(singleRelease.publishedAt) }) }}
                    </span>
                    <a
                      v-if="singleRelease.url"
                      class="st-rn-hero-link"
                      :href="singleRelease.url"
                      target="_blank"
                      rel="noopener noreferrer"
                    >
                      <span>GitHub</span>
                      <ExternalLink class="h-3 w-3 shrink-0" aria-hidden="true" />
                    </a>
                  </template>
                  <span v-else class="st-rn-meta-text mono">
                    {{ t("shell.notesVersionCount", { count: merged.span.shownCount }) }} ·
                    {{ t("shell.notesItemCount", { count: merged.totalItems }) }}
                  </span>
                </div>
              </div>

              <div v-if="merged.sections.length > 0" class="st-rn-stat-chips">
                <button
                  v-for="section in merged.sections"
                  :key="section.id"
                  type="button"
                  class="st-rn-stat-chip"
                  :class="`is-${section.key}`"
                  @click="jumpToAnchor(section.id)"
                >
                  <span class="st-rn-group-dot" :class="`is-${section.key}`" aria-hidden="true" />
                  <span>{{ groupLabel(section.key, section.rawTitle) }}</span>
                  <span class="st-rn-stat-num mono">{{ section.count }}</span>
                </button>
              </div>
            </header>

            <div class="st-rn-sections">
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
                  <h4 v-if="section.hasExplicitAreas" class="st-rn-area-tag">
                    {{ areaLabel(area.key, area.rawName) }}
                  </h4>
                  <ul class="st-rn-list">
                    <li
                      v-for="entry in area.items"
                      :key="entry.key"
                      class="st-rn-item"
                      :class="{
                        'is-table-only': entry.aloneTable,
                        'is-detailed': Boolean(entry.detailTokens?.length),
                      }"
                    >
                      <template v-if="!entry.aloneTable">
                        <span class="st-rn-item-line">
                          <span class="st-rn-item-text">
                            <ReleaseInlineTokens :tokens="entry.tokens" />
                          </span>
                          <span v-if="displayReleases.length > 1" class="st-rn-ver-meta mono">
                            {{ formatVersionLabel(entry.version) }}
                          </span>
                        </span>
                        <p v-if="entry.detailTokens?.length" class="st-rn-item-detail">
                          <ReleaseInlineTokens :tokens="entry.detailTokens" />
                        </p>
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
            </div>
          </template>

          <template v-else>
            <nav
              v-if="timelineReleases.length > 1"
              class="st-rn-ver-strip"
              :aria-label="t('shell.notesVersionList')"
            >
              <button
                v-for="rel in timelineReleases"
                :key="rel.version"
                type="button"
                class="st-rn-ver-pill mono"
                :class="{
                  'is-active': activeRailId === `rel-${rel.version}`,
                  'is-breaking': rel.hasBreaking,
                }"
                @click="jumpToAnchor(`rel-${rel.version}`)"
              >
                <span>{{ formatVersionLabel(rel.version) }}</span>
              </button>
            </nav>

            <div class="st-rn-releases">
              <article
                v-for="rel in timelineReleases"
                :key="rel.version"
                :data-rn-id="`rel-${rel.version}`"
                class="st-rn-release-block"
                :class="{ 'is-pending': rel.pending, 'is-breaking': rel.hasBreaking }"
              >
                <header class="st-rn-release-head">
                  <div class="st-rn-release-title-row">
                    <span class="st-rn-release-ver mono">{{ formatVersionLabel(rel.version) }}</span>
                    <span v-if="isCurrentRelease(rel.version)" class="st-rn-status-pill is-current">
                      {{ t("shell.notesCurrentRunning") }}
                    </span>
                    <span v-else-if="rel.pending" class="st-rn-status-pill is-pending">
                      {{ t("shell.notesPendingTab") }}
                    </span>
                    <span v-if="rel.hasBreaking" class="st-rn-status-pill is-breaking">
                      <AlertTriangle class="h-3 w-3 shrink-0" aria-hidden="true" />
                      <span>{{ t("shell.notesBreakingBadge") }}</span>
                    </span>
                  </div>
                  <div class="st-rn-release-meta">
                    <span
                      v-if="rel.publishedAt"
                      class="mono"
                      :title="formatReleaseFullDate(rel.publishedAt)"
                    >
                      {{ formatReleaseDate(rel.publishedAt) }}
                    </span>
                    <span class="mono">{{ t("shell.notesItemCount", { count: rel.itemCount }) }}</span>
                    <a
                      v-if="rel.url"
                      class="st-rn-hero-link"
                      :href="rel.url"
                      target="_blank"
                      rel="noopener noreferrer"
                    >
                      <span>GitHub</span>
                      <ExternalLink class="h-3 w-3 shrink-0" aria-hidden="true" />
                    </a>
                  </div>
                </header>

                <div class="st-rn-release-body">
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
                        <h4 v-if="section.hasExplicitAreas" class="st-rn-area-tag">
                          {{ areaLabel(area.key, area.rawName) }}
                        </h4>
                        <ul class="st-rn-list">
                          <li
                            v-for="entry in area.items"
                            :key="entry.key"
                            class="st-rn-item"
                            :class="{
                              'is-table-only': entry.aloneTable,
                              'is-detailed': Boolean(entry.detailTokens?.length),
                            }"
                          >
                            <template v-if="!entry.aloneTable">
                              <span class="st-rn-item-text">
                                <ReleaseInlineTokens :tokens="entry.tokens" />
                              </span>
                              <p v-if="entry.detailTokens?.length" class="st-rn-item-detail">
                                <ReleaseInlineTokens :tokens="entry.detailTokens" />
                              </p>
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
                </div>
              </article>
            </div>
          </template>

          <footer v-if="hasMoreReleases && response" class="st-rn-more-foot">
            <span>
              {{
                t("shell.notesMoreOnGitHub", {
                  shown: displayReleases.length,
                  total: response.total,
                })
              }}
            </span>
            <a class="st-rn-text-link" :href="releasesPageUrl" target="_blank" rel="noopener noreferrer">
              <span>{{ t("shell.notesViewOnGitHub") }}</span>
              <ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
            </a>
          </footer>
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
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
  padding: 0 20px;
  min-height: 44px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
}

.st-rn-tabs {
  display: flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
}

.st-rn-tab {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 44px;
  padding: 0 10px;
  border: 0;
  background: transparent;
  color: var(--st-ink-3);
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: color 130ms ease;
}

.st-rn-tab:hover {
  color: var(--st-ink);
}

.st-rn-tab.is-active {
  color: var(--st-ink);
  font-weight: 600;
}

.st-rn-tab.is-active::after {
  content: "";
  position: absolute;
  left: 8px;
  right: 8px;
  bottom: -1px;
  height: 2px;
  border-radius: 999px;
  background: var(--st-brand);
}

.st-rn-tab-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 18px;
  height: 18px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.st-rn-view-switch {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border-radius: 8px;
  background: var(--st-bg-soft);
  margin: 6px 0;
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
  padding: 8px 20px;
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
  gap: 12px;
  min-height: 240px;
  padding: 32px 24px;
  color: var(--st-ink-3);
  font-size: 13px;
  text-align: center;
}

.st-rn-state.is-error {
  color: var(--st-danger);
}

.st-rn-state-text {
  margin: 0;
  max-width: 440px;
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

.st-rn-rail {
  display: none;
}

.st-rn-scroll {
  flex: 1 1 auto;
  min-width: 0;
  padding: 20px 24px 28px;
}

@media (min-width: 640px) and (min-height: 580px) {
  .st-rn-scroll {
    min-height: 0;
    overflow-y: auto;
  }
}

@media (min-width: 820px) {
  .st-rn-body-wrap.has-rail .st-rn-rail {
    display: flex;
    flex: none;
    flex-direction: column;
    gap: 2px;
    width: 204px;
    min-height: 0;
    padding: 18px 12px 24px;
    border-right: 1px solid var(--st-line);
    background: color-mix(in srgb, var(--st-bg-soft) 68%, var(--st-bg));
    overflow-y: auto;
  }
}

.st-rn-rail-heading {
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
  gap: 7px;
  width: 100%;
  padding: 6px 8px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 500;
  line-height: 1.35;
  text-align: left;
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}

.st-rn-outline-btn.is-sub {
  padding: 5px 8px 5px 22px;
  color: var(--st-ink-3);
  font-size: 12px;
  font-weight: 400;
}

.st-rn-outline-btn.is-breaking {
  color: var(--st-warn);
}

.st-rn-outline-btn:hover {
  background: color-mix(in srgb, var(--st-ink) 4%, transparent);
  color: var(--st-ink);
}

.st-rn-outline-btn.is-active {
  background: color-mix(in srgb, var(--st-brand) 9%, transparent);
  color: var(--st-brand-text);
  font-weight: 600;
}

.st-rn-outline-btn.is-active::before {
  content: "";
  position: absolute;
  left: 0;
  top: 5px;
  bottom: 5px;
  width: 2.5px;
  border-radius: 999px;
  background: var(--st-brand);
}

.st-rn-outline-btn.is-breaking.is-active {
  background: color-mix(in srgb, var(--st-warn) 11%, transparent);
  color: var(--st-warn);
}

.st-rn-outline-btn.is-breaking.is-active::before {
  background: var(--st-warn);
}

.st-rn-rail-dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  flex: none;
  background: var(--st-ink-3);
}

.st-rn-rail-dot.is-breaking {
  background: var(--st-warn);
}

.st-rn-rail-dot.is-feature {
  background: var(--st-ok);
}

.st-rn-rail-dot.is-perf {
  background: var(--st-brand);
}

.st-rn-rail-dot.is-fix {
  background: var(--st-danger);
}

.st-rn-outline-label {
  flex: 1 1 auto;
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

/* 左侧版本列表瓦片 */
.st-rn-rail.is-versions {
  gap: 6px;
}

.st-rn-ver-tile {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 4px;
  width: 100%;
  padding: 9px 10px;
  border: 1px solid transparent;
  border-radius: 9px;
  background: transparent;
  color: var(--st-ink-2);
  text-align: left;
  cursor: pointer;
  transition: background-color 130ms ease, border-color 130ms ease;
}

.st-rn-ver-tile:hover {
  background: color-mix(in srgb, var(--st-ink) 4%, transparent);
}

.st-rn-ver-tile.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-bg);
  color: var(--st-ink);
  box-shadow: var(--st-shadow-1);
}

.st-rn-ver-tile-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.st-rn-ver-tile-name {
  font-size: 12.5px;
  font-weight: 650;
  color: var(--st-ink);
  font-variant-numeric: tabular-nums;
}

.st-rn-ver-tile-dot {
  width: 6.5px;
  height: 6.5px;
  border-radius: 999px;
  background: var(--st-warn);
  flex: none;
}

.st-rn-ver-tile-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 6px;
  font-size: 11px;
  color: var(--st-ink-3);
  line-height: 1.3;
}

.st-rn-tile-tag {
  font-weight: 600;
}

.st-rn-tile-tag.is-current {
  color: var(--st-ok);
}

.st-rn-tile-tag.is-pending {
  color: var(--st-brand-text);
}

.st-rn-ver-tile-count {
  opacity: 0.85;
}

/* 移动端/平板横向版本跳转条 */
.st-rn-ver-strip {
  display: flex;
  gap: 6px;
  margin-bottom: 14px;
  padding-bottom: 4px;
  overflow-x: auto;
  scrollbar-width: none;
}

.st-rn-ver-strip::-webkit-scrollbar {
  display: none;
}

@media (min-width: 820px) {
  .st-rn-ver-strip {
    display: none;
  }
}

.st-rn-ver-pill {
  display: inline-flex;
  align-items: center;
  flex: none;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
}

.st-rn-ver-pill.is-breaking {
  border-color: color-mix(in srgb, var(--st-warn) 36%, var(--st-line));
}

.st-rn-ver-pill.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

/* 顶部概览卡（单版文档视图 & 合并总览共用） */
.st-rn-hero {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin-bottom: 20px;
  padding: 15px 16px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: color-mix(in srgb, var(--st-bg-soft) 62%, var(--st-bg));
}

.st-rn-hero.is-breaking {
  border-color: color-mix(in srgb, var(--st-warn) 26%, var(--st-line));
}

.st-rn-hero-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 14px;
}

.st-rn-hero-title-group {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.st-rn-hero-version {
  color: var(--st-ink);
  font-size: 18px;
  font-weight: 700;
  letter-spacing: -0.02em;
  line-height: 1.2;
  font-variant-numeric: tabular-nums;
}

.st-rn-hero-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  color: var(--st-ink-3);
  font-size: 12px;
}

.st-rn-meta-text {
  font-variant-numeric: tabular-nums;
}

.st-rn-hero-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--st-brand-text);
  font-size: 12px;
  font-weight: 500;
  text-decoration: none;
  white-space: nowrap;
}

.st-rn-hero-link:hover {
  text-decoration: underline;
}

.st-rn-status-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 21px;
  padding: 0 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}

.st-rn-status-pill.is-current {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-rn-status-pill.is-pending {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-rn-status-pill.is-breaking {
  background: color-mix(in srgb, var(--st-warn) 13%, transparent);
  color: var(--st-warn);
}

.st-rn-stat-chips {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
  padding-top: 10px;
  border-top: 1px dashed var(--st-line);
}

.st-rn-stat-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
  transition: border-color 120ms ease, color 120ms ease, background-color 120ms ease;
}

.st-rn-stat-chip:hover {
  border-color: var(--st-line-2);
  color: var(--st-ink);
}

.st-rn-stat-chip.is-breaking {
  border-color: color-mix(in srgb, var(--st-warn) 32%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn) 7%, var(--st-bg));
  color: var(--st-warn);
}

.st-rn-stat-num {
  color: var(--st-ink-3);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.st-rn-stat-chip.is-breaking .st-rn-stat-num {
  color: var(--st-warn);
  opacity: 0.85;
}

/* 文档正文分区 */
.st-rn-sections {
  display: flex;
  flex-direction: column;
}

.st-rn-section {
  display: flex;
  flex-direction: column;
  gap: 11px;
}

.st-rn-section + .st-rn-section {
  margin-top: 22px;
  padding-top: 20px;
  border-top: 1px solid var(--st-line);
}

.st-rn-section.is-compact {
  gap: 9px;
}

.st-rn-section.is-compact + .st-rn-section.is-compact {
  margin-top: 16px;
  padding-top: 14px;
}

.st-rn-section.is-breaking {
  padding: 14px 16px;
  border: 1px solid color-mix(in srgb, var(--st-warn) 26%, var(--st-line));
  border-left: 3.5px solid var(--st-warn);
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-warn) 8%, var(--st-bg));
}

.st-rn-section.is-breaking + .st-rn-section {
  border-top: 0;
  padding-top: 0;
  margin-top: 22px;
}

.st-rn-group-title {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  color: var(--st-ink);
  font-size: 14px;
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
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  height: 19px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
}

.st-rn-section.is-breaking .st-rn-group-count {
  background: color-mix(in srgb, var(--st-warn) 14%, transparent);
  color: var(--st-warn);
}

.st-rn-area {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.st-rn-area + .st-rn-area {
  margin-top: 8px;
}

.st-rn-area-tag {
  display: inline-flex;
  align-items: center;
  width: fit-content;
  margin: 0;
  padding: 2px 8px;
  border-radius: 6px;
  background: color-mix(in srgb, var(--st-ink) 5%, transparent);
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.4;
}

.st-rn-section.is-breaking .st-rn-area-tag {
  background: color-mix(in srgb, var(--st-warn) 12%, transparent);
  color: var(--st-warn);
}

.st-rn-list {
  display: flex;
  flex-direction: column;
  gap: 7px;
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
  top: 0.68em;
  width: 4.5px;
  height: 4.5px;
  border-radius: 999px;
  background: var(--st-ink-3);
  opacity: 0.58;
}

.st-rn-section.is-breaking .st-rn-item::before {
  background: var(--st-warn);
  opacity: 0.9;
}

.st-rn-item.is-detailed .st-rn-item-text {
  color: var(--st-ink);
  font-weight: 600;
}

.st-rn-item-detail {
  margin: 2px 0 0;
  color: var(--st-ink-2);
  font-size: 12.5px;
  line-height: 1.55;
  font-weight: 400;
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

/* 按版本卡片列表（无孤立左竖轴） */
.st-rn-releases {
  display: flex;
  flex-direction: column;
  gap: 18px;
}

.st-rn-release-block {
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  overflow: hidden;
}

.st-rn-release-block.is-pending {
  border-color: color-mix(in srgb, var(--st-brand) 30%, var(--st-line));
}

.st-rn-release-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 14px;
  padding: 12px 16px;
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-bg-soft) 68%, var(--st-bg));
}

.st-rn-release-title-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.st-rn-release-ver {
  color: var(--st-ink);
  font-size: 15px;
  font-weight: 700;
  letter-spacing: -0.015em;
  font-variant-numeric: tabular-nums;
}

.st-rn-release-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  color: var(--st-ink-3);
  font-size: 12px;
}

.st-rn-release-body {
  padding: 16px;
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

.st-rn-more-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: center;
  gap: 10px;
  margin-top: 22px;
  padding-top: 14px;
  border-top: 1px dashed var(--st-line);
  color: var(--st-ink-3);
  font-size: 12px;
}

@media (prefers-reduced-motion: reduce) {
  .st-rn-tab,
  .st-rn-seg-btn,
  .st-rn-outline-btn,
  .st-rn-ver-tile,
  .st-rn-stat-chip {
    transition: none;
  }
}

@media (max-width: 639px) {
  .st-rn-head-icon-btn {
    width: 34px;
    height: 34px;
  }
  .st-rn-toolbar {
    padding: 0 14px;
    gap: 6px 10px;
  }
  .st-rn-tab {
    height: 40px;
    padding: 0 8px;
  }
  .st-rn-seg-btn {
    height: 34px;
    padding: 0 10px;
  }
  .st-rn-scroll {
    padding: 14px 14px 22px;
  }
  .st-rn-hero {
    padding: 13px;
    margin-bottom: 16px;
  }
  .st-rn-hero-version {
    font-size: 16px;
  }
  .st-rn-stat-chip {
    min-height: 34px;
  }
  .st-rn-ver-pill {
    min-height: 34px;
    padding: 0 12px;
  }
  .st-rn-section.is-breaking {
    padding: 12px 13px;
  }
  .st-rn-release-head {
    padding: 11px 13px;
  }
  .st-rn-release-body {
    padding: 13px;
  }
  .st-rn-item,
  .st-rn-paragraph {
    font-size: 13px;
  }
}
</style>
