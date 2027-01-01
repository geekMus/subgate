import { computed, onBeforeUnmount, ref, watch, type ComponentPublicInstance } from "vue";

export const HELP_VIEWPORT_MARGIN = 16;

export const HELP_POPPER_OPTIONS = {
  modifiers: [
    { name: "preventOverflow", options: { padding: HELP_VIEWPORT_MARGIN, altAxis: true } },
    { name: "flip", options: { padding: HELP_VIEWPORT_MARGIN } },
  ],
};

/**
 * 帮助气泡统一交互（后台与公开页共用）：
 * - 指针设备悬停预览，点击固定；触屏直接点击固定；
 * - 点击外部、Esc、滚动或滑动均可关闭；
 * - 触发按钮与气泡结构、配色由调用方决定，这里只负责状态与监听。
 */
export function useHelpTip() {
  // 触发元素既可能是原生按钮，也可能是 el-button 组件实例，统一归一化为 DOM 元素。
  type TriggerTarget = Element | ComponentPublicInstance | null;
  const triggerRef = ref<TriggerTarget>(null);
  const popperBodyRef = ref<HTMLElement | null>(null);
  const hovered = ref(false);
  const pinned = ref(false);
  const openedByTouch = ref(false);

  const open = computed(() => hovered.value || pinned.value);

  let hoverCloseTimer: ReturnType<typeof setTimeout> | null = null;
  let lastPointerType = "mouse";
  let touchStartY = 0;
  let touchStartX = 0;

  function clearHoverCloseTimer() {
    if (hoverCloseTimer !== null) {
      clearTimeout(hoverCloseTimer);
      hoverCloseTimer = null;
    }
  }

  function scheduleHoverClose() {
    clearHoverCloseTimer();
    hoverCloseTimer = setTimeout(() => {
      hoverCloseTimer = null;
      hovered.value = false;
    }, 140);
  }

  function closeAll() {
    clearHoverCloseTimer();
    pinned.value = false;
    hovered.value = false;
    openedByTouch.value = false;
  }

  function onTriggerPointerDown(event: PointerEvent) {
    lastPointerType = event.pointerType || "mouse";
  }

  // A layout change can move another trigger under a stationary pointer.
  // Only a real pointer move should start a hover preview.
  function onTriggerPointerMove(event: PointerEvent) {
    if (event.pointerType === "touch" || event.buttons || pinned.value) return;
    clearHoverCloseTimer();
    hovered.value = true;
  }

  function onTriggerPointerLeave(event: PointerEvent) {
    if (event.pointerType === "touch") return;
    scheduleHoverClose();
  }

  function onPopperPointerEnter(event: PointerEvent) {
    // Hiding the close button can send pointerenter to the fading popper underneath it.
    if (!open.value || event.pointerType === "touch") return;
    clearHoverCloseTimer();
    hovered.value = true;
  }

  function onPopperPointerLeave(event: PointerEvent) {
    if (event.pointerType === "touch") return;
    scheduleHoverClose();
  }

  function onTriggerClick() {
    clearHoverCloseTimer();
    if (pinned.value) {
      closeAll();
      return;
    }
    const isTouch =
      lastPointerType === "touch" ||
      (typeof window !== "undefined" && window.matchMedia("(hover: none)").matches);
    pinned.value = true;
    openedByTouch.value = isTouch;
    if (isTouch) hovered.value = false;
  }

  function triggerElement(): Element | null {
    const value = triggerRef.value;
    if (!value) return null;
    if (value instanceof Element) return value;
    const root = (value as ComponentPublicInstance).$el;
    return root instanceof Element ? root : null;
  }

  function isInsideSelf(target: EventTarget | null): boolean {
    if (!(target instanceof Node)) return false;
    if (triggerElement()?.contains(target)) return true;
    if (popperBodyRef.value?.contains(target)) return true;
    return false;
  }

  function onDocumentPointerDown(event: PointerEvent) {
    if (!open.value) return;
    if (isInsideSelf(event.target)) return;
    closeAll();
  }

  function onDocumentKeyDown(event: KeyboardEvent) {
    if (!open.value) return;
    if (event.key !== "Escape") return;
    // 气泡打开时 Esc 只收起气泡，不再向下传递给弹窗/抽屉的关闭逻辑。
    event.preventDefault();
    event.stopPropagation();
    closeAll();
  }

  function onWindowScroll(event: Event) {
    if (!open.value || !openedByTouch.value) return;
    if (event.target instanceof Node && popperBodyRef.value?.contains(event.target)) return;
    closeAll();
  }

  function onDocumentTouchStart(event: TouchEvent) {
    const touch = event.touches[0];
    if (!touch) return;
    touchStartX = touch.clientX;
    touchStartY = touch.clientY;
  }

  function onDocumentTouchMove(event: TouchEvent) {
    if (!open.value || !openedByTouch.value) return;
    if (isInsideSelf(event.target)) return;
    const touch = event.touches[0];
    if (!touch) return;
    if (Math.hypot(touch.clientX - touchStartX, touch.clientY - touchStartY) > 12) {
      closeAll();
    }
  }

  let listenersAttached = false;

  function attachGlobalListeners() {
    if (listenersAttached || typeof document === "undefined") return;
    listenersAttached = true;
    document.addEventListener("pointerdown", onDocumentPointerDown, true);
    document.addEventListener("keydown", onDocumentKeyDown, true);
    window.addEventListener("scroll", onWindowScroll, { capture: true, passive: true });
    document.addEventListener("touchstart", onDocumentTouchStart, { capture: true, passive: true });
    document.addEventListener("touchmove", onDocumentTouchMove, { capture: true, passive: true });
  }

  function detachGlobalListeners() {
    if (!listenersAttached || typeof document === "undefined") return;
    listenersAttached = false;
    document.removeEventListener("pointerdown", onDocumentPointerDown, true);
    document.removeEventListener("keydown", onDocumentKeyDown, true);
    window.removeEventListener("scroll", onWindowScroll, true);
    document.removeEventListener("touchstart", onDocumentTouchStart, true);
    document.removeEventListener("touchmove", onDocumentTouchMove, true);
  }

  watch(open, (isOpen) => {
    if (isOpen) attachGlobalListeners();
    else detachGlobalListeners();
  });

  onBeforeUnmount(() => {
    clearHoverCloseTimer();
    detachGlobalListeners();
  });

  return {
    triggerRef,
    popperBodyRef,
    hovered,
    pinned,
    openedByTouch,
    open,
    onTriggerPointerDown,
    onTriggerPointerMove,
    onTriggerPointerLeave,
    onPopperPointerEnter,
    onPopperPointerLeave,
    onTriggerClick,
    closeAll,
  };
}
