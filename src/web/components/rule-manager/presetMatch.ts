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

export function buildMergedPresetCards(
  report: ProjectRulesReport | null,
  matchExisting: (presetId: string, channel: "stable" | "test", publicUrl?: string) => string | null,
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
    const stableUrl = resolveProjectPresetPublicUrl(item, "stable");
    map.set(item.id, {
      id: item.id,
      label: item.label,
      description: item.description,
      hasStable: true,
      hasTest: false,
      stableItem: item,
      testItem: null,
      stableUrl,
      testUrl: "",
      existingStableId: matchExisting(item.id, "stable", stableUrl),
      existingTestId: null,
    });
  }
  for (const item of testItems) {
    const testUrl = resolveProjectPresetPublicUrl(item, "test");
    const existingTestId = matchExisting(item.id, "test", testUrl);
    const existing = map.get(item.id);
    if (existing) {
      const stable = existing.stableItem;
      const itemMatchesStable = Boolean(
        stable &&
          stable.sha256 === item.sha256 &&
          stable.dependencyDigest === item.dependencyDigest &&
          stable.label === item.label &&
          stable.description === item.description &&
          stable.file === item.file,
      );
      if (itemMatchesStable) continue;
      existing.hasTest = true;
      existing.testItem = item;
      existing.testUrl = testUrl;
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
        stableUrl: "",
        testUrl,
        existingStableId: null,
        existingTestId,
      });
    }
  }
  return Array.from(map.values());
}
