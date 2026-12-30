<script setup lang="ts">
import { literalMessage, t } from "@shared/i18n";
import type {
  RegionAliasRule,
  RuleGroupSpec,
  RulePostprocessProfile,
} from "@shared/types";
import { ChevronDown, ChevronUp, Info, Plus, Sparkles, Trash2 } from "lucide-vue-next";
import { computed, ref } from "vue";
import { formatRegionPreview } from "./ruleStudio";
import UiButton from "../ui/UiButton.vue";
import UiCollapse from "../ui/UiCollapse.vue";
import UiSelect from "../ui/UiSelect.vue";
import UiHelpTip from "../ui/UiHelpTip.vue";
import UiSwitch from "../ui/UiSwitch.vue";

type SelectorKey = "all" | "regions" | "append" | "keep" | "none";
const SELECTOR_KEYS: SelectorKey[] = ["all", "regions", "append", "keep", "none"];

const props = withDefaults(
  defineProps<{
    modelValue: RulePostprocessProfile;
    groups: RuleGroupSpec[];
    disabled?: boolean;
  }>(),
  { disabled: false },
);

const emit = defineEmits<{
  validate: [];
}>();

interface FocusableInput {
  focus?: () => void;
}
const aliasTokenRefs = new Map<number, FocusableInput>();
function setAliasTokenRef(index: number, el: unknown) {
  if (el && typeof el === "object" && "focus" in el) {
    aliasTokenRefs.set(index, el as FocusableInput);
  } else {
    aliasTokenRefs.delete(index);
  }
}

const selectorsOpen = ref(false);
const templateOpen = ref(false);
const aliasesOpen = ref(false);
const advancedRemovedOpen = ref(false);

const TEMPLATE_TYPE_OPTIONS = computed(() => [
  { value: "url-test", label: t("ruleEditor.autoSpeedTestUrlTest") },
  { value: "fallback", label: t("ruleEditor.failoverFallback") },
  { value: "load-balance", label: t("ruleEditor.loadBalancingLoadBalance") },
  { value: "select", label: t("ruleEditor.manualSelectSelect") },
]);

const regionPreviewList = computed(() =>
  formatRegionPreview(
    props.modelValue.regionNamingFormat,
    props.modelValue.regionFallbackName,
    props.modelValue.regionFallbackEnabled,
  ),
);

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
// Speed test template & aliases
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

function addAlias() {
  props.modelValue.regionAliases.push({ token: "", iso2: "" } as RegionAliasRule);
}

function removeAlias(index: number) {
  props.modelValue.regionAliases.splice(index, 1);
  emit("validate");
}
</script>

<template>
  <div class="space-y-3">
    <!-- Top orientation & live status bar -->
    <div class="sg-dyn-guide">
      <div class="flex items-start gap-2">
        <Info class="mt-0.5 h-3.5 w-3.5 shrink-0 text-brand-text" />
        <div class="min-w-0 flex-1 space-y-1.5">
          <p class="text-xs leading-relaxed text-ink-2">
            {{ t("ruleEditor.leaveDefaultsIfUnsureCloseDialog") }}
          </p>
          <div class="flex flex-wrap items-center gap-1.5">
            <span class="sg-status-pill" :class="{ 'is-on': modelValue.preventDnsLeak }">
              {{ modelValue.preventDnsLeak ? t("ruleEditor.dnsLeakGuard") : t("ruleEditor.dnsLeakGuardOff") }}
            </span>
            <span class="sg-status-pill" :class="{ 'is-on': modelValue.removedGroups.length > 0 }">
              {{ t("ruleEditor.hiddenGroupsCount", { count: modelValue.removedGroups.length }) }}
            </span>
            <span class="sg-status-pill" :class="{ 'is-on': configuredSelectorCount > 0 }">
              {{ t("ruleEditor.advancedSelectorsCount", { count: configuredSelectorCount }) }}
            </span>
          </div>
        </div>
      </div>
    </div>

    <!-- 1. Common switches -->
    <section class="sg-dyn-card">
      <div class="flex items-start gap-2.5">
        <span class="st-head-icon st-head-icon--violet shrink-0">
          <Sparkles class="h-3.5 w-3.5" />
        </span>
        <div>
          <h4 class="st-settings-block-title">{{ t("ruleEditor.commonSwitches") }}</h4>
          <p class="st-settings-block-desc">
            {{ t("ruleEditor.mostSetupsOnlyNeedTheseSwitches") }}
          </p>
        </div>
      </div>

      <div class="mt-3 grid grid-cols-1 gap-2.5 sm:grid-cols-2">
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
            :disabled="disabled"
            :label="t('ruleEditor.pruneEmptyRegions')"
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
            :disabled="disabled"
            :label="t('ruleEditor.enableFallbackGroup')"
            @update:model-value="emit('validate')"
          />
        </div>
      </div>
    </section>

    <!-- 2. Hide / remove specific proxy groups -->
    <section class="sg-dyn-card">
      <div class="flex items-start justify-between gap-2">
        <div>
          <h4 class="st-settings-block-title">{{ t("ruleEditor.hideProxyGroups") }}</h4>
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
          <ChevronUp v-if="advancedRemovedOpen" class="h-3.5 w-3.5 shrink-0 text-ink-3" />
          <ChevronDown v-else class="h-3.5 w-3.5 shrink-0 text-ink-3" />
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

    <!-- 3. Region naming & preview -->
    <section class="sg-dyn-card">
      <div>
        <h4 class="st-settings-block-title">{{ t("ruleEditor.regionGroupNamingPreview") }}</h4>
        <p class="st-settings-block-desc">
          {{ t("ruleEditor.regionNamesHint") }}
        </p>
      </div>

      <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 mt-3">
        <div>
          <label class="st-label">{{ t("ruleEditor.regionGroupNamingFormat") }}</label>
          <el-input
            v-model="modelValue.regionNamingFormat"
            :disabled="disabled"
            class="mono"
            :aria-label="t('ruleEditor.regionGroupNamingFormat')"
            placeholder="{flag} {name}"
            @blur="emit('validate')"
          />
          <p class="st-hint mt-1">{{ literalMessage("ruleEditor.regionTemplateHint") }}</p>
        </div>
        <div>
          <label class="st-label">{{ t("ruleEditor.fallbackGroupName") }}</label>
          <el-input
            v-model="modelValue.regionFallbackName"
            :disabled="disabled"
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

    <!-- 4. Advanced: selector region assignment (collapsed by default) -->
    <section class="sg-dyn-card">
      <button
        type="button"
        class="sg-collapse-head"
        :aria-expanded="selectorsOpen"
        @click="selectorsOpen = !selectorsOpen"
      >
        <div class="min-w-0">
          <div class="flex flex-wrap items-center gap-2">
            <h4 class="st-settings-block-title">{{ t("ruleEditor.advancedRegionGroupAssignment") }}</h4>
            <span v-if="configuredSelectorCount" class="st-pill st-pill--compact">
              {{ t("ruleEditor.countCustomized", { count: configuredSelectorCount }) }}
            </span>
          </div>
          <p class="st-settings-block-desc">
            {{ t("ruleEditor.controlWhichProxyGroupsReceiveDynamic") }}
          </p>
        </div>
        <ChevronUp v-if="selectorsOpen" class="h-4 w-4 shrink-0 text-ink-3" />
        <ChevronDown v-else class="h-4 w-4 shrink-0 text-ink-3" />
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

    <!-- 5. Advanced: speed test template (collapsed by default) -->
    <section class="sg-dyn-card">
      <button type="button" class="sg-collapse-head" :aria-expanded="templateOpen" @click="templateOpen = !templateOpen">
        <div>
          <h4 class="st-settings-block-title">{{ t("ruleEditor.advancedRegionGroupSpeedTestTemplate") }}</h4>
          <p class="st-settings-block-desc">{{ t("ruleEditor.configureTestTypeUrlIntervalDynamic") }}</p>
        </div>
        <ChevronUp v-if="templateOpen" class="h-4 w-4 shrink-0 text-ink-3" />
        <ChevronDown v-else class="h-4 w-4 shrink-0 text-ink-3" />
      </button>
      <UiCollapse :open="templateOpen">
        <div class="grid grid-cols-1 gap-3 pt-3 sm:grid-cols-2">
          <div>
            <label class="st-label">{{ t("ruleEditor.testType") }}</label>
            <UiSelect
              v-model="modelValue.regionGroupTemplate.type"
              :options="TEMPLATE_TYPE_OPTIONS"
              :disabled="disabled"
              :aria-label="t('ruleEditor.testType')"
              @update:model-value="emit('validate')"
            />
          </div>
          <div v-if="modelValue.regionGroupTemplate.type !== 'select'">
            <label class="st-label">{{ t("ruleEditor.testUrl") }}</label>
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
            <label class="st-label">{{ t("ruleEditor.toleranceMs") }}</label>
            <el-input v-model="toleranceValue" :disabled="disabled" class="mono" :aria-label="t('ruleEditor.toleranceMs')" @blur="emit('validate')" />
          </div>
          <div v-if="modelValue.regionGroupTemplate.type !== 'select'">
            <label class="st-label">{{ t("ruleEditor.testTimeoutSeconds") }}</label>
            <el-input v-model="timeoutValue" :disabled="disabled" class="mono" :aria-label="t('ruleEditor.testTimeoutSeconds')" placeholder="5" @blur="emit('validate')" />
          </div>
        </div>
      </UiCollapse>
    </section>

    <!-- 6. Advanced: custom region aliases (collapsed by default) -->
    <section class="sg-dyn-card">
      <button type="button" class="sg-collapse-head" :aria-expanded="aliasesOpen" @click="aliasesOpen = !aliasesOpen">
        <div class="min-w-0">
          <div class="flex flex-wrap items-center gap-2">
            <h4 class="st-settings-block-title">{{ t("ruleEditor.advancedCustomRegionAliases") }}</h4>
            <span v-if="modelValue.regionAliases.length" class="st-pill st-pill--compact">
              {{ modelValue.regionAliases.length }}
            </span>
          </div>
          <p class="st-settings-block-desc">{{ t("ruleEditor.addCustomNodeNameKeywordIso2") }}</p>
        </div>
        <ChevronUp v-if="aliasesOpen" class="h-4 w-4 shrink-0 text-ink-3" />
        <ChevronDown v-else class="h-4 w-4 shrink-0 text-ink-3" />
      </button>
      <UiCollapse :open="aliasesOpen">
        <div class="space-y-2 pt-3">
          <div v-for="(alias, idx) in modelValue.regionAliases" :key="idx" class="flex items-center gap-2">
            <el-input
              :ref="(el: unknown) => setAliasTokenRef(idx, el)"
              v-model="alias.token"
              :disabled="disabled"
              size="small"
              class="flex-1"
              :aria-label="t('admin.keywords')"
              :placeholder="t('ruleEditor.regionPlaceholder')"
              @blur="emit('validate')"
            />
            <el-input
              :model-value="alias.iso2"
              :disabled="disabled"
              size="small"
              class="w-24 mono"
              maxlength="2"
              :aria-label="t('ruleEditor.iso2Code')"
              placeholder="SG"
              @update:model-value="(val: string) => (alias.iso2 = val.toUpperCase())"
              @blur="emit('validate')"
            />
            <UiButton
              v-if="!disabled"
              type="button"
              variant="quiet"
              size="sm"
              :aria-label="t('admin.delete')"
              @click="removeAlias(idx)"
            >
              <Trash2 class="h-3.5 w-3.5" />
              <span>{{ t("admin.delete") }}</span>
            </UiButton>
          </div>
          <UiButton v-if="!disabled" type="button" variant="quiet" size="sm" @click="addAlias">
            <Plus class="h-3.5 w-3.5" />
            {{ t("ruleEditor.addKeyword") }}
          </UiButton>
        </div>
      </UiCollapse>
    </section>
  </div>
</template>

<style scoped>
.sg-dyn-guide {
  border: 1px solid var(--st-brand-line);
  border-radius: var(--st-r-xl);
  background: color-mix(in srgb, var(--st-brand-soft) 55%, var(--st-bg));
  padding: 11px 13px;
}

.sg-status-pill {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 999px;
  border: 1px solid var(--st-line);
  background: var(--st-bg);
  color: var(--st-ink-3);
  font-size: 11px;
  line-height: 1.4;
}

.sg-status-pill.is-on {
  border-color: var(--st-brand-line);
  color: var(--st-brand-text);
  font-weight: 500;
}

.sg-dyn-card {
  border: 1px solid var(--st-line);
  border-radius: var(--st-r-xl);
  background: var(--st-bg);
  padding: 14px;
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
  padding: 10px 12px;
  border-radius: var(--st-r-lg);
  border: 1px solid var(--st-line);
  background: var(--st-bg-soft);
}

.sg-toggle-chip {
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
  transition: all var(--st-t-fast) var(--st-ease);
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
</style>
