<script setup lang="ts">
import { t } from "@shared/i18n";
import { ref } from "vue";
import { POPUP_OFFSET } from "../../popupOffset";
import UiButton from "./UiButton.vue";

type Placement =
  | "top"
  | "top-start"
  | "top-end"
  | "bottom"
  | "bottom-start"
  | "bottom-end"
  | "left"
  | "left-start"
  | "left-end"
  | "right"
  | "right-start"
  | "right-end";

const props = withDefaults(
  defineProps<{
    /** 气泡宽度：移动端需小于可用视口宽度。 */
    width?: number;
    placement?: Placement;
    confirmLabel: string;
    cancelLabel?: string;
    tone?: "primary" | "danger";
    /** 气泡内的提示文案；也可用默认插槽自定义内容。 */
    text?: string;
  }>(),
  {
    width: 280,
    placement: "top-end",
    cancelLabel: "",
    tone: "primary",
    text: "",
  },
);

const emit = defineEmits<{ confirm: [] }>();

const open = ref(false);

function close() {
  open.value = false;
}

function confirm() {
  close();
  emit("confirm");
}
</script>

<template>
  <el-popover
    v-model:visible="open"
    trigger="click"
    :placement="placement"
    :width="width"
    :show-arrow="false"
    :offset="POPUP_OFFSET"
    popper-class="st-confirm-popper"
    transition="el-zoom-in-top"
  >
    <template #reference>
      <slot name="reference" :open="open" />
    </template>
    <div class="st-confirm-pop" role="group" :aria-label="confirmLabel">
      <p v-if="text" class="st-confirm-pop-text">{{ text }}</p>
      <slot />
      <div class="st-confirm-pop-actions">
        <UiButton variant="quiet" size="sm" @click="close">{{ cancelLabel || t("common.cancel") }}</UiButton>
        <UiButton :variant="tone === 'danger' ? 'danger' : 'primary'" size="sm" @click="confirm">
          {{ confirmLabel }}
        </UiButton>
      </div>
    </div>
  </el-popover>
</template>

<style scoped>
.st-confirm-pop {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.st-confirm-pop-text {
  margin: 0;
  color: var(--st-ink-2);
  font-size: 12.5px;
  line-height: 1.6;
}
.st-confirm-pop-actions {
  display: flex;
  justify-content: flex-end;
  gap: 6px;
}
</style>
