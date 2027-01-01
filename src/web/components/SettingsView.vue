<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { LogStorageStats, RuntimeSettings } from "@shared/types";
import { Database, Layers, MapPin, RefreshCw } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { formatBytes, formatInterval, formatTime } from "../format";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiHelpTip from "./ui/UiHelpTip.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";
import UiSelect from "./ui/UiSelect.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
  openConverters: [];
}>();

const GEO_MODE_OPTIONS = computed(() => [
  { value: "online", label: t("settings.onlineLookupDefault") },
  { value: "auto", label: t("settings.localFirstOnlineFallback") },
  { value: "local", label: t("settings.localDatabaseOnly") },
  { value: "off", label: t("settings.cacheOnly") },
]);

const {
  draft: form,
  dirty: settingsDirty,
  dirtyCount,
  commit: commitSettings,
  reset: resetSettings,
} = useDraft<RuntimeSettings>(DEFAULT_SETTINGS);

const loadingSettings = ref(true);
const loaded = ref(false);
const loadError = ref("");
const saving = ref(false);
const fieldErrors = reactive<Record<string, string>>({});
const saveError = ref("");

const VALIDATED_FIELDS = [
  "rateLimitWindowSec",
  "rateLimitMax",
  "autoBanThreshold",
  "autoBanDurationMin",
  "subIdRateLimitWindowSec",
  "subIdRateLimitMax",
  "trustedProxies",
  "geoMode",
  "geoLocalDbPath",
  "logRetentionDays",
  "logMaxRows",
] as const;

function clearFieldErrors() {
  for (const key of Object.keys(fieldErrors)) delete fieldErrors[key];
}

for (const key of VALIDATED_FIELDS) {
  watch(
    () => form[key],
    () => {
      delete fieldErrors[key];
      if (key === "geoMode") delete fieldErrors.geoLocalDbPath;
      saveError.value = "";
    },
  );
}
watch(
  () => [
    form.trustProxy,
    form.rateLimitEnabled,
    form.autoBanEnabled,
    form.subIdRateLimitEnabled,
    form.geoMode,
  ],
  () => {
    if (!form.trustProxy) delete fieldErrors.trustedProxies;
    if (!form.rateLimitEnabled) {
      delete fieldErrors.rateLimitWindowSec;
      delete fieldErrors.rateLimitMax;
    }
    if (!form.rateLimitEnabled || !form.autoBanEnabled) {
      delete fieldErrors.autoBanThreshold;
      delete fieldErrors.autoBanDurationMin;
    }
    if (!form.subIdRateLimitEnabled) {
      delete fieldErrors.subIdRateLimitWindowSec;
      delete fieldErrors.subIdRateLimitMax;
    }
    if (form.geoMode !== "local") delete fieldErrors.geoLocalDbPath;
    saveError.value = "";
  },
);

async function scrollToFirstError() {
  await nextTick();
  const formEl = document.getElementById("settings-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
}

const logStorage = ref<LogStorageStats | null>(null);

const geoModeValue = computed({
  get: () => form.geoMode,
  set: (value: string) => {
    form.geoMode = value as RuntimeSettings["geoMode"];
  },
});

watch(
  [settingsDirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);

onBeforeUnmount(() => emit("dirtyChange", false, 0));

async function loadLogStorage() {
  try {
    logStorage.value = await api.logStorage();
  } catch {
    logStorage.value = null;
  }
}

async function loadSettings() {
  loadingSettings.value = true;
  loadError.value = "";
  try {
    const [settings] = await Promise.all([api.getSettings(), loadLogStorage()]);
    commitSettings({ ...DEFAULT_SETTINGS, ...settings });
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    loadError.value = message;
    if (loaded.value) {
      emit("notify", t("settings.failedLoadSettingsReason", { reason: message }), "err");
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
  if (f.rateLimitEnabled) {
    if (!inRange(f.rateLimitWindowSec, 1, 3600)) errors.rateLimitWindowSec = t("settings.windowMustInteger13600Seconds");
    if (!inRange(f.rateLimitMax, 1, 100000)) errors.rateLimitMax = t("settings.perIpRequestLimitMustInteger");
    if (f.autoBanEnabled) {
      if (!inRange(f.autoBanThreshold, 5, 100000)) errors.autoBanThreshold = t("settings.rateLimitTriggersMustInteger5");
      if (!inRange(f.autoBanDurationMin, 1, 31536000)) errors.autoBanDurationMin = t("settings.banDurationMustInteger131536000");
    }
  }
  if (f.subIdRateLimitEnabled) {
    if (!inRange(f.subIdRateLimitWindowSec, 1, 3600)) errors.subIdRateLimitWindowSec = t("settings.windowMustInteger13600Seconds");
    if (!inRange(f.subIdRateLimitMax, 1, 100000)) errors.subIdRateLimitMax = t("settings.subscriptionLimitRange");
  }
  if (!inRange(f.logRetentionDays, 1, 3650)) errors.logRetentionDays = t("settings.logRetentionDaysMustInteger1");
  if (!inRange(f.logMaxRows, 1000, 10000000)) errors.logMaxRows = t("settings.maxLogRowsMustInteger1000");
  if (f.trustProxy && !f.trustedProxies.trim()) {
    errors.trustedProxies = t("settings.trustedProxyRequired");
  }
  if (!["online", "local", "auto", "off"].includes(f.geoMode)) errors.geoMode = t("settings.invalidGeolocationLookupMode");
  if (f.geoMode === "local" && !f.geoLocalDbPath.trim()) {
    errors.geoLocalDbPath = t("settings.localDatabaseOnlyModeRequiresLocal");
  }
  return errors;
}

function settingsPayload(): RuntimeSettings {
  const f = form;
  const d = DEFAULT_SETTINGS;
  return {
    ...f,
    rateLimitWindowSec: inRange(f.rateLimitWindowSec, 1, 3600) ? f.rateLimitWindowSec : d.rateLimitWindowSec,
    rateLimitMax: inRange(f.rateLimitMax, 1, 100000) ? f.rateLimitMax : d.rateLimitMax,
    autoBanThreshold: inRange(f.autoBanThreshold, 5, 100000) ? f.autoBanThreshold : d.autoBanThreshold,
    autoBanDurationMin: inRange(f.autoBanDurationMin, 1, 31536000)
      ? f.autoBanDurationMin
      : d.autoBanDurationMin,
    subIdRateLimitWindowSec: inRange(f.subIdRateLimitWindowSec, 1, 3600)
      ? f.subIdRateLimitWindowSec
      : d.subIdRateLimitWindowSec,
    subIdRateLimitMax: inRange(f.subIdRateLimitMax, 1, 100000)
      ? f.subIdRateLimitMax
      : d.subIdRateLimitMax,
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
    emit("notify", t("settings.settingsSavedAppliedImmediately"), "ok");
    void loadLogStorage();
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    const field = /代理|proxy|proxies/i.test(message)
      ? "trustedProxies"
      : /归属地|数据库路径|IP 数据库|geo|database path/i.test(message)
        ? "geoLocalDbPath"
        : null;
    if (field) {
      clearFieldErrors();
      fieldErrors[field] = message;
      await scrollToFirstError();
    } else {
      saveError.value = message;
      await nextTick();
      document.getElementById("settings-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    saving.value = false;
  }
}

function discardChanges() {
  if (saving.value || !settingsDirty.value) return;
  resetSettings();
  clearFieldErrors();
  saveError.value = "";
  emit("notify", t("admin.discardedUnsavedChanges"), "ok");
}

onMounted(() => {
  void loadSettings();
});
</script>

<template>
  <div class="st-page st-settings-page">
    <DraftSaveBar
      :dirty="settingsDirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      :hint="t('admin.takesEffectImmediatelyAfterSavingPress')"
      :compact-hint="t('admin.takesEffectImmediatelyAfterSaving')"
      :save-label="t('admin.saveSettings')"
      @save="save"
      @reset="discardChanges"
    />

    <UiPageLoading v-if="loadingSettings && !loaded" :label="t('settings.loadingSettings')" />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">{{ t("settings.failedLoadSettingsError", { error: loadError }) }}</p>
      <UiButton @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("common.reload") }}
      </UiButton>
    </div>

    <template v-else>
      <form id="settings-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="t('admin.failedSaveSettingsError', { error: saveError })"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />

        <section id="settings-security" class="st-flat-section lg:col-span-2">
          <div class="grid grid-cols-1 gap-3 lg:grid-cols-2">
            <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div class="min-w-0">
                  <h4 class="st-settings-block-title">{{ t("settings.rateLimiting") }}</h4>
                  <p class="st-settings-block-desc">{{ t("settings.limitRequestRatePerClientIp") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch v-model="form.rateLimitEnabled" :label="t('settings.enableRequestRateLimiting')" />
                </div>
              </div>
              <div v-if="form.rateLimitEnabled" class="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div class="min-w-0">
                  <label class="st-label st-label--required">{{ t("settings.windowSeconds") }}</label>
                  <el-input-number
                    v-model="form.rateLimitWindowSec"
                    :aria-label="t('settings.windowSeconds')"
                    :min="1"
                    :max="3600"
                    :disabled="!form.rateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.rateLimitWindowSec) }"
                    :aria-invalid="Boolean(fieldErrors.rateLimitWindowSec)"
                  />
                  <p v-if="fieldErrors.rateLimitWindowSec" class="st-field-error" role="alert">
                    {{ fieldErrors.rateLimitWindowSec }}
                  </p>
                </div>
                <div class="min-w-0">
                  <label class="st-label st-label--required">{{ t("settings.perIpRequestLimit") }}</label>
                  <el-input-number
                    v-model="form.rateLimitMax"
                    :aria-label="t('settings.perIpRequestLimit')"
                    :min="1"
                    :max="100000"
                    :disabled="!form.rateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.rateLimitMax) }"
                    :aria-invalid="Boolean(fieldErrors.rateLimitMax)"
                  />
                  <p v-if="fieldErrors.rateLimitMax" class="st-field-error" role="alert">
                    {{ fieldErrors.rateLimitMax }}
                  </p>
                </div>
              </div>
            </div>

            <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div class="min-w-0">
                  <h4 class="st-settings-block-title">{{ t("settings.autoBan") }}</h4>
                  <p class="st-settings-block-desc">{{ t("settings.temporarilyBanClientIpsAfterFrequent") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch
                    v-model="form.autoBanEnabled"
                    :disabled="!form.rateLimitEnabled"
                    :label="t('settings.enableAutoBan')"
                  />
                </div>
              </div>
              <div v-if="form.rateLimitEnabled && form.autoBanEnabled" class="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div class="min-w-0">
                  <label class="st-label st-label--required">{{ t("settings.rateLimitTriggers") }}</label>
                  <el-input-number
                    v-model="form.autoBanThreshold"
                    :aria-label="t('settings.rateLimitTriggers')"
                    :min="5"
                    :max="100000"
                    :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.autoBanThreshold) }"
                    :aria-invalid="Boolean(fieldErrors.autoBanThreshold)"
                  />
                  <p v-if="fieldErrors.autoBanThreshold" class="st-field-error" role="alert">
                    {{ fieldErrors.autoBanThreshold }}
                  </p>
                </div>
                <div class="min-w-0">
                  <label class="st-label st-label--required">{{ t("settings.banDurationMinutes") }}</label>
                  <el-input-number
                    v-model="form.autoBanDurationMin"
                    :aria-label="t('settings.banDurationMinutes')"
                    :min="1"
                    :max="31536000"
                    :disabled="!form.rateLimitEnabled || !form.autoBanEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.autoBanDurationMin) }"
                    :aria-invalid="Boolean(fieldErrors.autoBanDurationMin)"
                  />
                  <p v-if="fieldErrors.autoBanDurationMin" class="st-field-error" role="alert">
                    {{ fieldErrors.autoBanDurationMin }}
                  </p>
                </div>
              </div>
            </div>

            <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div class="min-w-0">
                  <h4 class="st-settings-block-title">{{ t("settings.rateLimitSubscriptionId") }}</h4>
                  <p class="st-settings-block-desc">{{ t("settings.applyIndependentRateLimitPerSubscription") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch
                    v-model="form.subIdRateLimitEnabled"
                    :label="t('settings.enableSubscriptionIdRateLimit')"
                  />
                </div>
              </div>
              <div v-if="form.subIdRateLimitEnabled" class="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div class="min-w-0">
                  <label class="st-label st-label--required">{{ t("settings.windowSeconds") }}</label>
                  <el-input-number
                    v-model="form.subIdRateLimitWindowSec"
                    :aria-label="t('settings.subscriptionIdWindowSeconds')"
                    :min="1"
                    :max="3600"
                    :disabled="!form.subIdRateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.subIdRateLimitWindowSec) }"
                    :aria-invalid="Boolean(fieldErrors.subIdRateLimitWindowSec)"
                  />
                  <p v-if="fieldErrors.subIdRateLimitWindowSec" class="st-field-error" role="alert">
                    {{ fieldErrors.subIdRateLimitWindowSec }}
                  </p>
                </div>
                <div class="min-w-0">
                  <label class="st-label st-label--required">{{ t("settings.perSubscriptionIdRequestLimit") }}</label>
                  <el-input-number
                    v-model="form.subIdRateLimitMax"
                    :aria-label="t('settings.perSubscriptionIdRequestLimit')"
                    :min="1"
                    :max="100000"
                    :disabled="!form.subIdRateLimitEnabled"
                    class="st-el-number mono"
                    :class="{ 'st-field-invalid': Boolean(fieldErrors.subIdRateLimitMax) }"
                    :aria-invalid="Boolean(fieldErrors.subIdRateLimitMax)"
                  />
                  <p v-if="fieldErrors.subIdRateLimitMax" class="st-field-error" role="alert">
                    {{ fieldErrors.subIdRateLimitMax }}
                  </p>
                </div>
              </div>
            </div>

            <div class="st-settings-block rounded-card border border-line bg-surface p-3.5">
              <div class="flex items-start justify-between gap-4">
                <div class="min-w-0">
                  <div class="flex items-center gap-1">
                    <h4 class="st-settings-block-title">{{ t("settings.forwardedClientIp") }}</h4>
                    <UiHelpTip :title="t('settings.forwardedClientIp')" :text="t('settings.forwardedClientHelp')" />
                  </div>
                  <p class="st-settings-block-desc">{{ t("settings.resolveRealClientIpTrustedProxies") }}</p>
                </div>
                <div class="flex shrink-0 items-center gap-2.5">
                  <UiSwitch v-model="form.trustProxy" :label="t('settings.trustReverseProxyHeaders')" />
                </div>
              </div>
              <div v-if="form.trustProxy" class="mt-3">
                <div class="st-label st-label--required st-label--help">
                  {{ t("settings.trustedProxyIpsCidrs") }}
                  <UiHelpTip :title="t('settings.trustedProxyIpsCidrs')" :text="t('settings.trustedProxyHelp')" example="192.0.2.10, 198.51.100.0/24" />
                </div>
                <el-input
                  v-model="form.trustedProxies"
                  :aria-label="t('settings.trustedProxyIpsCidrs')"
                  :placeholder="t('settings.proxyPlaceholder')"
                  class="mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.trustedProxies) }"
                  :aria-invalid="Boolean(fieldErrors.trustedProxies)"
                />
                <p v-if="fieldErrors.trustedProxies" class="st-field-error" role="alert">
                  {{ fieldErrors.trustedProxies }}
                </p>
                <p v-else class="st-hint">
                  {{ t("settings.trustClientIpHeadersOnlyReverse") }}
                </p>
              </div>
            </div>
          </div>
        </section>

        <section id="settings-geo" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><MapPin class="h-3.5 w-3.5" /></span>
              <h3>{{ t("settings.ipGeolocation") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label">{{ t("settings.lookupMode") }}</label>
                <UiSelect
                  v-model="geoModeValue"
                  :options="GEO_MODE_OPTIONS"
                  :aria-label="t('settings.ipGeolocationLookupMode')"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.geoMode) }"
                  :aria-invalid="Boolean(fieldErrors.geoMode)"
                />
                <p v-if="fieldErrors.geoMode" class="st-field-error" role="alert">{{ fieldErrors.geoMode }}</p>
              </div>
              <div>
                <label class="st-label" :class="{ 'st-label--required': form.geoMode === 'local' }">{{ t("settings.localIpDatabasePath") }}</label>
                <el-input
                  v-model="form.geoLocalDbPath"
                  :aria-label="t('settings.localIpDatabasePath')"
                  class="mono"
                  placeholder="/data/GeoLite2-City.mmdb"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.geoLocalDbPath) }"
                  :aria-invalid="Boolean(fieldErrors.geoLocalDbPath)"
                />
                <p v-if="fieldErrors.geoLocalDbPath" class="st-field-error" role="alert">
                  {{ fieldErrors.geoLocalDbPath }}
                </p>
                <p v-else class="st-hint">{{ t("settings.maxMindGeoLite2CompatibleMmdb") }}</p>
              </div>
            </div>
            <p class="st-hint">
              {{ t("settings.onlineQueryExternalApiFirstLocal") }}
            </p>
          </div>
        </section>

        <section id="settings-data" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--amber"><Database class="h-3.5 w-3.5" /></span>
              <h3>{{ t("settings.logRetention") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label class="st-label st-label--required">{{ t("settings.logRetentionDays") }}</label>
                <el-input-number
                  v-model="form.logRetentionDays"
                  :aria-label="t('settings.logRetentionDays')"
                  :min="1"
                  :max="3650"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.logRetentionDays) }"
                  :aria-invalid="Boolean(fieldErrors.logRetentionDays)"
                />
                <p v-if="fieldErrors.logRetentionDays" class="st-field-error" role="alert">
                  {{ fieldErrors.logRetentionDays }}
                </p>
              </div>
              <div>
                <label class="st-label st-label--required">{{ t("settings.maxLogRows") }}</label>
                <el-input-number
                  v-model="form.logMaxRows"
                  :aria-label="t('settings.maxLogRows')"
                  :min="1000"
                  :max="10000000"
                  class="st-el-number mono"
                  :class="{ 'st-field-invalid': Boolean(fieldErrors.logMaxRows) }"
                  :aria-invalid="Boolean(fieldErrors.logMaxRows)"
                />
                <p v-if="fieldErrors.logMaxRows" class="st-field-error" role="alert">
                  {{ fieldErrors.logMaxRows }}
                </p>
              </div>
            </div>
            <div
              v-if="logStorage"
              class="mt-4 flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-field border border-line bg-soft px-3 py-2 text-[11px] text-ink-3"
            >
              <span>{{ t("settings.currentLogs") }} <strong class="mono text-ink">{{ logStorage.totalLogs.toLocaleString() }}</strong> {{ t("admin.entries") }}</span>
              <span>{{ t("settings.oldest") }} <span class="mono text-ink-2">{{ logStorage.oldestTs ? formatTime(logStorage.oldestTs) : "—" }}</span></span>
              <span>{{ t("settings.latest") }} <span class="mono text-ink-2">{{ logStorage.newestTs ? formatTime(logStorage.newestTs) : "—" }}</span></span>
              <span>{{ t("admin.databaseSize") }} <span class="mono text-ink-2">{{ formatBytes(logStorage.databaseBytes) }}</span></span>
              <span>{{ t("settings.autoCleanedEveryInterval", { interval: formatInterval(logStorage.cleanupIntervalSec) }) }}</span>
              <span v-if="logStorage.expiredLogs + logStorage.overLimitLogs > 0" class="font-medium text-warn">
                {{ t("settings.pendingCleanupCount", { count: (logStorage.expiredLogs + logStorage.overLimitLogs).toLocaleString(localeTag()) }) }}
              </span>
            </div>
            <p class="st-hint">{{ t("settings.seeSecurityMaintenanceStorageDataDetailed") }}</p>
          </div>
        </section>

        <section id="settings-converters" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Layers class="h-3.5 w-3.5" /></span>
              <div>
                <h3>{{ t("settings.converterSettings") }}</h3>
                <p class="st-settings-block-desc">{{ t("settings.settingsChanged") }}</p>
              </div>
            </div>
            <UiButton type="button" variant="quiet" size="sm" @click="emit('openConverters')">
              {{ t("settings.goManagedConverters") }}
            </UiButton>
          </header>
        </section>
      </form>
    </template>


  </div>
</template>
