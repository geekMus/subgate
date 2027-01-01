<script setup lang="ts">
function navigate(event: KeyboardEvent) {
  if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
  const bar = event.currentTarget as HTMLElement;
  const tabs = Array.from(bar.querySelectorAll<HTMLButtonElement>("button:enabled"))
    .filter((tab) => tab.offsetWidth > 0);
  const current = tabs.indexOf(event.target as HTMLButtonElement);
  if (current < 0) return;
  event.preventDefault();
  let next = current + (event.key === "ArrowLeft" ? -1 : 1);
  if (event.key === "Home") next = 0;
  if (event.key === "End") next = tabs.length - 1;
  const tab = tabs[(next + tabs.length) % tabs.length]!;
  tab.focus({ preventScroll: true });
  tab.click();
}
</script>

<template>
  <div role="tablist" class="sg-rule-tabs" @keydown="navigate">
    <slot />
  </div>
</template>

<style scoped>
.sg-rule-tabs {
  --active: 0;
  --tab-gap: 3px;
  --tab-color: var(--st-brand-text);
  position: relative;
  isolation: isolate;
  display: grid;
  grid-auto-flow: column;
  grid-auto-columns: minmax(0, 1fr);
  grid-template-rows: auto;
  gap: var(--tab-gap);
  padding: 3px;
  border-radius: var(--st-r-lg);
  background: var(--st-bg-soft);
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--st-line) 65%, transparent);
}
.sg-rule-tabs:has(> :nth-child(2):is([aria-selected="true"], [aria-pressed="true"])) { --active: 1; }
.sg-rule-tabs:has(> :nth-child(3):is([aria-selected="true"], [aria-pressed="true"])) { --active: 2; }
.sg-rule-tabs:has(> :nth-child(4):is([aria-selected="true"], [aria-pressed="true"])) { --active: 3; }

/* The first grid track defines the thumb, including when a tab is hidden on mobile. */
.sg-rule-tabs::before {
  content: "";
  position: absolute;
  grid-area: 1 / 1 / 2 / 2;
  inset: 0;
  border-radius: calc(var(--st-r-lg) - 3px);
  background: var(--tab-bg, var(--st-seg-active-bg));
  box-shadow: var(--st-shadow-1), inset 0 0 0 1px color-mix(in srgb, var(--tab-color) 18%, transparent);
  pointer-events: none;
  transform: translateX(calc(var(--active) * (100% + var(--tab-gap))));
  transition: transform 310ms cubic-bezier(.22, 1, .36, 1), box-shadow var(--st-t) var(--st-ease);
}
.sg-rule-tabs :slotted(button) {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  min-width: 0;
  min-height: 32px;
  padding: 4px 8px;
  color: var(--st-ink-2);
  font-size: 12.5px;
  font-weight: 550;
  line-height: 1.35;
  border-radius: 7px;
  transition: color var(--st-t) var(--st-ease), background-color var(--st-t) var(--st-ease);
}
.sg-rule-tabs :slotted(button:hover:not(:disabled, :is([aria-selected="true"], [aria-pressed="true"]))) {
  background: color-mix(in srgb, var(--st-line) 50%, transparent);
}
.sg-rule-tabs :slotted(button:is([aria-selected="true"], [aria-pressed="true"])) {
  color: var(--active-tab-text, var(--tab-color));
  font-weight: 650;
}
.sg-rule-tabs :slotted(button:focus-visible) {
  outline: 2px solid var(--st-brand);
  outline-offset: -1px;
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-rule-tabs :slotted(button) {
    min-height: 36px;
  }
}
@media (max-width: 419px) {
  .sg-rule-tabs :slotted(button) {
    gap: 4px;
    padding-inline: 3px;
    font-size: 12px;
  }
}
@media (prefers-reduced-motion: reduce) {
  .sg-rule-tabs::before {
    transition: none;
  }
}
</style>
