export interface PresetMatchRule {
  id: string;
  source?: {
    url?: string;
  };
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
  const expectedRoute =
    channel === "test"
      ? `/__sg/rules/${normalizedId}--dev.ini`
      : `/__sg/rules/${normalizedId}.ini`;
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
