<script setup lang="ts">
import { isEnglish, t } from "@shared/i18n";
import type { RegionSplit, RuleInspection } from "@shared/types";
import {
  Apple,
  BookOpenCheck,
  ChevronDown,
  ChevronUp,
  Clapperboard,
  ClipboardCheck,
  Cloud,
  Download,
  FileText,
  Flag,
  Gamepad2,
  Globe,
  ListPlus,
  MapPin,
  MessageCircle,
  Monitor,
  Music,
  Network,
  Route,
  Search,
  ShieldBan,
  Sparkles,
  Split,
} from "lucide-vue-next";
import { computed, ref, watch } from "vue";
import type { Component } from "vue";
import {
  capabilityLabel,
  dynamicFeatureLabel,
  evidenceText,
  formatLabel,
  groupKindLabel,
  groupMemberLabel,
  roleLabel,
  ruleStatusLabel,
  ruleTargetLabel,
} from "../../ruleCenterUi";
import RuleGroupHelp from "../rule-manager/RuleGroupHelp.vue";
import RuleGroupType from "../rule-manager/RuleGroupType.vue";
import UiCollapse from "../ui/UiCollapse.vue";
import { tokenizeRuleLine } from "../ui/logCodeHighlight";
import "./rule-inspect.css";

const props = defineProps<{
  report: RuleInspection;
}>();

const summary = computed(() => {
  const report = props.report.summary;
  return {
    ...report,
    inlineCount: report.inlineCount + report.extraCount,
    dynamicFeatures: report.dynamicFeatures.filter((feature) => feature !== "extraRules"),
  };
});
const routing = computed(() => props.report.routing);
const isInternal = computed(() => props.report.targetKind === "internal");

const formatLine = computed(() => {
  const format = formatLabel(summary.value.format);
  if (isInternal.value) {
    return t("inspection.formatFormatStatusStatus", {
      format,
      status: ruleStatusLabel(props.report.status),
    });
  }
  return t("inspection.formatFormat", { format });
});

const capabilitiesSummaryText = computed(() => {
  const list = props.report.capabilities ?? [];
  if (!list.length) return t("inspection.noCommonFunctionalFeaturesDetected");
  const items = list.map((item) => `${capabilityLabel(item.id)} × ${item.count}`).join(isEnglish.value ? ", " : "、");
  return t("inspection.detectedCountFeatureCategoriesItems", { count: list.length, items });
});

const trafficSummary = computed(() => {
  const traffic = routing.value?.traffic;
  if (!traffic) return "";
  return t(
    "inspection.totalEnabledRuleEntriesTotalProxy",
    {
      total: traffic.total,
      proxy: traffic.proxy,
      direct: traffic.direct,
      reject: traffic.reject,
      unknown: traffic.unknown,
    },
  );
});

function targetDetail(target: string, role: string) {
  return ruleTargetLabel(target) === target ? roleLabel(role) : target;
}

const finalRuleSummary = computed(() => {
  const value = routing.value;
  if (!value || !value.finalTarget) return "";
  return t("inspection.defaultFallbackRulePointsTargetRole", {
    target: ruleTargetLabel(value.finalTarget),
    role: targetDetail(value.finalTarget, value.finalRole),
  });
});

const chinaModeLabel = computed(() => {
  switch (routing.value?.chinaMode) {
    case "china_direct_proxy_split":
      return t("inspection.domesticDirectOverseasProxy");
    case "china_direct_default":
      return t("inspection.domesticDirectDefaultDirect");
    case "china_proxy":
      return t("inspection.domesticViaProxy");
    case "global_proxy":
      return t("inspection.globalProxy");
    case "global_direct":
      return t("inspection.globalDirect");
    default:
      return t("inspection.undetermined");
  }
});

const chinaModeTone = computed(() => {
  switch (routing.value?.chinaMode) {
    case "china_direct_proxy_split":
    case "global_proxy":
      return "ri-badge--brand";
    case "china_direct_default":
    case "global_direct":
      return "ri-badge--ok";
    case "china_proxy":
      return "ri-badge--warn";
    default:
      return "ri-badge--muted";
  }
});

const chinaSummary = computed(() => {
  const value = routing.value;
  if (!value) return "";
  switch (value.chinaMode) {
    case "china_direct_proxy_split":
      return t("inspection.mainlandChinaTrafficGoesDirectOther", {
        target: value.finalTarget || t("inspection.notSet"),
      });
    case "china_direct_default":
      return t("inspection.mainlandDirectFallback");
    case "china_proxy":
      return t("inspection.chinaRelatedRulesDetectedButTheir");
    case "global_proxy":
      return t("inspection.noMainlandChinaSplitRulesDetected", {
        target: value.finalTarget || t("inspection.notSet"),
      });
    case "global_direct":
      return t("inspection.defaultDirect");
    default:
      return t("inspection.unknownDefaultPolicy");
  }
});

const regionSummary = computed(() => {
  const splits = routing.value?.regionSplits ?? [];
  if (!splits.length) {
    return t("inspection.noRegionBasedPolicyGroupsRules");
  }
  const names = splits.map((split) => [split.flag, isEnglish.value ? split.nameEn : split.nameZh].join(" "))
    .join(isEnglish.value ? ", " : "、");
  return t("inspection.detectedCountRegionRelatedPoliciesRegions", { count: splits.length, regions: names });
});

function regionKindLabel(kind: string): string {
  switch (kind) {
    case "routed":
      return t("inspection.activelyRouted");
    case "selectable":
      return t("inspection.selectorSelectable");
    default:
      return t("inspection.groupDefinedOnly");
  }
}

function regionKindTone(kind: string): string {
  switch (kind) {
    case "routed":
      return "ri-badge--ok";
    case "selectable":
      return "ri-badge--brand";
    default:
      return "ri-badge--muted";
  }
}

function regionKindDescription(split: RegionSplit): string {
  switch (split.kind) {
    case "routed":
      return t("inspection.ruleEntriesRegionRulesActuallyTarget");
    case "selectable":
      return t("inspection.manualRegionHint");
    default:
      return t("inspection.onlyRegionGroupDefinitionsWereFound");
  }
}

const targetSummary = computed(() => {
  const targets = routing.value?.targets ?? [];
  if (!targets.length) return t("inspection.noTargetGroupsSummarize");
  const direct = targets.filter((item) => item.role === "direct").length;
  const proxy = targets.filter((item) => item.role === "proxy").length;
  const reject = targets.filter((item) => item.role === "reject").length;
  return t("inspection.rulesReferenceTotalTargetGroupsDirect", {
    total: targets.length,
    direct,
    proxy,
    reject,
  });
});

const analysisNote = computed(() => {
  const value = summary.value;
  if (!value) return "";
  return t(
    "inspection.analysisBasisEnabledEnabledRuleEntries",
    {
      enabled: value.enabledEntries,
      inline: value.inlineCount,
      rulesets: value.rulesetCount,
      groups: value.groupCount,
    },
  );
});

const dynamicFeatureNote = computed(() => {
  if (!isInternal.value) return t("inspection.staticRuleAnalysisBasedActualRule");
  return summary.value.dynamicFeatures.length
    ? t("inspection.subgateManagedRuleDuringConversionSubgate")
    : t("inspection.subgateManagedRuleNoExtraGateway");
});

const entriesSummary = computed(() => {
  const value = summary.value;
  if (!value) return "";
  return t("inspection.totalRuleEntriesTotalEnabledEnabled", {
    total: value.totalEntries,
    enabled: value.enabledEntries,
    rulesets: value.rulesetCount,
    inline: value.inlineCount,
  });
});

const groupsSummary = computed(() => {
  const groups = props.report.groups ?? [];
  if (!groups.length) return t("inspection.noPolicyGroupsDetected");
  const proxy = groups.filter((group) => group.role === "proxy").length;
  const direct = groups.filter((group) => group.role === "direct").length;
  const reject = groups.filter((group) => group.role === "reject").length;
  return t("inspection.totalPolicyGroupsProxyProxyDirect", {
    total: groups.length,
    proxy,
    direct,
    reject,
  });
});

const CAPABILITY_META: Record<string, { icon: Component; tone: string }> = {
  adblock: { icon: ShieldBan, tone: "rose" },
  streaming: { icon: Clapperboard, tone: "violet" },
  ai: { icon: Sparkles, tone: "sky" },
  telegram: { icon: MessageCircle, tone: "brand" },
  microsoft: { icon: Monitor, tone: "sky" },
  apple: { icon: Apple, tone: "amber" },
  google: { icon: Globe, tone: "brand" },
  gaming: { icon: Gamepad2, tone: "violet" },
  music: { icon: Music, tone: "rose" },
  download: { icon: Download, tone: "teal" },
  lan: { icon: Network, tone: "green" },
  cloudflare: { icon: Cloud, tone: "amber" },
  china: { icon: MapPin, tone: "rose" },
  globalProxy: { icon: Route, tone: "brand" },
  extraRules: { icon: ListPlus, tone: "teal" },
};

function capabilityMeta(id: string): { icon: Component; tone: string } {
  return CAPABILITY_META[id] ?? { icon: Sparkles, tone: "brand" };
}

const entriesOpen = ref(false);
const groupsOpen = ref(false);
const entryQuery = ref("");
const entryLimit = ref(150);

watch(
  () => props.report,
  () => {
    entriesOpen.value = false;
    groupsOpen.value = false;
    entryQuery.value = "";
    entryLimit.value = 150;
  },
);

const filteredEntries = computed(() => {
  const entries = props.report.entries ?? [];
  const query = entryQuery.value.trim().toLowerCase();
  if (!query) return entries;
  return entries.filter((entry) =>
    [
      entry.target,
      ruleTargetLabel(entry.target),
      roleLabel(entry.role),
      entryKindDesc(entry.kind),
      entry.value,
      entry.ruleType,
      entry.sourceLabel,
      entry.kind,
      entry.role,
      ...(entry.tags ?? []),
    ]
      .join(" ")
      .toLowerCase()
      .includes(query),
  );
});

const visibleEntries = computed(() => filteredEntries.value.slice(0, entryLimit.value));

function entryKindDesc(kind: string): string {
  switch (kind) {
    case "ruleset":
      return t("inspection.rulesets");
    case "inline":
    case "extra":
      return t("common.inlineRules");
    case "rule":
      return t("common.rule");
    default:
      return kind;
  }
}

function entryKindBadgeClass(kind: string): string {
  if (kind === "ruleset") return "ri-badge--brand";
  if (kind === "inline" || kind === "extra") return "ri-badge--teal";
  return "ri-badge--muted";
}

function entryTags(tags?: string[]): string[] {
  return (tags ?? []).map((tag) => capabilityLabel(tag));
}
</script>

<template>
  <article class="ri-report" aria-live="polite">
    <header class="ri-report-hero">
      <div class="ri-report-hero-inner">
        <div class="ri-report-hero-top">
          <span class="ri-report-icon" aria-hidden="true">
            <ClipboardCheck />
          </span>
          <div class="ri-report-copy">
            <span class="ri-report-eyebrow">{{ t("inspection.ruleInspectionReport") }}</span>
            <h2 class="ri-report-title">{{ report.name || t("inspection.unnamedRule") }}</h2>
            <p class="ri-report-meta">{{ formatLine }}</p>
          </div>
          <div class="ri-report-badges">
            <span class="ri-badge" :class="isInternal ? 'ri-badge--brand' : 'ri-badge--teal'">
              {{ isInternal ? t("inspection.managedRule") : t("inspection.staticRule") }}
            </span>
            <span class="ri-badge">{{ t("inspection.countEnabledRuleEntries", { count: summary.enabledEntries }) }}</span>
            <span class="ri-badge">{{ t("inspection.countPolicyGroups", { count: summary.groupCount }) }}</span>
          </div>
        </div>

        <div class="ri-hero-conclusions">
          <div class="ri-conclusion">
            <span class="ri-conclusion-label">{{ t("inspection.routingMode") }}</span>
            <strong class="ri-conclusion-value">{{ chinaModeLabel }}</strong>
          </div>
          <div class="ri-conclusion">
            <span class="ri-conclusion-label">{{ t("inspection.defaultFallback") }}</span>
            <strong class="ri-conclusion-value">
              {{ ruleTargetLabel(report.routing.finalTarget) || t("inspection.notSet") }}
              <template v-if="report.routing.finalTarget">
                · {{ targetDetail(report.routing.finalTarget, report.routing.finalRole) }}
              </template>
            </strong>
          </div>
        </div>
      </div>
    </header>

    <section class="ri-panel" aria-labelledby="ri-report-summary-title">
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--brand" aria-hidden="true">
            <ClipboardCheck />
          </span>
          <div>
            <h3 id="ri-report-summary-title" class="ri-panel-title">{{ t("inspection.inspectionOverview") }}</h3>
            <p class="ri-panel-desc">{{ analysisNote }}</p>
          </div>
        </div>
      </header>

      <div class="ri-metrics">
        <div class="ri-metric ri-tone--brand">
          <span class="ri-metric-icon" aria-hidden="true"><FileText /></span>
          <div class="ri-metric-copy">
            <span class="ri-metric-label">{{ t("inspection.enabledEntries") }}</span>
            <strong class="ri-metric-value">
              {{ summary.enabledEntries }} / {{ summary.totalEntries }}
            </strong>
          </div>
        </div>
        <div class="ri-metric ri-tone--teal">
          <span class="ri-metric-icon" aria-hidden="true"><BookOpenCheck /></span>
          <div class="ri-metric-copy">
            <span class="ri-metric-label">{{ t("inspection.rulesetReferences") }}</span>
            <strong class="ri-metric-value">{{ summary.rulesetCount }}</strong>
          </div>
        </div>
        <div class="ri-metric ri-tone--amber">
          <span class="ri-metric-icon" aria-hidden="true"><Flag /></span>
          <div class="ri-metric-copy">
            <span class="ri-metric-label">{{ t("inspection.defaultFallback") }}</span>
            <strong class="ri-metric-value" :title="report.routing.finalTarget || t('inspection.notSet')">
              {{ ruleTargetLabel(report.routing.finalTarget) || t("inspection.notSet") }}
            </strong>
            <span class="ri-metric-sub">{{ targetDetail(report.routing.finalTarget, report.routing.finalRole) }}</span>
          </div>
        </div>
        <div class="ri-metric ri-tone--green">
          <span class="ri-metric-icon" aria-hidden="true"><ListPlus /></span>
          <div class="ri-metric-copy">
            <span class="ri-metric-label">{{ t("common.inlineRules") }}</span>
            <strong class="ri-metric-value">{{ summary.inlineCount }}</strong>
          </div>
        </div>
      </div>

      <div class="ri-insight">
        <div v-if="summary.dynamicFeatures.length" class="ri-insight-row">
          <span class="ri-insight-label">{{ t("inspection.runtimeDynamicCapabilities") }}</span>
          <span
            v-for="feature in summary.dynamicFeatures"
            :key="feature"
            class="ri-badge ri-badge--violet"
          >
            {{ dynamicFeatureLabel(feature) }}
          </span>
        </div>
        <p class="ri-insight-note">{{ dynamicFeatureNote }}</p>
        <p class="ri-final-line" :class="{ 'ri-final-line--warn': !report.routing.finalTarget }">
          {{ report.routing.finalTarget ? finalRuleSummary : t("inspection.noMatchFinalFallbackRuleDetected") }}
        </p>
      </div>
    </section>

    <section class="ri-panel" aria-labelledby="ri-report-capabilities-title">
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--brand" aria-hidden="true"><Sparkles /></span>
          <div>
            <h3 id="ri-report-capabilities-title" class="ri-panel-title">{{ t("inspection.featureProfile") }}</h3>
            <p class="ri-panel-desc">{{ capabilitiesSummaryText }}</p>
          </div>
        </div>
      </header>

      <p v-if="!report.capabilities.length" class="ri-empty-note">
        {{ t("inspection.noFeaturesHint") }}
      </p>
      <div v-else class="ri-cap-grid">
        <article
          v-for="cap in report.capabilities"
          :key="cap.id"
          class="ri-cap-card"
          :class="'ri-tone--' + capabilityMeta(cap.id).tone"
        >
          <div class="ri-cap-head">
            <span class="ri-cap-icon" aria-hidden="true">
              <component :is="capabilityMeta(cap.id).icon" />
            </span>
            <h4 class="ri-cap-name">{{ capabilityLabel(cap.id) }}</h4>
            <span class="ri-cap-count">{{ t("inspection.countEvidenceItems", { count: cap.count }) }}</span>
          </div>
          <div class="ri-chip-row">
            <span v-for="(ev, idx) in cap.evidence" :key="idx" class="ri-chip ri-chip--mono">
              {{ evidenceText(ev) }}
            </span>
            <span v-if="cap.count > cap.evidence.length" class="ri-chip">
              +{{ cap.count - cap.evidence.length }}
            </span>
          </div>
        </article>
      </div>
    </section>

    <section class="ri-panel" aria-labelledby="ri-report-routing-title">
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--teal" aria-hidden="true"><Split /></span>
          <div>
            <h3 id="ri-report-routing-title" class="ri-panel-title">{{ t("inspection.routingStrategyAnalysis") }}</h3>
            <p class="ri-panel-desc">{{ trafficSummary }}</p>
          </div>
        </div>
      </header>

      <div class="ri-analysis-grid">
        <div class="ri-analysis-card ri-tone--sky">
          <div class="ri-analysis-head">
            <h4 class="ri-analysis-title">{{ t("inspection.mainlandChinaRouting") }}</h4>
            <span class="ri-badge" :class="chinaModeTone">{{ chinaModeLabel }}</span>
          </div>
          <p class="ri-analysis-lead">{{ chinaSummary }}</p>
          <div
            v-if="report.routing.chinaDirect.length || report.routing.chinaProxy.length"
            class="ri-evidence-groups"
          >
            <div v-if="report.routing.chinaDirect.length" class="ri-evidence-group">
              <span class="ri-evidence-label">{{ t("inspection.directEvidence") }}</span>
              <span
                v-for="(ev, idx) in report.routing.chinaDirect"
                :key="'direct-' + idx"
                class="ri-chip ri-chip--mono"
              >
                {{ evidenceText(ev) }}
              </span>
            </div>
            <div v-if="report.routing.chinaProxy.length" class="ri-evidence-group">
              <span class="ri-evidence-label">{{ t("inspection.proxyEvidence") }}</span>
              <span
                v-for="(ev, idx) in report.routing.chinaProxy"
                :key="'proxy-' + idx"
                class="ri-chip ri-chip--mono"
              >
                {{ evidenceText(ev) }}
              </span>
            </div>
          </div>
        </div>

        <div class="ri-analysis-card ri-tone--violet">
          <div class="ri-analysis-head">
            <h4 class="ri-analysis-title">{{ t("inspection.targetGroupsTrafficDistribution") }}</h4>
            <span v-if="report.routing.targets.length" class="ri-badge">
              {{ t("inspection.countTargets", { count: report.routing.targets.length }) }}
            </span>
          </div>
          <p class="ri-analysis-lead">{{ targetSummary }}</p>
          <div v-if="report.routing.targets.length" class="ri-chip-row">
            <span
              v-for="target in report.routing.targets"
              :key="target.target"
              class="ri-chip"
            >
              {{ ruleTargetLabel(target.target) }} · {{ targetDetail(target.target, target.role) }} · {{ t("common.itemCount", { count: target.count }) }}
              <template v-if="target.groupKind"> · {{ groupKindLabel(target.groupKind) }}</template>
            </span>
          </div>
        </div>

        <div class="ri-analysis-card ri-analysis-card--wide ri-tone--teal">
          <div class="ri-analysis-head">
            <h4 class="ri-analysis-title">{{ t("inspection.regionalRouting") }}</h4>
            <span class="ri-badge">
              {{
                report.routing.regionSplits.length
                  ? t("inspection.countRegions", { count: report.routing.regionSplits.length })
                  : t("inspection.notDetected")
              }}
            </span>
          </div>
          <p class="ri-analysis-lead">{{ regionSummary }}</p>
          <div v-if="report.routing.regionSplits.length" class="ri-region-grid">
            <div
              v-for="split in report.routing.regionSplits"
              :key="split.iso2"
              class="ri-region-card"
            >
              <div class="ri-region-head">
                <strong class="ri-region-name">
                  {{ split.flag }} {{ isEnglish ? split.nameEn : split.nameZh }}
                  <span class="ri-region-en">{{ split.iso2 }}</span>
                </strong>
                <span class="ri-badge" :class="regionKindTone(split.kind)">
                  {{ regionKindLabel(split.kind) }}
                </span>
              </div>
              <p class="ri-region-desc">{{ regionKindDescription(split) }}</p>
              <div v-if="split.targets.length" class="ri-region-meta">
                <span class="ri-meta-label">{{ t("common.target") }}</span>
                <span v-for="target in split.targets" :key="target" class="ri-chip">{{ ruleTargetLabel(target) }}</span>
              </div>
              <div v-if="split.selectors.length" class="ri-region-meta">
                <span class="ri-meta-label">{{ t("inspection.selectors") }}</span>
                <span v-for="selector in split.selectors" :key="selector" class="ri-chip">
                  {{ selector }}
                </span>
              </div>
              <div v-if="split.evidence.length" class="ri-chip-row">
                <span v-for="(ev, idx) in split.evidence" :key="idx" class="ri-chip ri-chip--mono">
                  {{ evidenceText(ev) }}
                </span>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>

    <section class="ri-panel ri-panel--entries" aria-labelledby="ri-report-entries-title">
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--amber" aria-hidden="true"><FileText /></span>
          <div>
            <h3 id="ri-report-entries-title" class="ri-panel-title">{{ t("inspection.ruleDetails") }}</h3>
            <p class="ri-panel-desc">{{ entriesSummary }}</p>
          </div>
        </div>
        <div class="ri-panel-actions">
          <button
            type="button"
            class="ri-btn ri-btn--soft ri-btn--sm"
            :aria-expanded="entriesOpen"
            @click="entriesOpen = !entriesOpen"
          >
            <component :is="entriesOpen ? ChevronUp : ChevronDown" />
            {{ entriesOpen ? t("inspection.collapseRuleDetails") : t("inspection.expandRuleDetails") }}
          </button>
        </div>
      </header>

      <UiCollapse :open="entriesOpen">
        <div class="ri-entry-toolbar">
          <div class="ri-search-box">
            <Search aria-hidden="true" />
            <input
              v-model="entryQuery"
              type="text"
              inputmode="search"
              class="ri-search-input"
              :aria-label="t('inspection.searchRuleDetails')"
              :placeholder="t('inspection.filterTargetGroupRuleContentType')"
              autocomplete="off"
              spellcheck="false"
            />
          </div>
          <span class="ri-entry-count">
            {{ t("inspection.showingShownTotal", { shown: visibleEntries.length, total: filteredEntries.length }) }}
          </span>
          <span v-if="report.summary.entriesTruncated" class="ri-entry-count">
            {{ t("inspection.ruleContentLargeOnlyFirstMax", { max: 400 }) }}
          </span>
        </div>

        <p v-if="!visibleEntries.length" class="ri-empty-note">{{ t("inspection.noMatchingRuleDetails") }}</p>
        <div v-else class="ri-entry-code">
          <div
            v-for="(entry, idx) in visibleEntries"
            :key="entry.id"
            class="ri-entry-row"
            :data-role="entry.role"
            :class="{ 'is-disabled': !entry.enabled }"
          >
            <span class="ri-entry-gutter" aria-hidden="true">{{ idx + 1 }}</span>
            <div class="ri-entry-content">
              <div class="ri-entry-head">
                <span class="ri-badge" :class="entryKindBadgeClass(entry.kind)">
                  {{ entryKindDesc(entry.kind) }}
                </span>
                <span class="ri-chip">{{ ruleTargetLabel(entry.target) || t("inspection.none") }}</span>
                <span class="ri-chip">{{ targetDetail(entry.target, entry.role) }}</span>
                <span v-if="!entry.enabled" class="ri-badge ri-badge--muted">
                  {{ t("common.disabled") }}
                </span>
                <span v-for="tag in entryTags(entry.tags)" :key="tag" class="ri-chip">{{ tag }}</span>
              </div>
              <p class="ri-entry-value">
                <template v-for="(tok, ti) in tokenizeRuleLine(entry.value)" :key="ti">
                  <span v-if="tok.kind !== 'plain'" :class="'st-tok-' + tok.kind">{{ tok.text }}</span>
                  <template v-else>{{ tok.text }}</template>
                </template>
              </p>
            </div>
          </div>
        </div>
        <div v-if="visibleEntries.length < filteredEntries.length" class="ri-more-wrap">
          <button type="button" class="ri-btn ri-btn--soft" @click="entryLimit += 150">
            {{ t("inspection.showMore") }}
          </button>
        </div>
      </UiCollapse>
      <p v-if="!entriesOpen" class="ri-empty-note">
        {{ t("inspection.expandViewEachRuleTargetGroup") }}
      </p>
    </section>

    <section
      v-if="report.groups.length"
      class="ri-panel ri-panel--groups"
      aria-labelledby="ri-report-groups-title"
    >
      <header class="ri-panel-head">
        <div class="ri-panel-title-wrap">
          <span class="ri-section-icon ri-tone--green" aria-hidden="true"><Network /></span>
          <div>
            <div class="ri-group-heading">
              <h3 id="ri-report-groups-title" class="ri-panel-title">{{ t("common.policyGroups") }}</h3>
              <RuleGroupHelp :include-relay="report.groups.some(group => group.kind === 'relay')" />
            </div>
            <p class="ri-panel-desc">{{ groupsSummary }}</p>
          </div>
        </div>
        <div class="ri-panel-actions">
          <button
            type="button"
            class="ri-btn ri-btn--soft ri-btn--sm"
            :aria-expanded="groupsOpen"
            @click="groupsOpen = !groupsOpen"
          >
            <component :is="groupsOpen ? ChevronUp : ChevronDown" />
            {{ groupsOpen ? t("inspection.collapsePolicyGroups") : t("inspection.viewPolicyGroups") }}
          </button>
        </div>
      </header>

      <UiCollapse :open="groupsOpen">
        <div class="ri-group-grid">
          <div v-for="group in report.groups" :key="group.name" class="ri-group-card">
            <div class="ri-group-head">
              <strong class="ri-group-name">{{ group.name }}</strong>
              <RuleGroupType :kind="group.kind" />
              <span class="ri-badge">{{ roleLabel(group.role) }}</span>
            </div>
            <div v-if="group.members.length" class="ri-group-members">
              <span
                v-for="(member, idx) in group.members.slice(0, 6)"
                :key="idx"
                class="ri-chip"
                :title="member"
              >
                {{ groupMemberLabel(member) }}
              </span>
              <span v-if="group.members.length > 6" class="ri-chip">
                +{{ group.members.length - 6 }}
              </span>
            </div>
          </div>
        </div>
      </UiCollapse>
      <p v-if="!groupsOpen" class="ri-empty-note">
        {{ t("inspection.expandViewPolicyGroupMembersType") }}
      </p>
    </section>
  </article>
</template>
