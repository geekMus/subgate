<script setup lang="ts">
import { t } from "@shared/i18n";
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
  RuleSpec,
  RuleSummary,
  RuleValidation,
} from "@shared/types";
import {
  Activity,
  ArrowLeft,
  Braces,
  Eye,
  FileInput,
  FileOutput,
  FileText,
  Globe,
  History,
  Layers,
  ListOrdered,
  Lock,
  MoreHorizontal,
  Network,
  PanelRightClose,
  PanelRightOpen,
  Pencil,
  RotateCcw,
  Save,
  ScanSearch,
  Send,
  Share2,
  Trash2,
  Waypoints,
  Zap,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from "vue";
import RuleSourceDialog from "./rule-manager/RuleSourceDialog.vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { POPUP_OFFSET } from "../popupOffset";
import { isFinalEntry, planGroupRemoval, type GroupRemovalStrategy } from "../ruleGroups";
import { ruleStatusLabel, ruleTargetLabel } from "../ruleCenterUi";
import {
  BUILTIN_GROUP_TARGETS,
  cloneData,
  computeRuleDiff,
  editorRuleSets,
  expandLegacyEntries,
  insertEntriesBeforeFinal,
  matchesRuleGroup,
  matchesRuleKind,
  preserveLegacyEntries,
  previewIni,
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
import RuleRoutingDialog from "./rule-manager/RuleRoutingDialog.vue";
import RuleTabs from "./rule-manager/RuleTabs.vue";
import RuleLibrary from "./rule-manager/RuleLibrary.vue";
import RuleShareDialog from "./rule-manager/RuleShareDialog.vue";
import { isRoutingRule, type LibraryAction, type LibraryItem } from "./rule-manager/ruleLibrary";
import RuleInspectReportDialog from "./rule-inspect/RuleInspectReportDialog.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import UiConfirmPopover from "./ui/UiConfirmPopover.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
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

type ViewMode = "library" | "workspace";
type MobilePane = "rules" | "groups" | "dynamic" | "diag";

const view = ref<ViewMode>("library");
const mobilePane = ref<MobilePane>("rules");
const diagOpen = ref(false);
const kindFilter = ref<RuleKindFilter>("all");
const mobileTabs = computed(() => [
  { value: "rules", label: t("rules.mobileRules"), icon: ListOrdered },
  { value: "groups", label: t("rules.mobileGroups"), icon: Network },
  { value: "dynamic", label: t("admin.dynamic"), icon: Zap },
  { value: "diag", label: t("rules.diagnosticsLabel"), icon: Activity },
] as const);
const revisionDialogOpen = ref(false);
const routingMapRule = shallowRef<RuleSummary | DynamicRule>();
const selectedGroupFilter = ref<GroupFilterKey>("__all__");
const groupFilterLabel = computed(() => {
  if (selectedGroupFilter.value === "__all__") return "";
  return selectedGroupFilter.value === "__final__" ? t("admin.fallbackRule") : selectedGroupFilter.value;
});
const highlightedEntryId = ref("");
const pendingFocusEntryId = ref("");

// ---------------------------------------------------------------------------
// Library list
// ---------------------------------------------------------------------------

const rules = ref<RuleSummary[]>([]);
const ruleSets = ref<RuleSetSummary[]>([]);
const publicBaseUrl = ref("");
const geoDisabled = ref(false);
const localSets = computed(() => editorRuleSets(ruleSets.value, publicBaseUrl.value));
const defaultRuleGroup = ref("");
const loadingLibrary = ref(true);
const libraryErrors = reactive({ rules: "", sets: "" });
const publicSetIds = computed(() => new Set(ruleSets.value.filter((item) => item.publicEnabled).map((item) => item.id)));
let libraryRequest = 0;

async function loadLibrary() {
  const request = ++libraryRequest;
  const initial = !rules.value.length && !ruleSets.value.length;
  loadingLibrary.value = true;
  const [routing, sets] = await Promise.allSettled([api.rules(), api.ruleSets()]);
  if (request !== libraryRequest) return;
  if (routing.status === "fulfilled") {
    rules.value = routing.value.rules;
    libraryErrors.rules = "";
  } else {
    libraryErrors.rules = routing.reason instanceof Error ? routing.reason.message : t("common.unknownError");
  }
  if (sets.status === "fulfilled") {
    ruleSets.value = sets.value.ruleSets;
    libraryErrors.sets = "";
  } else {
    libraryErrors.sets = sets.reason instanceof Error ? sets.reason.message : t("common.unknownError");
  }
  loadingLibrary.value = false;
  const error = libraryErrors.rules || libraryErrors.sets;
  if (!initial && error) emit("notify", t("rules.failedRefreshRulesError", { error }), "err");
}

function refreshLibrary() {
  void loadLibrary();
  void loadLinkBaseUrl();
}

const sharedFile = ref<{ routing: boolean; id: string } | null>(null);
const shareTarget = computed(() => {
  const target = sharedFile.value;
  if (!target) return null;
  const items = target.routing ? rules.value : ruleSets.value;
  return items.find((item) => item.id === target.id) ?? null;
});

function openShare(item: LibraryItem) {
  sharedFile.value = { routing: isRoutingRule(item), id: item.id };
  if (!publicBaseUrl.value) void loadLinkBaseUrl();
}

async function shareCurrentRule() {
  if (!currentRuleId.value || !isPublished.value) return;
  await loadLibrary();
  const current = rules.value.find((item) => item.id === currentRuleId.value);
  if (current?.status === "published") openShare(current);
}

function updateSharing(item: LibraryItem, enabled: boolean) {
  const items = isRoutingRule(item) ? rules.value : ruleSets.value;
  const current = items.find((entry) => entry.id === item.id);
  if (current) current.publicEnabled = enabled;
  void loadLibrary();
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
const draft = ref<DynamicRule>(emptyDraft());
const kindTabs = computed(() => {
  const entries = draft.value.spec.entries.filter((entry) => matchesRuleGroup(entry, selectedGroupFilter.value));
  const inline = entries.filter((entry) => matchesRuleKind(entry, "inline")).length;
  return [
    { value: "all", label: t("admin.all"), icon: ListOrdered, count: entries.length },
    { value: "inline", label: t("common.inlineRules"), icon: Braces, count: inline },
    { value: "ruleset", label: t("rules.localRuleSets"), icon: Layers, count: entries.length - inline },
  ] as const;
});
const savedSnapshot = ref<RuleDraftSnapshot | null>(null);
const savedSignature = ref("");
const publicGroups = ref<string[]>([]);
const showSource = computed(() => {
  const { source } = draft.value;
  return !publicGroups.value.length && Boolean(source.label && (source.group || source.url || readOnlyMode.value));
});
const currentIsPreset = ref(false);
const currentPresetModifiedFlag = ref(false);
const errorsName = ref("");
const savingDraft = ref(false);

function emptyDraft(): DynamicRule {
  return {
    id: "",
    name: "",
    description: "",
    status: "draft",
    publicEnabled: false,
    source: { kind: "manual", label: "", group: "", url: "" },
    spec: {
      entries: [],
      groups: [],
      options: { enableRuleGenerator: true, overwriteOriginalRules: true, clashRuleBase: "", extraLines: [] },
    },
    profile: {
      baseSource: "builtin",
      upstreamUrl: "",
      regionGroupsEnabled: true,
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
      nodeRenameStyle: "numbered",
      nodeRenameKeepTraits: true,
    },
    createdAt: 0,
    updatedAt: 0,
    publishedAt: null,
  };
}

function makeSnapshot(d: DynamicRule): RuleDraftSnapshot {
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

function detailToDraft(detail: DynamicRule): DynamicRule {
  return cloneData({
    id: detail.id,
    name: detail.name,
    description: detail.description,
    status: detail.status,
    publicEnabled: detail.publicEnabled,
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
    out.push({ label: [ruleTargetLabel(builtin), builtin].join(" · "), value: builtin });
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
  currentIsPreset.value = Boolean(detail.isPreset);
  currentPresetModifiedFlag.value = Boolean(detail.presetModified);
  applyBaseline();
}

function handleRevisionRestored(detail: RuleDetail) {
  setDetail(detail);
  errorsName.value = "";
  void loadLibrary();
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

function handleOpenExistingRule(id: string) {
  void openRule({ id });
}

function handleRuleImported(detail: RuleDetail): void {
  setDetail(detail);
  readOnlyMode.value = false;
  selectGroup("__all__");
  errorsName.value = "";
  view.value = "workspace";
  void loadLibrary();
  emit("notify", t("rules.importedNewDraftReviewBeforePublishing"), "ok");
}

function enterNewDraft(response: RuleParseResponse) {
  draft.value = {
    id: "",
    name: response.source.label || "",
    description: "",
    status: "draft",
    publicEnabled: false,
    source: cloneData(response.source),
    spec: cloneData(response.spec),
    profile: cloneData(response.profile),
    createdAt: 0,
    updatedAt: 0,
    publishedAt: null,
  };
  publicGroups.value = [];
  currentIsPreset.value = false;
  currentPresetModifiedFlag.value = false;
  readOnlyMode.value = false;
  selectGroup("__all__");
  errorsName.value = "";
  applyBaseline();
  view.value = "workspace";
}

async function openRule(rule: Pick<RuleSummary, "id">, readOnly = false) {
  try {
    const detail = await api.ruleDetail(rule.id);
    setDetail(detail);
    readOnlyMode.value = readOnly;
    selectGroup("__all__");
    errorsName.value = "";
    view.value = "workspace";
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
  if (selectedGroupFilter.value === "__final__" && kind === "ruleset") {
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
const displayedPreview = computed(() => {
  const current = preview.value;
  return current ? { ...current, renderedIni: previewIni(current.renderedIni, localSets.value) } : null;
});
const diagnostics = ref<InstanceType<typeof RuleDiagnosticsPanel> | null>(null);
const previewLoading = ref(false);
const routeTesting = ref(false);
const routeTestInput = ref("");

// Preview also returns validation. Only the latest request for the current draft may update either pane.
let checkSequence = 0;
let pendingPreview: Promise<boolean> | null = null;
let validateTimer: ReturnType<typeof setTimeout> | null = null;

const issues = computed<RuleIssue[]>(() => validation.value?.issues ?? []);
const errorCount = computed(() => issues.value.filter((i) => i.severity === "error").length);

function invalidateChecks() {
  checkSequence++;
  pendingPreview = null;
  validating.value = false;
  previewLoading.value = false;
  routeTesting.value = false;
}

async function runValidate(name = draft.value.name): Promise<RuleValidation | null> {
  if (view.value !== "workspace") return null;
  cancelScheduledValidate();
  invalidateChecks();
  const seq = checkSequence;
  validating.value = true;
  validationError.value = "";
  try {
    const result = await api.validateRule({
      name,
      spec: cloneData(draft.value.spec),
      profile: cloneData(draft.value.profile),
    });
    if (seq !== checkSequence) return null;
    validation.value = result;
    return result;
  } catch (err) {
    if (seq === checkSequence) {
      validation.value = null;
      validationError.value = err instanceof Error ? err.message : t("common.unknownError");
    }
    return null;
  } finally {
    if (seq === checkSequence) validating.value = false;
  }
}

function cancelScheduledValidate() {
  if (validateTimer) {
    clearTimeout(validateTimer);
    validateTimer = null;
  }
}

function refreshDiagnostics() {
  if (diagnostics.value?.iniActive) void fetchPreview();
  else void runValidate();
}

function scheduleValidate(delay = 350) {
  if (view.value !== "workspace" || pendingPreview) return;
  cancelScheduledValidate();
  validateTimer = setTimeout(refreshDiagnostics, delay);
}

function fetchPreview(routeTest = false) {
  cancelScheduledValidate();
  invalidateChecks();
  previewLoading.value = true;
  routeTesting.value = routeTest;
  pendingPreview = loadPreview(checkSequence);
  return pendingPreview;
}

async function loadPreview(seq: number): Promise<boolean> {
  try {
    const { name, spec, profile } = draftPayload();
    const result = await api.previewRule({
      name,
      spec,
      profile,
      routeTest: routeTestInput.value.trim() || undefined,
    });
    if (seq !== checkSequence) return false;
    preview.value = result;
    validationError.value = "";
    validation.value = result.validation;
    return true;
  } catch (err) {
    if (seq === checkSequence) {
      preview.value = null;
      validation.value = null;
      validationError.value = err instanceof Error ? err.message : t("common.unknownError");
      if (!diagnostics.value?.iniActive) emit("notify", validationError.value, "err");
    }
    return false;
  } finally {
    if (seq === checkSequence) {
      pendingPreview = null;
      previewLoading.value = false;
      routeTesting.value = false;
    }
  }
}

function runRouteTest() {
  if (routeTesting.value) return;
  void fetchPreview(true);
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
const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();

async function copyRenderedIni() {
  if (pendingPreview || validateTimer || !displayedPreview.value?.renderedIni) {
    const ready = await (pendingPreview ?? fetchPreview());
    if (!ready) return;
  }
  if (!displayedPreview.value?.renderedIni) return;
  try {
    await copyToClipboard(displayedPreview.value.renderedIni);
    markCopied(INI_COPY_KEY);
    emit("notify", t("rules.iniContentCopied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

watch(
  [view, draft],
  ([mode, current], [, previous]) => {
    invalidateChecks();
    clearCopyFeedback();
    if (mode === "library" || current !== previous) {
      cancelScheduledValidate();
      preview.value = null;
      validation.value = null;
      validationError.value = "";
      if (mode === "workspace") refreshDiagnostics();
      return;
    }
    scheduleDirtyCheck();
    if (diagnostics.value?.iniActive) scheduleValidate();
    else preview.value = null;
  },
  { deep: true },
);

// ---------------------------------------------------------------------------
// Entry & group mutations
// ---------------------------------------------------------------------------

function onAddEntry(entry: RuleEntrySpec) {
  if (readOnlyMode.value) return;
  cancelScheduledValidate();
  if (isFinalEntry(entry)) draft.value.spec.entries.push(entry);
  else draft.value.spec.entries.unshift(entry);
  flashHighlight(entry.id);
  if (entry.value) scheduleValidate(180);
  else pendingFocusEntryId.value = entry.id;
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
  const isDiscrete = patch.enabled !== undefined || patch.target !== undefined ||
    (entry.kind === "ruleset" && patch.value !== undefined);
  Object.assign(entry, patch);
  if (isDiscrete) {
    scheduleValidate(180);
  }
}

function onBulkInsert(incoming: RuleEntrySpec[]) {
  if (readOnlyMode.value || !incoming.length) return;
  if (incoming.some((entry) => entry.target !== selectedGroupFilter.value) && selectedGroupFilter.value !== "__all__") {
    selectGroup("__all__");
  } else if (incoming.some((entry) => !matchesRuleKind(entry, kindFilter.value))) {
    selectKind("all");
  }
  insertEntriesBeforeFinal(draft.value.spec.entries, incoming, legacyEntries);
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
    const submittedDraft = draft.value;
    const submitted = stableSerialize(submittedDraft);
    const payload = draftPayload();
    const detail = currentRuleId.value
      ? await api.updateRule(currentRuleId.value, payload)
      : await api.createRule(payload);
    void loadLibrary();
    if (view.value !== "workspace" || draft.value !== submittedDraft) return detail;
    // Rebase edits made during the request onto the saved revision, including a newly assigned ID.
    const edits = stableSerialize(submittedDraft) !== submitted ? makeSnapshot(submittedDraft) : null;
    setDetail(detail);
    if (edits) {
      applySnapshot(edits);
      recomputeDirtyNow();
    }
    emit("notify", isPublished.value ? t("rules.ruleSaved") : t("rules.draftSaved"), "ok");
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
  publishing.value = true;
  try {
    const latest = await runValidate(name);
    if (!latest?.ok) {
      publishError.value = validationError.value || t("rules.validationFailed");
      diagOpen.value = true;
      mobilePane.value = "diag";
      return;
    }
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
    void loadLibrary();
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
const publicDialogRule = ref<Pick<RuleSummary, "id" | "publicGroups"> | null>(null);
const publicDialogGroups = computed(() => publicDialogRule.value?.publicGroups ?? []);

async function openPublicDialog(rule: Pick<RuleSummary, "id" | "publicGroups">) {
  publicDialogRule.value = { id: rule.id, publicGroups: [...rule.publicGroups] };
  publicError.value = "";
  await Promise.all([loadPublicGroups(), loadDefaultGroup()]);
  const current = rule.publicGroups[0] || defaultRuleGroup.value || publicGroupNames.value[0] || "";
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
    target.publicGroups = [...detail.publicGroups];
    if (view.value === "workspace" && currentRuleId.value === target.id) {
      publicGroups.value = [...detail.publicGroups];
    }
    publicDialogOpen.value = false;
    emit("notify", t("rules.ruleConfigGroupUpdated"), "ok");
    void loadLibrary();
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
    void loadLibrary();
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
          errorsName.value = "";
        }
        emit("notify", t("rules.presetRuleRestored"), "ok");
        await loadLibrary();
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

function requestDeleteRule(rule: Pick<RuleSummary, "id" | "name" | "isPreset">) {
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
        }
        void loadLibrary();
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
    isPreset: currentIsPreset.value,
  });
}

const inspectReport = ref<RuleInspection | null>(null);
const inspectReportOpen = ref(false);
const inspectingKey = ref("");

async function inspectCurrent() {
  if (inspectingKey.value) return;
  recomputeDirtyNow();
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

function handleRuleCommand(command: LibraryAction, rule: RuleSummary) {
  switch (command) {
    case "edit":
      void openRule(rule);
      break;
    case "publish":
      openRuleForPublish(rule);
      break;
    case "readonly":
      void openRule(rule, true);
      break;
    case "inspect":
      void inspectRule(rule);
      break;
    case "routing-map":
      routingMapRule.value = rule;
      break;
    case "export":
      void exportRuleBySummary(rule);
      break;
    case "public-config":
      void openPublicDialog(rule);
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
    case "share":
      void shareCurrentRule();
      break;
    case "history":
      revisionDialogOpen.value = true;
      break;
    case "export":
      void exportCurrentRule();
      break;
    case "import":
      recomputeDirtyNow();
      if (workspaceDirty.value) {
        askConfirm(t("rules.discardChanges"), t("rules.importLeaveWarning"), t("rules.discardChanges"), () => {
          importDialogOpen.value = true;
        });
      } else {
        importDialogOpen.value = true;
      }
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
  if (view.value !== "workspace" || readOnlyMode.value) return;
  if (
    (event.target instanceof Element && event.target.closest(".el-dialog")) ||
    routingMapRule.value ||
    importDialogOpen.value ||
    publishDialogOpen.value ||
    publicDialogOpen.value ||
    shareTarget.value ||
    confirmOpen.value ||
    groupRemovalOpen.value
  ) {
    return;
  }
  const mod = event.ctrlKey || event.metaKey;
  if (!mod || event.altKey || event.defaultPrevented) return;
  if (event.key.toLowerCase() === "s") {
    event.preventDefault();
    recomputeDirtyNow();
    if (workspaceDirty.value || !currentRuleId.value) void saveDraft();
  }
}

function onBeforeUnload(event: BeforeUnloadEvent) {
  if (dirtyTimer) recomputeDirtyNow();
  if (view.value === "workspace" && workspaceDirty.value) {
    event.preventDefault();
    event.returnValue = "";
  }
}

async function loadLinkBaseUrl() {
  try {
    const links = await api.getLinkSettings();
    publicBaseUrl.value = links.baseUrl;
    geoDisabled.value = links.settings.regionPolicyGeoFallback === false || links.settings.geoMode === "off";
  } catch {
    publicBaseUrl.value = "";
    emit("notify", t("rules.publicAddressUnavailable"), "err");
  }
}

onMounted(() => {
  refreshLibrary();
  void loadDefaultGroup();
  window.addEventListener("beforeunload", onBeforeUnload);
  window.addEventListener("keydown", onKeydown);
});

onBeforeUnmount(() => {
  cancelScheduledValidate();
  invalidateChecks();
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
    <RuleLibrary
      v-show="view === 'library'"
      :rules="rules"
      :rule-sets="ruleSets"
      :loading="loadingLibrary"
      :errors="libraryErrors"
      :public-base-url="publicBaseUrl"
      :public-set-ids="publicSetIds"
      :inspecting="Boolean(inspectingKey)"
      :restoring="restoringPreset"
      @create-rule="sourceDialogOpen = true"
      @import-rule="importDialogOpen = true"
      @rule-action="handleRuleCommand"
      @refresh="refreshLibrary"
      @share="openShare"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <template v-if="view === 'workspace'">
      <DraftSaveBar
        :dirty="workspaceDirty && !readOnlyMode && !routingMapRule"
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
                class="sg-head-inspect"
                :title="t('common.ruleInspector')"
                :aria-label="t('common.ruleInspector')"
                @click="inspectCurrent"
              >
                <ScanSearch class="h-3.5 w-3.5" />
                <span>{{ t("admin.inspect") }}</span>
              </UiButton>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                class="sg-head-routing"
                aria-haspopup="dialog"
                :title="t('ruleEditor.routingMap')"
                @click="routingMapRule = draft"
              >
                <Waypoints class="h-3.5 w-3.5" aria-hidden="true" />
                <span>{{ t("ruleEditor.viewFlow") }}</span>
              </UiButton>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                class="sg-desktop-only-btn"
                :class="{ 'is-toggle-active': diagOpen }"
                :aria-expanded="diagOpen"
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
                  <span class="sg-save-long">{{ isPublished ? t("admin.saveEdits") : t("rules.saveDraft") }}</span>
                  <span class="sg-save-short">{{ t("common.save") }}</span>
                </UiButton>
                <UiButton
                  v-if="!isPublished"
                  type="button"
                  variant="primary"
                  size="sm"
                  class="sg-head-publish"
                  :aria-label="t('rules.publish')"
                  :title="t('rules.publish')"
                  :disabled="savingDraft"
                  @click="openPublishDialog"
                >
                  <Send class="h-3.5 w-3.5" />
                  <span>{{ t("rules.publish") }}</span>
                </UiButton>
                <UiButton
                  v-else
                  variant="primary"
                  size="sm"
                  class="sg-head-config"
                  :aria-label="t('rules.publicPageGroup')"
                  :title="publicGroups.length ? t('rules.publicGroupNames', { names: publicGroups.join(' / ') }) : t('rules.publicPageGroup')"
                  @click="openPublicDialog({ id: currentRuleId, publicGroups })"
                >
                  <Globe class="h-3.5 w-3.5" />
                  <span>{{ t("rules.publicPageGroup") }}</span>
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
                    <el-dropdown-item v-if="isPublished" command="share">
                      <span class="sg-rule-menu-item"><Share2 class="h-3.5 w-3.5" />{{ t("rules.shareRouting") }}</span>
                    </el-dropdown-item>
                    <el-dropdown-item command="export" :disabled="exportingRule">
                      <span class="sg-rule-menu-item"><FileOutput class="h-3.5 w-3.5" aria-hidden="true" />{{ t("rules.exportRule") }}</span>
                    </el-dropdown-item>
                    <el-dropdown-item command="import">
                      <span class="sg-rule-menu-item"><FileInput class="h-3.5 w-3.5" aria-hidden="true" />{{ t("admin.importRule") }}</span>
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
          v-if="(!readOnlyMode && errorsName) || (readOnlyMode && publicGroups.length) || showSource"
          class="sg-head-meta"
        >
          <p v-if="!readOnlyMode && errorsName" class="st-field-error text-xs m-0">{{ errorsName }}</p>
          <div v-if="readOnlyMode && publicGroups.length" class="sg-head-meta-row">
            <div class="sg-head-meta-groups">
              <Globe class="h-3.5 w-3.5 shrink-0" />
              <span v-for="group in publicGroups" :key="group" class="st-rule-chip">{{ group }}</span>
            </div>
          </div>
          <div v-else-if="showSource" class="sg-head-meta-row">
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
      <RuleTabs class="sg-mobile-tabs" :aria-label="t('shell.ruleManagement')">
        <button
          v-for="tab in mobileTabs"
          :key="tab.value"
          type="button"
          role="tab"
          :tabindex="mobilePane === tab.value ? 0 : -1"
          :aria-selected="mobilePane === tab.value"
          :class="{ 'is-filtered': tab.value === 'groups' && groupFilterLabel }"
          :aria-label="tab.value === 'groups' && groupFilterLabel ? [tab.label, groupFilterLabel].join(' · ') : undefined"
          @click="mobilePane = tab.value"
        >
          <component :is="tab.icon" class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />{{ tab.label }}
        </button>
      </RuleTabs>

      <!-- Studio main workspace -->
      <div class="sg-studio-grid" :class="{ 'has-diag': diagOpen, 'has-save-bar': workspaceDirty }">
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
          <RuleTabs
            class="sg-kind-tabs"
            :class="{ 'is-dynamic': mobilePane === 'dynamic' }"
            :aria-label="t('ruleEditor.filterRuleType')"
          >
            <button
              v-for="tab in kindTabs"
              :key="tab.value"
              type="button"
              role="tab"
              :tabindex="mobilePane !== 'dynamic' && kindFilter === tab.value ? 0 : -1"
              :aria-selected="mobilePane !== 'dynamic' && kindFilter === tab.value"
              @click="selectKind(tab.value)"
            >
              <component :is="tab.icon" class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              {{ tab.label }}<span class="sg-tab-count">{{ tab.count }}</span>
            </button>
            <button
              type="button"
              role="tab"
              class="sg-kind-dynamic"
              :tabindex="mobilePane === 'dynamic' ? 0 : -1"
              :aria-selected="mobilePane === 'dynamic'"
              @click="mobilePane = 'dynamic'"
            >
              <Zap class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />{{ t("admin.dynamic") }}
            </button>
          </RuleTabs>
          <RuleEntryTable
            v-show="mobilePane !== 'dynamic'"
            :key="currentRuleId"
            :kind-filter="kindFilter"
            :entries="draft.spec.entries"
            :groups="draft.spec.groups"
            :local-sets="localSets"
            :selected-filter="selectedGroupFilter"
            :target-options="targetOptions"
            :issues="issues"
            :highlighted-entry-id="highlightedEntryId"
            :focus-entry-id="pendingFocusEntryId"
            :disabled="readOnlyMode"
            @copy-error="emit('notify', t('common.copyFailed'), 'err')"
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
          <KeepAlive :key="'policy:' + currentRuleId">
            <UiScrollArea v-if="mobilePane === 'dynamic'" class="sg-policy-scroll">
              <RuleDynamicPanel
                :model-value="draft.profile"
                :groups="draft.spec.groups"
                :geo-disabled="geoDisabled"
                :disabled="readOnlyMode"
                @validate="scheduleValidate(180)"
              />
            </UiScrollArea>
          </KeepAlive>
        </div>

        <RuleDiagnosticsPanel
          v-if="diagOpen || mobilePane === 'diag'"
          ref="diagnostics"
          class="sg-studio-diag"
          :class="{ 'is-mobile-visible': mobilePane === 'diag' }"
          :validation="validation"
          :validating="validating"
          :validation-error="validationError"
          :preview="displayedPreview"
          :preview-loading="previewLoading"
          :ini-copied="isCopied(INI_COPY_KEY)"
          :route-testing="routeTesting"
          :route-test-input="routeTestInput"
          :diff="diffSummary"
          :rule-id="currentRuleId"
          :disabled="readOnlyMode"
          @update:route-test-input="(v) => (routeTestInput = v)"
          @run-route-test="runRouteTest"
          @run-validate="runValidate()"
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

    <RuleRoutingDialog
      v-model:rule="routingMapRule"
      :local-sets="localSets"
      :initial-filter="view === 'workspace' ? selectedGroupFilter : '__all__'"
    />

    <RuleShareDialog
      :item="shareTarget"
      :rules="rules"
      :rule-sets="ruleSets"
      :public-set-ids="publicSetIds"
      :public-base-url="publicBaseUrl"
      @close="sharedFile = null"
      @changed="updateSharing"
      @refresh="refreshLibrary"
    />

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
      @closed="exportTarget = null"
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
          <label class="st-label st-label--required">{{ t("rules.publicPageGroup") }}</label>
          <UiSelect v-model="publishForm.group" :options="publicGroupOptions" :aria-label="t('rules.publicPageGroup')" />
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
      :title="t('rules.publicPageGroup')"
      :description="t('rules.chooseConfigGroupRulePublicPage')"
      @update:open="(value) => !value && !publicSaving && (publicDialogOpen = false)"
    >
      <div class="space-y-3">
        <el-alert v-if="publicError" :title="publicError" type="error" :closable="false" show-icon />
        <div>
          <label class="st-label">{{ t("rules.publicPageGroup") }}</label>
          <UiSelect v-model="publicForm.group" :options="publicGroupOptions" :aria-label="t('rules.publicPageGroup')" />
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

.st-rule-badge--draft {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-rule-badge--muted {
  background: var(--st-bg-soft);
  color: var(--st-ink-3);
}

.st-rule-badge--err {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}

@media (min-width: 640px) and (min-height: 560px) {
  .st-rule-page:not(.st-rule-page--studio) {
    flex: 1 1 0;
    min-height: 0;
  }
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

.sg-mobile-tabs.sg-rule-tabs,
.sg-save-short {
  display: none;
}

.st-rule-page--studio {
  flex: 1 0 auto;
  min-height: 0;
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
  gap: 8px 12px;
  padding: 10px 12px;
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

.sg-head-name-input :deep(.el-input__inner) {
  font-size: 14px;
  font-weight: 630;
  color: var(--st-ink);
}

.sg-head-name-input :deep(.el-input__wrapper:not(:hover, .is-focus)) {
  box-shadow: none;
  background: var(--st-bg-soft);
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
  display: flex;
  align-items: center;
  min-width: 0;
  gap: 6px;
  flex-wrap: wrap;
  overflow-wrap: anywhere;
}

.sg-head-meta-url {
  max-width: min(460px, 60vw);
  font-size: 11px;
  color: var(--st-ink-3);
  opacity: 0.9;
}

:global(.sg-rule-menu-popper .sg-rule-menu-item) {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  font-size: 12.5px;
}

:global(.sg-rule-menu-popper .sg-rule-menu-item.is-danger) {
  color: var(--st-danger);
}

:global(.sg-rule-menu-popper .el-dropdown-menu) {
  min-width: 188px;
  padding: 6px;
  border-radius: 12px;
}

:global(.sg-rule-menu-popper .el-dropdown-menu__item) {
  min-height: 36px;
  gap: 8px;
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
  --group-width: clamp(244px, 19vw, 288px);
  flex: 1 0 460px;
  min-height: 460px;
  display: grid;
  grid-template-rows: minmax(0, 1fr);
  grid-template-columns: var(--group-width) minmax(0, 1fr);
  gap: 12px;
  align-items: stretch;
  width: 100%;
  min-width: 0;
}

.sg-studio-grid.has-diag {
  grid-template-columns: var(--group-width) minmax(0, 1fr) 316px;
}

.sg-studio-sidebar,
.sg-studio-diag {
  min-width: 0;
  min-height: 0;
  height: 100%;
}

.sg-studio-center {
  container-type: inline-size;
  box-shadow: var(--st-shadow-1);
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

.sg-kind-tabs.sg-rule-tabs {
  flex: none;
  margin: 10px 12px 2px;
}

.sg-kind-tabs:has(.sg-kind-dynamic[aria-selected="true"]) {
  --tab-color: var(--st-teal);
}

.sg-tab-count {
  padding: 1px 5px;
  border-radius: 5px;
  background: var(--st-bg-sink);
  color: var(--st-ink-3);
  font-family: var(--st-font-mono);
  font-size: 10.5px;
  font-weight: 550;
  transition: color var(--st-t), background-color var(--st-t);
}

[aria-selected="true"] .sg-tab-count {
  color: var(--st-brand-text);
  background: var(--st-brand-soft);
}

@container (max-width: 565px) {
  .sg-kind-tabs.sg-rule-tabs button { padding-inline: 3px; gap: 4px; }
  .sg-kind-tabs svg { display: none; }
}
@container (max-width: 465px) {
  .sg-kind-tabs.sg-rule-tabs { margin: 8px 10px 0; }
  .sg-kind-tabs .sg-tab-count { display: none; }
}

@keyframes sg-studio-enter {
  from { opacity: .48; transform: translateY(6px); }
  to { opacity: 1; transform: translateY(0); }
}

@media (prefers-reduced-motion: no-preference) {
  .sg-studio-header,
  .sg-studio-sidebar,
  .sg-studio-diag,
  .sg-policy-scroll,
  .sg-entry-panel { animation: sg-studio-enter 240ms var(--st-ease); }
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
  .sg-studio-grid.has-diag {
    grid-template-columns: 244px minmax(0, 1fr) 276px;
  }
}

@media (min-width: 1024px) and (max-width: 1199px) {
  .sg-studio-grid.has-diag {
    flex-basis: auto;
    grid-template-columns: var(--group-width) minmax(0, 1fr);
    grid-template-rows: minmax(460px, calc(100dvh - 350px)) auto;
  }

  .sg-studio-grid .sg-studio-diag {
    grid-column: 1 / -1;
    height: auto;
    max-height: 440px;
  }
}

/* The last row must scroll clear of the floating save control. */
@media (min-width: 1024px) {
  .sg-studio-grid.has-save-bar:not(.has-diag) :deep(.sg-entry-scroll),
  .sg-studio-grid.has-save-bar:not(.has-diag) .sg-policy-scroll,
  .sg-studio-grid.has-save-bar :deep(.sg-diag-body) { padding-bottom: 68px; }
  .sg-studio-grid:not(.has-diag) .sg-studio-diag { display: none; }
}

@media (max-width: 1023px) {
  .st-rule-page--studio { flex: none; }

  .sg-desktop-only-btn,
  .sg-head-sep--actions {
    display: none !important;
  }

  .sg-mobile-tabs.sg-rule-tabs {
    --tab-bg: var(--st-brand);
    --active-tab-text: var(--st-brand-ink);
    display: grid;
    box-shadow: var(--st-shadow-1), inset 0 0 0 1px var(--st-line);
    padding: 4px;
  }

  .sg-mobile-tabs .is-filtered::after {
    content: "";
    position: absolute;
    top: 6px;
    right: 6px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--st-brand);
  }

  .sg-mobile-tabs .is-filtered[aria-selected="true"]::after {
    background: var(--st-brand-ink);
  }

  .sg-kind-tabs.is-dynamic,
  .sg-kind-tabs.sg-rule-tabs .sg-kind-dynamic {
    display: none;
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

  .sg-studio-grid.has-save-bar { padding-bottom: 58px; }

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

@media (max-width: 1023px), (pointer: coarse) {
  .sg-head-actions :deep(.el-button),
  .sg-head-name-input :deep(.el-input__wrapper),
  .sg-back-btn {
    min-height: 36px;
  }

  .sg-head-actions .sg-rule-more-btn.el-button {
    width: 36px;
    min-width: 36px;
    height: 36px;
    min-height: 36px;
  }
}

@media (max-width: 639px) {
  .sg-head-main {
    padding: 8px 10px;
  }

  .sg-head-identity {
    flex: 1 1 100%;
    gap: 6px;
  }

  .sg-head-name-input {
    flex: 1 1 110px;
    min-width: 0;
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

  .sg-head-sep {
    display: none;
  }
}

@media (max-width: 469px) {
  .sg-mobile-tabs svg { display: none; }
}

@media (max-width: 495px) {
  .sg-head-primary {
    gap: 6px;
  }

  .sg-head-inspect.el-button,
  .sg-back-btn {
    width: 36px;
    min-width: 36px;
    justify-content: center;
    padding: 0;
  }

  .sg-head-inspect svg + span,
  .sg-back-label {
    display: none;
  }
}

@media (max-width: 479px) {
  .sg-head-config.el-button {
    width: 36px;
    min-width: 36px;
    padding: 0;
  }
  .sg-head-config svg + span { display: none; }
}

@media (max-width: 429px) {
  .sg-head-primary .sg-save-long { display: none; }
  .sg-head-primary .sg-save-short { display: inline; }
  .sg-head-primary :deep(.el-button:not(.sg-rule-more-btn, .sg-head-config, .sg-head-publish)),
  .sg-head-routing.el-button { padding-inline: 6px; }
  .sg-head-actions, .sg-head-group { gap: 4px; }
}

@media (max-width: 369px) {
  .sg-head-publish.el-button { width: 36px; min-width: 36px; padding: 0; }
  .sg-head-publish svg + span { display: none; }
}

</style>
