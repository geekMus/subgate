<script setup lang="ts">
import { t } from "@shared/i18n";
import {
  CircleAlert, Clock3, Eye, FileOutput, Files, Globe, Layers, Link2, List, MoreHorizontal,
  Network, Package, Pencil, RotateCcw, Route, ScanSearch, Send, Share2, Trash2, Waypoints,
} from "lucide-vue-next";
import { computed, useTemplateRef } from "vue";
import { formatFullTime, formatShortTime } from "../../format";
import { ruleStatusLabel } from "../../ruleCenterUi";
import { POPUP_OFFSET } from "../../popupOffset";
import UiButton from "../ui/UiButton.vue";
import RuleSetType from "./RuleSetType.vue";
import RuleFileLink from "./RuleFileLink.vue";
import {
  enabledCount, isRoutingRule, type LibraryAction, type LibraryItem,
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
const moreButton = useTemplateRef("moreButton");
const menuOptions = {
  modifiers: [
    { name: "offset", options: { offset: [0, POPUP_OFFSET] } },
    { name: "flip", options: { padding: POPUP_OFFSET, fallbackPlacements: ["top-end", "left"] } },
    { name: "preventOverflow", options: { padding: POPUP_OFFSET } },
  ],
};

function runMenuAction(command: LibraryAction) {
  // Give the dialog a focus target that survives the dropdown closing.
  if (command === "routing-map") moreButton.value?.$el.focus({ preventScroll: true });
  emit("action", command);
}

const rule = computed(() => isRoutingRule(props.item) ? props.item : null);
const ruleSet = computed(() => isRoutingRule(props.item) ? null : props.item);
const draft = computed(() => rule.value?.status === "draft");
const development = computed(() => props.item.presetChannel
  ? props.item.presetChannel === "test"
  : props.item.id.endsWith("--dev"));
const version = computed(() => development.value ? t("admin.testChannel") : t("remoteConfig.stableChannel"));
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
  <article class="st-card sg-library-card" :class="{ 'is-set': ruleSet }" :data-id="item.id">
    <header class="sg-card-head">
      <span class="st-head-icon sg-card-icon" :class="ruleSet ? 'st-head-icon--violet' : 'st-head-icon--blue'" aria-hidden="true">
        <Route v-if="rule" class="h-4 w-4" />
        <Layers v-else class="h-4 w-4" />
      </span>
      <div class="sg-card-identity">
        <div class="sg-card-title">
          <button
            type="button"
            :class="rule ? 'sg-rule-name-btn' : 'sg-rs-name'"
            @click="emit('action', 'edit')"
          >{{ item.name }}</button>
          <span v-if="rule" class="st-pill st-pill--dot" :class="draft ? 'st-pill--warn' : 'st-pill--ok'">
            {{ ruleStatusLabel(rule.status) }}
          </span>
          <RuleSetType v-if="ruleSet" :behavior="ruleSet.behavior" />
        </div>
        <div class="sg-card-source">
          <span v-if="item.isPreset" class="sg-source-tag" :class="{ 'is-dev': development }">
            <Package class="h-3 w-3" />{{ t("rules.presetVersion", { version }) }}
          </span>
          <span v-else-if="rule?.source.kind === 'remote'" class="sg-source-tag is-remote" :title="rule.source.url">
            <Link2 class="h-3 w-3" />{{ t("rules.remoteSource") }}
          </span>
          <span v-if="item.presetModified" class="sg-source-tag sg-modified">{{ t("rules.ruleSetPresetModified") }}</span>
          <code class="mono">{{ item.id }}</code>
        </div>
        <p v-if="item.description.trim()" class="sg-card-description">{{ item.description }}</p>
      </div>
    </header>

    <RuleFileLink
      v-if="item.publicEnabled && !paused"
      class="sg-card-link"
      :item="item"
      :public-base-url="publicBaseUrl"
      @copy-error="emit('copyError')"
    />

    <div class="sg-card-body">
      <div class="sg-card-details">
        <span><List />{{ entryLabel }}</span>
        <template v-if="rule">
          <span class="sg-stat-groups"><Network />{{ t("rules.policyGroupCount", { count: rule.stats.groupCount }) }}</span>
          <span v-if="rule.ruleSetIds.length" class="sg-stat-sets" :title="rule.ruleSetIds.join(' / ')">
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

    <div class="sg-rule-actions">
      <UiButton size="sm" variant="soft" @click="emit('action', 'edit')">
        <Pencil class="h-3.5 w-3.5" />{{ t("admin.edit") }}
      </UiButton>
      <UiButton v-if="draft" size="sm" variant="quiet" @click="emit('action', 'publish')">
        <Send class="h-3.5 w-3.5" />{{ t("rules.publish") }}
      </UiButton>
      <UiButton
        v-else
        size="sm"
        class="sg-share-button"
        :class="{ 'is-paused': paused, 'is-shared': item.publicEnabled && !paused }"
        @click="emit('action', 'share')"
      >
        <CircleAlert v-if="paused" class="h-3.5 w-3.5" />
        <Link2 v-else-if="item.publicEnabled" class="h-4 w-4" />
        <Share2 v-else class="h-3.5 w-3.5" />
        {{ shareLabel }}
      </UiButton>
      <el-dropdown
        popper-class="sg-rule-menu-popper"
        trigger="click"
        placement="bottom-end"
        :popper-options="menuOptions"
        max-height="calc(100dvh - 2 * var(--st-popup-offset) - 2px)"
        @command="runMenuAction"
      >
        <UiButton
          ref="moreButton"
          size="sm"
          icon-only
          class="sg-rule-more-btn"
          :title="t('admin.moreActions')"
          :aria-label="t('admin.moreActions')"
        >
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
              <el-dropdown-item command="routing-map" aria-haspopup="dialog" :title="t('ruleEditor.routingMap')">
                <Waypoints class="h-4 w-4" aria-hidden="true" />{{ t("ruleEditor.viewFlow") }}
              </el-dropdown-item>
              <el-dropdown-item v-if="!draft" command="public-config">
                <Globe class="h-4 w-4" />{{ t("rules.publicPageGroup") }}
              </el-dropdown-item>
              <el-dropdown-item command="export">
                <FileOutput class="h-4 w-4" aria-hidden="true" />{{ t("rules.exportRule") }}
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
  --section-tone: var(--st-brand-text);
  --card-inset: 16px;
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px 16px;
  padding: 13px var(--card-inset) 0;
  overflow: hidden;
  overflow-wrap: anywhere;
  box-shadow: var(--st-shadow-1);
  transition: box-shadow var(--st-t) var(--st-ease), border-color var(--st-t) var(--st-ease);
}
.sg-library-card.is-set { --section-tone: var(--st-violet); }
.sg-library-card:focus-within {
  border-color: var(--st-brand-line);
}
.sg-card-head,
.sg-card-identity,
.sg-card-title,
.sg-card-source,
.sg-source-tag,
.sg-card-details,
.sg-card-details > *,
.sg-rule-actions,
.is-danger {
  display: flex;
  align-items: center;
}
.sg-card-head { align-items: flex-start; gap: 10px; }
.sg-card-icon {
  flex: none;
  width: 32px;
  height: 32px;
  border-radius: 9px;
  transition: transform var(--st-t) var(--st-ease);
}
.sg-card-identity,
.sg-card-title,
.sg-card-source {
  min-width: 0;
  flex-wrap: wrap;
  gap: 4px 8px;
}
.sg-card-title button {
  text-align: left;
  color: var(--st-ink);
  font-size: 14px;
  line-height: 1.5;
  font-weight: 650;
  overflow-wrap: anywhere;
  transition: color var(--st-t-fast);
}
.sg-card-title button:hover,
.sg-card-details button:hover { color: var(--st-brand-text); }
.sg-card-source {
  color: var(--st-ink-3);
  font-size: 11.5px;
  line-height: 1.5;
}
.sg-source-tag {
  gap: 4px;
  padding: 2px 7px;
  border-radius: 5px;
  font-size: 11px;
  line-height: 16px;
  font-weight: 550;
  color: var(--st-brand-text);
  background: var(--st-brand-soft);
}
.sg-source-tag.is-dev, .sg-modified {
  color: var(--st-warn);
  background: var(--st-warn-soft);
}
.sg-source-tag.is-remote {
  color: var(--st-teal);
  background: var(--st-teal-soft);
}
.sg-card-description {
  flex: 1 1 100%;
  color: var(--st-ink-2);
  font-size: 12.5px;
  line-height: 1.55;
}
.sg-card-body,
.sg-card-link {
  grid-column: 1 / -1;
  min-width: 0;
}
.sg-card-body {
  margin-inline: calc(-1 * var(--card-inset));
  padding: 8px var(--card-inset);
  border-top: 1px solid color-mix(in srgb, var(--st-line) 75%, transparent);
  background: color-mix(in srgb, var(--st-bg-soft) 70%, var(--st-bg));
}
.sg-card-details {
  flex-wrap: wrap;
  gap: 6px 18px;
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.5;
}
.sg-card-details > * { gap: 5px; text-align: left; min-width: 0; }
.sg-card-details svg {
  flex: none;
  width: 14px;
  height: 14px;
  color: var(--section-tone);
}
.sg-card-details .sg-stat-groups svg { color: var(--st-teal); }
.sg-card-details .sg-stat-sets svg { color: var(--st-violet); }
.sg-card-details button {
  color: var(--st-teal);
  transition: color var(--st-t-fast);
}
.sg-card-details button svg { color: currentColor; }
.sg-card-time {
  margin-left: auto;
  font-variant-numeric: tabular-nums;
  font-size: 11.5px;
  color: var(--st-ink-3);
}
.sg-card-time svg { color: var(--st-ink-3); }
.sg-rule-actions {
  align-self: start;
  grid-area: 1 / 2;
  gap: 6px;
}
.sg-rule-actions .sg-rule-more-btn {
  padding: 0;
  width: 30px;
}
.sg-rule-actions .is-paused { color: var(--st-warn); }
.sg-rule-actions .is-shared {
  color: var(--st-teal);
  border-color: color-mix(in srgb, var(--st-teal) 33%, var(--st-line));
}
.sg-rule-actions .is-shared:hover { background: var(--st-teal-soft); }
.is-danger { gap: 8px; color: var(--st-danger); }
@media (hover: hover) {
  .sg-library-card:hover {
    border-color: color-mix(in srgb, var(--section-tone) 30%, var(--st-line));
    box-shadow: var(--st-shadow-2);
  }
  .sg-library-card:hover .sg-card-icon { transform: translateY(-1px); }
}
@media (max-width: 1023px), (pointer: coarse) {
  .sg-rule-actions :deep(.el-button) {
    min-height: 36px;
    min-width: 36px;
  }
  .sg-card-details button {
    min-height: 36px;
    margin-block: -3px;
  }
}
@media (min-width: 768px) {
  .sg-card-head:has(.sg-card-description) .sg-card-icon,
  .sg-card-head:has(.sg-card-description) ~ .sg-rule-actions { margin-top: 6px; }
  .sg-card-head:not(:has(.sg-card-description)) .sg-card-identity { padding-top: 5px; }
}
@media (max-width: 767px) {
  .sg-library-card {
    --card-inset: 12px;
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
    padding-block: 12px;
    border-radius: 12px;
  }
  .sg-card-head {
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr);
    gap: 3px 9px;
  }
  .sg-card-icon { width: 30px; height: 30px; grid-row: span 2; margin-top: 6px; }
  .sg-card-identity { display: contents; }
  .sg-card-title { gap: 4px 7px; }
  .sg-card-description { grid-column: 1 / -1; margin-top: 3px; }
  .sg-card-source code { order: -1; }
  .sg-card-body {
    border-block: 1px solid var(--st-line);
    padding-block: 6px;
  }
  .sg-card-details button { margin-block: -6px; }
  .sg-card-details { gap: 6px 12px; }
  .sg-card-time { margin-left: 0; }
  .sg-rule-actions {
    grid-area: auto;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto;
    gap: 8px;
  }
  .sg-rule-actions :deep(.el-button) { padding: 0 7px; }
}
</style>
