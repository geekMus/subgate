<script setup lang="ts">
import { t } from "@shared/i18n";
import { ref, watch } from "vue";
import UiButton from "./UiButton.vue";
import UiDialog from "./UiDialog.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    title: string;
    message: string;
    confirmLabel?: string;
    cancelLabel?: string;
    loading?: boolean;
    tone?: "danger" | "primary";
    size?: "sm" | "md" | "lg";
  }>(),
  { confirmLabel: "", cancelLabel: "", loading: false, tone: "danger", size: "sm" },
);

const emit = defineEmits<{
  (e: "update:open", open: boolean): void;
  (e: "confirm"): void;
  (e: "closed"): void;
}>();

// 关闭过渡期间保留最后一次的文案与按钮文字，避免父组件立即清空待删除对象导致内容坍缩
const displayMessage = ref(props.message);
const displayConfirmLabel = ref(props.confirmLabel);
const displayCancelLabel = ref(props.cancelLabel);
watch(
  () => [props.open, props.message, props.confirmLabel, props.cancelLabel] as const,
  ([open, message, confirmLabel, cancelLabel]) => {
    if (!open) return;
    displayMessage.value = message;
    displayConfirmLabel.value = confirmLabel;
    displayCancelLabel.value = cancelLabel;
  },
  { immediate: true },
);
</script>

<template>
  <UiDialog
    :open="open"
    :title="title"
    :size="size"
    @update:open="emit('update:open', $event)"
    @closed="emit('closed')"
  >
    <p class="st-dialog-message">{{ displayMessage }}</p>
    <slot />
    <template #footer>
      <UiButton
        variant="quiet"
        size="sm"
        :disabled="loading"
        @click="emit('update:open', false)"
      >
        {{ displayCancelLabel || t("common.cancel") }}
      </UiButton>
      <UiButton
        :variant="tone === 'danger' ? 'danger' : 'primary'"
        size="sm"
        :loading="loading"
        @click="emit('confirm')"
      >
        {{ loading ? t("admin.processingProgress") : displayConfirmLabel || t("admin.confirm") }}
      </UiButton>
    </template>
  </UiDialog>
</template>
