import { computed, onBeforeUnmount, shallowRef, watch } from "vue";

export function useDialogFullscreen(isOpen: () => boolean) {
  const activeDialog = shallowRef<HTMLElement | null>(null);
  const fullscreen = computed(() => activeDialog.value !== null);

  function onFullscreenChange() {
    if (document.fullscreenElement !== activeDialog.value) restore();
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.isComposing) return;
    if (activeDialog.value?.querySelector(".st-help-tip-btn.is-open")) return;
    const dialog = event.target instanceof Element && event.target.closest(".el-dialog");
    if (dialog && dialog !== activeDialog.value) return;
    event.preventDefault();
    event.stopPropagation();
    restore();
  }

  function exitNativeFullscreen(dialog: HTMLElement) {
    if (document.fullscreenElement === dialog) {
      // A browser-initiated exit can complete before the request resolves.
      void document.exitFullscreen().catch(onFullscreenChange);
    }
  }

  function restore() {
    const dialog = activeDialog.value;
    if (!dialog) return;
    activeDialog.value = null;
    document.removeEventListener("fullscreenchange", onFullscreenChange);
    window.removeEventListener("keydown", onKeydown, true);
    exitNativeFullscreen(dialog);
  }

  async function toggleFullscreen(event: MouseEvent) {
    if (activeDialog.value) return restore();
    const dialog = (event.currentTarget as HTMLElement).closest<HTMLElement>(".el-dialog");
    if (!dialog || !isOpen()) return;

    // Element Plus also fills the viewport when native fullscreen is unavailable.
    activeDialog.value = dialog;
    window.addEventListener("keydown", onKeydown, true);
    if (!document.fullscreenEnabled || !dialog.requestFullscreen || document.fullscreenElement) return;

    try {
      await dialog.requestFullscreen();
    } catch {
      return;
    }
    // The dialog can close while the browser is entering fullscreen.
    if (activeDialog.value !== dialog) {
      exitNativeFullscreen(dialog);
      return;
    }
    document.addEventListener("fullscreenchange", onFullscreenChange);
    onFullscreenChange();
  }

  watch(isOpen, (open) => {
    if (!open) restore();
  });
  onBeforeUnmount(restore);

  return { fullscreen, toggleFullscreen, restore };
}
