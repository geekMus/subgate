<script setup lang="ts">
import { t } from "@shared/i18n";
import { Maximize2, Minimize2, X } from "lucide-vue-next";
import { computed, ref, useId, watch } from "vue";
import { useDialogFullscreen } from "../../composables/useDialogFullscreen";
import UiScrollArea from "./UiScrollArea.vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    title: string;
    description?: string;
    size?: "sm" | "md" | "lg" | "xl";
    fullscreenable?: boolean;
    fillHeight?: boolean;
    dialogClass?: string;
  }>(),
  { size: "md", fullscreenable: false, fillHeight: false, dialogClass: "" },
);

const emit = defineEmits<{
  (e: "update:open", open: boolean): void;
  (e: "closed"): void;
}>();

const titleId = useId();
const { fullscreen, toggleFullscreen, restore } = useDialogFullscreen(() => props.open);
defineExpose({ restore });
const fullscreenLabel = computed(() => fullscreen.value ? t("common.restoreWindow") : t("common.fullScreen"));
const width = computed(() => {
  const widths = { sm: 440, md: 600, lg: 760, xl: 920 };
  return `${widths[props.size]}px`;
});

// 关闭过渡期间保留最后一次打开时的标题与描述，避免数据先被清空导致弹窗头部坍缩
const displayTitle = ref(props.title);
const displayDescription = ref(props.description ?? "");
watch(
  () => [props.open, props.title, props.description] as const,
  ([open, title, description]) => {
    if (!open) return;
    displayTitle.value = title;
    displayDescription.value = description ?? "";
  },
  { immediate: true },
);
</script>

<template>
  <el-dialog
    :model-value="open"
    :width="width"
    :fullscreen="fullscreen"
    :close-on-press-escape="!fullscreen"
    :show-close="false"
    align-center
    append-to-body
    destroy-on-close
    role="dialog"
    aria-modal="true"
    :aria-labelledby="titleId"
    :class="['st-el-dialog', { 'st-el-dialog--fill': fillHeight }, dialogClass]"
    modal-class="st-el-overlay"
    @update:model-value="emit('update:open', $event)"
    @closed="emit('closed')"
  >
    <template #header>
      <header class="st-dialog-head">
        <div class="st-dialog-heading">
          <slot name="icon" />
          <div class="st-dialog-heading-copy">
            <h2 :id="titleId" class="st-dialog-title">{{ displayTitle }}</h2>
            <p v-if="displayDescription && !fullscreen" class="st-dialog-description">{{ displayDescription }}</p>
          </div>
        </div>
        <div class="st-dialog-actions">
          <slot name="header-actions" />
          <el-button
            v-if="fullscreenable"
            class="st-el-icon-btn st-dialog-fullscreen"
            :title="fullscreenLabel"
            :aria-label="fullscreenLabel"
            :aria-pressed="fullscreen"
            @click="toggleFullscreen"
          >
            <Minimize2 v-if="fullscreen" class="h-4 w-4" aria-hidden="true" />
            <Maximize2 v-else class="h-4 w-4" aria-hidden="true" />
          </el-button>
          <el-button
            class="st-el-icon-btn st-dialog-close"
            :aria-label="t('common.close')"
            @click="emit('update:open', false)"
          >
            <X class="h-4 w-4" />
          </el-button>
        </div>
      </header>
    </template>
    <UiScrollArea
      class="st-dialog-body"
      :class="{ 'st-dialog-body--fill': fillHeight }"
      axis="y"
    >
      <slot />
    </UiScrollArea>
    <template v-if="$slots.footer" #footer>
      <footer class="st-dialog-foot">
        <slot name="footer" />
      </footer>
    </template>
  </el-dialog>
</template>
