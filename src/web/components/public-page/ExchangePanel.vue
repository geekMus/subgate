<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { ExchangeCredential, ExchangeSettings } from "@shared/types";
import {
  ArrowLeftRight,
  ArrowUpRight,
  Check,
  Copy,
  KeyRound,
  Layers,
  Plus,
  RefreshCw,
  Server,
  ShieldCheck,
  TriangleAlert,
} from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, reactive, shallowRef } from "vue";
import { api } from "../../api";
import { copyToClipboard } from "../../clipboard";
import { formatBytes } from "../../format";
import ConfirmDialog from "../ui/ConfirmDialog.vue";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";

const props = defineProps<{
  conversionEnabled: boolean;
  draftConversionEnabled: boolean;
}>();
const emit = defineEmits<{
  notify: [msg: string, tone: "ok" | "err"];
  openBackends: [];
}>();

const settings = shallowRef<ExchangeSettings | null>(null);
const busy = shallowRef(false);
const copied = shallowRef(false);
let copiedTimer: number | null = null;

const modeOptions = computed(() => [
  {
    value: "public" as const,
    label: t("exchange.publicMode"),
    tag: t("publicPage.default"),
    desc: t("exchange.publicModeDesc"),
    note: t("exchange.publicModeNote"),
  },
  {
    value: "credential" as const,
    label: t("exchange.credentialMode"),
    tag: t("exchange.recommendRelay"),
    desc: t("exchange.credentialModeDesc"),
    note: t("exchange.credentialModeNote"),
  },
  {
    value: "disabled" as const,
    label: t("exchange.disabledMode"),
    tag: "",
    desc: t("exchange.disabledModeDesc"),
    note: t("exchange.disabledModeNote"),
  },
]);

type Change = { mode: ExchangeSettings["mode"] } | { item: ExchangeCredential; revoke: boolean };
const pending = shallowRef<Change | null>(null);
const confirmation = computed(() => {
  const change = pending.value;
  if (!change) return "";
  if ("mode" in change) {
    const mode = modeOptions.value.find((m) => m.value === change.mode)?.label;
    return t("exchange.confirmMode", { mode });
  }
  const { name, enabled } = change.item;
  if (change.revoke) return t("exchange.confirmRevoke", { name });
  return enabled ? t("exchange.confirmDisable", { name }) : t("exchange.confirmEnable", { name });
});

const runtime = computed(() => settings.value?.runtime ?? null);

const protocolVersion = computed(() => runtime.value?.protocolVersion ?? 2);

const deployedCapabilities = computed(() => {
  const rt = runtime.value;
  const targets = rt?.v2Targets ?? [];
  const protocols = rt?.protocols ?? [];
  const maxHops = rt?.maxHops ?? 4;
  return [
    {
      key: "targets",
      label: t("exchange.capTargetsCount", { count: targets.length || 18 }),
      title: targets.join(", ") || undefined,
    },
    {
      key: "protocols",
      label: t("exchange.capProtocolsCount", { count: protocols.length || 11 }),
      title: protocols.join(", ") || undefined,
    },
    {
      key: "localRules",
      label: t("exchange.capLocalRules"),
      title: undefined,
    },
    {
      key: "cascade",
      label: t("exchange.capCascadeHops", { hops: maxHops }),
      title: undefined,
    },
  ];
});

const effectiveStatus = computed(() => {
  const current = settings.value;
  if (!current) return { label: t("common.unknown"), cls: "" };
  if (!props.conversionEnabled) return { label: t("exchange.statusMasterOff"), cls: "st-pill--warn" };
  if (current.mode === "disabled") return { label: t("admin.off"), cls: "" };
  if (runtime.value && !runtime.value.v2Ready && !runtime.value.v1Ready) {
    return { label: t("exchange.statusNeedBackend"), cls: "st-pill--warn" };
  }
  if (current.mode === "credential") {
    return { label: t("exchange.statusRunningCredential"), cls: "st-pill--ok" };
  }
  return { label: t("exchange.statusRunningPublic"), cls: "st-pill--ok" };
});

const roleBadge = computed(() => {
  const rt = runtime.value;
  if (!rt) return { label: t("common.unknown"), cls: "" };
  if (rt.privateExecutors > 0) return { label: t("exchange.roleTerminal"), cls: "st-pill--ok" };
  if (rt.v2RelaysReady > 0) return { label: t("exchange.roleRelay"), cls: "st-pill--accent" };
  return { label: t("exchange.roleUnready"), cls: "st-pill--warn" };
});

const enabledCredentialCount = computed(() => {
  const now = Date.now();
  return (settings.value?.credentials ?? []).filter(
    (c) => c.enabled && (c.expiresAt === null || c.expiresAt > now),
  ).length;
});

const unprobedRelayCount = computed(() => {
  const rt = runtime.value;
  if (!rt) return 0;
  return Math.max(0, rt.v2RelayCandidates - rt.v2RelaysReady);
});

const quotaItems = computed(() => {
  const rt = runtime.value;
  const anonRpm = rt?.anonymousRpm ?? 30;
  const lanes = rt?.concurrencyPerLane ?? 8;
  const maxBytes = rt ? formatBytes(rt.maxBytes) : "16 MiB";
  const maxNodes = rt?.maxNodes ?? 3000;
  const maxHops = rt?.maxHops ?? 4;
  return [
    { label: t("exchange.quotaAnon"), value: `${anonRpm} / min / IP` },
    { label: t("exchange.quotaConcurrency"), value: `${lanes} + ${lanes}` },
    { label: t("exchange.quotaPayload"), value: `${maxBytes} · ${maxNodes}` },
    { label: t("exchange.quotaHops"), value: `≤ ${maxHops}` },
  ];
});

function selectMode(mode: ExchangeSettings["mode"]) {
  if (busy.value || !settings.value || mode === settings.value.mode) return;
  pending.value = { mode };
}

function isExpired(item: ExchangeCredential) {
  return item.expiresAt !== null && item.expiresAt <= Date.now();
}

async function refresh() {
  busy.value = true;
  try {
    const result = await api.exchange();
    settings.value =
      Array.isArray(result?.credentials) && modeOptions.value.some((m) => m.value === result.mode)
        ? result
        : null;
  } catch {
    settings.value = null;
  } finally {
    busy.value = false;
  }
}

async function applyChange() {
  const change = pending.value;
  if (!change || busy.value) return;
  busy.value = true;
  try {
    if ("mode" in change) await api.setExchangeMode(change.mode);
    else if (change.revoke) await api.revokeExchangeCredential(change.item.id);
    else await api.setExchangeCredentialEnabled(change.item.id, !change.item.enabled);
    pending.value = null;
    await refresh();
  } catch {
    emit("notify", t("exchange.changeFailed"), "err");
    busy.value = false;
  }
}

const createOpen = shallowRef(false);
const draft = reactive({ name: "", days: "", rpm: "60" });
const token = shallowRef("");
const invalid = shallowRef(false);

function openCreate() {
  Object.assign(draft, { name: "", days: "", rpm: "60" });
  invalid.value = false;
  createOpen.value = true;
}

async function create() {
  if (busy.value || token.value) return;
  const name = draft.name.trim();
  const rpm = Number(draft.rpm);
  const days = Number(draft.days);
  const expiresAt = draft.days.trim() ? Date.now() + days * 86_400_000 : null;
  invalid.value =
    !name ||
    [...name].length > 64 ||
    /\p{Cc}/u.test(name) ||
    !Number.isInteger(rpm) ||
    rpm < 1 ||
    rpm > 10_000 ||
    (expiresAt !== null && (!Number.isInteger(days) || days < 1 || !Number.isFinite(new Date(expiresAt).getTime())));
  if (invalid.value) return;
  busy.value = true;
  try {
    const result = await api.createExchangeCredential({ name, expiresAt, rpm });
    if (!result?.token) throw new Error();
    token.value = result.token;
    createOpen.value = false;
    await refresh();
  } catch {
    emit("notify", t("exchange.changeFailed"), "err");
    busy.value = false;
  }
}

async function copy() {
  try {
    await copyToClipboard(token.value);
    copied.value = true;
    if (copiedTimer !== null) window.clearTimeout(copiedTimer);
    copiedTimer = window.setTimeout(() => {
      copiedTimer = null;
      copied.value = false;
    }, 1800);
    emit("notify", t("common.copied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

function date(ts: number) {
  return new Date(ts).toLocaleString(localeTag());
}

onMounted(refresh);
onBeforeUnmount(() => {
  if (copiedTimer !== null) window.clearTimeout(copiedTimer);
});
</script>

<template>
  <section id="native-exchange" class="st-card st-settings-section st-public-section st-exchange-section">
    <header class="st-settings-section-head st-exchange-head">
      <div class="st-settings-head-main">
        <span class="st-head-icon st-head-icon--teal">
          <ArrowLeftRight class="h-3.5 w-3.5" />
        </span>
        <div class="st-exchange-heading">
          <div class="st-exchange-title-row">
            <h3>{{ t("exchange.nativeService") }}</h3>
            <span class="st-proto-ver st-proto-ver--v2">v{{ protocolVersion }}</span>
            <el-tag v-if="settings" class="st-pill st-pill--compact" :class="effectiveStatus.cls">
              {{ effectiveStatus.label }}
            </el-tag>
            <span class="st-exchange-independent">{{ t("exchange.savedIndependently") }}</span>
          </div>
          <p>{{ t("exchange.serviceHint") }}</p>
        </div>
      </div>
      <div class="st-exchange-head-actions">
        <UiButton
          type="button"
          variant="quiet"
          size="sm"
          :loading="busy"
          :title="t('admin.refresh')"
          :aria-label="t('admin.refresh')"
          @click="refresh"
        >
          <RefreshCw class="h-3.5 w-3.5" />
          <span>{{ t("admin.refresh") }}</span>
        </UiButton>
        <UiButton type="button" variant="quiet" size="sm" @click="emit('openBackends')">
          {{ t("admin.backendPool") }}
          <ArrowUpRight class="h-3.5 w-3.5" />
        </UiButton>
      </div>
    </header>

    <div class="st-exchange-body">
      <div v-if="!conversionEnabled" class="st-exchange-alert" role="status">
        <TriangleAlert class="st-exchange-alert-icon h-4 w-4" aria-hidden="true" />
        <div class="st-exchange-alert-copy">
          <p>{{ t("exchange.masterOff") }}</p>
          <p v-if="draftConversionEnabled" class="st-exchange-alert-sub">
            {{ t("exchange.masterDraftPending") }}
          </p>
        </div>
      </div>

      <div v-if="!settings" class="st-exchange-state" role="status">
        <span>{{ busy ? t("admin.loading") : t("exchange.loadFailed") }}</span>
        <UiButton v-if="!busy" type="button" variant="quiet" size="sm" @click="refresh">
          {{ t("admin.retry") }}
        </UiButton>
      </div>

      <template v-else>
        <!-- Access mode selector cards -->
        <div>
          <div class="st-exchange-block-head">
            <h4 class="st-exchange-block-title">
              <ShieldCheck class="h-4 w-4" aria-hidden="true" />
              {{ t("exchange.accessMode") }}
            </h4>
            <span class="st-exchange-block-meta">{{ t("exchange.accessModeSub") }}</span>
          </div>
          <div class="st-mode-grid" role="radiogroup" :aria-label="t('exchange.accessMode')">
            <button
              v-for="option in modeOptions"
              :key="option.value"
              type="button"
              role="radio"
              :aria-checked="settings.mode === option.value"
              :disabled="busy"
              class="st-mode-card"
              :class="[
                `st-mode-card--${option.value}`,
                { 'is-selected': settings.mode === option.value },
              ]"
              @click="selectMode(option.value)"
            >
              <div class="st-mode-card-top">
                <span class="st-mode-radio" aria-hidden="true">
                  <span class="st-mode-radio-dot"></span>
                </span>
                <span class="st-mode-title">{{ option.label }}</span>
                <span v-if="option.tag" class="st-mode-tag">{{ option.tag }}</span>
              </div>
              <p class="st-mode-desc">{{ option.desc }}</p>
              <p class="st-mode-note">{{ option.note }}</p>
            </button>
          </div>
        </div>

        <!-- Dual-column runtime role & protocol capabilities -->
        <div class="st-exchange-overview">
          <div class="st-exchange-panel">
            <div class="st-exchange-panel-head">
              <h4 class="st-exchange-panel-title">
                <Server class="h-4 w-4" aria-hidden="true" />
                {{ t("exchange.runtimeTitle") }}
              </h4>
              <span v-if="runtime" class="st-pill st-pill--compact" :class="roleBadge.cls">
                {{ roleBadge.label }}
              </span>
            </div>

            <dl v-if="runtime" class="st-exchange-kv-list">
              <div class="st-exchange-kv">
                <dt>{{ t("exchange.privateExecutors") }}</dt>
                <dd>
                  <span class="st-pill st-pill--compact" :class="{ 'st-pill--ok': runtime.privateExecutors > 0 }">
                    {{ t("exchange.countReady", { count: runtime.privateExecutors }) }}
                  </span>
                </dd>
              </div>
              <div class="st-exchange-kv">
                <dt>{{ t("exchange.v2Relays") }}</dt>
                <dd>
                  <span class="st-pill st-pill--compact" :class="{ 'st-pill--accent': runtime.v2RelaysReady > 0 }">
                    {{ t("exchange.countReady", { count: runtime.v2RelaysReady }) }}
                  </span>
                  <span v-if="unprobedRelayCount > 0" class="st-exchange-kv-sub">
                    {{ t("exchange.countUnprobed", { count: unprobedRelayCount }) }}
                  </span>
                </dd>
              </div>
              <div class="st-exchange-kv">
                <dt>{{ t("exchange.privateListen") }}</dt>
                <dd>
                  <code class="mono">{{ runtime.privateListen || t("exchange.unbound") }}</code>
                  <span class="st-exchange-safe-tag">{{ t("exchange.internalOnly") }}</span>
                </dd>
              </div>
              <div class="st-exchange-kv">
                <dt>{{ t("exchange.insertFile") }}</dt>
                <dd>
                  <span class="st-pill st-pill--compact" :class="{ 'st-pill--ok': runtime.insertLoaded }">
                    {{ runtime.insertLoaded ? t("exchange.loaded") : t("admin.notConfigured") }}
                  </span>
                </dd>
              </div>
            </dl>
            <p v-else class="st-hint !mt-0">{{ t("exchange.runtimeUnavailable") }}</p>

            <div
              v-if="runtime && !runtime.v2Ready && !runtime.v1Ready"
              class="st-exchange-inline-cta"
            >
              <span>{{ t("exchange.noExecutorHint") }}</span>
              <UiButton type="button" variant="quiet" size="sm" @click="emit('openBackends')">
                {{ t("admin.configure") }}
                <ArrowUpRight class="h-3.5 w-3.5" />
              </UiButton>
            </div>
          </div>

          <div class="st-exchange-panel">
            <div class="st-exchange-panel-head">
              <h4 class="st-exchange-panel-title">
                <Layers class="h-4 w-4" aria-hidden="true" />
                {{ t("exchange.deployedCapTitle") }}
              </h4>
              <span class="st-proto-ver st-proto-ver--v2">{{ t("exchange.protocolBadge", { version: protocolVersion }) }}</span>
            </div>

            <div class="st-proto-item st-proto-item--v2">
              <p class="st-proto-desc">
                {{
                  t("exchange.deployedCapDesc", {
                    targets: runtime?.v2Targets.length ?? 18,
                    protocols: runtime?.protocols.length ?? 11,
                    hops: runtime?.maxHops ?? 4,
                  })
                }}
              </p>
              <div class="st-proto-chips">
                <span
                  v-for="cap in deployedCapabilities"
                  :key="cap.key"
                  class="st-proto-cap"
                  :title="cap.title"
                >
                  {{ cap.label }}
                </span>
              </div>
              <div class="st-proto-chips" aria-hidden="true">
                <code class="st-proto-chip">/api/exchange/v{{ protocolVersion }}/capabilities</code>
                <code class="st-proto-chip">/api/exchange/v{{ protocolVersion }}/convert</code>
              </div>
            </div>

            <div class="st-quota-grid">
              <div v-for="item in quotaItems" :key="item.label" class="st-quota-cell">
                <span class="st-quota-label">{{ item.label }}</span>
                <span class="st-quota-val">{{ item.value }}</span>
              </div>
            </div>
          </div>
        </div>

        <!-- Inbound credentials -->
        <div class="st-cred-section">
          <div class="st-exchange-block-head">
            <h4 class="st-exchange-block-title">
              <KeyRound class="h-4 w-4" aria-hidden="true" />
              {{ t("exchange.credentialsTitle") }}
              <span class="st-pill st-pill--compact">
                {{
                  t("exchange.credentialsCount", {
                    active: enabledCredentialCount,
                    total: settings.credentials.length,
                  })
                }}
              </span>
            </h4>
            <UiButton type="button" variant="primary" size="sm" :disabled="busy" @click="openCreate">
              <Plus class="h-4 w-4" />
              {{ t("exchange.createCredential") }}
            </UiButton>
          </div>

          <div
            v-if="!settings.credentials.length"
            class="st-cred-empty"
            :class="{ 'is-warn': settings.mode === 'credential' }"
          >
            <p>{{ t("exchange.noCredentials") }}</p>
            <UiButton type="button" variant="quiet" size="sm" :disabled="busy" @click="openCreate">
              <Plus class="h-3.5 w-3.5" />
              {{ t("exchange.createCredential") }}
            </UiButton>
          </div>

          <div v-else class="st-cred-list">
            <article
              v-for="item in settings.credentials"
              :key="item.id"
              class="st-cred-card"
              :class="{ 'is-inactive': !item.enabled || isExpired(item) }"
            >
              <div class="st-cred-main">
                <div class="st-cred-title-row">
                  <span
                    class="st-cred-dot"
                    :class="{
                      'is-expired': isExpired(item),
                      'is-active': !isExpired(item) && item.enabled,
                    }"
                    aria-hidden="true"
                  ></span>
                  <strong class="st-cred-name">{{ item.name }}</strong>
                  <span v-if="isExpired(item)" class="st-pill st-pill--compact st-pill--warn">
                    {{ t("admin.expired") }}
                  </span>
                  <span
                    v-else
                    class="st-pill st-pill--compact"
                    :class="{ 'st-pill--ok': item.enabled }"
                  >
                    {{ item.enabled ? t("admin.enabled") : t("common.disabled") }}
                  </span>
                  <span class="st-cred-rpm">{{ item.rpm }} RPM</span>
                </div>
                <div class="st-cred-meta">
                  <span>{{ t("admin.expiryTime") }}: {{ item.expiresAt === null ? t("admin.permanent") : date(item.expiresAt) }}</span>
                  <span>{{ t("exchange.lastUsed") }}: {{ item.lastUsedAt === null ? t("admin.notAccessedYet") : date(item.lastUsedAt) }}</span>
                  <span>{{ t("admin.createdTime", { time: date(item.createdAt) }) }}</span>
                </div>
              </div>
              <div class="st-cred-actions">
                <UiButton
                  type="button"
                  variant="quiet"
                  size="sm"
                  :disabled="busy"
                  @click="pending = { item, revoke: false }"
                >
                  {{ item.enabled ? t("admin.disable") : t("admin.enable") }}
                </UiButton>
                <UiButton
                  type="button"
                  variant="danger-quiet"
                  size="sm"
                  :disabled="busy"
                  @click="pending = { item, revoke: true }"
                >
                  {{ t("exchange.revoke") }}
                </UiButton>
              </div>
            </article>
          </div>
        </div>
      </template>
    </div>
  </section>

  <ConfirmDialog
    :open="!!pending"
    :title="t('exchange.nativeService')"
    :message="confirmation"
    :loading="busy"
    :tone="pending && 'item' in pending && pending.revoke ? 'danger' : 'primary'"
    @update:open="pending = null"
    @confirm="applyChange"
  />
  <UiDialog v-model:open="createOpen" :title="t('exchange.createCredential')" size="sm">
    <form
      id="exchange-credential"
      class="space-y-3"
      @submit.prevent="create"
      @keydown.ctrl.s.prevent
      @keydown.meta.s.prevent
    >
      <div>
        <label class="st-label" for="credential-name">{{ t("exchange.credentialName") }}</label>
        <el-input id="credential-name" v-model="draft.name" :disabled="busy" autocomplete="off" />
      </div>
      <div>
        <label class="st-label" for="credential-days">{{ t("exchange.days") }}</label>
        <el-input
          id="credential-days"
          v-model="draft.days"
          :disabled="busy"
          inputmode="numeric"
          :placeholder="t('admin.permanent')"
        />
      </div>
      <div>
        <label class="st-label" for="credential-rpm">{{ t("exchange.rpm") }}</label>
        <el-input id="credential-rpm" v-model="draft.rpm" :disabled="busy" inputmode="numeric" />
      </div>
      <p v-if="invalid" role="alert" class="st-field-error">{{ t("exchange.invalidCredential") }}</p>
    </form>
    <template #footer>
      <UiButton :disabled="busy" @click="createOpen = false">{{ t("common.cancel") }}</UiButton>
      <UiButton variant="primary" type="submit" form="exchange-credential" :loading="busy">
        {{ t("exchange.createCredential") }}
      </UiButton>
    </template>
  </UiDialog>
  <UiDialog :open="!!token" :title="t('exchange.credentialCreated')" size="sm" @update:open="token = ''">
    <div class="space-y-3">
      <div class="st-token-warn" role="status">
        <TriangleAlert class="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
        <span>{{ t("exchange.copyOnce") }}</span>
      </div>
      <code class="st-token-box">{{ token }}</code>
      <p class="st-token-guide">{{ t("exchange.tokenGuide") }}</p>
    </div>
    <template #footer>
      <UiButton @click="token = ''">{{ t("common.close") }}</UiButton>
      <UiButton variant="primary" @click="copy">
        <Check v-if="copied" class="h-4 w-4" />
        <Copy v-else class="h-4 w-4" />
        {{ copied ? t("common.copied") : t("common.copy") }}
      </UiButton>
    </template>
  </UiDialog>
</template>

<style scoped src="./exchange.css"></style>
