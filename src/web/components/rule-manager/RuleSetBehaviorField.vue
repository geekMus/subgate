<script setup lang="ts">
import { t } from "@shared/i18n";
import { computed } from "vue";
import UiHelpTip from "../ui/UiHelpTip.vue";
import UiSelect from "../ui/UiSelect.vue";
import RuleSetType from "./RuleSetType.vue";
import { ruleSetBehaviors } from "./ruleLibrary";

const props = defineProps<{ autoDetect?: boolean; disabled?: boolean }>();
const behavior = defineModel<string>({ required: true });
const options = computed(() => {
  const values = ruleSetBehaviors();
  if (props.autoDetect) values.unshift({ value: "auto", label: t("admin.autoDetect") });
  return values;
});
</script>

<template>
  <div>
    <div class="st-label st-label--help">
      {{ t("rules.ruleSetBehavior") }}
      <UiHelpTip :title="t('rules.ruleSetBehavior')" :text="t('rules.ruleSetBehaviorHint')" :width="312">
        <div class="sg-format"><RuleSetType behavior="classical" /><code>DOMAIN-SUFFIX,example.org</code></div>
        <div class="sg-format"><RuleSetType behavior="domain" /><code>+.example.org</code></div>
        <div class="sg-format"><RuleSetType behavior="ipcidr" /><code>192.0.2.0/24</code></div>
      </UiHelpTip>
    </div>
    <UiSelect v-model="behavior" :options="options" :disabled="disabled" :aria-label="t('rules.ruleSetBehavior')" />
  </div>
</template>

<style scoped>
.sg-format {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px 8px;
  font-size: 11px;
}
</style>
