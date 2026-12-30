<script setup lang="ts">
import { t } from "@shared/i18n";
import { CircleQuestionMark, Pin, X } from "lucide-vue-next";
import { computed } from "vue";
import { HELP_POPPER_OPTIONS, useHelpTip } from "../web/helpTipState";
import { POPUP_OFFSET } from "../web/popupOffset";

const props = defineProps<{
  title: string;
  desc: string;
  example: string;
}>();

const {
  triggerRef,
  popperBodyRef,
  pinned,
  open,
  onTriggerPointerDown,
  onTriggerPointerEnter,
  onTriggerPointerLeave,
  onPopperPointerEnter,
  onPopperPointerLeave,
  onTriggerClick,
  closeAll,
} = useHelpTip();

const buttonTitle = computed(() =>
  pinned.value ? t("common.pinnedTooltipClickUnpin") : props.title,
);

// 提示行常驻：悬停预览与固定态保持同一行高度，卡片内容不随状态跳动。
const hintText = computed(() =>
  pinned.value ? t("common.clickIconAgainUnpin") : t("common.clickIconPin"),
);
</script>

<template>
  <el-popover
    :visible="open"
    placement="top"
    :width="276"
    :offset="POPUP_OFFSET"
    :popper-options="HELP_POPPER_OPTIONS"
    :show-arrow="false"
    popper-class="pub-help-popper"
  >
    <template #reference>
      <el-button
        ref="triggerRef"
        class="pub-help-btn"
        :class="{ 'is-pinned': pinned }"
        native-type="button"
        circle
        :title="buttonTitle"
        :aria-label="t('publicTools.viewHelpTitle', { title })"
        :aria-expanded="open"
        :aria-pressed="pinned"
        @pointerdown="onTriggerPointerDown"
        @pointerenter="onTriggerPointerEnter"
        @pointerleave="onTriggerPointerLeave"
        @click.stop="onTriggerClick"
      >
        <CircleQuestionMark aria-hidden="true" />
      </el-button>
    </template>
    <div
      ref="popperBodyRef"
      class="pub-help-card"
      @pointerenter="onPopperPointerEnter"
      @pointerleave="onPopperPointerLeave"
      @click.stop
    >
      <div class="pub-help-card__top">
        <p class="pub-help-card__title">{{ title }}</p>
        <span v-if="pinned" class="pub-help-card__pinbar">
          <span class="pub-help-pin">
            <Pin class="pub-help-pin__icon" aria-hidden="true" />
            {{ t("common.pinned") }}
          </span>
          <button
            type="button"
            class="pub-help-close"
            :aria-label="t('common.closeInfo')"
            @click.stop="closeAll"
          >
            <X class="pub-help-close__icon" aria-hidden="true" />
          </button>
        </span>
      </div>
      <p class="pub-help-card__desc">{{ desc }}</p>
      <p class="pub-help-card__example">{{ t("publicTools.example") }}<code>{{ example }}</code></p>
      <p class="pub-help-card__hint">{{ hintText }}</p>
    </div>
  </el-popover>
</template>
