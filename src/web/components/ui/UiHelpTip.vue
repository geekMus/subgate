<script setup lang="ts">
import { t } from "@shared/i18n";
import { CircleHelp, Pin, X } from "lucide-vue-next";
import { computed } from "vue";
import { HELP_POPPER_OPTIONS, useHelpTip } from "../../helpTipState";
import { POPUP_OFFSET } from "../../popupOffset";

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
    /** 气泡标题（可选，展示在顶部精致栏中）。 */
    title?: string;
    /** 气泡纯文本说明；更复杂的结构可用默认插槽。 */
    text?: string;
    /** 触发按钮的无障碍标签。 */
    label?: string;
    /** 气泡宽度（px），移动端受限于视口宽度并保留左右安全留白。 */
    width?: number;
    placement?: Placement;
  }>(),
  {
    title: "",
    text: "",
    label: "",
    width: 296,
    placement: "top",
  },
);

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
  pinned.value ? t("common.pinnedTooltipClickUnpin") : props.label || t("admin.hoverPreviewClickPin"),
);

// 提示行常驻：固定前后保持同一行高度，避免卡片内容随状态上下跳动。
const hintText = computed(() =>
  pinned.value ? t("common.clickIconAgainUnpin") : t("common.clickIconPin"),
);
</script>

<template>
  <el-popover
    :visible="open"
    :placement="placement"
    :width="width"
    :show-arrow="false"
    :offset="POPUP_OFFSET"
    :popper-options="HELP_POPPER_OPTIONS"
    popper-class="st-help-popper"
    transition="el-zoom-in-top"
  >
    <template #reference>
      <button
        ref="triggerRef"
        type="button"
        class="st-help-tip-btn"
        :class="{ 'is-open': open, 'is-pinned': pinned }"
        :aria-label="label || t('admin.viewHelp')"
        :aria-expanded="open"
        :aria-pressed="pinned"
        :title="buttonTitle"
        @pointerdown="onTriggerPointerDown"
        @pointerenter="onTriggerPointerEnter"
        @pointerleave="onTriggerPointerLeave"
        @click.stop="onTriggerClick"
      >
        <CircleHelp class="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </template>

    <div
      ref="popperBodyRef"
      class="st-help-pop"
      :class="{ 'is-pinned': pinned }"
      @pointerenter="onPopperPointerEnter"
      @pointerleave="onPopperPointerLeave"
      @click.stop
    >
      <header v-if="title || pinned" class="st-help-pop-head">
        <div class="st-help-pop-title">
          <CircleHelp class="h-3.5 w-3.5 shrink-0 text-brand-text" aria-hidden="true" />
          <span>{{ title || label || t("admin.help") }}</span>
        </div>
        <div v-if="pinned" class="st-help-pop-pin-bar">
          <span class="st-help-pin-badge">
            <Pin class="h-2.5 w-2.5" aria-hidden="true" />
            {{ t("common.pinned") }}
          </span>
          <button
            type="button"
            class="st-help-close-btn"
            :aria-label="t('common.closeInfo')"
            @click.stop="closeAll"
          >
            <X class="h-3 w-3" aria-hidden="true" />
          </button>
        </div>
      </header>
      <div class="st-help-pop-body">
        <p v-if="text" class="st-help-pop-text">{{ text }}</p>
        <slot />
      </div>
      <p class="st-help-pop-hint">{{ hintText }}</p>
    </div>
  </el-popover>
</template>

<style scoped>
.st-help-tip-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 9999px;
  background: color-mix(in srgb, var(--st-ink-3) 8%, transparent);
  color: var(--st-ink-3);
  cursor: pointer;
  flex-shrink: 0;
  transition:
    color 0.16s ease,
    background-color 0.16s ease,
    border-color 0.16s ease,
    box-shadow 0.16s ease,
    transform 0.16s ease;
}
.st-help-tip-btn:hover,
.st-help-tip-btn.is-open,
.st-help-tip-btn:focus-visible {
  color: var(--st-brand-text);
  background: var(--st-brand-soft);
  border-color: var(--st-brand-line);
  outline: none;
}
.st-help-tip-btn.is-pinned {
  color: #fff;
  background: var(--st-brand);
  border-color: var(--st-brand);
  box-shadow: 0 0 0 3px var(--st-brand-soft);
}
.st-help-tip-btn.is-pinned:hover {
  filter: brightness(1.06);
}
.st-help-tip-btn:active {
  transform: scale(0.94);
}

.st-help-pop {
  display: flex;
  flex-direction: column;
  gap: 8px;
  font-size: 12px;
  line-height: 1.55;
  color: var(--st-ink-2);
}
.st-help-pop-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  /* 与固定态（关闭按钮 20px + 内边距）对齐，避免固定前后标题行高度变化 */
  min-height: 28px;
  padding-bottom: 7px;
  border-bottom: 1px solid var(--st-line);
}
.st-help-pop-title {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  font-size: 12px;
  font-weight: 600;
  color: var(--st-ink);
}
.st-help-pop-pin-bar {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}
.st-help-pin-badge {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 1px 6px;
  border-radius: 9999px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1.4;
}
.st-help-close-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--st-ink-3);
  cursor: pointer;
  transition: background-color 0.14s ease, color 0.14s ease;
}
.st-help-close-btn:hover {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}
.st-help-pop-body {
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.st-help-pop-text {
  margin: 0;
}
.st-help-pop-hint {
  margin: 0;
  padding-top: 4px;
  border-top: 1px dashed var(--st-line);
  font-size: 10.5px;
  color: var(--st-ink-3);
}
</style>

<style>
.el-popover.el-popper.st-help-popper {
  max-width: min(312px, calc(100vw - 32px));
  padding: 11px 13px;
  border-radius: 12px;
  border: 1px solid color-mix(in srgb, var(--st-brand) 22%, var(--st-line));
  background: linear-gradient(
    180deg,
    color-mix(in srgb, var(--st-brand) 6%, var(--st-bg)) 0%,
    var(--st-bg) 42%
  );
  color: var(--st-ink-2);
  box-shadow:
    0 12px 32px rgba(15, 23, 42, 0.14),
    0 2px 8px rgba(15, 23, 42, 0.06);
}
.dark .el-popover.el-popper.st-help-popper {
  border-color: color-mix(in srgb, var(--st-brand) 32%, var(--st-line-2));
  background: linear-gradient(
    180deg,
    color-mix(in srgb, var(--st-brand) 12%, var(--st-bg-elevated, var(--st-bg))) 0%,
    var(--st-bg-elevated, var(--st-bg)) 46%
  );
  box-shadow:
    0 14px 36px rgba(0, 0, 0, 0.45),
    0 0 0 1px rgba(255, 255, 255, 0.04) inset;
}
</style>
