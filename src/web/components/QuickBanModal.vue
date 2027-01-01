<script setup lang="ts">
import { t } from "@shared/i18n";
import type { BlacklistInput, BlacklistType } from "@shared/types";
import { ShieldBan } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { BLACKLIST_TYPE_META } from "../format";
import UiButton from "./ui/UiButton.vue";
import UiDialog from "./ui/UiDialog.vue";
import UiHelpTip from "./ui/UiHelpTip.vue";
import UiSelect from "./ui/UiSelect.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    initialType?: BlacklistType;
    initialPattern?: string;
    initialReason?: string;
    submitting?: boolean;
    serverError?: string;
  }>(),
  { submitting: false, serverError: "" },
);

const emit = defineEmits<{
  close: [];
  submit: [payload: BlacklistInput];
  clearError: [];
}>();

const type = ref<string>("ip");
const pattern = ref("");
const reason = ref("");
const duration = ref<string>("permanent");
const localError = ref("");
const displayError = computed(() => localError.value || props.serverError.trim());

const DURATION_OPTIONS = computed(() => [
  { label: t("blacklist.oneHour"), value: "60" },
  { label: t("blacklist.oneDay"), value: "1440" },
  { label: t("blacklist.oneWeek"), value: "10080" },
  { label: t("blacklist.thirtyDays"), value: "43200" },
  { label: t("admin.permanent"), value: "permanent" },
]);

const typeOptions = computed(() =>
  (Object.keys(BLACKLIST_TYPE_META) as BlacklistType[]).map((key) => ({
    value: key,
    label: BLACKLIST_TYPE_META[key].label,
  })),
);

const currentMeta = computed(() => BLACKLIST_TYPE_META[type.value as BlacklistType]);

watch(
  () => props.open,
  (isOpen) => {
    if (isOpen) {
      type.value = props.initialType ?? "ip";
      pattern.value = props.initialPattern ?? "";
      reason.value = props.initialReason ?? "";
      duration.value = "permanent";
      localError.value = "";
    }
  },
);

watch([type, pattern], () => {
  if (localError.value) localError.value = "";
  if (props.serverError) emit("clearError");
});

function handleSubmit() {
  if (props.submitting) return;
  if (!pattern.value.trim()) {
    localError.value = t("blacklist.enterContentBlock");
    return;
  }
  localError.value = "";
  const expiresInMinutes = duration.value === "permanent" ? null : Number(duration.value);
  emit("submit", {
    type: type.value as BlacklistType,
    pattern: pattern.value.trim(),
    reason: reason.value.trim(),
    enabled: true,
    expiresInMinutes,
  });
}
</script>

<template>
  <UiDialog
    :open="open"
    :title="t('blacklist.addBlacklistRule')"
    :description="t('admin.takesEffectImmediatelyAfterSaving')"
    size="md"
    @update:open="(value) => !value && emit('close')"
  >

    <form id="quick-ban-form" class="space-y-4" @submit.prevent="handleSubmit">
      <div>
        <label class="st-label st-label--required">{{ t("blacklist.ruleType") }}</label>
        <UiSelect v-model="type" :options="typeOptions" :aria-label="t('blacklist.ruleType')" />
        <p class="st-hint">{{ currentMeta.hint }}</p>
      </div>

      <div>
        <div class="st-label st-label--required st-label--help">
          <label for="quick-ban-pattern">{{ t("blacklist.contentBlock") }}</label>
          <UiHelpTip v-if="type === 'cidr'" :title="currentMeta.label" :text="t('admin.cidrHelp')" example="192.0.2.0/24" />
          <UiHelpTip v-else-if="type === 'ua'" :title="currentMeta.label" :text="t('admin.clientIdentifierHelp')" example="python-requests" />
        </div>
        <el-input
          id="quick-ban-pattern"
          v-model="pattern"
          :placeholder="currentMeta.placeholder"
          class="mono"
          :class="{ 'st-field-invalid': Boolean(displayError) }"
          :aria-invalid="Boolean(displayError)"
        />
        <p v-if="displayError" class="st-field-error" role="alert">{{ displayError }}</p>
      </div>

      <div>
        <label class="st-label st-label--required">{{ t("blacklist.expiry") }}</label>
        <div class="grid grid-cols-3 gap-1.5 sm:grid-cols-5">
          <UiButton
            v-for="opt in DURATION_OPTIONS"
            :key="opt.value"
            :variant="duration === opt.value ? 'soft' : 'quiet'"
            class="!px-1"
            size="sm"
            block
            @click="duration = opt.value"
          >
            {{ opt.label }}
          </UiButton>
        </div>
      </div>

      <div>
        <label class="st-label">{{ t("admin.note") }}</label>
        <el-input
          v-model="reason"
          :aria-label="t('admin.note')"
          :placeholder="t('blacklist.reasonPlaceholder')"
        />
      </div>

    </form>
    <template #footer>
      <UiButton variant="quiet" size="sm" :disabled="submitting" @click="emit('close')">
        {{ t("common.cancel") }}
      </UiButton>
      <UiButton
        type="submit"
        form="quick-ban-form"
        variant="danger"
        size="sm"
        :loading="submitting"
      >
        <ShieldBan v-if="!submitting" class="h-3.5 w-3.5" />
        {{ submitting ? t("blacklist.submitting") : t("blacklist.confirmAdd") }}
      </UiButton>
    </template>
  </UiDialog>
</template>
