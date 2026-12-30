<script setup lang="ts">
import { literalMessage, t } from "@shared/i18n";
import ConfigImportDialog from "./public-page/ConfigImportDialog.vue";
import ExchangePanel from "./public-page/ExchangePanel.vue";
import ConfigExportDialog from "./public-page/ConfigExportDialog.vue";
import { remoteItemError, validateGroupName, type RemoteConfigEntry } from "./public-page/validation";
import {
  DEFAULT_REMOTE_CONFIG_TAG_PALETTE,
  REMOTE_CONFIG_MAX_TAGS,
  REMOTE_CONFIG_TAG_PALETTE_MAX,
  REMOTE_CONFIG_TAG_TEXT_MAX,
  copyRemoteConfigTags,
  normalizeHexColor,
  internalRuleId,
  sameRuleConfigUrl,
  tagStyle,
} from "@shared/remoteConfig";
import { REMOTE_CONFIG_MAX_ITEMS } from "@shared/remoteConfigTransfer";
import type { ProjectRulesReport, RemoteConfigItem, RemoteConfigTag, RuleInspection, RuleSummary, RuntimeSettings } from "@shared/types";
import type { UploadFile } from "element-plus";
import { ElAutocomplete } from "element-plus/es/components/autocomplete/index";
import "element-plus/es/components/autocomplete/style/css";
import {
  ArrowLeftRight,
  Camera,
  Check,
  ImagePlus,
  CheckCheck,
  ChevronDown,
  Download,
  FolderPlus,
  Globe,
  GripVertical,
  Layers,
  Link2,
  Palette,
  Pencil,
  Plus,
  Power,
  RefreshCw,
  RotateCcw,
  ScanSearch,
  Search,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Star,
  Tag,
  Trash2,
  TriangleAlert,
  Upload,
  X,
} from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { applyBranding } from "../branding";
import { useDraft } from "../composables/useDraft";
import { moveItemForPreview, useSortableDrag } from "../composables/useSortableDrag";
import { POPUP_OFFSET } from "../popupOffset";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import BrandMark from "./ui/BrandMark.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import RuleInspectReportDialog from "./rule-inspect/RuleInspectReportDialog.vue";
import { buildProjectPresetRoute } from "./rule-manager/presetMatch";
import type { RuleForkPayload } from "./rule-manager/ruleStudio";
import TagColorPicker from "./ui/TagColorPicker.vue";
import UiButton from "./ui/UiButton.vue";
import UiCollapse from "./ui/UiCollapse.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiScrollArea from "./ui/UiScrollArea.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiStateSwitch from "./ui/UiStateSwitch.vue";

const props = defineProps<{
  version?: string;
  focusSection?: "" | "shortlink" | "services" | "base-url";
}>();

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  focusConsumed: [];
  forkRule: [payload: RuleForkPayload];
  openBackends: [];
}>();

const inspectReport = ref<RuleInspection | null>(null);
const inspectReportOpen = ref(false);
const inspectingConfigKey = ref("");
const lastInspectFork = ref<RuleForkPayload | null>(null);

function inspectConfigKey(entry: { index: number; item: RemoteConfigItem }): string {
  return entry.item.dynamicRuleId ? `rule:${entry.item.dynamicRuleId}` : `url:${entry.index}:${entry.item.url}`;
}

async function inspectRemoteConfig(entry: { index: number; item: RemoteConfigItem }) {
  if (inspectingConfigKey.value) return;
  const key = inspectConfigKey(entry);
  inspectingConfigKey.value = key;
  try {
    if (entry.item.dynamicRuleId) {
      lastInspectFork.value = {
        kind: "rule",
        ruleId: entry.item.dynamicRuleId,
        name: entry.item.label || undefined,
      };
      inspectReport.value = await api.inspectRule({ ruleId: entry.item.dynamicRuleId });
    } else if (entry.item.builtinId) {
      lastInspectFork.value = {
        kind: "builtin",
        builtinId: entry.item.builtinId,
        name: entry.item.label || undefined,
      };
      inspectReport.value = await api.inspectRule({
        url: entry.item.url.trim(),
        name: entry.item.label || undefined,
      });
    } else {
      const url = entry.item.url.trim();
      if (!url) {
        emit("notify", t("publicPage.ruleConfigMissingValidRuleUrl"), "err");
        return;
      }
      lastInspectFork.value = {
        kind: "remote",
        url,
        name: entry.item.label || undefined,
      };
      inspectReport.value = await api.inspectRule({
        url,
        name: entry.item.label || undefined,
      });
    }
    inspectReportOpen.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    emit("notify", t("common.ruleInspectionFailedError", { error: message }), "err");
  } finally {
    inspectingConfigKey.value = "";
  }
}

function handleInspectFork() {
  const payload = lastInspectFork.value;
  if (!payload) return;
  inspectReportOpen.value = false;
  emit("forkRule", payload);
}

const {
  draft: form,
  dirty: settingsDirty,
  dirtyCount,
  commit: commitSettings,
  reset: resetSettings,
} = useDraft<RuntimeSettings>(DEFAULT_SETTINGS);

const loadingSettings = ref(true);
const loaded = ref(false);
const savedConvertEnabled = ref(false);
const loadError = ref("");
const saving = ref(false);
const fieldErrors = reactive<Record<string, string>>({});
const saveError = ref("");

const PUBLIC_SERVICE_SWITCHES = [
  "publicPageEnabled",
  "publicConvertEnabled",
  "shortLinkEnabled",
  "publicAggregationEnabled",
] as const;
const moreSettingsOpen = ref(false);
const publicServiceEnabledCount = computed(
  () => PUBLIC_SERVICE_SWITCHES.filter((key) => Boolean(form[key])).length,
);
const publicServiceStatusClass = computed(() => {
  const enabled = publicServiceEnabledCount.value;
  if (enabled === PUBLIC_SERVICE_SWITCHES.length) return "st-pill--ok";
  if (enabled === 0) return "st-pill--danger";
  return "st-pill--warn";
});
const linkedCapabilities = computed(() => [
  {
    key: "preflight",
    label: t("publicPage.capPreflightPreview"),
    active: form.publicPageEnabled && form.publicConvertEnabled,
  },
  {
    key: "shortCreate",
    label: t("publicPage.capShortLinkCreate"),
    active: form.publicPageEnabled && form.publicConvertEnabled && form.shortLinkEnabled,
  },
  {
    key: "shortVisit",
    label: t("publicPage.capShortLinkVisit"),
    active: form.shortLinkEnabled && form.publicConvertEnabled,
  },
  {
    key: "aggConvert",
    label: t("publicPage.capAggConvert"),
    active: form.publicAggregationEnabled && form.publicConvertEnabled,
  },
  {
    key: "nativeInbound",
    label: t("publicPage.capNativeInbound"),
    active: form.publicConvertEnabled,
  },
]);
const pageStatus = computed(() => {
  if (!form.publicPageEnabled) return { label: t("admin.off"), cls: "" };
  if (!form.publicConvertEnabled) return { label: t("publicPage.statusLimited"), cls: "st-pill--warn" };
  return { label: t("admin.running"), cls: "st-pill--ok" };
});
const convertStatus = computed(() => {
  if (!form.publicConvertEnabled) return { label: t("admin.off"), cls: "" };
  return { label: t("publicPage.statusCore"), cls: "st-pill--ok" };
});
const shortLinkStatus = computed(() => {
  if (!form.shortLinkEnabled) return { label: t("admin.off"), cls: "" };
  if (!form.publicConvertEnabled) return { label: t("publicPage.statusBlocked"), cls: "st-pill--warn" };
  if (!form.publicPageEnabled) return { label: t("publicPage.statusVisitOnly"), cls: "st-pill--accent" };
  return { label: t("admin.running"), cls: "st-pill--ok" };
});
const aggStatus = computed(() => {
  if (!form.publicAggregationEnabled) return { label: t("admin.off"), cls: "" };
  if (!form.publicConvertEnabled) return { label: t("publicPage.statusLocalOnly"), cls: "st-pill--accent" };
  return { label: t("admin.running"), cls: "st-pill--ok" };
});
const moreSettingsSummary = computed(() =>
  form.shortLinkSlidingRenewal
    ? t("publicPage.moreSettingsSummaryRenew", { days: form.shortLinkDefaultTtlDays })
    : t("publicPage.moreSettingsSummary", { days: form.shortLinkDefaultTtlDays }),
);
let focusSectionTimer: number | null = null;
const baseUrlSpotlight = ref(false);
let spotlightTimer: number | null = null;

const VALIDATED_FIELDS = [
  "brandName",
  "brandIcon",
  "defaultSubscriptionName",
  "shortLinkDefaultTtlDays",
  "shortLinkCreatePerMinute",
  "publicBaseUrl",
  "remoteConfigTagPalette",
] as const;

function clearFieldErrors() {
  for (const key of Object.keys(fieldErrors)) delete fieldErrors[key];
}

for (const key of VALIDATED_FIELDS) {
  watch(
    () => form[key],
    () => {
      delete fieldErrors[key];
      saveError.value = "";
    },
  );
}

watch(
  () => form.remoteConfigs,
  () => {
    delete fieldErrors.remoteConfigs;
    saveError.value = "";
  },
  { deep: true },
);

watch(
  () => form.remoteConfigTagPalette,
  () => {
    delete fieldErrors.remoteConfigTagPalette;
    saveError.value = "";
  },
  { deep: true },
);

function revealDelayMs() {
  return window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ? 0 : 360;
}

async function scrollToFirstError() {
  await nextTick();
  const formEl = document.getElementById("public-page-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  if (!moreSettingsOpen.value && target.closest("#public-more-settings")) {
    moreSettingsOpen.value = true;
    await nextTick();
    await new Promise<void>((resolve) => window.setTimeout(resolve, revealDelayMs()));
  }
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

function clearFocusSectionTimer() {
  if (focusSectionTimer !== null) {
    window.clearTimeout(focusSectionTimer);
    focusSectionTimer = null;
  }
  if (spotlightTimer !== null) {
    window.clearTimeout(spotlightTimer);
    spotlightTimer = null;
  }
}

function focusRequestedSection() {
  if (!props.focusSection || !loaded.value) return;
  const requested = props.focusSection;
  const targetId =
    requested === "base-url"
      ? "public-base-url-field"
      : requested === "shortlink"
        ? "public-shortlink"
        : requested === "services"
          ? "public-services"
          : "";
  if (targetId) {
    const needsExpand = requested === "shortlink" && !moreSettingsOpen.value;
    if (needsExpand) moreSettingsOpen.value = true;
    emit("focusConsumed");
    void nextTick(() => {
      clearFocusSectionTimer();
      focusSectionTimer = window.setTimeout(() => {
        focusSectionTimer = null;
        document
          .getElementById(targetId)
          ?.scrollIntoView({ block: "center", behavior: "smooth" });
        if (requested === "base-url") {
          baseUrlSpotlight.value = true;
          spotlightTimer = window.setTimeout(() => {
            spotlightTimer = null;
            baseUrlSpotlight.value = false;
          }, 2400);
        }
      }, needsExpand ? revealDelayMs() : 40);
    });
    return;
  }
  emit("focusConsumed");
}

watch(
  [() => props.focusSection, loaded],
  ([section, isLoaded]) => {
    if (section && isLoaded) focusRequestedSection();
  },
  { immediate: true },
);

const brandIconProcessing = ref(false);
const brandIconDragging = ref(false);
const brandPreviewName = computed(() => form.brandName.trim() || "Subgate");

function readBlobAsDataUrl(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error(t("publicPage.failedReadImage")));
    reader.readAsDataURL(blob);
  });
}

function loadImageElement(src: string) {
  return new Promise<HTMLImageElement>((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error(t("publicPage.failedParseImage")));
    img.src = src;
  });
}

type BrandIconKind = "png" | "jpeg" | "webp" | "gif" | "avif" | "ico" | "svg" | "unknown";

function detectBrandIconKind(bytes: Uint8Array, mime: string): BrandIconKind {
  const startsWith = (sig: number[], offset = 0) =>
    sig.every((value, index) => bytes[offset + index] === value);
  if (startsWith([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) return "png";
  if (startsWith([0xff, 0xd8, 0xff])) return "jpeg";
  if (startsWith([0x47, 0x49, 0x46, 0x38])) return "gif";
  if (startsWith([0x52, 0x49, 0x46, 0x46]) && startsWith([0x57, 0x45, 0x42, 0x50], 8)) return "webp";
  if (startsWith([0x00, 0x00, 0x01, 0x00])) return "ico";
  if (bytes.length >= 12 && String.fromCharCode(...bytes.slice(4, 8)) === "ftyp") {
    const brands = [String.fromCharCode(...bytes.slice(8, 12))];
    for (let offset = 16; offset + 4 <= Math.min(bytes.length, 64); offset += 4) {
      brands.push(String.fromCharCode(...bytes.slice(offset, offset + 4)));
    }
    if (brands.includes("avif") || brands.includes("avis")) return "avif";
  }
  const head = new TextDecoder("utf-8", { fatal: false })
    .decode(bytes.slice(0, 512))
    .replace(/^\uFEFF/, "")
    .trimStart();
  if (
    head.startsWith("<svg") ||
    ((head.startsWith("<?xml") || head.startsWith("<!--") || mime === "image/svg+xml") &&
      head.includes("<svg"))
  ) {
    return "svg";
  }
  return "unknown";
}

const BRAND_ICON_MIMES: Record<Exclude<BrandIconKind, "unknown" | "svg">, string> = {
  png: "image/png",
  jpeg: "image/jpeg",
  webp: "image/webp",
  gif: "image/gif",
  avif: "image/avif",
  ico: "image/x-icon",
};

const BRAND_ICON_FORMAT_HINT = computed(() => t("publicPage.iconsSupportPngJpgWebP"));

function renderBrandIconPng(img: HTMLImageElement, size: number) {
  if (!img.naturalWidth || !img.naturalHeight) throw new Error(t("publicPage.failedReadImageDimensions"));
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error(t("publicPage.imageProcessingNotSupportedBrowser"));
  const scale = Math.max(size / img.naturalWidth, size / img.naturalHeight);
  const width = img.naturalWidth * scale;
  const height = img.naturalHeight * scale;
  ctx.clearRect(0, 0, size, size);
  ctx.drawImage(img, (size - width) / 2, (size - height) / 2, width, height);
  return canvas.toDataURL("image/png");
}

async function processBrandIcon(file: File) {
  if (file.size > 2 * 1024 * 1024) {
    emit("notify", t("publicPage.iconFileCannotExceed2Mb"), "err");
    return;
  }
  brandIconProcessing.value = true;
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const kind = detectBrandIconKind(bytes, file.type);
    let dataUrl = "";
    if (kind === "svg") {
      dataUrl = await readBlobAsDataUrl(new Blob([bytes], { type: "image/svg+xml" }));
    } else if (kind === "ico") {
      const raw = await readBlobAsDataUrl(new Blob([bytes], { type: "image/x-icon" }));
      try {
        const img = await loadImageElement(raw);
        dataUrl = renderBrandIconPng(img, 128);
      } catch {
        dataUrl = raw;
      }
    } else if (kind !== "unknown") {
      const raw = await readBlobAsDataUrl(new Blob([bytes], { type: BRAND_ICON_MIMES[kind] }));
      const img = await loadImageElement(raw);
      dataUrl = renderBrandIconPng(img, 128);
    } else {
      emit("notify", BRAND_ICON_FORMAT_HINT.value, "err");
      return;
    }
    if (!/^data:image\/(png|svg\+xml|x-icon);base64,/.test(dataUrl)) {
      throw new Error(t("publicPage.unsupportedImageFormat"));
    }
    if (dataUrl.length > 280000) {
      emit("notify", t("publicPage.compressedIconTooLarge"), "err");
      return;
    }
    form.brandIcon = dataUrl;
    emit("notify", t("publicPage.iconUpdatedTakesEffectAfterSaving"), "ok");
  } catch (err) {
    emit(
      "notify",
      t("publicPage.iconProcessingFailedReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    brandIconProcessing.value = false;
  }
}

async function onBrandIconUploadChange(uploadFile: UploadFile) {
  if (saving.value || brandIconProcessing.value) return;
  const file = uploadFile.raw;
  if (file) await processBrandIcon(file);
}

function onBrandDragLeave(event: DragEvent) {
  const next = event.relatedTarget as Node | null;
  const current = event.currentTarget as HTMLElement | null;
  if (next && current?.contains(next)) return;
  brandIconDragging.value = false;
}

async function onBrandIconDrop(event: DragEvent) {
  brandIconDragging.value = false;
  const file = event.dataTransfer?.files?.[0];
  if (file) await processBrandIcon(file);
}

function resetBrandIcon() {
  form.brandIcon = "";
  emit("notify", t("publicPage.iconRestored"), "ok");
}

const versionPreview = computed(() => {
  const version = (props.version || "unknown").trim();
  const provider = form.versionProvider.trim();
  const core = `subgate v${version}`;
  return provider ? `${core} provided by ${provider}` : core;
});

interface RemoteConfigGroupView {
  name: string;
  entries: RemoteConfigEntry[];
  total: number;
  matched: number;
}

const remoteConfigSearch = ref("");
const searchQuery = computed(() => remoteConfigSearch.value.trim().toLowerCase());
const activeGroupName = ref("");

const allGroups = computed(() => {
  const map = new Map<string, RemoteConfigEntry[]>();
  form.remoteConfigs.forEach((item, index) => {
    const entry = { item, index };
    const existing = map.get(item.group);
    if (existing) existing.push(entry);
    else map.set(item.group, [entry]);
  });
  return [...map.entries()].map(([name, entries]) => ({ name, entries, total: entries.length }));
});

const visibleGroups = computed<RemoteConfigGroupView[]>(() => {
  const query = searchQuery.value;
  const result: RemoteConfigGroupView[] = [];
  for (const group of allGroups.value) {
    if (!query || group.name.toLowerCase().includes(query)) {
      result.push({ ...group, matched: group.total });
      continue;
    }
    const entries = group.entries.filter(
      (entry) =>
        entry.item.label.toLowerCase().includes(query) ||
        entry.item.url.toLowerCase().includes(query) ||
        (entry.item.tags ?? []).some((tag) => tag.text.toLowerCase().includes(query)),
    );
    if (entries.length > 0) result.push({ ...group, entries, matched: entries.length });
  }
  return result;
});

const activeGroup = computed(
  () => visibleGroups.value.find((group) => group.name === activeGroupName.value) ?? visibleGroups.value[0] ?? null,
);
const activeGroupEntries = computed(() => activeGroup.value?.entries ?? []);
const defaultIndex = computed(() => {
  const flagged = form.remoteConfigs.findIndex((item) => item.isDefault);
  if (flagged >= 0) return flagged;
  return form.remoteConfigs.length > 0 ? 0 : -1;
});
const defaultItem = computed(() =>
  defaultIndex.value >= 0 ? (form.remoteConfigs[defaultIndex.value] ?? null) : null,
);

watch(
  visibleGroups,
  (groups) => {
    if (!groups.some((group) => group.name === activeGroupName.value)) {
      activeGroupName.value = groups[0]?.name ?? "";
    }
  },
  { immediate: true },
);

function isDefaultGroup(name: string): boolean {
  return Boolean(defaultItem.value && defaultItem.value.group === name);
}

function groupedItems(): Array<{ name: string; items: RemoteConfigItem[] }> {
  const map = new Map<string, RemoteConfigItem[]>();
  for (const item of form.remoteConfigs) {
    const list = map.get(item.group);
    if (list) list.push(item);
    else map.set(item.group, [item]);
  }
  return [...map.entries()].map(([name, items]) => ({ name, items }));
}

function writeGroupedItems(groups: Array<{ name: string; items: RemoteConfigItem[] }>) {
  form.remoteConfigs = groups
    .filter((group) => group.items.length > 0)
    .flatMap((group) => group.items.map((item) => ({ ...item })));
}

const rcGroupsRef = ref<InstanceType<typeof UiScrollArea> | null>(null);
const rcGroupRefs = new Map<string, HTMLElement>();

function setRcGroupRef(name: string, el: unknown) {
  if (el instanceof HTMLElement) rcGroupRefs.set(name, el);
  else rcGroupRefs.delete(name);
}

const canDragRcGroups = computed(() => visibleGroups.value.length > 1);

function reorderGroup(fromName: string, toName: string) {
  const groups = groupedItems();
  const fromIdx = groups.findIndex((group) => group.name === fromName);
  const toIdx = groups.findIndex((group) => group.name === toName);
  if (fromIdx < 0 || toIdx < 0 || fromIdx === toIdx) return;
  const [moved] = groups.splice(fromIdx, 1);
  if (!moved) return;
  groups.splice(toIdx, 0, moved);
  writeGroupedItems(groups);
  emit("notify", t("remoteConfig.groupNameOrderUpdatedTakesEffect", { name: fromName }), "ok");
}

const rcGroupDrag = useSortableDrag({
  getContainer: () => rcGroupsRef.value?.element ?? null,
  getItemElement: (visIdx) => {
    const group = visibleGroups.value[visIdx];
    return group ? (rcGroupRefs.get(group.name) ?? null) : null;
  },
  getItemCount: () => visibleGroups.value.length,
  onCommit: (fromVis, toVis) => {
    const fromGroup = visibleGroups.value[fromVis];
    const toGroup = visibleGroups.value[toVis];
    if (!fromGroup || !toGroup || fromGroup.name === toGroup.name) return;
    reorderGroup(fromGroup.name, toGroup.name);
  },
  edgePx: 56,
  maxSpeedPx: 16,
});

const displayedRcGroups = computed(() => {
  const indexed = visibleGroups.value.map((group, visIdx) => ({ group, visIdx }));
  return canDragRcGroups.value
    ? moveItemForPreview(indexed, rcGroupDrag.dragFrom.value, rcGroupDrag.dragTo.value)
    : indexed;
});

function onRcGroupHandlePointerDown(visIdx: number, event: PointerEvent) {
  if (!canDragRcGroups.value) return;
  rcGroupDrag.startDrag(visIdx, event);
}

const rcItemsRef = ref<InstanceType<typeof UiScrollArea> | null>(null);
const rcItemRefs = new Map<number, HTMLElement>();

function setRcItemRef(index: number, el: unknown) {
  if (el instanceof HTMLElement) rcItemRefs.set(index, el);
  else rcItemRefs.delete(index);
}

const canDragRcItems = computed(() => activeGroupEntries.value.length > 1);

function reorderConfig(groupName: string, fromGlobalIndex: number, toGlobalIndex: number) {
  const fromRef = form.remoteConfigs[fromGlobalIndex];
  const toRef = form.remoteConfigs[toGlobalIndex];
  if (!fromRef || !toRef) return;
  const groups = groupedItems();
  const group = groups.find((item) => item.name === groupName);
  if (!group) return;
  const fromIdx = group.items.indexOf(fromRef);
  const toIdx = group.items.indexOf(toRef);
  if (fromIdx < 0 || toIdx < 0 || fromIdx === toIdx) return;
  const [moved] = group.items.splice(fromIdx, 1);
  if (!moved) return;
  group.items.splice(toIdx, 0, moved);
  writeGroupedItems(groups);
  emit("notify", t("remoteConfig.ruleConfigOrderUpdatedTakesEffect"), "ok");
}

const rcItemDrag = useSortableDrag({
  getContainer: () => rcItemsRef.value?.element ?? null,
  getItemElement: (visIdx) => {
    const entry = activeGroupEntries.value[visIdx];
    return entry ? (rcItemRefs.get(entry.index) ?? null) : null;
  },
  getItemCount: () => activeGroupEntries.value.length,
  onCommit: (fromVis, toVis) => {
    const groupName = activeGroup.value?.name;
    const fromEntry = activeGroupEntries.value[fromVis];
    const toEntry = activeGroupEntries.value[toVis];
    if (!groupName || !fromEntry || !toEntry || fromEntry.index === toEntry.index) return;
    reorderConfig(groupName, fromEntry.index, toEntry.index);
  },
  edgePx: 64,
  maxSpeedPx: 18,
});

const displayedRcItems = computed(() => {
  const indexed = activeGroupEntries.value.map((entry, visIdx) => ({ entry, visIdx }));
  return canDragRcItems.value
    ? moveItemForPreview(indexed, rcItemDrag.dragFrom.value, rcItemDrag.dragTo.value)
    : indexed;
});

function onRcItemHandlePointerDown(visIdx: number, event: PointerEvent) {
  if (!canDragRcItems.value) return;
  rcItemDrag.startDrag(visIdx, event);
}

watch(
  () => activeGroup.value?.name,
  () => {
    if (rcItemDrag.isDragging.value) rcItemDrag.cancel();
  },
);

function setDefaultConfig(entry: RemoteConfigEntry) {
  if (entry.index === defaultIndex.value) return;
  const target = form.remoteConfigs[entry.index];
  if (!target) return;
  form.remoteConfigs = form.remoteConfigs.map((item, index) => ({
    ...item,
    isDefault: index === entry.index,
  }));
  emit("notify", t("remoteConfig.labelSetPublicPageDefaultTakes", { label: target.label }), "ok");
}

type RemoteConfigIssueSeverity = "warning" | "error";

interface RemoteConfigIssue {
  key: "duplicate-url" | "duplicate-label" | "invalid";
  severity: RemoteConfigIssueSeverity;
  badge: string;
  message: string;
}

interface RemoteConfigIssueInfo {
  issues: RemoteConfigIssue[];
  severity: RemoteConfigIssueSeverity;
}

const remoteConfigEntryIssues = computed(() => {
  const urlCounts = new Map<string, number>();
  const labelCounts = new Map<string, number>();
  const groupKey = (value: string) => value.trim();
  for (const item of form.remoteConfigs) {
    const group = groupKey(item.group);
    const url = item.url.trim();
    const label = item.label.trim().toLowerCase();
    if (url) {
      const key = `${group}\u0000${url}`;
      urlCounts.set(key, (urlCounts.get(key) ?? 0) + 1);
    }
    if (label) {
      const key = `${group}\u0000${label}`;
      labelCounts.set(key, (labelCounts.get(key) ?? 0) + 1);
    }
  }
  const map = new Map<number, RemoteConfigIssueInfo>();
  form.remoteConfigs.forEach((item, index) => {
    const issues: RemoteConfigIssue[] = [];
    const error = remoteItemError(item);
    if (error) {
      issues.push({ key: "invalid", severity: "error", badge: t("remoteConfig.invalidRuleConfig"), message: error });
    }
    const group = groupKey(item.group);
    const url = item.url.trim();
    const label = item.label.trim().toLowerCase();
    if (url) {
      const count = urlCounts.get(`${group}\u0000${url}`) ?? 1;
      if (count > 1) {
        issues.push({
          key: "duplicate-url",
          severity: "warning",
          badge: t("remoteConfig.duplicateUrl"),
          message: t("remoteConfig.groupHasCountItemsSameUrl", { count }),
        });
      }
    }
    if (label) {
      const count = labelCounts.get(`${group}\u0000${label}`) ?? 1;
      if (count > 1) {
        issues.push({
          key: "duplicate-label",
          severity: "warning",
          badge: t("remoteConfig.duplicateName"),
          message: t("remoteConfig.groupHasCountItemsSameName", { count }),
        });
      }
    }
    if (issues.length > 0) {
      map.set(index, {
        issues,
        severity: issues.some((issue) => issue.severity === "error") ? "error" : "warning",
      });
    }
  });
  return map;
});

const remoteConfigIssues = computed(() => {
  const groups = new Map<string, { count: number; severity: RemoteConfigIssueSeverity }>();
  let totalItems = 0;
  let duplicateItems = 0;
  let invalidItems = 0;
  remoteConfigEntryIssues.value.forEach((info, index) => {
    const item = form.remoteConfigs[index];
    if (!item) return;
    totalItems += 1;
    if (info.issues.some((issue) => issue.key === "invalid")) invalidItems += 1;
    if (info.issues.some((issue) => issue.key !== "invalid")) duplicateItems += 1;
    const current = groups.get(item.group);
    if (!current) {
      groups.set(item.group, { count: 1, severity: info.severity });
    } else {
      current.count += 1;
      if (info.severity === "error") current.severity = "error";
    }
  });
  return { totalItems, duplicateItems, invalidItems, groups };
});

const remoteConfigIssueSummary = computed(() => {
  const { duplicateItems, invalidItems } = remoteConfigIssues.value;
  if (duplicateItems > 0 && invalidItems > 0) {
    return t(
      "remoteConfig.issuesSummary",
      { duplicates: duplicateItems, invalid: invalidItems },
    );
  }
  if (duplicateItems > 0) {
    return t("remoteConfig.groupContainsRuleConfigsSameName");
  }
  return t("remoteConfig.someRuleConfigItemsFailValidation");
});

const firstIssueGroup = computed(() => {
  for (const group of allGroups.value) {
    if (remoteConfigIssues.value.groups.has(group.name)) return group.name;
  }
  return "";
});

function entryIssues(entry: RemoteConfigEntry): RemoteConfigIssue[] {
  return remoteConfigEntryIssues.value.get(entry.index)?.issues ?? [];
}

function entryIssueSeverity(entry: RemoteConfigEntry): RemoteConfigIssueSeverity | "" {
  return remoteConfigEntryIssues.value.get(entry.index)?.severity ?? "";
}

function groupIssueCount(name: string): number {
  return remoteConfigIssues.value.groups.get(name)?.count ?? 0;
}

function groupIssueSeverity(name: string): RemoteConfigIssueSeverity {
  return remoteConfigIssues.value.groups.get(name)?.severity ?? "warning";
}

function focusFirstIssueGroup() {
  const group = firstIssueGroup.value;
  if (!group) return;
  if (remoteConfigSearch.value) remoteConfigSearch.value = "";
  activeGroupName.value = group;
}

const configDialogOpen = ref(false);
const configDialogMode = ref<"create" | "edit" | "group">("create");
const editingConfigIndex = ref<number | null>(null);
const configForm = reactive({
  group: "",
  label: "",
  url: "",
  tags: [] as RemoteConfigTag[],
  builtinId: "",
  dynamicRuleId: "",
});
const configFormError = ref("");
const defaultTagPalette = [...DEFAULT_REMOTE_CONFIG_TAG_PALETTE];
const presetTagColors = computed(() => {
  const colors = (form.remoteConfigTagPalette ?? [])
    .map((color) => normalizeHexColor(color))
    .filter((color): color is string => Boolean(color));
  return colors.length ? colors : defaultTagPalette;
});
const groupNameOptions = computed(() => allGroups.value.map((group) => group.name));
const configDialogTitle = computed(() => {
  if (configDialogMode.value === "group") return t("remoteConfig.newGroup");
  if (configDialogMode.value === "edit") return t("remoteConfig.editRuleConfig");
  return t("remoteConfig.addRuleConfig");
});
const configDialogDescription = computed(() => {
  if (configDialogMode.value === "group") return t("remoteConfig.createGroupAddItsFirstRule");
  if (configDialogMode.value === "edit") {
    if (configForm.builtinId || configForm.dynamicRuleId) {
      return t("remoteConfig.ruleConfigManagedRuleManagementAdjust");
    }
    return t("remoteConfig.changeGroupNameRuleUrlTags");
  }
  return t("remoteConfig.enterGroupNameRuleUrlOptional");
});

const TAG_PALETTE_SUGGESTIONS = [
  ...DEFAULT_REMOTE_CONFIG_TAG_PALETTE,
  "#0ea5e9",
  "#f97316",
  "#84cc16",
  "#8b5cf6",
];

const paletteDialogOpen = ref(false);
const paletteError = ref("");

function openPaletteDialog() {
  paletteError.value = "";
  paletteDialogOpen.value = true;
}

function closePaletteDialog() {
  paletteError.value = "";
  paletteDialogOpen.value = false;
}

function addPaletteColor() {
  if (form.remoteConfigTagPalette.length >= REMOTE_CONFIG_TAG_PALETTE_MAX) return;
  paletteError.value = "";
  const used = new Set(form.remoteConfigTagPalette.map((color) => normalizeHexColor(color) ?? color));
  const next =
    TAG_PALETTE_SUGGESTIONS.find((color) => !used.has(color)) ??
    DEFAULT_REMOTE_CONFIG_TAG_PALETTE[form.remoteConfigTagPalette.length % DEFAULT_REMOTE_CONFIG_TAG_PALETTE.length] ??
    "#2563eb";
  form.remoteConfigTagPalette.push(next);
}

function removePaletteColor(index: number) {
  if (form.remoteConfigTagPalette.length <= 1) return;
  paletteError.value = "";
  form.remoteConfigTagPalette.splice(index, 1);
}

function resetPalette() {
  paletteError.value = "";
  form.remoteConfigTagPalette.splice(0, form.remoteConfigTagPalette.length, ...DEFAULT_REMOTE_CONFIG_TAG_PALETTE);
}

function handlePaletteColorInput(index: number, event: Event) {
  const input = event.target as HTMLInputElement;
  const fallback = normalizeHexColor(form.remoteConfigTagPalette[index] ?? "") ?? "#2563eb";
  const normalized = normalizeHexColor(input.value);
  if (!normalized) {
    paletteError.value = t("remoteConfig.selectValidColor");
    input.value = fallback;
    return;
  }
  if (form.remoteConfigTagPalette.some((color, i) => i !== index && normalizeHexColor(color) === normalized)) {
    paletteError.value = t("remoteConfig.colorAlreadyPresetPalette");
    input.value = fallback;
    return;
  }
  paletteError.value = "";
  form.remoteConfigTagPalette[index] = normalized;
}

function addConfigTag() {
  if (configForm.tags.length >= REMOTE_CONFIG_MAX_TAGS) return;
  configForm.tags.push({ text: "", color: presetTagColors.value[0] ?? defaultTagPalette[0] ?? "#2563eb" });
}

function removeConfigTag(index: number) {
  configForm.tags.splice(index, 1);
}

function normalizedConfigTags(): RemoteConfigTag[] {
  return configForm.tags
    .map((tag) => ({
      text: tag.text.trim(),
      color: normalizeHexColor(tag.color) ?? tag.color.trim(),
    }))
    .filter((tag) => tag.text.length > 0);
}

const projectRuleLoaded = ref(false);
const projectRuleLoading = ref(false);
type ProjectRuleOption = {
  value: string;
  id: string;
  label: string;
  description: string;
  sourceKind: "repo" | "user";
  channel?: "stable" | "test";
  channelLabel: string;
  url: string;
  tags: RemoteConfigTag[];
};
const projectRuleOptions = ref<ProjectRuleOption[]>([]);
const projectRuleDisabled = ref(false);
const projectRuleError = ref("");
let projectRulePromise: Promise<void> | null = null;

function applyProjectRulesReport(res: ProjectRulesReport): void {
  if (res.enabled === false) {
    projectRuleDisabled.value = true;
    projectRuleOptions.value = [];
    projectRuleLoaded.value = true;
    return;
  }
  projectRuleDisabled.value = false;
  const list: ProjectRuleOption[] = [];
  const stable = (res.channels ?? []).find((item) => item.channel === "stable");
  for (const item of stable?.items ?? []) {
    const url = item.url?.trim() || buildProjectPresetRoute(item.id, "stable");
    list.push({
      value: url,
      id: item.id,
      label: item.label,
      description: item.description,
      sourceKind: "repo",
      channel: "stable",
      channelLabel: t("remoteConfig.stableChannel"),
      url,
      tags: item.tags ?? [],
    });
  }
  if (res.includeTest && !res.testMatchesStable) {
    const test = (res.channels ?? []).find((item) => item.channel === "test");
    for (const item of test?.items ?? []) {
      const url = item.url?.trim() || buildProjectPresetRoute(item.id, "test");
      list.push({
        value: url,
        id: item.id,
        label: item.label,
        description: item.description,
        sourceKind: "repo",
        channel: "test",
        channelLabel: t("admin.testChannel"),
        url,
        tags: item.tags ?? [],
      });
    }
  }
  projectRuleOptions.value = list;
  projectRuleLoaded.value = true;
}

async function ensureProjectRuleOptions(): Promise<void> {
  if (projectRuleLoaded.value) return;
  if (projectRulePromise) return projectRulePromise;
  projectRuleLoading.value = true;
  projectRuleError.value = "";
  projectRulePromise = (async () => {
    try {
      // 公开页配置运行在管理端口，走管理端接口拉取项目预设（正式版优先，必要时含测试版）
      const res = await api.projectRules();
      applyProjectRulesReport(res);
    } catch (err) {
      projectRuleError.value = err instanceof Error ? err.message : t("remoteConfig.failedLoad");
    } finally {
      projectRuleLoading.value = false;
      projectRulePromise = null;
    }
  })();
  return projectRulePromise;
}

function buildRuleUrlSuggestions(): ProjectRuleOption[] {
  const list: ProjectRuleOption[] = [...projectRuleOptions.value];
  for (const item of form.remoteConfigs) {
    if (item.builtinId || item.dynamicRuleId) continue;
    const url = item.url.trim();
    if (!url) continue;
    if (list.some((existing) => sameRuleConfigUrl(existing.url, url))) continue;
    list.push({
      value: url,
      id: url,
      label: item.label.trim() || url,
      description: "",
      sourceKind: "user",
      channelLabel: t("remoteConfig.custom"),
      url,
      tags: item.tags ?? [],
    });
  }
  return list;
}

function isProjectRuleUsed(url: string): boolean {
  return form.remoteConfigs.some(
    (item, index) => index !== editingConfigIndex.value && sameRuleConfigUrl(item.url, url),
  );
}

async function queryProjectRuleSuggestions(
  queryString: string,
  cb: (suggestions: ProjectRuleOption[]) => void,
): Promise<void> {
  await ensureProjectRuleOptions();
  const q = queryString.trim().toLowerCase();
  const list = buildRuleUrlSuggestions();
  if (!q || list.some((item) => item.url.toLowerCase() === q)) {
    cb(list);
    return;
  }
  cb(
    list.filter(
      (item) =>
        item.label.toLowerCase().includes(q) ||
        item.id.toLowerCase().includes(q) ||
        item.url.toLowerCase().includes(q) ||
        item.channelLabel.toLowerCase().includes(q),
    ),
  );
}

function onSelectProjectRulePreset(raw: Record<string, unknown>): void {
  const opt = raw as ProjectRuleOption;
  if (!opt?.url) return;
  configForm.url = opt.url;
  if (!configForm.label.trim()) {
    configForm.label =
      opt.sourceKind === "repo" && opt.channel === "test"
        ? `${opt.label}（${t("admin.testChannel")}）`
        : opt.label;
  }
  if (!configForm.tags.length && opt.tags?.length) {
    configForm.tags = copyRemoteConfigTags(opt.tags);
  }
}

function normalizeConfigUrlInput(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed || configForm.builtinId || configForm.dynamicRuleId) return trimmed;
  const matchedPreset = projectRuleOptions.value.find((item) => sameRuleConfigUrl(item.url, trimmed));
  return matchedPreset ? matchedPreset.url : trimmed;
}

function openConfigCreate() {
  void ensureProjectRuleOptions();
  configDialogMode.value = "create";
  editingConfigIndex.value = null;
  configForm.group = activeGroup.value?.name ?? allGroups.value[0]?.name ?? "";
  configForm.label = "";
  configForm.url = "";
  configForm.tags = [];
  configForm.builtinId = "";
  configForm.dynamicRuleId = "";
  configFormError.value = "";
  configDialogOpen.value = true;
}

function openGroupCreate() {
  void ensureProjectRuleOptions();
  configDialogMode.value = "group";
  editingConfigIndex.value = null;
  configForm.group = "";
  configForm.label = "";
  configForm.url = "";
  configForm.tags = [];
  configForm.builtinId = "";
  configForm.dynamicRuleId = "";
  configFormError.value = "";
  configDialogOpen.value = true;
}

function openConfigEdit(entry: RemoteConfigEntry) {
  void ensureProjectRuleOptions();
  configDialogMode.value = "edit";
  editingConfigIndex.value = entry.index;
  configForm.group = entry.item.group;
  configForm.label = entry.item.label;
  configForm.url = entry.item.url;
  configForm.tags = copyRemoteConfigTags(entry.item.tags);
  configForm.builtinId = entry.item.builtinId ?? "";
  configForm.dynamicRuleId = entry.item.dynamicRuleId ?? "";
  configFormError.value = "";
  configDialogOpen.value = true;
}

function validateConfigForm(): string {
  const group = configForm.group.trim();
  const groupError = validateGroupName(group);
  if (groupError) return groupError;
  if (configDialogMode.value === "group" && allGroups.value.some((item) => item.name === group)) {
    return t("remoteConfig.groupAlreadyExistsAddRuleConfig");
  }
  if (configDialogMode.value !== "edit" && form.remoteConfigs.length >= 300) {
    return t("remoteConfig.up300RuleConfigs");
  }
  return remoteItemError({
    group,
    label: configForm.label,
    url: normalizeConfigUrlInput(configForm.url),
    tags: normalizedConfigTags(),
    ...(configForm.builtinId ? { builtinId: configForm.builtinId } : {}),
    ...(configForm.dynamicRuleId ? { dynamicRuleId: configForm.dynamicRuleId } : {}),
  });
}

function submitConfigEditor() {
  const error = validateConfigForm();
  if (error) {
    configFormError.value = error;
    return;
  }
  const editingIndex = configDialogMode.value === "edit" ? editingConfigIndex.value : null;
  const wasDefault = editingIndex !== null && editingIndex === defaultIndex.value;
  const next: RemoteConfigItem = {
    group: configForm.group.trim(),
    label: configForm.label.trim(),
    url: normalizeConfigUrlInput(configForm.url),
    tags: normalizedConfigTags(),
    ...(wasDefault ? { isDefault: true } : {}),
    ...(configForm.builtinId ? { builtinId: configForm.builtinId } : {}),
    ...(configForm.dynamicRuleId ? { dynamicRuleId: configForm.dynamicRuleId } : {}),
  };
  if (configDialogMode.value === "edit") {
    const index = editingIndex;
    const removed = index === null ? null : (form.remoteConfigs[index] ?? null);
    if (removed) {
      const groups = groupedItems();
      if (removed.group === next.group) {
        // 同分组编辑保持原位置，避免编辑首项/默认项后默认配置被改变
        for (const group of groups) {
          const position = group.items.indexOf(removed);
          if (position >= 0) {
            group.items[position] = next;
            break;
          }
        }
      } else {
        for (const group of groups) group.items = group.items.filter((item) => item !== removed);
        const targetGroup = groups.find((group) => group.name === next.group);
        if (targetGroup) targetGroup.items.push(next);
        else groups.push({ name: next.group, items: [next] });
      }
      writeGroupedItems(groups);
      activeGroupName.value = next.group;
      emit("notify", t("remoteConfig.ruleConfigLabelUpdatedTakesEffect", { label: next.label }), "ok");
    }
  } else {
    const groups = groupedItems();
    const targetGroup = groups.find((group) => group.name === next.group);
    if (targetGroup) targetGroup.items.push(next);
    else groups.push({ name: next.group, items: [next] });
    writeGroupedItems(groups);
    activeGroupName.value = next.group;
    emit(
      "notify",
      configDialogMode.value === "group"
        ? t("remoteConfig.groupCreated", { group: next.group })
        : t("remoteConfig.ruleConfigLabelAddedTakesEffect", { label: next.label }),
      "ok",
    );
  }
  configDialogOpen.value = false;
  configFormError.value = "";
}

const dynamicRulePickerOpen = ref(false);
const dynamicRulePickerLoading = ref(false);
const dynamicRulePickerError = ref("");
const dynamicRulePickerRules = ref<RuleSummary[]>([]);
const dynamicRulePickerGroup = ref("");
const dynamicRulePickerSelected = ref<string[]>([]);
const dynamicRulePickerQuery = ref("");
const dynamicRuleDefaultGroup = ref("");

const existingDynamicRuleIds = computed(
  () =>
    new Set(
      form.remoteConfigs
        .map((item) => item.dynamicRuleId)
        .filter((id): id is string => Boolean(id)),
    ),
);
const publishedDynamicRules = computed(() =>
  dynamicRulePickerRules.value.filter((rule) => rule.status === "published"),
);
const filteredDynamicRules = computed(() => {
  const query = dynamicRulePickerQuery.value.trim().toLowerCase();
  if (!query) return publishedDynamicRules.value;
  return publishedDynamicRules.value.filter(
    (rule) =>
      rule.name.toLowerCase().includes(query) ||
      rule.description.toLowerCase().includes(query),
  );
});
const dynamicRuleGroupChoices = computed(() => {
  const names = new Set<string>();
  if (dynamicRuleDefaultGroup.value) names.add(dynamicRuleDefaultGroup.value);
  for (const group of allGroups.value) names.add(group.name);
  return [...names];
});
const pickableDynamicRules = computed(() =>
  filteredDynamicRules.value.filter((rule) => !existingDynamicRuleIds.value.has(rule.id)),
);
const allPickableDynamicSelected = computed(
  () =>
    pickableDynamicRules.value.length > 0 &&
    pickableDynamicRules.value.every((rule) => dynamicRulePickerSelected.value.includes(rule.id)),
);

function toggleDynamicRuleSelection(id: string) {
  if (existingDynamicRuleIds.value.has(id)) return;
  const next = new Set(dynamicRulePickerSelected.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  dynamicRulePickerSelected.value = [...next];
}

function toggleAllDynamicRules() {
  if (allPickableDynamicSelected.value) {
    const pickable = new Set(pickableDynamicRules.value.map((rule) => rule.id));
    dynamicRulePickerSelected.value = dynamicRulePickerSelected.value.filter(
      (id) => !pickable.has(id),
    );
    return;
  }
  dynamicRulePickerSelected.value = [
    ...new Set([
      ...dynamicRulePickerSelected.value,
      ...pickableDynamicRules.value.map((rule) => rule.id),
    ]),
  ];
}

async function loadDynamicRulePickerData() {
  dynamicRulePickerLoading.value = true;
  dynamicRulePickerError.value = "";
  try {
    const [ruleRes, sourceRes] = await Promise.all([api.rules(), api.ruleSources()]);
    dynamicRulePickerRules.value = ruleRes.rules ?? [];
    if (sourceRes.defaultGroup) dynamicRuleDefaultGroup.value = sourceRes.defaultGroup;
    if (!dynamicRulePickerGroup.value) dynamicRulePickerGroup.value = dynamicRuleDefaultGroup.value;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    dynamicRulePickerError.value = t("remoteConfig.failedLoadRulesReason", { reason: message });
  } finally {
    dynamicRulePickerLoading.value = false;
  }
}

function openDynamicRulePicker() {
  dynamicRulePickerOpen.value = true;
  dynamicRulePickerQuery.value = "";
  dynamicRulePickerSelected.value = [];
  dynamicRulePickerError.value = "";
  dynamicRulePickerRules.value = [];
  dynamicRulePickerGroup.value = activeGroup.value?.name ?? "";
  void loadDynamicRulePickerData();
}

function closeDynamicRulePicker() {
  dynamicRulePickerOpen.value = false;
  dynamicRulePickerSelected.value = [];
  dynamicRulePickerError.value = "";
}

function submitDynamicRulePick() {
  const group = dynamicRulePickerGroup.value.trim();
  const groupError = validateGroupName(group);
  if (groupError) {
    dynamicRulePickerError.value = groupError;
    return;
  }
  if (!dynamicRulePickerSelected.value.length) {
    dynamicRulePickerError.value = t("remoteConfig.selectLeastOnePublishedRule");
    return;
  }
  const picked = dynamicRulePickerSelected.value
    .map((id) =>
      dynamicRulePickerRules.value.find((rule) => rule.id === id && rule.status === "published"),
    )
    .filter((rule): rule is RuleSummary => Boolean(rule));
  if (!picked.length) {
    dynamicRulePickerError.value = t("remoteConfig.unpublishedRule");
    return;
  }
  const remaining = REMOTE_CONFIG_MAX_ITEMS - form.remoteConfigs.length;
  if (picked.length > remaining) {
    dynamicRulePickerError.value = t("remoteConfig.mostMaxRuleConfigsAllowedAdd", {
      max: REMOTE_CONFIG_MAX_ITEMS,
      remaining: Math.max(remaining, 0),
    });
    return;
  }
  const existing = new Set(existingDynamicRuleIds.value);
  const additions: RemoteConfigItem[] = [];
  for (const rule of picked) {
    if (existing.has(rule.id)) continue;
    existing.add(rule.id);
    additions.push({
      group,
      label: rule.name,
      url: `/__sg/rules/${rule.id}.ini`,
      tags: [],
      dynamicRuleId: rule.id,
    });
  }
  if (!additions.length) {
    dynamicRulePickerError.value = t("remoteConfig.selectedRulesAlreadyRuleConfigs");
    return;
  }
  const groups = groupedItems();
  const target = groups.find((item) => item.name === group);
  if (target) target.items.push(...additions);
  else groups.push({ name: group, items: additions });
  writeGroupedItems(groups);
  if (!searchQuery.value) activeGroupName.value = group;
  emit(
    "notify",
    t("remoteConfig.addedCountRuleRuleConfigGroup", {
      count: additions.length,
      group,
    }),
    "ok",
  );
  closeDynamicRulePicker();
}

const renameDialogOpen = ref(false);
const renameForm = reactive({ original: "", name: "" });
const renameFormError = ref("");

function openRenameGroup(name: string) {
  renameForm.original = name;
  renameForm.name = name;
  renameFormError.value = "";
  renameDialogOpen.value = true;
}

function submitRenameGroup() {
  const nextName = renameForm.name.trim();
  const error = validateGroupName(nextName);
  if (error) {
    renameFormError.value = error;
    return;
  }
  const original = renameForm.original;
  if (nextName !== original && allGroups.value.some((group) => group.name === nextName)) {
    renameFormError.value = t("remoteConfig.groupNameAlreadyExistsChooseAnother");
    return;
  }
  if (nextName !== original) {
    form.remoteConfigs = form.remoteConfigs.map((item) =>
      item.group === original ? { ...item, group: nextName } : { ...item },
    );
    activeGroupName.value = nextName;
    emit(
      "notify",
      t("remoteConfig.groupOriginalRenamedNameTakesEffect", {
        original,
        name: nextName,
      }),
      "ok",
    );
  }
  renameDialogOpen.value = false;
  renameFormError.value = "";
}

type PendingDelete =
  | { kind: "item"; index: number; label: string }
  | { kind: "group"; name: string; count: number; hasDefault: boolean };

const pendingDelete = ref<PendingDelete | null>(null);
const pendingDeleteMessage = computed(() => {
  const target = pendingDelete.value;
  if (!target) return "";
  if (target.kind === "group") {
    const extra =
      target.hasDefault && form.remoteConfigs.length > target.count
        ? t("remoteConfig.defaultRuleConfigGroupAfterDeletion")
        : "";
    return t("remoteConfig.deleteGroupNameItsCountRule", {
      name: target.name,
      count: target.count,
      extra,
    });
  }
  return t("remoteConfig.deleteRuleConfigLabelAfterSaving", {
    label: target.label,
  });
});

function groupHasProtected(name: string): boolean {
  return form.remoteConfigs.some(
    (item) => item.group === name && (Boolean(item.builtinId) || Boolean(item.dynamicRuleId)),
  );
}

function requestDeleteConfig(entry: RemoteConfigEntry) {
  if (entry.item.builtinId || entry.item.dynamicRuleId) {
    emit("notify", t("remoteConfig.ruleConfigManagedRuleManagementRemove"), "err");
    return;
  }
  pendingDelete.value = { kind: "item", index: entry.index, label: entry.item.label };
}

function requestDeleteGroup(name: string) {
  if (groupHasProtected(name)) {
    emit("notify", t("remoteConfig.groupContainsRuleConfigsManagedRule"), "err");
    return;
  }
  const group = allGroups.value.find((item) => item.name === name);
  if (!group) return;
  pendingDelete.value = {
    kind: "group",
    name,
    count: group.total,
    hasDefault: defaultItem.value?.group === name,
  };
}

function confirmDelete() {
  const target = pendingDelete.value;
  if (!target) return;
  pendingDelete.value = null;
  if (target.kind === "group") {
    form.remoteConfigs = form.remoteConfigs
      .filter(
        (item) =>
          item.group !== target.name || Boolean(item.builtinId) || Boolean(item.dynamicRuleId),
      )
      .map((item) => ({ ...item }));
    emit("notify", t("remoteConfig.groupDeleted", { name: target.name }), "ok");
  } else {
    form.remoteConfigs = form.remoteConfigs
      .filter((_, index) => index !== target.index)
      .map((item) => ({ ...item }));
    emit("notify", t("remoteConfig.configDeleted"), "ok");
  }
}

watch(
  [settingsDirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => {
  clearFocusSectionTimer();
  emit("dirtyChange", false, 0);
});

async function loadSettings() {
  loadingSettings.value = true;
  loadError.value = "";
  try {
    const raw = { ...DEFAULT_SETTINGS, ...(await api.getSettings()) };
    const unifiedBase = (raw.publicBaseUrl || raw.shortLinkPublicBaseUrl || "").trim();
    const settings = {
      ...raw,
      publicBaseUrl: unifiedBase,
      shortLinkPublicBaseUrl: unifiedBase,
    };
    commitSettings(settings);
    savedConvertEnabled.value = settings.publicConvertEnabled;
    applyBranding(settings);
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    loadError.value = message;
    if (loaded.value) {
      emit("notify", t("publicPage.failedLoadPublicServiceSettingsReason", { reason: message }), "err");
    }
  } finally {
    loadingSettings.value = false;
  }
}

function inRange(value: unknown, min: number, max: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
}

function collectSettingsErrors(): Record<string, string> {
  const f = form;
  const errors: Record<string, string> = {};
  if ([...f.brandName.trim()].length > 32) errors.brandName = t("publicPage.siteNameCannotExceed32Characters");
  if (f.brandIcon && f.brandIcon.length > 300000) errors.brandIcon = t("publicPage.iconTooLarge");
  const nameTemplate = f.defaultSubscriptionName.trim();
  if ([...nameTemplate].length > 200) {
    errors.defaultSubscriptionName = t("publicPage.defaultSubscriptionNameCannotExceed200");
  } else if (nameTemplate.includes("/") || nameTemplate.includes("\\")) {
    errors.defaultSubscriptionName = t("publicPage.defaultSubscriptionNameCannotContainPath");
  } else {
    const rest = nameTemplate
      .replaceAll("{brand}", "")
      .replaceAll("{date}", "")
      .replaceAll("{time}", "");
    if (rest.includes("{") || rest.includes("}")) {
      errors.defaultSubscriptionName = literalMessage("publicPage.invalidNamingTemplate");
    }
  }
  if (!inRange(f.shortLinkDefaultTtlDays, 1, 3650)) {
    errors.shortLinkDefaultTtlDays = t("publicPage.defaultTtlMustInteger13650");
  }
  if (!inRange(f.shortLinkCreatePerMinute, 1, 1000)) {
    errors.shortLinkCreatePerMinute = t("publicPage.creationRateMustInteger11000");
  }
  const publicBase = f.publicBaseUrl.trim();
  if (publicBase) {
    let valid = false;
    if (publicBase.length <= 512) {
      try {
        const url = new URL(publicBase);
        valid =
          (url.protocol === "http:" || url.protocol === "https:") &&
          Boolean(url.hostname) &&
          !url.username &&
          !url.password &&
          !url.search &&
          !url.hash &&
          (url.pathname === "/" || url.pathname === "");
      } catch {
        valid = false;
      }
    }
    if (!valid) {
      errors.publicBaseUrl =
        t("publicPage.enterAddressHttpDomainPortFormat");
    }
  }
  const palette = f.remoteConfigTagPalette ?? [];
  const normalizedPalette = palette.map((color) => normalizeHexColor(color));
  if (palette.length < 1 || palette.length > REMOTE_CONFIG_TAG_PALETTE_MAX) {
    errors.remoteConfigTagPalette = t("publicPage.tagPaletteMustKeep1Max", {
      max: REMOTE_CONFIG_TAG_PALETTE_MAX,
    });
  } else if (normalizedPalette.some((color) => !color)) {
    errors.remoteConfigTagPalette = t("publicPage.invalidPaletteColor");
  } else if (new Set(normalizedPalette).size !== normalizedPalette.length) {
    errors.remoteConfigTagPalette = t("publicPage.tagPaletteColorsMustUnique");
  }
  if (f.remoteConfigs.length > 300) {
    errors.remoteConfigs = t("remoteConfig.up300RuleConfigs");
  } else {
    for (let index = 0; index < f.remoteConfigs.length; index += 1) {
      const item = f.remoteConfigs[index];
      if (!item) continue;
      const itemError = remoteItemError(item);
      if (itemError) {
        errors.remoteConfigs = t("publicPage.ruleConfigItemIndexError", {
          index: index + 1,
          error: itemError,
        });
        break;
      }
    }
  }
  return errors;
}

function settingsPayload(): RuntimeSettings {
  const f = form;
  const d = DEFAULT_SETTINGS;
  const publicBase = f.publicBaseUrl.trim();
  return {
    ...f,
    brandName: f.brandName.trim(),
    brandIcon: f.brandIcon,
    defaultSubscriptionName: f.defaultSubscriptionName.trim() || "{date}-{time}",
    versionProvider: f.versionProvider.trim(),
    publicBaseUrl: publicBase,
    shortLinkDefaultTtlDays: inRange(f.shortLinkDefaultTtlDays, 1, 3650)
      ? f.shortLinkDefaultTtlDays
      : d.shortLinkDefaultTtlDays,
    shortLinkCreatePerMinute: inRange(f.shortLinkCreatePerMinute, 1, 1000)
      ? f.shortLinkCreatePerMinute
      : d.shortLinkCreatePerMinute,
    shortLinkPublicBaseUrl: publicBase,
    remoteConfigs: f.remoteConfigs.map((item) => ({
      group: item.group.trim(),
      label: item.label.trim(),
      url: item.url.trim(),
      tags: (item.tags ?? []).map((tag) => ({
        text: tag.text.trim(),
        color: normalizeHexColor(tag.color) ?? tag.color.trim(),
      })),
      isDefault: Boolean(item.isDefault),
      ...(item.builtinId ? { builtinId: item.builtinId } : {}),
      ...(item.dynamicRuleId ? { dynamicRuleId: item.dynamicRuleId } : {}),
    })),
    remoteConfigTagPalette: (f.remoteConfigTagPalette ?? d.remoteConfigTagPalette).map(
      (color) => normalizeHexColor(color) ?? color,
    ),
  };
}

async function save() {
  if (saving.value || !settingsDirty.value) return;
  const errors = collectSettingsErrors();
  clearFieldErrors();
  Object.assign(fieldErrors, errors);
  saveError.value = "";
  if (Object.keys(errors).length > 0) {
    await scrollToFirstError();
    return;
  }
  saving.value = true;
  try {
    const saved = await api.saveSettings(settingsPayload());
    commitSettings(saved);
    savedConvertEnabled.value = saved.publicConvertEnabled;
    applyBranding(saved);
    emit("notify", t("publicPage.settingsSaved"), "ok");
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    const field = /规则配置|remote config/i.test(message)
      ? "remoteConfigs"
      : /色板|palette/i.test(message)
        ? "remoteConfigTagPalette"
        : /公开访问地址|public base url/i.test(message)
        ? "publicBaseUrl"
        : /短链|short link/i.test(message)
          ? "shortLinkDefaultTtlDays"
          : /图标|icon/i.test(message)
            ? "brandIcon"
            : /站点名称|品牌名称|site name|brand name/i.test(message)
              ? "brandName"
              : null;
    if (field) {
      clearFieldErrors();
      fieldErrors[field] = message;
      await scrollToFirstError();
    } else {
      saveError.value = message;
      await nextTick();
      document.getElementById("public-page-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    saving.value = false;
  }
}

const importDialog = ref<InstanceType<typeof ConfigImportDialog>>();
const exportDialog = ref<InstanceType<typeof ConfigExportDialog>>();

function applyImportedConfigs(items: RemoteConfigItem[], firstGroup?: string) {
  form.remoteConfigs = items;
  if (firstGroup) activeGroupName.value = firstGroup;
}

function discardChanges() {
  if (saving.value || !settingsDirty.value) return;
  resetSettings();
  clearFieldErrors();
  saveError.value = "";
  configDialogOpen.value = false;
  paletteDialogOpen.value = false;
  paletteError.value = "";
  renameDialogOpen.value = false;
  pendingDelete.value = null;
  exportDialog.value?.close();
  importDialog.value?.close();
  emit("notify", t("admin.discardedUnsavedChanges"), "ok");
}

onMounted(() => {
  void loadSettings();
});
</script>

<template>
  <div class="st-page st-settings-page st-public-page">
    <DraftSaveBar
      :dirty="settingsDirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      :hint="t('admin.takesEffectImmediatelyAfterSavingPress')"
      :compact-hint="t('admin.takesEffectImmediatelyAfterSaving')"
      :save-label="t('admin.saveConfiguration')"
      @save="save"
      @reset="discardChanges"
    />

    <UiPageLoading v-if="loadingSettings && !loaded" :label="t('publicPage.loadingPublicServiceSettings')" />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">{{ t("publicPage.failedLoadPublicServiceSettingsError", { error: loadError }) }}</p>
      <UiButton @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("common.reload") }}
      </UiButton>
    </div>

    <template v-else>
      <form id="public-page-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="t('publicPage.failedSavePublicServiceSettingsError', { error: saveError })"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />

        <section id="public-brand" class="st-card st-settings-section st-public-section lg:col-span-2">
          <header class="st-settings-section-head st-public-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--teal"><Palette class="h-3.5 w-3.5" /></span>
              <div class="st-public-section-heading">
                <h3>{{ t("publicPage.siteBranding") }}</h3>
                <p>{{ t("publicPage.customizeSiteIconDisplayNameChanges") }}</p>
              </div>
            </div>
          </header>
          <div class="st-settings-section-body st-public-section-body">
            <div class="st-brand-editor">
              <div
                class="st-brand-editor-preview"
                :class="{ 'is-dragging': brandIconDragging }"
                @dragover.prevent="brandIconDragging = true"
                @dragleave.prevent="onBrandDragLeave"
                @drop.prevent="onBrandIconDrop"
              >
                <div class="st-brand-panel-head">
                  <p class="st-brand-panel-title">{{ t("publicPage.iconNamePreview") }}</p>
                  <span class="st-brand-panel-badge">
                    <span class="st-brand-panel-dot" aria-hidden="true"></span>
                    {{ t("publicPage.livePreview") }}
                  </span>
                </div>
                <div class="st-brand-profile">
                  <el-upload
                    class="st-brand-avatar-upload"
                    :auto-upload="false"
                    :show-file-list="false"
                    accept="image/png,image/jpeg,image/webp,image/svg+xml,image/x-icon,image/vnd.microsoft.icon,image/gif,image/avif,.png,.jpg,.jpeg,.webp,.svg,.ico,.gif,.avif"
                    :on-change="onBrandIconUploadChange"
                    :disabled="saving || brandIconProcessing"
                  >
                    <el-button
                      native-type="button"
                      class="st-brand-avatar"
                      :class="{ 'is-processing': brandIconProcessing }"
                      :disabled="saving || brandIconProcessing"
                      :aria-label="form.brandIcon ? t('publicPage.changeSiteIcon') : t('publicPage.uploadSiteIcon')"
                      :title="t('publicPage.clickDropImageReplaceIcon')"
                    >
                      <BrandMark size="2xl" :icon="form.brandIcon" />
                      <span class="st-brand-avatar-mask" aria-hidden="true">
                        <Camera class="h-4 w-4" />
                        <span>{{ brandIconProcessing ? t("admin.processingProgress") : t("publicPage.changeIcon") }}</span>
                      </span>
                    </el-button>
                  </el-upload>
                  <div class="min-w-0">
                    <p class="st-brand-editor-name">{{ brandPreviewName }}</p>
                    <p class="st-hint !mt-0">{{ t("publicPage.clickDropImageReplaceTakesEffect") }}</p>
                    <el-button
                      v-if="form.brandIcon"
                      link
                      type="primary"
                      class="st-brand-avatar-reset"
                      :disabled="saving || brandIconProcessing"
                      @click="resetBrandIcon"
                    >
                      <RotateCcw class="h-3 w-3" />
                      {{ t("publicPage.restoreDefaultIcon") }}
                    </el-button>
                  </div>
                </div>
                <div class="st-brand-dropzone" :class="{ 'is-active': brandIconDragging }">
                  <ImagePlus class="h-4 w-4" aria-hidden="true" />
                  <span>{{ t("publicPage.dropImageHereReplaceIcon") }}</span>
                </div>
                <p class="st-brand-spec">
                  {{ t("publicPage.supportsPngJpgWebPSvg") }}
                </p>
                <p v-if="fieldErrors.brandIcon" class="st-field-error" role="alert">{{ fieldErrors.brandIcon }}</p>
              </div>
              <div class="st-brand-editor-controls">
                <div class="st-brand-field">
                  <label class="st-label">{{ t("publicPage.siteName") }}</label>
                  <el-input
                    v-model="form.brandName"
                    :aria-label="t('publicPage.siteName')"
                    maxlength="32"
                    placeholder="Subgate"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.brandName) }"
                    :aria-invalid="Boolean(fieldErrors.brandName)"
                  />
                  <p v-if="fieldErrors.brandName" class="st-field-error" role="alert">{{ fieldErrors.brandName }}</p>
                  <p v-else class="st-hint">{{ t("publicPage.shownPublicPageAdminSidebarLogin") }}</p>
                </div>
                <div class="st-brand-field">
                  <label class="st-label">{{ t("publicPage.defaultSubscriptionName") }}</label>
                  <el-input
                    v-model="form.defaultSubscriptionName"
                    :aria-label="t('publicPage.defaultSubscriptionName')"
                    maxlength="200"
                    placeholder="{date}-{time}"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.defaultSubscriptionName) }"
                    :aria-invalid="Boolean(fieldErrors.defaultSubscriptionName)"
                  />
                  <p v-if="fieldErrors.defaultSubscriptionName" class="st-field-error" role="alert">
                    {{ fieldErrors.defaultSubscriptionName }}
                  </p>
                  <p v-else class="st-hint">
                    {{ literalMessage("publicPage.namingHint") }}
                  </p>
                </div>
                <div class="st-brand-scope">
                  <p class="st-brand-scope-title">{{ t("publicPage.applies") }}</p>
                  <ul class="st-brand-scope-list">
                    <li>{{ t("publicPage.publicPage") }}</li>
                    <li>{{ t("publicPage.adminSidebar") }}</li>
                    <li>{{ t("publicPage.loginPage") }}</li>
                    <li>{{ t("publicPage.browserTitle") }}</li>
                  </ul>
                </div>
              </div>
            </div>
          </div>
        </section>

        <section id="public-remote-configs" class="st-card st-settings-section st-public-section lg:col-span-2">
          <header class="st-settings-section-head st-public-section-head st-remote-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--teal"><Globe class="h-3.5 w-3.5" /></span>
              <div class="st-public-section-heading">
                <div class="st-public-section-title-row">
                  <h3>{{ t("common.ruleConfig") }}</h3>
                  <el-tag class="st-pill st-pill--compact">{{ t("publicPage.groupsGroupsItemsItems", { groups: allGroups.length, items: form.remoteConfigs.length }) }}</el-tag>
                  <span
                    v-if="remoteConfigIssues.totalItems > 0"
                    class="st-rc-issue-pill"
                    :class="{ 'is-error': remoteConfigIssues.invalidItems > 0 }"
                  >
                    <TriangleAlert class="h-3 w-3" aria-hidden="true" />
                    {{ t("publicPage.countNeedAttention", { count: remoteConfigIssues.totalItems }) }}
                  </span>
                </div>
                <p>{{ t("publicPage.manageRuleConfigsAvailablePublicPage") }}</p>
              </div>
            </div>
            <div class="st-remote-toolbar">
              <el-input
                v-model="remoteConfigSearch"
                class="st-remote-search"
                :placeholder="t('publicPage.searchGroupsNames')"
                :aria-label="t('publicPage.searchRuleConfigs')"
                clearable
                :prefix-icon="Search"
                @keydown.enter.prevent
              />
              <UiButton type="button" variant="quiet" size="sm" :title="t('publicPage.importRuleConfigurations')" :aria-label="t('publicPage.importRuleConfigurations')" @click="importDialog?.open()">
                <Upload class="h-3.5 w-3.5" />
                {{ t("admin.importConfiguration") }}
              </UiButton>
              <UiButton type="button" variant="quiet" size="sm" :title="t('publicPage.exportRuleConfigurations')" :aria-label="t('publicPage.exportRuleConfigurations')" @click="exportDialog?.open()">
                <Download class="h-3.5 w-3.5" />
                {{ t("admin.exportConfiguration") }}
              </UiButton>
              <UiButton type="button" variant="quiet" size="sm" :title="t('publicPage.addRuleManagement')" :aria-label="t('publicPage.addRuleManagement')" @click="openDynamicRulePicker">
                <Sparkles class="h-3.5 w-3.5" />
                {{ t("publicPage.addRuleManagement") }}
              </UiButton>
              <UiButton type="button" variant="primary" size="sm" @click="openGroupCreate">
                <FolderPlus class="h-3.5 w-3.5" />
                {{ t("remoteConfig.newGroup") }}
              </UiButton>
            </div>
          </header>
          <div class="st-settings-section-body st-public-section-body st-rc-body">
            <p v-if="fieldErrors.remoteConfigs" class="st-field-error" role="alert">
              {{ fieldErrors.remoteConfigs }}
            </p>
            <p v-if="fieldErrors.remoteConfigTagPalette" class="st-field-error" role="alert">
              {{ fieldErrors.remoteConfigTagPalette }}
            </p>
            <div v-if="defaultItem" class="st-rc-default-banner">
              <span class="st-rc-default-icon" aria-hidden="true"><Star class="h-3.5 w-3.5" /></span>
              <span class="st-rc-default-caption">{{ t("publicPage.defaultSelection") }}</span>
              <el-tag class="st-pill st-pill--compact" :title="defaultItem.group">{{ defaultItem.group }}</el-tag>
              <span class="st-rc-default-label" :title="defaultItem.label">{{ defaultItem.label }}</span>
            </div>

            <div
              v-if="remoteConfigIssues.totalItems > 0"
              class="st-rc-issue-banner"
              :class="{ 'is-error': remoteConfigIssues.invalidItems > 0 }"
              :role="remoteConfigIssues.invalidItems > 0 ? 'alert' : 'status'"
            >
              <span class="st-rc-issue-banner-icon" aria-hidden="true">
                <TriangleAlert class="h-4 w-4" />
              </span>
              <div class="st-rc-issue-banner-copy">
                <p class="st-rc-issue-banner-title">
                  {{ t("publicPage.countRuleConfigItemNeedAttention", { count: remoteConfigIssues.totalItems }) }}
                </p>
                <p class="st-rc-issue-banner-desc">{{ remoteConfigIssueSummary }}</p>
              </div>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                class="st-rc-issue-banner-action"
                @click="focusFirstIssueGroup"
              >
                {{ t("publicPage.viewIssueGroup") }}
              </UiButton>
            </div>

            <div v-if="allGroups.length" class="st-rc-layout">
              <UiScrollArea ref="rcGroupsRef" as="nav" class="st-rc-groups" axis="y" :aria-label="t('admin.ruleConfigGroup')">
                <template v-if="displayedRcGroups.length">
                  <div
                    v-for="{ group, visIdx } in displayedRcGroups"
                    :key="group.name"
                    :ref="(el) => setRcGroupRef(group.name, el)"
                    role="button"
                    tabindex="0"
                    class="st-rc-group-btn"
                    :class="{
                      'is-active': activeGroup?.name === group.name,
                      'is-drag-ghost': rcGroupDrag.dragFrom.value === visIdx,
                    }"
                    :aria-current="activeGroup?.name === group.name ? 'true' : undefined"
                    :title="group.name"
                    @click="activeGroupName = group.name"
                    @keydown.enter.prevent="activeGroupName = group.name"
                    @keydown.space.prevent="activeGroupName = group.name"
                  >
                    <span
                      v-if="canDragRcGroups"
                      class="st-rc-drag-handle st-rc-drag-handle--group"
                      :title="t('admin.dragReorder')"
                      :aria-label="t('admin.dragReorder')"
                      @click.stop
                      @pointerdown="onRcGroupHandlePointerDown(visIdx, $event)"
                    >
                      <GripVertical class="h-3.5 w-3.5" />
                    </span>
                    <span class="st-rc-group-btn__name">{{ group.name }}</span>
                    <span class="st-rc-group-btn__meta">
                      <span
                        v-if="groupIssueCount(group.name) > 0"
                        class="st-rc-group-issue"
                        :class="{ 'is-error': groupIssueSeverity(group.name) === 'error' }"
                        :title="t('publicPage.issuesCount', { count: groupIssueCount(group.name) })"
                        :aria-label="t('publicPage.issuesCount', { count: groupIssueCount(group.name) })"
                      >
                        <TriangleAlert class="h-3 w-3" aria-hidden="true" />
                        <span>{{ groupIssueCount(group.name) }}</span>
                      </span>
                      <Star
                        v-if="isDefaultGroup(group.name)"
                        class="st-rc-default-star"
                        :aria-label="t('publicPage.includesDefaultItem')"
                      />
                      <span class="st-rc-count">
                        {{ group.matched < group.total ? `${group.matched}/${group.total}` : group.total }}
                      </span>
                    </span>
                  </div>
                </template>
                <p v-else class="st-rc-groups-empty">{{ t("publicPage.noMatchingGroups") }}</p>
              </UiScrollArea>

              <section v-if="activeGroup" class="st-rc-panel" :aria-label="t('publicPage.groupName', { name: activeGroup.name })">
                <header class="st-rc-panel-head">
                  <div class="st-rc-panel-title">
                    <div class="st-rc-panel-title-row">
                      <h4>{{ activeGroup.name }}</h4>
                      <span
                        v-if="groupIssueCount(activeGroup.name) > 0"
                        class="st-rc-panel-issue"
                        :class="{ 'is-error': groupIssueSeverity(activeGroup.name) === 'error' }"
                      >
                        <TriangleAlert class="h-3 w-3" aria-hidden="true" />
                        {{ t("publicPage.countNeedAttention", { count: groupIssueCount(activeGroup.name) }) }}
                      </span>
                    </div>
                    <p>
                      {{
                        activeGroup.matched < activeGroup.total
                          ? t("publicPage.matchedMatchedTotalItems", {
                              matched: activeGroup.matched,
                              total: activeGroup.total,
                            })
                          : t("publicPage.countRuleConfig", { count: activeGroup.total })
                      }}
                    </p>
                  </div>
                  <div class="st-rc-panel-actions">
                    <UiButton
                      type="button"
                      variant="quiet"
                      size="sm"
                      class="st-rc-compact-btn"
                      :title="t('publicPage.renameGroup')"
                      :aria-label="t('publicPage.renameGroup')"
                      @click="openRenameGroup(activeGroup.name)"
                    >
                      <Pencil class="h-3.5 w-3.5" />
                      <span class="st-rc-btn-text">{{ t("publicPage.rename") }}</span>
                    </UiButton>
                    <UiButton
                      type="button"
                      variant="danger-quiet"
                      size="sm"
                      class="st-rc-compact-btn"
                      :disabled="groupHasProtected(activeGroup.name)"
                      :title="groupHasProtected(activeGroup.name) ? t('remoteConfig.groupContainsRuleConfigsManagedRule') : t('admin.deleteGroup')"
                      :aria-label="t('admin.deleteGroup')"
                      @click="requestDeleteGroup(activeGroup.name)"
                    >
                      <Trash2 class="h-3.5 w-3.5" />
                      <span class="st-rc-btn-text">{{ t("admin.deleteGroup") }}</span>
                    </UiButton>
                    <UiButton type="button" variant="primary" size="sm" @click="openConfigCreate">
                      <Plus class="h-3.5 w-3.5" />
                      {{ t("remoteConfig.addRuleConfig") }}
                    </UiButton>
                  </div>
                </header>

                <UiScrollArea v-if="activeGroup.entries.length" ref="rcItemsRef" :key="activeGroup.name" as="ul" class="st-rc-items" axis="y">
                  <li
                    v-for="{ entry, visIdx } in displayedRcItems"
                    :key="entry.index"
                    :ref="(el) => setRcItemRef(entry.index, el)"
                    class="st-rc-item"
                    :class="{
                      'has-issue': entryIssues(entry).length > 0,
                      'has-warning': entryIssueSeverity(entry) === 'warning',
                      'has-error': entryIssueSeverity(entry) === 'error',
                      'is-drag-ghost': rcItemDrag.dragFrom.value === visIdx,
                    }"
                    :data-issue-index="entry.index"
                  >
                    <div class="st-rc-item-head">
                      <span
                        v-if="canDragRcItems"
                        class="st-rc-drag-handle"
                        :title="t('admin.dragReorder')"
                        :aria-label="t('admin.dragReorder')"
                        @click.stop
                        @pointerdown="onRcItemHandlePointerDown(visIdx, $event)"
                      >
                        <GripVertical class="h-4 w-4" />
                      </span>
                      <div class="st-rc-item-main">
                      <div class="st-rc-item-title">
                        <span class="st-rc-item-name" :title="entry.item.label">{{ entry.item.label }}</span>
                        <el-tag
                          v-if="entry.item.builtinId || entry.item.dynamicRuleId"
                          class="st-pill st-pill--compact st-rc-default-tag"
                        >
                          {{ t("common.rule") }}
                        </el-tag>
                        <el-tag
                          v-if="entry.index === defaultIndex"
                          class="st-pill st-pill--compact st-rc-default-tag"
                        >
                          {{ t("publicPage.default") }}
                        </el-tag>
                        <span
                          v-for="(tag, tagIndex) in entry.item.tags ?? []"
                          :key="`${entry.index}-${tagIndex}`"
                          class="st-rc-tag"
                          :style="tagStyle(tag.color)"
                        >
                          {{ tag.text }}
                        </span>
                      </div>
                      <p
                        v-if="internalRuleId(entry.item.url)"
                        class="st-rc-item-url"
                        :title="t('publicPage.internalRuleReferenceNoAddressExposed')"
                      >
                        {{ t("common.internalRuleReferenceId", { id: internalRuleId(entry.item.url) }) }}
                      </p>
                      <p v-else class="st-rc-item-url mono" :title="entry.item.url">{{ entry.item.url }}</p>
                      <ul v-if="entryIssues(entry).length > 0" class="st-rc-item-issues">
                        <li
                          v-for="issue in entryIssues(entry)"
                          :key="issue.key"
                          class="st-rc-item-issue"
                          :class="issue.severity === 'error' ? 'is-error' : 'is-warning'"
                        >
                          <TriangleAlert class="h-3 w-3 shrink-0" aria-hidden="true" />
                          <span class="st-rc-item-issue-badge">{{ issue.badge }}</span>
                          <span class="st-rc-item-issue-text">{{ issue.message }}</span>
                        </li>
                      </ul>
                      </div>
                    </div>
                    <div class="st-rc-item-actions">
                      <UiButton
                        v-if="entry.index !== defaultIndex"
                        type="button"
                        variant="quiet"
                        size="sm"
                        :title="t('publicPage.setDefault')"
                        :aria-label="t('publicPage.setDefault')"
                        :disabled="Boolean(searchQuery)"
                        @click="setDefaultConfig(entry)"
                      >
                        <Star class="h-3.5 w-3.5" />
                        <span class="st-rc-btn-text">{{ t("publicPage.setDefault") }}</span>
                      </UiButton>
                      <UiButton
                        v-if="entry.item.dynamicRuleId || entry.item.url.trim()"
                        type="button"
                        variant="quiet"
                        size="sm"
                        :loading="inspectingConfigKey === inspectConfigKey(entry)"
                        :disabled="Boolean(inspectingConfigKey) && inspectingConfigKey !== inspectConfigKey(entry)"
                        :title="t('publicPage.inspectRule')"
                        :aria-label="t('publicPage.inspectRule')"
                        @click="inspectRemoteConfig(entry)"
                      >
                        <ScanSearch class="h-3.5 w-3.5" />
                        <span class="st-rc-btn-text">{{ t("admin.inspect") }}</span>
                      </UiButton>
                      <UiButton
                        type="button"
                        variant="quiet"
                        size="sm"
                        :title="t('remoteConfig.editRuleConfig')"
                        :aria-label="t('remoteConfig.editRuleConfig')"
                        @click="openConfigEdit(entry)"
                      >
                        <Pencil class="h-3.5 w-3.5" />
                        <span class="st-rc-btn-text">{{ t("admin.edit") }}</span>
                      </UiButton>
                      <UiButton
                        v-if="!entry.item.builtinId && !entry.item.dynamicRuleId"
                        type="button"
                        variant="danger-quiet"
                        size="sm"
                        :title="t('publicPage.deleteRuleConfig')"
                        :aria-label="t('publicPage.deleteRuleConfig')"
                        @click="requestDeleteConfig(entry)"
                      >
                        <Trash2 class="h-3.5 w-3.5" />
                        <span class="st-rc-btn-text">{{ t("admin.delete") }}</span>
                      </UiButton>
                    </div>
                  </li>
                </UiScrollArea>
                <div v-else class="st-rc-panel-empty">
                  <p>{{ searchQuery ? t("publicPage.noMatchingRuleConfigsGroup") : t("publicPage.noRuleConfigsGroup") }}</p>
                  <UiButton v-if="!searchQuery" type="button" variant="quiet" size="sm" @click="openConfigCreate">
                    <Plus class="h-3.5 w-3.5" />
                    {{ t("remoteConfig.addRuleConfig") }}
                  </UiButton>
                </div>
              </section>

              <div v-else class="st-rc-empty">
                <span class="st-rc-empty-icon" aria-hidden="true"><Search class="h-5 w-5" /></span>
                <p class="st-rc-empty-title">{{ t("common.noMatchingRuleConfigs") }}</p>
                <p class="st-rc-empty-desc">{{ t("publicPage.tryAnotherKeywordClearSearchSee") }}</p>
                <UiButton type="button" variant="quiet" size="sm" @click="remoteConfigSearch = ''">
                  {{ t("publicPage.clearSearch") }}
                </UiButton>
              </div>
            </div>

            <div v-else class="st-rc-empty st-rc-empty--global">
              <span class="st-rc-empty-icon" aria-hidden="true"><Globe class="h-5 w-5" /></span>
              <p class="st-rc-empty-title">{{ t("publicPage.noRuleConfigGroups") }}</p>
              <p class="st-rc-empty-desc">
                {{ t("publicPage.afterCreatingGroupAddingRuleConfigs") }}
              </p>
              <UiButton type="button" variant="primary" size="sm" @click="openGroupCreate">
                <FolderPlus class="h-3.5 w-3.5" />
                {{ t("remoteConfig.newGroup") }}
              </UiButton>
            </div>
          </div>
        </section>

        <section id="public-services" class="st-card st-settings-section st-public-section lg:col-span-2">
          <header class="st-settings-section-head st-public-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue">
                <Power class="h-3.5 w-3.5" />
              </span>
              <div class="st-public-section-heading">
                <div class="st-public-section-title-row">
                  <h3>{{ t("publicPage.publicServices") }}</h3>
                  <el-tag
                    class="st-pill st-pill--compact st-more-settings-status"
                    :class="publicServiceStatusClass"
                  >
                    {{
                      t("publicPage.publicServicesEnabledTotalEnabled", {
                        enabled: publicServiceEnabledCount,
                        total: PUBLIC_SERVICE_SWITCHES.length,
                      })
                    }}
                  </el-tag>
                </div>
                <p>{{ t("publicPage.publicServiceHint") }}</p>
              </div>
            </div>
          </header>
          <div class="st-public-section-body st-services-body">
            <div
              id="public-base-url-field"
              class="st-public-base-field"
              :class="{ 'is-spotlight': baseUrlSpotlight }"
            >
              <div class="st-public-base-copy">
                <label class="st-label !mb-0" for="public-base-url-input">{{ t("admin.publicBaseUrl") }}</label>
                <p v-if="fieldErrors.publicBaseUrl" class="st-field-error !mt-1" role="alert">
                  {{ fieldErrors.publicBaseUrl }}
                </p>
                <p v-else class="st-hint !mt-1">
                  {{ t("publicPage.usedOnlyDisplayCopyExternalUrls") }}
                </p>
              </div>
              <div class="st-public-base-input">
                <el-input
                  id="public-base-url-input"
                  v-model="form.publicBaseUrl"
                  :aria-label="t('admin.publicBaseUrl')"
                  class="mono"
                  placeholder="https://sub.example.com"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.publicBaseUrl) }"
                  :aria-invalid="Boolean(fieldErrors.publicBaseUrl)"
                />
              </div>
            </div>

            <div class="st-more-switches">
              <article class="st-service-card st-service-card--page" :class="{ 'is-off': !form.publicPageEnabled }">
                <div class="st-service-card-top">
                  <span class="st-service-card-icon" aria-hidden="true">
                    <Globe class="h-4 w-4" />
                  </span>
                  <div class="st-service-card-head">
                    <div class="st-service-card-title-row">
                      <h5 class="st-service-card-title">{{ t("publicPage.publicPage") }}</h5>
                      <span class="st-pill st-pill--compact" :class="pageStatus.cls">{{ pageStatus.label }}</span>
                    </div>
                  </div>
                  <UiStateSwitch
                    v-model="form.publicPageEnabled"
                    class="st-service-card-switch"
                    :label="t('publicPage.enablePublicPage')"
                    :on-text="t('admin.switchedOn')"
                    :off-text="t('admin.off')"
                  />
                </div>
                <p class="st-service-card-desc">
                  {{ t("publicPage.controlsPublicPageUiAssetsPublic") }}
                </p>
                <p v-if="form.publicPageEnabled && !form.publicConvertEnabled" class="st-service-card-note" role="status">
                  {{ t("publicPage.pageWithoutConvertHint") }}
                </p>
                <div class="st-service-card-foot">
                  <div class="st-service-chips" aria-hidden="true">
                    <code class="st-service-chip">/</code>
                    <code class="st-service-chip">/ui/*</code>
                    <code class="st-service-chip">/api/public/config</code>
                    <code class="st-service-chip">/api/public/rules/inspect</code>
                  </div>
                </div>
              </article>

              <article class="st-service-card st-service-card--convert" :class="{ 'is-off': !form.publicConvertEnabled }">
                <div class="st-service-card-top">
                  <span class="st-service-card-icon" aria-hidden="true">
                    <ArrowLeftRight class="h-4 w-4" />
                  </span>
                  <div class="st-service-card-head">
                    <div class="st-service-card-title-row">
                      <h5 class="st-service-card-title">{{ t("publicPage.subscriptionConversionApis") }}</h5>
                      <span class="st-pill st-pill--compact" :class="convertStatus.cls">{{ convertStatus.label }}</span>
                    </div>
                  </div>
                  <UiStateSwitch
                    v-model="form.publicConvertEnabled"
                    class="st-service-card-switch"
                    :label="t('publicPage.enableSubscriptionConversionApis')"
                    :on-text="t('admin.switchedOn')"
                    :off-text="t('admin.off')"
                  />
                </div>
                <p class="st-service-card-desc">
                  {{ t("publicPage.controlsPublicConversionEndpointsSuchSub") }}
                </p>
                <div class="st-service-card-foot">
                  <div class="st-service-chips" aria-hidden="true">
                    <code class="st-service-chip">/sub</code>
                    <code class="st-service-chip">/convert</code>
                    <code class="st-service-chip">/api/exchange/v2/*</code>
                    <code class="st-service-chip">/api/public/preflight</code>
                    <code class="st-service-chip">/api/public/preview</code>
                  </div>
                </div>
              </article>

              <article
                class="st-service-card st-service-card--short"
                :class="{ 'is-off': !form.shortLinkEnabled, 'has-warning': form.shortLinkEnabled && !form.publicConvertEnabled }"
              >
                <div class="st-service-card-top">
                  <span class="st-service-card-icon" aria-hidden="true">
                    <Link2 class="h-4 w-4" />
                  </span>
                  <div class="st-service-card-head">
                    <div class="st-service-card-title-row">
                      <h5 class="st-service-card-title">{{ t("publicPage.shortLinkService") }}</h5>
                      <span class="st-pill st-pill--compact" :class="shortLinkStatus.cls">{{ shortLinkStatus.label }}</span>
                    </div>
                  </div>
                  <UiStateSwitch
                    v-model="form.shortLinkEnabled"
                    class="st-service-card-switch"
                    :label="t('publicPage.enableShortLinkService')"
                    :on-text="t('admin.switchedOn')"
                    :off-text="t('admin.off')"
                  />
                </div>
                <p class="st-service-card-desc">
                  {{ t("publicPage.controlsDShortLinkAccessPublic") }}
                </p>
                <p v-if="form.shortLinkEnabled && !form.publicConvertEnabled" class="st-service-card-warn" role="status">
                  {{ t("publicPage.conversionApiDisabledDShortLinks") }}
                </p>
                <p
                  v-else-if="form.shortLinkEnabled && form.publicConvertEnabled && !form.publicPageEnabled"
                  class="st-service-card-note"
                  role="status"
                >
                  {{ t("admin.publicPageDisabledPublicCreationApi") }}
                </p>
                <div class="st-service-card-foot">
                  <div class="st-service-chips" aria-hidden="true">
                    <code class="st-service-chip">/d/*</code>
                    <code class="st-service-chip">/api/public/short-links</code>
                  </div>
                </div>
              </article>

              <article class="st-service-card st-service-card--agg" :class="{ 'is-off': !form.publicAggregationEnabled }">
                <div class="st-service-card-top">
                  <span class="st-service-card-icon" aria-hidden="true">
                    <Layers class="h-4 w-4" />
                  </span>
                  <div class="st-service-card-head">
                    <div class="st-service-card-title-row">
                      <h5 class="st-service-card-title">{{ t("publicPage.aggregationSubscriptions") }}</h5>
                      <span class="st-pill st-pill--compact" :class="aggStatus.cls">{{ aggStatus.label }}</span>
                    </div>
                  </div>
                  <UiStateSwitch
                    v-model="form.publicAggregationEnabled"
                    class="st-service-card-switch"
                    :label="t('publicPage.enableAggregationSubscriptions')"
                    :on-text="t('admin.switchedOn')"
                    :off-text="t('admin.off')"
                  />
                </div>
                <p class="st-service-card-desc">
                  {{ t("publicPage.aggregationHint") }}
                </p>
                <p v-if="form.publicAggregationEnabled && !form.publicConvertEnabled" class="st-service-card-note" role="status">
                  {{ t("publicPage.aggLocalOnlyHint") }}
                </p>
                <div class="st-service-card-foot">
                  <div class="st-service-chips" aria-hidden="true">
                    <code class="st-service-chip">/agg/*</code>
                  </div>
                </div>
              </article>
            </div>

            <div class="st-service-matrix">
              <div class="st-service-matrix-row">
                <span class="st-service-matrix-label">{{ t("publicPage.linkedCapabilities") }}</span>
                <div class="st-service-matrix-list">
                  <span
                    v-for="cap in linkedCapabilities"
                    :key="cap.key"
                    class="st-cap-pill"
                    :class="cap.active ? 'is-on' : 'is-off'"
                  >
                    <span class="st-cap-dot" aria-hidden="true"></span>
                    {{ cap.label }}
                  </span>
                </div>
              </div>
              <div class="st-service-matrix-row st-service-matrix-row--boundary">
                <span class="st-service-matrix-label">
                  <ShieldCheck class="h-3.5 w-3.5" aria-hidden="true" />
                  {{ t("publicPage.alwaysIndependent") }}
                </span>
                <div class="st-service-matrix-list">
                  <code class="st-boundary-chip">/healthz</code>
                  <code class="st-boundary-chip">/version</code>
                  <code class="st-boundary-chip">/__sg/f/*</code>
                  <span class="st-boundary-note">{{ t("publicPage.healthChecksVersionNodeMaskingCallbacks") }}</span>
                </div>
              </div>
            </div>
          </div>
        </section>

        <section
          id="public-more-settings"
          class="st-card st-settings-section st-public-section st-more-settings lg:col-span-2"
        >
          <header class="st-settings-section-head st-public-section-head st-more-settings-head">
            <div class="st-settings-head-main st-more-settings-title">
              <span class="st-head-icon st-head-icon--cyan">
                <SlidersHorizontal class="h-3.5 w-3.5" />
              </span>
              <div class="st-public-section-heading">
                <div class="st-public-section-title-row">
                  <h3>{{ t("publicPage.moreSettings") }}</h3>
                  <el-tag class="st-pill st-pill--compact st-more-settings-status">
                    {{ moreSettingsSummary }}
                  </el-tag>
                </div>
                <p>{{ t("publicPage.moreSettingsDesc") }}</p>
              </div>
            </div>
            <UiButton
              type="button"
              variant="quiet"
              size="sm"
              class="st-more-settings-toggle"
              :aria-expanded="moreSettingsOpen"
              aria-controls="public-more-settings-body"
              @click="moreSettingsOpen = !moreSettingsOpen"
            >
              {{ moreSettingsOpen ? t("admin.collapseSettings") : t("admin.expandSettings") }}
              <ChevronDown
                class="h-3.5 w-3.5 transition-transform duration-300 ease-out"
                :class="{ 'rotate-180': moreSettingsOpen }"
                aria-hidden="true"
              />
            </UiButton>
          </header>
          <div
            id="public-more-settings-body"
            class="st-reveal"
            :class="{ 'is-open': moreSettingsOpen }"
            :inert="!moreSettingsOpen"
            :aria-hidden="!moreSettingsOpen"
          >
            <div class="st-reveal__inner">
              <div class="st-reveal__content st-more-settings-body">
                <section id="public-shortlink" class="st-more-block">
                  <header class="st-more-block-head">
                    <span class="st-head-icon st-head-icon--blue">
                      <Link2 class="h-3.5 w-3.5" />
                    </span>
                    <div class="min-w-0">
                      <h4>{{ t("admin.shortLinks") }}</h4>
                      <p class="st-more-block-desc">
                        {{ t("publicPage.shortLinkSwitchHint") }}
                      </p>
                    </div>
                  </header>
                  <div class="st-more-block-body">
                    <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                      <div>
                        <label class="st-label st-label--required">{{ t("publicPage.defaultTtlDays") }}</label>
                        <el-input-number
                          v-model="form.shortLinkDefaultTtlDays"
                          :aria-label="t('publicPage.defaultShortLinkTtlDays')"
                          :min="1"
                          :max="3650"
                          class="st-el-number mono"
                          :class="{ 'st-field-invalid': Boolean(fieldErrors.shortLinkDefaultTtlDays) }"
                          :aria-invalid="Boolean(fieldErrors.shortLinkDefaultTtlDays)"
                        />
                        <p v-if="fieldErrors.shortLinkDefaultTtlDays" class="st-field-error" role="alert">
                          {{ fieldErrors.shortLinkDefaultTtlDays }}
                        </p>
                        <p v-else class="st-hint">
                          {{ t("publicPage.default90DaysAbout3Months") }}
                        </p>
                      </div>
                      <div>
                        <label class="st-label st-label--required">{{ t("publicPage.publicCreationRateLimitPerMinute") }}</label>
                        <el-input-number
                          v-model="form.shortLinkCreatePerMinute"
                          :aria-label="t('publicPage.publicShortLinkCreationLimitPer')"
                          :min="1"
                          :max="1000"
                          class="st-el-number mono"
                          :class="{ 'st-field-invalid': Boolean(fieldErrors.shortLinkCreatePerMinute) }"
                          :aria-invalid="Boolean(fieldErrors.shortLinkCreatePerMinute)"
                        />
                        <p v-if="fieldErrors.shortLinkCreatePerMinute" class="st-field-error" role="alert">
                          {{ fieldErrors.shortLinkCreatePerMinute }}
                        </p>
                        <p v-else class="st-hint">
                          {{ t("publicPage.maximumShortLinksEachIpCreate") }}
                        </p>
                      </div>
                    </div>
                    <div class="st-inline-switch-row">
                      <div class="min-w-0">
                        <h5 class="st-settings-block-title">{{ t("publicPage.renewAccess") }}</h5>
                        <p class="st-settings-block-desc">
                          {{ t("publicPage.eachValidVisitExtendsExpiryNow") }}
                        </p>
                      </div>
                      <UiStateSwitch
                        v-model="form.shortLinkSlidingRenewal"
                        :label="t('publicPage.renewAccess')"
                        :on-text="t('admin.switchedOn')"
                        :off-text="t('admin.off')"
                      />
                    </div>
                    <p class="st-hint">
                      {{ t("publicPage.visitingDCodeUsesSiteSub") }}
                    </p>
                  </div>
                </section>

                <section id="public-version" class="st-more-block">
                  <header class="st-more-block-head">
                    <span class="st-head-icon st-head-icon--cyan">
                      <Tag class="h-3.5 w-3.5" />
                    </span>
                    <div class="min-w-0">
                      <h4>{{ t("publicPage.footerVersion") }}</h4>
                    </div>
                  </header>
                  <div class="st-more-block-body">
                    <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                      <div>
                        <label class="st-label">{{ t("publicPage.providerName") }}</label>
                        <el-input
                          v-model="form.versionProvider"
                          :aria-label="t('publicPage.providerName')"
                          maxlength="64"
                          :placeholder="t('publicPage.brandPlaceholder')"
                          class="mono"
                        />
                        <p class="st-hint">{{ t("publicPage.leaveEmptyHideProviderSavingUpdates") }}</p>
                      </div>
                      <div class="rounded-field border border-line bg-soft px-3.5 py-3">
                        <p class="text-[11px] tracking-[0.06em] text-ink-3">{{ t("publicPage.currentVersionResponse") }}</p>
                        <code class="mono mt-1 block break-all text-[12px] text-ink">{{ versionPreview }}</code>
                      </div>
                    </div>
                  </div>
                </section>
              </div>
            </div>
          </div>
        </section>
      </form>

      <ExchangePanel
        :conversion-enabled="savedConvertEnabled"
        :draft-conversion-enabled="form.publicConvertEnabled"
        @notify="(msg, tone) => emit('notify', msg, tone)"
        @open-backends="emit('openBackends')"
      />
    </template>

    <UiDialog
      :open="configDialogOpen"
      size="md"
      :title="configDialogTitle"
      :description="configDialogDescription"
      @update:open="(value) => !value && (configDialogOpen = false)"
    >
      <form id="remote-config-editor" class="st-rc-editor space-y-3" @submit.prevent="submitConfigEditor">
        <div>
          <label class="st-label st-label--required" for="remote-config-group">
            {{ configDialogMode === "group" ? t("admin.groupName") : t("remoteConfig.group") }}
          </label>
          <el-input
            v-if="configDialogMode === 'group'"
            id="remote-config-group"
            v-model="configForm.group"
            maxlength="40"
            :placeholder="t('remoteConfig.groupPlaceholder')"
            autocomplete="off"
          />
          <el-select
            v-else
            id="remote-config-group"
            v-model="configForm.group"
            class="st-el-select w-full"
            filterable
            allow-create
            default-first-option
            :show-arrow="false"
            :offset="POPUP_OFFSET"
            :aria-label="t('remoteConfig.group')"
            :placeholder="t('remoteConfig.selectEnterNewGroupName')"
          >
            <el-option v-for="name in groupNameOptions" :key="name" :label="name" :value="name" />
          </el-select>
        </div>
        <div>
          <label class="st-label st-label--required" for="remote-config-label">{{ t("remoteConfig.name") }}</label>
          <el-input
            id="remote-config-label"
            v-model="configForm.label"
            maxlength="200"
            :placeholder="t('remoteConfig.labelPlaceholder')"
            autocomplete="off"
          />
        </div>
        <div>
          <label class="st-label st-label--required" for="remote-config-url">{{ t("admin.ruleUrl") }}</label>
          <div
            v-if="configForm.builtinId || configForm.dynamicRuleId"
            class="flex items-center rounded-field border border-line bg-soft px-3 py-2 text-xs text-ink-2"
            :title="t('publicPage.internalRuleReferenceNoAddressExposed')"
          >
            {{
              t("common.internalRuleReferenceId", {
                id: internalRuleId(configForm.url) || configForm.dynamicRuleId || configForm.builtinId,
              })
            }}
          </div>
          <ElAutocomplete
            v-else
            id="remote-config-url"
            v-model="configForm.url"
            class="w-full"
            popper-class="st-rc-url-popper"
            :fetch-suggestions="queryProjectRuleSuggestions"
            :trigger-on-focus="true"
            :show-arrow="false"
            :offset="POPUP_OFFSET"
            maxlength="1024"
            :placeholder="t('remoteConfig.chooseProjectPresetEnterRuleUrl')"
            autocomplete="off"
            spellcheck="false"
            clearable
            @select="onSelectProjectRulePreset"
          >
            <template #default="{ item }">
              <div class="st-rc-url-opt">
                <div class="st-rc-url-opt-head">
                  <span
                    v-if="item.sourceKind === 'repo'"
                    class="st-rc-url-opt-badge is-stable"
                  >
                    {{ t("remoteConfig.repo") }}
                  </span>
                  <span
                    class="st-rc-url-opt-badge"
                    :class="
                      item.sourceKind === 'user'
                        ? 'is-user'
                        : item.channel === 'test'
                          ? 'is-test'
                          : 'is-stable'
                    "
                  >
                    {{ item.channelLabel }}
                  </span>
                  <span class="st-rc-url-opt-label">{{ item.label }}</span>
                  <span v-if="item.sourceKind === 'repo' && isProjectRuleUsed(item.url)" class="st-rc-url-opt-badge is-used">
                    {{ t("remoteConfig.use") }}
                  </span>
                </div>
                <span class="st-rc-url-opt-path mono">{{ item.url }}</span>
              </div>
            </template>
          </ElAutocomplete>
          <p v-if="configForm.builtinId || configForm.dynamicRuleId" class="st-hint mt-1">
            {{ t("remoteConfig.managedUrlHint") }}
          </p>
          <p v-else-if="projectRuleDisabled" class="st-hint mt-1">
            {{ t("remoteConfig.projectRulesDisabled") }}
          </p>
          <p v-else-if="projectRuleError" class="st-hint mt-1">
            {{ t("remoteConfig.failedLoadRepositoryPresetUrlsEnter") }}
          </p>
          <p v-else-if="projectRuleOptions.length > 0" class="st-hint mt-1">
            {{ t("remoteConfig.repositoryPresetsAppearTopAlsoPick") }}
          </p>
        </div>
        <div class="st-rc-tag-editor">
          <div class="st-rc-tag-editor-head">
            <span class="st-label">{{ t("remoteConfig.tagsOptional") }}</span>
            <span class="st-hint">
              {{ t("remoteConfig.tagPlaceholder", { count: REMOTE_CONFIG_MAX_TAGS }) }}
            </span>
          </div>
          <div v-if="configForm.tags.length" class="st-rc-tag-rows">
            <div v-for="(tag, index) in configForm.tags" :key="index" class="st-rc-tag-row">
              <TagColorPicker
                :model-value="tag.color"
                :palette="presetTagColors"
                :preview-text="tag.text"
                :label="t('remoteConfig.tagIndexColor', { index: index + 1 })"
                @update:model-value="(color) => (tag.color = color)"
                @edit-palette="openPaletteDialog"
              />
              <el-input
                v-model="tag.text"
                :maxlength="REMOTE_CONFIG_TAG_TEXT_MAX"
                :placeholder="t('remoteConfig.tagTextEGRecommended')"
                :aria-label="t('remoteConfig.tagIndexText', { index: index + 1 })"
                clearable
              />
              <button
                type="button"
                class="st-rc-tag-remove"
                :aria-label="t('remoteConfig.removeTagIndex', { index: index + 1 })"
                :title="t('remoteConfig.removeTag')"
                @click="removeConfigTag(index)"
              >
                <Trash2 class="h-3.5 w-3.5" />
                <span>{{ t("admin.remove") }}</span>
              </button>
            </div>
          </div>
          <UiButton
            type="button"
            variant="quiet"
            class="st-rc-tag-add"
            :disabled="configForm.tags.length >= REMOTE_CONFIG_MAX_TAGS"
            @click="addConfigTag"
          >
            <Plus class="h-3.5 w-3.5" />
            {{ t("remoteConfig.addTag") }}
          </UiButton>
        </div>
        <p v-if="configFormError" class="st-field-error" role="alert">{{ configFormError }}</p>
      </form>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="configDialogOpen = false">{{ t("common.cancel") }}</UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="submitConfigEditor">
          {{
            configDialogMode === "edit"
              ? t("admin.saveChanges")
              : configDialogMode === "group"
                ? t("admin.createGroup")
                : t("remoteConfig.addConfig")
          }}
        </UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="paletteDialogOpen"
      size="sm"
      :title="t('admin.editColorPalette')"
      :description="t('remoteConfig.theseColorsAppearTagColorPopover')"
      @update:open="(value) => !value && closePaletteDialog()"
    >
      <div class="st-tag-palette-editor">
        <div class="st-tag-palette-grid">
          <div v-for="(color, index) in form.remoteConfigTagPalette" :key="index" class="st-tag-palette-chip">
            <label
              class="st-tag-palette-swatch"
              :style="{ '--swatch-color': normalizeHexColor(color) ?? '#2563eb' }"
              :title="t('remoteConfig.clickChangeColor')"
            >
              <input
                type="color"
                class="st-tag-palette-color"
                :value="normalizeHexColor(color) ?? '#2563eb'"
                :aria-label="t('remoteConfig.presetColorIndex', { index: index + 1 })"
                @input="handlePaletteColorInput(index, $event)"
              />
              <span class="st-tag-palette-dot" aria-hidden="true"></span>
            </label>
            <button
              type="button"
              class="st-tag-palette-remove"
              :disabled="form.remoteConfigTagPalette.length <= 1"
              :aria-label="t('remoteConfig.removePresetColorIndex', { index: index + 1 })"
              :title="form.remoteConfigTagPalette.length <= 1 ? t('remoteConfig.keepLeastOnePresetColor') : t('remoteConfig.removeColor')"
              @click="removePaletteColor(index)"
            >
              <X class="h-3 w-3" />
            </button>
          </div>
          <button
            v-if="form.remoteConfigTagPalette.length < REMOTE_CONFIG_TAG_PALETTE_MAX"
            type="button"
            class="st-tag-palette-add"
            :aria-label="t('remoteConfig.addPresetColor')"
            :title="t('remoteConfig.addColor')"
            @click="addPaletteColor"
          >
            <Plus class="h-4 w-4" />
          </button>
        </div>
        <p class="st-tag-palette-meta">
          {{ t("remoteConfig.currentMaxColorsClickSwatchEdit", { current: form.remoteConfigTagPalette.length, max: REMOTE_CONFIG_TAG_PALETTE_MAX }) }}
        </p>
        <p v-if="paletteError" class="st-field-error" role="alert">{{ paletteError }}</p>
        <p v-if="fieldErrors.remoteConfigTagPalette" class="st-field-error" role="alert">
          {{ fieldErrors.remoteConfigTagPalette }}
        </p>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="resetPalette">
          <RotateCcw class="h-3.5 w-3.5" />
          {{ t("admin.restoreDefaults") }}
        </UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="closePaletteDialog">{{ t("admin.completed") }}</UiButton>
      </template>
    </UiDialog>

    <UiDialog
      :open="renameDialogOpen"
      size="sm"
      :title="t('publicPage.renameGroup')"
      :description="t('remoteConfig.renamingUpdatesAllRuleConfigsGroup')"
      @update:open="(value) => !value && (renameDialogOpen = false)"
    >
      <form id="remote-group-rename-form" class="space-y-3" @submit.prevent="submitRenameGroup">
        <div>
          <label class="st-label st-label--required" for="remote-group-rename">{{ t("admin.groupName") }}</label>
          <el-input
            id="remote-group-rename"
            v-model="renameForm.name"
            maxlength="40"
            :placeholder="t('remoteConfig.enterNewGroupName')"
            autocomplete="off"
          />
        </div>
        <p v-if="renameFormError" class="st-field-error" role="alert">{{ renameFormError }}</p>
      </form>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="renameDialogOpen = false">{{ t("common.cancel") }}</UiButton>
        <UiButton type="button" variant="primary" size="sm" @click="submitRenameGroup">{{ t("remoteConfig.saveName") }}</UiButton>
      </template>
    </UiDialog>

    <ConfigExportDialog
      ref="exportDialog"
      :items="form.remoteConfigs"
      :groups="allGroups"
      :default-index="defaultIndex"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />
    <ConfigImportDialog
      ref="importDialog"
      :items="form.remoteConfigs"
      :groups="allGroups"
      @apply="applyImportedConfigs"
      @notify="(msg, tone) => emit('notify', msg, tone)"
    />

    <UiDialog
      :open="dynamicRulePickerOpen"
      size="lg"
      :title="t('publicPage.addRuleManagement')"
      :description="t('remoteConfig.selectPublishedRulesChooseRuleConfig')"
      @update:open="(value) => !value && closeDynamicRulePicker()"
    >
      <template #icon>
        <span class="st-transfer-dialog-icon st-transfer-dialog-icon--import"><Sparkles class="h-4 w-4" /></span>
      </template>
      <div class="space-y-3">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="st-label st-label--required" for="dynamic-rule-target-group">
              {{ t("remoteConfig.targetGroup") }}
            </label>
            <el-select
              id="dynamic-rule-target-group"
              v-model="dynamicRulePickerGroup"
              class="st-el-select w-full"
              filterable
              allow-create
              default-first-option
              :show-arrow="false"
              :offset="POPUP_OFFSET"
              :aria-label="t('remoteConfig.targetGroup')"
              :placeholder="t('remoteConfig.selectEnterNewGroupName')"
            >
              <el-option
                v-for="name in dynamicRuleGroupChoices"
                :key="name"
                :label="name === dynamicRuleDefaultGroup ? t('remoteConfig.nameDefault', { name }) : name"
                :value="name"
              />
            </el-select>
            <p v-if="dynamicRuleDefaultGroup" class="st-hint mt-1">
              {{ t("remoteConfig.defaultGroupHint", { group: dynamicRuleDefaultGroup }) }}
            </p>
          </div>
          <div>
            <label class="st-label" for="dynamic-rule-search">{{ t("admin.searchRules") }}</label>
            <el-input
              id="dynamic-rule-search"
              v-model="dynamicRulePickerQuery"
              :placeholder="t('remoteConfig.searchNameDescription')"
              clearable
              :prefix-icon="Search"
              @keydown.enter.prevent
            />
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="st-hint">
            {{ t("remoteConfig.selectedSelectedAvailableAvailable", { selected: dynamicRulePickerSelected.length, available: pickableDynamicRules.length }) }}
          </span>
          <UiButton
            v-if="pickableDynamicRules.length"
            type="button"
            variant="quiet"
            size="sm"
            @click="toggleAllDynamicRules"
          >
            <CheckCheck class="h-3.5 w-3.5" />
            {{ allPickableDynamicSelected ? t("remoteConfig.clearAll") : t("remoteConfig.selectAllAvailable") }}
          </UiButton>
        </div>

        <p v-if="dynamicRulePickerError" class="st-field-error" role="alert">
          {{ dynamicRulePickerError }}
        </p>

        <div v-if="dynamicRulePickerLoading" class="st-hint py-6 text-center">
          {{ t("remoteConfig.loadingRules") }}
        </div>
        <div v-else-if="!publishedDynamicRules.length" class="st-rc-panel-empty py-6">
          <p>{{ t("remoteConfig.noPublishedRulesYet") }}</p>
          <p class="st-hint">{{ t("remoteConfig.publishFirst") }}</p>
        </div>
        <div v-else-if="!filteredDynamicRules.length" class="st-rc-panel-empty py-6">
          <p>{{ t("remoteConfig.noMatchingRules") }}</p>
          <UiButton type="button" variant="quiet" size="sm" @click="dynamicRulePickerQuery = ''">
            {{ t("publicPage.clearSearch") }}
          </UiButton>
        </div>
        <ul v-else class="st-dyn-picker-list">
          <li
            v-for="rule in filteredDynamicRules"
            :key="rule.id"
            class="st-dyn-picker-item"
            :class="{
              'is-selected': dynamicRulePickerSelected.includes(rule.id),
              'is-existing': existingDynamicRuleIds.has(rule.id),
            }"
          >
            <button
              type="button"
              class="st-dyn-picker-row"
              :disabled="existingDynamicRuleIds.has(rule.id)"
              :aria-pressed="dynamicRulePickerSelected.includes(rule.id)"
              @click="toggleDynamicRuleSelection(rule.id)"
            >
              <span class="st-dyn-picker-check" aria-hidden="true">
                <Check v-if="existingDynamicRuleIds.has(rule.id) || dynamicRulePickerSelected.includes(rule.id)" class="h-3.5 w-3.5" />
              </span>
              <span class="st-dyn-picker-copy">
                <span class="st-dyn-picker-title">
                  <strong>{{ rule.name }}</strong>
                  <el-tag v-if="existingDynamicRuleIds.has(rule.id)" class="st-pill st-pill--compact">
                    {{ t("remoteConfig.added") }}
                  </el-tag>
                </span>
                <span v-if="rule.description" class="st-dyn-picker-desc">{{ rule.description }}</span>
              </span>
            </button>
          </li>
        </ul>
      </div>
      <template #footer>
        <UiButton type="button" variant="quiet" size="sm" @click="closeDynamicRulePicker">
          {{ t("common.cancel") }}
        </UiButton>
        <UiButton
          type="button"
          variant="primary"
          size="sm"
          :disabled="dynamicRulePickerLoading || !dynamicRulePickerSelected.length"
          @click="submitDynamicRulePick"
        >
          {{ t("remoteConfig.addSelectedCount", { count: dynamicRulePickerSelected.length }) }}
        </UiButton>
      </template>
    </UiDialog>

    <ConfirmDialog
      :open="pendingDelete !== null"
      :title="pendingDelete?.kind === 'group' ? t('admin.deleteGroup') : t('publicPage.deleteRuleConfig')"
      :message="pendingDeleteMessage"
      :confirm-label="pendingDelete?.kind === 'group' ? t('admin.deleteGroup') : t('publicPage.deleteRuleConfig')"
      @update:open="(value) => !value && (pendingDelete = null)"
      @confirm="confirmDelete"
    />

    <RuleInspectReportDialog
      v-model:open="inspectReportOpen"
      :report="inspectReport"
      variant="admin"
      @fork="handleInspectFork"
    />
  </div>
</template>

<style scoped src="./public-page/settings.css"></style>
<style scoped src="./public-page/remote-config.css"></style>
<style scoped src="./public-page/responsive.css"></style>

<style>
.st-rc-url-popper.el-popper {
  max-width: calc(100vw - 24px);
  border-color: var(--st-line-2);
  border-radius: 10px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}

.st-rc-url-popper .el-autocomplete-suggestion__list {
  padding: 4px;
}

.st-rc-url-popper .el-autocomplete-suggestion li {
  padding: 7px 10px;
  border-radius: 7px;
  line-height: 1.4;
}

.st-rc-url-popper .el-autocomplete-suggestion li:hover,
.st-rc-url-popper .el-autocomplete-suggestion li.highlighted {
  background: color-mix(in srgb, var(--st-ink) 8%, var(--st-bg));
}

.st-rc-url-popper .st-rc-url-opt {
  display: flex;
  flex-direction: column;
  gap: 2px;
  width: 100%;
  min-width: 0;
}

.st-rc-url-popper .st-rc-url-opt-head {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.st-rc-url-popper .st-rc-url-opt-label {
  min-width: 0;
  font-size: 13px;
  font-weight: 500;
  color: var(--st-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-rc-url-popper .st-rc-url-opt-path {
  font-size: 11.5px;
  color: var(--st-ink-2);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.st-rc-url-popper .st-rc-url-opt-badge {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  padding: 1px 6px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
  line-height: 1.4;
}

.st-rc-url-popper .st-rc-url-opt-badge.is-stable {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-rc-url-popper .st-rc-url-opt-badge.is-test {
  background: var(--st-warn-soft);
  color: var(--st-warn);
}

.st-rc-url-popper .st-rc-url-opt-badge.is-user {
  background: var(--st-bg-sink);
  color: var(--st-ink-2);
}

.st-rc-url-popper .st-rc-url-opt-badge.is-used {
  margin-left: auto;
  background: var(--st-ok-soft);
  color: var(--st-ok);
}
</style>
