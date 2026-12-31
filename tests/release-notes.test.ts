import { describe, expect, test } from "bun:test";
import {
  AREAS,
  DEFAULT_REPO_URL,
  FALLBACK_AREA,
  FALLBACK_ITEM,
  IMAGE_NAME,
  buildInstallSection,
  buildReleaseNotes,
  classifyCommit,
  detectPreviousTag,
  extractBreakingNote,
  formatReleaseNotesMarkdown,
  parseCliArgs,
  parseConventionalCommit,
  parseGitLog,
  resolveArea,
  versionTuple,
  type RawCommit,
} from "../scripts/generate-release-notes";

const commit = (subject: string, body = "", hash = "h1"): RawCommit => ({ hash, subject, body });

describe("parseConventionalCommit", () => {
  test("解析 type、scope、描述并保留 PR 编号", () => {
    const parsed = parseConventionalCommit(commit("feat(rules): 新增规则校验弹窗 (#12)"));
    expect(parsed).not.toBeNull();
    expect(parsed!.type).toBe("feat");
    expect(parsed!.scope).toBe("rules");
    expect(parsed!.description).toBe("新增规则校验弹窗 (#12)");
    expect(parsed!.breaking).toBe(false);
    expect(parsed!.breakingNote).toBeNull();
  });

  test("无 scope 时 scope 为空", () => {
    const parsed = parseConventionalCommit(commit("fix: 修复空指针"));
    expect(parsed!.scope).toBeNull();
    expect(parsed!.description).toBe("修复空指针");
  });

  test("识别 subject 中的 ! 破坏性标记", () => {
    const withScope = parseConventionalCommit(commit("refactor(api)!: 移除旧接口"));
    expect(withScope!.breaking).toBe(true);
    const withoutScope = parseConventionalCommit(commit("chore!: 调整构建"));
    expect(withoutScope!.breaking).toBe(true);
    expect(classifyCommit(withoutScope!)).toBe("breaking");
  });

  test("识别 body 中的 BREAKING CHANGE 并忽略大小写", () => {
    const parsed = parseConventionalCommit(
      commit("fix(backend): 调整协议", "breaking change: 客户端需升级\n\n补充说明"),
    );
    expect(parsed!.breaking).toBe(true);
    expect(parsed!.breakingNote).toBe("客户端需升级");
  });

  test("非 Conventional Commit 返回 null", () => {
    expect(parseConventionalCommit(commit("随手改点东西"))).toBeNull();
    expect(parseConventionalCommit(commit(""))).toBeNull();
    expect(parseConventionalCommit(commit("feat:   "))).toBeNull();
  });
});

describe("extractBreakingNote", () => {
  test("同一行说明优先", () => {
    expect(extractBreakingNote("正文\nBREAKING CHANGE: 数据库需迁移")).toBe("数据库需迁移");
  });

  test("同一行为空时取下一非空行并去掉列表符号", () => {
    expect(extractBreakingNote("BREAKING-CHANGE:\n\n- 必须重新登录")).toBe("必须重新登录");
  });

  test("没有说明时返回 null", () => {
    expect(extractBreakingNote("普通正文")).toBeNull();
    expect(extractBreakingNote("BREAKING CHANGE:")).toBeNull();
  });
});

describe("resolveArea", () => {
  test("按顺序命中首个已知模块", () => {
    expect(resolveArea("rules")).toBe("规则管理");
    expect(resolveArea("aggregation")).toBe("订阅与聚合");
    expect(resolveArea("self-update")).toBe("更新与运维");
    expect(resolveArea("web")).toBe("界面与交互");
  });

  test("多 scope 取首个命中的非泛化模块", () => {
    expect(resolveArea("unknown,exchange")).toBe("后端池与交换");
    expect(resolveArea("misc/rules")).toBe("规则管理");
    expect(resolveArea("ui/rules")).toBe("界面与交互");
    expect(resolveArea("public-config")).toBe("规则管理");
    expect(resolveArea("public")).toBe("公开服务与短链");
  });

  test("未命中或空 scope 且无关键词时归入其他", () => {
    expect(resolveArea(null)).toBe(FALLBACK_AREA);
    expect(resolveArea("")).toBe(FALLBACK_AREA);
    expect(resolveArea("something-else")).toBe(FALLBACK_AREA);
    expect(resolveArea(null, "普通调整")).toBe(FALLBACK_AREA);
  });

  test("scope 缺失或未命中时按描述关键词兜底分类", () => {
    expect(resolveArea(null, "默认启用节点脱敏")).toBe("安全防护与脱敏");
    expect(resolveArea(null, "恢复 OpenClash 规则输出")).toBe("规则管理");
    expect(resolveArea("misc", "优化自更新缓存回滚流程")).toBe("更新与运维");
    expect(resolveArea(null, "调整弹窗按钮间距")).toBe("界面与交互");
    expect(resolveArea("rules", "优化弹窗按钮间距")).toBe("规则管理");
  });

  test("模块顺序与需求一致", () => {
    expect(AREAS.map((area) => area.name)).toEqual([
      "订阅与聚合",
      "规则管理",
      "后端池与交换",
      "公开服务与短链",
      "安全防护与脱敏",
      "网络与代理",
      "更新与运维",
      "界面与交互",
    ]);
  });
});

describe("classifyCommit", () => {
  test("按类型映射分组", () => {
    expect(classifyCommit(parseConventionalCommit(commit("feat: a"))!)).toBe("feature");
    expect(classifyCommit(parseConventionalCommit(commit("perf: a"))!)).toBe("perf");
    expect(classifyCommit(parseConventionalCommit(commit("fix: a"))!)).toBe("fix");
    expect(classifyCommit(parseConventionalCommit(commit("refactor: a"))!)).toBe("improvement");
    expect(classifyCommit(parseConventionalCommit(commit("style: a"))!)).toBe("improvement");
  });

  test("纯内部提交被过滤，除破坏性变更外", () => {
    for (const type of ["chore", "ci", "build", "test", "docs"]) {
      expect(classifyCommit(parseConventionalCommit(commit(`${type}: 内部调整`))!)).toBeNull();
    }
    expect(classifyCommit(parseConventionalCommit(commit("docs!: 重写部署文档"))!)).toBe("breaking");
    expect(classifyCommit(parseConventionalCommit(commit("revert: 回滚"))!)).toBeNull();
  });
});

describe("buildReleaseNotes", () => {
  test("按分组与模块顺序输出，并过滤内部提交", () => {
    const model = buildReleaseNotes({
      version: "2026.12.31",
      prevTag: "2026.12.30",
      commits: [
        commit("feat(rules): 新增规则校验弹窗 (#12)", "", "a"),
        commit("fix(backend): 修复后端池探活超时 (#13)", "", "b"),
        commit("refactor(web): 统一弹窗间距 (#14)", "", "c"),
        commit("chore(ci): 调整缓存策略", "", "d"),
        commit("perf(exchange): 减少交换探测开销 (#15)", "", "e"),
        commit("docs: 更新说明", "", "f"),
      ],
    });
    expect(model.groups.map((group) => group.id)).toEqual(["feature", "perf", "fix", "improvement"]);
    expect(model.groups[0].areas).toEqual([
      { area: "规则管理", items: ["新增规则校验弹窗 (#12)"] },
    ]);
    expect(model.groups[1].areas[0].area).toBe("后端池与交换");
    expect(model.groups[3].areas[0].area).toBe("界面与交互");
    expect(model.groups).toHaveLength(4);
  });

  test("全部为内部提交时输出保底内容", () => {
    const model = buildReleaseNotes({
      version: "2026.12.31",
      commits: [commit("chore: 调整"), commit("ci: 调整"), commit("docs: 调整")],
    });
    expect(model.groups).toEqual([
      { id: "improvement", title: "🛠️ 优化与改进", areas: [{ area: FALLBACK_AREA, items: [FALLBACK_ITEM] }] },
    ]);
  });

  test("相同清洗文案去重并保留首次出现", () => {
    const model = buildReleaseNotes({
      version: "2026.12.31",
      commits: [
        commit("feat(rules): 新增校验 (#1)", "", "a"),
        commit("feat(rules): 新增校验 (#1)", "", "b"),
      ],
    });
    expect(model.groups[0].areas[0].items).toEqual(["新增校验 (#1)"]);
  });

  test("破坏性变更单独成组并附加说明", () => {
    const model = buildReleaseNotes({
      version: "2026.12.31",
      commits: [
        commit("feat(exchange)!: 移除旧协议 (#20)", "BREAKING CHANGE: 旧协议已彻底移除", "a"),
        commit("chore(ci): 内部调整", "", "b"),
      ],
    });
    expect(model.groups).toHaveLength(1);
    expect(model.groups[0].id).toBe("breaking");
    expect(model.groups[0].title).toBe("⚠️ 重要与破坏性变更");
    expect(model.groups[0].areas).toEqual([
      { area: "后端池与交换", items: ["移除旧协议 (#20)（旧协议已彻底移除）"] },
    ]);
  });

  test("说明与 subject 重复时不再补充", () => {
    const model = buildReleaseNotes({
      version: "2026.12.31",
      commits: [commit("feat(rules)!: 移除旧接口", "BREAKING CHANGE: 移除旧接口")],
    });
    expect(model.groups[0].areas[0].items).toEqual(["移除旧接口"]);
  });

  test("repoUrl 默认值与尾部斜杠归一化", () => {
    const plain = buildReleaseNotes({ version: "2026.12.31", commits: [] });
    expect(plain.repoUrl).toBe(DEFAULT_REPO_URL);
    const trimmed = buildReleaseNotes({ version: "2026.12.31", repoUrl: "https://example.com/repo/", commits: [] });
    expect(trimmed.repoUrl).toBe("https://example.com/repo");
  });
});

describe("formatReleaseNotesMarkdown", () => {
  test("完整输出包含分组、模块、条目与安装区块", () => {
    const model = buildReleaseNotes({
      version: "2026.12.31.2",
      prevTag: "2026.12.30",
      commits: [
        commit("feat(rules): 新增规则校验弹窗 (#12)", "", "a"),
        commit("fix(backend): 修复探活超时 (#13)", "", "b"),
      ],
    });
    const markdown = formatReleaseNotesMarkdown(model);
    expect(markdown).toBe(
      [
        "## ✨ 新功能",
        "",
        "### 规则管理",
        "- 新增规则校验弹窗 (#12)",
        "",
        "## 🐛 问题修复",
        "",
        "### 后端池与交换",
        "- 修复探活超时 (#13)",
        "",
        "### 镜像与校验",
        "- 镜像：`ghcr.io/geekmus/subgate:2026.12.31.2`（同时更新 `latest`）",
        "- 架构：`linux/amd64`、`linux/arm64`、`linux/386`、`linux/arm/v7`",
        "- 升级方式：后台「版本信息」一键容器自更新，或执行 `docker compose pull && docker compose up -d`",
        "- 完整变更对比：https://github.com/geekMus/subgate/compare/2026.12.30...2026.12.31.2",
        "",
      ].join("\n"),
    );
  });

  test("保底分组也能生成完整 Markdown", () => {
    const markdown = formatReleaseNotesMarkdown(
      buildReleaseNotes({ version: "2026.12.31", commits: [commit("chore: 调整")] }),
    );
    expect(markdown).toStartWith("## 🛠️ 优化与改进\n\n### 其他\n- 常规维护与稳定性改进。");
  });

  test("镜像与校验区块支持摘要、提交链接、prevTag 与 sinceCommit 对比", () => {
    const digest = `sha256:${"a".repeat(64)}`;
    const sha = "1234567abcdef1234567abcdef1234567abcdef1";
    const base = {
      version: "2026.12.31",
      sinceCommit: null,
      manifestDigest: null,
      commit: null,
      repoUrl: DEFAULT_REPO_URL,
      groups: [],
    };
    const withoutPrev = buildInstallSection({ ...base, prevTag: null });
    expect(withoutPrev.split("\n")).toHaveLength(4);
    expect(withoutPrev).toContain("### 镜像与校验");
    expect(withoutPrev).toContain(`- 镜像：\`${IMAGE_NAME}:2026.12.31\`（同时更新 \`latest\`）`);
    const withPrev = buildInstallSection({
      ...base,
      prevTag: "v2026.12.30",
      manifestDigest: digest,
      commit: sha,
    });
    expect(withPrev).toContain(`- 多架构摘要：\`${digest}\``);
    expect(withPrev).toContain(`- 对应提交：[\`1234567\`](${DEFAULT_REPO_URL}/commit/${sha})`);
    expect(withPrev).toContain(
      "- 完整变更对比：https://github.com/geekMus/subgate/compare/v2026.12.30...2026.12.31",
    );
    const withSince = buildInstallSection({
      ...base,
      prevTag: null,
      sinceCommit: "deadbeef",
      commit: sha,
    });
    expect(withSince).toContain(
      `- 完整变更对比：https://github.com/geekMus/subgate/compare/deadbeef...${sha}`,
    );
  });
});

describe("git 采集辅助函数", () => {
  test("parseGitLog 拆分记录、subject 与 body", () => {
    const raw = "abc\x1ffeat(rules): 新增 (#1)\x1f详细说明\n第二行\x1e\ndef\x1ffix: 修复\x1f\x1e";
    const commits = parseGitLog(raw);
    expect(commits).toHaveLength(2);
    expect(commits[0]).toEqual({ hash: "abc", subject: "feat(rules): 新增 (#1)", body: "详细说明\n第二行" });
    expect(commits[1]).toEqual({ hash: "def", subject: "fix: 修复", body: "" });
  });

  test("detectPreviousTag 只接受严格早于当前版本的日期版本", () => {
    const tags = ["main", "latest", "v2026.12.20", "2026.12.30", "2026.12.31", "2026.12.31.2", "2026.12.31.5", "2026.9.99"];
    const prev = detectPreviousTag("2026.12.31.2", () => tags.join("\n"));
    expect(prev).toBe("2026.12.31");
    expect(detectPreviousTag("2026.12.30", () => "2026.12.31\n2026.12.30")).toBeNull();
    expect(detectPreviousTag("2026.12.31.2", () => "")).toBeNull();
    expect(detectPreviousTag("2026.12.31.2", () => null)).toBeNull();
  });

  test("versionTuple 校验日期版本格式", () => {
    expect(versionTuple("v2026.12.31.2")).toEqual([2026, 12, 31, 2]);
    expect(versionTuple("2026.12.31")).toEqual([2026, 12, 31, 0]);
    expect(versionTuple("2026.12.31+dev")).toEqual([2026, 12, 31, 0]);
    expect(versionTuple("2026.12.31.0")).toBeNull();
    expect(versionTuple("main")).toBeNull();
  });

  test("parseCliArgs 校验版本号、提交上限、摘要与提交 SHA", () => {
    const digest = `SHA256:${"B".repeat(64)}`;
    const options = parseCliArgs([
      "--version",
      "2026.12.31",
      "--prev-tag",
      "2026.12.30",
      "--since-commit",
      "43fcfc8",
      "--manifest-digest",
      digest,
      "--commit",
      "ABCDEF1234567",
      "--max-commits",
      "5",
    ]);
    expect(options.version).toBe("2026.12.31");
    expect(options.prevTag).toBe("2026.12.30");
    expect(options.sinceCommit).toBe("43fcfc8");
    expect(options.manifestDigest).toBe(digest.toLowerCase());
    expect(options.commit).toBe("abcdef1234567");
    expect(options.maxCommits).toBe(5);
    expect(options.repoUrl).toBe(DEFAULT_REPO_URL);
    expect(() => parseCliArgs([])).toThrow();
    expect(() => parseCliArgs(["--version", "dev"])).toThrow();
    expect(() => parseCliArgs(["--version", "2026.12.31", "--manifest-digest", "sha256:bad"])).toThrow();
    expect(() => parseCliArgs(["--version", "2026.12.31", "--commit", "not-a-sha!"])).toThrow();
    expect(() => parseCliArgs(["--version", "2026.12.31", "--max-commits", "0"])).toThrow();
    expect(() => parseCliArgs(["--version", "2026.12.31", "--unknown", "x"])).toThrow();
  });
});
