import { t } from "@shared/i18n";
import type { RuleGroupSpec, RuleSetSummary, RuleSpec } from "@shared/types";
import { groupReference, isFinalEntry } from "../../ruleGroups";
import { remoteRuleSetName } from "./ruleStudio";

export interface RoutingRule {
  order: number;
  name: string;
  source: string;
  kind: string;
  target: string;
}

interface RoutingGroup {
  spec: RuleGroupSpec;
  members: { name: string; pattern: boolean }[];
  rules: RoutingRule[];
  parents: string[];
}

export interface RoutingPath {
  rule?: RoutingRule;
  targets: string[];
}

export function groupKindLabel(kind: string): string {
  switch (kind) {
    case "select": return t("ruleEditor.manualSelection");
    case "url-test": return t("ruleEditor.speedTest");
    case "fallback": return t("ruleEditor.failover");
    case "load-balance": return t("ruleEditor.loadBalancing");
    default: return kind;
  }
}

export function ruleKindLabel(kind: string): string {
  if (kind === "ruleset") return t("rules.localRuleSetTag");
  if (kind === "url") return t("ruleEditor.remoteRuleset");
  return t("ruleEditor.inline");
}

export function buildRoutingMap(spec: RuleSpec, localSets: ReadonlyMap<string, RuleSetSummary>) {
  const groups = new Map<string, RoutingGroup>();
  for (const group of spec.groups) {
    // The INI format uses a single node pattern for non-selector groups.
    const values = group.kind === "select" ? group.members : [group.members[0] || ".*"];
    const members = values.map((member) => {
      const reference = groupReference(member);
      return { name: reference ?? member.trim(), pattern: !reference };
    });
    groups.set(group.name, { spec: group, members, rules: [], parents: [] });
  }
  for (const { spec: group, members } of groups.values()) {
    for (const member of members) {
      if (member.pattern || member.name === group.name) continue;
      const child = groups.get(member.name);
      if (child && !child.parents.includes(group.name)) child.parents.push(group.name);
    }
  }

  const rules: RoutingRule[] = [];
  let fallback: RoutingRule | undefined;
  let hasDisabledFallback = false;
  let hasInvalidFallback = false;
  for (const [index, entry] of spec.entries.entries()) {
    const target = entry.target.trim();
    const value = entry.value.trim();
    if (isFinalEntry(entry)) {
      if (!entry.enabled) {
        hasDisabledFallback = true;
        continue;
      }
      // The editor keeps malformed catch-alls visible for correction. Only a valid one stops matching.
      if (!/^(?:\[\]\s*)?(?:MATCH|FINAL)\s*(?:,\s*)*$/i.test(value)) {
        hasInvalidFallback = true;
        continue;
      }
      const name = value.replace(/^\[\]\s*/, "").split(",")[0]!.trim().toUpperCase();
      fallback = { order: index + 1, name, source: "", kind: "final", target };
      groups.get(target)?.rules.push(fallback);
      break;
    }
    if (!entry.enabled || !value || !target) continue;
    let name = value;
    let source = "";
    if (entry.kind === "ruleset") {
      const local = localSets.get(value.toLowerCase());
      name = local?.name || value;
      source = local?.iniUrl || value;
    } else if (entry.kind === "url") {
      name = remoteRuleSetName(value) || value;
      source = value;
    }
    const rule = { order: index + 1, name, source, kind: entry.kind, target };
    rules.push(rule);
    groups.get(target)?.rules.push(rule);
  }
  let fallbackLabel = fallback?.target || t("inspection.notSet");
  if (!fallback && hasDisabledFallback) fallbackLabel = t("common.disabled");
  if (!fallback && hasInvalidFallback) fallbackLabel = t("ruleEditor.invalidFallback");
  return { rules, groups, fallback, fallbackLabel };
}

export type RoutingMap = ReturnType<typeof buildRoutingMap>;

/** Prefer a direct match. For member-only groups, find a shortest path back to an enabled rule. */
export function pathToGroup(groups: RoutingMap["groups"], name: string): RoutingPath {
  const seen = new Set([name]);
  const paths = [[name]];
  for (const targets of paths) {
    const group = groups.get(targets[0]!);
    if (!group) continue;
    const rule = group.rules[0];
    if (rule) return { rule, targets };
    for (const parent of group.parents) {
      if (seen.has(parent)) continue;
      seen.add(parent);
      paths.push([parent, ...targets]);
    }
  }
  return { targets: [name] };
}
