<script setup lang="ts">
import { t } from "@shared/i18n";
import type { ProxyCheckResult, RuntimeSettings } from "@shared/types";
import { Globe, Monitor, Network, RefreshCw, ShieldCheck, Wifi, Zap } from "lucide-vue-next";
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import type { ComponentPublicInstance } from "vue";
import { api } from "../api";
import { useDraft } from "../composables/useDraft";
import { DEFAULT_SETTINGS } from "../settingsDefaults";
import DraftSaveBar from "./ui/DraftSaveBar.vue";
import UiButton from "./ui/UiButton.vue";
import UiHelpTip from "./ui/UiHelpTip.vue";
import UiPageLoading from "./ui/UiPageLoading.vue";

const emit = defineEmits<{
  notify: [msg: string, tone?: "ok" | "err"];
  dirtyChange: [dirty: boolean, count: number];
}>();

const {
  draft: form,
  dirty,
  dirtyCount,
  commit,
  reset,
} = useDraft<RuntimeSettings>(DEFAULT_SETTINGS);

const loading = ref(true);
const loaded = ref(false);
const loadError = ref("");
const saving = ref(false);
const saveError = ref("");
const fieldErrors = reactive<Record<string, string>>({});

const PROXY_SCHEMES = ["http:", "https:", "socks5:", "socks5h:"];
const MAX_PROXY_URL_CHARS = 2048;
const MAX_PROXY_BYPASS_CHARS = 4096;
const MAX_PROXY_BYPASS_ENTRIES = 256;

function clearFieldErrors() {
  for (const key of Object.keys(fieldErrors)) delete fieldErrors[key];
}

watch(
  () => form.proxyUrl,
  () => {
    delete fieldErrors.proxyUrl;
    saveError.value = "";
  },
);
watch(
  () => form.proxyBypass,
  () => {
    delete fieldErrors.proxyBypass;
    saveError.value = "";
  },
);
watch(
  () => form.proxyMode,
  (mode) => {
    if (mode !== "proxy") delete fieldErrors.proxyUrl;
    saveError.value = "";
  },
);

// 草稿改动后旧的检测结果不再可信，直接收起，避免误读。
watch(
  [() => form.proxyMode, () => form.proxyUrl, () => form.proxyBypass],
  () => {
    proxyCheckResult.value = null;
    proxyCheckError.value = "";
  },
);

watch(
  [dirty, dirtyCount],
  ([isDirty, count]) => emit("dirtyChange", isDirty, isDirty ? count : 0),
  { immediate: true },
);
onBeforeUnmount(() => emit("dirtyChange", false, 0));

type ProxyMode = RuntimeSettings["proxyMode"];

// 三种出口方式以分段控件呈现：系统代理 / 直连 / 自定义代理。
const PROXY_MODE_VALUES: ProxyMode[] = ["system", "direct", "proxy"];
const PROXY_MODES = computed<
  { value: ProxyMode; label: string; hint: string; icon: typeof Monitor }[]
>(() => [
  { value: "system", label: t("network.systemProxy"), hint: t("network.followSystemVariablesSuchHttpProxy"), icon: Monitor },
  { value: "direct", label: t("common.direct"), hint: t("network.ignoreEveryProxyConnectDirectly"), icon: Zap },
  { value: "proxy", label: t("network.customProxy"), hint: t("network.useCustomAddressBelow"), icon: Globe },
]);
const isProxyMode = computed(() => form.proxyMode === "proxy");
const modeButtons = ref<(HTMLButtonElement | null)[]>([]);
const proxyChecking = ref(false);
const proxyCheckResult = ref<ProxyCheckResult | null>(null);
const proxyCheckError = ref("");
const hasProxyCheck = computed(() => Boolean(proxyCheckResult.value || proxyCheckError.value));
const proxyCheckModeLabel = computed(
  () =>
    PROXY_MODES.value.find((option) => option.value === proxyCheckResult.value?.mode)?.label ??
    proxyCheckResult.value?.mode ??
    "",
);
const proxyExitLocation = computed(() => {
  const geo = proxyCheckResult.value?.exit.geo;
  if (!geo) return "";
  const parts = [geo.country, geo.region, geo.city].filter(
    (part): part is string => Boolean(part && part.trim()),
  );
  return [...new Set(parts)].join(" · ");
});
const proxyExitOperator = computed(() => {
  const geo = proxyCheckResult.value?.exit.geo;
  if (!geo) return "";
  const parts: string[] = [];
  for (const value of [geo.isp, geo.organization]) {
    if (value && value.trim() && !parts.includes(value)) parts.push(value);
  }
  if (typeof geo.asn === "number") parts.push(`AS${geo.asn}`);
  return parts.join(" · ");
});
const proxyCheckSystemRows = computed(() => {
  const system = proxyCheckResult.value?.system;
  if (!system) return [];
  return [
    { label: "HTTP_PROXY", value: system.httpProxy },
    { label: "HTTPS_PROXY", value: system.httpsProxy },
    { label: "ALL_PROXY", value: system.allProxy },
    { label: "NO_PROXY", value: system.noProxy },
  ].filter((row) => row.value);
});

function setModeButtonRef(el: Element | ComponentPublicInstance | null, index: number) {
  modeButtons.value[index] = el instanceof HTMLButtonElement ? el : null;
}

function setProxyMode(next: ProxyMode) {
  if (form.proxyMode === next) return;
  form.proxyMode = next;
}

async function runProxyCheck() {
  if (proxyChecking.value) return;
  proxyChecking.value = true;
  proxyCheckError.value = "";
  try {
    proxyCheckResult.value = await api.checkProxy({
      proxyMode: form.proxyMode,
      proxyUrl: form.proxyUrl.trim(),
      proxyBypass: form.proxyBypass.trim(),
    });
  } catch (err) {
    proxyCheckResult.value = null;
    proxyCheckError.value = err instanceof Error ? err.message : t("common.unknownError");
  } finally {
    proxyChecking.value = false;
  }
}

function onProxyModeKeydown(event: KeyboardEvent) {
  const order = PROXY_MODES.value.map((option) => option.value);
  const current = order.indexOf(form.proxyMode);
  let next = current;
  switch (event.key) {
    case "ArrowRight":
    case "ArrowDown":
      next = (current + 1) % order.length;
      break;
    case "ArrowLeft":
    case "ArrowUp":
      next = (current - 1 + order.length) % order.length;
      break;
    case "Home":
      next = 0;
      break;
    case "End":
      next = order.length - 1;
      break;
    default:
      return;
  }
  event.preventDefault();
  form.proxyMode = order[next]!;
  void nextTick(() => modeButtons.value[next]?.focus());
}

function validateProxyUrl(raw: string, mode: ProxyMode): string {
  const value = raw.trim();
  if (!value) return mode === "proxy" ? t("network.enterProxyUrlCustomProxyMode") : "";
  if (value.length > MAX_PROXY_URL_CHARS) {
    return t("network.proxyUrlCannotExceedMaxCharacters", { max: MAX_PROXY_URL_CHARS });
  }
  try {
    const url = new URL(value);
    if (!PROXY_SCHEMES.includes(url.protocol.toLowerCase())) {
      return t("network.proxyUrlOnlySupportsHttpHttps");
    }
    if (!url.hostname) return t("network.proxyUrlMissingHostname");
    if ((url.pathname && url.pathname !== "/") || url.search || url.hash) {
      return t("network.proxyUrlCannotContainPathQuery");
    }
  } catch {
    return t("network.invalidProxyUrlFormat");
  }
  return "";
}

function validateBypass(raw: string): string {
  const value = raw.trim();
  if (!value) return "";
  if (value.length > MAX_PROXY_BYPASS_CHARS) {
    return t("network.proxyBypassListCannotExceedMax", { max: MAX_PROXY_BYPASS_CHARS });
  }
  const entries = value.split(/[,\s;]+/).filter(Boolean);
  if (entries.length > MAX_PROXY_BYPASS_ENTRIES) {
    return t("network.proxyBypassListSupportsUp256");
  }
  return "";
}

function collectErrors(): Record<string, string> {
  const errors: Record<string, string> = {};
  if (form.proxyMode !== "proxy") return errors;
  const urlError = validateProxyUrl(form.proxyUrl, form.proxyMode);
  if (urlError) errors.proxyUrl = urlError;
  const bypassError = validateBypass(form.proxyBypass);
  if (bypassError) errors.proxyBypass = bypassError;
  return errors;
}

async function scrollToFirstError() {
  await nextTick();
  const formEl = document.getElementById("network-form");
  const target = formEl?.querySelector<HTMLElement>(".st-field-invalid, .st-field-error");
  target?.scrollIntoView({ block: "center", behavior: "smooth" });
}

async function loadSettings() {
  loading.value = true;
  loadError.value = "";
  try {
    const settings = { ...DEFAULT_SETTINGS, ...(await api.getSettings()) };
    if (!PROXY_MODE_VALUES.some((mode) => mode === settings.proxyMode)) {
      settings.proxyMode = "direct";
    }
    commit(settings);
    loaded.value = true;
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    loadError.value = message;
    if (loaded.value) {
      emit("notify", t("network.failedLoadNetworkSettingsReason", { reason: message }), "err");
    }
  } finally {
    loading.value = false;
  }
}

async function save() {
  if (saving.value || !dirty.value) return;
  const errors = collectErrors();
  clearFieldErrors();
  Object.assign(fieldErrors, errors);
  saveError.value = "";
  if (Object.keys(errors).length > 0) {
    await scrollToFirstError();
    return;
  }
  saving.value = true;
  try {
    const saved = await api.saveSettings({
      ...form,
      proxyUrl: form.proxyUrl.trim(),
      proxyBypass: form.proxyBypass.trim(),
    });
    commit({ ...DEFAULT_SETTINGS, ...saved });
    emit("notify", t("network.networkSettingsSavedAppliedImmediately"), "ok");
  } catch (err) {
    const message = err instanceof Error ? err.message : t("common.unknownError");
    if (/绕过|不使用代理|bypass/i.test(message)) {
      clearFieldErrors();
      fieldErrors.proxyBypass = message;
      await scrollToFirstError();
    } else if (/代理|proxy/i.test(message)) {
      clearFieldErrors();
      fieldErrors.proxyUrl = message;
      await scrollToFirstError();
    } else {
      saveError.value = message;
      await nextTick();
      document.getElementById("network-form")?.scrollIntoView({ block: "start", behavior: "smooth" });
    }
  } finally {
    saving.value = false;
  }
}

function discardChanges() {
  if (saving.value || !dirty.value) return;
  reset();
  clearFieldErrors();
  saveError.value = "";
  emit("notify", t("admin.discardedUnsavedChanges"), "ok");
}

onMounted(() => {
  void loadSettings();
});
</script>

<template>
  <div class="st-page st-settings-page st-network-page">
    <DraftSaveBar
      :dirty="dirty"
      :dirty-count="dirtyCount"
      :saving="saving"
      :hint="t('admin.takesEffectImmediatelyAfterSavingPress')"
      :compact-hint="t('admin.takesEffectImmediatelyAfterSaving')"
      :save-label="t('admin.saveSettings')"
      @save="save"
      @reset="discardChanges"
    />

    <UiPageLoading v-if="loading && !loaded" :label="t('network.loadingNetworkSettings')" />

    <div
      v-else-if="loadError && !loaded"
      class="st-card flex flex-col items-center gap-3 px-5 py-14 text-center"
    >
      <p class="text-sm font-medium text-danger">{{ t("network.failedLoadNetworkSettingsReason", { reason: loadError }) }}</p>
      <UiButton @click="loadSettings" variant="quiet" size="sm">
        <RefreshCw class="h-3.5 w-3.5" />
        {{ t("common.reload") }}
      </UiButton>
    </div>

    <template v-else>
      <form id="network-form" class="st-settings-grid" @submit.prevent="save">
        <el-alert
          v-if="saveError"
          :title="t('admin.failedSaveSettingsError', { error: saveError })"
          type="error"
          :closable="false"
          show-icon
          class="st-el-alert lg:col-span-2"
        />

        <section id="settings-network" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head st-network-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><Network class="h-3.5 w-3.5" /></span>
              <div>
                <h3>{{ t("network.networkProxy") }}</h3>
                <p class="st-network-head-desc">{{ t("network.chooseHowSubgateSendsOutboundHttp") }}</p>
              </div>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="st-network-modes" role="radiogroup" :aria-label="t('network.outboundNetworkMode')">
              <button
                v-for="(option, index) in PROXY_MODES"
                :key="option.value"
                :ref="(el) => setModeButtonRef(el, index)"
                type="button"
                role="radio"
                class="st-network-mode"
                :class="{ 'is-active': form.proxyMode === option.value }"
                :aria-checked="form.proxyMode === option.value"
                :tabindex="form.proxyMode === option.value ? 0 : -1"
                @click="setProxyMode(option.value)"
                @keydown="onProxyModeKeydown"
              >
                <span class="st-network-mode-icon" aria-hidden="true">
                  <component :is="option.icon" />
                </span>
                <span class="st-network-mode-copy">
                  <strong>{{ option.label }}</strong>
                  <small>{{ option.hint }}</small>
                </span>
              </button>
            </div>

            <div
              class="st-network-reveal"
              :class="{ 'is-open': isProxyMode }"
              :inert="!isProxyMode"
              :aria-hidden="!isProxyMode"
            >
              <div class="st-network-reveal-inner">
                <div class="st-network-fields">
                  <div class="st-network-field">
                    <label class="st-label st-label--required" for="network-proxy-url">{{ t("network.proxyUrl") }}</label>
                    <el-input
                      id="network-proxy-url"
                      v-model="form.proxyUrl"
                      class="mono"
                      placeholder="http://127.0.0.1:7890"
                      :aria-label="t('network.proxyUrl')"
                      :class="{ 'st-field-invalid': Boolean(fieldErrors.proxyUrl) }"
                      :aria-invalid="Boolean(fieldErrors.proxyUrl)"
                    />
                    <p v-if="fieldErrors.proxyUrl" class="st-field-error" role="alert">
                      {{ fieldErrors.proxyUrl }}
                    </p>
                    <p v-else class="st-hint">
                      {{ t("network.commonFormsHttp12700") }}
                    </p>
                  </div>

                  <div class="st-network-field">
                    <div class="st-label st-label--help">
                      <label for="network-proxy-bypass">{{ t("network.proxyBypassOptional") }}</label>
                      <UiHelpTip :title="t('admin.ipCidr')" :text="t('admin.cidrHelp')" example="192.0.2.0/24" />
                    </div>
                    <el-input
                      id="network-proxy-bypass"
                      v-model="form.proxyBypass"
                      type="textarea"
                      :rows="3"
                      class="mono"
                      placeholder="example.com, .internal, 192.168.1.0/24"
                      :aria-label="t('network.proxyBypassOptional')"
                      :class="{ 'st-field-invalid': Boolean(fieldErrors.proxyBypass) }"
                      :aria-invalid="Boolean(fieldErrors.proxyBypass)"
                    />
                    <p v-if="fieldErrors.proxyBypass" class="st-field-error" role="alert">
                      {{ fieldErrors.proxyBypass }}
                    </p>
                    <p v-else class="st-hint">
                      {{ t("network.supportsDomainsIncludingSubdomainsIpsCidr") }}
                    </p>
                  </div>
                </div>
              </div>
            </div>

            <div class="st-network-check-bar">
              <p class="st-network-foot">
                {{ t("network.systemProxyReadsHttpProxyHttps") }}
              </p>
              <UiButton
                type="button"
                variant="quiet"
                size="sm"
                :loading="proxyChecking"
                :disabled="proxyChecking"
                @click="runProxyCheck"
              >
                <Wifi class="h-3.5 w-3.5" />
                {{ proxyChecking ? t("network.checking") : t("network.checkExit") }}
              </UiButton>
            </div>

            <div class="st-network-reveal" :class="{ 'is-open': hasProxyCheck }">
              <div class="st-network-reveal-inner">
                <div class="st-network-check">
                  <p v-if="proxyCheckError" class="st-field-error" role="alert">{{ proxyCheckError }}</p>
                  <template v-else-if="proxyCheckResult">
                    <p class="st-network-check-head">
                      {{ dirty ? t("network.exitCheckUnsavedDraft") : t("network.exitCheckSavedSettings") }} · {{ proxyCheckModeLabel }}
                    </p>
                    <div v-if="proxyCheckResult.exit.ok" class="st-network-exit">
                      <span class="st-network-exit-label">{{ t("network.exitIp") }}</span>
                      <strong class="st-network-exit-ip mono">{{ proxyCheckResult.exit.ip }}</strong>
                      <p v-if="proxyExitLocation" class="st-network-exit-geo">{{ proxyExitLocation }}</p>
                      <p v-if="proxyExitOperator" class="st-network-exit-isp">{{ proxyExitOperator }}</p>
                      <p class="st-network-check-meta">
                        {{
                          t("network.sourceSourceMsMs", {
                            source: proxyCheckResult.exit.source,
                            ms: proxyCheckResult.exit.elapsedMs,
                          })
                        }}
                      </p>
                    </div>
                    <p v-else class="st-field-error" role="alert">
                      {{ proxyCheckResult.exit.error || t("network.couldNotReadExitIp") }}
                    </p>
                    <div v-if="proxyCheckSystemRows.length" class="st-network-check-env">
                      <div
                        v-for="row in proxyCheckSystemRows"
                        :key="row.label"
                        class="st-network-check-env-row"
                      >
                        <span>{{ row.label }}</span>
                        <span class="mono break-all">{{ row.value }}</span>
                      </div>
                    </div>
                    <p v-else-if="proxyCheckResult.mode === 'system'" class="st-hint">
                      {{ t("network.noSystemProxyEnvironmentVariablesDetected") }}
                    </p>
                  </template>
                </div>
              </div>
            </div>
          </div>
        </section>

        <section id="settings-network-scope" class="st-card st-settings-section lg:col-span-2">
          <header class="st-settings-section-head">
            <div class="st-settings-head-main">
              <span class="st-head-icon st-head-icon--blue"><ShieldCheck class="h-3.5 w-3.5" /></span>
              <h3>{{ t("network.proxyScope") }}</h3>
            </div>
          </header>
          <div class="st-settings-section-body">
            <div class="st-network-scope">
              <div class="st-network-scope-card">
                <h4>{{ t("network.routedThroughProxy") }}</h4>
                <ul>
                  <li>{{ t("network.externalRuleUrlsRulesetFetchingRule") }}</li>
                  <li>{{ t("network.fetchScope") }}</li>
                  <li>{{ t("network.versionChecksBackendProbes") }}</li>
                  <li>{{ t("network.backendHttpRequestsSuchRegistryDigest") }}</li>
                </ul>
              </div>
              <div class="st-network-scope-card">
                <h4>{{ t("network.alwaysDirect") }}</h4>
                <ul>
                  <li>{{ t("network.localNetworkHint") }}</li>
                  <li>{{ t("network.addressesMatchedNoProxySystemProxy") }}</li>
                  <li>{{ t("network.dockerEngineApiManagedContainerHealth") }}</li>
                </ul>
              </div>
            </div>
            <p class="st-hint mt-3">
              {{ t("network.noteCustomSystemProxyModeActive") }}
            </p>
            <p class="st-hint mt-1.5">
              {{ t("network.hostRunsOpenClashMihomoFake") }}
            </p>
          </div>
        </section>
      </form>
    </template>
  </div>
</template>

<style scoped>
.st-network-head-desc {
  margin: 3px 0 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
}

.st-network-modes {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px;
  min-width: 0;
}

.st-network-mode {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  min-width: 0;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  text-align: left;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background-color var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease),
    color var(--st-t-fast) var(--st-ease);
}

.st-network-mode:hover {
  border-color: var(--st-line-2);
  background: var(--st-bg);
}

.st-network-mode.is-active {
  border-color: color-mix(in srgb, var(--st-brand) 42%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand) 8%, var(--st-bg));
  color: var(--st-ink);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--st-brand) 12%, transparent);
}

.st-network-mode:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}

.st-network-mode-icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 28px;
  height: 28px;
  border-radius: 9px;
  background: var(--st-bg);
  color: var(--st-ink-3);
}

.st-network-mode.is-active .st-network-mode-icon {
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
}

.st-network-mode-icon svg {
  width: 16px;
  height: 16px;
}

.st-network-mode-copy {
  display: grid;
  gap: 2px;
  min-width: 0;
}

.st-network-mode-copy strong {
  color: inherit;
  font-size: 13px;
  font-weight: 650;
  line-height: 1.4;
}

.st-network-mode-copy small {
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.45;
  overflow-wrap: anywhere;
}

/* 高度 + 透明度过渡：展开代理字段时页面平滑撑开，避免整块跳动。 */
.st-network-reveal {
  display: grid;
  grid-template-rows: 0fr;
  min-width: 0;
  opacity: 0;
  visibility: hidden;
  transition:
    grid-template-rows 0.38s cubic-bezier(0.22, 1, 0.36, 1),
    opacity 0.22s var(--st-ease),
    visibility 0s linear 0.38s;
}

.st-network-reveal.is-open {
  grid-template-rows: 1fr;
  opacity: 1;
  visibility: visible;
  transition:
    grid-template-rows 0.38s cubic-bezier(0.22, 1, 0.36, 1),
    opacity 0.28s var(--st-ease) 0.04s,
    visibility 0s linear 0s;
}

.st-network-reveal-inner {
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}

.st-network-fields {
  display: grid;
  gap: 16px;
  padding-top: 16px;
}

.st-network-check-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px 12px;
  margin-top: 14px;
}

.st-network-foot {
  flex: 1 1 240px;
  margin: 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.st-network-check {
  display: grid;
  gap: 8px;
  margin-top: 12px;
  padding: 12px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}

.st-network-check-head {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}

.st-network-check-env {
  display: grid;
  gap: 4px;
}

.st-network-check-env-row {
  display: flex;
  gap: 8px;
  min-width: 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.st-network-check-env-row > span:first-child {
  flex: none;
  color: var(--st-ink-3);
}

.st-network-exit {
  display: grid;
  gap: 2px;
  min-width: 0;
}

.st-network-exit-label {
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
}

.st-network-exit-ip {
  color: var(--st-ink);
  font-size: 19px;
  font-weight: 700;
  line-height: 1.3;
  overflow-wrap: anywhere;
}

.st-network-exit-geo {
  margin: 2px 0 0;
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 600;
  line-height: 1.45;
}

.st-network-exit-isp {
  margin: 0;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.st-network-check-meta {
  margin: 2px 0 0;
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}

@media (prefers-reduced-motion: reduce) {
  .st-network-reveal,
  .st-network-reveal.is-open {
    transition: none;
  }
}

.st-network-field {
  display: grid;
  gap: 6px;
  min-width: 0;
}

.st-network-scope {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}

.st-network-scope-card {
  min-width: 0;
  padding: 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}

.st-network-scope-card h4 {
  margin: 0;
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 700;
}

.st-network-scope-card ul {
  display: grid;
  gap: 5px;
  margin: 8px 0 0;
  padding-left: 18px;
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

@media (max-width: 639px) {
  .st-network-head {
    flex-wrap: wrap;
  }

  .st-network-modes {
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
  }

  .st-network-mode {
    align-items: center;
    padding: 10px 12px;
  }

  .st-network-check-bar {
    flex-direction: column;
    align-items: stretch;
  }

  .st-network-check-bar .st-network-foot {
    flex: none;
  }

  .st-network-exit-ip {
    font-size: 16px;
  }

  .st-network-check-meta {
    font-size: 11px;
  }

  .st-network-scope {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
