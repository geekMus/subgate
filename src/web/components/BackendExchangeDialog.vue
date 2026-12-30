<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BackendExchange } from "@shared/types";
import { RefreshCw } from "lucide-vue-next";
import { computed, onMounted, shallowRef } from "vue";
import { api } from "../api";
import { backendExchangeInput, formatTargetName, validCallbackBase } from "../backendExchange";
import { exchangeReasonLabel } from "../exchangeReason";
import { formatBytes, formatTime } from "../format";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiSelect from "./ui/UiSelect.vue";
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
const modes = computed(() => [
  { value: "auto", label: t("admin.autoDetect") },
  { value: "private_pull", label: t("exchange.privatePull") },
  { value: "native_push", label: t("exchange.nativePush"), disabled: !props.https },
  { value: "legacy", label: t("exchange.legacyOnly") },
] satisfies { value: BackendExchange["mode"]; label: string; disabled?: boolean }[]);
const transport = computed(() => {
  if (current.value?.transport === "legacy") return t("exchange.legacy");
  return modes.value.find((m) => m.value === current.value?.transport)?.label ?? t("common.unknown");
});
const dirty = computed(() => !!current.value && (
  mode.value !== current.value.mode || callbackBase.value.trim() !== current.value.callbackBase ||
  !!outbound.value.trim() || clear.value
));
const invalidBase = computed(() => !validCallbackBase(callbackBase.value));
const invalidOutbound = computed(() => !clear.value && !/^[!-~]{0,512}$/.test(outbound.value.trim()));
const canSave = computed(() => dirty.value && !invalidBase.value && !invalidOutbound.value &&
  (props.https || (mode.value !== "native_push" && (clear.value || !outbound.value.trim()))));

function capabilityLabel(supported: boolean) {
  if (current.value?.checkedAt == null) return t("common.unknown");
  return supported ? t("exchange.supported") : t("exchange.unsupported");
}

// Show only known, actionable diagnostics. Never render a raw response or backend error.
const reason = computed(() => exchangeReasonLabel(current.value?.reason));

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

// Element Plus consumes Escape on its read-only input even after its menu is closed.
// Let it dismiss the list first, then handle a subsequent Escape in this dialog only.
function onModeEscape(event: KeyboardEvent) {
  if (event.isComposing || !(event.target instanceof HTMLInputElement)) return;
  if (event.target.getAttribute("aria-expanded") !== "false") return;
  event.preventDefault();
  event.stopPropagation();
  close();
}

function close() {
  outbound.value = "";
  open.value = false;
}

onMounted(() => run("load"));
</script>

<template>
  <UiDialog
    :open="open" :title="t('exchange.backendTitle', { name })" size="md"
    @update:open="close" @closed="emit('close')"
  >
    <div v-if="current" class="space-y-4" @keydown.ctrl.s.prevent="run('save')" @keydown.meta.s.prevent="run('save')">
      <section class="space-y-2 rounded-field border border-line bg-soft p-3 text-xs text-ink-2" aria-live="polite">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <strong class="text-sm text-ink">{{ t("exchange.transport") }}: {{ transport }}</strong>
          <UiButton :disabled="!!busy || dirty" :loading="busy === 'probe'" @click="run('probe')">
            <RefreshCw class="h-3.5 w-3.5" />{{ t("exchange.probe") }}
          </UiButton>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <span class="st-pill" :class="{ 'st-pill--ok': current.mask }">
            {{ t("nodeMask.mask") }}: {{ capabilityLabel(current.mask) }}
          </span>
          <span class="st-pill" :class="{ 'st-pill--ok': current.ruleSnapshot }">
            {{ t("exchange.ruleSnapshot") }}: {{ capabilityLabel(current.ruleSnapshot) }}
          </span>
          <span>{{ current.checkedAt === null ? t("admin.notCheckedYet") : t("backends.lastCheckedTime", { time: formatTime(current.checkedAt) }) }}</span>
        </div>
        <dl class="grid grid-cols-[auto_minmax(0,1fr)] items-start gap-x-3 gap-y-2 [overflow-wrap:anywhere]">
          <dt class="pt-0.5 text-ink-3">{{ t("exchange.version") }}</dt>
          <dd class="font-mono font-semibold text-ink">
            {{ current.version == null ? t("common.unknown") : `v${current.version}` }}
          </dd>
          <dt class="pt-0.5 text-ink-3">{{ t("exchange.targets") }}</dt>
          <dd>
            <div v-if="current.targets?.length" class="flex flex-wrap gap-1">
              <span v-for="tgt in current.targets" :key="tgt" class="rounded border border-line bg-surface px-1.5 py-0.5 font-mono text-[10.5px] text-ink-2">
                {{ formatTargetName(tgt) }}
              </span>
            </div>
            <span v-else>—</span>
          </dd>
          <dt class="pt-0.5 text-ink-3">{{ t("exchange.protocols") }}</dt>
          <dd>
            <div v-if="current.protocols?.length" class="flex flex-wrap gap-1">
              <span v-for="proto in current.protocols" :key="proto" class="rounded border border-line bg-surface px-1.5 py-0.5 font-mono text-[10.5px] text-ink-2">
                {{ proto }}
              </span>
            </div>
            <span v-else>—</span>
          </dd>
          <dt class="pt-0.5 text-ink-3">{{ t("exchange.features") }}</dt>
          <dd>
            <div v-if="current.features?.length" class="flex flex-wrap gap-1">
              <span v-for="feat in current.features" :key="feat" class="rounded border border-line bg-surface px-1.5 py-0.5 font-mono text-[10.5px] text-ink-2">
                {{ feat }}
              </span>
            </div>
            <span v-else>—</span>
          </dd>
          <dt class="text-ink-3">{{ t("exchange.maxBytes") }}</dt>
          <dd class="font-mono">{{ current.maxBytes == null ? "—" : formatBytes(current.maxBytes) }}</dd>
        </dl>
        <p v-if="reason">{{ reason }}</p>
        <p v-if="dirty">{{ t("exchange.saveBeforeProbe") }}</p>
      </section>
      <div @keydown.esc.capture="onModeEscape">
        <label class="st-label">{{ t("exchange.mode") }}</label>
        <UiSelect v-model="mode" :options="modes" :aria-label="t('exchange.mode')" :disabled="!!busy" />
        <p v-if="!https" class="st-hint">{{ t("exchange.httpsRequired") }}</p>
      </div>
      <div>
        <label class="st-label" for="exchange-callback">{{ t("exchange.callbackBase") }}</label>
        <el-input
          id="exchange-callback" v-model="callbackBase" class="mono" placeholder="http://subgate:27104"
          :disabled="!!busy" :aria-invalid="invalidBase" :class="{ 'st-field-invalid': invalidBase }" autocomplete="off"
        />
        <p v-if="invalidBase" class="st-field-error" role="alert">{{ t("exchange.invalidCallback") }}</p>
        <p class="st-hint">{{ t("exchange.callbackHint") }}</p>
      </div>
      <div>
        <label class="st-label" for="exchange-outbound">{{ t("exchange.outbound") }}</label>
        <el-input
          id="exchange-outbound" v-model="outbound" type="password" autocomplete="new-password" class="mono"
          :disabled="!!busy || clear || !https" :aria-invalid="invalidOutbound"
          :placeholder="current.hasCredential ? t('exchange.keepCredential') : t('admin.notConfigured')"
        />
        <p v-if="invalidOutbound" role="alert" class="st-field-error">{{ t("exchange.invalidOutbound") }}</p>
        <p class="st-hint">{{ t("exchange.outboundHint") }}</p>
        <div v-if="current.hasCredential" class="mt-2 flex items-center gap-2 text-xs text-ink-2">
          <UiSwitch v-model="clear" :label="t('exchange.clearCredential')" :disabled="!!busy" />
          {{ t("exchange.clearCredential") }}
        </div>
      </div>
    </div>
    <div v-else class="flex flex-wrap items-center justify-between gap-2 text-sm text-ink-2" role="status">
      {{ busy ? t("admin.loading") : t("exchange.loadFailed") }}
      <UiButton v-if="!busy" @click="run('load')">{{ t("admin.retry") }}</UiButton>
    </div>
    <template #footer>
      <UiButton @click="close">{{ t("common.close") }}</UiButton>
      <UiButton variant="primary" :disabled="!!busy || !canSave" :loading="busy === 'save'" @click="run('save')">
        {{ t("common.save") }}
      </UiButton>
    </template>
  </UiDialog>
</template>
