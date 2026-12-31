<script setup lang="ts">
import { ruleSetBehaviorLabel } from "./ruleLibrary";

defineProps<{ behavior: string }>();
</script>

<template>
  <span class="sg-set-type" :data-behavior="behavior">{{ ruleSetBehaviorLabel(behavior) }}</span>
</template>

<style scoped>
.sg-set-type {
  display: inline-flex;
  padding: 2px 7px;
  border-radius: 5px;
  font-size: 11px;
  line-height: 16px;
  font-weight: 550;
  white-space: nowrap;
  background: var(--st-violet-soft);
  color: var(--st-violet);
}
.sg-set-type[data-behavior="domain"] {
  background: var(--st-teal-soft);
  color: var(--st-teal);
}
.sg-set-type[data-behavior="ipcidr"] {
  background: var(--st-info-soft);
  color: var(--st-info);
}
</style>
