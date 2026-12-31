import { t } from "@shared/i18n";
import type {
  RuleEntrySpec,
  RuleGroupSpec,
  RulePostprocessProfile,
  RuleSetSummary,
  RuleSpec,
} from "@shared/types";
import { buildAbsolutePublicUrl } from "@shared/urlScheme";
import { isFinalEntry } from "../../ruleGroups";

export type RuleKindFilter = "all" | "inline" | "ruleset";

export function matchesRuleGroup(entry: RuleEntrySpec, group: string): boolean {
  if (group === "__all__") return true;
  if (group === "__final__") return isFinalEntry(entry);
  return entry.target.trim() === group;
}

export function matchesRuleKind(entry: RuleEntrySpec, filter: RuleKindFilter): boolean {
  if (filter === "all") return true;
  if (filter === "ruleset") return entry.kind === "url" || entry.kind === "ruleset";
  return entry.kind === "inline";
}

export function remoteRuleSetName(value: string): string {
  try {
    const url = new URL(value);
    const file = url.pathname.split("/").filter(Boolean).pop();
    return file ? decodeURIComponent(file) : url.hostname;
  } catch {
    return "";
  }
}

export function editorRuleSets(sets: RuleSetSummary[], baseUrl: string): Map<string, RuleSetSummary> {
  const result = new Map<string, RuleSetSummary>();
  for (const item of sets) {
    const url = buildAbsolutePublicUrl(item.iniUrl, baseUrl, "");
    const iniUrl = /^https?:\/\//i.test(url) ? url : "";
    result.set(item.id.toLowerCase(), { ...item, iniUrl });
  }
  return result;
}

// Only the rendered view uses public addresses. Editing, inspection and backups need the original IDs.
export function previewIni(ini: string, sets: ReadonlyMap<string, RuleSetSummary>): string {
  return ini.replace(/^(ruleset=[^,\r\n]*,)ruleset:([^\r\n]+)$/gm, (line, prefix: string, id: string) => {
    const url = sets.get(id.trim().toLowerCase())?.iniUrl;
    return url ? prefix + url : line;
  });
}

export interface RuleDraftSnapshot {
  name: string;
  description: string;
  spec: RuleSpec;
  profile: RulePostprocessProfile;
}

export interface RuleTemplatePack {
  id: string;
  labelKey: string;
  descriptionKey: string;
  defaultTargetHint: "proxy" | "direct" | "reject";
  rules: string[];
}

export interface ParsedBulkResult {
  entries: RuleEntrySpec[];
  skipped: number;
}

export type RuleDiffRevertTarget =
  | { type: "name" }
  | { type: "entry"; entryId: string }
  | { type: "entryOrder" }
  | { type: "group"; groupName: string }
  | { type: "groupOrder" }
  | { type: "profile" };

export interface RuleDiffItem {
  kind: "added" | "removed" | "modified";
  section: "entry" | "group" | "policy";
  label: string;
  detail?: string;
  revertTarget: RuleDiffRevertTarget;
}

export interface RuleDiffSummary {
  items: RuleDiffItem[];
  addedCount: number;
  removedCount: number;
  modifiedCount: number;
}

export interface RuleForkPayload {
  kind: "rule" | "builtin" | "remote" | "manual";
  ruleId?: string;
  builtinId?: string;
  url?: string;
  content?: string;
  name?: string;
}

export const RULE_TYPE_OPTIONS = [
  { value: "DOMAIN-SUFFIX", label: "DOMAIN-SUFFIX" },
  { value: "DOMAIN", label: "DOMAIN" },
  { value: "DOMAIN-KEYWORD", label: "DOMAIN-KEYWORD" },
  { value: "IP-CIDR", label: "IP-CIDR" },
  { value: "IP-CIDR6", label: "IP-CIDR6" },
  { value: "GEOIP", label: "GEOIP" },
  { value: "DST-PORT", label: "DST-PORT" },
  { value: "PROCESS-NAME", label: "PROCESS-NAME" },
  { value: "FINAL", label: "FINAL" },
];

export const GROUP_KIND_OPTIONS = [
  { value: "select", label: "select" },
  { value: "url-test", label: "url-test" },
  { value: "fallback", label: "fallback" },
  { value: "load-balance", label: "load-balance" },
];

export const BUILTIN_GROUP_TARGETS = ["DIRECT", "REJECT", "PASS"];

export const RULE_TEMPLATE_PACKS: RuleTemplatePack[] = [
  {
    id: "ai",
    labelKey: "template_ai_label",
    descriptionKey: "template_ai_desc",
    defaultTargetHint: "proxy",
    rules: [
      "DOMAIN-SUFFIX,openai.com",
      "DOMAIN-SUFFIX,chatgpt.com",
      "DOMAIN-SUFFIX,oaistatic.com",
      "DOMAIN-SUFFIX,anthropic.com",
      "DOMAIN-SUFFIX,claude.ai",
      "DOMAIN-SUFFIX,gemini.google.com",
      "DOMAIN-SUFFIX,perplexity.ai",
    ],
  },
  {
    id: "telegram",
    labelKey: "template_tg_label",
    descriptionKey: "template_tg_desc",
    defaultTargetHint: "proxy",
    rules: [
      "DOMAIN-SUFFIX,t.me",
      "DOMAIN-SUFFIX,telegram.org",
      "DOMAIN-SUFFIX,tdesktop.com",
      "DOMAIN-SUFFIX,telegra.ph",
      "IP-CIDR,91.108.4.0/22,no-resolve",
      "IP-CIDR,91.108.56.0/22,no-resolve",
      "IP-CIDR,149.154.160.0/20,no-resolve",
    ],
  },
  {
    id: "streaming",
    labelKey: "template_stream_label",
    descriptionKey: "template_stream_desc",
    defaultTargetHint: "proxy",
    rules: [
      "DOMAIN-SUFFIX,youtube.com",
      "DOMAIN-SUFFIX,googlevideo.com",
      "DOMAIN-SUFFIX,netflix.com",
      "DOMAIN-SUFFIX,nflxvideo.net",
      "DOMAIN-SUFFIX,spotify.com",
      "DOMAIN-SUFFIX,disneyplus.com",
    ],
  },
  {
    id: "lan",
    labelKey: "template_lan_label",
    descriptionKey: "template_lan_desc",
    defaultTargetHint: "direct",
    rules: [
      "DOMAIN-SUFFIX,local",
      "DOMAIN-SUFFIX,lan",
      "IP-CIDR,127.0.0.0/8,no-resolve",
      "IP-CIDR,10.0.0.0/8,no-resolve",
      "IP-CIDR,172.16.0.0/12,no-resolve",
      "IP-CIDR,192.168.0.0/16,no-resolve",
    ],
  },
  {
    id: "adblock",
    labelKey: "template_ad_label",
    descriptionKey: "template_ad_desc",
    defaultTargetHint: "reject",
    rules: [
      "DOMAIN-SUFFIX,doubleclick.net",
      "DOMAIN-SUFFIX,googlesyndication.com",
      "DOMAIN-SUFFIX,googleadservices.com",
      "DOMAIN-SUFFIX,adnxs.com",
    ],
  },
];

export function templatePackLabel(pack: RuleTemplatePack): string {
  switch (pack.id) {
    case "ai":
      return t("common.aiServices");
    case "telegram":
      return t("ruleEditor.telegramMessaging");
    case "streaming":
      return t("ruleEditor.streamingMedia");
    case "lan":
      return t("ruleEditor.lanPrivateDirect");
    case "adblock":
      return t("ruleEditor.commonAdblock");
    default:
      return pack.id;
  }
}

export function templatePackDesc(pack: RuleTemplatePack): string {
  switch (pack.id) {
    case "ai":
      return t("ruleEditor.commonAiDomainsIncludingOpenAi");
    case "telegram":
      return t("ruleEditor.officialTelegramDomainsCommonCidrRanges");
    case "streaming":
      return t("ruleEditor.coreDomainsTubeNetflixSpotifyDisney");
    case "lan":
      return t("ruleEditor.directRoutingLocalDomainsPrivateIp");
    case "adblock":
      return t("ruleEditor.sampleCommonAdTrackerDomains");
    default:
      return "";
  }
}

export function cloneData<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

export function createEntryId(prefix = "custom"): string {
  const rand = Math.random().toString(36).slice(2, 7);
  return `${prefix}-${Date.now().toString(36)}-${rand}`;
}

export function createEmptyEntry(
  kind: "inline" | "url" | "ruleset",
  target: string,
): RuleEntrySpec {
  return {
    id: createEntryId(kind === "url" ? "rs" : kind === "ruleset" ? "ls" : "rule"),
    target: target || "DIRECT",
    value: "",
    kind,
    enabled: true,
  };
}

export function createEmptyGroup(name = ""): RuleGroupSpec {
  return {
    name,
    kind: "select",
    members: [],
    testUrl: "",
    interval: null,
    timeout: null,
    tolerance: null,
    raw: "",
  };
}

export function insertEntriesBeforeFinal(
  entries: RuleEntrySpec[],
  incoming: RuleEntrySpec[],
  legacy: ReturnType<typeof expandLegacyEntries> = null,
): number {
  const at = legacyBlockStart(entries, legacy) ?? insertIndexBeforeFinal(entries);
  entries.splice(at, 0, ...incoming);
  return at;
}

export function parseBulkRuleText(
  raw: string,
  defaultTarget: string,
  existingEntries: RuleEntrySpec[],
): ParsedBulkResult {
  const seen = new Set(
    existingEntries.map((item) => `${item.kind}|${item.target.trim()}|${item.value.trim()}`),
  );
  const out: RuleEntrySpec[] = [];
  let skipped = 0;

  for (const rawLine of raw.split(/\r?\n/)) {
    let line = rawLine.trim();
    if (!line || line.startsWith("#") || line.startsWith(";")) continue;

    // Accept both INI references and bare rule set addresses or local IDs.
    const ini = /^ruleset\s*=/i.test(line);
    if (ini || /^(?:https?:\/\/|ruleset:)/i.test(line)) {
      let target = defaultTarget;
      let value = line;
      if (ini) {
        const rest = line.slice(line.indexOf("=") + 1).trim();
        const comma = rest.indexOf(",");
        if (comma <= 0) {
          skipped += 1;
          continue;
        }
        target = rest.slice(0, comma).trim() || defaultTarget;
        value = rest.slice(comma + 1).trim();
      }
      let kind = "inline";
      if (/^https?:\/\//i.test(value)) {
        kind = "url";
      } else if (/^ruleset:/i.test(value)) {
        kind = "ruleset";
        value = value.slice("ruleset:".length).trim().toLowerCase();
      } else {
        value = value.replace(/^\[\]/, "").trim();
      }
      const key = [kind, target, value].join("|");
      if (!value || seen.has(key)) {
        skipped += 1;
        continue;
      }
      seen.add(key);
      out.push({ id: createEntryId(kind === "inline" ? "rule" : "rs"), target, value, kind, enabled: true });
      continue;
    }

    // Handle Clash/inline rule like DOMAIN-SUFFIX,example.com[,TARGET][,no-resolve]
    line = line.replace(/^\-\s*/, "").replace(/^\[\]/, "").trim();
    const parts = line.split(",").map((p) => p.trim()).filter(Boolean);
    if (parts.length >= 2) {
      const ruleType = (parts[0] ?? "").toUpperCase();
      let target = defaultTarget;
      let value = line;
      if (ruleType === "FINAL" || ruleType === "MATCH") {
        target = parts[1] || defaultTarget;
        value = ruleType;
      } else if (parts.length >= 3) {
        const last = parts[parts.length - 1] ?? "";
        if (last.toLowerCase() === "no-resolve") {
          if (parts.length >= 4) {
            target = parts[parts.length - 2] ?? defaultTarget;
            value = [...parts.slice(0, parts.length - 2), last].join(",");
          }
        } else {
          target = last || defaultTarget;
          value = parts.slice(0, parts.length - 1).join(",");
        }
      }
      const key = `inline|${target}|${value}`;
      if (seen.has(key)) {
        skipped += 1;
        continue;
      }
      seen.add(key);
      out.push({ id: createEntryId("rule"), target, value, kind: "inline", enabled: true });
      continue;
    }

    // Bare CIDR -> IP-CIDR
    if (/^\d{1,3}(?:\.\d{1,3}){3}\/\d{1,2}$/.test(line)) {
      const value = `IP-CIDR,${line},no-resolve`;
      const key = `inline|${defaultTarget}|${value}`;
      if (seen.has(key)) {
        skipped += 1;
        continue;
      }
      seen.add(key);
      out.push({ id: createEntryId("rule"), target: defaultTarget, value, kind: "inline", enabled: true });
      continue;
    }

    // Bare domain -> DOMAIN-SUFFIX
    if (/^[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)+$/.test(line)) {
      const value = `DOMAIN-SUFFIX,${line}`;
      const key = `inline|${defaultTarget}|${value}`;
      if (seen.has(key)) {
        skipped += 1;
        continue;
      }
      seen.add(key);
      out.push({ id: createEntryId("rule"), target: defaultTarget, value, kind: "inline", enabled: true });
      continue;
    }

    skipped += 1;
  }

  return { entries: out, skipped };
}

// Older profiles appended Clash lines just before the first enabled fallback.
// Present those lines in the same order as ordinary, individually editable entries.
export function expandLegacyEntries(spec: RuleSpec, profile: RulePostprocessProfile) {
  const originals = profile.extraRules;
  if (!originals?.length) return null;
  const used = new Set(spec.entries.map((entry) => entry.id));
  const entries: RuleEntrySpec[] = [];
  for (const raw of originals) {
    if (!raw.trim()) continue;
    const parts = raw.split(",").map((part) => part.trim());
    const [target] = parts.splice(2, 1);
    let index = entries.length + 1;
    while (used.has(`legacy-${index}`)) index += 1;
    const id = `legacy-${index}`;
    used.add(id);
    entries.push({
      id,
      kind: "inline",
      enabled: true,
      value: parts.join(","),
      target: target ?? "",
    });
  }
  const at = insertIndexBeforeFinal(spec.entries);
  spec.entries.splice(at, 0, ...entries);
  profile.extraRules = [];
  return { originals, entries: cloneData(entries) };
}

function insertIndexBeforeFinal(entries: RuleEntrySpec[]) {
  const index = entries.findIndex((entry) => entry.enabled && isFinalEntry(entry));
  return index < 0 ? entries.length : index;
}

// Static insertions go before the original block, which stays private until edited or reordered.
function legacyBlockStart(entries: RuleEntrySpec[], legacy: ReturnType<typeof expandLegacyEntries>) {
  if (!legacy) return null;
  const start = insertIndexBeforeFinal(entries) - legacy.entries.length;
  if (start < 0 || legacy.entries.some((entry, index) => !sameEntry(entry, entries[start + index]!))) return null;
  return start;
}

export function preserveLegacyEntries(
  spec: RuleSpec,
  profile: RulePostprocessProfile,
  legacy: ReturnType<typeof expandLegacyEntries>,
) {
  if (!legacy) return;
  const start = legacyBlockStart(spec.entries, legacy);
  if (start === null) return;
  spec.entries.splice(start, legacy.entries.length);
  profile.extraRules = [...legacy.originals];
}

export function suggestTemplateTarget(
  hint: "proxy" | "direct" | "reject",
  groups: RuleGroupSpec[],
): string {
  const names = groups.map((g) => g.name.trim()).filter(Boolean);
  if (hint === "direct") {
    return names.find((n) => /direct/i.test(n) || n.includes(t("common.direct"))) || "DIRECT";
  }
  if (hint === "reject") {
    return names.find((n) => /reject|adblock/i.test(n) || n.includes(t("ruleEditor.ads")) || n.includes(t("common.blocked"))) || "REJECT";
  }
  return (
    names.find((n) => /proxy/i.test(n) || n.includes(t("inspection.proxy")) || n.includes(t("ruleEditor.proxy"))) ||
    names[0] ||
    "DIRECT"
  );
}

export function formatRegionPreview(
  format: string,
  fallbackName: string,
  fallbackEnabled: boolean,
): string[] {
  const samples = [
    { flag: "🇭🇰", name: t("ruleEditor.hongKong"), name_en: "Hong Kong", iso: "HK" },
    { flag: "🇯🇵", name: t("ruleEditor.japan"), name_en: "Japan", iso: "JP" },
    { flag: "🇸🇬", name: t("ruleEditor.singapore"), name_en: "Singapore", iso: "SG" },
    { flag: "🇺🇸", name: t("ruleEditor.unitedStates"), name_en: "United States", iso: "US" },
  ];
  const template = format.trim() || "{flag} {name}";
  const list = samples.map((item) =>
    template
      .replaceAll("{flag}", item.flag)
      .replaceAll("{name}", item.name)
      .replaceAll("{name_en}", item.name_en)
      .replaceAll("{iso}", item.iso)
      .trim(),
  ).filter(Boolean);
  if (fallbackEnabled) {
    list.push(fallbackName.trim() || t("ruleEditor.otherNodes"));
  }
  return list;
}

function sameEntry(a: RuleEntrySpec, b: RuleEntrySpec) {
  return a.id === b.id && a.kind === b.kind && a.enabled === b.enabled && a.value === b.value && a.target === b.target;
}

function sameStringArray(a: string[], b: string[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function sameGroup(a: RuleGroupSpec, b: RuleGroupSpec): boolean {
  return (
    a.name === b.name &&
    a.kind === b.kind &&
    a.testUrl === b.testUrl &&
    a.interval === b.interval &&
    a.timeout === b.timeout &&
    a.tolerance === b.tolerance &&
    a.raw === b.raw &&
    sameStringArray(a.members, b.members)
  );
}

export function serializeGroupRaw(group: RuleGroupSpec): string {
  const name = (group.name ?? "").trim();
  const kind = (group.kind ?? "").trim();
  if (!name || !kind) return "";
  if (kind.toLowerCase() === "select") {
    const members = (group.members ?? []).map((m) => m.trim()).filter(Boolean);
    return [name, "select", ...members].join("`");
  }
  const pattern = (group.members?.[0] ?? "").trim() || ".*";
  const testUrl = (group.testUrl ?? "").trim() || "http://www.gstatic.com/generate_204";
  const interval = group.interval != null && group.interval > 0 ? Math.round(group.interval) : 300;
  const timeout = group.timeout != null && group.timeout > 0 ? String(Math.round(group.timeout)) : "";
  const tolerance = group.tolerance != null && group.tolerance >= 0 ? String(Math.round(group.tolerance)) : "";
  const timing = tolerance !== "" ? `${interval},${timeout},${tolerance}` : timeout !== "" ? `${interval},${timeout}` : String(interval);
  return `${name}\`${kind}\`${pattern}\`${testUrl}\`${timing}`;
}

export function computeRuleDiff(
  base: RuleDraftSnapshot | null,
  current: RuleDraftSnapshot,
): RuleDiffSummary {
  const items: RuleDiffItem[] = [];
  if (!base) {
    return { items, addedCount: 0, removedCount: 0, modifiedCount: 0 };
  }

  if (base.name !== current.name) {
    items.push({
      kind: "modified",
      section: "policy",
      label: t("inspection.ruleName"),
      detail: `${base.name || "-"} → ${current.name || "-"}`,
      revertTarget: { type: "name" },
    });
  }

  const baseEntries = new Map(base.spec.entries.map((e) => [e.id, e]));
  const currEntries = new Map(current.spec.entries.map((e) => [e.id, e]));

  for (const entry of current.spec.entries) {
    const prev = baseEntries.get(entry.id);
    if (!prev) {
      items.push({
        kind: "added",
        section: "entry",
        label: entry.value || t("ruleEditor.emptyRule"),
        detail: `→ ${entry.target}`,
        revertTarget: { type: "entry", entryId: entry.id },
      });
    } else if (!sameEntry(prev, entry)) {
      items.push({
        kind: "modified",
        section: "entry",
        label: entry.value || prev.value || t("ruleEditor.emptyRule"),
        detail: `${prev.target} → ${entry.target}${prev.enabled !== entry.enabled ? (entry.enabled ? ` (${t("admin.enable")})` : ` (${t("admin.disable")})`) : ""}`,
        revertTarget: { type: "entry", entryId: entry.id },
      });
    }
  }
  for (const prev of base.spec.entries) {
    if (!currEntries.has(prev.id)) {
      items.push({
        kind: "removed",
        section: "entry",
        label: prev.value || t("ruleEditor.emptyRule"),
        detail: `→ ${prev.target}`,
        revertTarget: { type: "entry", entryId: prev.id },
      });
    }
  }

  const baseOrder = base.spec.entries.filter((e) => currEntries.has(e.id)).map((e) => e.id);
  const currOrder = current.spec.entries.filter((e) => baseEntries.has(e.id)).map((e) => e.id);
  if (baseOrder.length > 1 && baseOrder.some((id, idx) => currOrder[idx] !== id)) {
    items.push({
      kind: "modified",
      section: "entry",
      label: t("ruleEditor.ruleOrder"),
      detail: t("ruleEditor.ruleEntryOrderChanged"),
      revertTarget: { type: "entryOrder" },
    });
  }

  const baseGroups = new Map(base.spec.groups.map((g) => [g.name, g]));
  const currGroups = new Map(current.spec.groups.map((g) => [g.name, g]));

  for (const group of current.spec.groups) {
    const prev = baseGroups.get(group.name);
    if (!prev) {
      items.push({
        kind: "added",
        section: "group",
        label: group.name,
        detail: group.kind,
        revertTarget: { type: "group", groupName: group.name },
      });
    } else if (!sameGroup(prev, group)) {
      items.push({
        kind: "modified",
        section: "group",
        label: group.name,
        detail: `${prev.kind} → ${group.kind}`,
        revertTarget: { type: "group", groupName: group.name },
      });
    }
  }
  for (const prev of base.spec.groups) {
    if (!currGroups.has(prev.name)) {
      items.push({
        kind: "removed",
        section: "group",
        label: prev.name,
        detail: prev.kind,
        revertTarget: { type: "group", groupName: prev.name },
      });
    }
  }

  const baseGroupOrder = base.spec.groups.filter((g) => currGroups.has(g.name)).map((g) => g.name);
  const currGroupOrder = current.spec.groups.filter((g) => baseGroups.has(g.name)).map((g) => g.name);
  if (baseGroupOrder.length > 1 && baseGroupOrder.some((name, idx) => currGroupOrder[idx] !== name)) {
    items.push({
      kind: "modified",
      section: "group",
      label: t("ruleEditor.policyGroupOrder"),
      detail: t("ruleEditor.policyGroupOrderChanged"),
      revertTarget: { type: "groupOrder" },
    });
  }

  if (JSON.stringify(base.profile) !== JSON.stringify(current.profile)) {
    items.push({
      kind: "modified",
      section: "policy",
      label: t("inspection.dynamicPolicy"),
      detail: t("ruleEditor.dynamicPolicyUpdated"),
      revertTarget: { type: "profile" },
    });
  }

  return {
    items,
    addedCount: items.filter((i) => i.kind === "added").length,
    removedCount: items.filter((i) => i.kind === "removed").length,
    modifiedCount: items.filter((i) => i.kind === "modified").length,
  };
}

export function renameGroupInSpec(
  spec: RuleSpec,
  oldName: string,
  newName: string,
): RuleSpec {
  const next = cloneData(spec);
  const from = oldName.trim();
  const to = newName.trim();
  if (!from || !to || from === to) return next;

  for (const group of next.groups) {
    if (group.name.trim() === from) {
      group.name = to;
    }
    group.members = group.members.map((member) => {
      const m = member.trim();
      if (m === `[]${from}`) return `[]${to}`;
      if (m === from) return to;
      return member;
    });
    if (group.raw) {
      const segs = group.raw.split("`");
      if (segs[0]?.trim() === from) segs[0] = to;
      group.raw = segs
        .map((seg, idx) => (idx >= 2 && seg.trim() === `[]${from}` ? `[]${to}` : seg))
        .join("`");
    } else {
      group.raw = serializeGroupRaw(group);
    }
  }
  for (const entry of next.entries) {
    if (entry.target.trim() === from) {
      entry.target = to;
    }
  }
  return next;
}
