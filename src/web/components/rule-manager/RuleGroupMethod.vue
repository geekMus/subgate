<script setup lang="ts">
import { t } from "@shared/i18n";
import { computed } from "vue";
import { GROUP_KINDS, groupKindLabel } from "../../ruleCenterUi";
import UiSelect from "../ui/UiSelect.vue";
import RuleGroupHelp from "./RuleGroupHelp.vue";

const props = defineProps<{ required?: boolean; disabled?: boolean }>();
const kind = defineModel<string>({ required: true });
const options = computed(() => {
  // Preserve imported methods like relay without offering them for new groups.
  const kinds = kind.value && !GROUP_KINDS.includes(kind.value) ? [...GROUP_KINDS, kind.value] : GROUP_KINDS;
  return kinds.map((value) => ({ value, label: groupKindLabel(value) }));
});
</script>

<template>
  <div>
    <div class="st-label st-label--help" :class="{ 'st-label--required': props.required }">
      {{ t("inspection.selectionMethod") }}
      <RuleGroupHelp :include-relay="kind === 'relay'" />
    </div>
    <UiSelect
      v-model="kind"
      :options="options"
      :disabled="disabled"
      :aria-label="t('inspection.selectionMethod')"
    />
  </div>
</template>
