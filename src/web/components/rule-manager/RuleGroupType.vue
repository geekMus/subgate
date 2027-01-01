<script setup lang="ts">
import { groupKindHint, groupKindLabel } from "../../ruleCenterUi";

defineProps<{ kind: string }>();
</script>

<template>
  <span class="sg-group-type" :data-kind="kind" :title="groupKindHint(kind) || kind">{{ groupKindLabel(kind) }}</span>
</template>

<style scoped>
.sg-group-type {
  --tone: var(--st-brand-text, var(--pub-accent-strong));
  flex: none;
  max-width: 60%;
  font-size: 11px;
  line-height: 18px;
  padding: 0 6px;
  border-radius: 4px;
  background: color-mix(in srgb, var(--tone) 12%, transparent);
  color: var(--tone);
  overflow-wrap: anywhere;
}
.sg-group-type[data-kind="url-test"] { --tone: var(--st-teal, var(--pub-ok)); }
.sg-group-type[data-kind="load-balance"] { --tone: var(--st-violet, color-mix(in srgb, #9054ef 70%, var(--pub-ink))); }
.sg-group-type[data-kind="fallback"] { --tone: var(--st-warn, var(--pub-warn)); }
</style>
