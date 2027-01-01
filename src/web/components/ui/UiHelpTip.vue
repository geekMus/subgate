<script setup lang="ts">
import { t } from "@shared/i18n";
import { CircleHelp, Pin, X } from "lucide-vue-next";
import { computed } from "vue";
import { HELP_POPPER_OPTIONS, HELP_VIEWPORT_MARGIN, useHelpTip } from "../../helpTipState";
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
    example?: string;
    /** 触发按钮的无障碍标签。 */
    label?: string;
    /** 气泡宽度（px），移动端受限于视口宽度并保留左右安全留白。 */
    width?: number;
    placement?: Placement;
  }>(),
  {
    title: "",
    text: "",
    example: "",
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
  onTriggerPointerMove,
  onTriggerPointerLeave,
  onPopperPointerEnter,
  onPopperPointerLeave,
  onTriggerClick,
  closeAll,
} = useHelpTip();

const accessibleLabel = computed(() => props.label || (props.title
  ? t("common.helpFor", { title: props.title })
  : t("common.viewHelp")));
// Native fullscreen only renders descendants of the fullscreen element.
const popperHost = computed(() => open.value && document.fullscreenElement instanceof HTMLElement
  ? document.fullscreenElement
  : undefined);

// Leave the trigger reachable even if a long explanation needs to scroll.
const layout = computed<{ placement: Placement; maxHeight?: string }>(() => {
  const trigger = triggerRef.value;
  if (!open.value || !(trigger instanceof Element)) return { placement: props.placement };
  const rect = trigger.getBoundingClientRect();
  const verticalSpace = Math.max(rect.top, window.innerHeight - rect.bottom);
  const margin = HELP_VIEWPORT_MARGIN + POPUP_OFFSET;
  const horizontalSpace = Math.max(rect.left, window.innerWidth - rect.right);
  if (props.placement === "top" && verticalSpace < 360 && horizontalSpace >= props.width + margin) {
    return { placement: rect.left > window.innerWidth - rect.right ? "left" : "right" };
  }
  if (props.placement.startsWith("left") || props.placement.startsWith("right")) return { placement: props.placement };
  return { placement: props.placement, maxHeight: Math.floor(verticalSpace - margin) + "px" };
});

// 提示行常驻：固定前后保持同一行高度，避免卡片内容随状态上下跳动。
const hintText = computed(() =>
  pinned.value ? t("common.clickIconAgainUnpin") : t("common.clickIconPin"),
);
</script>

<template>
  <el-popover
    :visible="open"
    :placement="layout.placement"
    :append-to="popperHost"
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
        :aria-label="accessibleLabel"
        :aria-expanded="open"
        :aria-pressed="pinned"
        :title="pinned ? t('common.pinnedTooltipClickUnpin') : accessibleLabel"
        @pointerdown="onTriggerPointerDown"
        @pointermove="onTriggerPointerMove"
        @pointerleave="onTriggerPointerLeave"
        @click.stop="onTriggerClick"
      >
        <CircleHelp :size="14" aria-hidden="true" />
      </button>
    </template>

    <div
      ref="popperBodyRef"
      class="st-help-pop"
      :style="{ '--help-height': layout.maxHeight }"
      :class="{ 'is-pinned': pinned }"
      @pointerenter="onPopperPointerEnter"
      @pointerleave="onPopperPointerLeave"
      @click.stop
    >
      <header v-if="title || pinned" class="st-help-pop-head">
        <div class="st-help-pop-title">
          <CircleHelp :size="14" aria-hidden="true" />
          <span>{{ title || accessibleLabel }}</span>
        </div>
        <div v-if="pinned" class="st-help-pop-pin-bar">
          <span class="st-help-pin-badge">
            <Pin :size="10" aria-hidden="true" />
            {{ t("common.pinned") }}
          </span>
          <button
            type="button"
            class="st-help-close-btn"
            :aria-label="t('common.closeInfo')"
            @click.stop="closeAll"
          >
            <X :size="12" aria-hidden="true" />
          </button>
        </div>
      </header>
      <div class="st-help-pop-body">
        <p v-if="text" class="st-help-pop-text">{{ text }}</p>
        <slot />
        <p v-if="example" class="st-help-pop-example">
          <span>{{ t("common.example") }}</span><code>{{ example }}</code>
        </p>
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
  max-height: calc(var(--help-height, 100dvh - 32px) - 2 * var(--help-inset));
  overflow-wrap: anywhere;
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
  flex-shrink: 0;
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
.st-help-pop-title svg {
  flex-shrink: 0;
  color: var(--st-brand-text);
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
  min-height: 0;
  overflow-y: auto;
}
.st-help-pop-text {
  margin: 0;
}
.st-help-pop-example {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 3px 8px;
  margin: 0;
  padding: 6px 8px;
  border-radius: 7px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-size: 11px;
}
.st-help-pop-example code {
  white-space: pre-wrap;
  font-size: 11.5px;
}
.st-help-pop-hint {
  margin: 0;
  padding-top: 4px;
  border-top: 1px dashed var(--st-line);
  font-size: 10.5px;
  color: var(--st-ink-3);
}
@media (pointer: coarse), (max-width: 639px) {
  .st-help-tip-btn,
  .st-help-close-btn {
    width: 34px;
    height: 34px;
  }
  button.st-help-tip-btn {
    border: 6px solid transparent;
    background-clip: padding-box;
    box-shadow: none;
  }
  .st-help-tip-btn:focus-visible { outline: 2px solid var(--st-brand); outline-offset: -5px; }
  .st-help-pop-head { min-height: 42px; }
}
</style>

<style>
.st-label.st-label--help {
  display: flex;
  align-items: center;
}
.st-label--help > .st-help-tip-btn {
  margin: -3px 0 -3px 5px;
}
@media (pointer: coarse), (max-width: 639px) {
  .st-label--help > .st-help-tip-btn {
    margin-block: -9px -5px;
  }
}
.el-popover.el-popper.st-help-popper {
  max-width: min(312px, calc(100vw - 32px));
  --help-inset: 12px;
  padding: calc(var(--help-inset) - 1px) 13px;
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
