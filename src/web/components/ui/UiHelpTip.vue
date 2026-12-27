<script setup lang="ts">
import { t } from "@shared/i18n";
import { CircleHelp } from "lucide-vue-next";
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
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

withDefaults(
  defineProps<{
    /** 气泡纯文本说明；更复杂的结构可用默认插槽。 */
    text?: string;
    /** 触发按钮的无障碍标签。 */
    label?: string;
    /** 气泡宽度（px），移动端受限于视口宽度。 */
    width?: number;
    placement?: Placement;
  }>(),
  {
    text: "",
    label: "",
    width: 280,
    placement: "top",
  },
);

// 触屏设备缺少可靠的 hover：指针设备用 hover/focus，触屏统一用点击切换，
// 否则 tap 会先由 mouseenter 打开、再被 click 切换关闭，气泡无法停留。
type HelpTrigger = "hover" | "focus" | "click";

const hoverCapable = ref(true);
let mediaQuery: MediaQueryList | null = null;

function syncHoverCapable() {
  hoverCapable.value = mediaQuery ? mediaQuery.matches : true;
}

const trigger = computed<HelpTrigger[]>(() =>
  hoverCapable.value ? ["hover", "focus"] : ["click"],
);

onMounted(() => {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
  mediaQuery = window.matchMedia("(hover: hover) and (pointer: fine)");
  syncHoverCapable();
  if (typeof mediaQuery.addEventListener === "function") {
    mediaQuery.addEventListener("change", syncHoverCapable);
  } else {
    mediaQuery.addListener(syncHoverCapable);
  }
});

onBeforeUnmount(() => {
  if (!mediaQuery) return;
  if (typeof mediaQuery.removeEventListener === "function") {
    mediaQuery.removeEventListener("change", syncHoverCapable);
  } else {
    mediaQuery.removeListener(syncHoverCapable);
  }
});
</script>

<template>
  <el-popover
    :trigger="trigger"
    :placement="placement"
    :width="width"
    :show-after="60"
    :hide-after="40"
    :show-arrow="false"
    :offset="POPUP_OFFSET"
    popper-class="st-help-popper"
    transition="el-zoom-in-top"
  >
    <template #reference>
      <button
        type="button"
        class="st-help-tip-btn"
        :aria-label="label || t('查看说明')"
        @click.stop
      >
        <CircleHelp class="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </template>
    <div class="st-help-pop">
      <p v-if="text" class="st-help-pop-text">{{ text }}</p>
      <slot />
    </div>
  </el-popover>
</template>

<style scoped>
.st-help-tip-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 0;
  border-radius: 9999px;
  background: transparent;
  color: var(--st-ink-3);
  cursor: pointer;
  flex-shrink: 0;
  transition: color 0.15s ease, background-color 0.15s ease;
}
.st-help-tip-btn:hover,
.st-help-tip-btn:focus-visible {
  color: var(--st-brand-text);
  background: var(--st-brand-soft);
  outline: none;
}
.st-help-pop {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;
  line-height: 1.55;
  color: var(--st-ink-2);
}
.st-help-pop-text {
  margin: 0;
}
</style>

<style>
.el-popover.el-popper.st-help-popper {
  max-width: min(300px, calc(100vw - 24px));
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  color: var(--st-ink-2);
  box-shadow: var(--st-shadow-3);
}
</style>
