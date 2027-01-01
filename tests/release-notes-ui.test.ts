import { describe, expect, test } from "bun:test";
import type { ReleaseNoteItem } from "../src/shared/types";
import {
  buildUpdateSummary,
  classifyReleaseArea,
  classifyReleaseGroup,
  mergeReleaseNotes,
  parseInlineMarkdown,
  parseMarkdownBlocks,
  parseSingleRelease,
  sameReleaseVersion,
  sanitizeHttpUrl,
  splitBreakingItemDetail,
} from "../src/web/utils/releaseNotes";

const REPO = "https://github.com/geekMus/subgate";

function note(version: string, notes: string, hasBreaking = false, pending = true): ReleaseNoteItem {
  return {
    version,
    title: `v${version}`,
    notes,
    url: `${REPO}/releases/tag/${version}`,
    publishedAt: "2026-12-31T00:00:00Z",
    pending,
    hasBreaking,
  };
}

describe("sanitizeHttpUrl and parseInlineMarkdown", () => {
  test("allows only http and https protocols", () => {
    const jsScheme = ["java", "script", ":alert(1)"].join("");
    const dataScheme = ["data:", "text/html,<b>x</b>"].join("");
    expect(sanitizeHttpUrl("https://example.com/a")).toBe("https://example.com/a");
    expect(sanitizeHttpUrl("http://example.com/b")).toBe("http://example.com/b");
    expect(sanitizeHttpUrl(jsScheme)).toBeNull();
    expect(sanitizeHttpUrl(dataScheme)).toBeNull();

    const tokens = parseInlineMarkdown(`[bad](${jsScheme}) and [ok](https://example.com/x)`, REPO);
    expect(tokens.some((tok) => tok.type === "link" && tok.href.startsWith("https://example.com/x"))).toBe(true);
    expect(tokens.some((tok) => tok.type === "link" && tok.href.includes("script"))).toBe(false);
    expect(tokens.some((tok) => tok.type === "text" && tok.text.includes(`[bad](${jsScheme})`))).toBe(true);
  });

  test("parses strong, code, bare urls, and issue/PR references safely", () => {
    const tokens = parseInlineMarkdown(
      "**重要**：修复 `foo` 参见 https://example.com/doc (#153) 与 #42，不误判 color:#123 与 https://a.test/#99",
      REPO,
    );
    expect(tokens[0]).toEqual({ type: "strong", tokens: [{ type: "text", text: "重要" }] });
    expect(tokens.some((tok) => tok.type === "code" && tok.text === "foo")).toBe(true);
    expect(tokens.some((tok) => tok.type === "link" && tok.text === "#153" && tok.href === `${REPO}/pull/153`)).toBe(true);
    expect(tokens.some((tok) => tok.type === "link" && tok.text === "#42" && tok.href === `${REPO}/pull/42`)).toBe(true);
    expect(tokens.some((tok) => tok.type === "link" && tok.text === "#123")).toBe(false);
    expect(tokens.some((tok) => tok.type === "link" && tok.text === "#99")).toBe(false);
  });

  test("handles fullwidth opening paren before PR number", () => {
    const tokens = parseInlineMarkdown("更新完成（#200）", REPO);
    expect(tokens).toEqual([
      { type: "text", text: "更新完成（" },
      { type: "link", text: "#200", href: `${REPO}/pull/200` },
      { type: "text", text: "）" },
    ]);
  });
});

describe("parseMarkdownBlocks", () => {
  test("parses headings, list continuations, paragraphs, and aligned tables", () => {
    const md = [
      "## ✨ 新功能",
      "### 规则管理",
      "- 第一行内容",
      "  缩进续行",
      "",
      "| 项目 | 耗时 | 说明 |",
      "| :--- | ---: | :---: |",
      "| 构建 | 12s | **更快** |",
    ].join("\n");

    const blocks = parseMarkdownBlocks(md, REPO);
    expect(blocks[0]).toEqual({ type: "heading", level: 2, text: "✨ 新功能" });
    expect(blocks[1]).toEqual({ type: "heading", level: 3, text: "规则管理" });
    expect(blocks[2].type).toBe("list");
    if (blocks[2].type === "list") {
      expect(blocks[2].items[0].text).toBe("第一行内容 缩进续行");
    }
    expect(blocks[3].type).toBe("table");
    if (blocks[3].type === "table") {
      expect(blocks[3].align).toEqual(["left", "right", "center"]);
      expect(blocks[3].rows.length).toBe(1);
      expect(blocks[3].rows[0][2]).toEqual([{ type: "strong", tokens: [{ type: "text", text: "更快" }] }]);
    }
  });
});

describe("classification and mergeReleaseNotes", () => {
  test("classifies bilingual headings and area names deterministically", () => {
    expect(classifyReleaseGroup("⚠️ 重要与破坏性变更")).toBe("breaking");
    expect(classifyReleaseGroup("Breaking Changes")).toBe("breaking");
    expect(classifyReleaseGroup("✨ 新功能")).toBe("feature");
    expect(classifyReleaseGroup("Performance Improvements")).toBe("perf");
    expect(classifyReleaseGroup("🐛 问题修复")).toBe("fix");
    expect(classifyReleaseGroup("Improvements")).toBe("improvement");
    expect(classifyReleaseGroup("Custom Note")).toBe("other");

    expect(classifyReleaseArea("订阅与聚合")).toEqual({ key: "aggregation", matched: true });
    expect(classifyReleaseArea("Backends & Exchange")).toEqual({ key: "backends", matched: true });
    expect(classifyReleaseArea("界面与交互")).toEqual({ key: "ui", matched: true });
    expect(classifyReleaseArea("未知模块")).toEqual({ key: "other", matched: false });
  });

  test("merges releases by group and area priority, deduplicates, and tracks span", () => {
    const r2 = note(
      "2026.12.31",
      [
        "## 🐛 问题修复",
        "### 界面与交互",
        "- 修复重复条目标题",
        "## ✨ 新功能",
        "### 规则管理",
        "- 支持导出预设 (#153)",
      ].join("\n"),
    );
    const r1 = note(
      "2026.12.30",
      [
        "## ⚠️ 重要与破坏性变更",
        "### 后端池与交换",
        "- 移除旧协议",
        "## 🐛 问题修复",
        "### 界面与交互",
        "- 修复重复条目标题",
        "- 修复移动端按钮高度",
      ].join("\n"),
      true,
    );

    const merged = mergeReleaseNotes([r2, r1], 5, REPO);
    expect(merged.span).toEqual({
      from: "2026.12.30",
      to: "2026.12.31",
      shownCount: 2,
      totalCount: 5,
    });
    expect(merged.hasBreaking).toBe(true);
    expect(merged.sections.map((sec) => sec.key)).toEqual(["breaking", "feature", "fix"]);
    const fixSection = merged.sections.find((sec) => sec.key === "fix");
    expect(fixSection?.count).toBe(2);
    expect(fixSection?.areas[0].items[0].version).toBe("2026.12.31");
  });

  test("parseSingleRelease handles plain unstructured markdown gracefully", () => {
    const single = parseSingleRelease(note("2026.12.29", "- 单行说明", false, false), REPO);
    expect(single.hasStructuredSections).toBe(false);
    expect(single.fallbackBlocks.length).toBe(1);
    expect(single.fallbackBlocks[0].type).toBe("list");
  });

  test("buildUpdateSummary prioritizes breaking items and respects maxItems", () => {
    const releases = [
      note(
        "2026.12.31",
        "## ✨ 新功能\n### 界面与交互\n- 新一\n- 新二\n## 🐛 问题修复\n### 规则管理\n- 修一",
      ),
      note(
        "2026.12.30",
        "## ⚠️ 重要与破坏性变更\n### 订阅与聚合\n- 破坏性一\n- 破坏性二",
        true,
      ),
    ];
    const summary = buildUpdateSummary(releases, 2, REPO, 3);
    expect(summary.breakingCount).toBe(2);
    expect(summary.totalItems).toBe(5);
    expect(summary.items.length).toBe(3);
    expect(summary.items[0].group).toBe("breaking");
    expect(summary.items[1].group).toBe("breaking");
    expect(summary.items[2].group).toBe("feature");
    expect(summary.breakingItems.map((item) => item.text)).toEqual(["破坏性一", "破坏性二"]);
    expect(summary.otherItems.map((item) => item.text)).toEqual(["新一", "新二", "修一"]);
    expect(summary.groupCounts).toEqual([
      { key: "feature", count: 2 },
      { key: "fix", count: 1 },
    ]);
  });

  test("sameReleaseVersion ignores v prefix and rejects +dev builds", () => {
    expect(sameReleaseVersion("v2026.12.31.3", "2026.12.31.3")).toBe(true);
    expect(sameReleaseVersion("2026.12.31", "2026.12.31.1")).toBe(false);
    expect(sameReleaseVersion("2026.12.31+dev", "2026.12.31")).toBe(false);
    expect(sameReleaseVersion("2026.12.31", "2026.12.31+dev")).toBe(false);
    expect(sameReleaseVersion("", "2026.12.31")).toBe(false);
  });

  test("splitBreakingItemDetail splits long parentheticals and preserves PR links", () => {
    expect(splitBreakingItemDetail("移除旧协议（不再读取 `AGG_SOURCE_ORIGINS`） (#154)")).toEqual({
      headline: "移除旧协议 (#154)",
      detail: "不再读取 `AGG_SOURCE_ORIGINS`",
    });
    expect(splitBreakingItemDetail("默认启用节点脱敏（未保存脱敏开关的新实例默认要求受保护转换）")).toEqual({
      headline: "默认启用节点脱敏",
      detail: "未保存脱敏开关的新实例默认要求受保护转换",
    });
    expect(splitBreakingItemDetail("调整参数（简短） (#12)")).toEqual({
      headline: "调整参数（简短） (#12)",
      detail: null,
    });
  });

  test("excludes standalone markdown tables from displayed item counts", () => {
    const rel = note(
      "2026.12.31",
      [
        "## ⚡ 性能改进",
        "### 更新与运维",
        "- 缓存 GitHub Releases 响应 10 分钟",
        "",
        "| 指标 | 调整前 | 调整后 |",
        "| :--- | ---: | :---: |",
        "| 查询 | 联网 | 命中缓存 |",
      ].join("\n"),
    );
    const merged = mergeReleaseNotes([rel], 1, REPO);
    expect(merged.totalItems).toBe(1);
    expect(merged.sections[0].count).toBe(1);
    expect(merged.sections[0].areas[0].itemCount).toBe(1);
    const single = parseSingleRelease(rel, REPO);
    expect(single.itemCount).toBe(1);
    const plain = parseSingleRelease(note("2026.12.29", "- 一\n- 二\n\n补充段落"), REPO);
    expect(plain.itemCount).toBe(3);
  });
});
