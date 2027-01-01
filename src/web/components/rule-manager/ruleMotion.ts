import type { ObjectDirective } from "vue";

// Animate the panel in place so scroll containers, forms and their selections survive a tab change.
export const vRuleReveal: ObjectDirective<HTMLElement, string> = {
  updated(element, { value, oldValue }) {
    if (value === oldValue || !element.animate || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    element.animate(
      [{ opacity: 0.42, transform: "translateY(6px)" }, { opacity: 1, transform: "translateY(0)" }],
      { duration: 240, easing: "cubic-bezier(.22, 1, .36, 1)" },
    );
  },
};
