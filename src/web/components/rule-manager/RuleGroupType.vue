<script setup lang="ts">
import { groupKindLabel } from "./ruleRouting";

defineProps<{ kind: string }>();
</script>

<template>
  <span class="sg-group-type" :data-kind="kind" :title="kind">{{ groupKindLabel(kind) }}</span>
</template>

<style scoped>
.sg-group-type {
  flex: none;
  max-width: 60%;
  font-size: 11px;
  line-height: 18px;
  padding: 0 6px;
  border-radius: 4px;
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  overflow-wrap: anywhere;
}
.sg-group-type[data-kind="url-test"] { background: var(--st-teal-soft); color: var(--st-teal); }
.sg-group-type[data-kind="load-balance"] { background: var(--st-violet-soft); color: var(--st-violet); }
.sg-group-type[data-kind="fallback"] { background: var(--st-warn-soft); color: var(--st-warn); }
</style>
