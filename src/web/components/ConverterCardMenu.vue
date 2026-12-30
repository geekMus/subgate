<script setup lang="ts">
import { t } from "@shared/i18n";
import { FileText, MoreHorizontal, RefreshCw, RotateCcw, Settings2, Trash2 } from "lucide-vue-next";
import { computed, onBeforeUnmount, ref, watch, type Component } from "vue";
import UiButton from "./ui/UiButton.vue";

type MenuKey = "restart" | "rollback" | "logs" | "configure" | "uninstall";

interface MenuItem {
  key: MenuKey;
  label: string;
  icon: Component;
  danger?: boolean;
  confirmText?: string;
  confirmLabel?: string;
}

const props = defineProps<{
  name: string;
  docker: boolean;
  hasPreviousVersion: boolean;
  disabled?: boolean;
}>();

const emit = defineEmits<{
  restart: [];
  rollback: [];
  logs: [];
  configure: [];
  uninstall: [];
}>();

const open = ref(false);
const pending = ref<MenuKey | null>(null);
const placement = ref<"down" | "up">("down");
const controlRef = ref<HTMLElement | null>(null);
const triggerRef = ref<{ focus?: () => void; $el?: unknown } | null>(null);

function focusTrigger() {
  const trigger = triggerRef.value;
  if (!trigger) return;
  if (typeof trigger.focus === "function") {
    trigger.focus();
    return;
  }
  if (trigger.$el instanceof HTMLElement) trigger.$el.focus();
}

function closeMenu() {
  open.value = false;
}

function toggleMenu() {
  if (!open.value && controlRef.value) {
    const rect = controlRef.value.getBoundingClientRect();
    const spaceBelow = window.innerHeight - rect.bottom;
    const spaceAbove = rect.top;
    // 菜单展开确认块后约 280px 高，空间不足时向上展开，避免被滚动容器裁切。
    placement.value = spaceBelow >= 300 || spaceBelow >= spaceAbove ? "down" : "up";
  }
  open.value = !open.value;
}

const items = computed<MenuItem[]>(() => {
  const list: MenuItem[] = [];
  if (props.docker) {
    list.push({
      key: "restart",
      label: t("converters.restart"),
      icon: RefreshCw,
      confirmText: t("converters.restartWarning", { name: props.name }),
      confirmLabel: t("converters.confirmRestart"),
    });
    if (props.hasPreviousVersion) {
      list.push({
        key: "rollback",
        label: t("converters.rollback"),
        icon: RotateCcw,
        confirmText: t("converters.rollBackNamePreviousImageRecreate", { name: props.name }),
        confirmLabel: t("converters.confirmRollback"),
      });
    }
    list.push({ key: "logs", label: t("admin.logs"), icon: FileText });
    list.push({ key: "configure", label: t("converters.config"), icon: Settings2 });
  }
  list.push({
    key: "uninstall",
    label: t("converters.uninstall"),
    icon: Trash2,
    danger: true,
    confirmText: t("converters.uninstallNameContainerInstanceItsManaged", { name: props.name }),
    confirmLabel: t("converters.uninstallInstance"),
  });
  return list;
});

function activate(item: MenuItem) {
  if (!item.confirmText) {
    closeMenu();
    if (item.key === "logs") emit("logs");
    else if (item.key === "configure") emit("configure");
    return;
  }
  pending.value = pending.value === item.key ? null : item.key;
}

function cancel() {
  pending.value = null;
}

function confirm(item: MenuItem) {
  closeMenu();
  pending.value = null;
  if (item.key === "restart") emit("restart");
  else if (item.key === "rollback") emit("rollback");
  else if (item.key === "uninstall") emit("uninstall");
}

function onDocumentPointerDown(event: PointerEvent) {
  if (!open.value) return;
  const target = event.target;
  if (target instanceof Node && !controlRef.value?.contains(target)) closeMenu();
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape" && open.value) {
    event.preventDefault();
    closeMenu();
    focusTrigger();
  }
}

watch(open, (visible) => {
  if (typeof document === "undefined") return;
  if (visible) {
    document.addEventListener("pointerdown", onDocumentPointerDown);
    document.addEventListener("keydown", onKeydown);
  } else {
    pending.value = null;
    document.removeEventListener("pointerdown", onDocumentPointerDown);
    document.removeEventListener("keydown", onKeydown);
  }
});

onBeforeUnmount(() => {
  if (typeof document === "undefined") return;
  document.removeEventListener("pointerdown", onDocumentPointerDown);
  document.removeEventListener("keydown", onKeydown);
});
</script>

<template>
  <div ref="controlRef" class="st-conv-menu-control">
    <UiButton
      ref="triggerRef"
      :variant="open ? 'soft' : 'ghost'"
      size="sm"
      class="h-8 px-2.5"
      :disabled="disabled"
      :aria-expanded="open"
      aria-haspopup="menu"
      :aria-label="t('admin.moreActions')"
      :title="t('admin.moreActions')"
      @click="toggleMenu"
    >
      <MoreHorizontal class="h-3.5 w-3.5" />
      {{ t("converters.more") }}
    </UiButton>

    <Transition :name="placement === 'up' ? 'el-zoom-in-bottom' : 'el-zoom-in-top'">
      <div
        v-if="open"
        class="st-conv-menu"
        :class="{ 'is-up': placement === 'up' }"
        role="menu"
        :aria-label="t('admin.moreActions')"
      >
        <template v-for="item in items" :key="item.key">
          <button
            type="button"
            class="st-conv-menu-item"
            :class="{ 'is-danger': item.danger, 'is-pending': pending === item.key }"
            role="menuitem"
            :aria-haspopup="item.confirmText ? 'dialog' : undefined"
            :aria-expanded="item.confirmText ? pending === item.key : undefined"
            @click="activate(item)"
          >
            <component :is="item.icon" class="h-3.5 w-3.5" />
            <span>{{ item.label }}</span>
          </button>
          <div
            v-if="item.confirmText"
            class="st-conv-menu-slot"
            :class="{ 'is-open': pending === item.key }"
            :aria-hidden="pending !== item.key"
          >
            <div class="st-conv-menu-slot-inner">
              <div class="st-conv-menu-confirm" role="group" :aria-label="item.confirmLabel">
                <p class="st-conv-menu-confirm-text">{{ item.confirmText }}</p>
                <div class="st-conv-menu-confirm-actions">
                  <UiButton variant="quiet" size="sm" @click="cancel">{{ t("common.cancel") }}</UiButton>
                  <UiButton :variant="item.danger ? 'danger' : 'primary'" size="sm" @click="confirm(item)">
                    {{ item.confirmLabel }}
                  </UiButton>
                </div>
              </div>
            </div>
          </div>
        </template>
      </div>
    </Transition>
  </div>
</template>

<style scoped>
.st-conv-menu-control {
  position: relative;
  display: inline-flex;
  flex: none;
  align-items: center;
}
.st-conv-menu {
  position: absolute;
  z-index: 1200;
  top: calc(100% + var(--st-popup-offset, 8px));
  right: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
  width: 240px;
  padding: 5px;
  border: 1px solid var(--st-line);
  border-radius: 12px;
  background: var(--st-bg);
  box-shadow: var(--st-shadow-2);
}
.st-conv-menu.is-up {
  top: auto;
  bottom: calc(100% + var(--st-popup-offset, 8px));
}
.st-conv-menu-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 7px 8px;
  border: 0;
  border-radius: 8px;
  background: none;
  color: var(--st-ink-2);
  font-size: 12.5px;
  line-height: 1.4;
  text-align: left;
  cursor: pointer;
  transition:
    background-color 0.16s ease,
    color 0.16s ease;
}
.st-conv-menu-item:hover,
.st-conv-menu-item:focus-visible,
.st-conv-menu-item.is-pending {
  background: var(--st-bg-soft);
  color: var(--st-ink);
}
.st-conv-menu-item.is-danger {
  color: var(--st-danger);
}
.st-conv-menu-item.is-danger:hover,
.st-conv-menu-item.is-danger:focus-visible,
.st-conv-menu-item.is-danger.is-pending {
  background: var(--st-danger-soft);
  color: var(--st-danger);
}
/* 确认块用 grid-rows 做高度过渡，避免整块菜单重建与跳动。 */
.st-conv-menu-slot {
  display: grid;
  grid-template-rows: 0fr;
  opacity: 0;
  transition:
    grid-template-rows 0.22s ease,
    opacity 0.16s ease;
}
.st-conv-menu-slot.is-open {
  grid-template-rows: 1fr;
  opacity: 1;
}
.st-conv-menu-slot-inner {
  overflow: hidden;
}
.st-conv-menu-confirm {
  margin: 2px 0 6px;
  padding: 9px 10px;
  border-radius: 8px;
  background: var(--st-bg-soft);
}
.st-conv-menu-confirm-text {
  margin: 0 0 8px;
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.55;
}
.st-conv-menu-confirm-actions {
  display: flex;
  justify-content: flex-end;
  gap: 6px;
}
@media (prefers-reduced-motion: reduce) {
  .st-conv-menu-slot,
  .st-conv-menu-item {
    transition: none;
  }
}
</style>
