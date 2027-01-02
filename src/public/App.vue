<script setup lang="ts">
import { acceptLanguage, locale, localeTag, t } from "@shared/i18n";
import { buildAbsolutePublicUrl, resolvePublicBaseUrl } from "@shared/urlScheme";
import {
  ArrowLeftRight,
  Bookmark,
  BookOpen,
  Check,
  Clock,
  CircleAlert,
  CircleCheck,
  ClipboardPaste,
  Copy,
  ExternalLink,
  FileInput,
  Info,
  Link2,
  Monitor,
  Moon,
  Plus,
  QrCode,
  RefreshCw,
  RotateCcw,
  ScanSearch,
  Scissors,
  Server,
  Settings2,
  ShieldAlert,
  ShieldCheck,
  Smartphone,
  Sun,
  Trash2,
  TriangleAlert,
  X,
} from "lucide-vue-next";
import { ElMessage } from "element-plus/es/components/message/index";
import {
  computed,
  defineAsyncComponent,
  defineComponent,
  h,
  nextTick,
  onBeforeUnmount,
  onMounted,
  reactive,
  ref,
  shallowRef,
  watch,
} from "vue";
import type { ComponentPublicInstance } from "vue";
import { isCustomProtocolUrl, watchClientImportFallback } from "@shared/clientImport";
import { internalRuleId, tagStyle } from "../shared/remoteConfig";
import type {
  PublicPreviewResponse,
  RemoteConfigGroup,
  RemoteConfigTag,
  RuleInspection,
} from "../shared/types";
import defaultBrandIcon from "../web/assets/brand-mark.svg";
import { copyToClipboard } from "../web/clipboard";
import { POPUP_OFFSET } from "../web/popupOffset";
import { useCopyFeedback } from "../web/composables/useCopyFeedback";
import { installProjectAttribution } from "../web/project";
import { generateQrSvg } from "@shared/qrcode";
import LocaleToggle from "../web/components/ui/LocaleToggle.vue";
import TabPanelTransition from "../web/components/ui/TabPanelTransition.vue";
import { getRequestedThemePreference, setThemePreference, themePreference } from "../web/theme";
import AdvancedOptions from "./AdvancedOptions.vue";
import PubHelp from "./PubHelp.vue";
import PubImportGuide from "./PubImportGuide.vue";
import PubTextarea from "./PubTextarea.vue";
import { resolvePreviewWarning, resolvePublicApiError } from "./errorMessages";
import { conversionBody, preflightMode, useConversionRequest, type PreflightMode } from "./preflight";
import {
  buildSubPath,
  effectiveRule,
  isNodeOnlyTarget,
  isRuleUrl,
  outputCapabilities,
  createDefaultForm,
  parseSubPath,
  TARGET_OPTIONS,
  targetOptionByKey,
  targetOptionGroups,
  validateConverterForm,
  type ConverterForm,
} from "./converter";
import {
  MAX_LOCAL_PRESETS,
  applyPresetOptionsToForm,
  loadPublicLocalStore,
  recordRecentShortLink,
  savePublicLocalStore,
  upsertLocalPreset,
  type PublicLocalPreset,
  type PublicRecentRecord,
} from "./presets";

const RuleInspectSection = defineAsyncComponent({
  loader: () => import("./RuleInspectSection.vue"),
  loadingComponent: defineComponent({
    name: "PubRuleInspectLoading",
    render() {
      return h("div", { class: "pub-inspect-placeholder", role: "status" }, [
        h("span", { class: "pub-inspect-placeholder__dot", "aria-hidden": "true" }),
        h("span", t("converter.loadingRuleInspector")),
      ]);
    },
  }),
  delay: 0,
});

const RuleInspectReportDialog = defineAsyncComponent(
  () => import("../web/components/rule-inspect/RuleInspectReportDialog.vue"),
);

interface PublicConfig {
  brandName: string;
  brandIcon: string;
  publicBaseUrl: string;
  defaultSubscriptionName: string;
  convertEnabled: boolean;
  deviceIdSupported: boolean;
  shortLink: {
    enabled: boolean;
    serviceEnabled: boolean;
    disabledReason: "" | "short_link_disabled" | "convert_disabled";
    defaultTtlDays: number;
    slidingRenewal: boolean;
  };
  remoteConfigs?: RemoteConfigGroup[];
  defaultRemoteConfig?: string;
}

type ToastTone = "ok" | "err" | "warn";
type ThemeOption = {
  value: "system" | "light" | "dark";
  label: string;
  icon: typeof Monitor;
};

const THEME_OPTIONS = computed<ThemeOption[]>(() => [
  { value: "system", label: t("common.system"), icon: Monitor },
  { value: "light", label: t("common.light"), icon: Sun },
  { value: "dark", label: t("common.dark"), icon: Moon },
]);

const targetGroups = computed(() => targetOptionGroups());

const ADVANCED_TEXT_FIELDS = [
  "includeRemarks",
  "excludeRemarks",
  "rename",
  "filename",
  "devid",
  "interval",
] as const;
const ADVANCED_FLAG_FIELDS = [
  "nodeList",
  "emoji",
  "insert",
  "udp",
  "xudp",
  "tfo",
  "sort",
  "appendType",
  "tls13",
  "expand",
  "scv",
  "fdn",
  "newName",
  "clashDoh",
  "surgeDoh",
  "singboxIpv6",
] as const;
const DEFAULT_FORM_VALUES = createDefaultForm();

const config = reactive<PublicConfig>({
  brandName: "Subgate",
  brandIcon: "",
  publicBaseUrl: "",
  defaultSubscriptionName: "",
  convertEnabled: false,
  deviceIdSupported: false,
  shortLink: {
    enabled: true,
    serviceEnabled: true,
    disabledReason: "",
    defaultTtlDays: 90,
    slidingRenewal: true,
  },
});
const form = reactive<ConverterForm>(createDefaultForm());
const remoteConfigGroups = ref<RemoteConfigGroup[]>([]);
const defaultRemoteConfig = ref("");
const errors = reactive<Record<string, string>>({});
const activeFeature = ref<"convert" | "inspect">(
  typeof window !== "undefined" && window.location.hash.replace(/^#\/?/, "") === "inspect"
    ? "inspect"
    : "convert",
);
const featureTabConvert = ref<HTMLButtonElement | null>(null);
const featureTabInspect = ref<HTMLButtonElement | null>(null);
const resultCardRef = ref<HTMLElement | null>(null);
const advancedOpen = ref(false);
const resetConfirmOpen = ref(false);
const serviceVersion = ref("");
const versionProvider = ref("");
const currentYear = new Date().getFullYear();
const longUrl = ref("");
const longPath = ref("");
const shortUrl = ref("");
const shortPath = ref("");
const shortExpiresAt = ref<number | null>(null);
const shortTtlDays = ref<number | null>(null);
const mode = shallowRef<PreflightMode>("loading");
const { pending, run, cancel } = useConversionRequest();
const creatingShort = computed(() => pending.value === "short");
const previewCardRef = ref<HTMLElement | null>(null);
const previewLoading = computed(() => pending.value === "preview");
const previewResult = ref<PublicPreviewResponse | null>(null);
const previewError = ref("");
const previewPath = ref("");
const { isCopied, markCopied, clearCopyFeedback } = useCopyFeedback();
const parseOpen = ref(false);
const safetyNoticeOpen = ref(false);
const localPresets = ref<PublicLocalPreset[]>([]);
const recentRecords = ref<PublicRecentRecord[]>([]);
const presetMenuOpen = ref(false);
const presetDialogOpen = ref(false);
const presetNameInput = ref("");
const presetNameError = ref("");
const importGuideOpen = ref(false);
const importGuideClient = ref("");
const parseInput = ref("");
const parseError = ref("");
const lastInspectReport = ref<RuleInspection | null>(null);
const lastInspectKey = ref("");
const remoteInspectMounted = ref(false);
const remoteInspectOpen = ref(false);
const remoteInspectLoading = ref(false);
const remoteInspectReport = ref<RuleInspection | null>(null);

type PubSelectControl = {
  toggleMenu?: (event?: Event) => void;
  blur?: () => void;
};
const targetSelectRef = ref<PubSelectControl | null>(null);
const remoteSelectRef = ref<PubSelectControl | null>(null);
const resetTriggerRef = ref<ComponentPublicInstance | null>(null);
const resetCancelRef = ref<ComponentPublicInstance | null>(null);
const targetMenuOpen = ref(false);
const remoteMenuOpen = ref(false);

function stopSelectTriggerEvent(event: Event) {
  event.preventDefault();
  event.stopPropagation();
}

// Touch devices may emit compatibility mouse events. Opening a menu is not an
// editing gesture; only a second click on the expanded input starts filtering.
function remoteSelectAllowsInput(target: Element | null) {
  return remoteMenuOpen.value && Boolean(target?.closest(".el-select__input"));
}

function blurPreviousEditor() {
  const active = document.activeElement;
  if (active instanceof HTMLTextAreaElement || active instanceof HTMLInputElement) active.blur();
}

function handleTargetSelectPointerDown(event: PointerEvent) {
  blurPreviousEditor();
  event.preventDefault();
}

function handleRemoteSelectPointerDown(event: PointerEvent) {
  const target = event.target as Element | null;
  if (remoteSelectAllowsInput(target)) return;
  blurPreviousEditor();
  event.preventDefault();
}

function handleTargetSelectClick(event: MouseEvent) {
  stopSelectTriggerEvent(event);
  const wasOpen = targetMenuOpen.value;
  if (!wasOpen && remoteMenuOpen.value) remoteSelectRef.value?.blur?.();
  targetSelectRef.value?.toggleMenu?.(event);
  if (wasOpen) targetSelectRef.value?.blur?.();
}

function handleRemoteSelectClick(event: MouseEvent) {
  const target = event.target as Element | null;
  if (remoteSelectAllowsInput(target)) return;
  stopSelectTriggerEvent(event);
  const wasOpen = remoteMenuOpen.value;
  if (!wasOpen && targetMenuOpen.value) targetSelectRef.value?.blur?.();
  remoteSelectRef.value?.toggleMenu?.(event);
  if (wasOpen) remoteSelectRef.value?.blur?.();
}

function blurSelectAfterPick(select: PubSelectControl | null) {
  void nextTick(() => select?.blur?.());
}

const fallbackOrigin = window.location.origin;
const effectiveOrigin = computed(() => resolvePublicBaseUrl(config.publicBaseUrl, fallbackOrigin));
const brandName = computed(() => config.brandName.trim() || "Subgate");
const brandIconSrc = computed(() => config.brandIcon.trim() || defaultBrandIcon);
const usingDefaultBrandIcon = computed(() => !config.brandIcon.trim());
const currentTheme = computed(
  () =>
    THEME_OPTIONS.value.find((option) => option.value === themePreference.value) ??
    THEME_OPTIONS.value[0]!,
);
const currentThemeTitle = computed(() =>
  t("common.currentTheme", { theme: currentTheme.value.label }),
);

const caps = computed(() => outputCapabilities(form));
const remoteConfigValue = computed({
  get: () => effectiveRule(form, defaultRemoteConfig.value),
  set: (value: string | undefined | null) => {
    form.remoteConfig = value?.trim() ?? "";
  },
});
const remoteConfigCustom = computed(() => {
  const value = remoteConfigValue.value;
  if (!value) return "";
  const preset = remoteConfigGroups.value.some((group) =>
    group.options.some((option) => option.value === value),
  );
  return preset ? "" : value;
});
const selectedRemoteLabel = computed(() => {
  const value = remoteConfigValue.value;
  if (!value) return "";
  for (const group of remoteConfigGroups.value) {
    const option = group.options.find((item) => item.value === value);
    if (option) return option.label;
  }
  return "";
});
const canInspectSelectedRemote = computed(() => isRuleUrl(remoteConfigValue.value));

function remoteTagsForValue(value: unknown): RemoteConfigTag[] {
  const target = String(value ?? "");
  if (!target) return [];
  for (const group of remoteConfigGroups.value) {
    const option = group.options.find((item) => item.value === target);
    if (option) return option.tags ?? [];
  }
  return [];
}
const targetTagsByKey = computed(
  () => new Map(TARGET_OPTIONS.map((option) => [option.key, option.tags ?? []])),
);
function targetTagsForValue(value: unknown): RemoteConfigTag[] {
  return targetTagsByKey.value.get(String(value ?? "")) ?? [];
}
const advancedActiveCount = computed(() => {
  let count = 0;
  for (const key of ADVANCED_TEXT_FIELDS) {
    if (key === "devid" && !caps.value.deviceId) continue;
    if (form[key].trim()) count++;
  }
  for (const key of ADVANCED_FLAG_FIELDS) {
    if (key === "expand" && !caps.value.rules) continue;
    if ((key === "newName" || key === "clashDoh" || key === "surgeDoh" || key === "singboxIpv6") && !caps.value[key]) continue;
    if (form[key] !== DEFAULT_FORM_VALUES[key]) count++;
  }
  return count;
});
const isDefaultForm = computed(() => {
  if (form.sourceSubUrl.trim()) return false;
  if (form.targetKey !== DEFAULT_FORM_VALUES.targetKey) return false;
  if (form.remoteConfig) return false;
  return ADVANCED_TEXT_FIELDS.every((key) => !form[key].trim()) &&
    ADVANCED_FLAG_FIELDS.every((key) => form[key] === DEFAULT_FORM_VALUES[key]);
});
const currentPath = computed(() =>
  buildSubPath(form, effectiveOrigin.value, defaultRemoteConfig.value, config.deviceIdSupported),
);
const longStale = computed(
  () => Boolean(longPath.value) && longPath.value !== currentPath.value,
);
const shortStale = computed(
  () => Boolean(shortPath.value) && shortPath.value !== currentPath.value,
);
const shortRenewalHint = computed(() => {
  const days = shortTtlDays.value ?? config.shortLink.defaultTtlDays;
  return config.shortLink.slidingRenewal
    ? t("converter.autoRenewsDaysDaysAccess", { days })
    : t("converter.fixedDaysDaysNoAutoRenewal", { days });
});
const outputReady = computed(() => Boolean(longUrl.value || shortUrl.value));
const previewVisible = computed(
  () => previewLoading.value || previewResult.value !== null || Boolean(previewError.value),
);
const previewStale = computed(
  () => Boolean(previewPath.value) && previewPath.value !== currentPath.value,
);
const previewProtocols = computed(() => {
  const counts = previewResult.value?.protocolCounts;
  if (!counts) return [];
  return Object.entries(counts)
    .filter(([, count]) => count > 0)
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
});

function utf8ToBase64(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (let i = 0; i < bytes.length; i++) binary += String.fromCharCode(bytes[i]!);
  return btoa(binary);
}

const activeImportUrl = computed(() => longStale.value || shortStale.value ? "" : shortUrl.value || longUrl.value);
const importProfileName = computed(
  () =>
    form.filename.trim() ||
    config.defaultSubscriptionName.trim() ||
    brandName.value ||
    "Subgate",
);
const qrData = computed(() =>
  activeImportUrl.value ? generateQrSvg(activeImportUrl.value) : null,
);

interface QuickImportItem {
  key: string;
  label: string;
  href: string;
  external?: boolean;
  matched: boolean;
}

const quickImportItems = computed<QuickImportItem[]>(() => {
  const url = activeImportUrl.value;
  if (!url) return [];
  const name = importProfileName.value;
  const encUrl = encodeURIComponent(url);
  const encName = encodeURIComponent(name);
  const clashItem: QuickImportItem = {
    key: "clash",
    label: "Clash / Verge",
    href: `clash://install-config?url=${encUrl}&name=${encName}`,
    matched: caps.value.clash,
  };
  const shadowrocketItem: QuickImportItem = {
    key: "shadowrocket",
    label: "Shadowrocket",
    href: `sub://${utf8ToBase64(url)}#${encName}`,
    matched: form.targetKey === "mixed",
  };
  const singboxItem: QuickImportItem = {
    key: "singbox",
    label: "Sing-Box",
    href: `sing-box://import-remote-profile?url=${encUrl}#${encName}`,
    matched: form.targetKey === "singbox",
  };
  const openItem: QuickImportItem = {
    key: "open",
    label: t("common.openBrowser"),
    href: url,
    external: true,
    matched: false,
  };
  if (form.nodeList) return [openItem];
  if (form.targetKey === "auto") return [clashItem, shadowrocketItem, singboxItem, openItem];
  if (form.targetKey.startsWith("surge")) {
    return [
      {
        key: "surge",
        label: "Surge",
        href: `surge:///install-config?url=${encUrl}`,
        matched: true,
      },
      openItem,
    ];
  }
  if (form.targetKey === "loon") {
    return [
      {
        key: "loon",
        label: "Loon",
        href: `loon://import?sub=${encUrl}`,
        matched: true,
      },
      openItem,
    ];
  }
  if (form.targetKey === "quanx") {
    const resource = JSON.stringify({ server_remote: [`${url}, tag=${name}`] });
    return [
      {
        key: "quanx",
        label: "Quantumult X",
        href: `quantumult-x:///add-resource?remote-resource=${encodeURIComponent(resource)}`,
        matched: true,
      },
      openItem,
    ];
  }
  return [clashItem, shadowrocketItem, singboxItem, openItem].filter((item) => item.matched || item.external);
});
const canReset = computed(
  () =>
    !isDefaultForm.value ||
    outputReady.value ||
    previewVisible.value ||
    Object.keys(errors).length > 0,
);
const shortLinkAvailable = computed(
  () => config.convertEnabled && config.shortLink.enabled,
);
const convertBlockedReason = computed(() =>
  config.convertEnabled ? "" : t("converter.conversionDisabledHint"),
);
const shortLinkBlockedReason = computed(() => {
  if (shortLinkAvailable.value) return "";
  if (config.shortLink.disabledReason === "convert_disabled") {
    return t("converter.subscriptionConversionApisDisabledSoShort");
  }
  return t("converter.shortLinkServiceDisabled");
});
const serviceNotice = computed(() => {
  if (mode.value === "loading") return "";
  if (mode.value === "failed") return t("converter.configUnavailable");
  if (!config.convertEnabled) {
    return config.shortLink.serviceEnabled
      ? t("converter.conversionDisabledNotice")
      : t("converter.conversionApiShortLinkServiceBoth");
  }
  if (!config.shortLink.enabled) {
    return t("converter.shortLinkServiceDisabledOnlySubscription");
  }
  return "";
});

function notify(message: string, tone: ToastTone = "ok") {
  ElMessage({
    message,
    type: tone === "err" ? "error" : tone === "warn" ? "warning" : "success",
    duration: tone === "err" ? 5000 : tone === "warn" ? 4500 : 3200,
    grouping: true,
    showClose: true,
    customClass: "st-el-message",
  });
}

let cancelImportWatch: (() => void) | null = null;

const clearImportFallback = () => {
  cancelImportWatch?.();
  cancelImportWatch = null;
};

function handleQuickImportClick(item: QuickImportItem) {
  if (!activeImportUrl.value) return;
  return runConversion("import", () => {
    if (item.external) window.open(item.href, "_blank", "noopener,noreferrer");
    else if (isCustomProtocolUrl(item.href)) {
      watchImport(item);
      window.location.assign(item.href);
    }
  });
}

function watchImport(item: QuickImportItem) {
  clearImportFallback();
  cancelImportWatch = watchClientImportFallback(() => {
    cancelImportWatch = null;
    const msgInstance = ElMessage({
      type: "warning",
      duration: 6500,
      grouping: false,
      showClose: true,
      customClass: "st-el-message",
      message: h("span", { class: "pub-toast-with-action" }, [
        h(
          "span",
          t("common.clientLaunchFailed", {
            client: item.label,
          }),
        ),
        h(
          "button",
          {
            type: "button",
            class: "pub-toast-guide-btn",
            onClick: () => {
              msgInstance.close();
              openImportGuide(item.key);
            },
          },
          t("converter.manualSteps"),
        ),
      ]),
    });
  });
}

watch(activeImportUrl, clearImportFallback);
watch([form, activeFeature], cancel, { flush: "sync" });
watch([remoteConfigValue, () => caps.value.rules], () => { delete errors.remoteConfig; });
watch(() => [form.targetKey, form.nodeList], () => { delete errors.targetKey; });
onBeforeUnmount(() => {
  clearImportFallback();
  cancel();
});

function switchFeature(next: "convert" | "inspect") {
  activeFeature.value = next;
  if (typeof window !== "undefined") {
    const nextHash = next === "inspect" ? "#inspect" : "";
    const targetUrl = `${window.location.pathname}${window.location.search}${nextHash}`;
    if (`${window.location.pathname}${window.location.search}${window.location.hash}` !== targetUrl) {
      window.history.replaceState(null, "", targetUrl);
    }
  }
}

function onBrandClick(event: MouseEvent) {
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) {
    return;
  }
  event.preventDefault();
  switchFeature("convert");
  window.scrollTo({ top: 0, behavior: "smooth" });
}

async function inspectSelectedRemote() {
  const url = remoteConfigValue.value;
  if (!url || remoteInspectLoading.value) return;
  remoteInspectLoading.value = true;
  try {
    const res = await fetch("/api/public/rules/inspect", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
        "Accept-Language": acceptLanguage(),
      },
      body: JSON.stringify({ url, name: selectedRemoteLabel.value || undefined }),
    });
    const data = (await res.json().catch(() => ({}))) as RuleInspection & {
      code?: unknown;
      error?: unknown;
    };
    if (!res.ok) {
      throw new Error(resolvePublicApiError(data, res.status));
    }
    if (typeof data.targetKind !== "string") {
      throw new Error(t("common.unknownError"));
    }
    remoteInspectReport.value = data;
    remoteInspectMounted.value = true;
    remoteInspectOpen.value = true;
  } catch (error) {
    const message = error instanceof Error ? error.message : t("common.unknownError");
    notify(t("common.ruleInspectionFailedError", { error: message }), "err");
  } finally {
    remoteInspectLoading.value = false;
  }
}

function scrollResultIntoView() {
  if (typeof window === "undefined") return;
  void nextTick(() => {
    resultCardRef.value?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  });
}

function onFeatureTabsKeydown(event: KeyboardEvent) {
  let next: "convert" | "inspect";
  switch (event.key) {
    case "ArrowRight":
    case "ArrowDown":
      next = activeFeature.value === "convert" ? "inspect" : "convert";
      break;
    case "ArrowLeft":
    case "ArrowUp":
      next = activeFeature.value === "inspect" ? "convert" : "inspect";
      break;
    case "Home":
      next = "convert";
      break;
    case "End":
      next = "inspect";
      break;
    default:
      return;
  }
  event.preventDefault();
  switchFeature(next);
  const tab = next === "convert" ? featureTabConvert.value : featureTabInspect.value;
  tab?.focus();
}

function clearErrors() {
  for (const key of Object.keys(errors)) delete errors[key];
}

function clearLinks() {
  longUrl.value = "";
  longPath.value = "";
  shortUrl.value = "";
  shortPath.value = "";
  shortExpiresAt.value = null;
  shortTtlDays.value = null;
  clearCopyFeedback();
}

function formatPreviewBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "—";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function previewFormatLabel(format: string): string {
  switch (format) {
    case "clash_yaml":
      return "Clash YAML";
    case "singbox_json":
      return "Sing-box JSON";
    case "sssub":
      return "SIP008 JSON";
    case "base64":
    case "base64_uri":
      return t("converter.base64UriList");
    case "uri":
    case "uri_list":
      return t("converter.plainUriList");
    case "html":
      return t("converter.htmlPage");
    case "oversized":
      return t("converter.oversized");
    case "empty":
      return t("converter.emptyResponse");
    case "error":
      return t("converter.upstreamError");
    default:
      return format ? format.toUpperCase() : t("converter.otherFormat");
  }
}

function scrollPreviewIntoView() {
  if (typeof window === "undefined") return;
  void nextTick(() => {
    previewCardRef.value?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  });
}

function cancelPreview(silent = false) {
  if (!previewLoading.value) return;
  cancel();
  if (!silent) notify(t("converter.subscriptionCheckCancelled"), "warn");
}

function clearPreview() {
  cancelPreview(true);
  previewResult.value = null;
  previewError.value = "";
  previewPath.value = "";
}

function runConversion(
  action: Parameters<typeof run>[0],
  proceed: (path: string, signal: AbortSignal) => void | Promise<void>,
) {
  if (pending.value || !config.convertEnabled || !ensureValid()) return;
  const path = currentPath.value;
  if (!path) return;
  if (action === "preview") {
    clearPreview();
    previewPath.value = path;
    scrollPreviewIntoView();
  }
  return run(action, mode.value, path, (signal) => proceed(path, signal), (message) => {
    clearLinks();
    if (action === "preview") previewError.value = message;
    else notify(message, "err");
  });
}

async function requestPreview(subPath: string, signal: AbortSignal) {
  try {
    const res = await fetch("/api/public/preview", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
        "Accept-Language": acceptLanguage(),
      },
      body: conversionBody(subPath),
      redirect: "error",
      signal,
    });
    const data = (await res.json().catch(() => ({}))) as Partial<PublicPreviewResponse> & {
      code?: unknown;
      error?: unknown;
    };
    if (signal.aborted) return;
    if (!res.ok) {
      throw new Error(resolvePublicApiError(data, res.status));
    }
    if (typeof data.ok !== "boolean" || typeof data.status !== "number") {
      throw new Error(t("converter.unexpectedPreviewResponseFormatTryAgain"));
    }
    previewResult.value = {
      ok: data.ok,
      format: typeof data.format === "string" ? data.format : "",
      status: data.status,
      bytes: typeof data.bytes === "number" ? data.bytes : 0,
      elapsedMs: typeof data.elapsedMs === "number" ? data.elapsedMs : 0,
      nodeCount: typeof data.nodeCount === "number" ? data.nodeCount : null,
      protocolCounts:
        data.protocolCounts && typeof data.protocolCounts === "object" ? data.protocolCounts : {},
      sample: Array.isArray(data.sample) ? data.sample : [],
      groupCount: typeof data.groupCount === "number" ? data.groupCount : null,
      ruleCount: typeof data.ruleCount === "number" ? data.ruleCount : null,
      warnings: Array.isArray(data.warnings) ? data.warnings : [],
    };
    previewError.value = "";
    scrollPreviewIntoView();
  } catch (error) {
    if (
      signal.aborted ||
      (error instanceof DOMException && error.name === "AbortError")
    ) {
      return;
    }
    previewResult.value = null;
    previewError.value =
      error instanceof Error && error.message ? error.message : t("converter.subscriptionCheckFailedTryAgain");
    scrollPreviewIntoView();
  }
}

function applyForm(next: ConverterForm) {
  clearErrors();
  Object.assign(form, next);
  cancel();
  clearLinks();
  clearPreview();
}

function resetForm() {
  applyForm(createDefaultForm());
  advancedOpen.value = false;
  notify(t("converter.resetDefaultParameters"));
}

function focusResetControl(control: ComponentPublicInstance | null) {
  const el = control?.$el;
  if (el instanceof HTMLElement) el.focus({ preventScroll: true });
}

function focusResetCancel() {
  focusResetControl(resetCancelRef.value);
}

function cancelResetConfirm() {
  resetConfirmOpen.value = false;
  void nextTick(() => focusResetControl(resetTriggerRef.value));
}

function confirmReset() {
  resetConfirmOpen.value = false;
  resetForm();
}

watch(canReset, (value) => {
  if (!value) resetConfirmOpen.value = false;
});

function ensureValid(): boolean {
  clearErrors();
  const next = validateConverterForm(form, defaultRemoteConfig.value);
  Object.assign(errors, next);
  if (Object.keys(next).length > 0) {
    if (next.sourceSubUrl) {
      advancedOpen.value = false;
    }
    if (next.interval || (next.targetKey && form.nodeList)) advancedOpen.value = true;
    return false;
  }
  return true;
}

async function copyText(text: string, label: string, key: string) {
  if (!text) return;
  try {
    await copyToClipboard(text);
    markCopied(key);
    notify(t("common.labelCopied", { label }));
  } catch {
    notify(t("common.copyFailed"), "err");
  }
}

function generateLong() {
  return runConversion("long", publishLong);
}

function publishLong(path: string) {
  clearCopyFeedback();
  longPath.value = path;
  longUrl.value = buildAbsolutePublicUrl(path, config.publicBaseUrl, fallbackOrigin);
  if (shortPath.value && shortPath.value !== path) {
    shortUrl.value = "";
    shortPath.value = "";
    shortExpiresAt.value = null;
    shortTtlDays.value = null;
  }
  notify(t("converter.subscriptionUrlGenerated"));
  scrollResultIntoView();
}

function generateShort() {
  if (!shortLinkAvailable.value) {
    notify(shortLinkBlockedReason.value || t("converter.shortLinkFeatureDisabledCannotGenerate"), "err");
    return;
  }
  return runConversion("short", createShortLink);
}

async function createShortLink(path: string, signal: AbortSignal) {
  try {
    // 请求期间不改动结果状态：结果区完全由 longUrl / shortUrl 驱动，
    // 提前写入会让界面在 loading 中弹出只含长链接的半成品结果。
    const res = await fetch("/api/public/short-links", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
        "Accept-Language": acceptLanguage(),
      },
      body: JSON.stringify({ targetPath: path }),
      redirect: "error",
      signal,
    });
    const data = (await res.json().catch(() => ({}))) as {
      code?: unknown;
      path?: unknown;
      expiresAt?: unknown;
      ttlDays?: unknown;
      reused?: unknown;
      error?: unknown;
    };
    if (signal.aborted) return;
    if (!res.ok) {
      throw new Error(
        resolvePublicApiError(data, res.status, t("converter.failedCreateShortLinkStatus", { status: res.status })),
      );
    }
    if (typeof data.path !== "string" || !data.path.startsWith("/d/")) {
      throw new Error(t("converter.failedCreateShortLinkTryAgain"));
    }
    const reused = data.reused === true;
    clearCopyFeedback();
    longPath.value = path;
    longUrl.value = buildAbsolutePublicUrl(path, config.publicBaseUrl, fallbackOrigin);
    shortPath.value = path;
    shortUrl.value = buildAbsolutePublicUrl(data.path, config.publicBaseUrl, fallbackOrigin);
    shortExpiresAt.value = typeof data.expiresAt === "number" ? data.expiresAt : null;
    shortTtlDays.value =
      typeof data.ttlDays === "number" ? data.ttlDays : config.shortLink.defaultTtlDays;
    const matchedNodeCount =
      previewResult.value?.ok && previewPath.value === path
        ? previewResult.value.nodeCount
        : null;
    recentRecords.value = recordRecentShortLink(recentRecords.value, {
      targetKey: form.targetKey,
      shortUrl: shortUrl.value,
      nodeCount: matchedNodeCount,
    });
    persistLocalStore();
    notify(reused ? t("converter.reusedExistingShortLink") : t("converter.shortLinkGenerated"));
    scrollResultIntoView();
  } catch (error) {
    if (signal.aborted) return;
    notify(error instanceof Error ? error.message : t("converter.failedCreateShortLinkTryAgain"), "err");
  }
}

function generateRecommended() {
  return shortLinkAvailable.value ? generateShort() : generateLong();
}

function persistLocalStore() {
  savePublicLocalStore({
    version: 1,
    presets: localPresets.value,
    recent: recentRecords.value,
  });
}

function targetLabelForKey(targetKey: string): string {
  return targetOptionByKey(targetKey).label;
}

function openPresetDialog() {
  presetMenuOpen.value = false;
  presetNameInput.value = "";
  presetNameError.value = "";
  presetDialogOpen.value = true;
}

function saveCurrentPreset() {
  const name = presetNameInput.value.trim();
  if (!name) {
    presetNameError.value = t("converter.enterPresetName");
    return;
  }
  const { next, replaced, limitReached } = upsertLocalPreset(localPresets.value, name, form);
  if (limitReached) {
    presetNameError.value = t("converter.upMaxPresetsAllowedDeleteExisting", {
      max: MAX_LOCAL_PRESETS,
    });
    return;
  }
  localPresets.value = next;
  persistLocalStore();
  presetNameInput.value = "";
  presetNameError.value = "";
  notify(
    replaced
      ? t("converter.updatedPresetName", { name })
      : t("converter.savedPresetName", { name }),
  );
}

function applyLocalPreset(preset: PublicLocalPreset) {
  applyPresetOptionsToForm(form, preset.options);
  presetMenuOpen.value = false;
  presetDialogOpen.value = false;
  notify(t("converter.appliedPresetName", { name: preset.name }));
}

function deleteLocalPreset(preset: PublicLocalPreset) {
  localPresets.value = localPresets.value.filter((item) => item.id !== preset.id);
  persistLocalStore();
  notify(t("converter.deletedPresetName", { name: preset.name }));
}

function clearAllPresets() {
  localPresets.value = [];
  persistLocalStore();
  notify(t("converter.clearedLocalPresets"));
}

function deleteRecentRecord(id: string) {
  recentRecords.value = recentRecords.value.filter((item) => item.id !== id);
  persistLocalStore();
}

function clearRecentRecords() {
  recentRecords.value = [];
  persistLocalStore();
  notify(t("converter.clearedRecentRecords"));
}

function openImportGuide(clientHint?: string) {
  importGuideClient.value = clientHint || form.targetKey;
  importGuideOpen.value = true;
}

function openParse() {
  parseInput.value = "";
  parseError.value = "";
  parseOpen.value = true;
}

function closeParse() {
  parseOpen.value = false;
}

function confirmParse() {
  try {
    const next = parseSubPath(parseInput.value);
    const parsedInternalId = internalRuleId(next.remoteConfig);
    if (parsedInternalId) {
      for (const group of remoteConfigGroups.value) {
        const matched = group.options.find(
          (option) => internalRuleId(option.value) === parsedInternalId,
        );
        if (matched) {
          next.remoteConfig = matched.value;
          break;
        }
      }
    }
    applyForm(next);
    parseOpen.value = false;
    notify(t("converter.parsedParametersFilledIntoForm"));
  } catch (error) {
    parseError.value = error instanceof Error ? error.message : t("converter.parsingFailedCheckLink");
  }
}

function formatDateTime(ms: number | null): string {
  if (ms === null) return "—";
  return new Intl.DateTimeFormat(localeTag(), {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  }).format(new Date(ms));
}

function cycleTheme(event: MouseEvent) {
  const order = ["system", "light", "dark"] as const;
  const current = getRequestedThemePreference();
  const index = order.indexOf(current);
  const next = order[(index + 1) % order.length]!;
  setThemePreference(next, event);
}

function parseVersionEndpoint(raw: string): { version: string; provider: string } {
  const line = raw.trim().split(/\r?\n/)[0]?.trim() ?? "";
  const match = /^subgate\s+(\S+)(?:\s+provided by\s+(.+))?$/i.exec(line);
  if (match) {
    return { version: match[1] ?? "", provider: (match[2] ?? "").trim() };
  }
  return { version: line, provider: "" };
}

async function loadServiceVersion() {
  try {
    const res = await fetch("/version", {
      headers: { Accept: "text/plain", "Accept-Language": acceptLanguage() },
      cache: "no-store",
    });
    if (!res.ok) return;
    const parsed = parseVersionEndpoint(await res.text());
    serviceVersion.value = parsed.version;
    versionProvider.value = parsed.provider;
    const attributionVersion = parsed.version.replace(/^v/i, "");
    installProjectAttribution(attributionVersion || parsed.version, {
      metaDescription: () => t("converter.onlineSubscriptionConverterBuiltShortLink"),
    });
  } catch {
    // Hide footer metadata when the public version endpoint is unavailable.
  }
}

function applyBrand() {
  const name = config.brandName.trim() || "Subgate";
  document.title =
    activeFeature.value === "inspect"
      ? t("converter.nameRuleInspector", { name })
      : t("converter.nameSubscriptionConverter", { name });
  const description = document.head.querySelector<HTMLMetaElement>('meta[name="description"]');
  if (description) description.content = t("converter.onlineSubscriptionConverterBuiltShortLink");
  const href = config.brandIcon.trim() || defaultBrandIcon;
  let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
  if (!link) {
    link = document.createElement("link");
    link.rel = "icon";
    document.head.appendChild(link);
  }
  if (href.startsWith("data:")) {
    link.removeAttribute("type");
  } else if (/\.svg(?:[?#]|$)/i.test(href)) {
    link.type = "image/svg+xml";
  } else {
    link.type = "image/png";
  }
  link.href = href;
}

watch([locale, activeFeature], () => applyBrand());

onMounted(async () => {
  const localStore = loadPublicLocalStore();
  localPresets.value = localStore.presets;
  recentRecords.value = localStore.recent;
  void loadServiceVersion();
  try {
    const res = await fetch("/api/public/config", {
      cache: "no-store",
      redirect: "error",
      headers: { Accept: "application/json", "Accept-Language": acceptLanguage() },
    });
    if (res.ok) {
      const data = (await res.json()) as Partial<PublicConfig>;
      if (typeof data.brandName === "string") config.brandName = data.brandName;
      if (typeof data.brandIcon === "string") config.brandIcon = data.brandIcon;
      const publicPort = res.headers.get("x-subgate-public-port");
      config.publicBaseUrl = resolvePublicBaseUrl(
        typeof data.publicBaseUrl === "string" ? data.publicBaseUrl : "",
        fallbackOrigin,
        publicPort ? Number(publicPort) : undefined,
      );
      if (typeof data.defaultSubscriptionName === "string") {
        config.defaultSubscriptionName = data.defaultSubscriptionName;
      }
      if (data.shortLink && typeof data.shortLink === "object") {
        if (typeof data.shortLink.enabled === "boolean") {
          config.shortLink.enabled = data.shortLink.enabled;
        }
        if (typeof data.shortLink.serviceEnabled === "boolean") {
          config.shortLink.serviceEnabled = data.shortLink.serviceEnabled;
        }
        if (
          data.shortLink.disabledReason === "" ||
          data.shortLink.disabledReason === "short_link_disabled" ||
          data.shortLink.disabledReason === "convert_disabled"
        ) {
          config.shortLink.disabledReason = data.shortLink.disabledReason;
        }
        if (typeof data.shortLink.defaultTtlDays === "number") {
          config.shortLink.defaultTtlDays = data.shortLink.defaultTtlDays;
        }
        if (typeof data.shortLink.slidingRenewal === "boolean") {
          config.shortLink.slidingRenewal = data.shortLink.slidingRenewal;
        }
      }
      if (Array.isArray(data.remoteConfigs)) {
        remoteConfigGroups.value = data.remoteConfigs
          .filter((group) => group && typeof group.label === "string" && Array.isArray(group.options))
          .map((group) => ({
            label: group.label,
            options: group.options.filter(
              (option) =>
                option &&
                typeof option.label === "string" &&
                typeof option.value === "string" &&
                option.label.trim().length > 0 &&
                isRuleUrl(option.value.trim()),
            ),
          }))
          .filter((group) => group.label.trim().length > 0 && group.options.length > 0);
      }
      const configured = typeof data.defaultRemoteConfig === "string" ? data.defaultRemoteConfig.trim() : "";
      defaultRemoteConfig.value = isRuleUrl(configured)
        ? configured
        : (remoteConfigGroups.value[0]?.options[0]?.value.trim() ?? "");
      mode.value = preflightMode(data);
      config.convertEnabled = mode.value === "enabled";
      config.deviceIdSupported = data.deviceIdSupported === true;
    } else {
      mode.value = "failed";
    }
  } catch {
    mode.value = "failed";
  }
  applyBrand();
});

</script>

<template>
  <div class="pub-page">
    <header class="pub-header-bar">
      <div class="pub-topbar">
        <a
          class="pub-brand"
          href="/"
          :aria-label="t('converter.backSubscriptionConverterHome')"
          @click="onBrandClick"
        >
          <span
            class="pub-brand-mark"
            :class="{ 'is-default': usingDefaultBrandIcon }"
            aria-hidden="true"
          >
            <img :src="brandIconSrc" alt="" />
          </span>
          <span class="pub-brand-name">{{ brandName }}</span>
        </a>

        <div class="pub-topbar-actions">
          <LocaleToggle />
          <el-button
            class="pub-theme-btn"
            :icon="currentTheme.icon"
            :title="currentThemeTitle"
            :aria-label="currentThemeTitle"
            @click="cycleTheme"
          >
            <span class="pub-theme-label">{{ currentTheme.label }}</span>
          </el-button>
        </div>
      </div>
    </header>

    <div class="pub-shell">
      <nav
        class="pub-seg-nav"
        role="tablist"
        :aria-label="t('converter.featureSwitch')"
        @keydown="onFeatureTabsKeydown"
      >
        <span
          class="pub-seg-nav__thumb"
          :style="{
            transform: activeFeature === 'inspect' ? 'translate3d(100%, 0, 0)' : 'translate3d(0, 0, 0)',
          }"
          aria-hidden="true"
        />
        <button
          id="pub-tab-convert"
          ref="featureTabConvert"
          type="button"
          role="tab"
          class="pub-seg-nav__tab"
          :class="{ 'is-active': activeFeature === 'convert' }"
          :aria-selected="activeFeature === 'convert'"
          aria-controls="pub-panel-convert"
          :tabindex="activeFeature === 'convert' ? 0 : -1"
          @click="switchFeature('convert')"
        >
          <ArrowLeftRight aria-hidden="true" />
          <span>{{ t("converter.subscriptionConverter") }}</span>
        </button>
        <button
          id="pub-tab-inspect"
          ref="featureTabInspect"
          type="button"
          role="tab"
          class="pub-seg-nav__tab"
          :class="{ 'is-active': activeFeature === 'inspect' }"
          :aria-selected="activeFeature === 'inspect'"
          aria-controls="pub-panel-inspect"
          :tabindex="activeFeature === 'inspect' ? 0 : -1"
          @click="switchFeature('inspect')"
        >
          <ScanSearch aria-hidden="true" />
          <span>{{ t("common.ruleInspector") }}</span>
        </button>
      </nav>

      <div class="pub-content">
        <TabPanelTransition>
          <main
            v-if="activeFeature === 'convert'"
            key="convert"
            id="pub-panel-convert"
            class="pub-workbench"
            role="tabpanel"
            aria-labelledby="pub-tab-convert"
          >
            <el-card shadow="never" class="pub-card pub-sheet">
              <header class="pub-sheet-head">
                <div class="pub-sheet-head__copy">
                  <h1 class="pub-sheet-title">{{ t("converter.onlineSubscriptionConverter") }}</h1>
                  <p class="pub-sheet-desc">
                    {{ t("converter.pasteSubscriptionNodeLinksGenerateShort") }}
                  </p>
                </div>
                <div class="pub-sheet-actions">
                  <el-popover
                    v-model:visible="presetMenuOpen"
                    trigger="click"
                    placement="bottom-end"
                    :width="310"
                    :hide-after="0"
                    role="dialog"
                    :offset="POPUP_OFFSET"
                    popper-class="pub-preset-popper"
                  >
                    <template #reference>
                      <el-button
                        native-type="button"
                        class="pub-util-btn"
                        :icon="Bookmark"
                        :aria-expanded="presetMenuOpen"
                      >
                        <span>{{ t("common.preset") }}</span>
                        <span v-if="localPresets.length > 0" class="pub-util-badge">
                          {{ localPresets.length }}
                        </span>
                      </el-button>
                    </template>
                    <div class="pub-preset-menu">
                      <div class="pub-preset-menu__head">
                        <div class="pub-preset-menu__title-wrap">
                          <strong class="pub-preset-menu__title">{{ t("converter.localPresets") }}</strong>
                          <PubHelp
                            :title="t('converter.localPresets')"
                            :desc="t('converter.storedOnlyBrowserSourceSubscriptionUrls')"
                            :example="t('converter.upMaxPresets', { max: MAX_LOCAL_PRESETS })"
                          />
                        </div>
                      </div>
                      <ul v-if="localPresets.length > 0" class="pub-preset-menu__list">
                        <li
                          v-for="preset in localPresets"
                          :key="preset.id"
                          class="pub-preset-menu__item"
                        >
                          <button
                            type="button"
                            class="pub-preset-menu__apply"
                            @click="applyLocalPreset(preset)"
                          >
                            <span class="pub-preset-menu__name">{{ preset.name }}</span>
                            <span class="pub-preset-menu__meta">{{ targetLabelForKey(preset.options.targetKey) }}</span>
                          </button>
                          <button
                            type="button"
                            class="pub-preset-menu__del"
                            :title="t('converter.deletePreset')"
                            :aria-label="t('converter.deletePreset')"
                            @click.stop="deleteLocalPreset(preset)"
                          >
                            <Trash2 aria-hidden="true" />
                          </button>
                        </li>
                      </ul>
                      <p v-else class="pub-preset-menu__empty">
                        {{ t("converter.noLocalPresetsYet") }}
                      </p>
                      <div class="pub-preset-menu__foot">
                        <el-button
                          native-type="button"
                          type="primary"
                          class="pub-preset-foot-btn"
                          :icon="Plus"
                          @click="openPresetDialog"
                        >
                          {{ localPresets.length > 0 ? t("converter.saveManagePresets") : t("converter.savePreset") }}
                        </el-button>
                      </div>
                    </div>
                  </el-popover>
                  <el-button
                    native-type="button"
                    class="pub-util-btn"
                    :icon="ClipboardPaste"
                    @click="openParse"
                  >
                    {{ t("converter.parseLink") }}
                  </el-button>
                  <el-popover
                    v-model:visible="resetConfirmOpen"
                    :disabled="!canReset"
                    trigger="click"
                    placement="bottom-end"
                    :width="300"
                    :hide-after="0"
                    :title="t('converter.resetCurrentConfiguration')"
                    role="dialog"
                    :offset="POPUP_OFFSET"
                    popper-class="pub-reset-popper"
                    @after-enter="focusResetCancel"
                  >
                    <template #reference>
                      <el-button
                        ref="resetTriggerRef"
                        class="pub-util-btn"
                        :icon="RotateCcw"
                        :disabled="!canReset"
                        :title="t('converter.resetParameters')"
                        :aria-label="t('converter.resetParameters')"
                        native-type="button"
                        @keydown.esc.stop="cancelResetConfirm"
                      >
                        {{ t("common.reset") }}
                      </el-button>
                    </template>
                    <div class="pub-reset-confirm" @keydown.esc.stop.prevent="cancelResetConfirm">
                      <p class="pub-reset-confirm__desc">
                        {{ t("converter.resetHint") }}
                      </p>
                      <div class="pub-reset-confirm__actions">
                        <el-button
                          ref="resetCancelRef"
                          class="pub-reset-confirm__cancel"
                          native-type="button"
                          @click="cancelResetConfirm"
                        >
                          {{ t("common.cancel") }}
                        </el-button>
                        <el-button
                          class="pub-reset-confirm__confirm"
                          native-type="button"
                          @click="confirmReset"
                        >
                          {{ t("common.confirmReset") }}
                        </el-button>
                      </div>
                    </div>
                  </el-popover>
                </div>
              </header>

              <form class="pub-sheet-form" novalidate @submit.prevent="generateRecommended">
                <div class="pub-sheet-body">
                  <div class="pub-field pub-field--source">
                    <div class="pub-label-row">
                      <label class="pub-label" for="source-url">{{ t("common.subscriptionUrl") }}</label>
                      <span class="pub-label-hint">
                        {{ t("converter.oneLinkPerLineSeparateSep", { sep: "|" }) }}
                      </span>
                    </div>
                    <PubTextarea
                      id="source-url"
                      v-model="form.sourceSubUrl"
                      :rows="3"
                      class="pub-source-input"
                      :class="{ 'is-invalid': errors.sourceSubUrl }"
                      :aria-invalid="Boolean(errors.sourceSubUrl)"
                      aria-describedby="source-url-error"
                      :placeholder="t('converter.pasteSubscriptionUrlSingleNodeLink')"
                      spellcheck="false"
                      autocomplete="off"
                    />
                    <el-text
                      v-if="errors.sourceSubUrl"
                      id="source-url-error"
                      type="danger"
                      size="small"
                      class="pub-error"
                    >
                      {{ errors.sourceSubUrl }}
                    </el-text>
                  </div>

                  <div class="pub-primary-grid">
                    <div class="pub-field">
                      <div class="pub-label-row">
                        <label class="pub-label" for="target-type" @click.prevent>{{ t("converter.outputType") }}</label>
                      </div>
                      <div
                        class="pub-select-host"
                        @click.capture="handleTargetSelectClick"
                        @pointerdown.capture="handleTargetSelectPointerDown"
                      >
                        <el-select
                          id="target-type"
                          ref="targetSelectRef"
                          v-model="form.targetKey"
                          class="pub-select"
                          :class="{ 'is-invalid': errors.targetKey, 'is-open': targetMenuOpen }"
                          :aria-invalid="Boolean(errors.targetKey)"
                          fit-input-width
                          :placeholder="t('converter.selectOutputType')"
                          :offset="POPUP_OFFSET"
                          popper-class="pub-select-popper pub-select-popper--target"
                          @visible-change="targetMenuOpen = $event"
                          @change="blurSelectAfterPick(targetSelectRef)"
                        >
                          <template #label="{ label, value }">
                            <span class="pub-target-selected">
                              <span class="pub-target-selected__label">{{ label }}</span>
                              <span v-if="targetTagsForValue(value).length" class="pub-remote-tags">
                                <span
                                  v-for="(tag, tagIndex) in targetTagsForValue(value)"
                                  :key="`${tagIndex}-${tag.text}`"
                                  class="pub-remote-tag"
                                  :style="tagStyle(tag.color)"
                                >
                                  {{ tag.text }}
                                </span>
                              </span>
                            </span>
                          </template>
                          <el-option-group
                            v-for="group in targetGroups"
                            :key="group.key"
                            :label="group.label"
                          >
                            <el-option
                              v-for="option in group.options"
                              :key="option.key"
                              :label="option.label"
                              :value="option.key"
                            >
                              <span class="pub-target-option">
                                <span class="pub-target-option__label">{{ option.label }}</span>
                                <span v-if="isNodeOnlyTarget(option.key)" class="pub-node-only-label">{{ t("converter.nodesOnlyHint") }}</span>
                                <span v-else-if="option.tags?.length" class="pub-remote-tags">
                                  <span
                                    v-for="(tag, tagIndex) in option.tags"
                                    :key="`${tagIndex}-${tag.text}`"
                                    class="pub-remote-tag"
                                    :style="tagStyle(tag.color)"
                                  >
                                    {{ tag.text }}
                                  </span>
                                </span>
                              </span>
                            </el-option>
                          </el-option-group>
                        </el-select>
                      </div>
                      <el-text v-if="errors.targetKey" type="danger" size="small" class="pub-error">
                        {{ errors.targetKey }}
                      </el-text>
                    </div>

                    <div class="pub-field">
                      <div class="pub-label-row">
                        <label class="pub-label" :for="caps.rules ? 'remote-config' : undefined" @click.prevent>{{ t("common.ruleConfig") }}</label>
                        <button
                          v-if="canInspectSelectedRemote"
                          type="button"
                          class="pub-inline-action"
                          :disabled="remoteInspectLoading"
                          :aria-busy="remoteInspectLoading"
                          @click="inspectSelectedRemote"
                        >
                          <RefreshCw v-if="remoteInspectLoading" class="pub-spin" aria-hidden="true" />
                          <ScanSearch v-else aria-hidden="true" />
                          <span>{{ t("converter.inspectRule") }}</span>
                        </button>
                      </div>
                      <div v-if="!caps.rules" class="pub-node-only-notice" role="status">
                        {{ t("converter.nodesOnlyNotice") }}
                      </div>
                      <div
                        v-else
                        class="pub-select-host"
                        @click.capture="handleRemoteSelectClick"
                        @pointerdown.capture="handleRemoteSelectPointerDown"
                      >
                        <el-select
                          id="remote-config"
                          ref="remoteSelectRef"
                          v-model="remoteConfigValue"
                          aria-required="true"
                          :aria-describedby="errors.remoteConfig ? 'remote-config-error' : undefined"
                          class="pub-select"
                          fit-input-width
                          filterable
                          allow-create
                          default-first-option
                          :offset="POPUP_OFFSET"
                          popper-class="pub-select-popper pub-select-popper--remote"
                          :class="{ 'is-invalid': errors.remoteConfig, 'is-open': remoteMenuOpen }"
                          :aria-invalid="Boolean(errors.remoteConfig)"
                          :placeholder="t('common.selectEnterRuleUrl')"
                          @visible-change="remoteMenuOpen = $event"
                          @change="blurSelectAfterPick(remoteSelectRef)"
                        >
                          <template #label="{ label, value }">
                            <span class="pub-remote-selected">
                              <span class="pub-remote-selected__label">{{ label }}</span>
                              <span v-if="remoteTagsForValue(value).length" class="pub-remote-tags">
                                <span
                                  v-for="(tag, tagIndex) in remoteTagsForValue(value)"
                                  :key="`${tagIndex}-${tag.text}`"
                                  class="pub-remote-tag"
                                  :style="tagStyle(tag.color)"
                                >
                                  {{ tag.text }}
                                </span>
                              </span>
                            </span>
                          </template>
                          <el-option
                            v-if="remoteConfigCustom"
                            :label="internalRuleId(remoteConfigCustom) ? t('common.internalRuleReferenceId', { id: internalRuleId(remoteConfigCustom)! }) : remoteConfigCustom"
                            :value="remoteConfigCustom"
                          />
                          <el-option-group
                            v-for="(group, groupIndex) in remoteConfigGroups"
                            :key="`${groupIndex}-${group.label}`"
                            :label="group.label"
                          >
                            <el-option
                              v-for="(item, optionIndex) in group.options"
                              :key="`${optionIndex}-${item.value}`"
                              :label="item.label"
                              :value="item.value"
                            >
                              <span class="pub-remote-option">
                                <span class="pub-remote-option__label">{{ item.label }}</span>
                                <span v-if="item.tags?.length" class="pub-remote-tags">
                                  <span
                                    v-for="(tag, tagIndex) in item.tags"
                                    :key="`${tagIndex}-${tag.text}`"
                                    class="pub-remote-tag"
                                    :style="tagStyle(tag.color)"
                                  >
                                    {{ tag.text }}
                                  </span>
                                </span>
                              </span>
                            </el-option>
                          </el-option-group>
                        </el-select>
                      </div>
                      <el-text v-if="caps.rules && errors.remoteConfig" id="remote-config-error" type="danger" size="small" class="pub-error" role="alert">
                        {{ errors.remoteConfig }}
                      </el-text>
                    </div>
                  </div>

                  <AdvancedOptions
                    v-model:open="advancedOpen"
                    :form="form"
                    :advanced-active-count="advancedActiveCount"
                    :interval-error="errors.interval"
                    :device-id-supported="config.deviceIdSupported"
                    @patch="Object.assign(form, $event)"
                  />

                  <el-alert
                    v-if="serviceNotice"
                    class="pub-note"
                    type="warning"
                    :closable="false"
                    show-icon
                    :title="serviceNotice"
                  />
                </div>

                <footer class="pub-sheet-foot">
                  <p class="pub-sheet-foot__hint">
                    <ShieldCheck aria-hidden="true" />
                    <span v-if="shortLinkAvailable">
                      {{ t("converter.shortLinksHideOriginalUrlDays", { days: config.shortLink.defaultTtlDays }) }}
                      · {{ shortRenewalHint }}
                    </span>
                    <span v-else>
                      {{ t("converter.conversionOptionsOnlyUsedBuildLink") }}
                    </span>
                  </p>
                  <div class="pub-sheet-foot__btns">
                    <el-button
                      native-type="button"
                      class="pub-main-btn pub-main-btn--secondary pub-main-btn--preview"
                      :icon="ScanSearch"
                      :loading="previewLoading"
                      :disabled="!!pending || !config.convertEnabled"
                      :title="mode === 'disabled' ? t('converter.conversionApiDisabledCannotRunPreview') : undefined"
                      @click="runConversion('preview', requestPreview)"
                    >
                      {{ previewLoading ? t("converter.checking") : t("converter.quickCheck") }}
                    </el-button>
                    <el-button
                      native-type="button"
                      class="pub-main-btn pub-main-btn--secondary"
                      :icon="Link2"
                      :loading="pending === 'long'"
                      :disabled="!!pending || !config.convertEnabled"
                      :title="convertBlockedReason || undefined"
                      @click="generateLong"
                    >
                      {{ t("converter.generateSubscriptionUrl") }}
                    </el-button>
                    <el-button
                      type="primary"
                      native-type="submit"
                      class="pub-main-btn pub-main-btn--primary"
                      :icon="Scissors"
                      :loading="creatingShort"
                      :disabled="!!pending || !shortLinkAvailable"
                      :title="shortLinkBlockedReason || undefined"
                    >
                      {{ creatingShort ? t("converter.generating") : t("converter.generateShortLink") }}
                    </el-button>
                  </div>
                </footer>
              </form>
            </el-card>

            <Transition name="pub-result-fade">
              <section
                v-if="previewVisible"
                ref="previewCardRef"
                class="pub-result-wrap pub-preview-wrap"
                :aria-label="t('converter.subscriptionQuickPreview')"
              >
                <el-card
                  shadow="never"
                  class="pub-card pub-result-card pub-preview-card"
                  :class="{
                    'is-ready': !previewLoading && previewResult?.ok,
                    'is-error': !previewLoading && (Boolean(previewError) || previewResult?.ok === false),
                  }"
                >
                  <div class="pub-result-head pub-preview-head">
                    <div class="pub-result-title-wrap pub-preview-title-wrap">
                      <h2>{{ t("converter.subscriptionQuickPreview") }}</h2>
                      <span
                        v-if="!previewLoading && previewResult"
                        class="pub-preview-format-pill"
                      >
                        {{ previewFormatLabel(previewResult.format) }}
                      </span>
                    </div>
                    <div class="pub-preview-head-actions">
                      <span
                        class="pub-result-state"
                        :class="{
                          'is-ready': !previewLoading && previewResult?.ok,
                          'is-error': !previewLoading && (Boolean(previewError) || previewResult?.ok === false),
                          'is-loading': previewLoading,
                        }"
                      >
                        <span class="pub-result-state__dot" aria-hidden="true" />
                        <template v-if="previewLoading">{{ t("converter.checking") }}</template>
                        <template v-else-if="previewError || previewResult?.ok === false">{{ t("publicTools.checkFailed") }}</template>
                        <template v-else>{{ t("converter.upstreamOk") }}</template>
                      </span>
                      <el-button
                        v-if="previewLoading"
                        native-type="button"
                        size="small"
                        class="pub-preview-action-btn"
                        :icon="X"
                        @click="cancelPreview(false)"
                      >
                        {{ t("common.cancel") }}
                      </el-button>
                      <el-button
                        v-else
                        native-type="button"
                        size="small"
                        class="pub-preview-action-btn"
                        :icon="X"
                        :aria-label="t('converter.closePreview')"
                        @click="clearPreview"
                      >
                        {{ t("common.close") }}
                      </el-button>
                    </div>
                  </div>

                  <div v-if="previewLoading" class="pub-preview-loading" role="status">
                    <span class="pub-inspect-placeholder__dot" aria-hidden="true" />
                    <span>{{ t("converter.previewLoadingHint") }}</span>
                  </div>

                  <div v-else-if="previewError" class="pub-preview-error" role="alert">
                    <CircleAlert class="pub-preview-error__icon" aria-hidden="true" />
                    <div class="pub-preview-error__body">
                      <strong>{{ t("converter.unableCompleteSubscriptionCheck") }}</strong>
                      <p>{{ previewError }}</p>
                    </div>
                  </div>

                  <div v-else-if="previewResult" class="pub-preview-body">
                    <el-text v-if="previewStale" type="warning" size="small" class="pub-warn">
                      {{ t("converter.stalePreviewHint") }}
                    </el-text>

                    <div class="pub-preview-metrics">
                      <div class="pub-preview-metric">
                        <span class="pub-preview-metric__label">{{ t("converter.status") }}</span>
                        <strong class="pub-preview-metric__value">
                          {{ previewResult.status ? `HTTP ${previewResult.status}` : t("converter.unreachable") }}
                        </strong>
                      </div>
                      <div class="pub-preview-metric">
                        <span class="pub-preview-metric__label">{{ t("common.nodes") }}</span>
                        <strong class="pub-preview-metric__value">
                          {{ previewResult.nodeCount !== null ? previewResult.nodeCount : "—" }}
                        </strong>
                      </div>
                      <div v-if="previewResult.groupCount !== null" class="pub-preview-metric">
                        <span class="pub-preview-metric__label">{{ t("common.policyGroups") }}</span>
                        <strong class="pub-preview-metric__value">{{ previewResult.groupCount }}</strong>
                      </div>
                      <div v-if="previewResult.ruleCount !== null" class="pub-preview-metric">
                        <span class="pub-preview-metric__label">{{ t("common.routingRules") }}</span>
                        <strong class="pub-preview-metric__value">{{ previewResult.ruleCount }}</strong>
                      </div>
                      <div class="pub-preview-metric">
                        <span class="pub-preview-metric__label">{{ t("common.responseSize") }}</span>
                        <strong class="pub-preview-metric__value">{{ formatPreviewBytes(previewResult.bytes) }}</strong>
                      </div>
                      <div class="pub-preview-metric">
                        <span class="pub-preview-metric__label">{{ t("common.latency") }}</span>
                        <strong class="pub-preview-metric__value">{{ previewResult.elapsedMs }} ms</strong>
                      </div>
                    </div>

                    <div v-if="previewResult.warnings.length > 0" class="pub-preview-warnings" role="status">
                      <div
                        v-for="(warn, idx) in previewResult.warnings"
                        :key="`${warn.code}-${idx}`"
                        class="pub-preview-warning-item"
                        :class="{ 'is-error': !previewResult.ok }"
                      >
                        <TriangleAlert class="pub-preview-warning-item__icon" aria-hidden="true" />
                        <span>{{ resolvePreviewWarning(warn, previewResult.status) }}</span>
                      </div>
                    </div>

                    <div v-if="previewProtocols.length > 0" class="pub-preview-section">
                      <div class="pub-preview-section__head">
                        <span>{{ t("converter.protocolBreakdown") }}</span>
                      </div>
                      <div class="pub-preview-pills">
                        <span
                          v-for="[proto, count] in previewProtocols"
                          :key="proto"
                          class="pub-preview-pill"
                        >
                          <span class="pub-preview-pill__name">{{ proto }}</span>
                          <span class="pub-preview-pill__count">{{ count }}</span>
                        </span>
                      </div>
                    </div>

                    <div v-if="previewResult.sample.length > 0" class="pub-preview-section">
                      <div class="pub-preview-section__head">
                        <span>{{ t("converter.sampleNodesFirstCount", { count: previewResult.sample.length }) }}</span>
                        <span class="pub-preview-section__hint">{{ t("converter.previewPrivacy") }}</span>
                      </div>
                      <ul class="pub-preview-samples">
                        <li
                          v-for="(node, idx) in previewResult.sample"
                          :key="`${idx}-${node.name}`"
                          class="pub-preview-sample-item"
                        >
                          <span class="pub-preview-sample-item__name" :title="node.name">{{ node.name }}</span>
                          <span class="pub-preview-sample-item__proto">{{ node.protocol }}</span>
                        </li>
                      </ul>
                    </div>
                  </div>
                </el-card>
              </section>
            </Transition>

            <Transition name="pub-result-fade">
              <section
                v-if="outputReady"
                ref="resultCardRef"
                class="pub-result-wrap"
                :aria-label="t('converter.conversionResult')"
              >
                <el-card shadow="never" class="pub-card pub-result-card pub-output is-ready">
                  <div class="pub-result-head">
                    <div class="pub-result-title-wrap">
                      <h2>{{ t("converter.conversionResult") }}</h2>
                    </div>
                    <span class="pub-result-state is-ready">
                      <span class="pub-result-state__dot" aria-hidden="true" />
                      {{ t("converter.generated") }}
                    </span>
                  </div>

                  <el-text v-if="mode === 'enabled'" class="pub-hint" size="small" type="info">
                    {{ t("converter.preflightHint") }}
                  </el-text>
                  <div class="pub-output__grid">
                    <div v-if="shortUrl" class="pub-output__item is-active">
                      <div class="pub-output__head">
                        <label class="pub-output__label" for="custom-short-url">
                          {{ t("converter.subscriptionShortLink") }}
                          <span class="pub-recommend-badge">{{ t("common.recommended") }}</span>
                        </label>
                        <span class="pub-output__note">{{ t("converter.hideOriginalSubscriptionUrl") }}</span>
                      </div>
                      <div class="pub-output__control">
                        <output
                          id="custom-short-url"
                          class="pub-output__value"
                          :aria-label="t('converter.subscriptionShortLink')"
                          spellcheck="false"
                        >{{ shortUrl }}</output>
                        <el-button
                          class="pub-copy-btn"
                          :class="{ 'is-copied': isCopied('short') }"
                          :icon="isCopied('short') ? Check : Copy"
                          :aria-label="isCopied('short') ? t('converter.subscriptionShortLinkCopied') : t('converter.copySubscriptionShortLink')"
                          @click="copyText(shortUrl, t('converter.subscriptionShortLink'), 'short')"
                        >
                          {{ isCopied("short") ? t("common.copied") : t("converter.copyShortLink") }}
                        </el-button>
                      </div>
                      <el-text
                        v-if="shortExpiresAt"
                        type="info"
                        size="small"
                        class="pub-output__meta"
                      >
                        {{ t("converter.expiresTime", { time: formatDateTime(shortExpiresAt) }) }} · {{ shortRenewalHint }}
                      </el-text>
                      <el-text v-if="shortStale" type="warning" size="small" class="pub-warn">
                        {{ t("converter.parametersChangedShortLinkStillPoints") }}
                      </el-text>
                    </div>

                    <div v-if="longUrl" class="pub-output__item is-active">
                      <div class="pub-output__head">
                        <label class="pub-output__label" for="custom-sub-url">{{ t("common.subscriptionUrl") }}</label>
                        <span class="pub-output__note">{{ t("converter.fullParameterUrl") }}</span>
                      </div>
                      <div class="pub-output__control">
                        <output
                          id="custom-sub-url"
                          class="pub-output__value"
                          :aria-label="t('common.subscriptionUrl')"
                          spellcheck="false"
                        >{{ longUrl }}</output>
                        <el-button
                          class="pub-copy-btn"
                          :class="{ 'is-copied': isCopied('long') }"
                          :icon="isCopied('long') ? Check : Copy"
                          :aria-label="isCopied('long') ? t('common.subscriptionUrlCopied') : t('common.copySubscriptionUrl')"
                          @click="copyText(longUrl, t('common.subscriptionUrl'), 'long')"
                        >
                          {{ isCopied("long") ? t("common.copied") : t("common.copyLink") }}
                        </el-button>
                      </div>
                      <el-text v-if="longStale" type="warning" size="small" class="pub-warn">
                        {{ t("converter.parametersChangedGenerateAgain") }}
                      </el-text>
                    </div>

                    <div v-if="quickImportItems.length > 0" class="pub-quick-import">
                      <div class="pub-quick-import__main">
                        <div class="pub-quick-import__head">
                          <span class="pub-quick-import__title">
                            <Smartphone class="pub-quick-import__icon" aria-hidden="true" />
                            <span>{{ quickImportItems.length === 1 ? t("converter.manualImport") : t("common.oneClickImport") }}</span>
                          </span>
                          <div class="pub-quick-import__head-right">
                            <span class="pub-quick-import__source" :class="{ 'is-short': Boolean(shortUrl) }">
                              {{ shortUrl ? t("converter.usingShortLink") : t("converter.usingFullUrl") }}
                            </span>
                            <button
                              v-if="quickImportItems.length > 1"
                              type="button"
                              class="pub-inline-action pub-guide-trigger"
                              aria-haspopup="dialog"
                              @click="openImportGuide()"
                            >
                              <BookOpen aria-hidden="true" />
                              <span>{{ t("converter.manualImport") }}</span>
                            </button>
                          </div>
                        </div>
                        <div class="pub-quick-import__grid">
                          <button
                            v-for="item in quickImportItems"
                            :key="item.key"
                            type="button"
                            :disabled="!!pending"
                            class="pub-import-btn"
                            :class="{ 'is-matched': item.matched }"
                            @click="handleQuickImportClick(item)"
                          >
                            <ExternalLink v-if="item.external" class="pub-import-btn__icon" aria-hidden="true" />
                            <FileInput v-else class="pub-import-btn__icon" aria-hidden="true" />
                            <span>{{ item.label }}</span>
                          </button>
                        </div>
                        <p class="pub-quick-import__hint">
                          {{
                            quickImportItems.length === 1 ? t("converter.manualSubscriptionHint") : shortUrl
                              ? t("converter.bothQrCodeOneClickImport")
                              : shortLinkAvailable
                                ? t("converter.clickLaunchLocalClientConvertShort")
                                : t("converter.clickLaunchLocalClientImport")
                          }}
                        </p>
                      </div>

                      <div class="pub-quick-import__qr">
                        <template v-if="qrData">
                          <div class="pub-qr-frame">
                            <svg
                              :viewBox="`0 0 ${qrData.size} ${qrData.size}`"
                              class="pub-qr-svg"
                              shape-rendering="crispEdges"
                              role="img"
                              :aria-label="t('common.subscriptionQrCode')"
                            >
                              <rect width="100%" height="100%" fill="#ffffff" />
                              <path :d="qrData.path" fill="#0b1220" />
                            </svg>
                          </div>
                          <span class="pub-quick-import__qr-caption">{{ t("common.scanSubscribe") }}</span>
                        </template>
                        <div v-else class="pub-qr-fallback">
                          <QrCode class="pub-qr-fallback__icon" aria-hidden="true" />
                          <span class="pub-qr-fallback__text">{{ t("converter.urlTooLongQrConvertShort") }}</span>
                          <button
                            v-if="shortLinkAvailable && !creatingShort"
                            :disabled="!!pending"
                            type="button"
                            class="pub-inline-action"
                            @click="generateShort"
                          >
                            <Scissors aria-hidden="true" />
                            <span>{{ t("converter.convertShortLink") }}</span>
                          </button>
                        </div>
                      </div>
                    </div>

                    <div v-if="longUrl && !shortUrl && shortLinkAvailable && !creatingShort && Boolean(qrData)" class="pub-output__alt">
                      <span>{{ t("converter.wantHideOriginalSubscriptionUrl") }}</span>
                      <button
                        type="button"
                        class="pub-inline-action"
                        :disabled="!!pending"
                        @click="generateShort"
                      >
                        <Scissors aria-hidden="true" />
                        <span>{{ creatingShort ? t("converter.generating") : t("converter.convertShortLink") }}</span>
                      </button>
                    </div>
                  </div>
                </el-card>
              </section>
            </Transition>

            <section
              v-if="recentRecords.length > 0"
              class="pub-result-wrap pub-recent-wrap"
              :aria-label="t('converter.recentLinks')"
            >
              <el-card shadow="never" class="pub-card pub-result-card pub-recent-card">
                <div class="pub-result-head pub-recent-head">
                  <div class="pub-result-title-wrap pub-recent-title-wrap">
                    <h2>
                      <Clock class="pub-recent-head__icon" aria-hidden="true" />
                      <span>{{ t("converter.recentLinks") }}</span>
                    </h2>
                    <span class="pub-recent-scope">{{ t("converter.recentPrivacy") }}</span>
                  </div>
                  <el-button
                    native-type="button"
                    size="small"
                    class="pub-preview-action-btn"
                    :icon="Trash2"
                    @click="clearRecentRecords"
                  >
                    {{ t("common.clear") }}
                  </el-button>
                </div>

                <ul class="pub-recent-list">
                  <li
                    v-for="item in recentRecords"
                    :key="item.id"
                    class="pub-recent-item"
                  >
                    <div class="pub-recent-item__main">
                      <div class="pub-recent-item__meta">
                        <span class="pub-recent-item__target">{{ targetLabelForKey(item.targetKey) }}</span>
                        <span v-if="item.nodeCount !== null" class="pub-recent-item__nodes">
                          {{ t("common.countNodes", { count: item.nodeCount }) }}
                        </span>
                        <span class="pub-recent-item__time">{{ formatDateTime(item.createdAt) }}</span>
                      </div>
                      <output class="pub-recent-item__url" spellcheck="false">{{ item.shortUrl }}</output>
                    </div>
                    <div class="pub-recent-item__actions">
                      <el-button
                        native-type="button"
                        size="small"
                        class="pub-copy-btn pub-recent-btn"
                        :class="{ 'is-copied': isCopied(`recent-${item.id}`) }"
                        :icon="isCopied(`recent-${item.id}`) ? Check : Copy"
                        @click="copyText(item.shortUrl, t('converter.subscriptionShortLink'), `recent-${item.id}`)"
                      >
                        {{ isCopied(`recent-${item.id}`) ? t("common.copied") : t("common.copy") }}
                      </el-button>
                      <a
                        :href="item.shortUrl"
                        target="_blank"
                        rel="noopener noreferrer"
                        class="pub-recent-open-link"
                      >
                        <ExternalLink aria-hidden="true" />
                        <span>{{ t("converter.open") }}</span>
                      </a>
                      <button
                        type="button"
                        class="pub-recent-del-btn"
                        :title="t('converter.deleteRecord')"
                        :aria-label="t('converter.deleteRecord')"
                        @click="deleteRecentRecord(item.id)"
                      >
                        <Trash2 aria-hidden="true" />
                        <span>{{ t("converter.deleteRecord") }}</span>
                      </button>
                    </div>
                  </li>
                </ul>
              </el-card>
            </section>
          </main>

          <section
            v-else
            key="inspect"
            id="pub-panel-inspect"
            class="pub-workbench"
            role="tabpanel"
            aria-labelledby="pub-tab-inspect"
          >
            <RuleInspectSection
              v-model:selected-key="lastInspectKey"
              v-model:last-report="lastInspectReport"
              @notify="notify"
            />
          </section>
        </TabPanelTransition>
      </div>

      <footer class="pub-footer" :aria-label="t('converter.siteInformation')">
        <span v-if="versionProvider" class="pub-footer__copyright">© {{ currentYear }} {{ versionProvider }}</span>
        <span v-if="versionProvider && serviceVersion" class="pub-footer__sep" aria-hidden="true">·</span>
        <span v-if="serviceVersion" class="pub-footer__version">{{ serviceVersion }}</span>
        <span v-if="versionProvider || serviceVersion" class="pub-footer__sep" aria-hidden="true">·</span>
        <button
          type="button"
          class="pub-footer__safety"
          aria-haspopup="dialog"
          @click="safetyNoticeOpen = true"
        >
          <ShieldAlert aria-hidden="true" />
          <span>{{ t("converter.safetyUsageNotice") }}</span>
        </button>
      </footer>
    </div>

    <el-dialog
      v-model="parseOpen"
      class="pub-dialog"
      width="560px"
      align-center
      :title="t('converter.parseLink')"
    >
      <p class="pub-dialog-desc">
        {{ t("converter.pasteFullSubscriptionConversionUrlFill") }}
      </p>
      <label class="pub-field-label" for="parse-input">{{ t("converter.fullSubscriptionUrl") }}</label>
      <PubTextarea
        id="parse-input"
        v-model="parseInput"
        :rows="7"
        class="pub-mono"
        placeholder="https://sub.example.com/sub?target=clash&url=..."
        spellcheck="false"
        autocomplete="off"
      />
      <el-text v-if="parseError" type="danger" size="small" class="pub-error" role="alert">
        {{ parseError }}
      </el-text>
      <el-text type="info" size="small" class="pub-hint">
        {{ t("converter.shortLinksDCodeCannotParsed") }}
      </el-text>
      <template #footer>
        <el-button @click="closeParse()">{{ t("common.cancel") }}</el-button>
        <el-button
          type="primary"
          :icon="ClipboardPaste"
          :disabled="!parseInput.trim()"
          @click="confirmParse"
        >
          {{ t("converter.parseFill") }}
        </el-button>
      </template>
    </el-dialog>

    <el-dialog
      v-model="safetyNoticeOpen"
      class="pub-dialog pub-safety-dialog"
      width="480px"
      align-center
      :title="t('converter.safetyUsageNotice')"
    >
      <div class="pub-safety-hero" role="note">
        <span class="pub-safety-hero__badge" aria-hidden="true">
          <ShieldAlert />
        </span>
        <div class="pub-safety-hero__copy">
          <p class="pub-safety-hero__title">
            {{ t("converter.privacyNotice") }}
          </p>
          <p class="pub-safety-hero__sub">
            {{ t("converter.makeSureTrustSiteBeforeSubmitting") }}
          </p>
        </div>
      </div>

      <ul class="pub-safety-list">
        <li class="pub-safety-item">
          <span class="pub-safety-item__icon is-info" aria-hidden="true">
            <Server />
          </span>
          <div class="pub-safety-item__body">
            <p class="pub-safety-item__title">{{ t("converter.processedViaServer") }}</p>
            <p class="pub-safety-item__desc">
              {{ t("converter.subscriptionUrlsNodeConfigsPassThrough") }}
            </p>
          </div>
        </li>
        <li class="pub-safety-item">
          <span class="pub-safety-item__icon is-warn" aria-hidden="true">
            <ShieldAlert />
          </span>
          <div class="pub-safety-item__body">
            <p class="pub-safety-item__title">{{ t("converter.trustedServices") }}</p>
            <p class="pub-safety-item__desc">
              {{ t("converter.useOnlyServicesFullyTrustSelf") }}
            </p>
          </div>
        </li>
        <li class="pub-safety-item">
          <span class="pub-safety-item__icon is-ok" aria-hidden="true">
            <ShieldCheck />
          </span>
          <div class="pub-safety-item__body">
            <p class="pub-safety-item__title">{{ t("converter.tipsReduceExposure") }}</p>
            <p class="pub-safety-item__desc">
              {{ t("converter.preferShortLinksSharingHideOriginal") }}
            </p>
          </div>
        </li>
      </ul>

      <template #footer>
        <el-button type="primary" class="pub-safety-confirm" @click="safetyNoticeOpen = false">
          {{ t("converter.iUnderstand") }}
        </el-button>
      </template>
    </el-dialog>

    <el-dialog
      v-model="presetDialogOpen"
      class="pub-dialog pub-preset-dialog"
      width="520px"
      align-center
    >
      <template #header="{ titleId, titleClass }">
        <div class="pub-preset-dialog__title-row">
          <span :id="titleId" :class="titleClass">{{ t("converter.manageLocalPresets") }}</span>
          <PubHelp
            :title="t('converter.localPresets')"
            :desc="t('converter.storedOnlyBrowserNeverUploadedSource')"
            :example="t('converter.upMaxPresets', { max: MAX_LOCAL_PRESETS })"
          />
        </div>
      </template>

      <div class="pub-preset-save-row">
        <label class="pub-field-label" for="preset-name-input">{{ t("converter.saveCurrentFormOptions") }}</label>
        <div class="pub-preset-save-control">
          <input
            id="preset-name-input"
            v-model="presetNameInput"
            type="text"
            maxlength="48"
            class="pub-native-input"
            :placeholder="t('converter.enterNameEGDailyClash')"
            autocomplete="off"
            @input="presetNameError = ''"
            @keydown.enter.prevent="saveCurrentPreset"
          />
          <el-button
            type="primary"
            native-type="button"
            class="pub-preset-save-btn"
            :icon="Plus"
            :disabled="!presetNameInput.trim()"
            @click="saveCurrentPreset"
          >
            {{ t("common.save") }}
          </el-button>
        </div>
        <el-text v-if="presetNameError" type="danger" size="small" class="pub-error" role="alert">
          {{ presetNameError }}
        </el-text>
      </div>

      <div class="pub-preset-manage-head">
        <span>{{ t("converter.savedPresetsCountMax", { count: localPresets.length, max: MAX_LOCAL_PRESETS }) }}</span>
        <button
          v-if="localPresets.length > 0"
          type="button"
          class="pub-inline-action"
          @click="clearAllPresets"
        >
          {{ t("converter.clearAll") }}
        </button>
      </div>

      <ul v-if="localPresets.length > 0" class="pub-preset-manage-list">
        <li v-for="preset in localPresets" :key="preset.id" class="pub-preset-manage-item">
          <div class="pub-preset-manage-item__info">
            <strong>{{ preset.name }}</strong>
            <span>{{ targetLabelForKey(preset.options.targetKey) }} · {{ formatDateTime(preset.updatedAt) }}</span>
          </div>
          <div class="pub-preset-manage-item__actions">
            <el-button native-type="button" class="pub-preset-item-btn" @click="applyLocalPreset(preset)">
              {{ t("common.apply") }}
            </el-button>
            <el-button
              native-type="button"
              class="pub-preset-item-btn pub-preset-item-btn--icon"
              :icon="Trash2"
              :aria-label="t('converter.deletePreset')"
              @click="deleteLocalPreset(preset)"
            />
          </div>
        </li>
      </ul>
      <p v-else class="pub-preset-menu__empty">
        {{ t("converter.noLocalPresetsYet") }}
      </p>

      <template #footer>
        <el-button class="pub-preset-close-btn" @click="presetDialogOpen = false">{{ t("common.close") }}</el-button>
      </template>
    </el-dialog>

    <PubImportGuide
      v-model:open="importGuideOpen"
      :url="activeImportUrl"
      :initial-client="importGuideClient"
      @notify="notify"
    />

    <RuleInspectReportDialog
      v-if="remoteInspectMounted"
      v-model:open="remoteInspectOpen"
      :report="remoteInspectReport"
      variant="public"
    />
  </div>
</template>
