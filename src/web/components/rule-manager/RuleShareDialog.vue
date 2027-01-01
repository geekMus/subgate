<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleSetSummary, RuleSummary } from "@shared/types";
import { ArrowLeft, CircleAlert, ChevronRight, Globe, Layers, Route } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import { api } from "../../api";
import UiDialog from "../ui/UiDialog.vue";
import UiSwitch from "../ui/UiSwitch.vue";
import RuleFileLink from "./RuleFileLink.vue";
import { blockedRuleSetIds, isRoutingRule, type LibraryItem } from "./ruleLibrary";

const props = defineProps<{
  item: LibraryItem | null;
  rules: RuleSummary[];
  ruleSets: RuleSetSummary[];
  publicSetIds: ReadonlySet<string>;
  publicBaseUrl: string;
}>();
const emit = defineEmits<{
  close: [];
  changed: [item: LibraryItem, enabled: boolean];
  refresh: [];
}>();
const saving = ref(false);
const error = ref("");
const dependency = ref("");
const item = computed(() => {
  if (dependency.value) {
    const set = props.ruleSets.find((entry) => entry.id === dependency.value);
    if (set) return set;
  }
  return props.item;
});
const routing = computed(() => item.value && isRoutingRule(item.value));
const blocked = computed(() => {
  if (!item.value) return [];
  return blockedRuleSetIds(item.value, props.publicSetIds).map((id) => {
    const set = props.ruleSets.find((entry) => entry.id === id);
    return { id, name: set?.name };
  });
});
const affectedRules = computed(() => {
  const current = item.value;
  if (!current || isRoutingRule(current) || !current.publicEnabled) return [];
  return props.rules.filter((rule) => rule.publicEnabled && rule.ruleSetIds.includes(current.id));
});
watch(() => props.item?.id, () => { dependency.value = ""; });
watch(() => item.value?.id, () => { error.value = ""; });

async function toggle(enabled: boolean) {
  const current = item.value;
  if (!current || saving.value) return;
  saving.value = true;
  error.value = "";
  try {
    const result = isRoutingRule(current)
      ? await api.setRuleSharing(current.id, enabled)
      : await api.setRuleSetSharing(current.id, enabled);
    emit("changed", current, result.publicEnabled);
  } catch (err) {
    error.value = err instanceof Error ? err.message : t("common.unknownError");
    emit("refresh");
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <UiDialog
    :open="Boolean(item)"
    :title="routing ? t('rules.shareRouting') : t('rules.shareRuleSet')"
    size="md"
    dialog-class="sg-share-dialog"
    @update:open="(open) => !open && !saving && emit('close')"
  >
    <div v-if="item" class="sg-share">
      <button v-if="dependency" type="button" class="sg-share-back" :disabled="saving" @click="dependency = ''">
        <ArrowLeft class="h-4 w-4" />{{ t("rules.backToShare") }}
      </button>
      <div class="sg-share-identity">
        <span class="st-head-icon" :class="routing ? 'st-head-icon--blue' : 'st-head-icon--violet'">
          <Route v-if="routing" class="h-4 w-4" />
          <Layers v-else class="h-4 w-4" />
        </span>
        <div class="min-w-0">
          <h3>{{ item.name }}</h3>
          <code class="mono">{{ item.id }}</code>
        </div>
      </div>
      <div class="sg-share-access">
        <div class="sg-share-switch">
          <Globe class="h-4 w-4 shrink-0 text-ink-3" />
          <strong>{{ t("rules.publicLink") }}</strong>
          <UiSwitch
            :model-value="item.publicEnabled"
            :label="t('rules.publicLink')"
            :disabled="saving || (!item.publicEnabled && blocked.length > 0)"
            @update:model-value="toggle"
          />
        </div>
        <p>{{ routing ? t("rules.shareRoutingHelp") : t("rules.shareSetHelp") }}</p>
        <RuleFileLink
          v-if="item.publicEnabled && !blocked.length"
          :key="item.id"
          :item="item"
          :public-base-url="publicBaseUrl"
          @copy-error="error = t('common.copyFailed')"
        />
      </div>
      <div v-if="blocked.length" class="sg-share-notice">
        <CircleAlert class="mt-0.5 h-4 w-4 shrink-0" />
        <div class="min-w-0">
          <strong>{{ item.publicEnabled ? t("rules.sharePaused") : t("rules.shareRequiresSets") }}</strong>
          <p>{{ t("rules.shareDependencies") }}</p>
          <div v-for="set in blocked" :key="set.id">
            <button v-if="set.name" type="button" :disabled="saving" @click="dependency = set.id">
              {{ set.name }} <ChevronRight class="h-3.5 w-3.5 shrink-0" />
            </button>
            <p v-else class="mono">{{ set.id }} · {{ t("rules.ruleSetMissing") }}</p>
          </div>
        </div>
      </div>
      <div v-if="affectedRules.length" class="sg-share-notice">
        <CircleAlert class="mt-0.5 h-4 w-4 shrink-0" />
        <p>{{ t("rules.pauseDependentLinks", { names: affectedRules.map((rule) => rule.name).join(" / ") }) }}</p>
      </div>
      <p v-if="error" class="text-danger" role="alert">{{ error }}</p>
    </div>
  </UiDialog>
</template>

<style scoped>
.sg-share {
  display: grid;
  gap: 16px;
  font-size: 13px;
  line-height: 1.65;
  overflow-wrap: anywhere;
  color: var(--st-ink-2);
}
.sg-share-identity,
.sg-share-switch,
.sg-share-notice {
  display: flex;
  align-items: center;
  gap: 9px;
}
.sg-share-identity {
  padding-bottom: 14px;
  border-bottom: 1px solid var(--st-line);
}
.sg-share-identity h3 {
  color: var(--st-ink);
  font-size: 15px;
  font-weight: 650;
}
.sg-share-identity code {
  color: var(--st-ink-3);
  font-size: 12px;
}
.sg-share-access {
  display: grid;
  min-width: 0;
  gap: 8px;
}
.sg-share-switch strong {
  flex: 1;
  color: var(--st-ink);
  font-weight: 600;
}
.sg-share-notice {
  align-items: flex-start;
  border-radius: var(--st-r-lg);
  padding: 12px;
  background: var(--st-warn-soft);
  color: var(--st-warn);
}
.sg-share-back,
.sg-share-notice button {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-height: 36px;
  text-align: left;
  color: var(--st-brand-text);
}
</style>
