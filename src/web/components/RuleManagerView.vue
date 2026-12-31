<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import { stableSerialize } from "../composables/useDraft";
import type {
  DynamicRule,
  RuleDetail,
  RuleDraftInput,
  RuleEntrySpec,
  RuleGroupSpec,
  RuleInspection,
  RuleIssue,
  RuleParseResponse,
  RulePostprocessProfile,
  RulePreview,
  RuleSetSummary,
  RuleSourceInfo,
  RuleSpec,
  RuleStats,
  RuleSummary,
  RuleValidation,
} from "@shared/types";
import {
  ArrowLeft,
  CircleAlert,
  Clock,
  Download,
  Eye,
  FileText,
  Globe,
  History,
  Lock,
  MoreHorizontal,
  PanelRightClose,
  PanelRightOpen,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  ScanSearch,
  Search,
  Send,
  Trash2,
  Upload,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import RuleSourceDialog from "./rule-manager/RuleSourceDialog.vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatFullTime, formatTime } from "../format";
import { POPUP_OFFSET } from "../popupOffset";
import { planGroupRemoval, type GroupRemovalStrategy } from "../ruleGroups";
import { ruleStatusLabel } from "../ruleCenterUi";
import {
  BUILTIN_GROUP_TARGETS,
  cloneData,
  computeRuleDiff,
  createEmptyEntry,
  expandLegacyEntries,
  insertEntriesBeforeFinal,
  preserveLegacyEntries,
  renameGroupInSpec,
  type RuleDiffItem,
  type RuleDraftSnapshot,
  type RuleForkPayload,
  type RuleKindFilter,
} from "./rule-manager/ruleStudio";
import RuleDiagnosticsPanel from "./rule-manager/RuleDiagnosticsPanel.vue";
import RuleDynamicPanel from "./rule-manager/RuleDynamicPanel.vue";
import RuleEntryTable from "./rule-manager/RuleEntryTable.vue";
import RuleExportDialog from "./rule-manager/RuleExportDialog.vue";
import RuleGroupSidebar, { type GroupFilterKey } from "./rule-manager/RuleGroupSidebar.vue";
import RuleImportDialog from "./rule-manager/RuleImportDialog.vue";
import RuleRevisionDialog from "./rule-manager/RuleRevisionDialog.vue";
import RuleSetPanel from "./rule-manager/RuleSetPanel.vue";
import RuleInspectReportDialog from "./rule-inspect/RuleInspectReportDialog.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import UiConfirmPopover from "./ui/UiConfirmPopover.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import EmptyState from "./ui/EmptyState.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiScrollArea from "./ui/UiScrollArea.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = withDefaults(
  defineProps<{
    pendingFork?: RuleForkPayload | null;
  }>(),
  { pendingFork: null },
);

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  openPublic: [];
  forkConsumed: [];
}>();

interface RuleDraft {
  id: string;
  name: string;
  description: string;
  status: string;
  source: RuleSourceInfo;
  spec: RuleSpec;
  profile: RulePostprocessProfile;
  createdAt: number;
  updatedAt: number;
  publishedAt?: number | null;
}

type ViewMode = "library" | "workspace";
type MobilePane = "rules" | "groups" | "dynamic" | "diag";

const view = ref<ViewMode>("library");
const mobilePane = ref<MobilePane>("rules");
const diagOpen = ref(true);
const kindFilter = ref<RuleKindFilter>("all");
const kindTabs = computed(() => [
  { value: "all", label: t("admin.all") },
  { value: "inline", label: t("ruleEditor.inline") },
  { value: "url", label: t("ruleEditor.remoteRuleset") },
  { value: "ruleset", label: t("rules.localRuleSetTag") },
] as const);
const revisionDialogOpen = ref(false);
const selectedGroupFilter = ref<GroupFilterKey>("__all__");
const highlightedEntryId = ref("");
const pendingFocusEntryId = ref("");

// ---------------------------------------------------------------------------
// Library list
// ---------------------------------------------------------------------------

const rules = ref<RuleSummary[]>([]);
const ruleSets = ref<RuleSetSummary[]>([]);
const loadingRuleSets = ref(false);
const ruleSetsLoaded = ref(false);
const libraryTab = ref<"rules" | "rulesets">("rules");
const ruleSetPanelRef = ref<InstanceType<typeof RuleSetPanel> | null>(null);
const publicBaseUrl = ref("");
const loadingRules = ref(true);
const rulesLoaded = ref(false);
const rulesError = ref("");
const ruleQuery = ref("");
const ruleFilter = ref<string>("all");
const exposureFilter = ref<string>("all");
const ruleSort = ref<string>("updated");
const defaultRuleGroup = ref("");

const libraryStats = computed(() => {
  const published = rules.value.filter((rule) => rule.status === "published").length;
  const draftCount = rules.value.filter((rule) => rule.status !== "published").length;
  const exposed = rules.value.filter((rule) => rule.publicGroups.length > 0).length;
  return { total: rules.value.length, published, draft: draftCount, exposed };
});

const statusFilterOptions = computed(() => [
  { value: "all", label: t("admin.all"), count: libraryStats.value.total },
  { value: "published", label: t("inspection.published"), count: libraryStats.value.published },
  { value: "draft", label: t("inspection.drafts"), count: libraryStats.value.draft },
]);

const exposureFilterOptions = computed(() => [
  { value: "all", label: t("rules.allVisibility") },
  { value: "exposed", label: t("rules.ruleConfigs") },
  { value: "unexposed", label: t("rules.notRuleConfigs") },
]);

const sortOptions = computed(() => [
  { value: "updated", label: t("admin.lastUpdated") },
  { value: "entries", label: t("rules.mostRuleEntries") },
  { value: "name", label: t("rules.nameZ") },
]);

const filteredRules = computed(() => {
  const query = ruleQuery.value.trim().toLowerCase();
  const list = rules.value.filter((rule) => {
    if (ruleFilter.value === "published" && rule.status !== "published") return false;
    if (ruleFilter.value === "draft" && rule.status === "published") return false;
    if (exposureFilter.value === "exposed" && rule.publicGroups.length === 0) return false;
    if (exposureFilter.value === "unexposed" && rule.publicGroups.length > 0) return false;
    if (!query) return true;
    const haystack = [
      rule.name,
      rule.description,
      rule.source.label,
      rule.source.group,
      rule.source.url,
      ...rule.publicGroups,
    ]
      .join(" ")
      .toLowerCase();
    return haystack.includes(query);
  });
  const sorted = [...list];
  sorted.sort((a, b) => {
    if (ruleSort.value === "name") return a.name.localeCompare(b.name, localeTag());
    if (ruleSort.value === "entries") {
      const diff = b.stats.enabledEntries - a.stats.enabledEntries;
      if (diff !== 0) return diff;
      return b.updatedAt - a.updatedAt || a.name.localeCompare(b.name, localeTag());
    }
    return b.updatedAt - a.updatedAt || a.name.localeCompare(b.name, localeTag());
  });
  return sorted;
});

const activeStatusIndex = computed(() =>
  Math.max(0, statusFilterOptions.value.findIndex((option) => option.value === ruleFilter.value)),
);

async function loadRules() {
  loadingRules.value = true;
  rulesError.value = "";
  try {
    const result = await api.rules();
    rules.value = Array.isArray(result.rules) ? result.rules : [];
    rulesLoaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    if (rulesLoaded.value) {
      emit("notify", t("rules.failedRefreshRulesError", { error: message }), "err");
    } else {
      rulesError.value = message;
    }
  } finally {
    loadingRules.value = false;
  }
}

async function loadRuleSets() {
  loadingRuleSets.value = true;
  try {
    const result = await api.ruleSets();
    ruleSets.value = Array.isArray(result.ruleSets) ? result.ruleSets : [];
    ruleSetsLoaded.value = true;
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
  } finally {
    loadingRuleSets.value = false;
  }
}

async function loadDefaultGroup() {
  if (defaultRuleGroup.value) return;
  try {
    const result = await api.ruleSources();
    if (result.defaultGroup) defaultRuleGroup.value = result.defaultGroup;
  } catch {
    // ignore fallback error
  }
}

function statusBadgeClass(status: string): string {
  return status === "published" ? "st-rule-badge--ok" : "st-rule-badge--draft";
}

const sourceDialogOpen = ref(false);

// ---------------------------------------------------------------------------
// Workspace draft
// ---------------------------------------------------------------------------

const readOnlyMode = ref(false);
const draft = ref<RuleDraft>(emptyDraft());
const savedSnapshot = ref<RuleDraftSnapshot | null>(null);
const savedSignature = ref("");
const publicGroups = ref<string[]>([]);
const publicUrl = ref("");
const currentIsPreset = ref(false);
const currentPresetModifiedFlag = ref(false);
const errorsName = ref("");
const savingDraft = ref(false);

function emptyDraft(): RuleDraft {
  return {
    id: "",
    name: "",
    description: "",
    status: "draft",
    source: { kind: "manual", label: "", group: "", url: "" },
    spec: {
      entries: [],
      groups: [],
      options: { enableRuleGenerator: true, overwriteOriginalRules: true, clashRuleBase: "", extraLines: [] },
    },
    profile: {
      baseSource: "builtin",
      upstreamUrl: "",
      regionNamingFormat: "",
      regionFallbackName: "",
      regionFallbackEnabled: true,
      regionPruneUnused: true,
      regionGroupTemplate: { type: "url-test", url: "http://www.gstatic.com/generate_204", interval: 300, timeout: null, tolerance: 50 },
      regionSelectors: { all: [], regions: [], append: [], keep: [], none: [], preferred: {} },
      regionAliases: [],
      extraRules: [],
      removedGroups: [],
      dropDirectOnlyGroups: true,
      preventDnsLeak: true,
      autoRenameNodes: false,
      nodeRenameKeepTraits: true,
    },
    createdAt: 0,
    updatedAt: 0,
    publishedAt: null,
  };
}

function makeSnapshot(d: RuleDraft): RuleDraftSnapshot {
  return cloneData({
    name: d.name,
    description: d.description,
    spec: d.spec,
    profile: d.profile,
  });
}

function applySnapshot(snap: RuleDraftSnapshot) {
  draft.value.name = snap.name;
  draft.value.description = snap.description;
  draft.value.spec = cloneData(snap.spec);
  draft.value.profile = cloneData(snap.profile);
}

function detailToDraft(detail: DynamicRule | RuleDetail): RuleDraft {
  return cloneData({
    id: detail.id,
    name: detail.name,
    description: detail.description,
    status: detail.status,
    source: detail.source,
    spec: detail.spec,
    profile: detail.profile,
    createdAt: detail.createdAt,
    updatedAt: detail.updatedAt,
    publishedAt: detail.publishedAt ?? null,
  });
}

let legacyEntries: ReturnType<typeof expandLegacyEntries> = null;

function draftPayload(): RuleDraftInput {
  const current = draft.value;
  const payload = {
    name: current.name.trim(),
    description: current.description.trim(),
    source: cloneData(current.source),
    spec: cloneData(current.spec),
    profile: cloneData(current.profile),
  };
  preserveLegacyEntries(payload.spec, payload.profile, legacyEntries);
  return payload;
}

const currentRuleId = computed(() => draft.value.id || "");
const isPublished = computed(() => draft.value.status === "published");
const workspaceDirty = ref(false);
let dirtyTimer: ReturnType<typeof setTimeout> | null = null;

function recomputeDirtyNow() {
  if (dirtyTimer) {
    clearTimeout(dirtyTimer);
    dirtyTimer = null;
  }
  workspaceDirty.value =
    view.value === "workspace" &&
    !readOnlyMode.value &&
    stableSerialize(draft.value) !== savedSignature.value;
}

function scheduleDirtyCheck() {
  if (view.value !== "workspace" || readOnlyMode.value) {
    workspaceDirty.value = false;
    return;
  }
  if (dirtyTimer) clearTimeout(dirtyTimer);
  dirtyTimer = setTimeout(() => {
    dirtyTimer = null;
    recomputeDirtyNow();
  }, 180);
}

const diffSummary = computed(() => {
  if (view.value !== "workspace" || !workspaceDirty.value) {
    return { items: [], addedCount: 0, removedCount: 0, modifiedCount: 0 };
  }
  return computeRuleDiff(savedSnapshot.value, draft.value);
});

const targetOptions = computed(() => {
  const seen = new Set<string>();
  const out: Array<{ label: string; value: string }> = [];
  for (const group of draft.value.spec.groups) {
    const name = group.name.trim();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    out.push({ label: name, value: name });
  }
  for (const builtin of BUILTIN_GROUP_TARGETS) {
    if (seen.has(builtin)) continue;
    seen.add(builtin);
    out.push({ label: builtin, value: builtin });
  }
  return out;
});

function applyBaseline() {
  legacyEntries = expandLegacyEntries(draft.value.spec, draft.value.profile);
  savedSnapshot.value = makeSnapshot(draft.value);
  savedSignature.value = stableSerialize(draft.value);
  workspaceDirty.value = false;
}

const currentRuleForDiff = computed<DynamicRule>(() => {
  const rule = draft.value;
  return legacyEntries ? { ...rule, ...draftPayload() } : rule;
});

function setDetail(detail: RuleDetail) {
  draft.value = detailToDraft(detail);
  publicGroups.value = [...(detail.publicGroups ?? [])];
  publicUrl.value = detail.publicUrl ?? "";
  currentIsPreset.value = Boolean(detail.isPreset);
  currentPresetModifiedFlag.value = Boolean(detail.presetModified);
  applyBaseline();
}

function handleRevisionRestored(detail: RuleDetail) {
  setDetail(detail);
  validation.value = null;
  preview.value = null;
  errorsName.value = "";
  void runValidate();
  void loadRules();
  emit("notify", t("rules.restoredRevisionDraftReviewRepublishReady"), "ok");
}

const importDialogOpen = ref(false);
const exportDialogOpen = ref(false);
const exportTarget = ref<{
  ruleId: string;
  name: string;
  description: string;
  spec: RuleSpec;
  profile: RulePostprocessProfile;
} | null>(null);
const exportingRule = ref(false);

async function exportCurrentRule(): Promise<void> {
  const rule = currentRuleForDiff.value;
  exportTarget.value = {
    ruleId: currentRuleId.value || "",
    name: draft.value.name.trim() || t("inspection.unnamedRule"),
    description: draft.value.description,
    spec: cloneData(rule.spec),
    profile: cloneData(rule.profile),
  };
  exportDialogOpen.value = true;
}

async function exportRuleBySummary(rule: RuleSummary): Promise<void> {
  if (exportingRule.value) return;
  exportingRule.value = true;
  try {
    const detail = await api.ruleDetail(rule.id);
    exportTarget.value = {
      ruleId: detail.id,
      name: detail.name,
      description: detail.description,
      spec: cloneData(detail.spec),
      profile: cloneData(detail.profile),
    };
    exportDialogOpen.value = true;
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("rules.failedExportRule"), "err");
  } finally {
    exportingRule.value = false;
  }
}

function handleOpenExistingRule(ruleId: string): void {
  const target = rules.value.find((item) => item.id === ruleId);
  if (target) {
    void openRule(target, false);
  }
}

function handleRuleImported(detail: RuleDetail): void {
  setDetail(detail);
  readOnlyMode.value = false;
  selectGroup("__all__");
  validation.value = null;
  preview.value = null;
  errorsName.value = "";
  view.value = "workspace";
  void runValidate();
  void loadRules();
  emit("notify", t("rules.importedNewDraftReviewBeforePublishing"), "ok");
}

function enterNewDraft(response: RuleParseResponse) {
  draft.value = {
    id: "",
    name: response.source.label || "",
    description: "",
    status: "draft",
    source: cloneData(response.source),
    spec: cloneData(response.spec),
    profile: cloneData(response.profile),
    createdAt: 0,
    updatedAt: 0,
    publishedAt: null,
  };
  publicGroups.value = [];
  publicUrl.value = "";
  currentIsPreset.value = false;
  currentPresetModifiedFlag.value = false;
  readOnlyMode.value = false;
  selectGroup("__all__");
  validation.value = response.validation ?? null;
  preview.value = null;
  errorsName.value = "";
  applyBaseline();
  view.value = "workspace";
  void runValidate();
}

async function openRule(rule: RuleSummary, readOnly = false) {
  try {
    const detail = await api.ruleDetail(rule.id);
    setDetail(detail);
    readOnlyMode.value = readOnly;
    selectGroup("__all__");
    validation.value = null;
    preview.value = null;
    errorsName.value = "";
    view.value = "workspace";
    void runValidate();
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
  }
}

function openRuleForPublish(rule: RuleSummary) {
  void openRule(rule, false).then(() => {
    if (view.value === "workspace") void openPublishDialog();
  });
}

function enterReadOnly() {
  recomputeDirtyNow();
  if (workspaceDirty.value) return;
  readOnlyMode.value = true;
}

function enterEditMode() {
  readOnlyMode.value = false;
  recomputeDirtyNow();
}

function revertDraft() {
  if (!savedSnapshot.value) return;
  applySnapshot(savedSnapshot.value);
  workspaceDirty.value = false;
  scheduleValidate(180);
}

function revertAllDiff() {
  if (readOnlyMode.value || !savedSnapshot.value) return;
  revertDraft();
  emit("notify", t("rules.revertedAllChanges"), "ok");
}

function revertDiffItem(item: RuleDiffItem) {
  if (readOnlyMode.value || !savedSnapshot.value) return;
  const base = savedSnapshot.value;
  const target = item.revertTarget;
  if (target.type === "name") {
    draft.value.name = base.name;
  } else if (target.type === "entry") {
    const baseIdx = base.spec.entries.findIndex((e) => e.id === target.entryId);
    const currIdx = draft.value.spec.entries.findIndex((e) => e.id === target.entryId);
    if (baseIdx < 0) {
      if (currIdx >= 0) draft.value.spec.entries.splice(currIdx, 1);
    } else if (currIdx < 0) {
      const insertAt = Math.min(baseIdx, draft.value.spec.entries.length);
      draft.value.spec.entries.splice(insertAt, 0, cloneData(base.spec.entries[baseIdx]!));
    } else {
      draft.value.spec.entries[currIdx] = cloneData(base.spec.entries[baseIdx]!);
    }
  } else if (target.type === "entryOrder") {
    const currById = new Map(draft.value.spec.entries.map((e) => [e.id, e]));
    const baseIds = new Set(base.spec.entries.map((e) => e.id));
    const reordered = [
      ...base.spec.entries.filter((e) => currById.has(e.id)).map((e) => currById.get(e.id)!),
      ...draft.value.spec.entries.filter((e) => !baseIds.has(e.id)),
    ];
    draft.value.spec.entries = reordered;
  } else if (target.type === "group") {
    const baseIdx = base.spec.groups.findIndex((g) => g.name === target.groupName);
    const currIdx = draft.value.spec.groups.findIndex((g) => g.name === target.groupName);
    if (baseIdx < 0) {
      if (currIdx >= 0) draft.value.spec.groups.splice(currIdx, 1);
      if (selectedGroupFilter.value === target.groupName) selectedGroupFilter.value = "__all__";
    } else if (currIdx < 0) {
      const insertAt = Math.min(baseIdx, draft.value.spec.groups.length);
      draft.value.spec.groups.splice(insertAt, 0, cloneData(base.spec.groups[baseIdx]!));
    } else {
      draft.value.spec.groups[currIdx] = cloneData(base.spec.groups[baseIdx]!);
    }
  } else if (target.type === "groupOrder") {
    const currByName = new Map(draft.value.spec.groups.map((g) => [g.name, g]));
    const baseNames = new Set(base.spec.groups.map((g) => g.name));
    const reordered = [
      ...base.spec.groups.filter((g) => currByName.has(g.name)).map((g) => currByName.get(g.name)!),
      ...draft.value.spec.groups.filter((g) => !baseNames.has(g.name)),
    ];
    draft.value.spec.groups = reordered;
  } else if (target.type === "profile") {
    draft.value.profile = cloneData(base.profile);
  }
  recomputeDirtyNow();
  scheduleValidate(180);
  emit("notify", t("rules.revertedChange"), "ok");
}

function selectGroup(key: GroupFilterKey) {
  selectedGroupFilter.value = key;
  selectKind("all");
}

function selectKind(kind: RuleKindFilter) {
  if (selectedGroupFilter.value === "__final__" && (kind === "url" || kind === "ruleset")) {
    selectedGroupFilter.value = "__all__";
  }
  kindFilter.value = kind;
  mobilePane.value = "rules";
}

function locateEntryById(entryId: string) {
  selectGroup("__all__");
  flashHighlight(entryId);
}

function requestBackToLibrary() {
  recomputeDirtyNow();
  if (!workspaceDirty.value) {
    view.value = "library";
    return;
  }
  askConfirm(
    t("admin.discardUnsavedChanges"),
    t("rules.leaveWarning"),
    t("rules.discardChanges"),
    () => {
      view.value = "library";
    },
    "danger",
  );
}

// ---------------------------------------------------------------------------
// Fork integration from Rule Inspect
// ---------------------------------------------------------------------------

async function handleIncomingFork(payload: RuleForkPayload) {
  emit("forkConsumed");
  try {
    if (payload.kind === "rule" && payload.ruleId) {
      const detail = await api.ruleDetail(payload.ruleId);
      setDetail(detail);
      readOnlyMode.value = false;
      selectGroup("__all__");
      view.value = "workspace";
      void runValidate();
      emit("notify", t("rules.ruleOpenedEditing"), "ok");
      return;
    }
    const response = await api.parseRuleSource({
      kind: payload.kind,
      label: payload.name || "",
      url: payload.url || "",
      builtinId: payload.builtinId,
      content: payload.content,
    });
    enterNewDraft(response);
    emit("notify", t("rules.draftForkedInspectionReport"), "ok");
  } catch (err) {
    emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
  }
}

watch(
  () => props.pendingFork,
  (fork) => {
    if (fork) void handleIncomingFork(fork);
  },
  { immediate: true },
);

// ---------------------------------------------------------------------------
// Validation & preview
// ---------------------------------------------------------------------------

const validation = ref<RuleValidation | null>(null);
const validating = ref(false);
const validationError = ref("");
const preview = ref<RulePreview | null>(null);
const previewLoading = ref(false);
const routeTesting = ref(false);
const routeTestInput = ref("");

let validateSeq = 0;
let previewSeq = 0;
let validateTimer: ReturnType<typeof setTimeout> | null = null;

const issues = computed<RuleIssue[]>(() => validation.value?.issues ?? []);
const errorCount = computed(() => issues.value.filter((i) => i.severity === "error").length);

async function runValidate() {
  if (view.value !== "workspace") return;
  const seq = ++validateSeq;
  validating.value = true;
  validationError.value = "";
  try {
    const result = await api.validateRule({
      name: draft.value.name,
      spec: cloneData(draft.value.spec),
      profile: cloneData(draft.value.profile),
    });
    if (seq !== validateSeq) return;
    validation.value = result;
  } catch (err) {
    if (seq !== validateSeq) return;
    validationError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    if (seq === validateSeq) validating.value = false;
  }
}

function cancelScheduledValidate() {
  if (validateTimer) {
    clearTimeout(validateTimer);
    validateTimer = null;
  }
}

function scheduleValidate(delay = 350) {
  if (view.value !== "workspace") return;
  cancelScheduledValidate();
  validateTimer = setTimeout(() => {
    validateTimer = null;
    void runValidate();
  }, delay);
}

async function fetchPreview(options: { routeTest?: boolean } = {}) {
  if (view.value !== "workspace") return;
  const seq = ++previewSeq;
  if (options.routeTest) routeTesting.value = true;
  else previewLoading.value = true;
  try {
    const result = await api.previewRule({
      name: draft.value.name,
      spec: cloneData(draft.value.spec),
      profile: cloneData(draft.value.profile),
      routeTest: routeTestInput.value.trim() || undefined,
    });
    if (seq !== previewSeq) return;
    preview.value = result;
    if (result.validation) validation.value = result.validation;
  } catch (err) {
    if (seq === previewSeq) {
      emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
    }
  } finally {
    if (seq === previewSeq) {
      previewLoading.value = false;
      routeTesting.value = false;
    }
  }
}

function runRouteTest() {
  if (routeTesting.value) return;
  void fetchPreview({ routeTest: true });
}

function flashHighlight(entryId: string) {
  highlightedEntryId.value = "";
  requestAnimationFrame(() => {
    highlightedEntryId.value = entryId;
    setTimeout(() => {
      if (highlightedEntryId.value === entryId) highlightedEntryId.value = "";
    }, 2400);
  });
}

function locateIssue(issue: RuleIssue) {
  if (issue.entryId) locateEntryById(issue.entryId);
  else if (issue.field === "profile") mobilePane.value = "dynamic";
  else if (issue.field === "groups") mobilePane.value = "groups";
  else selectGroup("__all__");
}

const INI_COPY_KEY = "rule-ini";
const { isCopied, markCopied } = useCopyFeedback();

async function copyRenderedIni() {
  if (!preview.value?.renderedIni) {
    await fetchPreview();
  }
  if (!preview.value?.renderedIni) return;
  try {
    await copyToClipboard(preview.value.renderedIni);
    markCopied(INI_COPY_KEY);
    emit("notify", t("rules.iniContentCopied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

watch(
  draft,
  () => {
    if (view.value !== "workspace") return;
    scheduleDirtyCheck();
  },
  { deep: true },
);

// ---------------------------------------------------------------------------
// Entry & group mutations
// ---------------------------------------------------------------------------

function onAddEntry(kind: "inline" | "url" | "ruleset" | "final", target?: string) {
  if (readOnlyMode.value) return;
  cancelScheduledValidate();
  const resolvedTarget = target || draft.value.spec.groups[0]?.name || "DIRECT";
  if (kind === "final") {
    const entry = createEmptyEntry("inline", resolvedTarget);
    entry.value = "FINAL";
    draft.value.spec.entries.push(entry);
    flashHighlight(entry.id);
    scheduleValidate(180);
    return;
  }
  if (kind === "ruleset") {
    const firstId = ruleSets.value[0]?.id ?? "";
    const entry = createEmptyEntry("ruleset", resolvedTarget);
    entry.value = firstId;
    draft.value.spec.entries.unshift(entry);
    flashHighlight(entry.id);
    scheduleValidate(180);
    return;
  }
  const entry = createEmptyEntry(kind, resolvedTarget);
  // Insert single manually added rules at the top so the new card appears
  // immediately in front of the user (and has top priority in Clash matching).
  draft.value.spec.entries.unshift(entry);
  flashHighlight(entry.id);
  pendingFocusEntryId.value = entry.id;
}

function onRemoveEntry(index: number) {
  if (readOnlyMode.value) return;
  draft.value.spec.entries.splice(index, 1);
  scheduleValidate(180);
}

function onMoveEntry(fromIndex: number, toIndex: number) {
  if (readOnlyMode.value) return;
  const list = draft.value.spec.entries;
  if (fromIndex < 0 || toIndex < 0 || fromIndex >= list.length || toIndex >= list.length) return;
  const [moved] = list.splice(fromIndex, 1);
  if (moved) list.splice(toIndex, 0, moved);
  scheduleValidate(180);
}

function onUpdateEntry(index: number, patch: Partial<RuleEntrySpec>) {
  if (readOnlyMode.value) return;
  const entry = draft.value.spec.entries[index];
  if (!entry) return;
  const isDiscrete = patch.enabled !== undefined || patch.target !== undefined;
  Object.assign(entry, patch);
  if (isDiscrete) {
    scheduleValidate(180);
  }
}

function onBulkInsert(incoming: RuleEntrySpec[]) {
  if (readOnlyMode.value || !incoming.length) return;
  if (incoming.some((entry) => entry.target !== selectedGroupFilter.value) && selectedGroupFilter.value !== "__all__") {
    selectGroup("__all__");
  } else if (incoming.some((entry) => entry.kind !== kindFilter.value)) {
    selectKind("all");
  }
  insertEntriesBeforeFinal(draft.value.spec.entries, incoming);
  if (incoming[0]) flashHighlight(incoming[0].id);
  emit("notify", t("rules.insertedCountRules", { count: incoming.length }), "ok");
  scheduleValidate(180);
}

function onBatchTarget(ids: string[], target: string) {
  if (readOnlyMode.value || !ids.length) return;
  const set = new Set(ids);
  for (const entry of draft.value.spec.entries) {
    if (set.has(entry.id)) entry.target = target;
  }
  emit("notify", t("rules.updatedTargetGroupCountRules", { count: ids.length }), "ok");
  scheduleValidate(180);
}

function onBatchEnable(ids: string[], enabled: boolean) {
  if (readOnlyMode.value || !ids.length) return;
  const set = new Set(ids);
  for (const entry of draft.value.spec.entries) {
    if (set.has(entry.id)) entry.enabled = enabled;
  }
  scheduleValidate(180);
}

function onBatchDelete(ids: string[]) {
  if (readOnlyMode.value || !ids.length) return;
  const set = new Set(ids);
  draft.value.spec.entries = draft.value.spec.entries.filter((entry) => !set.has(entry.id));
  emit("notify", t("rules.deletedCountRules", { count: ids.length }), "ok");
  scheduleValidate(180);
}

function onCreateGroup(group: RuleGroupSpec) {
  if (readOnlyMode.value) return;
  draft.value.spec.groups.push(group);
  selectGroup(group.name);
  emit("notify", t("rules.createdGroupName", { name: group.name }), "ok");
  scheduleValidate(180);
}

function onUpdateGroup(oldName: string, updated: RuleGroupSpec) {
  if (readOnlyMode.value) return;
  let spec = draft.value.spec;
  if (oldName !== updated.name) {
    spec = renameGroupInSpec(spec, oldName, updated.name);
    if (selectedGroupFilter.value === oldName) {
      selectedGroupFilter.value = updated.name;
    }
  }
  const idx = spec.groups.findIndex((g) => g.name === updated.name || g.name === oldName);
  if (idx >= 0) spec.groups[idx] = updated;
  draft.value.spec = spec;
  emit("notify", t("rules.updatedGroupName", { name: updated.name }), "ok");
  scheduleValidate(180);
}

function onMoveGroup(fromIndex: number, toIndex: number) {
  if (readOnlyMode.value) return;
  const list = draft.value.spec.groups;
  if (fromIndex < 0 || toIndex < 0 || fromIndex >= list.length || toIndex >= list.length || fromIndex === toIndex) return;
  const [moved] = list.splice(fromIndex, 1);
  if (moved) list.splice(toIndex, 0, moved);
  scheduleValidate(180);
}

const groupRemovalOpen = ref(false);
const pendingGroupRemoval = ref<RuleGroupSpec | null>(null);
const groupRemovalStrategy = ref<GroupRemovalStrategy>("retarget");

const groupRemovalPlan = computed(() =>
  pendingGroupRemoval.value
    ? planGroupRemoval(draft.value.spec, [pendingGroupRemoval.value.name], groupRemovalStrategy.value)
    : null,
);

const groupRemovalOptions = computed<
  Array<{ value: GroupRemovalStrategy; label: string; description: string }>
>(() => [
  {
    value: "retarget",
    label: t("rules.preserveRoutingRecommended"),
    description: t("rules.redirectToFirstMember"),
  },
  {
    value: "direct",
    label: t("rules.changeDirect"),
    description: t("rules.keepRulesButPointEveryTarget"),
  },
  {
    value: "delete",
    label: t("rules.deleteReferencingRules"),
    description: t("rules.deleteRegularRulesReferenceGroupFinal"),
  },
]);

function requestRemoveGroup(group: RuleGroupSpec) {
  if (readOnlyMode.value) return;
  pendingGroupRemoval.value = group;
  groupRemovalStrategy.value = "retarget";
  groupRemovalOpen.value = true;
}

function closeGroupRemoval() {
  groupRemovalOpen.value = false;
  pendingGroupRemoval.value = null;
}

function confirmGroupRemoval() {
  const group = pendingGroupRemoval.value;
  if (!group) return;
  const plan = planGroupRemoval(draft.value.spec, [group.name], groupRemovalStrategy.value);
  draft.value.spec = plan.spec;
  if (selectedGroupFilter.value === group.name) selectedGroupFilter.value = "__all__";
  const entriesChanged = plan.impact.entriesRetargeted + plan.impact.entriesRemoved;
  emit(
    "notify",
    t("rules.deletedProxyGroupNameUpdatedEntries", {
      name: group.name,
      entries: entriesChanged,
      members: plan.impact.membersRemoved,
    }),
    "ok",
  );
  closeGroupRemoval();
  scheduleValidate(180);
}

// ---------------------------------------------------------------------------
// Save / publish / public config / delete
// ---------------------------------------------------------------------------

async function saveDraft(): Promise<RuleDetail | null> {
  if (savingDraft.value || readOnlyMode.value) return null;
  if (!draft.value.name.trim()) {
    errorsName.value = t("inspection.enterRuleName");
    return null;
  }
  errorsName.value = "";
  savingDraft.value = true;
  try {
    const payload = draftPayload();
    const detail = currentRuleId.value
      ? await api.updateRule(currentRuleId.value, payload)
      : await api.createRule(payload);
    setDetail(detail);
    emit("notify", isPublished.value ? t("rules.ruleSaved") : t("rules.draftSaved"), "ok");
    void runValidate();
    void loadRules();
    return detail;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    emit("notify", message, "err");
    return null;
  } finally {
    savingDraft.value = false;
  }
}

const publishDialogOpen = ref(false);
const publishError = ref("");
const publishing = ref(false);
const publishForm = reactive({
  name: "",
  description: "",
  group: "",
  customGroup: "",
  addToPublicConfig: true,
});
const publicGroupNames = ref<string[]>([]);
const publicGroupCustomValue = "__custom__";

const publicGroupOptions = computed(() => {
  const names = [...publicGroupNames.value];
  const defaultGroup = defaultRuleGroup.value;
  if (defaultGroup && !names.includes(defaultGroup)) names.unshift(defaultGroup);
  return [
    ...names.map((name) => ({ value: name, label: name })),
    { value: publicGroupCustomValue, label: t("rules.customGroup") },
  ];
});

async function loadPublicGroups() {
  try {
    const settings = await api.getSettings();
    const names: string[] = [];
    for (const item of settings.remoteConfigs ?? []) {
      const group = item.group.trim();
      if (group && !names.includes(group)) names.push(group);
    }
    publicGroupNames.value = names;
  } catch {
    // ignore
  }
}

async function openPublishDialog() {
  publishError.value = "";
  await Promise.all([loadPublicGroups(), loadDefaultGroup()]);
  const existingGroup = publicGroups.value[0] || defaultRuleGroup.value || publicGroupNames.value[0] || "";
  publishForm.name = draft.value.name;
  publishForm.description = draft.value.description;
  publishForm.group = existingGroup || publicGroupCustomValue;
  publishForm.customGroup = "";
  publishForm.addToPublicConfig = true;
  publishDialogOpen.value = true;
}

function resolvedPublishGroup(): string {
  return publishForm.group === publicGroupCustomValue
    ? publishForm.customGroup.trim()
    : publishForm.group.trim();
}

async function runValidationBlocking(nameOverride?: string): Promise<RuleValidation> {
  validating.value = true;
  validationError.value = "";
  try {
    const result = await api.validateRule({
      name: nameOverride ?? draft.value.name,
      spec: cloneData(draft.value.spec),
      profile: cloneData(draft.value.profile),
    });
    validation.value = result;
    return result;
  } catch (err) {
    validationError.value = err instanceof Error ? err.message : t("common.unknownError");
    return { ok: false, issues: [], stats: draftStatsFallback() };
  } finally {
    validating.value = false;
  }
}

function draftStatsFallback(): RuleStats {
  const entries = draft.value.spec.entries;
  const enabled = entries.filter((entry) => entry.enabled);
  return {
    entryCount: entries.length,
    enabledEntries: enabled.length,
    urlEntries: enabled.filter((entry) => entry.kind === "url").length,
    inlineEntries: enabled.filter((entry) => entry.kind === "inline").length,
    groupCount: draft.value.spec.groups.length,
    extraRules: draft.value.profile.extraRules.length,
  };
}

async function submitPublish() {
  if (publishing.value) return;
  publishError.value = "";
  const name = publishForm.name.trim();
  if (!name) {
    publishError.value = t("inspection.enterRuleName");
    return;
  }
  const group = resolvedPublishGroup();
  if (publishForm.addToPublicConfig && !group) {
    publishError.value = t("rules.selectEnterRuleConfigGroup");
    return;
  }
  const latest = await runValidationBlocking(name);
  if (!latest.ok) {
    publishError.value = t("rules.validationFailed");
    diagOpen.value = true;
    mobilePane.value = "diag";
    return;
  }
  publishing.value = true;
  try {
    const payload = draftPayload();
    payload.name = name;
    payload.description = publishForm.description.trim();
    let id = currentRuleId.value;
    if (id) {
      await api.updateRule(id, payload);
    } else {
      const created = await api.createRule(payload);
      id = created.id;
      draft.value.id = created.id;
      draft.value.createdAt = created.createdAt;
    }
    const published = await api.publishRule(id, {
      group: publishForm.addToPublicConfig ? group : undefined,
      addToPublicConfig: publishForm.addToPublicConfig,
    });
    setDetail(published);
    publishDialogOpen.value = false;
    emit(
      "notify",
      publishForm.addToPublicConfig ? t("rules.rulePublishedAddedRuleConfigs") : t("rules.rulePublished"),
      "ok",
    );
    void loadRules();
  } catch (err) {
    publishError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    publishing.value = false;
  }
}

const publicDialogOpen = ref(false);
const publicError = ref("");
const publicSaving = ref(false);
const publicForm = reactive({ group: "", customGroup: "" });
const publicDialogRule = ref<{ id: string; publicGroups: string[]; publicUrl: string } | null>(null);

const publicDialogGroups = computed(() => publicDialogRule.value?.publicGroups ?? []);

async function openPublicDialog() {
  if (!currentRuleId.value || !isPublished.value) return;
  publicDialogRule.value = {
    id: currentRuleId.value,
    publicGroups: [...publicGroups.value],
    publicUrl: publicUrl.value,
  };
  publicError.value = "";
  await Promise.all([loadPublicGroups(), loadDefaultGroup()]);
  const current = publicGroups.value[0] || defaultRuleGroup.value || publicGroupNames.value[0] || "";
  publicForm.group = current || publicGroupCustomValue;
  publicForm.customGroup = "";
  publicDialogOpen.value = true;
}

async function openRulePublicDialog(rule: RuleSummary) {
  if (rule.status !== "published") return;
  publicDialogRule.value = {
    id: rule.id,
    publicGroups: [...rule.publicGroups],
    publicUrl: rule.publicUrl,
  };
  publicError.value = "";
  await Promise.all([loadPublicGroups(), loadDefaultGroup()]);
  const current =
    rule.publicGroups[0] || defaultRuleGroup.value || publicGroupNames.value[0] || "";
  publicForm.group = current || publicGroupCustomValue;
  publicForm.customGroup = "";
  publicDialogOpen.value = true;
}

async function savePublicConfig() {
  const target = publicDialogRule.value;
  if (publicSaving.value || !target) return;
  publicError.value = "";
  const group =
    publicForm.group === publicGroupCustomValue
      ? publicForm.customGroup.trim()
      : publicForm.group.trim();
  if (!group) {
    publicError.value = t("rules.selectEnterRuleConfigGroup");
    return;
  }
  publicSaving.value = true;
  try {
    const detail = await api.addRulePublicConfig(target.id, { group });
    if (view.value === "workspace" && currentRuleId.value === target.id) setDetail(detail);
    target.publicGroups = [...(detail.publicGroups ?? [])];
    target.publicUrl = detail.publicUrl ?? "";
    publicDialogOpen.value = false;
    emit("notify", t("rules.ruleConfigGroupUpdated"), "ok");
    void loadRules();
  } catch (err) {
    publicError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    publicSaving.value = false;
  }
}

async function removeFromPublicConfig() {
  const target = publicDialogRule.value;
  if (publicSaving.value || !target) return;
  publicError.value = "";
  publicSaving.value = true;
  try {
    await api.removeRulePublicConfig(target.id);
    if (view.value === "workspace" && currentRuleId.value === target.id) publicGroups.value = [];
    target.publicGroups = [];
    publicDialogOpen.value = false;
    emit("notify", t("rules.removedRuleConfigs"), "ok");
    void loadRules();
  } catch (err) {
    publicError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    publicSaving.value = false;
  }
}

// ---------------------------------------------------------------------------
// Confirm dialog & actions
// ---------------------------------------------------------------------------

const confirmOpen = ref(false);
const confirmTitle = ref("");
const confirmMessage = ref("");
const confirmLabel = ref("");
const confirmTone = ref<"primary" | "danger">("danger");
const confirmLoading = ref(false);
let confirmAction: (() => void | Promise<void>) | null = null;

function askConfirm(
  title: string,
  message: string,
  label: string,
  action: () => void | Promise<void>,
  tone: "primary" | "danger" = "danger",
) {
  confirmTitle.value = title;
  confirmMessage.value = message;
  confirmLabel.value = label;
  confirmTone.value = tone;
  confirmAction = action;
  confirmOpen.value = true;
}

async function onConfirm() {
  if (!confirmAction || confirmLoading.value) return;
  confirmLoading.value = true;
  try {
    await confirmAction();
    confirmOpen.value = false;
  } finally {
    confirmLoading.value = false;
  }
}

function closeConfirm() {
  confirmOpen.value = false;
  confirmAction = null;
}

const restoringPreset = ref(false);
const currentPresetModified = computed(() =>
  Boolean(currentPresetModifiedFlag.value || workspaceDirty.value),
);

function requestResetRule(target: {
  id: string;
  name: string;
  sourceUrl?: string;
}) {
  if (restoringPreset.value || !target.id) return;
  askConfirm(
    t("rules.resetPresetRule"),
    t("rules.confirmResetPresetRule", {
      name: target.name,
      url: target.sourceUrl || target.id,
    }),
    t("admin.resetPreset"),
    async () => {
      restoringPreset.value = true;
      try {
        const detail = await api.resetRule(target.id);
        if (view.value === "workspace" && currentRuleId.value === target.id) {
          setDetail(detail);
          validation.value = null;
          preview.value = null;
          errorsName.value = "";
          void runValidate();
        }
        emit("notify", t("rules.presetRuleRestored"), "ok");
        await loadRules();
      } catch (err) {
        emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
      } finally {
        restoringPreset.value = false;
      }
    },
    "primary",
  );
}

function requestResetCurrent() {
  if (!currentRuleId.value || !currentIsPreset.value) return;
  requestResetRule({
    id: currentRuleId.value,
    name: draft.value.name,
    sourceUrl: draft.value.source.url,
  });
}

function requestDeleteRule(rule: RuleSummary) {
  askConfirm(
    t("rules.deleteRule"),
    rule.isPreset
      ? t("rules.deletingNameAlsoRemovesItsLinked", {
          name: rule.name,
        })
      : t("rules.confirmDeleteLinked", {
          name: rule.name,
        }),
    t("admin.deleteRule"),
    async () => {
      try {
        await api.deleteRule(rule.id);
        emit("notify", t("rules.deletedRuleName", { name: rule.name }), "ok");
        if (view.value === "workspace" && currentRuleId.value === rule.id) {
          view.value = "library";
          validation.value = null;
          preview.value = null;
        }
        void loadRules();
      } catch (err) {
        emit("notify", err instanceof Error ? err.message : t("common.unknownError"), "err");
      }
    },
  );
}

function requestDeleteCurrent() {
  if (!currentRuleId.value) {
    requestBackToLibrary();
    return;
  }
  requestDeleteRule({
    id: currentRuleId.value,
    name: draft.value.name,
    description: draft.value.description,
    status: draft.value.status,
    source: draft.value.source,
    stats: draftStatsFallback(),
    updatedAt: draft.value.updatedAt,
    publishedAt: draft.value.publishedAt,
    publicGroups: publicGroups.value,
    publicUrl: publicUrl.value,
    isPreset: currentIsPreset.value,
  });
}

const inspectReport = ref<RuleInspection | null>(null);
const inspectReportOpen = ref(false);
const inspectingKey = ref("");

async function inspectCurrent() {
  if (inspectingKey.value) return;
  inspectingKey.value = "__current__";
  try {
    if (currentRuleId.value && !workspaceDirty.value) {
      inspectReport.value = await api.inspectRule({ ruleId: currentRuleId.value });
    } else {
      const prev = await api.previewRule({
        name: draft.value.name,
        spec: cloneData(draft.value.spec),
        profile: cloneData(draft.value.profile),
      });
      preview.value = prev;
      inspectReport.value = await api.inspectRule({
        content: prev.renderedIni,
        name: draft.value.name.trim() || undefined,
      });
    }
    inspectReportOpen.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    emit("notify", t("common.ruleInspectionFailedError", { error: message }), "err");
  } finally {
    inspectingKey.value = "";
  }
}

function handleRuleCommand(command: string | number | object, rule: RuleSummary) {
  switch (String(command)) {
    case "readonly":
      void openRule(rule, true);
      break;
    case "inspect":
      void inspectRule(rule);
      break;
    case "export":
      void exportRuleBySummary(rule);
      break;
    case "public-config":
      void openRulePublicDialog(rule);
      break;
    case "reset":
      requestResetRule({
        id: rule.id,
        name: rule.name,
        sourceUrl: rule.source.url,
      });
      break;
    case "delete":
      requestDeleteRule(rule);
      break;
  }
}

function handleWorkspaceCommand(command: string | number | object) {
  switch (String(command)) {
    case "readonly":
      enterReadOnly();
      break;
    case "history":
      revisionDialogOpen.value = true;
      break;
    case "export":
      void exportCurrentRule();
      break;
    case "import":
      importDialogOpen.value = true;
      break;
    case "reset":
      requestResetCurrent();
      break;
    case "delete":
      requestDeleteCurrent();
      break;
  }
}

async function inspectRule(rule: RuleSummary) {
  if (inspectingKey.value) return;
  inspectingKey.value = rule.id;
  try {
    inspectReport.value = await api.inspectRule({ ruleId: rule.id });
    inspectReportOpen.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    emit("notify", t("common.ruleInspectionFailedError", { error: message }), "err");
  } finally {
    inspectingKey.value = "";
  }
}

// ---------------------------------------------------------------------------
// Global keyboard shortcuts & lifecycle
// ---------------------------------------------------------------------------

watch(
  [view, workspaceDirty],
  () => {
    emit("dirtyChange", view.value === "workspace" && workspaceDirty.value, workspaceDirty.value ? 1 : 0);
  },
  { immediate: true },
);

function onKeydown(event: KeyboardEvent) {
  if (view.value !== "workspace" || !workspaceDirty.value) return;
  if (
    publishDialogOpen.value ||
    publicDialogOpen.value ||
    confirmOpen.value ||
    groupRemovalOpen.value
  ) {
    return;
  }
  const mod = event.ctrlKey || event.metaKey;
  if (!mod || event.altKey || event.defaultPrevented) return;
  if (event.key.toLowerCase() === "s") {
    event.preventDefault();
    void saveDraft();
  }
}

function onBeforeUnload(event: BeforeUnloadEvent) {
  if (view.value === "workspace" && workspaceDirty.value) {
    event.preventDefault();
    event.returnValue = "";
  }
}

async function loadLinkBaseUrl() {
  try {
    const links = await api.getLinkSettings();
    publicBaseUrl.value = links.baseUrl;
  } catch {
    // Keep fallback origin if settings call fails
  }
}

onMounted(() => {
  void loadRules();
  void loadRuleSets();
  void loadDefaultGroup();
  void loadLinkBaseUrl();
  window.addEventListener("beforeunload", onBeforeUnload);
  window.addEventListener("keydown", onKeydown);
});

onBeforeUnmount(() => {
  if (validateTimer) clearTimeout(validateTimer);
  if (dirtyTimer) clearTimeout(dirtyTimer);
  window.removeEventListener("beforeunload", onBeforeUnload);
  window.removeEventListener("keydown", onKeydown);
  emit("dirtyChange", false, 0);
});
</script>

<template>
  <div
    class="st-page st-settings-page st-rule-page"
    :class="{ 'st-rule-page--studio': view === 'workspace' }"
  >
    <template v-if="view === 'library'">
      <section class="st-card st-page-intro">
        <div class="st-card-head-main st-page-intro-main">
          <span class="st-head-icon st-head-icon--blue">
            <FileText class="h-3.5 w-3.5" />
          </span>
          <div class="min-w-0">
            <h2 class="st-card-title">{{ t("rules.ruleStudio") }}</h2>
            <p class="st-card-meta">
              {{ t("rules.visuallyManageRulesDynamicRegionPolicies") }}
            </p>
          </div>
        </div>
        <div class="st-page-intro-actions">
          <template v-if="libraryTab === 'rulesets'">
            <UiButton type="button" variant="quiet" size="sm" @click="ruleSetPanelRef?.openImport()">
              <Upload class="h-3.5 w-3.5" />
              {{ t("rules.importRuleSet") }}
            </UiButton>
            <UiButton type="button" variant="primary" size="sm" @click="ruleSetPanelRef?.openCreate()">
              <Plus class="h-3.5 w-3.5" />
              {{ t("rules.newRuleSet") }}
            </UiButton>
          </template>
          <template v-else>
            <UiButton type="button" variant="quiet" size="sm" @click="importDialogOpen = true">
              <Upload class="h-3.5 w-3.5" />
              {{ t("admin.importRule") }}
            </UiButton>
            <UiButton type="button" variant="primary" size="sm" @click="sourceDialogOpen = true">
              <Plus class="h-3.5 w-3.5" />
              {{ t("rules.newRule") }}
            </UiButton>
          </template>
        </div>
      </section>

      <section class="st-card st-stats-card" :aria-label="t('rules.ruleStudio')">
        <div class="st-stats-grid">
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("rules.totalRules") }}</p>
            <p class="st-stat-value">{{ libraryStats.total }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("inspection.published") }}</p>
            <p class="st-stat-value">{{ libraryStats.published }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("inspection.drafts") }}</p>
            <p class="st-stat-value">{{ libraryStats.draft }}</p>
          </div>
          <div class="st-stat-cell">
            <p class="st-stat-label">{{ t("rules.ruleConfigs") }}</p>
            <p class="st-stat-value">{{ libraryStats.exposed }}</p>
          </div>
        </div>
      </section>

      <div class="sg-center-tabs" role="tablist" :aria-label="t('rules.ruleStudio')">
        <button
          type="button"
          role="tab"
          class="sg-center-tab"
          :class="{ 'is-active': libraryTab === 'rules' }"
          :aria-selected="libraryTab === 'rules'"
          @click="libraryTab = 'rules'"
        >
          {{ t("rules.routingRulesTab") }}
          <span class="sg-lib-tab__count">{{ libraryStats.total }}</span>
        </button>
        <button
          type="button"
          role="tab"
          class="sg-center-tab"
          :class="{ 'is-active': libraryTab === 'rulesets' }"
          :aria-selected="libraryTab === 'rulesets'"
          @click="libraryTab = 'rulesets'"
        >
          {{ t("rules.localRuleSets") }}
          <span class="sg-lib-tab__count">{{ ruleSets.length }}</span>
        </button>
      </div>

      <RuleSetPanel
        v-if="libraryTab === 'rulesets'"
        ref="ruleSetPanelRef"
        :rule-sets="ruleSets"
        :loading="loadingRuleSets"
        :loaded="ruleSetsLoaded"
        :public-base-url="publicBaseUrl"
        @refresh="loadRuleSets"
        @changed="() => { void loadRuleSets(); void loadRules(); }"
        @notify="(msg, tone) => emit('notify', msg, tone)"
      />

      <section v-else class="st-card sg-lib-card">
        <div class="sg-lib-toolbar-wrap">
          <div class="sg-lib-toolbar">
            <div class="sg-lib-search">
              <el-input
                v-model="ruleQuery"
                :aria-label="t('admin.searchRules')"
                :placeholder="t('rules.searchRuleNameSourceDescription')"
                clearable
              >
                <template #prefix>
                  <Search class="h-3.5 w-3.5" />
                </template>
              </el-input>
            </div>
            <div class="sg-lib-controls">
              <UiSelect
                v-model="exposureFilter"
                :options="exposureFilterOptions"
                :aria-label="t('rules.filterVisibility')"
                class="sg-lib-select sg-lib-select--exposure"
              />
              <UiSelect
                v-model="ruleSort"
                :options="sortOptions"
                :aria-label="t('admin.sortOrder')"
                class="sg-lib-select sg-lib-select--sort"
              />
            </div>
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              class="sg-lib-refresh"
              :disabled="loadingRules"
              :title="t('admin.refresh')"
              :aria-label="t('admin.refresh')"
              @click="loadRules"
            >
              <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loadingRules }" />
              <span class="sg-lib-refresh-label">{{ t("admin.refresh") }}</span>
            </UiButton>
          </div>
        </div>

          <div class="sg-lib-tabs-row">
            <div class="sg-lib-tabs" role="tablist" :aria-label="t('rules.filterStatus')">
              <button
                v-for="tab in statusFilterOptions"
                :key="tab.value"
                type="button"
                role="tab"
                class="sg-lib-tab"
                :class="{ 'is-active': ruleFilter === tab.value }"
                :aria-selected="ruleFilter === tab.value"
                @click="ruleFilter = tab.value"
              >
                {{ tab.label }}
                <span class="sg-lib-tab__count">{{ tab.count }}</span>
              </button>
              <span
                class="sg-lib-tabs__indicator"
                :style="{ transform: `translateX(${activeStatusIndex * 100}%)` }"
                aria-hidden="true"
              />
            </div>
          </div>

        <div class="sg-lib-body">
          <UiPageLoading v-if="loadingRules && !rulesLoaded" :label="t('rules.loadingRules')" />
          <EmptyState
            v-else-if="rulesError && !rulesLoaded"
            :icon="CircleAlert"
            :title="t('rules.failedLoadRules')"
            :description="rulesError"
          >
            <template #action>
              <UiButton type="button" variant="quiet" size="sm" @click="loadRules">
                {{ t("common.reload") }}
              </UiButton>
            </template>
          </EmptyState>
          <EmptyState
            v-else-if="!rules.length"
            :icon="FileText"
            :title="t('rules.noRulesYet')"
            :description="t('rules.useImportRuleAboveImportProject')"
          />
          <EmptyState
            v-else-if="!filteredRules.length"
            :icon="Search"
            :title="t('rules.noRulesMatchCurrentFilters')"
            :description="t('rules.emptyHint')"
          />
          <ul v-else class="sg-rule-list" role="list">
            <li v-for="rule in filteredRules" :key="rule.id" class="sg-rule-row">
              <div class="sg-rule-main">
                <div class="sg-rule-head">
                  <span
                    class="st-head-icon"
                    :class="rule.status === 'published' ? 'st-head-icon--blue' : 'st-head-icon--amber'"
                    aria-hidden="true"
                  >
                    <FileText v-if="rule.status === 'published'" class="h-3.5 w-3.5" />
                    <Pencil v-else class="h-3.5 w-3.5" />
                  </span>
                  <button type="button" class="sg-rule-name-btn" @click="openRule(rule, false)">
                    {{ rule.name }}
                  </button>
                  <el-tag
                    class="st-pill st-pill--dot"
                    :class="rule.status === 'published' ? 'st-pill--ok' : ''"
                  >
                    {{ ruleStatusLabel(rule.status) }}
                  </el-tag>
                  <el-tag v-if="rule.isPreset" class="st-pill st-pill--accent">
                    {{ t("common.preset") }}
                  </el-tag>
                </div>
                <p v-if="rule.description.trim()" class="sg-rule-desc" :title="rule.description">
                  {{ rule.description }}
                </p>
                <div class="sg-rule-meta">
                  <el-tag v-if="rule.publicGroups.length" class="st-pill st-pill--accent st-pill--compact">
                    <Globe class="h-3 w-3" aria-hidden="true" />
                    {{ t("common.ruleConfig") }} · {{ rule.publicGroups.join(" / ") }}
                  </el-tag>
                  <span v-else class="sg-rule-meta-item">
                    <Globe class="h-3 w-3" aria-hidden="true" />
                    {{ t("rules.notRuleConfigs") }}
                  </span>
                  <span class="sg-rule-meta-item">
                    <FileText class="h-3 w-3" aria-hidden="true" />
                    {{ rule.source.label || t("rules.manualContent") }}
                    <template v-if="rule.source.group"> / {{ rule.source.group }}</template>
                  </span>
                  <span class="sg-rule-meta-item" :title="formatFullTime(rule.updatedAt)">
                    <Clock class="h-3 w-3" aria-hidden="true" />
                    {{ t("rules.updatedTime", { time: formatTime(rule.updatedAt) }) }}
                  </span>
                </div>
                <div class="sg-rule-foot">
                  <div class="sg-rule-metrics">
                    <span class="sg-rule-metric">
                      <strong>
                        {{ rule.stats.enabledEntries + rule.stats.extraRules }}<template v-if="rule.stats.entryCount > rule.stats.enabledEntries"> / {{ rule.stats.entryCount + rule.stats.extraRules }}</template>
                      </strong>
                      <span>{{ t("inspection.ruleEntries") }}</span>
                    </span>
                    <span class="sg-rule-metric">
                      <strong>{{ rule.stats.groupCount }}</strong>
                      <span>{{ t("common.policyGroups") }}</span>
                    </span>
                  </div>
                </div>
              </div>
              <div class="sg-rule-actions">
                <UiButton type="button" variant="primary" size="sm" @click="openRule(rule, false)">
                  <Pencil class="h-3.5 w-3.5" />
                  {{ t("admin.edit") }}
                </UiButton>
                <UiButton
                  v-if="rule.status !== 'published'"
                  type="button"
                  variant="soft"
                  size="sm"
                  @click="openRuleForPublish(rule)"
                >
                  <Send class="h-3.5 w-3.5" />
                  {{ t("rules.publish") }}
                </UiButton>
                <UiButton
                  v-else
                  type="button"
                  variant="quiet"
                  size="sm"
                  :loading="inspectingKey === rule.id"
                  :disabled="Boolean(inspectingKey) && inspectingKey !== rule.id"
                  @click="inspectRule(rule)"
                >
                  <ScanSearch class="h-3.5 w-3.5" />
                  {{ t("admin.inspect") }}
                </UiButton>
                <el-dropdown
                  class="sg-rule-more-dropdown"
                  popper-class="sg-rule-menu-popper"
                  trigger="click"
                  placement="bottom-end"
                  :popper-options="{ modifiers: [{ name: 'offset', options: { offset: [0, POPUP_OFFSET] } }] }"
                  @command="handleRuleCommand($event, rule)"
                >
                  <el-button
                    text
                    class="st-el-icon-btn sg-rule-more-btn"
                    :title="t('admin.moreActions')"
                    :aria-label="t('admin.moreActions')"
                  >
                    <MoreHorizontal class="h-4 w-4" />
                  </el-button>
                  <template #dropdown>
                    <el-dropdown-menu>
                      <div class="sg-menu-section-label" role="presentation">{{ t("rules.inspectPreview") }}</div>
                      <el-dropdown-item command="readonly">
                        <span class="sg-rule-menu-item"><Eye class="h-3.5 w-3.5" />{{ t("rules.viewReadOnly") }}</span>
                      </el-dropdown-item>
                      <el-dropdown-item
                        v-if="rule.status !== 'published'"
                        command="inspect"
                        :disabled="Boolean(inspectingKey)"
                      >
                        <span class="sg-rule-menu-item"><ScanSearch class="h-3.5 w-3.5" />{{ t("common.ruleInspector") }}</span>
                      </el-dropdown-item>

                      <div class="sg-menu-divider" role="separator" />
                      <div class="sg-menu-section-label" role="presentation">{{ t("rules.distributionMaintenance") }}</div>
                      <el-dropdown-item v-if="rule.status === 'published' && rule.publicUrl" command="public-config">
                        <span class="sg-rule-menu-item"><Globe class="h-3.5 w-3.5" />{{ t("admin.ruleConfigGroup") }}</span>
                      </el-dropdown-item>
                      <el-dropdown-item command="export">
                        <span class="sg-rule-menu-item"><Download class="h-3.5 w-3.5" />{{ t("rules.exportRule") }}</span>
                      </el-dropdown-item>
                      <el-dropdown-item
                        command="reset"
                        :disabled="restoringPreset || !rule.isPreset || !rule.presetModified"
                        :title="!rule.isPreset ? t('rules.resetUnavailableNonPreset') : !rule.presetModified ? t('rules.resetUnavailableUnmodified') : t('admin.resetPreset')"
                      >
                        <span class="sg-rule-menu-item">
                          <RotateCcw class="h-3.5 w-3.5" />
                          {{ t("admin.resetPreset") }}
                        </span>
                      </el-dropdown-item>

                      <div class="sg-menu-divider" role="separator" />
                      <div class="sg-menu-section-label" role="presentation">{{ t("rules.dangerZone") }}</div>
                      <el-dropdown-item command="delete">
                        <span class="sg-rule-menu-item is-danger"><Trash2 class="h-3.5 w-3.5" />{{ t("admin.deleteRule") }}</span>
                      </el-dropdown-item>
                    </el-dropdown-menu>
                  </template>
                </el-dropdown>
              </div>
            </li>
          </ul>
        </div>
      </section>
    </template>

    <template v-else>
      <DraftSaveBar
        :dirty="workspaceDirty && !readOnlyMode"
        :dirty-count="diffSummary.addedCount + diffSummary.removedCount + diffSummary.modifiedCount || 1"
        :saving="savingDraft"
        :hint="t('admin.takesEffectImmediatelyAfterSavingPress')"
        :compact-hint="t('admin.takesEffectImmediatelyAfterSaving')"
        :save-label="isPublished ? t('admin.saveEdits') : t('rules.saveDraft')"
        @save="saveDraft"
        @reset="revertDraft"
      />

      <header class="sg-studio-header">
        <div class="sg-head-main">
          <div class="sg-head-identity">
            <button
              type="button"
              class="sg-back-btn"
              :title="t('rules.backRuleLibrary')"
              :aria-label="t('rules.backRuleLibrary')"
              @click="requestBackToLibrary"
            >
              <ArrowLeft class="h-4 w-4 shrink-0" />
              <span class="sg-back-label">{{ t("rules.library") }}</span>
            </button>
            <span class="sg-head-sep" aria-hidden="true" />
            <div class="sg-head-title-wrap">
              <el-input
                v-if="!readOnlyMode"
                v-model="draft.name"
                size="small"
                class="sg-head-name-input"
                :aria-label="t('inspection.ruleName')"
                :placeholder="t('inspection.ruleName')"
                maxlength="200"
                @blur="scheduleValidate(180)"
              />
              <h2 v-else class="sg-head-title">{{ draft.name }}</h2>
              <div class="sg-head-badges">
                <span class="st-rule-badge" :class="statusBadgeClass(draft.status)">
                  {{ ruleStatusLabel(draft.status) }}
                </span>
                <span v-if="readOnlyMode" class="st-rule-badge st-rule-badge--muted">
                  <Lock class="mr-1 inline h-3 w-3" />
                  {{ t("rules.viewMode") }}
                </span>
                <span v-if="errorCount" class="st-rule-badge st-rule-badge--err">
                  {{ t("rules.countErrors", { count: errorCount }) }}
                </span>
              </div>
            </div>
          </div>

          <div class="sg-head-actions">
            <div class="sg-head-group sg-head-tools">
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                :loading="inspectingKey === '__current__'"
                :disabled="Boolean(inspectingKey) && inspectingKey !== '__current__'"
                :title="t('common.ruleInspector')"
                @click="inspectCurrent"
              >
                <ScanSearch class="h-3.5 w-3.5" />
                <span>{{ t("admin.inspect") }}</span>
              </UiButton>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                class="sg-desktop-only-btn"
                :class="{ 'is-toggle-active': diagOpen }"
                :aria-pressed="diagOpen"
                @click="diagOpen = !diagOpen"
              >
                <PanelRightClose v-if="diagOpen" class="h-3.5 w-3.5" />
                <PanelRightOpen v-else class="h-3.5 w-3.5" />
                <span>{{ t("rules.diagnostics") }}</span>
              </UiButton>
            </div>

            <span class="sg-head-sep sg-head-sep--actions" aria-hidden="true" />

            <div class="sg-head-group sg-head-primary">
              <template v-if="!readOnlyMode">
                <UiButton
                  type="button"
                  :variant="workspaceDirty ? 'soft' : 'quiet'"
                  size="sm"
                  :loading="savingDraft"
                  @click="saveDraft"
                >
                  <span v-if="workspaceDirty && !savingDraft" class="sg-dirty-dot" aria-hidden="true" />
                  <Save class="h-3.5 w-3.5" />
                  <span>{{ isPublished ? t("admin.saveEdits") : t("rules.saveDraft") }}</span>
                </UiButton>
                <UiButton v-if="!isPublished" type="button" variant="primary" size="sm" @click="openPublishDialog">
                  <Send class="h-3.5 w-3.5" />
                  <span>{{ t("rules.publish") }}</span>
                </UiButton>
                <UiButton v-else type="button" variant="primary" size="sm" class="sg-head-config" :aria-label="t('common.ruleConfig')" :title="t('common.ruleConfig')" @click="openPublicDialog">
                  <Globe class="h-3.5 w-3.5" />
                  <span>{{ t("common.ruleConfig") }}</span>
                </UiButton>
              </template>
              <UiButton
                v-else
                type="button"
                variant="primary"
                size="sm"
                @click="enterEditMode"
              >
                <Pencil class="h-3.5 w-3.5" />
                <span>{{ t("admin.edit") }}</span>
              </UiButton>

              <el-dropdown
                class="sg-rule-more-dropdown"
                popper-class="sg-rule-menu-popper"
                trigger="click"
                placement="bottom-end"
                :popper-options="{ modifiers: [{ name: 'offset', options: { offset: [0, POPUP_OFFSET] } }] }"
                @command="handleWorkspaceCommand"
              >
                <el-button
                  text
                  class="st-el-icon-btn sg-rule-more-btn"
                  :title="t('admin.moreActions')"
                  :aria-label="t('admin.moreActions')"
                >
                  <MoreHorizontal class="h-4 w-4" />
                </el-button>
                <template #dropdown>
                  <el-dropdown-menu>
                    <template v-if="!readOnlyMode || currentRuleId">
                      <div class="sg-menu-section-label" role="presentation">{{ t("rules.viewHistory") }}</div>
                      <el-dropdown-item
                        v-if="!readOnlyMode"
                        command="readonly"
                        :disabled="workspaceDirty"
                      >
                        <span
                          class="sg-rule-menu-item"
                          :title="workspaceDirty ? t('rules.saveDiscardChangesBeforeSwitchingRead') : undefined"
                        >
                          <Eye class="h-3.5 w-3.5" />
                          <span>{{ t("rules.viewReadOnly") }}</span>
                        </span>
                      </el-dropdown-item>
                      <el-dropdown-item v-if="currentRuleId" command="history">
                        <span class="sg-rule-menu-item"><History class="h-3.5 w-3.5" />{{ t("admin.revisionHistory") }}</span>
                      </el-dropdown-item>
                      <div class="sg-menu-divider" role="separator" />
                    </template>

                    <div class="sg-menu-section-label" role="presentation">{{ t("rules.importExport") }}</div>
                    <el-dropdown-item command="export" :disabled="exportingRule">
                      <span class="sg-rule-menu-item"><Download class="h-3.5 w-3.5" />{{ t("rules.exportRule") }}</span>
                    </el-dropdown-item>
                    <el-dropdown-item command="import">
                      <span class="sg-rule-menu-item"><Upload class="h-3.5 w-3.5" />{{ t("admin.importRule") }}</span>
                    </el-dropdown-item>
                    <el-dropdown-item
                      command="reset"
                      :disabled="restoringPreset || !currentRuleId || !currentIsPreset || !currentPresetModified"
                      :title="!currentRuleId || !currentIsPreset ? t('rules.resetUnavailableNonPreset') : !currentPresetModified ? t('rules.resetUnavailableUnmodified') : t('admin.resetPreset')"
                    >
                      <span class="sg-rule-menu-item">
                        <RotateCcw class="h-3.5 w-3.5" />
                        {{ t("admin.resetPreset") }}
                      </span>
                    </el-dropdown-item>

                    <template v-if="currentRuleId">
                      <div class="sg-menu-divider" role="separator" />
                      <div class="sg-menu-section-label" role="presentation">{{ t("rules.dangerZone") }}</div>
                      <el-dropdown-item command="delete">
                        <span class="sg-rule-menu-item is-danger"><Trash2 class="h-3.5 w-3.5" />{{ t("admin.deleteRule") }}</span>
                      </el-dropdown-item>
                    </template>
                  </el-dropdown-menu>
                </template>
              </el-dropdown>
            </div>
          </div>
        </div>

        <div
          v-if="(!readOnlyMode && errorsName) || publicGroups.length || draft.source.label"
          class="sg-head-meta"
        >
          <p v-if="!readOnlyMode && errorsName" class="st-field-error text-xs m-0">{{ errorsName }}</p>
          <div v-if="publicGroups.length" class="sg-head-meta-row">
            <div class="sg-head-meta-groups">
              <Globe class="h-3.5 w-3.5 shrink-0" />
              <span v-for="group in publicGroups" :key="group" class="st-rule-chip">{{ group }}</span>
            </div>
          </div>
          <div v-else-if="draft.source.label" class="sg-head-meta-row">
            <FileText class="h-3.5 w-3.5 shrink-0" />
            <span class="truncate">{{ draft.source.label }}</span>
            <span v-if="draft.source.group" class="st-rule-chip">{{ draft.source.group }}</span>
            <span
              v-if="draft.source.url && /^https?:\/\//i.test(draft.source.url)"
              class="sg-head-meta-url mono truncate"
              :title="draft.source.url"
            >
              {{ draft.source.url }}
            </span>
          </div>
        </div>
      </header>

      <!-- Mobile pane switcher -->
      <div class="sg-mobile-tabs" role="tablist">
        <button type="button" role="tab" :aria-selected="mobilePane === 'rules'" :class="{ 'is-active': mobilePane === 'rules' }" @click="mobilePane = 'rules'">
          {{ t("common.rule") }}
        </button>
        <button type="button" role="tab" :aria-selected="mobilePane === 'groups'" :class="{ 'is-active': mobilePane === 'groups' }" @click="mobilePane = 'groups'">
          {{ t("common.policyGroups") }}
        </button>
        <button type="button" role="tab" :aria-selected="mobilePane === 'dynamic'" :class="{ 'is-active': mobilePane === 'dynamic' }" @click="mobilePane = 'dynamic'">
          {{ t("admin.dynamic") }}
        </button>
        <button type="button" role="tab" :aria-selected="mobilePane === 'diag'" :class="{ 'is-active': mobilePane === 'diag' }" @click="mobilePane = 'diag'">
          {{ t("rules.diagnosticsLabel") }}
        </button>
      </div>

      <!-- Studio main workspace -->
      <div class="sg-studio-grid" :class="{ 'has-diag': diagOpen }">
        <RuleGroupSidebar
          class="sg-studio-sidebar"
          :class="{ 'is-mobile-visible': mobilePane === 'groups' }"
          :groups="draft.spec.groups"
          :entries="draft.spec.entries"
          :selected-filter="selectedGroupFilter"
          :disabled="readOnlyMode"
          @update:selected-filter="selectGroup"
          @create-group="onCreateGroup"
          @update-group="onUpdateGroup"
          @move-group="onMoveGroup"
          @request-remove-group="requestRemoveGroup"
        />

        <div class="sg-studio-center" :class="{ 'is-mobile-visible': mobilePane === 'rules' || mobilePane === 'dynamic' }">
          <div class="sg-kind-tabs" :class="{ 'is-dynamic': mobilePane === 'dynamic' }" role="tablist" :aria-label="t('ruleEditor.filterRuleType')">
            <button
              v-for="tab in kindTabs"
              :key="tab.value"
              type="button"
              role="tab"
              :aria-selected="mobilePane !== 'dynamic' && kindFilter === tab.value"
              @click="selectKind(tab.value)"
            >
              {{ tab.label }}
            </button>
            <button
              type="button"
              role="tab"
              class="sg-kind-dynamic"
              :aria-selected="mobilePane === 'dynamic'"
              @click="mobilePane = 'dynamic'"
            >
              {{ t("admin.dynamic") }}
            </button>
          </div>
          <RuleEntryTable
            v-show="mobilePane !== 'dynamic'"
            :key="currentRuleId"
            :kind-filter="kindFilter"
            :entries="draft.spec.entries"
            :groups="draft.spec.groups"
            :rule-sets="ruleSets"
            :selected-filter="selectedGroupFilter"
            :target-options="targetOptions"
            :issues="issues"
            :highlighted-entry-id="highlightedEntryId"
            :focus-entry-id="pendingFocusEntryId"
            :disabled="readOnlyMode"
            @add-entry="onAddEntry"
            @remove-entry="onRemoveEntry"
            @move-entry="onMoveEntry"
            @update-entry="onUpdateEntry"
            @bulk-insert="onBulkInsert"
            @batch-target="onBatchTarget"
            @batch-enable="onBatchEnable"
            @batch-delete="onBatchDelete"
            @focus-consumed="pendingFocusEntryId = ''"
            @validate="scheduleValidate(180)"
          />
          <UiScrollArea v-if="mobilePane === 'dynamic'" class="sg-policy-scroll">
            <RuleDynamicPanel
              :model-value="draft.profile"
              :groups="draft.spec.groups"
              :disabled="readOnlyMode"
              @validate="scheduleValidate(180)"
            />
          </UiScrollArea>
        </div>

        <RuleDiagnosticsPanel
          v-if="diagOpen || mobilePane === 'diag'"
          class="sg-studio-diag"
          :class="{ 'is-mobile-visible': mobilePane === 'diag' }"
          :validation="validation"
          :validating="validating"
          :validation-error="validationError"
          :preview="preview"
          :preview-loading="previewLoading"
          :ini-copied="isCopied(INI_COPY_KEY)"
          :route-testing="routeTesting"
          :route-test-input="routeTestInput"
          :diff="diffSummary"
          :rule-id="currentRuleId"
          :disabled="readOnlyMode"
          @update:route-test-input="(v) => (routeTestInput = v)"
          @run-route-test="runRouteTest"
          @run-validate="runValidate"
          @refresh-preview="fetchPreview()"
          @locate-issue="locateIssue"
          @locate-policy="mobilePane = 'dynamic'"
          @locate-entry-id="locateEntryById"
          @revert-diff-item="revertDiffItem"
          @revert-all-diff="revertAllDiff"
          @copy-ini="copyRenderedIni"
        />
      </div>
    </template>

    <!-- Rule import dialog -->
    <RuleImportDialog
      v-model:open="importDialogOpen"
      :existing-rules="rules"
      @imported="handleRuleImported"
      @open-existing="handleOpenExistingRule"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <RuleExportDialog
      v-if="exportTarget"
      v-model:open="exportDialogOpen"
      :rule-id="exportTarget.ruleId"
      :name="exportTarget.name"
      :description="exportTarget.description"
      :spec="exportTarget.spec"
      :profile="exportTarget.profile"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <!-- Revision history dialog -->
    <RuleRevisionDialog
      v-model:open="revisionDialogOpen"
      :rule-id="currentRuleId"
      :rule-name="draft.name"
      :current-rule="currentRuleForDiff"
      :can-restore="!readOnlyMode"
      @restored="handleRevisionRestored"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <RuleSourceDialog
      v-model:open="sourceDialogOpen"
      @default-group="defaultRuleGroup = $event"
      @parsed="enterNewDraft"
    />

    <!-- Publish dialog -->
    <UiDialog
      :open="publishDialogOpen"
      size="md"
      :title="t('rules.publishRule')"
      :description="t('rules.publishRuleLibraryOptionallyAddPublic')"
      @update:open="(value) => !value && !publishing && (publishDialogOpen = false)"
    >
      <div class="space-y-3">
        <el-alert v-if="publishError" :title="publishError" type="error" :closable="false" show-icon />
        <div>
          <label class="st-label st-label--required">{{ t("inspection.ruleName") }}</label>
          <el-input v-model="publishForm.name" :aria-label="t('inspection.ruleName')" maxlength="200" />
        </div>
        <div>
          <label class="st-label">{{ t("rules.ruleDescription") }}</label>
          <el-input v-model="publishForm.description" :aria-label="t('rules.ruleDescription')" maxlength="240" />
        </div>
        <div class="flex items-start justify-between gap-3 rounded-field border border-line bg-soft px-3 py-2.5">
          <div>
            <p class="text-sm font-medium text-ink">{{ t("rules.alsoAddRuleConfigs") }}</p>
            <p class="text-xs text-ink-3">{{ t("rules.onceAddedUsersPickRulePublic") }}</p>
          </div>
          <UiSwitch v-model="publishForm.addToPublicConfig" :label="t('rules.alsoAddRuleConfigs')" />
        </div>
        <div v-if="publishForm.addToPublicConfig">
          <label class="st-label st-label--required">{{ t("admin.ruleConfigGroup") }}</label>
          <UiSelect v-model="publishForm.group" :options="publicGroupOptions" :aria-label="t('admin.ruleConfigGroup')" />
          <el-input
            v-if="publishForm.group === publicGroupCustomValue"
            v-model="publishForm.customGroup"
            class="mt-2"
            :aria-label="t('rules.customGroupName')"
            maxlength="40"
          />
        </div>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" :disabled="publishing" @click="publishDialogOpen = false">
          {{ t("common.cancel") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" :loading="publishing" @click="submitPublish">
          <Send class="h-3.5 w-3.5" />
          {{ t("rules.confirmPublish") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Public config dialog -->
    <UiDialog
      :open="publicDialogOpen"
      size="md"
      :title="t('admin.ruleConfigGroup')"
      :description="t('rules.chooseConfigGroupRulePublicPage')"
      @update:open="(value) => !value && !publicSaving && (publicDialogOpen = false)"
    >
      <div class="space-y-3">
        <el-alert v-if="publicError" :title="publicError" type="error" :closable="false" show-icon />
        <div>
          <label class="st-label">{{ t("admin.ruleConfigGroup") }}</label>
          <UiSelect v-model="publicForm.group" :options="publicGroupOptions" :aria-label="t('admin.ruleConfigGroup')" />
          <el-input
            v-if="publicForm.group === publicGroupCustomValue"
            v-model="publicForm.customGroup"
            class="mt-2"
            :aria-label="t('rules.customGroupName')"
            maxlength="40"
          />
        </div>
      </div>
      <template #footer>
        <UiConfirmPopover
          v-if="publicDialogGroups.length"
          :width="280"
          placement="top-start"
          tone="danger"
          :confirm-label="t('rules.confirmRemove')"
          :text="t('rules.confirmUnpublish')"
          @confirm="removeFromPublicConfig"
        >
          <template #reference="{ open: confirmOpen }">
            <UiButton
              type="button"
              :variant="confirmOpen ? 'danger' : 'danger-quiet'"
              size="sm"
              :disabled="publicSaving"
              :aria-expanded="confirmOpen"
            >
              <Trash2 class="h-3.5 w-3.5" />
              {{ t("rules.removeRuleConfigs") }}
            </UiButton>
          </template>
        </UiConfirmPopover>
        <UiButton type="button" variant="quiet" size="sm" :disabled="publicSaving" @click="publicDialogOpen = false">
          {{ t("common.cancel") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" :loading="publicSaving" @click="savePublicConfig">
          <Save class="h-3.5 w-3.5" />
          {{ publicDialogGroups.length ? t("rules.updateRuleConfigs") : t("rules.addRuleConfigs") }}
        </UiButton>
      </template>
    </UiDialog>

    <!-- Group removal dialog -->
    <UiDialog
      :open="groupRemovalOpen"
      size="md"
      :title="pendingGroupRemoval ? t('rules.deleteProxyGroupName', { name: pendingGroupRemoval.name }) : t('rules.deleteProxyGroup')"
      :description="t('rules.groupRemovedRuleDefinitionRuleTargets')"
      @update:open="(value) => !value && closeGroupRemoval()"
    >
      <div v-if="pendingGroupRemoval && groupRemovalPlan" class="space-y-4">
        <div class="rounded-field border border-line bg-soft p-3 text-xs text-ink-2">
          <p>
            {{
              t("rules.entriesRuleTargetMembersMemberReference", {
                entries: groupRemovalPlan.impact.entriesRetargeted + groupRemovalPlan.impact.entriesRemoved,
                members: groupRemovalPlan.impact.membersRemoved,
              })
            }}
          </p>
        </div>
        <div class="space-y-2" role="radiogroup">
          <button
            v-for="option in groupRemovalOptions"
            :key="option.value"
            type="button"
            class="sg-remove-opt"
            :class="{ 'is-active': groupRemovalStrategy === option.value }"
            role="radio"
            :aria-checked="groupRemovalStrategy === option.value"
            @click="groupRemovalStrategy = option.value"
          >
            <strong class="text-xs text-ink">{{ option.label }}</strong>
            <span class="text-[11px] text-ink-3">{{ option.description }}</span>
          </button>
        </div>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="closeGroupRemoval">
          {{ t("common.cancel") }}
        </UiButton>
        <UiButton type="button" variant="danger" size="sm" @click="confirmGroupRemoval">
          <Trash2 class="h-3.5 w-3.5" />
          {{ t("admin.deleteGroup") }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="confirmOpen"
      :title="confirmTitle"
      :message="confirmMessage"
      :confirm-label="confirmLabel"
      :tone="confirmTone"
      :loading="confirmLoading"
      @update:open="(value) => !value && closeConfirm()"
      @confirm="onConfirm"
    />

    <RuleInspectReportDialog
      v-model:open="inspectReportOpen"
      :report="inspectReport"
      variant="admin"
      :show-fork="false"
    />
  </div>
</template>

<style scoped>
.st-rule-chip {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11px;
}

.st-rule-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 500;
}

.st-rule-badge--ok {
  background: var(--st-ok-soft);
  color: var(--st-ok);
}

.st-rule-badge--draft,
.st-rule-badge--muted {
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}

.st-rule-badge--public {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-rule-badge--err {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

.sg-rule-actions {
  display: flex;
  flex-direction: row;
  flex-wrap: nowrap;
  flex: 0 0 auto;
  align-items: center;
  align-self: center;
  justify-content: flex-end;
  gap: 8px;
}

.sg-rule-more-btn {
  width: 32px;
  height: 32px;
  flex: none;
  border: 1px solid var(--st-line);
  border-radius: 8px;
  background: var(--st-bg);
  color: var(--st-ink-2);
}

@media (hover: hover) and (pointer: fine) {
  .sg-rule-more-btn:hover {
    border-color: var(--st-line-2);
    background: var(--st-bg-soft);
    color: var(--st-ink);
  }
}

.sg-mobile-tabs {
  display: none;
  grid-template-columns: repeat(4, 1fr);
  gap: 4px;
  padding: 4px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-mobile-tabs button {
  min-height: 36px;
  border: 0;
  border-radius: var(--st-r-md);
  background: transparent;
  color: var(--st-ink-3);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
}

.sg-mobile-tabs button.is-active {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.st-rule-page--studio {
  flex: 1 1 0%;
  min-height: 0;
  overflow: hidden;
}

.sg-studio-header {
  flex: 0 0 auto;
  display: flex;
  flex-direction: column;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
  box-shadow: var(--st-shadow-1);
  overflow: hidden;
}

.sg-head-main {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
  padding: 10px 14px;
}

.sg-head-identity {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  flex: 1 1 320px;
}

.sg-back-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex-shrink: 0;
  min-height: 32px;
  padding: 0 9px;
  border: 1px solid transparent;
  border-radius: var(--st-r-md);
  background: transparent;
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 500;
  cursor: pointer;
  transition: background var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-back-btn:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}

.sg-head-sep {
  width: 1px;
  height: 20px;
  flex-shrink: 0;
  background: var(--st-line);
}

.sg-head-title-wrap {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  min-width: 0;
  flex: 1;
}

.sg-head-name-input {
  flex: 1 1 180px;
  min-width: 140px;
  max-width: 340px;
}

.sg-head-title {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--st-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sg-head-badges {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.sg-head-actions {
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 8px;
}

.sg-head-group {
  display: inline-flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 6px;
}

.sg-head-primary {
  gap: 8px;
}

.sg-head-tools :deep(.is-toggle-active.el-button) {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.sg-dirty-dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--st-brand);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--st-brand) 24%, transparent);
  flex: none;
}

.sg-head-actions .sg-rule-more-btn.el-button {
  width: 32px;
  min-width: 32px;
  height: 32px;
  min-height: 32px;
  padding: 0;
  flex: none;
}

.sg-head-meta {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 7px 14px;
  border-top: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  font-size: 11.5px;
  color: var(--st-ink-3);
}

.sg-head-meta-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 10px;
  min-width: 0;
}

.sg-head-meta-groups {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.sg-head-meta-url {
  max-width: min(460px, 60vw);
  font-size: 11px;
  color: var(--st-ink-3);
  opacity: 0.9;
}

.sg-lib-card {
  overflow: hidden;
}

.sg-lib-toolbar-wrap {
  padding: 12px 14px;
  border-bottom: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-brand-soft) 14%, var(--st-bg-soft));
}

.sg-lib-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.sg-lib-search {
  flex: 1 1 260px;
  min-width: 220px;
  max-width: 400px;
}

.sg-lib-search :deep(.el-input) {
  width: 100%;
}

.sg-lib-controls {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
  min-width: 0;
}

.sg-lib-select--exposure {
  width: 148px;
}

.sg-lib-select--sort {
  width: 136px;
}

.sg-lib-refresh {
  flex: 0 0 auto;
  min-height: 32px;
}

.sg-lib-tabs-row {
  display: flex;
  align-items: center;
  padding: 0 14px;
  border-bottom: 1px solid var(--st-line);
  background: var(--st-bg);
}

.sg-lib-tabs {
  position: relative;
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  width: min(100%, 336px);
}

.sg-lib-tab {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 38px;
  padding: 0 10px;
  border: 0;
  background: transparent;
  color: var(--st-ink-3);
  font: inherit;
  font-size: 12.5px;
  font-weight: 600;
  white-space: nowrap;
  cursor: pointer;
  transition: color var(--st-t-fast) var(--st-ease);
}

.sg-lib-tab:hover {
  color: var(--st-ink);
}

.sg-lib-tab.is-active {
  color: var(--st-brand-text);
}

.sg-lib-tab:focus-visible {
  outline: 2px solid var(--st-brand-line);
  outline-offset: -2px;
  border-radius: 6px;
}

.sg-lib-tab__count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 18px;
  height: 16px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 10.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  transition: background-color var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-lib-tab.is-active .sg-lib-tab__count {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.sg-lib-tabs__indicator {
  position: absolute;
  left: 0;
  bottom: -1px;
  width: calc(100% / 3);
  height: 2px;
  border-radius: 2px 2px 0 0;
  background: var(--st-brand);
  transition: transform 0.28s cubic-bezier(0.22, 1, 0.36, 1);
}

.sg-lib-body {
  padding: 0;
}

.sg-rule-list {
  list-style: none;
  margin: 0;
  padding: 0;
}

.sg-rule-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 20px;
  align-items: center;
  padding: 16px 18px;
}

.sg-rule-row + .sg-rule-row {
  border-top: 1px solid var(--st-line);
}

@media (hover: hover) and (pointer: fine) {
  .sg-rule-row:hover {
    background: color-mix(in srgb, var(--st-bg-soft) 72%, var(--st-bg));
  }
}

.sg-rule-main {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.sg-rule-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.sg-rule-head .st-head-icon {
  width: 28px;
  height: 28px;
  flex: 0 0 auto;
}

.sg-rule-name-btn {
  padding: 0;
  border: 0;
  border-radius: 4px;
  background: none;
  color: var(--st-ink);
  font: inherit;
  font-size: 14.5px;
  font-weight: 600;
  text-align: left;
  overflow-wrap: anywhere;
  cursor: pointer;
  transition: color var(--st-t-fast) var(--st-ease);
}

.sg-rule-name-btn:hover {
  color: var(--st-brand-text);
}

.sg-rule-name-btn:focus-visible {
  outline: 2px solid var(--st-brand-line);
  outline-offset: 3px;
}

.sg-rule-desc {
  display: -webkit-box;
  margin: 0;
  overflow: hidden;
  overflow-wrap: anywhere;
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.55;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
}

.sg-rule-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 12px;
  color: var(--st-ink-3);
  font-size: 12px;
}

.sg-rule-meta :deep(.el-tag) {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.sg-rule-meta-item {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
}

.sg-rule-meta-item svg {
  flex: none;
  opacity: 0.65;
}

.sg-rule-foot {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-start;
  gap: 8px;
  margin-top: 2px;
}

.sg-rule-metrics {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.sg-rule-metric {
  display: inline-flex;
  align-items: baseline;
  gap: 4px;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
  font-size: 11px;
}

.sg-rule-metric strong {
  color: var(--st-ink-2);
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.sg-rule-actions :deep(.el-button) {
  width: auto;
  min-height: 32px;
  justify-content: center;
}

.sg-rule-actions .sg-rule-more-btn.el-button {
  width: 32px;
  min-width: 32px;
  height: 32px;
  min-height: 32px;
  padding: 0;
  flex: none;
}

.sg-rule-menu-item {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  font-size: 12.5px;
}

.sg-rule-menu-item.is-danger {
  color: var(--st-danger);
}

:global(.sg-rule-menu-popper .el-dropdown-menu) {
  min-width: 188px;
  padding: 6px;
  border-radius: 12px;
}

:global(.sg-rule-menu-popper .el-dropdown-menu__item) {
  border-radius: 8px;
  padding: 7px 10px;
  line-height: 1.35;
}

:global(.sg-rule-menu-popper .el-dropdown-menu__item.is-disabled) {
  opacity: 0.42;
  color: var(--st-ink-3) !important;
  cursor: not-allowed;
}

:global(.sg-rule-menu-popper .el-dropdown-menu__item:has(.is-danger):hover),
:global(.sg-rule-menu-popper .el-dropdown-menu__item:has(.is-danger):focus) {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

:global(.sg-rule-menu-popper .sg-menu-section-label) {
  padding: 5px 10px 3px;
  font-size: 10.5px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: var(--st-ink-3);
  line-height: 1.3;
  user-select: none;
  pointer-events: none;
}

:global(.sg-rule-menu-popper .sg-menu-divider) {
  height: 1px;
  margin: 5px 6px;
  background: var(--st-line);
}

.sg-studio-grid {
  flex: 1 1 0%;
  min-height: 460px;
  display: grid;
  grid-template-columns: 248px minmax(0, 1fr);
  gap: 12px;
  align-items: stretch;
  width: 100%;
  min-width: 0;
}

.sg-studio-grid.has-diag {
  grid-template-columns: 248px minmax(0, 1fr) 316px;
}

.sg-studio-sidebar,
.sg-studio-diag {
  min-width: 0;
  min-height: 0;
  height: 100%;
}

.sg-studio-center {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  height: 100%;
  overflow: hidden;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
}

.sg-kind-tabs {
  display: flex;
  flex: none;
  flex-wrap: wrap;
  gap: 2px;
  padding: 6px 8px;
  border-bottom: 1px solid var(--st-line);
}

.sg-kind-tabs button {
  flex: 1 0 auto;
  border-radius: var(--st-r-md);
  padding: 6px 8px;
  min-height: 32px;
  font-size: 12px;
  font-weight: 500;
  color: var(--st-ink-2);
  cursor: pointer;
}

.sg-kind-tabs button:hover {
  background: var(--st-bg-soft);
}

.sg-kind-tabs button[aria-selected="true"] {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.sg-policy-scroll {
  min-height: 0;
  flex: 1 1 0%;
  padding: 12px;
}

.sg-remove-opt {
  display: flex;
  flex-direction: column;
  gap: 2px;
  width: 100%;
  text-align: left;
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  cursor: pointer;
}

.sg-remove-opt.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
}

@media (max-width: 1360px) {
  .sg-studio-grid {
    grid-template-columns: 224px minmax(0, 1fr);
  }

  .sg-studio-grid.has-diag {
    grid-template-columns: 216px minmax(0, 1fr) 276px;
  }
}

@media (max-width: 1159px) {
  .st-rule-page--studio {
    flex: 1 0 auto;
    overflow: visible;
  }

  .sg-studio-grid {
    flex: 1 1 auto;
    min-height: 480px;
  }

  .sg-studio-grid.has-diag {
    grid-template-columns: 220px minmax(0, 1fr);
    grid-template-rows: minmax(460px, calc(100dvh - 220px)) auto;
  }

  .sg-studio-diag {
    grid-column: 1 / -1;
    height: auto;
    max-height: 440px;
  }
}

@media (max-width: 1023px) {
  .st-rule-page--studio {
    flex: none;
    overflow: visible;
  }

  .sg-desktop-only-btn,
  .sg-head-sep--actions {
    display: none !important;
  }

  .sg-mobile-tabs {
    display: grid;
  }

  .sg-kind-tabs.is-dynamic,
  .sg-kind-dynamic {
    display: none;
  }

  .sg-kind-tabs button {
    min-height: 36px;
    padding-inline: 6px;
  }

  .sg-policy-scroll {
    flex: none;
    overflow: visible;
    padding: 10px;
  }

  .sg-studio-grid,
  .sg-studio-grid.has-diag {
    flex: none;
    min-height: 0;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto;
  }

  .sg-studio-sidebar,
  .sg-studio-center,
  .sg-studio-diag {
    display: none;
    height: auto;
    max-height: none;
  }

  .sg-studio-sidebar.is-mobile-visible,
  .sg-studio-center.is-mobile-visible,
  .sg-studio-diag.is-mobile-visible {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
}

@media (max-width: 639px) {

  .sg-head-main {
    padding: 10px 12px;
  }

  .sg-head-identity {
    flex: 1 1 100%;
  }

  .sg-head-name-input {
    max-width: none;
  }

  .sg-head-actions {
    width: 100%;
    flex-wrap: wrap;
    justify-content: space-between;
  }

  .sg-head-primary {
    flex-wrap: wrap;
    min-width: 0;
    margin-left: auto;
  }

  .sg-head-actions :deep(.el-button) {
    min-height: 36px;
  }

  .sg-head-actions .sg-rule-more-btn.el-button {
    width: 36px;
    min-width: 36px;
    height: 36px;
    min-height: 36px;
  }

  .sg-head-sep {
    display: none;
  }
}

@media (max-width: 419px) {
  .sg-head-config.el-button {
    width: 36px;
    min-width: 36px;
    padding: 0;
  }

  .sg-head-config svg + span {
    display: none;
  }
}

@media (max-width: 1023px) {
  .sg-lib-search {
    order: 1;
    flex: 1 1 auto;
    min-width: 0;
    max-width: none;
  }

  .sg-lib-refresh {
    order: 2;
  }

  .sg-lib-controls {
    order: 3;
    flex: 1 1 auto;
    margin-left: 0;
    min-width: 0;
  }

  .sg-lib-select--exposure,
  .sg-lib-select--sort {
    flex: 1 1 0;
    width: auto;
  }

  .sg-rule-row {
    grid-template-columns: minmax(0, 1fr);
    gap: 10px;
    align-items: stretch;
  }

  .sg-rule-actions {
    flex-direction: row;
    flex-wrap: wrap;
    align-self: auto;
    align-items: center;
    justify-content: flex-start;
    gap: 8px;
    padding: 11px 0 0;
    border-top: 1px solid var(--st-line);
  }

  .sg-rule-more-dropdown {
    margin-left: auto;
  }

  .sg-rule-actions :deep(.el-button) {
    width: auto;
  }
}

@media (max-width: 639px) {
  .sg-lib-toolbar-wrap {
    padding: 12px;
  }

  .sg-lib-search {
    order: 1;
    flex: 1 1 0;
    min-width: 0;
  }

  .sg-lib-refresh {
    order: 1;
  }

  .sg-lib-controls {
    order: 2;
    flex: 1 1 100%;
    width: 100%;
  }

  .sg-lib-select--exposure,
  .sg-lib-select--sort {
    flex: 1 1 0;
    width: auto;
  }

  .sg-rule-row {
    padding: 12px 14px;
  }

  .sg-rule-actions {
    width: 100%;
  }

  .sg-rule-actions :deep(.el-button) {
    min-height: 36px;
  }

  .sg-rule-actions :deep(.el-button:first-child) {
    flex: 1 1 auto;
  }

  .sg-rule-actions .sg-rule-more-btn.el-button {
    width: 36px;
    min-width: 36px;
    height: 36px;
    min-height: 36px;
    padding: 0;
  }

  .sg-lib-tabs-row {
    padding: 0 12px;
  }

  .sg-lib-tabs {
    width: 100%;
  }

}

.sg-center-tabs {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 4px;
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-lg);
  background: var(--st-bg-soft);
  width: fit-content;
  max-width: 100%;
}

.sg-center-tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 32px;
  padding: 0 14px;
  border: 0;
  border-radius: var(--st-r-md, 8px);
  background: transparent;
  color: var(--st-ink-2);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  transition: background var(--st-t-fast) var(--st-ease), color var(--st-t-fast) var(--st-ease);
}

.sg-center-tab.is-active {
  background: var(--st-bg);
  color: var(--st-brand-text);
  font-weight: 600;
  box-shadow: var(--st-shadow-1);
}
</style>
