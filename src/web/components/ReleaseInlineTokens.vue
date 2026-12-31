<script setup lang="ts">
import type { InlineToken } from "../utils/releaseNotes";

defineOptions({ name: "ReleaseInlineTokens" });

defineProps<{
  tokens: readonly InlineToken[];
}>();
</script>

<template>
  <template v-for="(token, idx) in tokens" :key="idx">
    <strong v-if="token.type === 'strong'" class="st-rn-strong">
      <ReleaseInlineTokens :tokens="token.tokens" />
    </strong>
    <code v-else-if="token.type === 'code'" class="st-rn-code mono">{{ token.text }}</code>
    <a
      v-else-if="token.type === 'link'"
      class="st-rn-link"
      :class="{ 'is-pr': token.text.startsWith('#') }"
      :href="token.href"
      target="_blank"
      rel="noopener noreferrer"
    >{{ token.text }}</a>
    <template v-else>{{ token.text }}</template>
  </template>
</template>
