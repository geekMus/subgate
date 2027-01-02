<script setup lang="ts">
import { isEnglish, t } from "@shared/i18n";
import type {
  AuthState,
  BackendListResponse,
  BlacklistInput,
  BlacklistType,
  CacheStats,
  DashboardStats,
  RequestLogRecord,
  SubscriptionInsight,
  VersionCheckResponse,
  VersionNotesMode,
} from "@shared/types";
import {
  Activity,
  ArrowLeftRight,
  ArrowRight,
  Boxes,
  ChevronRight,
  Cog,
  Gauge,
  Globe,
  Layers,
  LayoutDashboard,
  LibraryBig,
  Link2,
  ListFilter,
  Loader2,
  LogOut,
  Menu,
  Megaphone,
  Network,
  RefreshCw,
  Rss,
  ScrollText,
  Server,
  Shield,
  ShieldAlert,
  ShieldBan,
  ShieldCheck,
  Sparkles,
  Wrench,
  X,
  Zap,
} from "lucide-vue-next";
import { ElMessage } from "element-plus/es/components/message/index";
import type { Component } from "vue";
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from "vue";
import { api } from "./api";
import { applyBranding, branding } from "./branding";
import { useSelfUpdate } from "./composables/useSelfUpdate";
import { formatVersionLabel, installProjectAttribution } from "./project";
import BlacklistView from "./components/BlacklistView.vue";
import LogDetailDialog from "./components/LogDetailDialog.vue";
import LoginView from "./components/LoginView.vue";
import SubscriptionDetailDialog from "./components/SubscriptionDetailDialog.vue";
import OverviewView from "./components/OverviewView.vue";
import QuickBanModal from "./components/QuickBanModal.vue";
import BrandMark from "./components/ui/BrandMark.vue";
import UiPageLoading from "./components/ui/UiPageLoading.vue";
import UiScrollArea from "./components/ui/UiScrollArea.vue";
import UiButton from "./components/ui/UiButton.vue";
import ConfirmDialog from "./components/ui/ConfirmDialog.vue";
import LocaleToggle from "./components/ui/LocaleToggle.vue";
import TabPanelTransition from "./components/ui/TabPanelTransition.vue";
import ThemeToggle from "./components/ui/ThemeToggle.vue";
import ReleaseNotesDialog from "./components/ReleaseNotesDialog.vue";
import VersionDialog from "./components/VersionDialog.vue";

// 非首屏页面按需加载，减小登录后首屏脚本与内存占用。
function lazyView(loader: () => Promise<{ default: Component }>) {
  return defineAsyncComponent({
    loader,
    loadingComponent: UiPageLoading,
    delay: 120,
  });
}

const LogsView = lazyView(() => import("./components/LogsView.vue"));
const ShortLinksView = lazyView(() => import("./components/ShortLinksView.vue"));
const NodeMaskView = lazyView(() => import("./components/NodeMaskView.vue"));
const SubscriptionsView = lazyView(() => import("./components/SubscriptionsView.vue"));
const AggregateSourcesView = lazyView(() => import("./components/AggregateSourcesView.vue"));
const AggregateProfilesView = lazyView(() => import("./components/AggregateProfilesView.vue"));
const BackendsView = lazyView(() => import("./components/BackendsView.vue"));
const ConvertersView = lazyView(() => import("./components/ConvertersView.vue"));
const NetworkView = lazyView(() => import("./components/NetworkView.vue"));
const PublicPageView = lazyView(() => import("./components/PublicPageView.vue"));
const SettingsView = lazyView(() => import("./components/SettingsView.vue"));
const RuleManagerView = lazyView(() => import("./components/RuleManagerView.vue"));
const SystemView = lazyView(() => import("./components/SystemView.vue"));

type TabKey =
  | "overview"
  | "logs"
  | "shortlinks"
  | "nodemask"
  | "blacklist"
  | "subscriptions"
  | "sources"
  | "aggregates"
  | "backends"
  | "converters"
  | "rules"
  | "public"
  | "network"
  | "settings"
  | "system";

interface NavItem {
  key: TabKey;
  label: string;
  group: string;
  icon: typeof LayoutDashboard;
}

interface NavGroup {
  label: string;
  icon: typeof LayoutDashboard;
  items: NavItem[];
}

const NAV_ITEMS = computed<NavItem[]>(() => [
  { key: "overview", label: t("admin.overview"), group: t("shell.monitoring"), icon: LayoutDashboard },
  { key: "logs", label: t("admin.requestLogs"), group: t("shell.monitoring"), icon: ScrollText },
  { key: "subscriptions", label: t("admin.subscriptionInsights"), group: t("admin.subscriptions"), icon: Gauge },
  { key: "sources", label: t("admin.sources"), group: t("admin.subscriptions"), icon: Rss },
  { key: "aggregates", label: t("admin.aggregateGroups"), group: t("admin.subscriptions"), icon: Layers },
  { key: "backends", label: t("admin.backendPool"), group: t("shell.conversion"), icon: Server },
  { key: "converters", label: t("shell.managedConverters"), group: t("shell.conversion"), icon: Boxes },
  { key: "rules", label: t("shell.ruleManagement"), group: t("shell.conversion"), icon: ListFilter },
  { key: "settings", label: t("shell.protectionLogs"), group: t("shell.security"), icon: Zap },
  { key: "blacklist", label: t("shell.blacklist"), group: t("shell.security"), icon: ShieldBan },
  { key: "nodemask", label: t("shell.nodeMasking"), group: t("shell.security"), icon: ShieldCheck },
  { key: "network", label: t("shell.networkSettings"), group: t("shell.system"), icon: Network },
  { key: "public", label: t("shell.publicServiceSettings"), group: t("shell.system"), icon: Globe },
  { key: "shortlinks", label: t("shell.shortLinks"), group: t("shell.system"), icon: Link2 },
  { key: "system", label: t("shell.securityMaintenance"), group: t("shell.system"), icon: Wrench },
]);

const NAV_GROUPS = computed<NavGroup[]>(() => {
  const icons: Record<string, typeof LayoutDashboard> = {
    [t("shell.monitoring")]: Activity,
    [t("admin.subscriptions")]: LibraryBig,
    [t("shell.conversion")]: ArrowLeftRight,
    [t("shell.security")]: Shield,
    [t("shell.system")]: Cog,
  };
  const groups: NavGroup[] = [];
  for (const item of NAV_ITEMS.value) {
    const last = groups[groups.length - 1];
    if (last && last.label === item.group) last.items.push(item);
    else groups.push({ label: item.group, icon: icons[item.group] ?? LayoutDashboard, items: [item] });
  }
  return groups;
});

const TAB_KEYS: TabKey[] = [
  "overview",
  "logs",
  "subscriptions",
  "sources",
  "aggregates",
  "backends",
  "converters",
  "rules",
  "settings",
  "blacklist",
  "nodemask",
  "public",
  "network",
  "shortlinks",
  "system",
];

function readTabFromHash(): TabKey {
  const key = window.location.hash.replace(/^#\/?/, "");
  return TAB_KEYS.includes(key as TabKey) ? (key as TabKey) : "overview";
}

const activeTab = ref<TabKey>(readTabFromHash());
const pendingRuleFork = ref<import("./components/rule-manager/ruleStudio").RuleForkPayload | null>(null);

function handleForkRule(payload: import("./components/rule-manager/ruleStudio").RuleForkPayload) {
  pendingRuleFork.value = payload;
  selectTab("rules");
}
const mainRef = ref<InstanceType<typeof UiScrollArea> | null>(null);

watch(activeTab, (tab) => {
  mainRef.value?.scrollToTop();
  const nextHash = `#${tab}`;
  if (window.location.hash !== nextHash) {
    window.history.replaceState(null, "", `${window.location.pathname}${window.location.search}${nextHash}`);
  }
});
const checkingAuth = ref(true);
const authenticated = ref(false);
const authRequired = ref(false);
const usingDefaultPassword = ref(false);
const appVersion = ref("");
const versionDialogOpen = ref(false);
const releaseNotesOpen = ref(false);
const releaseNotesMode = ref<VersionNotesMode | null>(null);
const lastUpgradedFrom = ref<string | null>(null);
const upgradeBannerDismissed = ref(false);
const versionCheckLoading = ref(false);
const versionCheckInfo = ref<VersionCheckResponse | null>(null);
const selfUpdate = useSelfUpdate();

const stats = ref<DashboardStats | null>(null);
const overviewHours = ref(24);
const pool = ref<BackendListResponse | null>(null);
const cacheStats = ref<CacheStats | null>(null);
const loadingOverview = ref(false);
const workspaceBooting = ref(false);
let overviewRefreshing = false;
let overviewRefreshPending: boolean | null = null;
let overviewTimer: ReturnType<typeof setInterval> | null = null;
const BACKGROUND_REFRESH_MS = 15000;

function autoRefreshAllowed() {
  return (
    authenticated.value &&
    !document.hidden &&
    (activeTab.value === "overview" || activeTab.value === "backends")
  );
}

function startBackgroundRefresh() {
  stopBackgroundRefresh();
  overviewTimer = setInterval(() => {
    if (!autoRefreshAllowed()) return;
    void refreshOverview(true);
  }, BACKGROUND_REFRESH_MS);
}

function stopBackgroundRefresh() {
  if (overviewTimer) {
    clearInterval(overviewTimer);
    overviewTimer = null;
  }
}

function handleVisibilityChange() {
  if (!document.hidden && autoRefreshAllowed()) void refreshOverview(true);
}

const logPreset = ref<{ ip?: string; domain?: string; subId?: string; target?: string } | null>(null);
const logDetail = ref<{ open: boolean; log: RequestLogRecord | null; id: number | null }>({
  open: false,
  log: null,
  id: null,
});
const subscriptionDetail = ref<{ open: boolean; item: SubscriptionInsight | null; key: string | null }>({
  open: false,
  item: null,
  key: null,
});
const blacklistRef = ref<InstanceType<typeof BlacklistView> | null>(null);
const publicFocusSection = ref<"" | "shortlink" | "services" | "base-url">("");

const banModal = ref<{
  open: boolean;
  type: BlacklistType;
  pattern: string;
  reason: string;
}>({ open: false, type: "ip", pattern: "", reason: "" });
const banSubmitting = ref(false);
const banError = ref("");

function notify(message: string, tone: "ok" | "err" | "warn" = "ok") {
  ElMessage({
    message,
    type: tone === "err" ? "error" : tone === "warn" ? "warning" : "success",
    duration: tone === "err" ? 5000 : tone === "warn" ? 4500 : 3200,
    showClose: true,
    grouping: true,
    customClass: "st-el-message",
  });
}

// Unsaved-change guard: views with saveable drafts report their dirty state here.
const dirtyByTab = reactive<Partial<Record<TabKey, boolean>>>({});
const dirtyCountByTab = reactive<Partial<Record<TabKey, number>>>({});
const pendingLeave = shallowRef<(() => void) | null>(null);
const activeDirty = computed(() => Boolean(dirtyByTab[activeTab.value]));
const activeDirtyCount = computed(() => dirtyCountByTab[activeTab.value] ?? 0);

const drawerOpen = ref(false);
const currentNav = computed(
  () => NAV_ITEMS.value.find((item) => item.key === activeTab.value) ?? NAV_ITEMS.value[0]!,
);
const versionLabel = computed(() => formatVersionLabel(appVersion.value));

let attributionVersion = "";

function applyVersion(version: string | undefined) {
  const next = (version ?? "").trim();
  if (next) appVersion.value = next;
  if (appVersion.value && appVersion.value !== attributionVersion) {
    attributionVersion = appVersion.value;
    installProjectAttribution(appVersion.value);
  }
}

const hasVersionUpdate = computed(() => Boolean(versionCheckInfo.value?.updateAvailable));
const upgradedFromVersion = computed(() => {
  if (!authenticated.value || upgradeBannerDismissed.value) return "";
  return versionCheckInfo.value?.upgradedFrom?.trim() || "";
});
const showUpgradeBanner = computed(() =>
  Boolean(upgradedFromVersion.value && appVersion.value),
);

function dismissUpgradeNotice() {
  upgradeBannerDismissed.value = true;
  if (versionCheckInfo.value?.upgradedFrom) {
    versionCheckInfo.value = { ...versionCheckInfo.value, upgradedFrom: null };
  }
  void api.ackWhatsNew().catch(() => {
    // 静默忽略确认失败，不打断用户当前操作
  });
}

function openWhatsNewFromBanner() {
  lastUpgradedFrom.value = upgradedFromVersion.value || lastUpgradedFrom.value;
  releaseNotesMode.value = "since_last";
  releaseNotesOpen.value = true;
  dismissUpgradeNotice();
  ensureVersionCheck();
}

function openChangelogDialog(mode: VersionNotesMode) {
  releaseNotesMode.value = mode;
  releaseNotesOpen.value = true;
}

selfUpdate.configureHooks({
  onNotify: (msg, tone) => notify(msg, tone),
  onCommitted: () => {
    void handleVersionRefresh();
  },
  getLatestVersion: () => versionCheckInfo.value?.latest ?? null,
});

function handleReleaseNotesOpenChange(open: boolean) {
  releaseNotesOpen.value = open;
  if (!open) {
    releaseNotesMode.value = null;
  }
}

async function refreshVersionCheck() {
  if (versionCheckLoading.value) return;
  versionCheckLoading.value = true;
  try {
    const info = await api.checkVersion();
    versionCheckInfo.value = info;
    if (info?.current) {
      applyVersion(info.current);
    }
  } catch (err) {
    versionCheckInfo.value = {
      ok: false,
      current: appVersion.value,
      latest: null,
      updateAvailable: false,
      checkedAt: Date.now(),
      repoUrl: "https://github.com/geekMus/subgate",
      image: "ghcr.io/geekmus/subgate",
      imageUrl: "https://github.com/geekMus/subgate/pkgs/container/subgate",
      source: "ghcr",
      error: err instanceof Error ? err.message : t("common.unknownError"),
    };
  } finally {
    versionCheckLoading.value = false;
  }
}

let versionRefreshInFlight: Promise<void> | null = null;

async function handleVersionRefresh() {
  if (versionRefreshInFlight) return versionRefreshInFlight;
  versionRefreshInFlight = (async () => {
    try {
      const state = await api.me();
      authenticated.value = state.authenticated;
      authRequired.value = state.authRequired;
      usingDefaultPassword.value = state.authenticated && Boolean(state.usingDefaultPassword);
      applyVersion(state.version);
      applyBranding(state);
    } catch {
      // 网络短暂抖动时继续尝试版本检查，由 checkVersion 结果兜底同步当前版本
    }
    await refreshVersionCheck();
  })().finally(() => {
    versionRefreshInFlight = null;
  });
  return versionRefreshInFlight;
}

function ensureVersionCheck() {
  if (versionCheckInfo.value || versionCheckLoading.value) return;
  void refreshVersionCheck();
}

function openVersionDialog() {
  versionDialogOpen.value = true;
  ensureVersionCheck();
}

function handleVersionDialogOpenChange(open: boolean) {
  versionDialogOpen.value = open;
}

function handleDirtyChange(tab: TabKey, dirty: boolean, count = 0) {
  dirtyByTab[tab] = dirty;
  dirtyCountByTab[tab] = dirty ? count : 0;
}

function dirtyHandler(tab: TabKey) {
  return (dirty: boolean, count = 0) => handleDirtyChange(tab, dirty, count);
}

function requestLeave(action: () => void) {
  if (activeDirty.value) {
    pendingLeave.value = action;
    return;
  }
  action();
}

function confirmLeave() {
  const action = pendingLeave.value;
  pendingLeave.value = null;
  if (!action) return;
  dirtyByTab[activeTab.value] = false;
  dirtyCountByTab[activeTab.value] = 0;
  action();
}

function refreshOnEnter(key: TabKey) {
  if (key === "overview" || key === "backends") void refreshOverview();
}

function handleNavSelect(key: string) {
  selectTab(key as TabKey);
}

function selectTab(key: TabKey, after?: () => void) {
  drawerOpen.value = false;
  if (key === activeTab.value) {
    refreshOnEnter(key);
    after?.();
    return;
  }
  requestLeave(() => {
    activeTab.value = key;
    refreshOnEnter(key);
    after?.();
  });
}

function scrollToPasswordSection() {
  const deadline = Date.now() + 2000;
  const attempt = () => {
    const section = document.getElementById("system-account");
    if (section) {
      section.scrollIntoView({ block: "start", behavior: "smooth" });
    } else if (Date.now() < deadline) {
      window.setTimeout(attempt, 60);
    }
  };
  void nextTick(attempt);
}

function goChangePassword() {
  selectTab("system", scrollToPasswordSection);
}

function openPublicSettings(section: "services" | "shortlink" | "base-url" = "services") {
  selectTab("public", () => {
    publicFocusSection.value = section;
  });
}

function handleBeforeUnload(event: BeforeUnloadEvent) {
  if (!activeDirty.value) return;
  event.preventDefault();
  event.returnValue = "";
}

function hasOpenOverlay(): boolean {
  return [...document.querySelectorAll<HTMLElement>(".el-overlay")].some((el) => {
    const style = window.getComputedStyle(el);
    const rect = el.getBoundingClientRect();
    return style.display !== "none" && style.visibility !== "hidden" && rect.width > 0 && rect.height > 0;
  });
}

function handleDocumentKeydown(event: KeyboardEvent) {
  if (event.key !== "Escape" || !drawerOpen.value) return;
  if (hasOpenOverlay()) return;
  drawerOpen.value = false;
}

async function refreshOverview(silent = false) {
  if (overviewRefreshing) {
    overviewRefreshPending =
      overviewRefreshPending === false || !silent ? false : overviewRefreshPending ?? true;
    return;
  }
  overviewRefreshing = true;
  if (!silent) loadingOverview.value = true;
  try {
    const [s, b, c] = await Promise.all([
      api.stats(overviewHours.value),
      api.backends(),
      api.getCache().catch(() => null),
    ]);
    stats.value = s;
    pool.value = b;
    if (c) cacheStats.value = c;
  } catch (err) {
    if (!silent) {
      notify(
        t("shell.failedLoadOverviewReason", {
          reason: err instanceof Error ? err.message : t("common.unknownError"),
        }),
        "err",
      );
    }
  } finally {
    overviewRefreshing = false;
    if (!silent) loadingOverview.value = false;
    const pending = overviewRefreshPending;
    overviewRefreshPending = null;
    if (pending !== null) void refreshOverview(pending);
  }
}

function changeOverviewHours(hours: number) {
  if (overviewHours.value === hours) return;
  overviewHours.value = hours;
  void refreshOverview();
}

async function checkAuth() {
  checkingAuth.value = true;
  try {
    const state = await api.me();
    authenticated.value = state.authenticated;
    authRequired.value = state.authRequired;
    usingDefaultPassword.value = state.authenticated && Boolean(state.usingDefaultPassword);
    applyVersion(state.version);
    applyBranding(state);
    if (state.authenticated) {
      ensureVersionCheck();
      void selfUpdate.syncOnBoot();
      await refreshOverview();
      startBackgroundRefresh();
    }
  } catch {
    authenticated.value = false;
    usingDefaultPassword.value = false;
  } finally {
    checkingAuth.value = false;
  }
}

async function handleAuthenticated(state?: AuthState) {
  if (state) {
    applyVersion(state.version);
    applyBranding(state);
  }
  usingDefaultPassword.value = Boolean(state?.usingDefaultPassword);
  authenticated.value = true;
  authRequired.value = true;
  workspaceBooting.value = true;
  ensureVersionCheck();
  void selfUpdate.syncOnBoot();
  try {
    await refreshOverview();
    startBackgroundRefresh();
  } finally {
    workspaceBooting.value = false;
  }
}

async function performLogout() {
  stopBackgroundRefresh();
  selfUpdate.resetOnLogout();
  await api.logout().catch(() => {});
  authenticated.value = false;
  usingDefaultPassword.value = false;
  workspaceBooting.value = false;
  drawerOpen.value = false;
  activeTab.value = "overview";
  dirtyByTab.overview = false;
  dirtyByTab.backends = false;
  dirtyByTab.settings = false;
  dirtyByTab.converters = false;
  dirtyByTab.public = false;
  dirtyByTab.network = false;
  stats.value = null;
  pool.value = null;
  cacheStats.value = null;
}

function handleLogout() {
  requestLeave(() => {
    void performLogout();
  });
}

function handleAuthExpired() {
  if (checkingAuth.value) return;
  stopBackgroundRefresh();
  selfUpdate.resetOnLogout();
  authenticated.value = false;
  usingDefaultPassword.value = false;
  workspaceBooting.value = false;
  authRequired.value = true;
  stats.value = null;
  pool.value = null;
  cacheStats.value = null;
  drawerOpen.value = false;
  pendingLeave.value = null;
  banModal.value.open = false;
  activeTab.value = "overview";
  dirtyByTab.overview = false;
  dirtyByTab.backends = false;
  dirtyByTab.settings = false;
  dirtyByTab.converters = false;
  dirtyByTab.public = false;
  dirtyByTab.network = false;
  dirtyCountByTab.overview = 0;
  dirtyCountByTab.backends = 0;
  dirtyCountByTab.settings = 0;
  dirtyCountByTab.converters = 0;
  dirtyCountByTab.public = 0;
  dirtyCountByTab.network = 0;
}

function openQuickBan(payload: { type: BlacklistType; pattern: string; reason: string }) {
  banError.value = "";
  banModal.value = { open: true, type: payload.type, pattern: payload.pattern, reason: payload.reason };
}

function openAddRule(type: BlacklistType = "ip") {
  banError.value = "";
  banModal.value = { open: true, type, pattern: "", reason: "" };
}

async function submitBan(payload: BlacklistInput) {
  if (banSubmitting.value) return;
  banSubmitting.value = true;
  try {
    await api.addBlacklist(payload);
    banModal.value.open = false;
    banError.value = "";
    notify(t("shell.blacklistRuleAddedPattern", { pattern: payload.pattern }), "ok");
    refreshOverview();
    blacklistRef.value?.reload();
  } catch (err) {
    banError.value = err instanceof Error ? err.message : t("shell.failedAddBlacklistRule");
  } finally {
    banSubmitting.value = false;
  }
}

function jumpToLogs(filter: { ip?: string; domain?: string; subId?: string; target?: string }) {
  requestLeave(() => {
    logPreset.value = filter;
    activeTab.value = "logs";
  });
}

function openLogDetail(log: RequestLogRecord) {
  logDetail.value = { open: true, log, id: log.id };
}

function openLogReference(id: number) {
  logDetail.value = { open: true, log: null, id };
}

function openSubscriptionDetail(item: SubscriptionInsight) {
  subscriptionDetail.value = { open: true, item, key: null };
}

function openSubscriptionReference(key: string) {
  subscriptionDetail.value = { open: true, item: null, key };
}

function setLogDetailOpen(open: boolean) {
  logDetail.value.open = open;
}

function setSubscriptionDetailOpen(open: boolean) {
  subscriptionDetail.value.open = open;
}

function resetLogDetail() {
  if (logDetail.value.open) return;
  logDetail.value = { open: false, log: null, id: null };
}

function resetSubscriptionDetail() {
  if (subscriptionDetail.value.open) return;
  subscriptionDetail.value = { open: false, item: null, key: null };
}

function handleConfigImported() {
  refreshOverview();
}

onMounted(() => {
  window.addEventListener("sg-auth-expired", handleAuthExpired);
  window.addEventListener("beforeunload", handleBeforeUnload);
  document.addEventListener("keydown", handleDocumentKeydown);
  document.addEventListener("visibilitychange", handleVisibilityChange);
  checkAuth();
});

onBeforeUnmount(() => {
  stopBackgroundRefresh();
  window.removeEventListener("sg-auth-expired", handleAuthExpired);
  window.removeEventListener("beforeunload", handleBeforeUnload);
  document.removeEventListener("keydown", handleDocumentKeydown);
  document.removeEventListener("visibilitychange", handleVisibilityChange);
});
</script>

<template>
  <div v-if="checkingAuth || workspaceBooting" class="st-root st-boot">
    <div class="st-boot-inner">
      <BrandMark size="lg" />
      <div class="st-boot-text"><el-icon class="is-loading"><RefreshCw class="h-3.5 w-3.5" /></el-icon>{{ t("shell.loadingConsole") }}</div>
    </div>
  </div>

  <LoginView v-else-if="!authenticated" @authenticated="handleAuthenticated" />

  <div v-else class="st-root st-console">
    <aside class="st-sidebar">
      <div class="st-sidebar-head">
        <BrandMark size="sm" />
        <div class="st-sidebar-brand">
          <span class="st-sidebar-name">{{ branding.name }}</span>
        </div>
      </div>

      <nav class="st-sidebar-nav" :aria-label="t('shell.mainNavigation')">
        <section v-for="group in NAV_GROUPS" :key="group.label" class="st-nav-group">
          <div class="st-nav-group-head">
            <component :is="group.icon" class="st-nav-group-ico" aria-hidden="true" />
            <span class="st-nav-group-label">{{ group.label }}</span>
          </div>
          <div class="st-nav-group-items">
            <button
              v-for="item in group.items"
              :key="item.key"
              type="button"
              class="st-nav-item"
              :class="{ 'st-nav-item--active': activeTab === item.key }"
              :title="item.label"
              :aria-current="activeTab === item.key ? 'page' : undefined"
              @click="handleNavSelect(item.key)"
            >
              <span class="st-nav-item-icon" aria-hidden="true">
                <component :is="item.icon" class="st-nav-ico" />
              </span>
              <span class="st-nav-label">{{ item.label }}</span>
            </button>
          </div>
        </section>
      </nav>

      <div v-if="versionLabel" class="st-sidebar-foot">
        <button
          type="button"
          class="st-version-entry"
          :class="{ 'st-version-entry--update': hasVersionUpdate || selfUpdate.isBusy.value }"
          aria-haspopup="dialog"
          :title="
            selfUpdate.isBusy.value
              ? t('updates.backgroundBannerText', { phase: selfUpdate.currentPhaseText.value })
              : hasVersionUpdate
                ? t('shell.newVersionLatestAvailableViewVersion', { latest: formatVersionLabel(versionCheckInfo?.latest) })
                : t('shell.versionDetails', { version: versionLabel })
          "
          :aria-label="
            selfUpdate.isBusy.value
              ? t('updates.backgroundBannerText', { phase: selfUpdate.currentPhaseText.value })
              : hasVersionUpdate
                ? t('shell.currentVersionVersionUpdateAvailableView', { version: versionLabel })
                : t('shell.versionDetailsLabel', { version: versionLabel })
          "
          @click="openVersionDialog"
        >
          <span class="st-version-entry-version">{{ versionLabel }}</span>
          <span v-if="selfUpdate.isBusy.value" class="st-version-entry-badge">{{ t("admin.updating") }}</span>
          <span v-else-if="hasVersionUpdate" class="st-version-entry-badge">{{ t("shell.update") }}</span>
          <ChevronRight class="st-version-entry-chevron" aria-hidden="true" />
        </button>
      </div>
    </aside>

    <div class="st-workspace">
      <header class="st-topbar">
        <el-button
          class="st-el-icon-btn st-burger"
          :aria-label="drawerOpen ? t('shell.closeNavigation') : t('shell.openNavigation')"
          @click="drawerOpen = !drawerOpen"
        >
          <Menu v-if="!drawerOpen" class="h-4 w-4" />
          <X v-else class="h-4 w-4" />
        </el-button>
        <h1 class="st-topbar-title">
          <template v-if="currentNav.key === 'rules' && isEnglish">
            <span class="sm:hidden">{{ t("rules.mobileRules") }}</span>
            <span class="hidden sm:inline">{{ currentNav.label }}</span>
          </template>
          <template v-else>{{ currentNav.label }}</template>
        </h1>
        <div class="st-topbar-actions">
          <LocaleToggle />
          <ThemeToggle with-label />
          <UiButton
            v-if="authRequired"
            variant="quiet"
            size="sm"
            class="st-topbar-logout"
            :title="t('shell.logOut')"
            :aria-label="t('shell.logOut')"
            @click="handleLogout"
          >
            <LogOut class="h-3.5 w-3.5" />
            <span>{{ t("shell.signOut") }}</span>
          </UiButton>
        </div>
      </header>

      <div v-if="usingDefaultPassword" class="st-credential-banner" role="alert">
        <ShieldAlert class="h-4 w-4 shrink-0" aria-hidden="true" />
        <span class="st-credential-banner-text">
          {{ t("shell.stillUsingDefaultAdminPasswordChange") }}
        </span>
        <UiButton class="st-credential-banner-action" variant="primary" size="sm" @click="goChangePassword">
          {{ t("shell.changeNow") }}
        </UiButton>
      </div>

      <div v-if="selfUpdate.isBusy.value" class="st-upgrade-banner" role="status" aria-live="polite">
        <Loader2 class="h-3.5 w-3.5 shrink-0 animate-spin st-upgrade-banner-icon" aria-hidden="true" />
        <span class="st-upgrade-banner-text">
          {{ t("updates.backgroundBannerText", { phase: selfUpdate.currentPhaseText.value }) }}
          <template v-if="selfUpdate.showElapsed.value">
            · <span class="mono">{{ t("updates.elapsedSec", { sec: selfUpdate.elapsedSeconds.value }) }}</span>
          </template>
        </span>
        <div class="st-upgrade-banner-actions">
          <button
            type="button"
            class="st-upgrade-banner-cta"
            @click="openVersionDialog"
          >
            <span>{{ t("updates.backgroundBannerView") }}</span>
            <ArrowRight class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          </button>
        </div>
      </div>

      <div v-if="showUpgradeBanner" class="st-upgrade-banner" role="status">
        <Sparkles class="h-3.5 w-3.5 shrink-0 st-upgrade-banner-icon" aria-hidden="true" />
        <span class="st-upgrade-banner-text">
          {{
            t("shell.upgradedBannerText", {
              from: formatVersionLabel(upgradedFromVersion),
              current: versionLabel,
            })
          }}
        </span>
        <div class="st-upgrade-banner-actions">
          <button
            type="button"
            class="st-upgrade-banner-cta"
            @click="openWhatsNewFromBanner"
          >
            <span>{{ t("shell.viewWhatsNew") }}</span>
            <ArrowRight class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          </button>
          <button
            type="button"
            class="st-upgrade-banner-close"
            :title="t('shell.dismissUpgradeNotice')"
            :aria-label="t('shell.dismissUpgradeNotice')"
            @click="dismissUpgradeNotice"
          >
            <X class="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>

      <UiScrollArea ref="mainRef" as="main" class="st-main" axis="y">
        <TabPanelTransition>
          <OverviewView
            v-if="activeTab === 'overview'"
            key="overview"
            :stats="stats"
            :pool="pool"
            :loading="loadingOverview"
            @refresh="refreshOverview"
            @jump-to-logs="jumpToLogs"
            @quick-ban="openQuickBan"
            @notify="notify"
            :hours="overviewHours"
            @change-hours="changeOverviewHours"
            @manage-backends="selectTab('backends')"
            @manage-converters="selectTab('converters')"
          />

          <LogsView
            v-else-if="activeTab === 'logs'"
            key="logs"
            :preset-filter="logPreset"
            :backends="pool?.items ?? []"
            :active-log-id="logDetail.open ? logDetail.id : null"
            @consume-preset="logPreset = null"
            @open-detail="openLogDetail"
            @quick-ban="openQuickBan"
            @notify="notify"
          />

          <ShortLinksView
            v-else-if="activeTab === 'shortlinks'"
            key="shortlinks"
            @notify="notify"
            @open-public-settings="openPublicSettings"
          />

          <NodeMaskView
            v-else-if="activeTab === 'nodemask'"
            key="nodemask"
            @notify="notify"
            @dirty-change="dirtyHandler('nodemask')"
          />

          <BlacklistView
            v-else-if="activeTab === 'blacklist'"
            key="blacklist"
            ref="blacklistRef"
            @open-add="openAddRule"
            @open-log="openLogReference"
            @open-subscription="openSubscriptionReference"
            @changed="refreshOverview"
            @notify="notify"
          />

          <SubscriptionsView
            v-else-if="activeTab === 'subscriptions'"
            key="subscriptions"
            :active-subscription-key="subscriptionDetail.open ? (subscriptionDetail.item?.key ?? subscriptionDetail.key) : null"
            @open-detail="openSubscriptionDetail"
            @quick-ban="openQuickBan"
            @notify="notify"
          />

          <AggregateSourcesView
            v-else-if="activeTab === 'sources'"
            key="sources"
            @notify="notify"
          />

          <AggregateProfilesView
            v-else-if="activeTab === 'aggregates'"
            key="aggregates"
            @notify="notify"
            @open-public-settings="openPublicSettings"
            @open-sources="selectTab('sources')"
          />

          <BackendsView
            v-else-if="activeTab === 'backends'"
            key="backends"
            :pool="pool"
            :cache-stats="cacheStats"
            :loading="loadingOverview"
            @refresh="refreshOverview"
            @notify="notify"
            @manage-converters="selectTab('converters')"
            @dirty-change="dirtyHandler('backends')"
          />

          <ConvertersView
            v-else-if="activeTab === 'converters'"
            key="converters"
            @notify="notify"
            @refresh="refreshOverview"
            @dirty-change="dirtyHandler('converters')"
          />

          <RuleManagerView
            v-else-if="activeTab === 'rules'"
            key="rules"
            :pending-fork="pendingRuleFork"
            @fork-consumed="pendingRuleFork = null"
            @notify="notify"
            @dirty-change="dirtyHandler('rules')"
            @open-public="selectTab('public')"
          />

          <NetworkView
            v-else-if="activeTab === 'network'"
            key="network"
            @notify="notify"
            @dirty-change="dirtyHandler('network')"
          />

          <PublicPageView
            v-else-if="activeTab === 'public'"
            key="public"
            :version="appVersion"
            :focus-section="publicFocusSection"
            @notify="notify"
            @dirty-change="dirtyHandler('public')"
            @focus-consumed="publicFocusSection = ''"
            @fork-rule="handleForkRule"
            @open-backends="selectTab('backends')"
          />

          <SettingsView
            v-else-if="activeTab === 'settings'"
            key="settings"
            @notify="notify"
            @open-converters="selectTab('converters')"
            @dirty-change="dirtyHandler('settings')"
          />

          <SystemView
            v-else-if="activeTab === 'system'"
            key="system"
            @notify="notify"
            @config-imported="handleConfigImported"
            @password-changed="usingDefaultPassword = false"
          />
        </TabPanelTransition>
      </UiScrollArea>
    </div>

    <Transition name="st-drawer">
      <div v-if="drawerOpen" class="st-drawer-backdrop" @click.self="drawerOpen = false">
        <aside id="st-mobile-drawer" class="st-mobile-drawer" role="dialog" :aria-label="t('shell.navigationMenu')">
          <div class="st-sidebar-head">
            <BrandMark size="sm" />
            <div class="st-sidebar-brand">
              <span class="st-sidebar-name">{{ branding.name }}</span>
            </div>
            <el-button class="st-el-icon-btn" :aria-label="t('shell.closeNavigation')" @click="drawerOpen = false">
              <X class="h-4 w-4" />
            </el-button>
          </div>
          <nav class="st-sidebar-nav" :aria-label="t('shell.mainNavigation')">
            <section v-for="group in NAV_GROUPS" :key="group.label" class="st-nav-group">
              <div class="st-nav-group-head">
                <component :is="group.icon" class="st-nav-group-ico" aria-hidden="true" />
                <span class="st-nav-group-label">{{ group.label }}</span>
              </div>
              <div class="st-nav-group-items">
                <button
                  v-for="item in group.items"
                  :key="item.key"
                  type="button"
                  class="st-nav-item"
                  :class="{ 'st-nav-item--active': activeTab === item.key }"
                  :title="item.label"
                  :aria-current="activeTab === item.key ? 'page' : undefined"
                  @click="handleNavSelect(item.key)"
                >
                  <span class="st-nav-item-icon" aria-hidden="true">
                    <component :is="item.icon" class="st-nav-ico" />
                  </span>
                  <span class="st-nav-label">{{ item.label }}</span>
                </button>
              </div>
            </section>
          </nav>

          <div v-if="versionLabel" class="st-sidebar-foot">
            <button
              type="button"
              class="st-version-entry"
              :class="{ 'st-version-entry--update': hasVersionUpdate || selfUpdate.isBusy.value }"
              aria-haspopup="dialog"
              :title="
                selfUpdate.isBusy.value
                  ? t('updates.backgroundBannerText', { phase: selfUpdate.currentPhaseText.value })
                  : hasVersionUpdate
                    ? t('shell.newVersionLatestAvailableViewVersion', { latest: formatVersionLabel(versionCheckInfo?.latest) })
                    : t('shell.versionDetails', { version: versionLabel })
              "
              :aria-label="
                selfUpdate.isBusy.value
                  ? t('updates.backgroundBannerText', { phase: selfUpdate.currentPhaseText.value })
                  : hasVersionUpdate
                    ? t('shell.currentVersionVersionUpdateAvailableView', { version: versionLabel })
                    : t('shell.versionDetailsLabel', { version: versionLabel })
              "
              @click="openVersionDialog"
            >
              <span class="st-version-entry-version">{{ versionLabel }}</span>
              <span v-if="selfUpdate.isBusy.value" class="st-version-entry-badge">{{ t("admin.updating") }}</span>
              <span v-else-if="hasVersionUpdate" class="st-version-entry-badge">{{ t("shell.update") }}</span>
              <ChevronRight class="st-version-entry-chevron" aria-hidden="true" />
            </button>
          </div>
        </aside>
      </div>
    </Transition>

    <VersionDialog
      :open="versionDialogOpen"
      :info="versionCheckInfo"
      :loading="versionCheckLoading"
      :backend-count="pool?.items.length ?? 0"
      :upgraded-from="versionCheckInfo?.upgradedFrom ?? lastUpgradedFrom"
      @update:open="handleVersionDialogOpenChange"
      @refresh="handleVersionRefresh"
      @open-network="handleVersionDialogOpenChange(false); selectTab('network')"
      @open-changelog="openChangelogDialog"
      @notify="notify"
    />

    <ReleaseNotesDialog
      :open="releaseNotesOpen"
      :current-version="versionCheckInfo?.current ?? appVersion"
      :latest-version="versionCheckInfo?.latest ?? null"
      :update-available="Boolean(versionCheckInfo?.updateAvailable)"
      :has-breaking-changes="Boolean(versionCheckInfo?.hasBreakingChanges)"
      :upgraded-from="versionCheckInfo?.upgradedFrom ?? lastUpgradedFrom"
      :initial-mode="releaseNotesMode"
      :fallback-notes="versionCheckInfo?.releaseNotes ?? null"
      :fallback-title="versionCheckInfo?.releaseTitle ?? null"
      :fallback-url="versionCheckInfo?.releaseUrl ?? null"
      :repo-url="versionCheckInfo?.repoUrl || undefined"
      @update:open="handleReleaseNotesOpenChange"
    />

    <LogDetailDialog
      :open="logDetail.open"
      :log="logDetail.log"
      :log-id="logDetail.id"
      @update:open="setLogDetailOpen"
      @closed="resetLogDetail"
      @quick-ban="openQuickBan"
      @notify="notify"
    />

    <SubscriptionDetailDialog
      :open="subscriptionDetail.open"
      :item="subscriptionDetail.item"
      :subscription-key="subscriptionDetail.key"
      @update:open="setSubscriptionDetailOpen"
      @closed="resetSubscriptionDetail"
      @quick-ban="openQuickBan"
      @notify="notify"
    />

    <QuickBanModal
      :open="banModal.open"
      :initial-type="banModal.type"
      :initial-pattern="banModal.pattern"
      :initial-reason="banModal.reason"
      :submitting="banSubmitting"
      :server-error="banError"
      @close="banModal.open = false"
      @clear-error="banError = ''"
      @submit="submitBan"
    />

    <ConfirmDialog
      :open="pendingLeave !== null"
      :title="t('admin.discardUnsavedChanges')"
      :message="t('shell.countUnsavedChangeLostIfLeave', { count: activeDirtyCount })"
      :confirm-label="t('shell.discardLeave')"
      :cancel-label="t('shell.keepEditing')"
      @update:open="(value) => !value && (pendingLeave = null)"
      @confirm="confirmLeave"
    />

  </div>
</template>
