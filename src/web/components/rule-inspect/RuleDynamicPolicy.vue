<script setup lang="ts">
import { locale, t } from "@shared/i18n";
import type { InspectionSummary, PolicyText } from "@shared/types";
import { Check, ChevronDown, Info, Zap } from "lucide-vue-next";
import { computed, ref, useId, watch } from "vue";
import { legacyPolicyLabel } from "../../ruleCenterUi";
import UiCollapse from "../ui/UiCollapse.vue";

const props = defineProps<{ summary: InspectionSummary }>();
const detailsId = useId();
const open = ref(true);
const example = computed(() => props.summary.dynamicPolicy?.example);

watch(() => props.summary, () => {
  open.value = true;
});

function localized(text: PolicyText) {
  return text[locale.value] || text.zh || text.en;
}

const items = computed(() => {
  const policy = props.summary.dynamicPolicy;
  if (!policy) {
    return props.summary.dynamicFeatures.map((id) => ({ id, title: legacyPolicyLabel(id), description: "" }));
  }
  return policy.items.map((item) => ({
    id: item.id,
    title: localized(item.title),
    description: localized(item.description),
  }));
});
</script>

<template>
  <section class="ri-panel ri-policy" :aria-label="t('inspection.dynamicPolicy')">
    <h3 class="ri-panel-title">
      <button
        type="button"
        class="ri-policy-toggle"
        :aria-expanded="open"
        :aria-controls="detailsId"
        @click="open = !open"
      >
        <span class="ri-section-icon ri-tone--brand" aria-hidden="true"><Zap /></span>
        <span>{{ t("inspection.dynamicPolicy") }}</span>
        <span class="ri-badge ri-badge--ok">{{ t("inspection.policiesEnabled", { count: items.length }) }}</span>
        <ChevronDown class="ri-policy-chevron" aria-hidden="true" />
      </button>
    </h3>
    <p v-for="notice in summary.dynamicPolicy?.notices" :key="notice.zh" class="ri-policy-notice">
      <Info aria-hidden="true" />{{ localized(notice) }}
    </p>
    <UiCollapse :id="detailsId" :open="open">
      <p class="ri-panel-desc">{{ t("inspection.policyScope") }}</p>
      <ul class="ri-policy-list">
        <li v-for="item in items" :key="item.id" class="ri-policy-item">
          <Check aria-hidden="true" />
          <div>
            <strong>{{ item.title }}</strong>
            <p v-if="item.description">{{ item.description }}</p>
          </div>
        </li>
      </ul>
      <div v-if="example" class="ri-policy-example">
        <span>{{ localized(example.context) }}</span>
        <strong v-for="result in example.results" :key="result.zh">{{ localized(result) }}</strong>
      </div>
    </UiCollapse>
  </section>
</template>
