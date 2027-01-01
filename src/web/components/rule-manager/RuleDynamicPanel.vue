<script setup lang="ts">
import { literalMessage, t } from "@shared/i18n";
import type {
  RuleGroupSpec,
  RulePostprocessProfile,
} from "@shared/types";
import { ChevronDown, EyeOff, Gauge, MapPin, Network, Plus, Tags, Trash2, Zap } from "lucide-vue-next";
import { computed, ref } from "vue";
import { formatRegionPreview } from "./ruleStudio";
import RuleGroupMethod from "./RuleGroupMethod.vue";
import UiButton from "../ui/UiButton.vue";
import UiCollapse from "../ui/UiCollapse.vue";
import UiSegmented from "../ui/UiSegmented.vue";
import UiSelect from "../ui/UiSelect.vue";
import UiHelpTip from "../ui/UiHelpTip.vue";
import UiSwitch from "../ui/UiSwitch.vue";

type SelectorKey = "all" | "regions" | "append" | "keep" | "none";
const SELECTOR_KEYS: SelectorKey[] = ["all", "regions", "append", "keep", "none"];

const props = withDefaults(
  defineProps<{
    modelValue: RulePostprocessProfile;
    groups: RuleGroupSpec[];
    geoDisabled: boolean;
    disabled?: boolean;
  }>(),
  { disabled: false },
);

const emit = defineEmits<{
  validate: [];
}>();

const selectorsOpen = ref(false);
const templateOpen = ref(false);
const advancedRemovedOpen = ref(false);

const groupingOptions = computed(() => [
  { value: "static", label: t("ruleEditor.keepStaticGroups") },
  { value: "ip", label: t("ruleEditor.groupByIp") },
]);
const namingOptions = computed(() => [
  { value: "original", label: t("ruleEditor.keepOriginalName") },
  { value: "entryPrefix", label: t("ruleEditor.showEntryRegion") },
  { value: "numbered", label: t("ruleEditor.numberByRegion") },
]);
const namingMode = computed(() =>
  props.modelValue.autoRenameNodes ? props.modelValue.nodeRenameStyle : "original",
);

function setGrouping(value: string) {
  props.modelValue.regionGroupsEnabled = value === "ip";
  emit("validate");
}

function setNaming(value: string) {
  props.modelValue.autoRenameNodes = value !== "original";
  props.modelValue.nodeRenameStyle = value === "entryPrefix" ? "entryPrefix" : "numbered";
  emit("validate");
}

// Match the names the gateway writes to the subscription, even in the English editor.
const original = literalMessage("ruleEditor.originalNodeExample", "zh");
const unknownNode = literalMessage("ruleEditor.unknownNode", "zh");
const exampleContext = computed(() => {
  if (!props.modelValue.regionGroupsEnabled && namingMode.value === "original") {
    return t("ruleEditor.staticNodeExampleContext", { original });
  }
  return props.geoDisabled
    ? t("ruleEditor.noGeoExampleContext", { original })
    : t("ruleEditor.nodeExampleContext", { original });
});
const exampleName = computed(() => {
  if (props.geoDisabled) {
    if (namingMode.value !== "numbered") return original;
    return props.modelValue.nodeRenameKeepTraits
      ? literalMessage("ruleEditor.unknownNodeWithTraits", "zh")
      : unknownNode;
  }
  if (namingMode.value === "original") return original;
  if (namingMode.value === "entryPrefix") {
    return literalMessage("ruleEditor.entryPrefixExample", "zh") + " · " + original;
  }
  return props.modelValue.nodeRenameKeepTraits
    ? literalMessage("ruleEditor.autoRenameExample", "zh")
    : literalMessage("ruleEditor.autoRenamePlainExample", "zh");
});

const regionPreviewList = computed(() =>
  formatRegionPreview(
    props.modelValue.regionNamingFormat,
    props.modelValue.regionFallbackName,
    props.modelValue.regionFallbackEnabled,
  ),
);

const exampleGroup = computed(() => {
  if (!props.modelValue.regionGroupsEnabled) return t("ruleEditor.keepStaticGroups");
  if (!props.geoDisabled) return regionPreviewList.value[0];
  return props.modelValue.regionFallbackEnabled
    ? props.modelValue.regionFallbackName.trim() || literalMessage("ruleEditor.otherNodes", "zh")
    : t("ruleEditor.noRegionGroup");
});

const groupNames = computed(() => props.groups.map((g) => g.name.trim()).filter(Boolean));
const groupOptions = computed(() => groupNames.value.map((name) => ({ label: name, value: name })));

const configuredSelectorCount = computed(() => {
  const s = props.modelValue.regionSelectors;
  const bucketTotal = SELECTOR_KEYS.reduce((sum, key) => sum + (s[key]?.length ?? 0), 0);
  const preferredTotal = Object.keys(s.preferred ?? {}).length;
  return bucketTotal + preferredTotal;
});

// ---------------------------------------------------------------------------
// Removed groups visual checklist + wildcard patterns
// ---------------------------------------------------------------------------

function isGroupRemoved(name: string): boolean {
  return props.modelValue.removedGroups.includes(name);
}

function toggleRemovedGroup(name: string) {
  if (props.disabled) return;
  const list = props.modelValue.removedGroups;
  const idx = list.indexOf(name);
  if (idx >= 0) list.splice(idx, 1);
  else list.push(name);
  emit("validate");
}

const customRemovedPatterns = computed(() => {
  const known = new Set(groupNames.value);
  return props.modelValue.removedGroups.filter((item) => !known.has(item));
});

const patternDraft = ref("");
function addCustomRemovedPattern() {
  const val = patternDraft.value.trim();
  if (!val || props.disabled) return;
  if (!props.modelValue.removedGroups.includes(val)) {
    props.modelValue.removedGroups.push(val);
    emit("validate");
  }
  patternDraft.value = "";
}

function removeCustomPattern(val: string) {
  const idx = props.modelValue.removedGroups.indexOf(val);
  if (idx >= 0) {
    props.modelValue.removedGroups.splice(idx, 1);
    emit("validate");
  }
}

// ---------------------------------------------------------------------------
// Region selectors visual assignment
// ---------------------------------------------------------------------------

function selectorLabel(key: SelectorKey): string {
  switch (key) {
    case "all":
      return t("ruleEditor.keepMembersAddAllRegions");
    case "regions":
      return t("ruleEditor.regionsOnlyReplaceMembers");
    case "append":
      return t("ruleEditor.keepMembersAppendRegionsNoFallback");
    case "keep":
      return t("ruleEditor.keepOriginalMembersUnchanged");
    default:
      return t("ruleEditor.doNotAutoManageRegionRefs");
  }
}

function selectorHint(key: SelectorKey): string {
  switch (key) {
    case "all":
      return t("ruleEditor.bestMainSelectorsLikeProxyFallback");
    case "regions":
      return t("ruleEditor.replaceMembersHint");
    case "append":
      return t("ruleEditor.bestStreamingAiGroupsKeepsExisting");
    case "keep":
      return t("ruleEditor.leavesGroupMemberListCompletelyUntouched");
    default:
      return t("ruleEditor.doesNotInsertRegionGroupsEmpty");
  }
}

function toggleSelectorGroup(key: SelectorKey, name: string) {
  if (props.disabled) return;
  const list = props.modelValue.regionSelectors[key];
  const idx = list.indexOf(name);
  if (idx >= 0) {
    list.splice(idx, 1);
    emit("validate");
    return;
  }
  // Ensure a group lives in one selector policy bucket at a time for clarity
  for (const other of SELECTOR_KEYS) {
    if (other === key) continue;
    const otherList = props.modelValue.regionSelectors[other];
    const otherIdx = otherList.indexOf(name);
    if (otherIdx >= 0) otherList.splice(otherIdx, 1);
  }
  list.push(name);
  emit("validate");
}

function assignedSelectorFor(name: string): SelectorKey | null {
  for (const key of SELECTOR_KEYS) {
    if (props.modelValue.regionSelectors[key].includes(name)) return key;
  }
  return null;
}

const preferredEntries = computed(() =>
  Object.entries(props.modelValue.regionSelectors.preferred ?? {}).map(([selector, codes]) => ({
    selector,
    regions: (codes ?? []).join(", "),
  })),
);

const newPreferredSelector = ref("");
const newPreferredRegions = ref("");
function addPreferred() {
  const selector = newPreferredSelector.value.trim();
  const codes = newPreferredRegions.value
    .split(/[\s,，|;；]+/)
    .map((c) => c.trim().toUpperCase())
    .filter(Boolean);
  if (!selector || !codes.length || props.disabled) return;
  props.modelValue.regionSelectors.preferred = {
    ...(props.modelValue.regionSelectors.preferred ?? {}),
    [selector]: codes,
  };
  newPreferredSelector.value = "";
  newPreferredRegions.value = "";
  emit("validate");
}

function removePreferred(selector: string) {
  const next = { ...(props.modelValue.regionSelectors.preferred ?? {}) };
  delete next[selector];
  props.modelValue.regionSelectors.preferred = next;
  emit("validate");
}

// ---------------------------------------------------------------------------
// Speed test template
// ---------------------------------------------------------------------------

const timeoutValue = computed<string>({
  get: () => {
    const v = props.modelValue.regionGroupTemplate.timeout;
    return typeof v === "number" && v > 0 ? String(v) : "";
  },
  set: (raw) => {
    const num = Number(raw);
    props.modelValue.regionGroupTemplate.timeout =
      raw.trim() && Number.isFinite(num) && num > 0 ? Math.round(num) : null;
  },
});

const intervalValue = computed<string>({
  get: () => String(props.modelValue.regionGroupTemplate.interval ?? 300),
  set: (raw) => {
    const num = Number(raw);
    if (Number.isFinite(num) && num > 0) {
      props.modelValue.regionGroupTemplate.interval = Math.round(num);
    }
  },
});

const toleranceValue = computed<string>({
  get: () => String(props.modelValue.regionGroupTemplate.tolerance ?? 50),
  set: (raw) => {
    const num = Number(raw);
    if (Number.isFinite(num) && num >= 0) {
      props.modelValue.regionGroupTemplate.tolerance = Math.round(num);
    }
  },
});

</script>

<template>
  <div class="sg-dyn">
    <section class="sg-dyn-card">
      <h4 class="st-settings-block-title">
        <span class="st-head-icon st-head-icon--teal"><Zap class="h-3.5 w-3.5" /></span>
        {{ t("inspection.dynamicPolicy") }}
      </h4>
      <p class="st-settings-block-desc">{{ t("ruleEditor.dynamicPolicyScope") }}</p>
      <div class="sg-dyn-grid mt-3 gap-2">
        <div class="sg-dyn-switch-row">
          <div class="min-w-0">
            <div class="flex items-center gap-1">
              <p class="text-xs font-medium text-ink">{{ t("ruleEditor.preventDnsLeaks") }}</p>
              <UiHelpTip :title="t('ruleEditor.preventDnsLeaks')" :label="t('ruleEditor.dnsLeakPreventionDetails')" :width="312">
                <div class="sg-help-card">
                  <p class="sg-help-card-title">
                    <span class="sg-help-dot is-brand" aria-hidden="true" />
                    {{ t("ruleEditor.handledSubgate") }}
                  </p>
                  <p class="sg-help-card-desc">
                    {{ t("ruleEditor.appendsNoResolveIpCidrIp") }}
                  </p>
                </div>
                <div class="sg-help-card is-warn">
                  <p class="sg-help-card-title">
                    <span class="sg-help-dot is-warn" aria-hidden="true" />
                    {{ t("ruleEditor.clientSetup") }}
                  </p>
                  <p class="sg-help-card-desc">
                    {{ t("ruleEditor.whetherUseVirtualNicTunSystem") }}
                  </p>
                </div>
              </UiHelpTip>
            </div>
            <p class="text-[11px] text-ink-3">{{ t("ruleEditor.appendNoResolveEnforceFakeIp") }}</p>
          </div>
          <UiSwitch
            v-model="modelValue.preventDnsLeak"
            :disabled="disabled"
            :label="t('ruleEditor.preventDnsLeaks')"
            @update:model-value="emit('validate')"
          />
        </div>
        <div class="sg-dyn-switch-row">
          <div class="min-w-0">
            <div class="flex items-center gap-1">
              <p class="text-xs font-medium text-ink">{{ t("ruleEditor.removeDirectOnlyGroups") }}</p>
              <UiHelpTip
                :title="t('ruleEditor.removeDirectOnlyGroups')"
                :label="t('ruleEditor.directOnlyGroupPruningDetails')"
                :text="t('ruleEditor.proxyGroupsContainingOnlyDirectOmitted')"
              />
            </div>
            <p class="text-[11px] text-ink-3">{{ t("ruleEditor.hideShellGroupsOnlyContainDirect") }}</p>
          </div>
          <UiSwitch
            v-model="modelValue.dropDirectOnlyGroups"
            :disabled="disabled"
            :label="t('ruleEditor.removeDirectOnlyGroups')"
            @update:model-value="emit('validate')"
          />
        </div>
      </div>
    </section>

    <section class="sg-dyn-card sg-node-policy">
      <h4 class="st-settings-block-title">
        <span class="st-head-icon st-head-icon--blue"><MapPin class="h-3.5 w-3.5" /></span>
        {{ t("ruleEditor.nodePolicy") }}
        <UiHelpTip
          :title="t('ruleEditor.nodePolicy')"
          :label="t('ruleEditor.nodePolicy')"
          :text="t('ruleEditor.regionGroupsHelp', { unknownNode })"
        />
      </h4>
      <p class="st-settings-block-desc">{{ t("ruleEditor.serverGeoOnly") }}</p>
      <div class="sg-node-modes">
        <span class="st-label">{{ t("ruleEditor.groupingMethod") }}</span>
        <UiSegmented
          class="sg-group-mode"
          :model-value="modelValue.regionGroupsEnabled ? 'ip' : 'static'"
          :options="groupingOptions"
          :aria-label="t('ruleEditor.groupingMethod')"
          :disabled="disabled"
          block
          @update:model-value="setGrouping"
        />
        <span class="st-label">{{ t("ruleEditor.nodeDisplayName") }}</span>
        <UiSegmented
          class="sg-name-mode"
          :model-value="namingMode"
          :options="namingOptions"
          :aria-label="t('ruleEditor.nodeDisplayName')"
          :disabled="disabled"
          block
          @update:model-value="setNaming"
        />
      </div>
      <UiCollapse :open="namingMode === 'numbered'">
        <div class="sg-dyn-switch-row mt-2">
          <div class="min-w-0">
            <p class="text-xs font-medium text-ink">{{ t("ruleEditor.keepNodeTraits") }}</p>
            <p class="text-[11px] text-ink-3">{{ t("ruleEditor.keepNodeTraitsDesc") }}</p>
          </div>
          <UiSwitch
            v-model="modelValue.nodeRenameKeepTraits"
            :disabled="disabled || namingMode !== 'numbered'"
            :label="t('ruleEditor.keepNodeTraits')"
            @update:model-value="emit('validate')"
          />
        </div>
      </UiCollapse>
      <div class="sg-node-example" aria-live="polite" aria-atomic="true">
        <p>{{ exampleContext }}</p>
        <dl>
          <dt>{{ t("ruleEditor.exampleGroup") }}</dt>
          <dd>{{ exampleGroup }}</dd>
          <dt>{{ t("ruleEditor.exampleName") }}</dt>
          <dd>{{ exampleName }}</dd>
        </dl>
        <p v-if="!geoDisabled && modelValue.regionGroupsEnabled && namingMode === 'original'" class="sg-name-hint">
          {{ t("ruleEditor.originalNameHint") }}
        </p>
      </div>
      <UiCollapse :open="modelValue.regionGroupsEnabled">
        <div class="sg-dyn-grid mt-3 gap-2">
          <div class="sg-dyn-switch-row">
            <div class="min-w-0">
              <div class="flex items-center gap-1">
                <p class="text-xs font-medium text-ink">{{ t("ruleEditor.pruneEmptyRegionGroups") }}</p>
                <UiHelpTip
                  :title="t('ruleEditor.pruneEmptyRegionGroups')"
                  :label="t('ruleEditor.emptyRegionGroupPruningDetails')"
                  :text="t('ruleEditor.keepsOnlyRegionGroupsMatchActual')"
                />
              </div>
              <p class="text-[11px] text-ink-3">{{ t("ruleEditor.autoPruneEmptyRegionGroupsSubscription") }}</p>
            </div>
            <UiSwitch
              v-model="modelValue.regionPruneUnused"
              :disabled="disabled || !modelValue.regionGroupsEnabled"
              :label="t('ruleEditor.pruneEmptyRegionGroups')"
              @update:model-value="emit('validate')"
            />
          </div>
          <div class="sg-dyn-switch-row">
            <div class="min-w-0">
              <div class="flex items-center gap-1">
                <p class="text-xs font-medium text-ink">{{ t("ruleEditor.generateFallbackGroup") }}</p>
                <UiHelpTip
                  :title="t('ruleEditor.generateFallbackGroup')"
                  :label="t('ruleEditor.fallbackGroupDetails')"
                  :text="t('ruleEditor.fallbackHint')"
                />
              </div>
              <p class="text-[11px] text-ink-3">{{ t("ruleEditor.collectUnmatchedNodesIntoFallbackGroup") }}</p>
            </div>
            <UiSwitch
              v-model="modelValue.regionFallbackEnabled"
              :disabled="disabled || !modelValue.regionGroupsEnabled"
              :label="t('ruleEditor.generateFallbackGroup')"
              @update:model-value="emit('validate')"
            />
          </div>
        </div>
      </UiCollapse>
    </section>

    <!-- Hide / remove specific proxy groups -->
    <section class="sg-dyn-card">
      <div class="flex items-start justify-between gap-2">
        <div>
          <h4 class="st-settings-block-title">
            <span class="st-head-icon st-head-icon--rose"><EyeOff class="h-3.5 w-3.5" /></span>
            {{ t("ruleEditor.hideProxyGroups") }}
          </h4>
          <p class="st-settings-block-desc">
            {{ t("ruleEditor.clickGroupChipsBelowToggleHiding") }}
          </p>
        </div>
        <span v-if="modelValue.removedGroups.length" class="st-pill st-pill--compact shrink-0">
          {{ t("ruleEditor.countHidden", { count: modelValue.removedGroups.length }) }}
        </span>
      </div>

      <div v-if="groupNames.length" class="mt-2.5 flex flex-wrap gap-1.5">
        <button
          v-for="name in groupNames"
          :key="name"
          type="button"
          class="sg-toggle-chip"
          :class="{ 'is-danger': isGroupRemoved(name) }"
          :aria-pressed="isGroupRemoved(name)"
          :disabled="disabled"
          @click="toggleRemovedGroup(name)"
        >
          {{ name }}
        </button>
      </div>
      <p v-else class="st-hint mt-2">{{ t("ruleEditor.noStaticGroupsDefinedExpandWildcard") }}</p>

      <div class="mt-2.5 pt-2.5 border-t border-line">
        <button
          type="button"
          class="sg-collapse-head"
          :aria-expanded="advancedRemovedOpen"
          @click="advancedRemovedOpen = !advancedRemovedOpen"
        >
          <span class="text-xs font-medium text-ink-2">{{ t("ruleEditor.hideCustomNameWildcard") }}</span>
          <ChevronDown class="sg-toggle-caret h-3.5 w-3.5 shrink-0 text-ink-3" />
        </button>
        <UiCollapse :open="advancedRemovedOpen">
          <div class="space-y-2 pt-2">
            <div v-if="!disabled" class="flex gap-2">
              <el-input
                v-model="patternDraft"
                size="small"
                class="mono flex-1"
                :aria-label="t('ruleEditor.customRemovalPattern')"
                :placeholder="t('ruleEditor.filterPlaceholder')"
                @keyup.enter="addCustomRemovedPattern"
              />
              <UiButton type="button" variant="quiet" size="sm" @click="addCustomRemovedPattern">
                <Plus class="h-3.5 w-3.5" />
                {{ t("admin.add") }}
              </UiButton>
            </div>
            <div v-if="customRemovedPatterns.length" class="flex flex-wrap gap-1.5">
              <span v-for="pat in customRemovedPatterns" :key="pat" class="sg-tag-chip mono">
                {{ pat }}
                <button
                  v-if="!disabled"
                  type="button"
                  class="ml-1 text-ink-3 hover:text-danger"
                  :aria-label="t('admin.remove')"
                  @click="removeCustomPattern(pat)"
                >
                  ×
                </button>
              </span>
            </div>
          </div>
        </UiCollapse>
      </div>
    </section>

    <UiCollapse :open="modelValue.regionGroupsEnabled" class="sg-region-options">
      <!-- Region naming & preview -->
      <section class="sg-dyn-card">
        <h4 class="st-settings-block-title">
          <span class="st-head-icon st-head-icon--blue"><Tags class="h-3.5 w-3.5" /></span>
          {{ t("ruleEditor.regionGroupNamingPreview") }}
        </h4>

        <div class="sg-dyn-grid gap-3 mt-3">
          <div>
            <label class="st-label">{{ t("ruleEditor.regionGroupNamingFormat") }}</label>
            <el-input
              v-model="modelValue.regionNamingFormat"
              :disabled="disabled"
              class="mono"
              :aria-label="t('ruleEditor.regionGroupNamingFormat')"
              :placeholder="literalMessage('ruleEditor.defaultGroupFormat', 'zh')"
              @blur="emit('validate')"
            />
            <p class="st-hint mt-1">{{ literalMessage("ruleEditor.regionTemplateHint") }}</p>
          </div>
          <div>
            <label class="st-label">{{ t("ruleEditor.fallbackGroupName") }}</label>
            <el-input
              v-model="modelValue.regionFallbackName"
              :disabled="disabled || !modelValue.regionFallbackEnabled"
              :aria-label="t('ruleEditor.fallbackGroupName')"
              @blur="emit('validate')"
            />
            <p class="st-hint mt-1">{{ t("ruleEditor.nodesUnrecognizedRegionsPlacedIntoGroup") }}</p>
          </div>
        </div>

        <div class="mt-2.5 flex flex-wrap items-center gap-1.5">
          <span class="text-[11px] text-ink-3 mr-1">{{ t("ruleEditor.livePreview") }}</span>
          <span v-for="chip in regionPreviewList" :key="chip" class="sg-preview-chip">
            {{ chip }}
          </span>
        </div>
      </section>

      <!-- Advanced: selector region assignment (collapsed by default) -->
      <section class="sg-dyn-card">
        <button
          type="button"
          class="sg-collapse-head"
          :aria-expanded="selectorsOpen"
          @click="selectorsOpen = !selectorsOpen"
        >
          <div class="min-w-0">
            <div class="flex flex-wrap items-center gap-2">
              <h4 class="st-settings-block-title">
                <span class="st-head-icon st-head-icon--violet"><Network class="h-3.5 w-3.5" /></span>
                {{ t("ruleEditor.advancedRegionGroupAssignment") }}
              </h4>
              <span v-if="configuredSelectorCount" class="st-pill st-pill--compact">
                {{ t("ruleEditor.countCustomized", { count: configuredSelectorCount }) }}
              </span>
            </div>
            <p class="st-settings-block-desc">
              {{ t("ruleEditor.controlWhichProxyGroupsReceiveDynamic") }}
            </p>
          </div>
          <ChevronDown class="sg-toggle-caret h-4 w-4 shrink-0 text-ink-3" />
        </button>

        <UiCollapse :open="selectorsOpen">
          <div class="mt-3 space-y-3">
            <div v-for="key in SELECTOR_KEYS" :key="key" class="sg-selector-bucket">
              <div class="flex items-center justify-between gap-2">
                <span class="text-xs font-semibold text-ink">{{ selectorLabel(key) }}</span>
                <span class="text-[11px] text-ink-3">{{ modelValue.regionSelectors[key].length }}</span>
              </div>
              <p class="text-[11px] text-ink-3 mt-0.5">{{ selectorHint(key) }}</p>
              <div v-if="groupNames.length" class="mt-2 flex flex-wrap gap-1.5">
                <button
                  v-for="name in groupNames"
                  :key="key + '-' + name"
                  type="button"
                  class="sg-toggle-chip sg-toggle-chip--sm"
                  :class="{
                    'is-active': modelValue.regionSelectors[key].includes(name),
                    'is-muted': assignedSelectorFor(name) !== null && assignedSelectorFor(name) !== key,
                  }"
                  :disabled="disabled"
                  @click="toggleSelectorGroup(key, name)"
                >
                  {{ name }}
                </button>
              </div>
            </div>

            <div class="pt-3 border-t border-line space-y-2">
              <div>
                <span class="text-xs font-semibold text-ink">{{ t("ruleEditor.preferredRegionOrderPerGroup") }}</span>
                <p class="text-[11px] text-ink-3 mt-0.5">
                  {{ t("ruleEditor.optionalEGPrioritizeUsJp") }}
                </p>
              </div>
              <div v-if="!disabled" class="flex flex-wrap gap-2">
                <UiSelect
                  v-model="newPreferredSelector"
                  :options="groupOptions"
                  :placeholder="t('ruleEditor.selectProxyGroup')"
                  class="w-40"
                  :aria-label="t('ruleEditor.selectorName')"
                />
                <el-input
                  v-model="newPreferredRegions"
                  size="small"
                  class="mono flex-1 min-w-[140px]"
                  :aria-label="t('ruleEditor.regionCodes')"
                  placeholder="HK, SG, JP, US"
                  @keyup.enter="addPreferred"
                />
                <UiButton type="button" variant="quiet" size="sm" @click="addPreferred">
                  <Plus class="h-3.5 w-3.5" />
                  {{ t("admin.add") }}
                </UiButton>
              </div>
              <div v-if="preferredEntries.length" class="space-y-1.5">
                <div v-for="row in preferredEntries" :key="row.selector" class="sg-pref-row">
                  <span class="text-xs font-medium text-ink truncate">{{ row.selector }}</span>
                  <span class="mono text-xs text-ink-3 flex-1 truncate">{{ row.regions }}</span>
                  <button
                    v-if="!disabled"
                    type="button"
                    class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-ink-3 hover:text-danger"
                    :aria-label="t('admin.remove')"
                    @click="removePreferred(row.selector)"
                  >
                    <Trash2 class="h-3.5 w-3.5" />
                    <span>{{ t("admin.remove") }}</span>
                  </button>
                </div>
              </div>
            </div>
          </div>
        </UiCollapse>
      </section>

      <!-- Selection method for generated region groups -->
      <section class="sg-dyn-card">
        <button type="button" class="sg-collapse-head" :aria-expanded="templateOpen" @click="templateOpen = !templateOpen">
          <div>
            <h4 class="st-settings-block-title">
              <span class="st-head-icon st-head-icon--amber"><Gauge class="h-3.5 w-3.5" /></span>
              {{ t("ruleEditor.advancedRegionGroupSpeedTestTemplate") }}
            </h4>
            <p class="st-settings-block-desc">{{ t("ruleEditor.configureTestTypeUrlIntervalDynamic") }}</p>
          </div>
          <ChevronDown class="sg-toggle-caret h-4 w-4 shrink-0 text-ink-3" />
        </button>
        <UiCollapse :open="templateOpen">
          <div class="sg-dyn-grid gap-3 pt-3">
            <RuleGroupMethod
              v-model="modelValue.regionGroupTemplate.type"
              :disabled="disabled"
              @update:model-value="emit('validate')"
            />
            <div v-if="modelValue.regionGroupTemplate.type !== 'select'">
              <div class="st-label st-label--help">
                {{ t("ruleEditor.testUrl") }}
                <UiHelpTip :title="t('ruleEditor.testUrl')" :text="t('ruleEditor.healthCheckHelp')" />
              </div>
              <el-input
                v-model="modelValue.regionGroupTemplate.url"
                :disabled="disabled"
                class="mono"
                :aria-label="t('ruleEditor.testUrl')"
                placeholder="http://www.gstatic.com/generate_204"
                @blur="emit('validate')"
              />
            </div>
            <div v-if="modelValue.regionGroupTemplate.type !== 'select'">
              <label class="st-label">{{ t("ruleEditor.testIntervalSeconds") }}</label>
              <el-input v-model="intervalValue" :disabled="disabled" class="mono" :aria-label="t('ruleEditor.testIntervalSeconds')" @blur="emit('validate')" />
            </div>
            <div v-if="modelValue.regionGroupTemplate.type === 'url-test'">
              <div class="st-label st-label--help">
                {{ t("ruleEditor.toleranceMs") }}
                <UiHelpTip :title="t('ruleEditor.toleranceMs')" :text="t('ruleEditor.toleranceHelp')" />
              </div>
              <el-input v-model="toleranceValue" :disabled="disabled" class="mono" :aria-label="t('ruleEditor.toleranceMs')" @blur="emit('validate')" />
            </div>
            <div v-if="modelValue.regionGroupTemplate.type !== 'select'">
              <label class="st-label">{{ t("ruleEditor.testTimeoutSeconds") }}</label>
              <el-input v-model="timeoutValue" :disabled="disabled" class="mono" :aria-label="t('ruleEditor.testTimeoutSeconds')" placeholder="5" @blur="emit('validate')" />
            </div>
          </div>
        </UiCollapse>
      </section>
    </UiCollapse>

  </div>
</template>

<style scoped>
.sg-dyn {
  container-type: inline-size;
  overflow-wrap: anywhere;
  padding: 2px;
}

.sg-dyn-card .st-settings-block-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  line-height: 1.4;
}
.sg-dyn-card .st-head-icon {
  width: 24px;
  height: 24px;
  border-radius: var(--st-r-sm);
}
.sg-dyn-card .st-settings-block-desc {
  margin-top: 4px;
  font-size: 12px;
}
.sg-dyn-card + .sg-dyn-card,
.sg-region-options .sg-dyn-card:first-child {
  border-top: 1px solid var(--st-line);
  margin-top: 16px;
  padding-top: 16px;
}

.sg-dyn-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
}

.sg-node-modes,
.sg-node-example dl {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  align-items: center;
  gap: 8px 12px;
}
.sg-node-modes { margin-top: 12px; }
.sg-node-modes .st-label { margin: 0; }
.sg-node-modes :deep(.el-segmented__item-label) { justify-content: center; }
.sg-node-modes :deep(.el-segmented__item-selected) {
  box-shadow: var(--st-shadow-1), inset 0 0 0 1px var(--st-brand-line);
}
.sg-node-modes :deep(.el-segmented__item.is-selected) {
  color: var(--st-brand-text);
  font-weight: 650;
}
.sg-node-modes :deep(.el-segmented__item) {
  min-height: 32px;
  padding-inline: 6px;
}
.sg-node-example {
  margin-top: 10px;
  padding: 10px 12px;
  background: var(--st-bg-soft);
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-md);
  color: var(--st-ink-2);
  font-size: 12px;
  line-height: 1.5;
}
.sg-node-example dl { margin: 8px 0 0; row-gap: 4px; }
.sg-node-example dt { color: var(--st-ink-3); }
.sg-node-example dd { margin: 0; font-weight: 550; color: var(--st-ink); }
.sg-name-hint { margin-top: 8px; color: var(--st-brand-text); }

@container (max-width: 430px) {
  .sg-node-modes { grid-template-columns: minmax(0, 1fr); gap: 6px; }
  .sg-node-modes :deep(.el-segmented__item) { padding-inline: 3px; }
  .sg-node-modes :deep(.el-segmented__item-label) {
    font-size: 12px;
    white-space: normal;
    text-align: center;
    line-height: 1.3;
  }
}

@container (min-width: 510px) {
  .sg-dyn-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

.sg-preview-chip {
  display: inline-flex;
  align-items: center;
  padding: 2px 9px;
  border-radius: 999px;
  border: 1px solid var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-ink);
  font-size: 11px;
}

.sg-dyn-switch-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 10px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  transition: background-color var(--st-t), border-color var(--st-t);
}
.sg-dyn-switch-row:has(.is-checked:not(.is-disabled)) {
  border-color: color-mix(in srgb, var(--st-brand) 14%, var(--st-line));
  background: color-mix(in srgb, var(--st-brand) 4%, var(--st-bg));
}
.sg-toggle-caret { transition: transform var(--st-t-slow) var(--st-ease); }
.sg-collapse-head[aria-expanded="true"] .sg-toggle-caret { transform: rotate(180deg); }

.sg-toggle-chip {
  max-width: 100%;
  white-space: normal;
  display: inline-flex;
  align-items: center;
  min-height: 30px;
  padding: 0 11px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  color: var(--st-ink-2);
  font-size: 12px;
  cursor: pointer;
  transition: color var(--st-t), border-color var(--st-t), background-color var(--st-t);
}

.sg-toggle-chip--sm {
  min-height: 26px;
  padding: 0 9px;
  font-size: 11px;
}

.sg-toggle-chip:hover:not(:disabled) {
  border-color: var(--st-brand-line);
}

.sg-toggle-chip.is-active {
  border-color: var(--st-brand-line);
  background: var(--st-brand-soft);
  color: var(--st-brand-text);
  font-weight: 600;
}

.sg-toggle-chip.is-danger {
  border-color: var(--st-danger);
  background: var(--st-danger-soft);
  color: var(--st-danger);
  text-decoration: line-through;
}

.sg-toggle-chip.is-muted {
  opacity: 0.45;
}

.sg-toggle-chip:disabled {
  cursor: not-allowed;
}

.sg-tag-chip {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: var(--st-r-sm);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
  font-size: 12px;
}

.sg-selector-bucket {
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-pref-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 10px;
  border-radius: var(--st-r-md);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-collapse-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  width: 100%;
  padding: 0;
  border: 0;
  background: transparent;
  text-align: left;
  cursor: pointer;
}

.sg-help-card {
  padding: 8px 10px;
  border-radius: 9px;
  border: 1px solid var(--st-line);
  background: color-mix(in srgb, var(--st-brand) 4%, var(--st-bg-soft));
}
.sg-help-card.is-warn {
  border-color: color-mix(in srgb, var(--st-warn) 28%, var(--st-line));
  background: color-mix(in srgb, var(--st-warn) 7%, var(--st-bg-soft));
}
.sg-help-card-title {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0 0 3px;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--st-ink);
}
.sg-help-card-desc {
  margin: 0;
  font-size: 11.5px;
  line-height: 1.55;
  color: var(--st-ink-2);
}
.sg-help-dot {
  width: 6px;
  height: 6px;
  border-radius: 9999px;
  flex-shrink: 0;
}
.sg-help-dot.is-brand {
  background: var(--st-brand);
}
.sg-help-dot.is-warn {
  background: var(--st-warn);
}

@media (max-width: 1023px), (pointer: coarse) {
  .sg-node-modes :deep(.el-segmented__item),
  .sg-toggle-chip,
  .sg-collapse-head {
    min-height: 36px;
  }
}
</style>
