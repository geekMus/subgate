import type { ReleaseNoteItem } from "@shared/types";
import {
  RELEASE_AREA_ALIASES,
  RELEASE_AREA_ORDER,
  RELEASE_GROUP_ALIASES,
  RELEASE_GROUP_ORDER,
  type ReleaseAreaKey,
  type ReleaseGroupKey,
} from "../i18n/releaseNotesAliases";

export type { ReleaseAreaKey, ReleaseGroupKey };

export const DEFAULT_REPO_URL = "https://github.com/geekMus/subgate";

export type InlineToken =
  | { type: "text"; text: string }
  | { type: "strong"; tokens: InlineToken[] }
  | { type: "code"; text: string }
  | { type: "link"; text: string; href: string };

export type TableAlign = "left" | "center" | "right" | "";

export interface MarkdownTableBlock {
  type: "table";
  headers: InlineToken[][];
  align: TableAlign[];
  rows: InlineToken[][][];
}

export type MarkdownBlock =
  | { type: "heading"; level: number; text: string }
  | { type: "list"; items: { text: string; tokens: InlineToken[] }[] }
  | { type: "paragraph"; text: string; tokens: InlineToken[] }
  | MarkdownTableBlock;

export interface MergedNoteItem {
  key: string;
  text: string;
  tokens: InlineToken[];
  detailTokens?: InlineToken[];
  version: string;
  table?: MarkdownTableBlock;
  aloneTable?: boolean;
}

export interface MergedArea {
  id: string;
  key: ReleaseAreaKey;
  rawName: string;
  itemCount: number;
  items: MergedNoteItem[];
}

export interface MergedSection {
  id: string;
  key: ReleaseGroupKey;
  rawTitle: string;
  count: number;
  hasExplicitAreas: boolean;
  areas: MergedArea[];
}

export interface MergedReleaseNotes {
  span: {
    from: string | null;
    to: string | null;
    shownCount: number;
    totalCount: number;
  };
  hasBreaking: boolean;
  totalItems: number;
  sectionCount: number;
  outlineCount: number;
  sections: MergedSection[];
}

export interface ParsedSingleRelease {
  version: string;
  title: string;
  url: string;
  publishedAt: string | null;
  pending: boolean;
  hasBreaking: boolean;
  hasStructuredSections: boolean;
  itemCount: number;
  sections: MergedSection[];
  fallbackBlocks: MarkdownBlock[];
}

export interface UpdateSummaryItem {
  group: ReleaseGroupKey;
  area: ReleaseAreaKey;
  text: string;
  tokens: InlineToken[];
  detailTokens?: InlineToken[];
  version: string;
}

export interface UpdateSummaryGroupCount {
  key: Exclude<ReleaseGroupKey, "breaking">;
  count: number;
}

export interface UpdateSummary {
  fromVersion: string | null;
  toVersion: string | null;
  shownCount: number;
  totalCount: number;
  breakingCount: number;
  totalItems: number;
  items: UpdateSummaryItem[];
  allItems: UpdateSummaryItem[];
  breakingItems: UpdateSummaryItem[];
  otherItems: UpdateSummaryItem[];
  groupCounts: UpdateSummaryGroupCount[];
}

export function sanitizeHttpUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === "https:" || parsed.protocol === "http:") {
      return parsed.href;
    }
    return null;
  } catch {
    return null;
  }
}

export function normalizeRepoUrl(raw?: string | null): string {
  const safe = raw ? sanitizeHttpUrl(raw) : null;
  if (!safe) return DEFAULT_REPO_URL;
  return safe.replace(/\/+$/, "");
}

/** 判断两个发布版本号是否指向同一正式版本（开发构建 `+dev` 永不视为当前正式版）。 */
export function sameReleaseVersion(a?: string | null, b?: string | null): boolean {
  const left = (a ?? "").trim();
  const right = (b ?? "").trim();
  if (!left || !right) return false;
  if (left.endsWith("+dev") || right.endsWith("+dev")) return false;
  return left.replace(/^v/i, "") === right.replace(/^v/i, "");
}

/** 将破坏性变更条目的末尾全角括号长说明拆分为「主标题 + 补充说明」，保留末尾 PR 引用。 */
export function splitBreakingItemDetail(text: string): { headline: string; detail: string | null } {
  const trimmed = text.trim();
  if (!trimmed) return { headline: trimmed, detail: null };
  let body = trimmed;
  let prRef = "";
  const prMatch = /(\s*(?:\(#\d+\)|（#\d+）))\s*$/.exec(body);
  if (prMatch) {
    prRef = prMatch[1] ?? "";
    body = body.slice(0, prMatch.index).trimEnd();
  }
  if (!body.endsWith("）")) {
    return { headline: trimmed, detail: null };
  }
  let depth = 0;
  let openIdx = -1;
  for (let i = body.length - 1; i >= 0; i -= 1) {
    const ch = body[i];
    if (ch === "）") depth += 1;
    else if (ch === "（") {
      depth -= 1;
      if (depth === 0) {
        openIdx = i;
        break;
      }
    }
  }
  if (openIdx <= 0) return { headline: trimmed, detail: null };
  const headlineBase = body.slice(0, openIdx).trim();
  const detail = body.slice(openIdx + 1, body.length - 1).trim();
  if (!headlineBase || Array.from(detail).length < 8) {
    return { headline: trimmed, detail: null };
  }
  return {
    headline: prRef ? `${headlineBase}${prRef}` : headlineBase,
    detail,
  };
}

function countDisplayItems(items: readonly MergedNoteItem[]): number {
  const nonTable = items.filter((item) => !item.aloneTable).length;
  return nonTable > 0 ? nonTable : items.length;
}

function normalizeHeadingKey(raw: string): string {
  return raw
    .trim()
    .replace(/#+$/, "")
    .replace(/[\p{Extended_Pictographic}\uFE0F\u200D]/gu, "")
    .replace(/[:\uFF1A]$/, "")
    .replace(/\s+/g, " ")
    .trim()
    .toLowerCase();
}

export function classifyReleaseGroup(heading: string): ReleaseGroupKey {
  const normalized = normalizeHeadingKey(heading);
  if (!normalized) return "other";
  for (const key of RELEASE_GROUP_ORDER) {
    if (key === "other") continue;
    if (RELEASE_GROUP_ALIASES[key].some((alias) => alias.toLowerCase() === normalized)) {
      return key;
    }
  }
  return "other";
}

export function classifyReleaseArea(heading: string): { key: ReleaseAreaKey; matched: boolean } {
  const normalized = normalizeHeadingKey(heading);
  if (!normalized) return { key: "other", matched: false };
  for (const key of RELEASE_AREA_ORDER) {
    if (key === "other") continue;
    if (RELEASE_AREA_ALIASES[key].some((alias) => alias.toLowerCase() === normalized)) {
      return { key, matched: true };
    }
  }
  return { key: "other", matched: false };
}

function trimTrailingPunctuation(url: string): { url: string; trailing: string } {
  let clean = url;
  let trailing = "";
  while (clean.length > 0 && /[.,;:!?)]$/.test(clean)) {
    const last = clean[clean.length - 1];
    if (last === ")") {
      const opens = (clean.match(/\(/g) ?? []).length;
      const closes = (clean.match(/\)/g) ?? []).length;
      if (closes <= opens) break;
    }
    clean = clean.slice(0, -1);
    trailing = last + trailing;
  }
  return { url: clean, trailing };
}

function pushText(tokens: InlineToken[], text: string): void {
  if (!text) return;
  const last = tokens[tokens.length - 1];
  if (last && last.type === "text") {
    last.text += text;
  } else {
    tokens.push({ type: "text", text });
  }
}

const INLINE_PATTERN_SOURCE =
  "\\*\\*([\\s\\S]+?)\\*\\*|`([^`]+)`|\\[([^\\]]+)\\]\\(([^)\\s]+)\\)|(https?:\\/\\/[^\\s<>\\)\\]]+)|(^|[\\s(\\uFF08\\[])#(\\d+)\\b";

export function parseInlineMarkdown(text: string, repoUrl?: string | null): InlineToken[] {
  const input = String(text ?? "");
  if (!input) return [];
  const baseRepo = normalizeRepoUrl(repoUrl);
  const tokens: InlineToken[] = [];
  // 每次调用独立创建带 g 标志的正则，避免递归解析 **strong** 时覆盖外层 lastIndex 导致死循环。
  const pattern = new RegExp(INLINE_PATTERN_SOURCE, "g");
  let cursor = 0;

  let match: RegExpExecArray | null;
  while ((match = pattern.exec(input)) !== null) {
    if (match.index > cursor) {
      pushText(tokens, input.slice(cursor, match.index));
    }
    if (match[1] !== undefined) {
      tokens.push({ type: "strong", tokens: parseInlineMarkdown(match[1], baseRepo) });
    } else if (match[2] !== undefined) {
      tokens.push({ type: "code", text: match[2] });
    } else if (match[3] !== undefined && match[4] !== undefined) {
      const safe = sanitizeHttpUrl(match[4]);
      if (safe) {
        tokens.push({ type: "link", text: match[3], href: safe });
      } else {
        pushText(tokens, match[0]);
      }
    } else if (match[5] !== undefined) {
      const { url, trailing } = trimTrailingPunctuation(match[5]);
      const safe = sanitizeHttpUrl(url);
      if (safe) {
        tokens.push({ type: "link", text: url, href: safe });
      } else {
        pushText(tokens, url);
      }
      if (trailing) pushText(tokens, trailing);
    } else if (match[7] !== undefined) {
      const prefix = match[6] ?? "";
      if (prefix) pushText(tokens, prefix);
      const id = match[7];
      tokens.push({ type: "link", text: `#${id}`, href: `${baseRepo}/pull/${id}` });
    }
    cursor = pattern.lastIndex;
  }

  if (cursor < input.length) {
    pushText(tokens, input.slice(cursor));
  }
  return tokens;
}

function splitTableCells(line: string): string[] {
  const trimmed = line.trim();
  const cells: string[] = [];
  let current = "";
  for (let i = 0; i < trimmed.length; i += 1) {
    if (trimmed[i] === "\\" && trimmed[i + 1] === "|") {
      current += trimmed[i + 1];
      i += 1;
    } else if (trimmed[i] !== "|") {
      current += trimmed[i];
    } else if (i > 0) {
      cells.push(current.trim());
      current = "";
    }
  }
  if (current.trim() || !trimmed.endsWith("|") || trimmed.endsWith("\\|")) {
    cells.push(current.trim());
  }
  return cells;
}

function parseTableAt(
  lines: string[],
  startIndex: number,
  repoUrl: string,
): { block: MarkdownTableBlock; raw: string; end: number } | null {
  const headerLine = lines[startIndex];
  const delimLine = lines[startIndex + 1];
  if (
    headerLine === undefined ||
    delimLine === undefined ||
    !headerLine.includes("|") ||
    !delimLine.includes("|")
  ) {
    return null;
  }
  const headerCells = splitTableCells(headerLine);
  const marks = splitTableCells(delimLine);
  if (
    headerCells.length === 0 ||
    headerCells.length !== marks.length ||
    !marks.every((cell) => /^:?-+:?$/.test(cell))
  ) {
    return null;
  }
  const align: TableAlign[] = marks.map((mark) => {
    if (mark.endsWith(":")) return mark.startsWith(":") ? "center" : "right";
    if (mark.startsWith(":")) return "left";
    return "";
  });
  const rows: InlineToken[][][] = [];
  let end = startIndex + 2;
  for (; end < lines.length; end += 1) {
    const line = lines[end];
    if (line === undefined || !line.trim() || /^\s{0,3}(#{1,6}\s|[-*+]\s|>|```|~~~)/.test(line)) {
      break;
    }
    const cells = splitTableCells(line).slice(0, headerCells.length);
    while (cells.length < headerCells.length) cells.push("");
    rows.push(cells.map((cell) => parseInlineMarkdown(cell, repoUrl)));
  }
  return {
    block: {
      type: "table",
      headers: headerCells.map((cell) => parseInlineMarkdown(cell, repoUrl)),
      align,
      rows,
    },
    raw: lines.slice(startIndex, end).join("\n"),
    end,
  };
}

const HEADING_RE = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const LIST_ITEM_RE = /^\s*[-*+]\s+(.*)$/;

export function parseMarkdownBlocks(md: string, repoUrl?: string | null): MarkdownBlock[] {
  const baseRepo = normalizeRepoUrl(repoUrl);
  const lines = String(md ?? "").replace(/\r\n/g, "\n").replace(/\r/g, "\n").split("\n");
  const blocks: MarkdownBlock[] = [];
  let currentList: { text: string; tokens: InlineToken[] }[] | null = null;

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (line === undefined) continue;
    const headingMatch = HEADING_RE.exec(line);
    const listMatch = LIST_ITEM_RE.exec(line);
    if (headingMatch) {
      const hashes = headingMatch[1] ?? "";
      const rawText = headingMatch[2] ?? "";
      currentList = null;
      blocks.push({
        type: "heading",
        level: hashes.length,
        text: rawText.trim(),
      });
      continue;
    }
    if (listMatch) {
      if (!currentList) {
        currentList = [];
        blocks.push({ type: "list", items: currentList });
      }
      const itemText = (listMatch[1] ?? "").trim();
      currentList.push({ text: itemText, tokens: parseInlineMarkdown(itemText, baseRepo) });
      continue;
    }
    if (!line.trim()) {
      currentList = null;
      continue;
    }
    if (currentList && currentList.length > 0 && /^\s{2,}\S/.test(line)) {
      const prev = currentList[currentList.length - 1];
      if (prev) {
        prev.text = `${prev.text} ${line.trim()}`.trim();
        prev.tokens = parseInlineMarkdown(prev.text, baseRepo);
      }
      continue;
    }
    const table = parseTableAt(lines, i, baseRepo);
    if (table) {
      currentList = null;
      blocks.push(table.block);
      i = table.end - 1;
      continue;
    }
    currentList = null;
    const text = line.trim();
    blocks.push({ type: "paragraph", text, tokens: parseInlineMarkdown(text, baseRepo) });
  }

  return blocks;
}

interface AreaAccumulator {
  key: ReleaseAreaKey;
  rawName: string;
  explicit: boolean;
  items: MergedNoteItem[];
}

interface SectionAccumulator {
  key: ReleaseGroupKey;
  rawTitle: string;
  areas: Map<string, AreaAccumulator>;
  seen: Set<string>;
}

function areaOrderIndex(key: ReleaseAreaKey): number {
  const index = RELEASE_AREA_ORDER.indexOf(key);
  return index < 0 ? RELEASE_AREA_ORDER.length : index;
}

function groupOrderIndex(key: ReleaseGroupKey): number {
  const index = RELEASE_GROUP_ORDER.indexOf(key);
  return index < 0 ? RELEASE_GROUP_ORDER.length : index;
}

function collectReleasesIntoSections(
  releases: readonly ReleaseNoteItem[],
  repoUrl: string,
  prefixId: string,
): { sections: MergedSection[]; totalItems: number; outlineCount: number } {
  const sectionsMap = new Map<string, SectionAccumulator>();

  const getSection = (key: ReleaseGroupKey, rawTitle: string): SectionAccumulator => {
    const mapKey = key === "other" ? `other:${normalizeHeadingKey(rawTitle) || "default"}` : key;
    const existing = sectionsMap.get(mapKey);
    if (existing) return existing;
    const created: SectionAccumulator = {
      key,
      rawTitle,
      areas: new Map(),
      seen: new Set(),
    };
    sectionsMap.set(mapKey, created);
    return created;
  };

  for (const release of releases) {
    const blocks = parseMarkdownBlocks(release.notes, repoUrl);
    let currentSection: SectionAccumulator | null = null;
    let currentArea: { key: ReleaseAreaKey; rawName: string; explicit: boolean } = {
      key: "other",
      rawName: "",
      explicit: false,
    };
    let lastParagraphItem: MergedNoteItem | null = null;

    const addItem = (
      text: string,
      tokens: InlineToken[],
      table?: MarkdownTableBlock,
      aloneTable?: boolean,
    ): MergedNoteItem | null => {
      const section = currentSection ?? getSection("other", "");
      const dedupeKey = text.replace(/\s+/g, " ").trim();
      if (!dedupeKey || section.seen.has(dedupeKey)) {
        return null;
      }
      section.seen.add(dedupeKey);
      const areaMapKey =
        currentArea.key === "other" && currentArea.rawName
          ? `other:${normalizeHeadingKey(currentArea.rawName)}`
          : currentArea.key;
      let areaAcc = section.areas.get(areaMapKey);
      if (!areaAcc) {
        areaAcc = {
          key: currentArea.key,
          rawName: currentArea.rawName,
          explicit: currentArea.explicit,
          items: [],
        };
        section.areas.set(areaMapKey, areaAcc);
      }
      let resolvedTokens = tokens;
      let detailTokens: InlineToken[] | undefined;
      if (section.key === "breaking" && !aloneTable) {
        const split = splitBreakingItemDetail(dedupeKey);
        if (split.detail) {
          resolvedTokens = parseInlineMarkdown(split.headline, repoUrl);
          detailTokens = parseInlineMarkdown(split.detail, repoUrl);
        }
      }
      const item: MergedNoteItem = {
        key: `${release.version}:${section.areas.size}:${areaAcc.items.length}:${dedupeKey.slice(0, 24)}`,
        text: dedupeKey,
        tokens: resolvedTokens,
        detailTokens,
        version: release.version,
        table,
        aloneTable,
      };
      areaAcc.items.push(item);
      return item;
    };

    for (const block of blocks) {
      if (block.type === "heading") {
        lastParagraphItem = null;
        if (block.level <= 2) {
          const groupKey = classifyReleaseGroup(block.text);
          currentSection = getSection(groupKey, block.text);
          currentArea = { key: "other", rawName: "", explicit: false };
        } else {
          const { key: areaKey, matched } = classifyReleaseArea(block.text);
          currentArea = {
            key: areaKey,
            rawName: matched ? "" : block.text,
            explicit: true,
          };
        }
        continue;
      }
      if (block.type === "list") {
        lastParagraphItem = null;
        for (const li of block.items) {
          addItem(li.text, li.tokens);
        }
        continue;
      }
      if (block.type === "paragraph") {
        lastParagraphItem = addItem(block.text, block.tokens);
        continue;
      }
      if (block.type === "table") {
        if (lastParagraphItem && !lastParagraphItem.table) {
          lastParagraphItem.table = block;
        } else {
          const signature = block.headers
            .map((cell) => cell.map((tok) => (tok.type === "text" || tok.type === "code" || tok.type === "link" ? tok.text : "")).join(""))
            .join("|");
          addItem(`[table:${signature}:${block.rows.length}]`, [], block, true);
        }
        lastParagraphItem = null;
      }
    }
  }

  const orderedSections = [...sectionsMap.values()]
    .filter((section) => [...section.areas.values()].some((area) => area.items.length > 0))
    .sort((a, b) => groupOrderIndex(a.key) - groupOrderIndex(b.key));

  let totalItems = 0;
  let outlineCount = 0;
  const sections: MergedSection[] = orderedSections.map((section, secIndex) => {
    const orderedAreas = [...section.areas.values()]
      .filter((area) => area.items.length > 0)
      .sort((a, b) => areaOrderIndex(a.key) - areaOrderIndex(b.key));
    const hasExplicitAreas = orderedAreas.some((area) => area.explicit);
    const mappedAreas: MergedArea[] = orderedAreas.map((area, areaIndex) => ({
      id: `${prefixId}-sec-${secIndex}-${section.key}-area-${areaIndex}-${area.key}`,
      key: area.key,
      rawName: area.rawName,
      itemCount: countDisplayItems(area.items),
      items: area.items,
    }));
    const count = mappedAreas.reduce((sum, area) => sum + area.itemCount, 0);
    totalItems += count;
    outlineCount += 1 + (hasExplicitAreas ? mappedAreas.length : 0);
    const sectionId = `${prefixId}-sec-${secIndex}-${section.key}`;
    return {
      id: sectionId,
      key: section.key,
      rawTitle: section.rawTitle,
      count,
      hasExplicitAreas,
      areas: mappedAreas,
    };
  });

  return { sections, totalItems, outlineCount };
}

export function mergeReleaseNotes(
  releases: readonly ReleaseNoteItem[],
  total?: number,
  repoUrl?: string | null,
): MergedReleaseNotes {
  const baseRepo = normalizeRepoUrl(repoUrl);
  const { sections, totalItems, outlineCount } = collectReleasesIntoSections(
    releases,
    baseRepo,
    "rn-merged",
  );
  const newest = releases[0]?.version ?? null;
  const oldest = releases[releases.length - 1]?.version ?? null;
  const hasBreaking =
    releases.some((item) => item.hasBreaking) ||
    sections.some((section) => section.key === "breaking" && section.count > 0);
  const shownCount = releases.length;
  const totalCount = Math.max(shownCount, total ?? shownCount);

  return {
    span: {
      from: oldest,
      to: newest,
      shownCount,
      totalCount,
    },
    hasBreaking,
    totalItems,
    sectionCount: sections.length,
    outlineCount,
    sections,
  };
}

export function parseSingleRelease(
  release: ReleaseNoteItem,
  repoUrl?: string | null,
): ParsedSingleRelease {
  const baseRepo = normalizeRepoUrl(repoUrl);
  const blocks = parseMarkdownBlocks(release.notes, baseRepo);
  const hasGroupHeading = blocks.some((block) => block.type === "heading" && block.level <= 2);
  if (hasGroupHeading) {
    const { sections, totalItems } = collectReleasesIntoSections([release], baseRepo, `rn-v-${release.version}`);
    return {
      version: release.version,
      title: release.title,
      url: sanitizeHttpUrl(release.url) ?? "",
      publishedAt: release.publishedAt,
      pending: release.pending,
      hasBreaking: release.hasBreaking || sections.some((section) => section.key === "breaking"),
      hasStructuredSections: sections.length > 0,
      itemCount: totalItems,
      sections,
      fallbackBlocks: [],
    };
  }
  const fallbackCount = blocks.reduce(
    (sum, block) => sum + (block.type === "list" ? block.items.length : block.type === "paragraph" ? 1 : 0),
    0,
  );
  return {
    version: release.version,
    title: release.title,
    url: sanitizeHttpUrl(release.url) ?? "",
    publishedAt: release.publishedAt,
    pending: release.pending,
    hasBreaking: release.hasBreaking,
    hasStructuredSections: false,
    itemCount: fallbackCount,
    sections: [],
    fallbackBlocks: blocks,
  };
}

export function buildUpdateSummary(
  releases: readonly ReleaseNoteItem[],
  total?: number,
  repoUrl?: string | null,
  maxItems = 5,
): UpdateSummary {
  const merged = mergeReleaseNotes(releases, total, repoUrl);
  const allItems: UpdateSummaryItem[] = [];
  for (const section of merged.sections) {
    for (const area of section.areas) {
      for (const item of area.items) {
        if (item.aloneTable) continue;
        allItems.push({
          group: section.key,
          area: area.key,
          text: item.text,
          tokens: item.tokens,
          detailTokens: item.detailTokens,
          version: item.version,
        });
      }
    }
  }
  const breakingItems = allItems.filter((item) => item.group === "breaking");
  const otherItems = allItems.filter((item) => item.group !== "breaking");
  const groupCounts: UpdateSummaryGroupCount[] = [];
  for (const key of RELEASE_GROUP_ORDER) {
    if (key === "breaking") continue;
    const count = otherItems.filter((item) => item.group === key).length;
    if (count > 0) groupCounts.push({ key, count });
  }
  const limit = Math.max(1, maxItems);
  return {
    fromVersion: merged.span.from,
    toVersion: merged.span.to,
    shownCount: merged.span.shownCount,
    totalCount: merged.span.totalCount,
    breakingCount: breakingItems.length,
    totalItems: allItems.length,
    items: allItems.slice(0, limit),
    allItems,
    breakingItems,
    otherItems,
    groupCounts,
  };
}
