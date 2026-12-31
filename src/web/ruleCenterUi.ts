import { t } from "@shared/i18n";
import type { EvidenceItem, RuleIssue } from "@shared/types";

export function ruleIssueText(issue: RuleIssue): string {
  const p = issue.params ?? {};
  switch (issue.code) {
    case "name.required":
      return t("inspection.enterRuleName");
    case "name.tooLong":
      return t("inspection.ruleNameCannotExceedMaxCharacters", p);
    case "name.invalidChars":
      return t("inspection.ruleNameCannotContainControlCharacters");
    case "spec.invalid":
      return t("inspection.invalidRuleStructureReason", p);
    case "spec.tooManyEntries":
      return t("inspection.ruleEntriesCannotExceedMax", p);
    case "spec.tooManyGroups":
      return t("inspection.rulePolicyGroupsCannotExceedMax", p);
    case "spec.noEntries":
      return t("inspection.noRuleEntriesConfiguredYet");
    case "spec.noEnabledEntries":
      return t("inspection.noEnabledRuleEntries");
    case "spec.noFinal":
      return t("inspection.noFinalMatchFallbackRuleDetected");
    case "group.emptyName":
      return t("inspection.policyGroupIndexMissingName", p);
    case "group.duplicate":
      return t("inspection.policyGroupIndexDuplicatesExistingGroup", p);
    case "group.invalidKind":
      return t("inspection.policyGroupNameHasInvalidType", p);
    case "group.invalidDefinition":
      return t("inspection.policyGroupNameHasInvalidRaw", p);
    case "group.unknownMember":
      return t("inspection.unknownGroupMember", p);
    case "group.invalidRegex":
      return t("inspection.invalidGroupMember", p);
    case "entry.missingTarget":
      return t("inspection.ruleIndexMissingTargetGroup", p);
    case "entry.unknownTarget":
      return p.rule
        ? t("inspection.extraRuleIndexReferencesUndefinedTarget", p)
        : t("inspection.ruleIndexReferencesUndefinedTargetGroup", p);
    case "entry.missingValue":
      return t("inspection.ruleIndexTargetTargetMissingMatch", p);
    case "entry.afterFinal":
      return t("inspection.ruleIndexAppearsAfterFinalMatch", p);
    case "entry.duplicate":
      return t("inspection.ruleIndexDuplicatesEarlierRuleValue", p);
    case "entry.invalidUrl":
      return t("inspection.rulesetUrlInvalidRuleIndexValue", p);
    case "entry.unknownRuleSet":
      return t("inspection.unknownRuleSet", p);
    case "entry.multipleFinal":
      return t("inspection.redundantFinal", p);
    case "rule.tooLong":
      return t("inspection.inlineRuleIndexExceedsMaxCharacters", p);
    case "rule.unknownType":
      return t("inspection.ruleIndexUsesUnknownRuleType", p);
    case "rule.missingPayload":
      return t("inspection.ruleIndexMissingMatchValueType", p);
    case "rule.invalidDomain":
      return t("inspection.ruleIndexTypeContainsInvalidDomain", p);
    case "rule.invalidKeyword":
      return t("inspection.ruleIndexTypeContainsInvalidKeyword", p);
    case "rule.invalidCidr":
      return t("inspection.ruleIndexContainsInvalidCidrRange", p);
    case "rule.invalidIp":
      return t("inspection.ruleIndexContainsInvalidIpAddress", p);
    case "rule.invalidGeo":
      return t("inspection.ruleIndexTypeContainsInvalidRegion", p);
    case "rule.invalidPort":
      return t("inspection.ruleIndexContainsInvalidPortFormat", p);
    case "rule.invalidRegex":
      return t("inspection.ruleIndexContainsPossiblyInvalidRegular", p);
    case "rule.invalidPayload":
      return t("inspection.ruleIndexHasInvalidContentType", p);
    case "rule.invalidFinal":
      return t("inspection.finalMatchRuleIndexCannotContain", p);
    case "options.invalidClashRuleBase":
      return t("inspection.invalidClashRuleBaseUrlValue", p);
    case "extra.tooMany":
      return t("inspection.extraRulesCannotExceedMax", p);
    case "extra.tooLong":
      return t("inspection.extraRuleIndexTooLong", p);
    case "extra.invalidFormat":
      return t("inspection.extraRuleIndexHasInvalidFormat", p);
    case "extra.invalidFinal":
      return t("inspection.extraRulesCannotUseFinalMatch", p);
    case "extra.missingTarget":
      return t("inspection.extraRuleIndexMissingTargetGroup", p);
    case "profile.invalid":
      return t("inspection.invalidDynamicPolicyConfigurationReason", p);
    default:
      return issue.code;
  }
}

export function ruleFieldLabel(field?: string): string {
  switch (field) {
    case "name":
      return t("inspection.ruleName");
    case "entries":
      return t("inspection.ruleEntries");
    case "extraRules":
      return t("inspection.extraRules");
    case "groups":
      return t("common.policyGroups");
    case "options":
      return t("inspection.ruleOptions");
    case "profile":
      return t("inspection.dynamicPolicy");
    default:
      return "";
  }
}

export function ruleStatusLabel(status: string): string {
  switch (status) {
    case "draft":
      return t("inspection.drafts");
    case "published":
      return t("inspection.published");
    default:
      return status;
  }
}

export function roleLabel(role: string): string {
  switch (role) {
    case "direct":
      return t("common.direct");
    case "proxy":
      return t("inspection.proxy");
    case "reject":
      return t("common.blocked");
    case "none":
      return t("inspection.notSet");
    default:
      return t("common.unknown");
  }
}

export function groupMemberLabel(member: string): string {
  const trimmed = member.trim();
  return trimmed.startsWith("[]") ? trimmed.slice(2).trim() : trimmed;
}

export function capabilityLabel(id: string): string {
  switch (id) {
    case "adblock":
      return t("inspection.adBlockingReject");
    case "streaming":
      return t("inspection.videoStreaming");
    case "ai":
      return t("common.aiServices");
    case "telegram":
      return t("inspection.instantMessaging");
    case "microsoft":
      return t("inspection.microsoftServices");
    case "apple":
      return t("inspection.appleServices");
    case "google":
      return t("inspection.googleServices");
    case "gaming":
      return t("inspection.gamingPlatforms");
    case "music":
      return t("inspection.musicServices");
    case "download":
      return t("inspection.downloadAcceleration");
    case "lan":
      return t("inspection.lanDirect");
    case "cloudflare":
      return t("inspection.cloudflareCdn");
    case "china":
      return t("inspection.mainlandChinaRouting");
    case "globalProxy":
      return t("inspection.overseasProxy");
    case "extraRules":
      return t("inspection.dynamicExtraRules");
    default:
      return id;
  }
}

export function formatLabel(format: string): string {
  switch (format) {
    case "ini":
      return t("inspection.subconverterIni");
    case "clashYaml":
      return t("inspection.clashYaml");
    case "ruleList":
      return t("inspection.lineRules");
    default:
      return format;
  }
}

export function dynamicFeatureLabel(feature: string): string {
  switch (feature) {
    case "regionGroups":
      return t("inspection.dynamicRegionGroups");
    case "selectorPolicy":
      return t("inspection.selectorPolicy");
    case "extraRules":
      return t("inspection.dynamicExtraRules");
    case "aliases":
      return t("inspection.customKeyword");
    default:
      return feature;
  }
}

export function evidenceText(item: EvidenceItem): string {
  switch (item.kind) {
    case "group":
      return `${t("common.policyGroups")} ${item.label}`;
    case "selector":
      return item.target
        ? `${t("inspection.selectors")} ${item.label} → ${item.target}`
        : `${t("inspection.selectors")} ${item.label}`;
    case "extra":
      return `${t("inspection.extraRules")} ${item.label}`;
    case "ruleset":
    case "inline":
      return item.target ? `${item.label} → ${item.target}` : item.label;
    default:
      return item.label || item.target;
  }
}
