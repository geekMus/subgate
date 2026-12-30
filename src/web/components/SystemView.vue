<script setup lang="ts">
import { t } from "@shared/i18n";
import type { AuditLogRecord, SelfCheckLevel, SelfCheckResponse } from "@shared/types";
import type { UploadFile } from "element-plus";
import { Activity, AlertTriangle, Check, CheckCircle2, Copy, Download, FileJson, MinusCircle, RefreshCw, ShieldAlert, ShieldCheck, Upload, XCircle } from "lucide-vue-next";
import { computed, nextTick, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { copyToClipboard } from "../clipboard";
import { useCopyFeedback } from "../composables/useCopyFeedback";
import { formatTime } from "../format";
import { ensureIpGeo, ipGeoText } from "../ipGeo";
import { useTableColumns } from "../tableColumns";
import { useTablePageSize } from "../tablePageSize";
import StoragePanel from "./StoragePanel.vue";
import CodeSnippetBar from "./ui/CodeSnippetBar.vue";
import ConfirmDialog from "./ui/ConfirmDialog.vue";
import DataTable from "./ui/DataTable.vue";
import EmptyState from "./ui/EmptyState.vue";
import MobileCard from "./ui/MobileCard.vue";
import type { DataTableColumn } from "./ui/dataTable";
import TableColumnFilter from "./ui/TableColumnFilter.vue";
import UiButton from "./ui/UiButton.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiPagination from "./ui/UiPagination.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  configImported: [];
  passwordChanged: [];
}>()

const { isCopied, markCopied } = useCopyFeedback();

const selfCheckLoading = ref(false);
const selfCheckReport = ref<SelfCheckResponse | null>(null);
const selfCheckError = ref("");
const selfCheckRanAt = ref<number | null>(null);

const selfCheckSummary = computed(() => {
  const items = selfCheckReport.value?.items ?? [];
  let ok = 0;
  let warn = 0;
  let fail = 0;
  let skip = 0;
  for (const item of items) {
    if (item.level === "ok") ok += 1;
    else if (item.level === "warn") warn += 1;
    else if (item.level === "fail") fail += 1;
    else skip += 1;
  }
  return { ok, warn, fail, skip };
});

function selfCheckLevelTone(level: SelfCheckLevel | "ok" | "warn" | "fail"): string {
  if (level === "ok") return "st-pill--ok";
  if (level === "warn") return "st-pill--warn";
  if (level === "fail") return "st-pill--danger";
  return "";
}

function selfCheckOverallLabel(overall: "ok" | "warn" | "fail"): string {
  if (overall === "ok") return t("admin.allOk");
  if (overall === "warn") return t("system.warnings");
  return t("system.issuesFound");
}

function selfCheckItemLabel(level: SelfCheckLevel): string {
  if (level === "ok") return t("system.ok");
  if (level === "warn") return t("system.warn");
  if (level === "fail") return t("system.fail");
  return t("system.skipped");
}

async function runSelfCheck() {
  if (selfCheckLoading.value) return;
  selfCheckLoading.value = true;
  selfCheckError.value = "";
  try {
    const report = await api.selfCheck();
    selfCheckReport.value = report;
    selfCheckRanAt.value = Date.now();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("system.selfCheckFailed");
    selfCheckError.value = message;
    emit("notify", message, "err");
  } finally {
    selfCheckLoading.value = false;
  }
}

const currentPassword = ref("");
const newPassword = ref("");
const confirmPassword = ref("");
const changingPassword = ref(false);
const passwordErrors = reactive<Record<string, string>>({});
const passwordFormError = ref("");

function clearErrors(target: Record<string, string>) {
  for (const key of Object.keys(target)) delete target[key];
}

async function scrollToFirstError(scopeId: string) {
  await nextTick();
  const root = document.getElementById(scopeId);
  const target = root?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

watch(currentPassword, () => {
  delete passwordErrors.currentPassword;
  passwordFormError.value = "";
});
watch(newPassword, () => {
  delete passwordErrors.newPassword;
  delete passwordErrors.confirmPassword;
  passwordFormError.value = "";
});
watch(confirmPassword, () => {
  delete passwordErrors.confirmPassword;
  passwordFormError.value = "";
});

const includeSecrets = ref(false);
const exporting = ref(false);
const importing = ref(false);
const pendingImport = ref<Record<string, unknown> | null>(null);
const pendingImportName = ref("");

const auditColumnsAll = computed<DataTableColumn<AuditLogRecord>[]>(() => [
  {
    key: "time",
    label: t("admin.time"),
    fixed: "left",
    width: 144,
    tabletWidth: 128,
    maxWidth: 156,
    grow: 0.05,
    tdClass: "mono text-[11.5px] whitespace-nowrap text-ink-3",
  },
  {
    key: "actor",
    label: t("system.operator"),
    width: 120,
    tabletWidth: 110,
    maxWidth: 132,
    grow: 0.03,
    defaultHidden: true,
    tdClass: "whitespace-nowrap text-ink-2",
  },
  {
    key: "action",
    label: t("admin.actions"),
    width: 168,
    tabletWidth: 156,
    maxWidth: 180,
    grow: 0.04,
    tdClass: "whitespace-nowrap",
  },
  {
    key: "target",
    label: t("system.target"),
    minWidth: 140,
    tabletMinWidth: 120,
    maxWidth: 300,
    grow: 0.6,
    tdClass: "mono min-w-0 text-[11.5px] text-ink-2",
  },
  {
    key: "detail",
    label: t("admin.details"),
    minWidth: 220,
    tabletMinWidth: 180,
    grow: 3.0,
    tdClass: "min-w-0 text-ink-2",
  },
  {
    key: "ip",
    label: t("system.sourceIp"),
    minWidth: 150,
    tabletMinWidth: 130,
    maxWidth: 190,
    grow: 0.08,
    defaultHidden: true,
    tdClass: "min-w-0 text-[11.5px]",
  },
]);

const {
  visibleColumns: auditColumns,
  hiddenColumns: auditHiddenColumns,
  toggleColumn: toggleAuditColumn,
  resetColumns: resetAuditColumns,
  isDefaultColumns: auditColumnsDefault,
} = useTableColumns("audit-logs", auditColumnsAll);

const auditItems = ref<AuditLogRecord[]>([]);
const auditTotal = ref(0);
const auditPage = ref(1);
const auditPageSize = useTablePageSize();
const auditLoading = ref(false);
const auditError = ref("");
const ready = ref(false);

const totpLoaded = ref(false);
const totpEnabled = ref(false);
const totpSetup = ref<{ secret: string; otpauthUri: string } | null>(null);
const totpCode = ref("");
const totpEnabling = ref(false);
const totpDisablePassword = ref("");
const totpDisableCode = ref("");
const totpDisabling = ref(false);
const totpDisableErrors = reactive<Record<string, string>>({});
const totpCodeError = ref("");

watch(totpCode, () => {
  totpCodeError.value = "";
});
watch(totpDisablePassword, () => {
  delete totpDisableErrors.currentPassword;
});
watch(totpDisableCode, () => {
  delete totpDisableErrors.code;
});

async function loadTotp() {
  try {
    const res = await api.totpStatus();
    totpEnabled.value = res.enabled;
  } catch {
    // TOTP status is non-critical for the rest of the system page.
  } finally {
    totpLoaded.value = true;
  }
}

async function startTotpSetup() {
  if (totpEnabling.value) return;
  try {
    totpSetup.value = await api.totpSetup();
    totpCode.value = "";
  } catch (err) {
    emit(
      "notify",
      t("system.failedGenerateTwoFactorSecretReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  }
}

function cancelTotpSetup() {
  if (totpEnabling.value) return;
  totpSetup.value = null;
  totpCode.value = "";
}

async function enableTotp() {
  const code = totpCode.value.trim();
  totpCodeError.value = "";
  if (!/^\d{6}$/.test(code)) {
    totpCodeError.value = t("system.enter6DigitVerificationCode");
    await scrollToFirstError("totp-enable-form");
    return;
  }
  totpEnabling.value = true;
  try {
    await api.totpEnable(code);
    totpEnabled.value = true;
    totpSetup.value = null;
    totpCode.value = "";
    emit("notify", t("system.twoFactorAuthenticationEnabled"), "ok");
    await loadAudit();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    if (/验证码|verification code|totp/i.test(message)) {
      totpCodeError.value = message;
      await scrollToFirstError("totp-enable-form");
    } else {
      emit("notify", t("system.failedEnableTwoFactorAuthenticationReason", { reason: message }), "err");
    }
  } finally {
    totpEnabling.value = false;
  }
}

async function disableTotp() {
  const current = totpDisablePassword.value.trim();
  const code = totpDisableCode.value.trim();
  const errors: Record<string, string> = {};
  if (!current) errors.currentPassword = t("system.enterCurrentAdminPassword");
  if (!code) errors.code = t("admin.enterTwoFactorCode");
  else if (!/^\d{6}$/.test(code)) errors.code = t("system.enter6DigitVerificationCode");
  clearErrors(totpDisableErrors);
  Object.assign(totpDisableErrors, errors);
  if (Object.keys(errors).length > 0) {
    await scrollToFirstError("totp-disable-form");
    return;
  }
  totpDisabling.value = true;
  try {
    await api.totpDisable(current, code);
    totpEnabled.value = false;
    totpDisablePassword.value = "";
    totpDisableCode.value = "";
    emit("notify", t("system.twoFactorAuthenticationDisabled"), "ok");
    await loadAudit();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    clearErrors(totpDisableErrors);
    if (/当前密码|current password/i.test(message)) {
      totpDisableErrors.currentPassword = message;
      await scrollToFirstError("totp-disable-form");
    } else if (/验证码|verification code|totp/i.test(message)) {
      totpDisableErrors.code = message;
      await scrollToFirstError("totp-disable-form");
    } else {
      emit("notify", t("system.disableTwoFactorFailed", { reason: message }), "err");
    }
  } finally {
    totpDisabling.value = false;
  }
}

async function copyTotpText(text: string, label: string, key: string) {
  try {
    await copyToClipboard(text);
    markCopied(key);
    emit("notify", t("system.labelCopiedClipboard", { label }), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

function hasImportableConfig(data: Record<string, unknown>): boolean {
  return (
    Array.isArray(data.backends) ||
    Array.isArray(data.blacklist) ||
    (data.routing !== undefined && data.routing !== null) ||
    (data.settings !== undefined && data.settings !== null) ||
    (data.alerts !== undefined && data.alerts !== null)
  );
}

const importMessage = computed(() => {
  const data = pendingImport.value;
  if (!data) return "";
  const parts: string[] = [];
  const effects: string[] = [];
  if (Array.isArray(data.backends)) {
    parts.push(t("system.countBackend", { count: data.backends.length }));
    effects.push(t("system.mergeBackendsHint"));
  }
  if (Array.isArray(data.blacklist)) {
    parts.push(t("system.countBlacklistRule", { count: data.blacklist.length }));
    effects.push(t("system.blacklistEntriesMergedTypeContentUnlisted"));
  }
  const hasRouting = data.routing !== undefined && data.routing !== null;
  const hasSettings = data.settings !== undefined && data.settings !== null;
  const hasAlerts = data.alerts !== undefined && data.alerts !== null;
  const overrides: string[] = [];
  if (hasRouting) {
    parts.push(t("admin.routingCacheSettings"));
    overrides.push(t("admin.routingCacheSettings"));
  }
  if (hasSettings) {
    parts.push(t("system.protectionLogSettings"));
    overrides.push(t("system.protectionLogSettings"));
  }
  if (hasAlerts) {
    parts.push(t("system.alertNotifications"));
    overrides.push(t("system.alertNotifications"));
  }
  if (overrides.length > 0) {
    effects.push(t("system.itemsOverwriteCurrentValues", { items: overrides.join(t("admin.listSeparator")) }));
  }
  return t("system.fileNameContainsPartsAfterImport", {
    name: pendingImportName.value,
    parts: parts.join(t("admin.listSeparator")),
    effects: effects.join(t("admin.semicolon")),
  });
});

function validatePasswordChange(): Record<string, string> {
  const current = currentPassword.value.trim();
  const next = newPassword.value.trim();
  const confirm = confirmPassword.value.trim();
  const errors: Record<string, string> = {};
  if (!current) errors.currentPassword = t("system.enterCurrentAdminPassword");
  if (!next) errors.newPassword = t("system.enterNewPassword");
  else if (next.length < 8) errors.newPassword = t("system.newPasswordMustLeast8Characters");
  else if (next.length > 128) errors.newPassword = t("system.newPasswordCannotExceed128Characters");
  else if (current && next === current) errors.newPassword = t("system.newPasswordCannotSameCurrentAdmin");
  if (!confirm) errors.confirmPassword = t("system.reEnterNewPassword");
  else if (next && next !== confirm) errors.confirmPassword = t("system.newPasswordsDoNotMatch");
  return errors;
}

async function changePassword() {
  if (changingPassword.value) return;
  const errors = validatePasswordChange();
  clearErrors(passwordErrors);
  Object.assign(passwordErrors, errors);
  passwordFormError.value = "";
  if (Object.keys(errors).length > 0) {
    await scrollToFirstError("password-form");
    return;
  }
  changingPassword.value = true;
  try {
    await api.changePassword(currentPassword.value, newPassword.value.trim());
    currentPassword.value = "";
    newPassword.value = "";
    confirmPassword.value = "";
    emit("notify", t("system.adminPasswordChangedOtherSessionsHave"), "ok");
    emit("passwordChanged");
    await loadAudit();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    const field = /当前密码|current password/i.test(message)
      ? "currentPassword"
      : /新密码|new password/i.test(message)
        ? "newPassword"
        : null;
    if (field) {
      clearErrors(passwordErrors);
      passwordErrors[field] = message;
      await scrollToFirstError("password-form");
    } else {
      passwordFormError.value = message;
      await nextTick();
      document.getElementById("password-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    changingPassword.value = false;
  }
}

async function exportConfig() {
  if (exporting.value) return;
  exporting.value = true;
  try {
    const data = await api.exportConfig(includeSecrets.value);
    const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = "subgate-config.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    emit("notify", t("system.configurationExportedFile"), "ok");
  } catch (err) {
    emit(
      "notify",
      t("system.exportFailedReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    exporting.value = false;
  }
}

async function handleImportChange(uploadFile: UploadFile) {
  const file = uploadFile.raw;
  if (!file) return;
  try {
    const parsed = JSON.parse(await file.text()) as unknown;
    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
      throw new Error(t("system.configurationFileMustJsonObject"));
    }
    const record = parsed as Record<string, unknown>;
    if (!hasImportableConfig(record)) {
      throw new Error(t("system.noImportableSettings"));
    }
    pendingImport.value = record;
    pendingImportName.value = file.name;
  } catch (err) {
    emit(
      "notify",
      t("system.failedReadConfigurationFileReason", {
        reason: err instanceof Error ? err.message : t("system.invalidFileFormat"),
      }),
      "err",
    );
  }
}

async function confirmImport() {
  const data = pendingImport.value;
  if (!data || importing.value) return;
  importing.value = true;
  try {
    const res = await api.importConfig(data);
    pendingImport.value = null;
    emit(
      "notify",
      t("system.configurationImportedCountBackendAlerts", {
        count: res.importedBackends,
        alerts: res.alertsImported ? t("system.alertSettingsUpdated") : "",
      }),
      "ok",
    );
    emit("configImported");
    await loadAudit();
  } catch (err) {
    emit(
      "notify",
      t("system.importFailedReason", {
        reason: err instanceof Error ? err.message : t("common.unknownError"),
      }),
      "err",
    );
  } finally {
    importing.value = false;
  }
}

async function loadAudit(targetPage = auditPage.value) {
  const requestedPage = Math.max(1, targetPage);
  auditLoading.value = true;
  auditError.value = "";
  try {
    const res = await api.audit(requestedPage, auditPageSize.value);
    const maxPage = Math.max(1, Math.ceil(res.total / Math.max(1, auditPageSize.value)));
    if (res.items.length === 0 && res.total > 0 && requestedPage > maxPage) {
      await loadAudit(maxPage);
      return;
    }
    auditItems.value = res.items;
    auditTotal.value = res.total;
    auditPage.value = requestedPage;
    void ensureIpGeo(res.items.map((item) => item.ip));
  } catch (err) {
    auditItems.value = [];
    auditTotal.value = 0;
    auditError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    auditLoading.value = false;
  }
}

function onAuditPageChange(next: number) {
  if (next === auditPage.value) return;
  void loadAudit(next);
}

function onAuditPageSizeChange(next: number) {
  auditPageSize.value = next;
  auditPage.value = 1;
  void loadAudit(1);
}

const AUDIT_ACTION_LABELS: Record<string, string> = {
  get "backend.create"() {
    return t("admin.addBackend");
  },
  get "backend.update"() {
    return t("admin.editBackend");
  },
  get "backend.delete"() {
    return t("admin.deleteBackend");
  },
  get "backend.action"() {
    return t("system.backendAction");
  },
  get "routing.update"() {
    return t("system.updateRoutingCacheSettings");
  },
  get "settings.update"() {
    return t("admin.saveSettings");
  },
  get "password.change"() {
    return t("system.changeAdminPassword");
  },
  get "password.change.failure"() {
    return t("system.failedChangeAdminPassword");
  },
  get "cache.purge"() {
    return t("admin.clearResultCache");
  },
  get "converters.bind_backend"() {
    return t("system.linkManagedBackend");
  },
  get "converters.settings.save"() {
    return t("system.saveConverterSettings");
  },
  get "converters.install"() {
    return t("admin.installConverter");
  },
  get "converters.uninstall"() {
    return t("admin.uninstallConverter");
  },
  get "converters.start"() {
    return t("system.startConverter");
  },
  get "converters.stop"() {
    return t("system.stopConverter");
  },
  get "converters.restart"() {
    return t("system.restartConverter");
  },
  get "converters.update"() {
    return t("system.updateConverter");
  },
  get "converters.rollback"() {
    return t("system.rollbackConverter");
  },
  get "config.import"() {
    return t("admin.importConfiguration");
  },
  get "alert.test"() {
    return t("system.testAlert");
  },
  get "login.success"() {
    return t("system.loginSucceeded");
  },
  get "login.failure"() {
    return t("system.loginFailed");
  },
  get "login.blocked"() {
    return t("system.loginRateLimited");
  },
  get "logs.clear"() {
    return t("admin.clearRequestLogs");
  },
  get "logs.prune"() {
    return t("system.pruneExpiredLogs");
  },
  get "storage.cleanup"() {
    return t("system.cleanUpStorageData");
  },
  get "security.totp.enable"() {
    return t("system.enableTwoFactorAuthentication");
  },
  get "security.totp.disable"() {
    return t("system.disableTwoFactorAuthentication");
  },
};

function auditLabel(action: string): string {
  return AUDIT_ACTION_LABELS[action] ?? action;
}

function auditTone(action: string): string {
  if (action.includes("delete") || action.includes("failure") || action.includes("blocked")) {
    return "st-pill--danger";
  }
  if (
    action.includes("create") ||
    action.includes("import") ||
    action === "login.success" ||
    action === "security.totp.enable"
  ) {
    return "st-pill--ok";
  }
  if (action === "security.totp.disable") return "st-pill--warn";
  if (
    action.includes("update") ||
    action.includes("purge") ||
    action === "storage.cleanup" ||
    action.startsWith("logs.")
  ) {
    return "st-pill--accent";
  }
  return "";
}

function forwardNotify(msg: string, tone?: "ok" | "err") {
  emit("notify", msg, tone);
}

async function initialize() {
  await Promise.allSettled([loadAudit(), loadTotp()]);
  ready.value = true;
}

onMounted(() => {
  void initialize();
});
</script>

<template>
  <div class="st-page st-settings-page">
    <UiPageLoading v-if="!ready" :label="t('system.loadingSystemInfo')" />
    <template v-else>
    <div class="st-settings-grid">
      <section id="system-self-check" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head st-self-check-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--teal"><Activity class="h-3.5 w-3.5" /></span>
            <h3>{{ t("system.systemSelfCheck") }}</h3>
            <span
              v-if="selfCheckReport"
              class="st-pill"
              :class="selfCheckLevelTone(selfCheckReport.overall)"
            >
              {{ selfCheckOverallLabel(selfCheckReport.overall) }}
            </span>
          </div>
          <div class="st-self-check-actions">
            <span v-if="selfCheckReport" class="st-self-check-meta mono">
              {{ t("system.elapsedMsMs", { ms: selfCheckReport.elapsedMs }) }}
              <template v-if="selfCheckRanAt"> · {{ formatTime(selfCheckRanAt) }}</template>
            </span>
            <UiButton
              variant="primary"
              size="sm"
              :loading="selfCheckLoading"
              :disabled="selfCheckLoading"
              @click="runSelfCheck"
            >
              <RefreshCw v-if="!selfCheckLoading" class="h-3.5 w-3.5" />
              {{ selfCheckLoading ? t("system.runningSelfCheck") : selfCheckReport ? t("system.reRunSelfCheck") : t("system.runSelfCheck") }}
            </UiButton>
          </div>
        </header>
        <div class="st-settings-section-body st-self-check-body">
          <p v-if="!selfCheckReport && !selfCheckError" class="st-self-check-intro">
            {{ t("system.runReadOnlyCheckAcrossDatabase") }}
          </p>
          <p v-if="selfCheckError" class="st-self-check-error">
            <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
            <span>{{ selfCheckError }}</span>
          </p>
          <template v-if="selfCheckReport">
            <div class="st-self-check-summary">
              <span class="st-self-check-stat st-self-check-stat--ok">
                {{ t("system.okCount", { count: selfCheckSummary.ok }) }}
              </span>
              <span class="st-self-check-stat st-self-check-stat--warn">
                {{ t("system.warnCount", { count: selfCheckSummary.warn }) }}
              </span>
              <span class="st-self-check-stat st-self-check-stat--fail">
                {{ t("system.failCount", { count: selfCheckSummary.fail }) }}
              </span>
              <span class="st-self-check-stat st-self-check-stat--skip">
                {{ t("system.skipCount", { count: selfCheckSummary.skip }) }}
              </span>
            </div>
            <ul class="st-self-check-list">
              <li
                v-for="item in selfCheckReport.items"
                :key="item.id"
                class="st-self-check-item"
                :class="`st-self-check-item--${item.level}`"
              >
                <span class="st-self-check-icon" :class="`st-self-check-icon--${item.level}`" aria-hidden="true">
                  <CheckCircle2 v-if="item.level === 'ok'" class="h-4 w-4" />
                  <AlertTriangle v-else-if="item.level === 'warn'" class="h-4 w-4" />
                  <XCircle v-else-if="item.level === 'fail'" class="h-4 w-4" />
                  <MinusCircle v-else class="h-4 w-4" />
                </span>
                <div class="st-self-check-content">
                  <div class="st-self-check-title-row">
                    <span class="st-self-check-title">{{ item.title }}</span>
                    <span class="st-pill" :class="selfCheckLevelTone(item.level)">
                      {{ selfCheckItemLabel(item.level) }}
                    </span>
                  </div>
                  <p class="st-self-check-detail">{{ item.detail }}</p>
                  <p v-if="item.hint" class="st-self-check-hint">{{ item.hint }}</p>
                </div>
              </li>
            </ul>
          </template>
        </div>
      </section>

      <section id="system-config" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--green"><FileJson class="h-3.5 w-3.5" /></span>
            <h3>{{ t("system.importExportConfiguration") }}</h3>
          </div>
        </header>
        <div class="st-settings-section-body space-y-4">
          <p class="st-hint !mt-0">
            {{ t("system.impactShownBeforeImportMakeSure") }}
          </p>
          <p class="st-hint !mt-0">
            {{ t("system.exportPrivacyHint") }}
          </p>
          <div class="flex flex-wrap items-center gap-3">
            <label class="flex items-center gap-2.5 text-xs text-ink-2">
              <UiSwitch v-model="includeSecrets" :label="t('system.alsoExportBackendTokensAlertSettings')" />
              {{ t("system.sensitiveExport") }}
            </label>
            <div class="ml-auto flex flex-wrap items-center gap-2">
              <UiButton :disabled="exporting" @click="exportConfig" variant="quiet" size="sm">
                <Download class="h-3.5 w-3.5" />
                {{ exporting ? t("system.exporting") : t("admin.exportConfiguration") }}
              </UiButton>
              <el-upload
                :auto-upload="false"
                :show-file-list="false"
                accept="application/json,.json"
                :on-change="handleImportChange"
              >
                <UiButton :disabled="importing" variant="primary" size="sm">
                  <Upload class="h-3.5 w-3.5" />
                  {{ importing ? t("admin.importing") : t("admin.importConfiguration") }}
                </UiButton>
              </el-upload>
            </div>
          </div>
        </div>
      </section>

      <section id="system-account" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="st-settings-head-main">
            <span class="st-head-icon st-head-icon--rose"><ShieldCheck class="h-3.5 w-3.5" /></span>
            <h3>{{ t("admin.adminPassword") }}</h3>
          </div>
        </header>
        <form id="password-form" class="st-settings-section-body space-y-4" @submit.prevent="changePassword">
          <el-alert
            v-if="passwordFormError"
            :title="t('system.failedChangeAdminPasswordError', { error: passwordFormError })"
            type="error"
            :closable="false"
            show-icon
            class="st-el-alert"
          />
          <div class="grid grid-cols-1 gap-4 md:grid-cols-3">
            <div>
              <label class="st-label st-label--required">{{ t("system.currentAdminPassword") }}</label>
              <el-input
                v-model="currentPassword"
                :aria-label="t('system.currentAdminPassword')"
                type="password"
                show-password
                autocomplete="current-password"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(passwordErrors.currentPassword) }"
                :aria-invalid="Boolean(passwordErrors.currentPassword)"
                :placeholder="t('system.enterCurrentAdminPassword')"
              />
              <p v-if="passwordErrors.currentPassword" class="st-field-error" role="alert">
                {{ passwordErrors.currentPassword }}
              </p>
            </div>
            <div>
              <label class="st-label st-label--required">{{ t("system.newPassword") }}</label>
              <el-input
                v-model="newPassword"
                :aria-label="t('system.newPassword')"
                type="password"
                show-password
                autocomplete="new-password"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(passwordErrors.newPassword) }"
                :aria-invalid="Boolean(passwordErrors.newPassword)"
                :placeholder="t('system.least8Characters')"
              />
              <p v-if="passwordErrors.newPassword" class="st-field-error" role="alert">
                {{ passwordErrors.newPassword }}
              </p>
            </div>
            <div>
              <label class="st-label st-label--required">{{ t("system.confirmNewPassword") }}</label>
              <el-input
                v-model="confirmPassword"
                :aria-label="t('system.confirmNewPassword')"
                type="password"
                show-password
                autocomplete="new-password"
                class="mono"
                :class="{ 'st-field-invalid': Boolean(passwordErrors.confirmPassword) }"
                :aria-invalid="Boolean(passwordErrors.confirmPassword)"
                :placeholder="t('system.confirmPassword')"
              />
              <p v-if="passwordErrors.confirmPassword" class="st-field-error" role="alert">
                {{ passwordErrors.confirmPassword }}
              </p>
            </div>
          </div>
          <div class="flex flex-wrap items-center justify-between gap-3">
            <p class="st-hint !mt-0 max-w-2xl">
              {{ t("system.ifAdminPasswordNotSetDefault") }} <code class="st-code">password</code>{{ t("system.signChangeImmediatelyIfForgotPassword") }} <code class="st-code">subgate set-admin-password</code> {{ t("system.reset") }}
            </p>
            <UiButton type="submit" :disabled="changingPassword" variant="primary" size="sm" class="shrink-0">
              {{ changingPassword ? t("system.saving") : t("system.changePassword") }}
            </UiButton>
          </div>
        </form>
      </section>

      <section id="system-totp" class="st-card st-settings-section lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-3">
              <div class="st-settings-head-main">
                <span class="st-head-icon st-head-icon--green"><ShieldCheck class="h-3.5 w-3.5" /></span>
                <h3>{{ t("system.twoFactorAuthenticationTotp") }}</h3>
              </div>
              <el-tag v-if="!totpLoaded" class="st-pill">{{ t("admin.checking") }}</el-tag>
              <el-tag v-else class="st-pill" :class="totpEnabled ? 'st-pill--ok' : ''">
                {{ totpEnabled ? t("admin.enabled") : t("admin.notEnabled") }}
              </el-tag>
            </div>
          </div>
        </header>
        <div class="st-settings-section-body space-y-4">
          <template v-if="totpEnabled">
            <p class="st-hint !mt-0">
              {{ t("system.signingRequiresBothAdminPasswordTwo") }}
            </p>
            <div id="totp-disable-form" class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">{{ t("system.currentAdminPassword") }}</label>
                <el-input
                  v-model="totpDisablePassword"
                  :aria-label="t('system.currentAdminPassword')"
                  type="password"
                  show-password
                  autocomplete="current-password"
                  class="mono"
                  :class="{ 'st-field-invalid': Boolean(totpDisableErrors.currentPassword) }"
                  :aria-invalid="Boolean(totpDisableErrors.currentPassword)"
                  :placeholder="t('system.enterCurrentAdminPassword')"
                />
                <p v-if="totpDisableErrors.currentPassword" class="st-field-error" role="alert">
                  {{ totpDisableErrors.currentPassword }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("admin.twoFactorCode") }}</label>
                <el-input
                  v-model="totpDisableCode"
                  :aria-label="t('admin.twoFactorCode')"
                  inputmode="numeric"
                  maxlength="6"
                  autocomplete="one-time-code"
                  class="mono"
                  :class="{ 'st-field-invalid': Boolean(totpDisableErrors.code) }"
                  :aria-invalid="Boolean(totpDisableErrors.code)"
                  :placeholder="t('system.enter6DigitVerificationCode')"
                />
                <p v-if="totpDisableErrors.code" class="st-field-error" role="alert">
                  {{ totpDisableErrors.code }}
                </p>
              </div>
            </div>
            <div class="flex justify-end">
              <UiButton :disabled="totpDisabling" @click="disableTotp" variant="danger-quiet" size="sm">
                {{ totpDisabling ? t("admin.processingProgress") : t("system.disableTwoFactorAuthentication") }}
              </UiButton>
            </div>
          </template>
          <template v-else>
            <p class="st-hint !mt-0">
              {{ t("system.enabledSignRequires6DigitTwo") }}
              <code class="st-code">subgate set-admin-password</code> {{ t("system.resetAdminPasswordDisableTwoFactor") }}
            </p>
            <template v-if="totpSetup">
              <div class="space-y-2.5">
                <div class="space-y-1">
                  <span class="block text-[11px] text-ink-3">{{ t("system.secretAddManuallyAuthenticator") }}</span>
                  <CodeSnippetBar
                    :value="totpSetup.secret"
                    badge="SECRET"
                    :copy-label="t('system.copySecret')"
                    @copied="emit('notify', t('common.labelCopied', { label: t('system.secret') }), 'ok')"
                    @copy-error="emit('notify', t('common.copyFailed'), 'err')"
                  />
                </div>
                <div class="space-y-1">
                  <span class="block text-[11px] text-ink-3">{{ t("system.authenticatorUriOtpauth") }}</span>
                  <CodeSnippetBar
                    :value="totpSetup.otpauthUri"
                    badge="URI"
                    language="log"
                    :copy-label="t('system.copyUri')"
                    @copied="emit('notify', t('common.labelCopied', { label: t('system.authenticatorUri') }), 'ok')"
                    @copy-error="emit('notify', t('common.copyFailed'), 'err')"
                  />
                </div>
              </div>
              <div id="totp-enable-form" class="flex flex-wrap items-start gap-2">
                <div class="w-full max-w-[220px]">
                  <label class="st-label st-label--required">{{ t("admin.twoFactorCode") }}</label>
                  <el-input
                    v-model="totpCode"
                    :aria-label="t('admin.twoFactorCode')"
                    inputmode="numeric"
                    maxlength="6"
                    autocomplete="one-time-code"
                    class="mono"
                    :class="{ 'st-field-invalid': Boolean(totpCodeError) }"
                    :aria-invalid="Boolean(totpCodeError)"
                    :placeholder="t('system.enter6DigitVerificationCode')"
                  />
                  <p v-if="totpCodeError" class="st-field-error" role="alert">{{ totpCodeError }}</p>
                </div>
                <div class="flex items-center gap-2 pt-[21px]">
                  <UiButton :disabled="totpEnabling" @click="enableTotp" variant="primary" size="sm">
                    {{ totpEnabling ? t("system.enabling") : t("system.confirmEnable") }}
                  </UiButton>
                  <UiButton :disabled="totpEnabling" @click="cancelTotpSetup" variant="quiet" size="sm">
                    {{ t("common.cancel") }}
                  </UiButton>
                </div>
              </div>
            </template>
            <div v-else class="flex justify-end">
              <UiButton @click="startTotpSetup" variant="quiet" size="sm">{{ t("system.generateTwoFactorSecret") }}</UiButton>
            </div>
          </template>
        </div>
      </section>

      <StoragePanel @notify="forwardNotify" @cleaned="loadAudit" />

      <section id="system-audit" class="st-card st-settings-section overflow-hidden lg:col-span-2">
        <header class="st-settings-section-head">
          <div class="min-w-0 flex-1">
            <div class="st-settings-head-row flex items-center justify-between gap-3">
              <div class="st-settings-head-main">
                <span class="st-head-icon st-head-icon--violet"><ShieldAlert class="h-3.5 w-3.5" /></span>
                <h3>{{ t("admin.auditLogs") }}</h3>
              </div>
              <div class="st-settings-head-actions flex min-w-0 flex-wrap items-center justify-end gap-1.5">
                <TableColumnFilter
                  :columns="auditColumnsAll"
                  :hidden="auditHiddenColumns"
                  :is-default="auditColumnsDefault"
                  @toggle="toggleAuditColumn"
                  @reset="resetAuditColumns"
                />
                <UiButton :disabled="auditLoading" @click="loadAudit()" variant="quiet" size="sm" class="shrink-0">
                  <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': auditLoading }" />
                  {{ t("admin.refresh") }}
                </UiButton>
              </div>
            </div>
          </div>
        </header>
        <DataTable
          class="border-t border-line"
          :columns="auditColumns"
          :rows="auditItems"
          :row-key="(row) => row.id"
          :label="t('admin.auditLogs')"
          :loading="auditLoading && auditItems.length === 0"
          :skeleton-rows="3"
          :empty="!auditLoading && auditItems.length === 0"
        >
          <template #cell-time="{ row: item }">{{ formatTime(item.ts) }}</template>
          <template #cell-actor="{ row: item }">{{ item.actor || "—" }}</template>
          <template #cell-action="{ row: item }">
            <el-tag class="st-pill" :class="auditTone(item.action)" :title="auditLabel(item.action)">
              {{ auditLabel(item.action) }}
            </el-tag>
          </template>
          <template #cell-target="{ row: item }">
            <span class="block truncate" :title="item.target || ''">{{ item.target || "—" }}</span>
          </template>
          <template #cell-detail="{ row: item }">
            <span class="block truncate" :title="item.detail || ''">{{ item.detail || "—" }}</span>
          </template>
          <template #cell-ip="{ row: item }">
            <div class="mono break-all text-ink-3">{{ item.ip }}</div>
            <div
              v-if="ipGeoText(item.ip)"
              class="mt-0.5 truncate text-[11px] text-ink-3"
              :title="ipGeoText(item.ip)"
            >
              {{ ipGeoText(item.ip) }}
            </div>
          </template>
          <template #mobile="{ row: item }">
            <MobileCard compact>
              <template #title>
                <el-tag class="st-pill" :class="auditTone(item.action)">{{ auditLabel(item.action) }}</el-tag>
              </template>
              <template #aside>
                <span class="mono">{{ formatTime(item.ts) }}</span>
              </template>
              <template v-if="item.detail || item.target" #subtitle>
                {{ item.detail || item.target }}
              </template>
              <p v-if="item.detail && item.target" class="mono break-all text-[11.5px] leading-relaxed text-ink-3">
                {{ item.target }}
              </p>
              <div v-if="item.ip" class="st-mcard-facts">
                <span class="st-mcard-facts__item">{{ t("system.sourceIp") }} <span class="mono">{{ item.ip }}</span></span>
                <span v-if="ipGeoText(item.ip)" class="st-mcard-facts__item">{{ ipGeoText(item.ip) }}</span>
              </div>
            </MobileCard>
          </template>
          <template #empty>
            <EmptyState
              :title="auditError ? t('system.failedLoadAuditLogs') : t('system.noAuditRecords')"
              :description="auditError || undefined"
            />
          </template>
        </DataTable>
        <UiPagination
          :total="auditTotal"
          :page="auditPage"
          :page-size="auditPageSize"
          :unit="t('admin.records')"
          :disabled="auditLoading"
          @update:page="onAuditPageChange"
          @update:page-size="onAuditPageSizeChange"
        />
      </section>
    </div>
    </template>

    <ConfirmDialog
      :open="pendingImport !== null"
      :title="t('admin.importConfiguration')"
      :message="importMessage"
      :confirm-label="t('system.confirmImport')"
      :loading="importing"
      tone="primary"
      @update:open="(value) => !value && (pendingImport = null)"
      @confirm="confirmImport"
    />
  </div>
</template>

<style scoped>
.st-self-check-head {
  flex-wrap: wrap;
  gap: 10px 12px;
}

.st-self-check-actions {
  display: inline-flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 10px;
}

.st-self-check-meta {
  font-size: 11.5px;
  color: var(--st-ink-3);
}

.st-self-check-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.st-self-check-intro {
  margin: 0;
  font-size: 12.5px;
  line-height: 1.55;
  color: var(--st-ink-3);
}

.st-self-check-error {
  margin: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 12px;
  border-radius: 10px;
  border: 1px solid color-mix(in srgb, var(--st-danger) 32%, transparent);
  background: color-mix(in srgb, var(--st-danger) 8%, transparent);
  font-size: 12.5px;
  color: var(--st-danger);
}

.st-self-check-summary {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.st-self-check-stat {
  font-size: 11.5px;
  font-weight: 500;
  padding: 3px 9px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
}

.st-self-check-stat--ok {
  color: var(--st-ok);
  border-color: color-mix(in srgb, var(--st-ok) 28%, transparent);
}

.st-self-check-stat--warn {
  color: var(--st-warn);
  border-color: color-mix(in srgb, var(--st-warn) 28%, transparent);
}

.st-self-check-stat--fail {
  color: var(--st-danger);
  border-color: color-mix(in srgb, var(--st-danger) 28%, transparent);
}

.st-self-check-stat--skip {
  color: var(--st-ink-3);
}

.st-self-check-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.st-self-check-item {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 11px 13px;
  border-radius: 11px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  min-width: 0;
}

.st-self-check-item--warn {
  border-color: color-mix(in srgb, var(--st-warn) 34%, var(--st-line));
}

.st-self-check-item--fail {
  border-color: color-mix(in srgb, var(--st-danger) 36%, var(--st-line));
}

.st-self-check-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  margin-top: 2px;
}

.st-self-check-icon--ok {
  color: var(--st-ok);
}

.st-self-check-icon--warn {
  color: var(--st-warn);
}

.st-self-check-icon--fail {
  color: var(--st-danger);
}

.st-self-check-icon--skip {
  color: var(--st-ink-3);
}

.st-self-check-content {
  min-width: 0;
  flex: 1 1 auto;
}

.st-self-check-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.st-self-check-title {
  font-size: 13px;
  font-weight: 600;
  color: var(--st-ink);
}

.st-self-check-detail {
  margin: 4px 0 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--st-ink-2);
  word-break: break-word;
}

.st-self-check-hint {
  margin: 4px 0 0;
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--st-ink-3);
  word-break: break-word;
}

@media (max-width: 767px) {
  .st-self-check-list {
    grid-template-columns: minmax(0, 1fr);
  }

  .st-self-check-actions {
    width: 100%;
    justify-content: space-between;
  }
}
</style>
