import { t } from "@shared/i18n";
import type { RuleSetSummary, RuleSummary } from "@shared/types";

export type LibraryItem = RuleSummary | RuleSetSummary;
export type LibraryAction =
  | "edit" | "share" | "publish" | "readonly" | "inspect" | "routing-map"
  | "public-config" | "export" | "reset" | "delete";

export function isRoutingRule(item: LibraryItem): item is RuleSummary {
  return "stats" in item;
}

export function ruleSetBehaviorLabel(behavior: string): string {
  if (behavior === "domain") return t("admin.domain");
  if (behavior === "ipcidr") return t("rules.ipRules");
  return t("rules.classicalRules");
}

export function ruleSetBehaviors() {
  return ["classical", "domain", "ipcidr"].map((value) => ({
    value,
    label: ruleSetBehaviorLabel(value),
  }));
}

export function enabledCount(item: LibraryItem): number {
  return isRoutingRule(item) ? item.stats.enabledEntries + item.stats.extraRules : item.ruleCount;
}

export function blockedRuleSetIds(item: LibraryItem, publicIds: ReadonlySet<string>): string[] {
  return isRoutingRule(item) ? item.ruleSetIds.filter((id) => !publicIds.has(id)) : [];
}
