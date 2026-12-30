<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BackendExchange } from "@shared/types";
import {
  ArrowLeftRight,
  Info,
  KeyRound,
  Link2,
  Lock,
  RefreshCw,
  ShieldCheck,
  TriangleAlert,
} from "lucide-vue-next";
import { computed, onMounted, shallowRef } from "vue";
import { api } from "../api";
import { backendExchangeInput, formatTargetName, parseSurgeVersions, validCallbackBase } from "../backendExchange";
import { exchangeFailureTitle, exchangeReasonLabel } from "../exchangeReason";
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
const allowLegacy = shallowRef(false);
const callbackBase = shallowRef("");
const outbound = shallowRef("");
const clear = shallowRef(false);

const autoTransport = computed(() => current.value?.autoTransport ?? "legacy");

const failureTitle = computed(() => exchangeFailureTitle(current.value));
const transport = computed(() => {
  if (failureTitle.value) return failureTitle.value;
  const tr = current.value?.transport;
  if (tr === "legacy") return t("exchange.legacy");
  if (tr === "private_pull") return t("exchange.privatePull");
  if (tr === "native_push") return t("exchange.nativePush");
  return t("exchange.badgeUnchecked");
});

const autoTransportLabel = computed(() => {
  if (autoTransport.value === "private_pull") return t("exchange.privatePull");
  if (autoTransport.value === "native_push") return t("exchange.nativePush");
  return t("exchange.legacy");
});

const selfReference = computed(() => current.value?.reason === "backend_self_reference");
const canEditSettings = computed(() => autoTransport.value !== "legacy" && !selfReference.value);

const dirty = computed(() => {
  const cur = current.value;
  if (!cur) return false;
  if (cur.autoTransport === "private_pull") {
    return callbackBase.value.trim() !== cur.callbackBase;
  }
  if (cur.autoTransport === "native_push") {
    return (
      allowLegacy.value !== cur.allowLegacy ||
      (!allowLegacy.value && !!outbound.value.trim()) ||
      clear.value
    );
  }
  return false;
});
const invalidBase = computed(
  () => autoTransport.value === "private_pull" && !validCallbackBase(callbackBase.value),
);
const invalidOutbound = computed(
  () =>
    autoTransport.value === "native_push" &&
    !allowLegacy.value &&
    !clear.value &&
    !/^[!-~]{0,512}$/.test(outbound.value.trim()),
);
const canSave = computed(
  () => dirty.value && canEditSettings.value && !invalidBase.value && !invalidOutbound.value,
);

const hasDetails = computed(() => {
  const cur = current.value;
  if (!cur) return false;
  return Boolean(cur.targets?.length || cur.protocols?.length || cur.features?.length);
});

const showLegacyToggle = computed(() => {
  const cur = current.value;
  return Boolean(cur && cur.autoTransport === "native_push" && (cur.canAllowLegacy || cur.allowLegacy));
});

const isVerifiedNative = computed(() => {
  const cur = current.value;
  return Boolean(cur && !cur.reason && cur.version != null && cur.autoTransport === "native_push" && !cur.canAllowLegacy && !cur.allowLegacy);
});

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

function onToggleAllowLegacy(val: boolean) {
  allowLegacy.value = val;
  if (val) {
    outbound.value = "";
  }
}

async function run(action: "load" | "save" | "probe") {
  if (busy.value || !open.value) return;
  const id = props.backendId;
  busy.value = action;
  try {
    if (action === "save") {
      if (!canSave.value || !current.value) return;
      await api.saveBackendExchange(
        id,
        backendExchangeInput({
          autoTransport: current.value.autoTransport,
          allowLegacy: allowLegacy.value,
          callbackBase: callbackBase.value,
          outbound: outbound.value,
          clear: clear.value,
        }),
      );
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
      allowLegacy.value = current.value.allowLegacy;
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

        <div class="st-exd-auto-bar">
          <div class="st-exd-label-row">
            <ShieldCheck class="h-3.5 w-3.5 shrink-0 text-teal" aria-hidden="true" />
            <span class="st-exd-auto-text">{{ t("exchange.autoPolicyLabel") }}</span>
            <UiHelpTip
              :title="t('exchange.autoPolicyLabel')"
              :text="t('exchange.helpAutoPolicy')"
              :width="328"
              placement="top"
            />
          </div>
          <span class="st-exd-scope-tag" :class="{ 'is-muted': autoTransport === 'legacy' }">
            {{ autoTransportLabel }}
          </span>
        </div>

        <div v-if="!failureTitle" class="st-exd-kpis">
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

      <!-- Section 2: Context-aware transport settings (no manual mode selector) -->
      <section v-if="!selfReference" class="st-exd-section">
        <template v-if="autoTransport === 'private_pull'">
          <div class="st-exd-lock-notice">
            <Lock class="mt-0.5 h-3.5 w-3.5 shrink-0 text-teal" aria-hidden="true" />
            <span>{{ t("exchange.privateLockedHint") }}</span>
          </div>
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
        </template>

        <template v-else-if="autoTransport === 'native_push'">
          <div v-if="isVerifiedNative" class="st-exd-lock-notice">
            <Lock class="mt-0.5 h-3.5 w-3.5 shrink-0 text-teal" aria-hidden="true" />
            <span>{{ t("exchange.nativeLockedHint") }}</span>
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
              :disabled="!!busy || clear || allowLegacy || !https"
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

          <div v-if="showLegacyToggle" class="st-exd-legacy-card" :class="{ 'is-active': allowLegacy }">
            <div class="min-w-0 flex-1 space-y-1">
              <div class="st-exd-label-row">
                <span class="st-exd-legacy-title">{{ t("exchange.allowLegacyTitle") }}</span>
                <span class="st-exd-scope-tag is-warn">{{ t("exchange.legacyCompatTag") }}</span>
              </div>
              <p class="st-exd-legacy-desc">{{ t("exchange.allowLegacyDesc") }}</p>
            </div>
            <UiSwitch
              :model-value="allowLegacy"
              :label="t('exchange.allowLegacyTitle')"
              :disabled="!!busy"
              @update:model-value="(val) => onToggleAllowLegacy(Boolean(val))"
            />
          </div>
        </template>

        <div v-else class="st-exd-lock-notice is-muted">
          <Info class="mt-0.5 h-3.5 w-3.5 shrink-0 text-ink-3" aria-hidden="true" />
          <span>{{ t("exchange.httpLegacyOnlyHint") }}</span>
        </div>
      </section>
    </div>

    <div v-else class="st-exd-state" role="status">
      <span>{{ busy ? t("admin.loading") : t("exchange.loadFailed") }}</span>
      <UiButton v-if="!busy" variant="quiet" size="sm" @click="run('load')">{{ t("admin.retry") }}</UiButton>
    </div>

    <template #footer>
      <UiButton variant="quiet" @click="close">{{ t("common.close") }}</UiButton>
      <UiButton
        v-if="canEditSettings"
        variant="primary"
        :disabled="!!busy || !canSave"
        :loading="busy === 'save'"
        @click="run('save')"
      >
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
.st-exd-auto-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 10px;
  padding: 7px 10px;
  border: 1px solid var(--st-line);
  border-radius: 9px;
  background: var(--st-bg);
}
.st-exd-auto-text {
  color: var(--st-ink-2);
  font-size: 12px;
  font-weight: 550;
  line-height: 1.35;
}
.st-exd-lock-notice {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid color-mix(in srgb, var(--st-teal) 26%, var(--st-line));
  border-radius: 10px;
  background: color-mix(in srgb, var(--st-teal) 6%, var(--st-bg));
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.5;
}
.st-exd-lock-notice.is-muted {
  border-color: var(--st-line);
  background: var(--st-bg-soft);
}
.st-exd-legacy-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 11px 12px;
  border: 1px solid var(--st-line);
  border-radius: 10px;
  background: var(--st-bg-soft);
  transition:
    border-color var(--st-t-fast) var(--st-ease),
    background var(--st-t-fast) var(--st-ease);
}
.st-exd-legacy-card.is-active {
  border-color: color-mix(in srgb, var(--st-warn) 42%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn) 7%, var(--st-bg));
}
.st-exd-legacy-title {
  color: var(--st-ink);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.35;
}
.st-exd-legacy-desc {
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
.st-exd-scope-tag.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 36%, transparent);
  background: color-mix(in srgb, var(--st-warn) 10%, var(--st-bg));
  color: var(--st-warn);
}
.st-exd-scope-tag.is-muted {
  border-color: var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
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
  .st-exd-card-head :deep(.st-btn) {
    min-height: 36px;
  }
}
</style>
