<script setup lang="ts">
import { localeTag, t } from "@shared/i18n";
import type { ExchangeCredential, ExchangeSettings } from "@shared/types";
import { Copy, Plus, RefreshCw } from "lucide-vue-next";
import { computed, onMounted, reactive, shallowRef } from "vue";
import { api } from "../../api";
import { copyToClipboard } from "../../clipboard";
import ConfirmDialog from "../ui/ConfirmDialog.vue";
import UiButton from "../ui/UiButton.vue";
import UiDialog from "../ui/UiDialog.vue";
import UiSelect from "../ui/UiSelect.vue";

defineProps<{ conversionEnabled: boolean }>();
const emit = defineEmits<{ notify: [msg: string, tone: "ok" | "err"] }>();
const settings = shallowRef<ExchangeSettings | null>(null);
const busy = shallowRef(false);
const modes = computed(() => [
  { value: "public", label: t("exchange.publicMode") },
  { value: "credential", label: t("exchange.credentialMode") },
  { value: "disabled", label: t("admin.off") },
] satisfies { value: ExchangeSettings["mode"]; label: string }[]);

type Change = { mode: ExchangeSettings["mode"] } | { item: ExchangeCredential; revoke: boolean };
const pending = shallowRef<Change | null>(null);
const confirmation = computed(() => {
  const change = pending.value;
  if (!change) return "";
  if ("mode" in change) {
    const mode = modes.value.find((m) => m.value === change.mode)?.label;
    return t("exchange.confirmMode", { mode });
  }
  const { name, enabled } = change.item;
  if (change.revoke) return t("exchange.confirmRevoke", { name });
  return enabled ? t("exchange.confirmDisable", { name }) : t("exchange.confirmEnable", { name });
});

function selectMode(value: string) {
  const mode = modes.value.find((m) => m.value === value)?.value;
  if (mode && mode !== settings.value?.mode) pending.value = { mode };
}

async function refresh() {
  busy.value = true;
  try {
    const result = await api.exchange();
    settings.value = Array.isArray(result?.credentials) && modes.value.some((m) => m.value === result.mode) ? result : null;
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
  invalid.value = !name || [...name].length > 64 || /\p{Cc}/u.test(name) ||
    !Number.isInteger(rpm) || rpm < 1 || rpm > 10_000 ||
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
    emit("notify", t("common.copied"), "ok");
  } catch {
    emit("notify", t("common.copyFailed"), "err");
  }
}

function date(ts: number) {
  return new Date(ts).toLocaleString(localeTag());
}

onMounted(refresh);
</script>

<template>
  <div class="space-y-3">
    <p v-if="!conversionEnabled" class="rounded-field bg-soft px-3 py-2 text-sm text-ink-2" role="status">
      {{ t("exchange.masterOff") }}
    </p>
    <div class="flex flex-wrap items-center gap-2">
      <template v-if="settings">
        <span class="text-sm font-medium text-ink">{{ t("exchange.accessMode") }}</span>
        <div class="w-48 max-w-full">
          <UiSelect
            :model-value="settings.mode"
            :options="modes"
            :disabled="busy"
            :aria-label="t('exchange.accessMode')"
            @update:model-value="selectMode"
          />
        </div>
      </template>
      <p v-else class="text-sm text-ink-2" role="status">{{ busy ? t("admin.loading") : t("exchange.loadFailed") }}</p>
      <div class="ml-auto flex flex-wrap items-center gap-2">
        <UiButton :loading="busy" :title="t('admin.refresh')" :aria-label="t('admin.refresh')" icon-only @click="refresh">
          <RefreshCw class="h-4 w-4" />
        </UiButton>
        <UiButton v-if="settings" variant="primary" :disabled="busy" @click="openCreate">
          <Plus class="h-4 w-4" />{{ t("exchange.createCredential") }}
        </UiButton>
      </div>
    </div>
    <p v-if="settings && !settings.credentials.length" class="st-hint">{{ t("exchange.noCredentials") }}</p>
    <article
      v-for="item in settings?.credentials" :key="item.id"
      class="flex flex-wrap items-center justify-between gap-3 border-t border-line pt-3"
    >
      <div class="min-w-0 flex-[1_1_300px]">
        <div class="flex flex-wrap items-center gap-2">
          <strong class="break-all text-sm text-ink">{{ item.name }}</strong>
          <span v-if="item.expiresAt !== null && item.expiresAt <= Date.now()" class="st-pill st-pill--warn">{{ t("admin.expired") }}</span>
          <span v-else class="st-pill" :class="{ 'st-pill--ok': item.enabled }">{{ item.enabled ? t("admin.enabled") : t("common.disabled") }}</span>
        </div>
        <div class="mt-1 flex flex-wrap gap-x-4 gap-y-1 text-xs leading-relaxed text-ink-3">
          <span>{{ t("exchange.rpm") }}: {{ item.rpm }}</span>
          <span>{{ t("admin.expiryTime") }}: {{ item.expiresAt === null ? t("admin.permanent") : date(item.expiresAt) }}</span>
          <span>{{ t("exchange.lastUsed") }}: {{ item.lastUsedAt === null ? t("admin.notAccessedYet") : date(item.lastUsedAt) }}</span>
          <span>{{ t("admin.createdTime", { time: date(item.createdAt) }) }}</span>
        </div>
      </div>
      <div class="flex flex-wrap gap-2">
        <UiButton :disabled="busy" @click="pending = { item, revoke: false }">{{ item.enabled ? t("admin.disable") : t("admin.enable") }}</UiButton>
        <UiButton variant="danger-quiet" :disabled="busy" @click="pending = { item, revoke: true }">{{ t("exchange.revoke") }}</UiButton>
      </div>
    </article>
  </div>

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
    <form id="exchange-credential" class="space-y-3" @submit.prevent="create" @keydown.ctrl.s.prevent @keydown.meta.s.prevent>
      <div>
        <label class="st-label" for="credential-name">{{ t("exchange.credentialName") }}</label>
        <el-input id="credential-name" v-model="draft.name" :disabled="busy" autocomplete="off" />
      </div>
      <div>
        <label class="st-label" for="credential-days">{{ t("exchange.days") }}</label>
        <el-input id="credential-days" v-model="draft.days" :disabled="busy" inputmode="numeric" :placeholder="t('admin.permanent')" />
      </div>
      <div>
        <label class="st-label" for="credential-rpm">{{ t("exchange.rpm") }}</label>
        <el-input id="credential-rpm" v-model="draft.rpm" :disabled="busy" inputmode="numeric" />
      </div>
      <p v-if="invalid" role="alert" class="st-field-error">{{ t("exchange.invalidCredential") }}</p>
    </form>
    <template #footer>
      <UiButton :disabled="busy" @click="createOpen = false">{{ t("common.cancel") }}</UiButton>
      <UiButton variant="primary" type="submit" form="exchange-credential" :loading="busy">{{ t("exchange.createCredential") }}</UiButton>
    </template>
  </UiDialog>
  <UiDialog :open="!!token" :title="t('exchange.credentialCreated')" :description="t('exchange.copyOnce')" size="sm" @update:open="token = ''">
    <code class="mono block select-all break-all rounded-field bg-soft p-3 text-sm text-ink">{{ token }}</code>
    <template #footer>
      <UiButton @click="token = ''">{{ t("common.close") }}</UiButton>
      <UiButton variant="primary" @click="copy"><Copy class="h-4 w-4" />{{ t("common.copy") }}</UiButton>
    </template>
  </UiDialog>
</template>
