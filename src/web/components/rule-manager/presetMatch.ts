import type { ProjectRuleItem, ProjectRulesReport } from "@shared/types";

export interface PresetMatchRule {
  id: string;
  source?: {
    url?: string;
  };
}

export interface PresetMatchRemoteConfig {
  url: string;
  dynamicRuleId?: string;
  builtinId?: string;
}

export interface MergedPresetCard {
  id: string;
  label: string;
  description: string;
  hasStable: boolean;
  hasTest: boolean;
  stableItem: ProjectRuleItem | null;
  testItem: ProjectRuleItem | null;
  existingStableId: string | null;
  existingTestId: string | null;
}

export function buildProjectPresetRoute(
  presetId: string,
  channel: "stable" | "test" = "stable",
): string {
  const normalizedId = presetId.trim();
  if (!normalizedId) return "";
  return channel === "test"
    ? `/__sg/rules/${normalizedId}--dev.ini`
    : `/__sg/rules/${normalizedId}.ini`;
}

export function normalizeProjectRuleRoutePath(rawUrl: string): string {
  const trimmed = rawUrl.trim();
  if (!trimmed) return "";
  let path = trimmed;
  if (/^https?:\/\//i.test(trimmed)) {
    try {
      path = new URL(trimmed).pathname;
    } catch {
      path = trimmed;
    }
  }
  const clean = path.split(/[?#]/, 1)[0] ?? "";
  return clean.replace(/\/+$/, "").toLowerCase();
}

export function findExistingPresetRule<T extends PresetMatchRule>(
  rules: readonly T[],
  presetId: string,
  channel: "stable" | "test",
): T | null {
  const normalizedId = presetId.trim().toLowerCase();
  if (!normalizedId) return null;
  const expectedRoute = buildProjectPresetRoute(normalizedId, channel);
  for (const rule of rules) {
    const sourcePath = normalizeProjectRuleRoutePath(rule.source?.url ?? "");
    if (sourcePath === expectedRoute) {
      return rule;
    }
    const ruleId = rule.id.trim().toLowerCase();
    if (channel === "stable" && ruleId === normalizedId) {
      return rule;
    }
    if (channel === "test" && ruleId === `${normalizedId}--dev`) {
      return rule;
    }
  }
  return null;
}

export function findExistingPresetRemoteConfig<T extends PresetMatchRemoteConfig>(
  configs: readonly T[],
  presetId: string,
  channel: "stable" | "test",
): T | null {
  const wrapped = configs.map((config) => ({
    id: config.dynamicRuleId || config.builtinId || "",
    source: { url: config.url },
    config,
  }));
  return findExistingPresetRule(wrapped, presetId, channel)?.config ?? null;
}

export function buildMergedPresetCards(
  report: ProjectRulesReport | null,
  matchExisting: (presetId: string, channel: "stable" | "test") => string | null,
): MergedPresetCard[] {
  if (!report || report.enabled === false) return [];
  const stableItems: ProjectRuleItem[] =
    report.channels.find((ch) => ch.channel === "stable")?.items ?? [];
  const allowTest = Boolean(report.includeTest && !report.testMatchesStable);
  const testItems: ProjectRuleItem[] = allowTest
    ? (report.channels.find((ch) => ch.channel === "test")?.items ?? [])
    : [];
  const map = new Map<string, MergedPresetCard>();
  for (const item of stableItems) {
    map.set(item.id, {
      id: item.id,
      label: item.label,
      description: item.description,
      hasStable: true,
      hasTest: false,
      stableItem: item,
      testItem: null,
      existingStableId: matchExisting(item.id, "stable"),
      existingTestId: null,
    });
  }
  for (const item of testItems) {
    const existingTestId = matchExisting(item.id, "test");
    const existing = map.get(item.id);
    if (existing) {
      existing.hasTest = true;
      existing.testItem = item;
      existing.existingTestId = existingTestId;
    } else {
      map.set(item.id, {
        id: item.id,
        label: item.label,
        description: item.description,
        hasStable: false,
        hasTest: true,
        stableItem: null,
        testItem: item,
        existingStableId: null,
        existingTestId,
      });
    }
  }
  return Array.from(map.values());
}
