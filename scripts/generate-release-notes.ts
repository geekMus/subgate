#!/usr/bin/env bun
/**
 * 纯确定性 Release Notes 生成器。
 *
 * 只根据本地 git 提交历史与固定规则生成发布说明，绝不调用任何 LLM / AI 接口：
 * 1. 解析本仓库规范的中文 Conventional Commits（`type(scope): 描述`）；
 * 2. 按「变更类型 × 功能模块」确定性分组；
 * 3. 追加镜像与安装说明区块（后端返回后台 UI 时会剥离该区块）。
 *
 * 用法：
 *   bun run scripts/generate-release-notes.ts --version <VERSION> [--prev-tag <TAG>]
 *     [--since-commit <REF>] [--manifest-digest <sha256:...>] [--commit <SHA>]
 *     [--repo-url <URL>] [--output <PATH>] [--max-commits <N>]
 */
import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

export const DEFAULT_REPO_URL = "https://github.com/geekMus/subgate";
export const IMAGE_NAME = "ghcr.io/geekmus/subgate";
export const DEFAULT_MAX_COMMITS = 20;
export const DATE_TAG_PATTERN = /^v?\d{4}\.\d{2}\.\d{2}(\.[1-9]\d*)?$/;
export const DIGEST_PATTERN = /^sha256:[0-9a-f]{64}$/i;
export const COMMIT_SHA_PATTERN = /^[0-9a-f]{7,40}$/i;
export const FALLBACK_AREA = "其他";
export const FALLBACK_ITEM = "常规维护与稳定性改进。";

export type ReleaseGroupId = "breaking" | "feature" | "perf" | "fix" | "improvement";

export const RELEASE_GROUP_ORDER: ReleaseGroupId[] = [
  "breaking",
  "feature",
  "perf",
  "fix",
  "improvement",
];

export const RELEASE_GROUP_TITLES: Record<ReleaseGroupId, string> = {
  breaking: "⚠️ 重要与破坏性变更",
  feature: "✨ 新功能",
  perf: "⚡ 性能改进",
  fix: "🐛 问题修复",
  improvement: "🛠️ 优化与改进",
};

/** 模块映射：按顺序匹配 scope，命中第一个即返回。 */
export const AREAS: { name: string; scopes: string[] }[] = [
  {
    name: "订阅与聚合",
    scopes: ["aggregation", "agg", "sources", "subscriptions", "profiles", "sub"],
  },
  {
    name: "规则管理",
    scopes: [
      "rules",
      "rule",
      "rule-center",
      "rule-inspect",
      "remote-config",
      "public-config",
      "regions",
      "region-policy",
      "builtin-rules",
    ],
  },
  {
    name: "后端池与交换",
    scopes: ["exchange", "backends", "backend", "converter", "converters", "routing", "upstream"],
  },
  {
    name: "公开服务与短链",
    scopes: ["public", "short-links", "shortlinks", "short-link", "docs-public"],
  },
  {
    name: "安全防护与脱敏",
    scopes: ["guard", "security", "blacklist", "node-mask", "nodemask", "star-gate", "auth", "privacy"],
  },
  {
    name: "网络与代理",
    scopes: ["network", "proxy", "net", "net-proxy", "dns", "geo"],
  },
  {
    name: "更新与运维",
    scopes: [
      "self-update",
      "update",
      "updates",
      "version",
      "release",
      "docker",
      "image",
      "storage",
      "system",
      "cache",
      "logs",
      "audit",
    ],
  },
  {
    name: "界面与交互",
    scopes: ["web", "ui", "i18n", "theme", "css", "layout", "mobile"],
  },
];

/** 描述关键词兜底映射：仅当 scope 缺失或未命中时启用，减少「其他」堆积。 */
export const AREA_KEYWORDS: { name: string; pattern: RegExp }[] = [
  {
    name: "订阅与聚合",
    pattern: /订阅源|订阅分组|聚合|aggregation|\bsources?\b/i,
  },
  {
    name: "规则管理",
    pattern: /规则|地区|分组|openclash|mihomo|\bacl\b|\bregions?\b|\brules?\b|分流/i,
  },
  {
    name: "后端池与交换",
    pattern: /后端|交换|转换器|探活|中继|原生转换|converter|backend|exchange|relay/i,
  },
  {
    name: "公开服务与短链",
    pattern: /公开页|短链|short-?links?|预检|分享链接/i,
  },
  {
    name: "安全防护与脱敏",
    pattern: /脱敏|黑名单|\bstar\b|认证|登录|密码|\btotp\b|鉴权|限速|防护|隐私|\bssrf\b/i,
  },
  {
    name: "网络与代理",
    pattern: /代理|\bdns\b|fake-ip|geoip|网卡|出站|回读|\bproxy\b|\bnetwork\b/i,
  },
  {
    name: "更新与运维",
    pattern: /自更新|更新说明|更新日志|镜像|docker|缓存|日志|版本|发布|备份|回滚|审计|存储|数据库|\brelease\b|\bimage\b|\bversion\b/i,
  },
  {
    name: "界面与交互",
    pattern: /弹窗|按钮|布局|主题|暗色|亮色|移动端|平板|桌面|界面|国际化|翻译|列表|表格|滚动|折叠|下拉|卡片|间距|样式|提醒条|\bi18n\b|\bui\b/i,
  },
];

/** 仅内部维护、默认不出现在发布说明中的提交类型。 */
export const INTERNAL_TYPES = new Set(["chore", "ci", "build", "test", "docs"]);

const GROUP_BY_TYPE: Record<string, ReleaseGroupId> = {
  feat: "feature",
  perf: "perf",
  fix: "fix",
  refactor: "improvement",
  style: "improvement",
};

const CONVENTIONAL_PATTERN = /^([A-Za-z][A-Za-z0-9_-]*)(?:\(([^)]*)\))?(!)?:[ \t]*(.+)$/;
const BREAKING_BODY_PATTERN = /^BREAKING[ -]CHANGE:[ \t]*(.*)$/i;
const MAX_BREAKING_NOTE_CHARS = 160;

export interface RawCommit {
  hash: string;
  subject: string;
  body: string;
}

export interface ParsedCommit {
  hash: string;
  type: string;
  scope: string | null;
  description: string;
  breaking: boolean;
  breakingNote: string | null;
}

export interface ReleaseNoteArea {
  area: string;
  items: string[];
}

export interface ReleaseNoteGroup {
  id: ReleaseGroupId;
  title: string;
  areas: ReleaseNoteArea[];
}

export interface ReleaseNotesModel {
  version: string;
  prevTag: string | null;
  sinceCommit: string | null;
  manifestDigest: string | null;
  commit: string | null;
  repoUrl: string;
  groups: ReleaseNoteGroup[];
}

export interface BuildReleaseNotesInput {
  version: string;
  prevTag?: string | null;
  sinceCommit?: string | null;
  manifestDigest?: string | null;
  commit?: string | null;
  repoUrl?: string | null;
  commits: RawCommit[];
}

/** 解析单条 Conventional Commit；不符合规范时返回 null。 */
export function parseConventionalCommit(commit: RawCommit): ParsedCommit | null {
  const subject = (commit.subject ?? "").trim();
  if (!subject) return null;
  const match = CONVENTIONAL_PATTERN.exec(subject);
  if (!match) return null;
  const type = match[1].toLowerCase();
  const scope = match[2]?.trim().toLowerCase() || null;
  const description = match[4].trim();
  if (!description) return null;
  const breakingNote = extractBreakingNote(commit.body ?? "");
  return {
    hash: commit.hash,
    type,
    scope,
    description,
    breaking: match[3] === "!" || breakingNote !== null,
    breakingNote,
  };
}

/** 提取 `BREAKING CHANGE:` 后的第一段说明（同一行或下一非空行）。 */
export function extractBreakingNote(body: string): string | null {
  const lines = body.split(/\r?\n/);
  for (let index = 0; index < lines.length; index += 1) {
    const match = BREAKING_BODY_PATTERN.exec(lines[index].trim());
    if (!match) continue;
    const inline = match[1].trim();
    if (inline) return clipNote(inline);
    for (let next = index + 1; next < lines.length; next += 1) {
      const candidate = lines[next].trim();
      if (candidate) return clipNote(candidate.replace(/^[-*]\s*/, ""));
    }
    return null;
  }
  return null;
}

function clipNote(note: string): string {
  const chars = Array.from(note);
  if (chars.length <= MAX_BREAKING_NOTE_CHARS) return note;
  return chars.slice(0, MAX_BREAKING_NOTE_CHARS).join("").trimEnd() + "…";
}

/** 由 scope 确定性映射到功能模块，未命中时再按描述关键词兜底，最后归入「其他」。 */
export function resolveArea(scope: string | null | undefined, description?: string | null): string {
  if (scope) {
    for (const token of scope.split(/[,/]/)) {
      const normalized = token.trim().toLowerCase();
      if (!normalized) continue;
      for (const area of AREAS) {
        if (area.scopes.includes(normalized)) return area.name;
      }
    }
  }
  const text = (description ?? "").trim();
  if (text) {
    for (const rule of AREA_KEYWORDS) {
      if (rule.pattern.test(text)) return rule.name;
    }
  }
  return FALLBACK_AREA;
}

/** 判定提交分组；返回 null 表示该提交不进入发布说明。 */
export function classifyCommit(parsed: ParsedCommit): ReleaseGroupId | null {
  if (parsed.breaking) return "breaking";
  if (INTERNAL_TYPES.has(parsed.type)) return null;
  return GROUP_BY_TYPE[parsed.type] ?? null;
}

/** 清洗后的条目文案：保留末尾 `(#123)` 供前端渲染 PR 链接。 */
export function formatItemText(parsed: ParsedCommit): string {
  const note = parsed.breaking ? parsed.breakingNote : null;
  if (note && !parsed.description.includes(note)) {
    return `${parsed.description}（${note}）`;
  }
  return parsed.description;
}

export function buildReleaseNotes(input: BuildReleaseNotesInput): ReleaseNotesModel {
  const version = input.version.trim();
  const prevTag = input.prevTag?.trim() || null;
  const sinceCommit = input.sinceCommit?.trim() || null;
  const rawDigest = input.manifestDigest?.trim().toLowerCase() || "";
  const manifestDigest = rawDigest && DIGEST_PATTERN.test(rawDigest) ? rawDigest : null;
  const rawCommit = input.commit?.trim().toLowerCase() || "";
  const commit = rawCommit && COMMIT_SHA_PATTERN.test(rawCommit) ? rawCommit : null;
  const repoUrl = (input.repoUrl?.trim() || DEFAULT_REPO_URL).replace(/\/+$/, "");
  const seen = new Set<string>();
  const collected = new Map<ReleaseGroupId, Map<string, string[]>>();

  for (const entry of input.commits) {
    const parsed = parseConventionalCommit(entry);
    if (!parsed) continue;
    const group = classifyCommit(parsed);
    if (!group) continue;
    const text = formatItemText(parsed);
    if (seen.has(text)) continue;
    seen.add(text);
    const area = resolveArea(parsed.scope, parsed.description);
    const areas = collected.get(group) ?? new Map<string, string[]>();
    const items = areas.get(area) ?? [];
    items.push(text);
    areas.set(area, items);
    collected.set(group, areas);
  }

  const groups: ReleaseNoteGroup[] = [];
  for (const id of RELEASE_GROUP_ORDER) {
    const areas = collected.get(id);
    if (!areas || areas.size === 0) continue;
    groups.push({ id, title: RELEASE_GROUP_TITLES[id], areas: orderAreas(areas) });
  }
  if (groups.length === 0) {
    groups.push({
      id: "improvement",
      title: RELEASE_GROUP_TITLES.improvement,
      areas: [{ area: FALLBACK_AREA, items: [FALLBACK_ITEM] }],
    });
  }

  return { version, prevTag, sinceCommit, manifestDigest, commit, repoUrl, groups };
}

function orderAreas(areas: Map<string, string[]>): ReleaseNoteArea[] {
  const ordered: ReleaseNoteArea[] = [];
  const used = new Set<string>();
  for (const area of AREAS) {
    const items = areas.get(area.name);
    if (items && items.length > 0) {
      ordered.push({ area: area.name, items });
      used.add(area.name);
    }
  }
  const fallback = areas.get(FALLBACK_AREA);
  if (fallback && fallback.length > 0 && !used.has(FALLBACK_AREA)) {
    ordered.push({ area: FALLBACK_AREA, items: fallback });
  }
  return ordered;
}

export function buildInstallSection(model: ReleaseNotesModel): string {
  const lines = [
    "### 镜像与校验",
    `- 镜像：\`${IMAGE_NAME}:${model.version}\`（同时更新 \`latest\`）`,
  ];
  if (model.manifestDigest) {
    lines.push(`- 多架构摘要：\`${model.manifestDigest}\``);
  }
  if (model.commit) {
    lines.push(`- 对应提交：[\`${model.commit.slice(0, 7)}\`](${model.repoUrl}/commit/${model.commit})`);
  }
  lines.push("- 架构：`linux/amd64`、`linux/arm64`、`linux/386`、`linux/arm/v7`");
  lines.push("- 升级方式：后台「版本信息」一键容器自更新，或执行 `docker compose pull && docker compose up -d`");
  if (model.prevTag) {
    lines.push(`- 完整变更对比：${model.repoUrl}/compare/${model.prevTag}...${model.version}`);
  } else if (model.sinceCommit) {
    lines.push(`- 完整变更对比：${model.repoUrl}/compare/${model.sinceCommit}...${model.commit || model.version}`);
  }
  return lines.join("\n");
}

export function formatReleaseNotesMarkdown(model: ReleaseNotesModel): string {
  const blocks: string[] = [];
  for (const group of model.groups) {
    const lines = [`## ${group.title}`, ""];
    for (const area of group.areas) {
      lines.push(`### ${area.area}`);
      for (const item of area.items) lines.push(`- ${item}`);
      lines.push("");
    }
    blocks.push(lines.join("\n").trimEnd());
  }
  blocks.push(buildInstallSection(model));
  return `${blocks.join("\n\n")}\n`;
}

export function versionTuple(tag: string): [number, number, number, number] | null {
  const core = tag.trim().replace(/^v/, "").split(/[+-]/)[0];
  const parts = core.split(".");
  if (parts.length !== 3 && parts.length !== 4) return null;
  const widths = [4, 2, 2];
  const values: number[] = [];
  for (let index = 0; index < parts.length; index += 1) {
    const part = parts[index];
    if (!/^\d+$/.test(part)) return null;
    if (index < 3 && part.length !== widths[index]) return null;
    if (index === 3 && (part.startsWith("0") || Number(part) === 0)) return null;
    values.push(Number(part));
  }
  while (values.length < 4) values.push(0);
  return [values[0], values[1], values[2], values[3]];
}

function compareTuples(a: [number, number, number, number], b: [number, number, number, number]): number {
  for (let index = 0; index < 4; index += 1) {
    if (a[index] !== b[index]) return a[index] - b[index];
  }
  return 0;
}

function runGit(args: string[]): string | null {
  const result = spawnSync("git", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (result.error || result.status !== 0) return null;
  return result.stdout ?? "";
}

/** 解析 `git log --format=%H%x1f%s%x1f%b%x1e` 输出。 */
export function parseGitLog(raw: string): RawCommit[] {
  const commits: RawCommit[] = [];
  for (const record of raw.split("\x1e")) {
    const trimmed = record.replace(/^[\r\n]+/, "");
    if (!trimmed.trim()) continue;
    const first = trimmed.indexOf("\x1f");
    if (first < 0) continue;
    const second = trimmed.indexOf("\x1f", first + 1);
    const hash = trimmed.slice(0, first).trim();
    if (!hash) continue;
    const subject = second < 0 ? trimmed.slice(first + 1) : trimmed.slice(first + 1, second);
    const body = second < 0 ? "" : trimmed.slice(second + 1);
    commits.push({ hash, subject: subject.trim(), body });
  }
  return commits;
}

/** 查找严格早于当前版本的最新日期版本 tag。 */
export function detectPreviousTag(version: string, listTags: () => string | null): string | null {
  const raw = listTags();
  if (!raw) return null;
  const currentTuple = versionTuple(version);
  if (!currentTuple) return null;
  let best: { tag: string; tuple: [number, number, number, number] } | null = null;
  for (const line of raw.split(/\r?\n/)) {
    const tag = line.trim();
    if (!tag || !DATE_TAG_PATTERN.test(tag)) continue;
    const tuple = versionTuple(tag);
    if (!tuple || compareTuples(tuple, currentTuple) >= 0) continue;
    if (!best || compareTuples(tuple, best.tuple) > 0) best = { tag, tuple };
  }
  return best?.tag ?? null;
}

function refExists(ref: string): boolean {
  return runGit(["rev-parse", "--verify", "--quiet", `${ref}^{commit}`]) !== null;
}

export function collectCommits(baseRef: string | null, maxCommits: number): RawCommit[] {
  const format = "--format=%H%x1f%s%x1f%b%x1e";
  const args = baseRef
    ? ["log", `${baseRef}..HEAD`, "--no-merges", format]
    : ["log", "--no-merges", `-n${Math.max(1, maxCommits)}`, format];
  const raw = runGit(args);
  return raw ? parseGitLog(raw) : [];
}

export interface CliOptions {
  version: string;
  prevTag: string | null;
  sinceCommit: string | null;
  manifestDigest: string | null;
  commit: string | null;
  repoUrl: string;
  output: string | null;
  maxCommits: number;
}

export function parseCliArgs(argv: string[]): CliOptions {
  const values = new Map<string, string>();
  const flags = new Set([
    "--version",
    "--prev-tag",
    "--since-commit",
    "--manifest-digest",
    "--commit",
    "--repo-url",
    "--output",
    "--max-commits",
  ]);
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (!arg.startsWith("--")) {
      throw new Error(`无法识别的参数：${arg}`);
    }
    const [name, inline] = arg.includes("=") ? [arg.slice(0, arg.indexOf("=")), arg.slice(arg.indexOf("=") + 1)] : [arg, ""];
    if (!flags.has(name)) throw new Error(`未知参数：${name}`);
    if (arg.includes("=")) {
      values.set(name, inline);
      continue;
    }
    const next = argv[index + 1];
    if (next === undefined) throw new Error(`参数 ${name} 缺少取值`);
    values.set(name, next);
    index += 1;
  }

  const version = values.get("--version")?.trim();
  if (!version) throw new Error("必须提供 --version");
  if (!DATE_TAG_PATTERN.test(version)) throw new Error(`版本号格式无效：${version}`);

  const rawDigest = values.get("--manifest-digest")?.trim();
  let manifestDigest: string | null = null;
  if (rawDigest) {
    if (!DIGEST_PATTERN.test(rawDigest)) throw new Error(`--manifest-digest 格式无效：${rawDigest}`);
    manifestDigest = rawDigest.toLowerCase();
  }

  const rawCommit = values.get("--commit")?.trim();
  let commit: string | null = null;
  if (rawCommit) {
    if (!COMMIT_SHA_PATTERN.test(rawCommit)) throw new Error(`--commit 格式无效：${rawCommit}`);
    commit = rawCommit.toLowerCase();
  }

  const rawMax = values.get("--max-commits");
  let maxCommits = DEFAULT_MAX_COMMITS;
  if (rawMax !== undefined) {
    const parsed = Number(rawMax);
    if (!Number.isInteger(parsed) || parsed < 1) throw new Error(`--max-commits 必须是正整数：${rawMax}`);
    maxCommits = parsed;
  }

  return {
    version,
    prevTag: values.get("--prev-tag")?.trim() || null,
    sinceCommit: values.get("--since-commit")?.trim() || null,
    manifestDigest,
    commit,
    repoUrl: values.get("--repo-url")?.trim() || DEFAULT_REPO_URL,
    output: values.get("--output")?.trim() || null,
    maxCommits,
  };
}

export function resolvePrevTag(options: Pick<CliOptions, "version" | "prevTag">): string | null {
  if (options.prevTag && refExists(options.prevTag)) return options.prevTag;
  return detectPreviousTag(options.version, () => runGit(["tag", "--list"]));
}

export function resolveBaseRange(options: Pick<CliOptions, "version" | "prevTag" | "sinceCommit">): {
  prevTag: string | null;
  sinceCommit: string | null;
  baseRef: string | null;
} {
  const prevTag = resolvePrevTag(options);
  if (prevTag) return { prevTag, sinceCommit: null, baseRef: prevTag };
  if (options.sinceCommit && refExists(options.sinceCommit)) {
    return { prevTag: null, sinceCommit: options.sinceCommit, baseRef: options.sinceCommit };
  }
  return { prevTag: null, sinceCommit: null, baseRef: null };
}

function main(): void {
  let options: CliOptions;
  try {
    options = parseCliArgs(process.argv.slice(2));
  } catch (error) {
    console.error(`参数错误：${error instanceof Error ? error.message : String(error)}`);
    process.exit(2);
    return;
  }

  const { prevTag, sinceCommit, baseRef } = resolveBaseRange(options);
  const commits = collectCommits(baseRef, options.maxCommits);
  const model = buildReleaseNotes({
    version: options.version,
    prevTag,
    sinceCommit,
    manifestDigest: options.manifestDigest,
    commit: options.commit,
    repoUrl: options.repoUrl,
    commits,
  });
  const markdown = formatReleaseNotesMarkdown(model);

  if (options.output) {
    mkdirSync(dirname(options.output), { recursive: true });
    writeFileSync(options.output, markdown, "utf8");
    console.log(
      `已生成 ${options.output}：版本 ${model.version}，起点 ${baseRef ?? `最近 ${options.maxCommits} 条提交`}，${model.groups.length} 个分组。`,
    );
    return;
  }
  process.stdout.write(markdown);
}

if (import.meta.main) main();
