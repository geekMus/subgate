import type { ProjectRuleItem, ProjectRulesReport, RuleSetChannelItem, RuleSetPresetsReport } from "@shared/types";

export type PresetReport = ProjectRulesReport | RuleSetPresetsReport;
export type PresetItem = ProjectRuleItem | RuleSetChannelItem;
export type PresetChannel = "stable" | "test";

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
  stableItem: PresetItem | null;
  testItem: PresetItem | null;
  stableUrl: string;
  testUrl: string;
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

export function normalizeComparableRuleUrl(rawUrl: string): string {
  const trimmed = rawUrl.trim();
  if (!trimmed) return "";
  return (trimmed.split(/[?#]/, 1)[0] ?? "").replace(/\/+$/, "").toLowerCase();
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

export function resolveProjectPresetPublicUrl(
  item: Pick<ProjectRuleItem, "id" | "url"> | null | undefined,
  channel: "stable" | "test",
): string {
  if (!item) return "";
  const url = item.url?.trim() ?? "";
  if (url) return url;
  return buildProjectPresetRoute(item.id, channel);
}

export function findExistingPresetRule<T extends PresetMatchRule>(
  rules: readonly T[],
  presetId: string,
  channel: "stable" | "test",
  publicUrl?: string,
): T | null {
  const normalizedId = presetId.trim().toLowerCase();
  if (!normalizedId) return null;
  const expectedRoute = buildProjectPresetRoute(normalizedId, channel);
  const expectedPublicUrl = publicUrl ? normalizeComparableRuleUrl(publicUrl) : "";
  for (const rule of rules) {
    const ruleId = rule.id.trim().toLowerCase();
    // 旧记录的来源 URL 可能沿用另一版本，以完整 ID 区分通道。
    if (channel === "stable" && ruleId === `${normalizedId}--dev`) {
      continue;
    }
    if (channel === "test" && ruleId === normalizedId) {
      continue;
    }
    const rawUrl = rule.source?.url ?? "";
    if (expectedPublicUrl && rawUrl) {
      const normalizedRaw = normalizeComparableRuleUrl(rawUrl);
      if (normalizedRaw === expectedPublicUrl) {
        return rule;
      }
    }
    const sourcePath = normalizeProjectRuleRoutePath(rawUrl);
    if (sourcePath === expectedRoute) {
      return rule;
    }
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
  publicUrl?: string,
): T | null {
  const wrapped = configs.map((config) => ({
    id: config.dynamicRuleId || config.builtinId || "",
    source: { url: config.url },
    config,
  }));
  return findExistingPresetRule(wrapped, presetId, channel, publicUrl)?.config ?? null;
}

export function presetName(item: PresetItem): string {
  return "label" in item ? item.label : item.name;
}

function samePreset(a: PresetItem, b: PresetItem): boolean {
  if (a.sha256 !== b.sha256 || presetName(a) !== presetName(b) || a.description !== b.description) {
    return false;
  }
  if ("behavior" in a && "behavior" in b) return a.behavior === b.behavior;
  if ("kind" in a && "kind" in b) {
    return a.kind === b.kind && a.dependencyDigest === b.dependencyDigest;
  }
  return false;
}

export function buildMergedPresetCards(
  report: PresetReport | null,
  matchExisting: (presetId: string, channel: PresetChannel, publicUrl?: string) => string | null,
  includeEmbedded = false,
): MergedPresetCard[] {
  if (!report || (!report.enabled && !includeEmbedded)) return [];
  const cards = new Map<string, MergedPresetCard>();
  for (const channel of ["stable", "test"] as const) {
    if (channel === "test" && (!report.enabled || !report.includeTest || report.testMatchesStable)) continue;
    const snapshot = report.channels.find((entry) => entry.channel === channel);
    for (const item of snapshot?.items ?? []) {
      const card: MergedPresetCard = cards.get(item.id) ?? {
        id: item.id,
        label: presetName(item),
        description: item.description,
        hasStable: false,
        hasTest: false,
        stableItem: null,
        testItem: null,
        stableUrl: "",
        testUrl: "",
        existingStableId: null,
        existingTestId: null,
      };
      if (channel === "test" && card.stableItem && samePreset(card.stableItem, item)) continue;
      const url = "routeId" in item ? item.url : resolveProjectPresetPublicUrl(item, channel);
      const existing = "routeId" in item
        ? (item.exists ? item.routeId : null)
        : matchExisting(item.id, channel, url);
      if (channel === "stable") {
        card.hasStable = true;
        card.stableItem = item;
        card.stableUrl = url;
        card.existingStableId = existing;
      } else {
        card.hasTest = true;
        card.testItem = item;
        card.testUrl = url;
        card.existingTestId = existing;
      }
      cards.set(item.id, card);
    }
  }
  return Array.from(cards.values());
}
