<script setup lang="ts">
import { t } from "@shared/i18n";
import type { RuleSetSummary } from "@shared/types";
import { Check, ChevronRight, Layers, Link2, Lock, Search } from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import UiDialog from "../ui/UiDialog.vue";
import RuleSetType from "./RuleSetType.vue";

const open = defineModel<boolean>("open", { required: true });
const props = defineProps<{
  sets: ReadonlyMap<string, RuleSetSummary>;
  currentId?: string;
}>();
const emit = defineEmits<{ pick: [id: string] }>();
const query = ref("");
const choices = computed(() => {
  const term = query.value.trim().toLowerCase();
  const sets = Array.from(props.sets.values());
  return term ? sets.filter((item) => [item.name, item.id, item.description, item.iniUrl]
    .some((value) => value.toLowerCase().includes(term))) : sets;
});
watch(open, (value) => {
  if (value) query.value = "";
});

function choose(id: string) {
  if (!open.value) return;
  emit("pick", id);
  open.value = false;
}
</script>

<template>
  <UiDialog
    v-model:open="open"
    :title="currentId ? t('ruleEditor.replaceLocalSet') : t('ruleEditor.selectLocalSet')"
    dialog-class="sg-picker-dialog"
  >
    <template #icon>
      <span class="st-head-icon st-head-icon--violet" aria-hidden="true"><Layers class="h-4 w-4" /></span>
    </template>
    <div class="sg-picker-search">
      <el-input
        v-model="query"
        :aria-label="t('rules.searchRuleSets')"
        :placeholder="t('rules.librarySearch')"
        clearable
      >
        <template #prefix><Search class="h-4 w-4" /></template>
      </el-input>
    </div>
    <div class="sg-set-choices">
      <button
        v-for="item in choices"
        :key="item.id"
        type="button"
        class="sg-set-choice"
        :aria-current="item.id === currentId || undefined"
        :title="item.iniUrl"
        @click="choose(item.id)"
      >
        <span class="sg-choice-name">
          <strong>{{ item.name }}</strong>
          <RuleSetType :behavior="item.behavior" />
        </span>
        <span class="sg-choice-meta">
          <code class="mono">{{ item.id }}</code>
          <span>{{ t("rules.ruleSetEntriesCount", { count: item.ruleCount }) }}</span>
          <span class="sg-choice-access" :class="{ 'is-shared': item.publicEnabled }">
            <Link2 v-if="item.publicEnabled" class="h-3 w-3" /><Lock v-else class="h-3 w-3" />
            {{ item.publicEnabled ? t("rules.linkShared") : t("rules.linkDisabled") }}
          </span>
        </span>
        <Check v-if="item.id === currentId" class="sg-choice-action" />
        <ChevronRight v-else class="sg-choice-action" />
      </button>
      <p v-if="!choices.length" role="status" class="sg-picker-empty">
        {{ sets.size ? t("rules.noMatches") : t("rules.noRuleSetsHint") }}
      </p>
    </div>
  </UiDialog>
</template>

<style scoped>
.sg-picker-search {
  position: sticky;
  top: 0;
  z-index: 1;
  padding-bottom: 10px;
  background: var(--st-bg);
}
.sg-set-choices {
  display: grid;
  gap: 3px;
  grid-template-columns: minmax(0, 1fr);
}
.sg-set-choice {
  display: grid;
  align-items: center;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 4px 10px;
  padding: 10px 12px;
  border-radius: var(--st-r-md);
  text-align: left;
  overflow-wrap: anywhere;
  box-shadow: inset 0 0 0 1px transparent;
  transition: background-color var(--st-t) var(--st-ease), box-shadow var(--st-t) var(--st-ease);
}
.sg-set-choice[aria-current="true"],
.sg-set-choice:hover,
.sg-set-choice:focus-visible {
  background: var(--st-brand-soft);
  box-shadow: inset 0 0 0 1px var(--st-brand-line);
}
.sg-choice-name,
.sg-choice-meta,
.sg-choice-access {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px 10px;
}
.sg-choice-name strong {
  color: var(--st-ink);
  font-size: 13.5px;
  font-weight: 650;
}
.sg-choice-meta {
  grid-column: 1;
  color: var(--st-ink-3);
  font-size: 12px;
}
.sg-choice-access { gap: 4px; }
.sg-choice-access.is-shared { color: var(--st-ok); }
.sg-choice-action {
  grid-area: 1 / 2 / 3;
  width: 16px;
  height: 16px;
  color: var(--st-ink-3);
  transition: transform var(--st-t) var(--st-ease);
}
.sg-set-choice[aria-current="true"] .sg-choice-action,
.sg-set-choice:hover .sg-choice-action {
  color: var(--st-brand-text);
  transform: translateX(2px);
}
.sg-picker-empty {
  padding-block: 24px;
  color: var(--st-ink-3);
  text-align: center;
  font-size: 13px;
}
@media (max-width: 639px) {
  .sg-set-choice { padding-inline: 6px; }
  .sg-choice-meta code { flex-basis: 100%; }
}
</style>
