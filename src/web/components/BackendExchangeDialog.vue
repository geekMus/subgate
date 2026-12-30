<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BackendExchange } from "@shared/types";
import {
  ArrowLeftRight,
  Info,
  KeyRound,
  Link2,
  RefreshCw,
  ShieldCheck,
  TriangleAlert,
} from "lucide-vue-next";
import { computed, onMounted, shallowRef } from "vue";
import { api } from "../api";
import { backendExchangeInput, formatTargetName, parseSurgeVersions, validCallbackBase } from "../backendExchange";
import { exchangeReasonLabel } from "../exchangeReason";
import { formatBytes, formatTime } from "../format";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiHelpTip from "./ui/UiHelpTip.vue";
import UiSwitch from "./ui/UiSwitch.vue";

const props = defineProps<{ backendId: number; name: string; https: boolean }>();
const emit = defineEmits<{ close: []; updated: []; notify: [msg: string, tone: "ok" | "err"] }>();
const open = shallowRef(true);
const busy = shallowRef<"load" | "save" | "probe" | null>(null);
const current = shallowRef<BackendExchange | null>(null);
const mode = shallowRef<BackendExchange["mode"]>("auto");
const callbackBase = shallowRef("");
const outbound = shallowRef("");
const clear = shallowRef(false);

const modeCards = computed(() => [
  {
    value: "auto" as const,
    label: t("admin.autoDetect"),
    tag: t("publicPage.default"),
    desc: t("exchange.modeAutoDesc"),
    disabled: false,
  },
  {
    value: "private_pull" as const,
    label: t("exchange.privatePull"),
    tag: t("exchange.tagInternal"),
    desc: t("exchange.modePrivateDesc"),
    disabled: false,
  },
  {
    value: "native_push" as const,
    label: t("exchange.nativePush"),
    tag: t("exchange.tagHttps"),
    desc: t("exchange.modeNativeDesc"),
    disabled: !props.https,
  },
  {
    value: "legacy" as const,
    label: t("exchange.legacyOnly"),
    tag: t("exchange.tagLegacy"),
    desc: t("exchange.modeLegacyDesc"),
    disabled: false,
  },
]);

const transport = computed(() => {
  const tr = current.value?.transport;
  if (tr === "legacy") return t("exchange.legacy");
  if (tr === "private_pull") return t("exchange.privatePull");
  if (tr === "native_push") return t("exchange.nativePush");
  return t("exchange.badgeUnchecked");
});

const dirty = computed(() => !!current.value && (
  mode.value !== current.value.mode || callbackBase.value.trim() !== current.value.callbackBase ||
  !!outbound.value.trim() || clear.value
));
const invalidBase = computed(() => !validCallbackBase(callbackBase.value));
const invalidOutbound = computed(() => !clear.value && !/^[!-~]{0,512}$/.test(outbound.value.trim()));
const canSave = computed(() => dirty.value && !invalidBase.value && !invalidOutbound.value &&
  (props.https || (mode.value !== "native_push" && (clear.value || !outbound.value.trim()))));

const hasDetails = computed(() => {
  const cur = current.value;
  if (!cur) return false;
  return Boolean(cur.targets?.length || cur.protocols?.length || cur.features?.length);
});

const isPrivateRelevant = computed(() =>
  mode.value === "private_pull" || (mode.value === "auto" && current.value?.transport === "private_pull"),
);

function capabilityLabel(supported: boolean) {
  if (current.value?.checkedAt == null) return t("common.unknown");
  return supported ? t("exchange.supported") : t("exchange.unsupported");
}

function capabilityCls(supported: boolean) {
  if (current.value?.checkedAt == null) return "is-muted";
  return supported ? "is-ok" : "is-warn";
}

function featureLabel(raw: string): string {
  if (raw.startsWith("surge:")) {
    return parseSurgeVersions([raw]) || raw;
  }
  switch (raw) {
    case "canonical-nodes": return t("exchange.featCanonicalNodes");
    case "cascade-v2": return t("exchange.featCascadeV2");
    case "local-rules": return t("exchange.featLocalRules");
    case "local-filters": return t("exchange.featLocalFilters");
    case "source-tags": return t("exchange.featSourceTags");
    case "local-names": return t("exchange.featLocalNames");
    case "strict-identity": return t("exchange.featStrictIdentity");
    default: return raw;
  }
}

const reason = computed(() => exchangeReasonLabel(current.value?.reason));

function selectMode(value: BackendExchange["mode"], disabled: boolean) {
  if (busy.value || disabled) return;
  mode.value = value;
}

async function run(action: "load" | "save" | "probe") {
  if (busy.value || !open.value) return;
  const id = props.backendId;
  busy.value = action;
  try {
    if (action === "save") {
      if (!canSave.value) return;
      await api.saveBackendExchange(id, backendExchangeInput(mode.value, callbackBase.value, outbound.value, clear.value));
      outbound.value = "";
      clear.value = false;
      emit("updated");
      if (open.value) emit("notify", t("exchange.saved"), "ok");
    } else if (action === "probe") {
      if (dirty.value) return;
      await api.probeBackendExchange(id);
      emit("updated");
    }
    if (!open.value) return;
    busy.value = "load";
    const { items } = await api.exchangeBackends();
    current.value = items.find((item) => item.id === id) ?? null;
    if (current.value) {
      mode.value = current.value.mode;
      callbackBase.value = current.value.callbackBase;
    }
  } catch {
    if (busy.value === "load") current.value = null;
    else if (open.value) emit("notify", action === "probe" ? t("exchange.probeFailed") : t("exchange.changeFailed"), "err");
  } finally {
    busy.value = null;
  }
}

function close() {
  outbound.value = "";
  open.value = false;
}

onMounted(() => run("load"));
</script>

<template>
  <UiDialog
    :open="open"
    :title="t('exchange.backendTitle', { name })"
    :description="t('exchange.dialogDesc')"
    size="lg"
    @update:open="close"
    @closed="emit('close')"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--teal" aria-hidden="true">
        <ArrowLeftRight class="h-4 w-4" />
      </span>
    </template>

    <div
      v-if="current"
      class="st-exd-body"
      @keydown.ctrl.s.prevent="run('save')"
      @keydown.meta.s.prevent="run('save')"
    >
      <!-- Section 1: Current status & negotiated capabilities -->
      <section class="st-exd-card" aria-live="polite">
        <div class="st-exd-card-head">
          <div class="st-exd-status-group">
            <span class="st-exd-status-title">{{ t("exchange.transport") }}：{{ transport }}</span>
            <span
              v-if="current.version != null"
              class="st-exd-ver"
              :class="current.version >= 2 ? 'is-v2' : 'is-v1'"
            >
              v{{ current.version }}
            </span>
            <span class="st-exd-time">
              {{
                current.checkedAt === null
                  ? t("admin.notCheckedYet")
                  : t("backends.lastCheckedTime", { time: formatTime(current.checkedAt) })
              }}
            </span>
          </div>
          <UiButton
            type="button"
            variant="quiet"
            size="sm"
            :disabled="!!busy || dirty"
            :loading="busy === 'probe'"
            @click="run('probe')"
          >
            <RefreshCw class="h-3.5 w-3.5" />
            {{ t("exchange.probe") }}
          </UiButton>
        </div>

        <div class="st-exd-kpis">
          <div class="st-exd-kpi">
            <div class="st-exd-kpi-label">
              <span>{{ t("nodeMask.mask") }}</span>
              <UiHelpTip
                :title="t('nodeMask.mask')"
                :text="t('exchange.helpMask')"
                placement="top"
              />
            </div>
            <span class="st-exd-kpi-pill" :class="capabilityCls(current.mask)">
              {{ capabilityLabel(current.mask) }}
            </span>
          </div>

          <div class="st-exd-kpi">
            <div class="st-exd-kpi-label">
              <span>{{ t("exchange.ruleSnapshot") }}</span>
              <UiHelpTip
                :title="t('exchange.ruleSnapshot')"
                :text="t('exchange.helpRuleSnapshot')"
                placement="top"
              />
            </div>
            <span class="st-exd-kpi-pill" :class="capabilityCls(current.ruleSnapshot)">
              {{ capabilityLabel(current.ruleSnapshot) }}
            </span>
          </div>

          <div class="st-exd-kpi">
            <div class="st-exd-kpi-label">
              <span>{{ t("exchange.maxBytes") }}</span>
              <UiHelpTip
                :title="t('exchange.maxBytes')"
                :text="t('exchange.helpMaxBytes')"
                placement="top"
              />
            </div>
            <span class="st-exd-kpi-val mono">
              {{ current.maxBytes == null ? "—" : formatBytes(current.maxBytes) }}
            </span>
          </div>
        </div>

        <div v-if="hasDetails" class="st-exd-details">
          <div v-if="current.targets?.length" class="st-exd-detail-row">
            <span class="st-exd-detail-label">
              {{ t("exchange.targets") }}
              <span class="st-exd-detail-count mono">{{ current.targets.length }}</span>
            </span>
            <div class="st-exd-chips">
              <span v-for="tgt in current.targets" :key="tgt" class="st-exd-chip">
                {{ formatTargetName(tgt) }}
              </span>
            </div>
          </div>

          <div v-if="current.protocols?.length" class="st-exd-detail-row">
            <span class="st-exd-detail-label">
              {{ t("exchange.protocols") }}
              <span class="st-exd-detail-count mono">{{ current.protocols.length }}</span>
            </span>
            <div class="st-exd-chips">
              <span v-for="proto in current.protocols" :key="proto" class="st-exd-chip mono">
                {{ proto }}
              </span>
            </div>
          </div>

          <div v-if="current.features?.length" class="st-exd-detail-row">
            <span class="st-exd-detail-label">
              <span>{{ t("exchange.features") }}</span>
              <UiHelpTip
                :title="t('exchange.features')"
                :text="t('exchange.helpFeatures')"
                placement="top"
              />
            </span>
            <div class="st-exd-chips">
              <span
                v-for="feat in current.features"
                :key="feat"
                class="st-exd-chip is-accent"
                :title="feat"
              >
                {{ featureLabel(feat) }}
              </span>
            </div>
          </div>
        </div>

        <div v-if="reason" class="st-exd-notice is-warn" role="status">
          <TriangleAlert class="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{{ reason }}</span>
        </div>
        <div v-if="dirty" class="st-exd-notice is-info" role="status">
          <Info class="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>{{ t("exchange.saveBeforeProbe") }}</span>
        </div>
      </section>

      <!-- Section 2: Transfer mode radio cards -->
      <section class="st-exd-section">
        <div class="st-exd-label-row">
          <ShieldCheck class="h-3.5 w-3.5 text-ink-3" aria-hidden="true" />
          <span class="st-exd-section-title">{{ t("exchange.mode") }}</span>
          <UiHelpTip
            :title="t('exchange.mode')"
            :text="t('exchange.helpMode')"
            :width="328"
            placement="top"
          />
        </div>

        <div class="st-exd-mode-grid" role="radiogroup" :aria-label="t('exchange.mode')">
          <button
            v-for="option in modeCards"
            :key="option.value"
            type="button"
            role="radio"
            :aria-checked="mode === option.value"
            :disabled="!!busy || option.disabled"
            class="st-exd-mode-card"
            :class="[
              `is-${option.value}`,
              { 'is-selected': mode === option.value, 'is-disabled': option.disabled },
            ]"
            @click="selectMode(option.value, option.disabled)"
          >
            <div class="st-exd-mode-top">
              <span class="st-exd-radio" aria-hidden="true">
                <span class="st-exd-radio-dot"></span>
              </span>
              <span class="st-exd-mode-name">{{ option.label }}</span>
              <span class="st-exd-mode-tag">{{ option.tag }}</span>
            </div>
            <p class="st-exd-mode-desc">{{ option.desc }}</p>
          </button>
        </div>

        <p v-if="!https" class="st-hint !mt-0">{{ t("exchange.httpsRequired") }}</p>
      </section>

      <!-- Section 3: Advanced connection & auth -->
      <section class="st-exd-section">
        <div class="st-exd-field">
          <div class="st-exd-field-head">
            <div class="st-exd-label-row">
              <Link2 class="h-3.5 w-3.5 text-ink-3" aria-hidden="true" />
              <label class="st-label !mb-0" for="exchange-callback">{{ t("exchange.callbackBase") }}</label>
              <UiHelpTip
                :title="t('exchange.callbackBase')"
                :text="t('exchange.helpCallbackBase')"
                :width="320"
                placement="top"
              />
            </div>
            <span v-if="isPrivateRelevant" class="st-exd-scope-tag">{{ t("exchange.scopePrivatePull") }}</span>
          </div>
          <el-input
            id="exchange-callback"
            v-model="callbackBase"
            class="mono"
            placeholder="http://subgate:27104"
            :disabled="!!busy"
            :aria-invalid="invalidBase"
            :class="{ 'st-field-invalid': invalidBase }"
            autocomplete="off"
          />
          <p v-if="invalidBase" class="st-field-error" role="alert">{{ t("exchange.invalidCallback") }}</p>
          <p v-else class="st-hint">{{ t("exchange.callbackHint") }}</p>
        </div>

        <div class="st-exd-field">
          <div class="st-exd-field-head">
            <div class="st-exd-label-row">
              <KeyRound class="h-3.5 w-3.5 text-ink-3" aria-hidden="true" />
              <label class="st-label !mb-0" for="exchange-outbound">{{ t("exchange.outbound") }}</label>
              <UiHelpTip
                :title="t('exchange.outbound')"
                :text="t('exchange.helpOutbound')"
                :width="320"
                placement="top"
              />
            </div>
            <span v-if="current.hasCredential" class="st-exd-scope-tag is-ok">{{ t("exchange.credConfigured") }}</span>
          </div>
          <el-input
            id="exchange-outbound"
            v-model="outbound"
            type="password"
            autocomplete="new-password"
            class="mono"
            :disabled="!!busy || clear || !https"
            :aria-invalid="invalidOutbound"
            :placeholder="current.hasCredential ? t('exchange.keepCredential') : t('admin.notConfigured')"
          />
          <p v-if="invalidOutbound" role="alert" class="st-field-error">{{ t("exchange.invalidOutbound") }}</p>
          <p v-else class="st-hint">{{ t("exchange.outboundHint") }}</p>
          <label v-if="current.hasCredential" class="st-exd-clear-row">
            <UiSwitch v-model="clear" :label="t('exchange.clearCredential')" :disabled="!!busy" />
            <span>{{ t("exchange.clearCredential") }}</span>
          </label>
        </div>
      </section>
    </div>

    <div v-else class="st-exd-state" role="status">
      <span>{{ busy ? t("admin.loading") : t("exchange.loadFailed") }}</span>
      <UiButton v-if="!busy" variant="quiet" size="sm" @click="run('load')">{{ t("admin.retry") }}</UiButton>
    </div>

    <template #footer>
      <UiButton variant="quiet" @click="close">{{ t("common.close") }}</UiButton>
      <UiButton variant="primary" :disabled="!!busy || !canSave" :loading="busy === 'save'" @click="run('save')">
        {{ t("common.save") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped>
.st-exd-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.st-exd-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 13px 14px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg-soft);
}
.st-exd-card-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
}
.st-exd-status-group {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px 8px;
  min-width: 0;
}
.st-exd-status-title {
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 13.5px;
  font-weight: 650;
  line-height: 1.35;
}
.st-exd-ver {
  display: inline-flex;
  align-items: center;
  padding: 1px 7px;
  border-radius: 6px;
  font-family: var(--st-font-mono);
  font-size: 11px;
  font-weight: 700;
  line-height: 1.5;
}
.st-exd-ver.is-v2 {
  background: color-mix(in srgb, var(--st-teal) 14%, var(--st-bg));
  color: var(--st-teal);
}
.st-exd-ver.is-v1 {
  background: color-mix(in srgb, var(--st-warn) 14%, var(--st-bg));
  color: var(--st-warn);
}
.st-exd-time {
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.4;
}
.st-exd-kpis {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px;
}
.st-exd-kpi {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
  padding: 9px 11px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
}
.st-exd-kpi-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 550;
  line-height: 1.35;
}
.st-exd-kpi-pill {
  display: inline-flex;
  align-items: center;
  padding: 1.5px 8px;
  border: 1px solid var(--st-line);
  border-radius: 999px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 11px;
  font-weight: 600;
  line-height: 1.45;
}
.st-exd-kpi-pill.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 34%, transparent);
  background: color-mix(in srgb, var(--st-ok) 11%, var(--st-bg));
  color: var(--st-ok);
}
.st-exd-kpi-pill.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 36%, transparent);
  background: color-mix(in srgb, var(--st-warn) 10%, var(--st-bg));
  color: var(--st-warn);
}
.st-exd-kpi-val {
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.4;
}
.st-exd-details {
  display: flex;
  flex-direction: column;
  gap: 9px;
  padding-top: 10px;
  border-top: 1px dashed var(--st-line);
}
.st-exd-detail-row {
  display: grid;
  grid-template-columns: 92px minmax(0, 1fr);
  align-items: start;
  gap: 6px 10px;
}
.st-exd-detail-label {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding-top: 2px;
  color: var(--st-ink-2);
  font-size: 11.5px;
  font-weight: 550;
  line-height: 1.4;
}
.st-exd-detail-count {
  padding: 0 5px;
  border-radius: 999px;
  background: var(--st-bg);
  border: 1px solid var(--st-line);
  color: var(--st-ink-3);
  font-size: 10px;
  line-height: 1.5;
}
.st-exd-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}
.st-exd-chip {
  padding: 1.5px 6.5px;
  border: 1px solid var(--st-line);
  border-radius: 5px;
  background: var(--st-bg);
  color: var(--st-ink-2);
  font-size: 11px;
  line-height: 1.45;
  overflow-wrap: anywhere;
}
.st-exd-chip.is-accent {
  border-color: color-mix(in srgb, var(--st-teal) 28%, var(--st-line));
  background: color-mix(in srgb, var(--st-teal) 7%, var(--st-bg));
  color: var(--st-teal);
}
.st-exd-notice {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 8px 10px;
  border-radius: 8px;
  font-size: 12px;
  line-height: 1.5;
}
.st-exd-notice.is-warn {
  border: 1px solid color-mix(in srgb, var(--st-warn) 38%, transparent);
  background: color-mix(in srgb, var(--st-warn) 10%, var(--st-bg));
  color: var(--st-warn);
}
.st-exd-notice.is-info {
  border: 1px solid color-mix(in srgb, var(--st-brand) 30%, transparent);
  background: color-mix(in srgb, var(--st-brand) 8%, var(--st-bg));
  color: var(--st-brand-text);
}
.st-exd-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.st-exd-label-row {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.st-exd-section-title {
  color: var(--st-ink);
  font-family: var(--st-font-display);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.35;
}
.st-exd-mode-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.st-exd-mode-card {
  --m-accent: var(--st-brand);
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  padding: 11px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg);
  text-align: left;
  cursor: pointer;
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background var(--st-t-fast) var(--st-ease),
    box-shadow var(--st-t-fast) var(--st-ease);
}
.st-exd-mode-card.is-private_pull,
.st-exd-mode-card.is-native_push {
  --m-accent: var(--st-teal);
}
.st-exd-mode-card.is-legacy {
  --m-accent: var(--st-ink-3);
}
@media (hover: hover) and (pointer: fine) {
  .st-exd-mode-card:hover:not(:disabled) {
    border-color: color-mix(in srgb, var(--m-accent) 45%, var(--st-line));
    background: color-mix(in srgb, var(--m-accent) 4%, var(--st-bg));
  }
}
.st-exd-mode-card:focus-visible {
  outline: 2px solid var(--st-brand);
  outline-offset: 2px;
}
.st-exd-mode-card.is-selected {
  border-color: color-mix(in srgb, var(--m-accent) 62%, var(--st-line));
  background: color-mix(in srgb, var(--m-accent) 7%, var(--st-bg));
  box-shadow: 0 0 0 1px color-mix(in srgb, var(--m-accent) 24%, transparent);
}
.st-exd-mode-card.is-disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
.st-exd-mode-top {
  display: flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
}
.st-exd-radio {
  display: grid;
  flex: none;
  place-items: center;
  width: 15px;
  height: 15px;
  border: 1.5px solid var(--st-line-2);
  border-radius: 999px;
  background: var(--st-bg);
}
.st-exd-mode-card.is-selected .st-exd-radio {
  border-color: var(--m-accent);
}
.st-exd-radio-dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--m-accent);
  transform: scale(0);
  transition: transform var(--st-t-fast) var(--st-ease);
}
.st-exd-mode-card.is-selected .st-exd-radio-dot {
  transform: scale(1);
}
.st-exd-mode-name {
  flex: 1 1 auto;
  min-width: 0;
  color: var(--st-ink);
  font-size: 13px;
  font-weight: 650;
  line-height: 1.3;
}
.st-exd-mode-tag {
  flex: none;
  padding: 1px 6px;
  border: 1px solid color-mix(in srgb, var(--m-accent) 26%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--m-accent) 10%, var(--st-bg));
  color: var(--m-accent);
  font-size: 10px;
  font-weight: 600;
  line-height: 1.45;
  white-space: nowrap;
}
.st-exd-mode-desc {
  margin: 0;
  color: var(--st-ink-2);
  font-size: 11.5px;
  line-height: 1.5;
}
.st-exd-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 11px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
}
.st-exd-field .st-hint,
.st-exd-field .st-field-error {
  margin: 0;
}
.st-exd-field-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
}
.st-exd-scope-tag {
  padding: 1px 7px;
  border: 1px solid color-mix(in srgb, var(--st-teal) 30%, transparent);
  border-radius: 999px;
  background: color-mix(in srgb, var(--st-teal) 10%, var(--st-bg));
  color: var(--st-teal);
  font-size: 10.5px;
  font-weight: 550;
  line-height: 1.45;
}
.st-exd-scope-tag.is-ok {
  border-color: color-mix(in srgb, var(--st-ok) 32%, transparent);
  background: color-mix(in srgb, var(--st-ok) 10%, var(--st-bg));
  color: var(--st-ok);
}
.st-exd-clear-row {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  margin-top: 2px;
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
}
.st-exd-state {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 18px 16px;
  border: 1px dashed var(--st-line-2);
  border-radius: 12px;
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 13px;
}
@media (max-width: 639px) {
  .st-exd-kpis {
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
  }
  .st-exd-kpi {
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
  }
  .st-exd-detail-row {
    grid-template-columns: minmax(0, 1fr);
    gap: 4px;
  }
  .st-exd-mode-grid {
    grid-template-columns: minmax(0, 1fr);
  }
  .st-exd-card-head :deep(.st-btn) {
    min-height: 36px;
  }
}
</style>
