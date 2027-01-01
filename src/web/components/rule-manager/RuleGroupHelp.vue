<script setup lang="ts">
import { t } from "@shared/i18n";
import { GROUP_KINDS, groupKindHint } from "../../ruleCenterUi";
import UiHelpTip from "../ui/UiHelpTip.vue";
import RuleGroupType from "./RuleGroupType.vue";

defineProps<{ includeRelay?: boolean }>();
</script>

<template>
  <UiHelpTip :title="t('inspection.howGroupsChoose')" :width="312">
    <div v-for="kind in includeRelay ? [...GROUP_KINDS, 'relay'] : GROUP_KINDS" :key="kind" class="sg-kind-help">
      <div><RuleGroupType :kind="kind" /><code>{{ kind }}</code></div>
      <p>{{ groupKindHint(kind) }}</p>
    </div>
  </UiHelpTip>
</template>

<style scoped>
.sg-kind-help > div {
  display: flex;
  gap: 8px;
  align-items: center;
  font-weight: 600;
}
.sg-kind-help code {
  color: var(--st-ink-3);
  font-size: 11px;
  font-weight: 400;
}
.sg-kind-help p { margin: 3px 0 0; }
</style>
