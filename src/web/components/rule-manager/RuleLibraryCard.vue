<script setup lang="ts">
import { t } from "@shared/i18n";
import {
  CircleAlert, Clock3, Download, Eye, Files, Globe, Layers, Link2, List, MoreHorizontal,
  Network, Pencil, RotateCcw, Route, ScanSearch, Send, Share2, Trash2,
} from "lucide-vue-next";
import { computed } from "vue";
import { formatFullTime, formatShortTime } from "../../format";
import { POPUP_OFFSET } from "../../popupOffset";
import UiButton from "../ui/UiButton.vue";
import RuleFileLink from "./RuleFileLink.vue";
import {
  enabledCount, isRoutingRule, ruleSetBehaviorLabel, type LibraryAction, type LibraryItem,
} from "./ruleLibrary";

const props = defineProps<{
  item: LibraryItem;
  paused: boolean;
  publicBaseUrl: string;
  inspecting: boolean;
  restoring: boolean;
}>();
const emit = defineEmits<{
  action: [command: LibraryAction];
  copyError: [];
}>();
const rule = computed(() => isRoutingRule(props.item) ? props.item : null);
const ruleSet = computed(() => isRoutingRule(props.item) ? null : props.item);
const draft = computed(() => rule.value?.status === "draft");
const version = computed(() => props.item.id.endsWith("--dev") ? t("admin.testChannel") : t("remoteConfig.stableChannel"));
const entryLabel = computed(() => {
  const count = enabledCount(props.item);
  const stats = rule.value?.stats;
  if (stats && stats.enabledEntries < stats.entryCount) {
    return t("rules.enabledOfTotal", { count, total: stats.entryCount + stats.extraRules });
  }
  return t("rules.ruleSetEntriesCount", { count });
});
const shareLabel = computed(() => {
  if (props.paused) return t("rules.sharePaused");
  return props.item.publicEnabled ? t("rules.linkShared") : t("rules.share");
});
</script>

<template>
  <article class="st-card sg-library-card" :data-id="item.id">
    <header class="sg-card-head">
      <span class="sg-card-icon" :class="{ 'is-set': ruleSet }" aria-hidden="true">
        <Route v-if="rule" class="h-5 w-5" />
        <Layers v-else class="h-5 w-5" />
      </span>
      <div class="sg-card-identity">
        <div class="sg-card-title">
          <button
            type="button"
            :class="rule ? 'sg-rule-name-btn' : 'sg-rs-name'"
            @click="emit('action', 'edit')"
          >{{ item.name }}</button>
          <span v-if="rule" class="st-pill st-pill--dot" :class="draft ? 'st-pill--warn' : 'st-pill--ok'">
            {{ draft ? t("rules.draft") : t("inspection.published") }}
          </span>
          <span v-if="ruleSet" class="st-pill st-pill--accent">{{ ruleSetBehaviorLabel(ruleSet.behavior) }}</span>
        </div>
        <div class="sg-card-source">
          <code class="mono">{{ item.id }}</code>
          <span v-if="item.isPreset">{{ t("rules.presetVersion", { version }) }}</span>
          <span v-else-if="rule?.source.kind === 'remote'" :title="rule.source.url">{{ t("rules.remoteSource") }}</span>
          <span v-if="item.presetModified" class="sg-modified">{{ t("rules.ruleSetPresetModified") }}</span>
        </div>
      </div>
    </header>

    <div class="sg-card-body">
      <p v-if="item.description.trim()" class="sg-card-description">{{ item.description }}</p>
      <div class="sg-card-details">
        <span><List />{{ entryLabel }}</span>
        <template v-if="rule">
          <span><Network />{{ t("rules.policyGroupCount", { count: rule.stats.groupCount }) }}</span>
          <span v-if="rule.ruleSetIds.length" :title="rule.ruleSetIds.join(' / ')">
            <Layers />{{ t("rules.setCount", { count: rule.ruleSetIds.length }) }}
          </span>
          <button v-if="rule.publicGroups.length" type="button" @click="emit('action', 'public-config')">
            <Globe />{{ t("rules.publicGroupNames", { names: rule.publicGroups.join(" / ") }) }}
          </button>
        </template>
        <span v-if="ruleSet" :title="ruleSet.referencedBy.map((ref) => ref.ruleName).join(' / ')">
          <Files />{{ t("rules.ruleSetRefCount", { count: ruleSet.referencedBy.length }) }}
        </span>
        <span class="sg-card-time" :title="formatFullTime(item.updatedAt)">
          <Clock3 />{{ t("rules.updatedTime", { time: formatShortTime(item.updatedAt) }) }}
        </span>
      </div>
    </div>

    <RuleFileLink
      v-if="item.publicEnabled && !paused"
      class="sg-card-link"
      :item="item"
      :public-base-url="publicBaseUrl"
      @copy-error="emit('copyError')"
    />

    <div class="sg-rule-actions">
      <UiButton variant="primary" @click="emit('action', 'edit')">
        <Pencil class="h-3.5 w-3.5" />{{ t("admin.edit") }}
      </UiButton>
      <UiButton v-if="draft" variant="quiet" @click="emit('action', 'publish')">
        <Send class="h-3.5 w-3.5" />{{ t("rules.publish") }}
      </UiButton>
      <UiButton v-else class="sg-share-button" :class="{ 'is-paused': paused }" @click="emit('action', 'share')">
        <CircleAlert v-if="paused" class="h-3.5 w-3.5" />
        <Link2 v-else-if="item.publicEnabled" class="h-4 w-4" />
        <Share2 v-else class="h-3.5 w-3.5" />
        {{ shareLabel }}
      </UiButton>
      <el-dropdown
        popper-class="sg-rule-menu-popper"
        trigger="click"
        placement="bottom-end"
        :popper-options="{ modifiers: [{ name: 'offset', options: { offset: [0, POPUP_OFFSET] } }] }"
        @command="(command: LibraryAction) => emit('action', command)"
      >
        <UiButton icon-only class="sg-rule-more-btn" :title="t('admin.moreActions')" :aria-label="t('admin.moreActions')">
          <MoreHorizontal class="h-4 w-4" />
        </UiButton>
        <template #dropdown>
          <el-dropdown-menu>
            <template v-if="rule">
              <el-dropdown-item command="readonly">
                <Eye class="h-4 w-4" />{{ t("rules.viewReadOnly") }}
              </el-dropdown-item>
              <el-dropdown-item command="inspect" :disabled="inspecting">
                <ScanSearch class="h-4 w-4" />{{ t("common.ruleInspector") }}
              </el-dropdown-item>
              <el-dropdown-item v-if="!draft" command="public-config">
                <Globe class="h-4 w-4" />{{ t("rules.publicPageGroup") }}
              </el-dropdown-item>
              <el-dropdown-item command="export">
                <Download class="h-4 w-4" />{{ t("rules.exportRule") }}
              </el-dropdown-item>
            </template>
            <el-dropdown-item
              v-if="item.isPreset"
              command="reset"
              :disabled="restoring || !item.presetModified"
              :title="item.presetModified ? t('admin.resetPreset') : t('rules.resetUnavailableUnmodified')"
            >
              <RotateCcw class="h-4 w-4" />{{ t("admin.resetPreset") }}
            </el-dropdown-item>
            <el-dropdown-item command="delete" :divided="Boolean(item.isPreset || rule)">
              <span class="is-danger"><Trash2 class="h-4 w-4" />{{ rule ? t("admin.deleteRule") : t("rules.deleteRuleSetTitle") }}</span>
            </el-dropdown-item>
          </el-dropdown-menu>
        </template>
      </el-dropdown>
    </div>
  </article>
</template>

<style scoped>
.sg-library-card {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 12px 16px;
  align-items: center;
  padding: 18px 20px;
  overflow-wrap: anywhere;
  box-shadow: var(--st-shadow-1);
}
.sg-card-head,
.sg-card-title,
.sg-card-source,
.sg-card-details,
.sg-card-details > *,
.sg-rule-actions,
.is-danger {
  display: flex;
  align-items: center;
}
.sg-card-head {
  gap: 12px;
}
.sg-card-icon {
  flex: none;
  align-self: flex-start;
  display: grid;
  place-items: center;
  width: 42px;
  height: 42px;
  color: var(--st-brand-text);
  background: var(--st-brand-soft);
  border-radius: 11px;
}
.sg-card-icon.is-set {
  color: var(--st-violet);
  background: var(--st-violet-soft);
}
.sg-card-identity {
  min-width: 0;
}
.sg-card-title,
.sg-card-source {
  flex-wrap: wrap;
  gap: 4px 9px;
}
.sg-card-title button {
  min-width: 0;
  text-align: left;
  color: var(--st-ink);
  font-size: 16px;
  line-height: 1.45;
  font-weight: 650;
  overflow-wrap: anywhere;
}
.sg-card-title button:hover,
.sg-card-details button:hover {
  color: var(--st-brand-text);
}
.sg-card-source {
  margin-top: 3px;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.5;
}
.sg-card-source code {
  font-size: 11.5px;
}
.sg-card-source span {
  display: inline-flex;
  align-items: center;
  gap: 9px;
}
.sg-card-source span::before {
  content: "";
  width: 3px;
  height: 3px;
  border-radius: 50%;
  background: var(--st-ink-3);
  opacity: 0.65;
}
.sg-modified,
.sg-rule-actions .is-paused {
  color: var(--st-warn);
}
.sg-card-body,
.sg-card-link {
  grid-column: 1 / -1;
  min-width: 0;
}
.sg-card-body {
  display: grid;
  gap: 9px;
}
.sg-card-description {
  color: var(--st-ink-2);
  font-size: 13px;
  line-height: 1.65;
}
.sg-card-details {
  flex-wrap: wrap;
  gap: 6px 16px;
  color: var(--st-ink-3);
  font-size: 12px;
  line-height: 1.55;
}
.sg-card-details > * {
  min-width: 0;
  gap: 5px;
  text-align: left;
}
.sg-card-details svg {
  flex: none;
  width: 14px;
  height: 14px;
}
.sg-card-time {
  margin-left: auto;
  font-variant-numeric: tabular-nums;
}
.sg-rule-actions {
  grid-area: 1 / 2;
  gap: 8px;
}
.sg-rule-actions .sg-rule-more-btn {
  padding: 0;
  width: 34px;
}
.is-danger {
  gap: 8px;
  color: var(--st-danger);
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-rule-actions :deep(.el-button) {
    min-height: 36px;
    min-width: 36px;
  }
}
@media (max-width: 767px) {
  .sg-library-card {
    grid-template-columns: minmax(0, 1fr);
    gap: 11px;
    padding: 14px;
    border-radius: 12px;
  }
  .sg-card-icon {
    width: 36px;
    height: 36px;
    border-radius: 9px;
  }
  .sg-card-head {
    gap: 10px;
  }
  .sg-card-title button {
    font-size: 15px;
  }
  .sg-card-source {
    gap: 3px 8px;
  }
  .sg-card-source span::before {
    display: none;
  }
  .sg-card-details {
    gap: 7px 12px;
  }
  .sg-card-time {
    margin-left: 0;
  }
  .sg-rule-actions {
    grid-area: auto;
    display: grid;
    grid-template-columns: 1fr 1fr auto;
    padding-top: 11px;
    border-top: 1px solid var(--st-line);
  }
  .sg-rule-actions :deep(.el-button) {
    padding: 0 7px;
  }
}
</style>
