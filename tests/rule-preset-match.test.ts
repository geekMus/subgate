import { describe, expect, test } from "bun:test";
import type { ProjectRulesReport } from "../src/shared/types";
import {
  buildMergedPresetCards,
  buildProjectPresetRoute,
  findExistingPresetRemoteConfig,
  findExistingPresetRule,
  normalizeProjectRuleRoutePath,
} from "../src/web/components/rule-manager/presetMatch";

describe("normalizeProjectRuleRoutePath", () => {
  test("normalizes relative and absolute project rule URLs", () => {
    expect(normalizeProjectRuleRoutePath("/__sg/rules/cm-online-full-cf.ini")).toBe(
      "/__sg/rules/cm-online-full-cf.ini",
    );
    expect(
      normalizeProjectRuleRoutePath("https://sub.example.com/__sg/rules/cm-online-full-cf--dev.ini?v=1#top"),
    ).toBe("/__sg/rules/cm-online-full-cf--dev.ini");
    expect(normalizeProjectRuleRoutePath("  ")).toBe("");
  });
});

describe("buildProjectPresetRoute", () => {
  test("builds stable and test project rule paths", () => {
    expect(buildProjectPresetRoute("cm-online-full-cf", "stable")).toBe("/__sg/rules/cm-online-full-cf.ini");
    expect(buildProjectPresetRoute("cm-online-full-cf", "test")).toBe("/__sg/rules/cm-online-full-cf--dev.ini");
    expect(buildProjectPresetRoute("   ", "stable")).toBe("");
  });
});

describe("findExistingPresetRule", () => {
  test("matches auto-seeded default rule by id on stable channel only", () => {
    const rules = [
      {
        id: "cm-online-full-cf",
        source: { kind: "default", url: "" },
      },
    ];
    expect(findExistingPresetRule(rules, "cm-online-full-cf", "stable")?.id).toBe("cm-online-full-cf");
    expect(findExistingPresetRule(rules, "cm-online-full-cf", "test")).toBeNull();
  });

  test("matches imported rules by normalized source URL regardless of generated id", () => {
    const rules = [
      {
        id: "custom-copy-1",
        source: { kind: "builtin", url: "https://example.com/__sg/rules/cm-online-full-cf.ini" },
      },
      {
        id: "custom-dev-1",
        source: { kind: "builtin", url: "/__sg/rules/cm-online-full-cf--dev.ini" },
      },
    ];
    expect(findExistingPresetRule(rules, "cm-online-full-cf", "stable")?.id).toBe("custom-copy-1");
    expect(findExistingPresetRule(rules, "cm-online-full-cf", "test")?.id).toBe("custom-dev-1");
  });

  test("returns null when rule library is empty or preset not imported", () => {
    expect(findExistingPresetRule([], "cm-online-full-cf", "stable")).toBeNull();
    expect(
      findExistingPresetRule(
        [{ id: "my-rule", source: { kind: "manual", url: "" } }],
        "cm-online-full-cf",
        "stable",
      ),
    ).toBeNull();
  });
});

describe("findExistingPresetRemoteConfig (public page reuse)", () => {
  test("matches public remote configs by relative URL, absolute URL, or dynamicRuleId", () => {
    const configs = [
      { label: "默认规则", url: "/__sg/rules/cm-online-full-cf.ini" },
      { label: "测试规则", url: "https://sub.example.com/__sg/rules/cm-full--dev.ini?raw=1" },
      { label: "规则库引用", url: "https://custom.example.com/r.ini", dynamicRuleId: "acl4ssr-lite" },
    ];
    expect(findExistingPresetRemoteConfig(configs, "cm-online-full-cf", "stable")?.label).toBe("默认规则");
    expect(findExistingPresetRemoteConfig(configs, "cm-online-full-cf", "test")).toBeNull();
    expect(findExistingPresetRemoteConfig(configs, "cm-full", "test")?.label).toBe("测试规则");
    expect(findExistingPresetRemoteConfig(configs, "acl4ssr-lite", "stable")?.label).toBe("规则库引用");
    expect(findExistingPresetRemoteConfig(configs, "not-imported", "stable")).toBeNull();
  });
});

describe("buildMergedPresetCards", () => {
  const sampleReport: ProjectRulesReport = {
    enabled: true,
    repo: "geekMus/subgate",
    includeTest: true,
    testMatchesStable: false,
    channels: [
      {
        channel: "stable",
        branch: "main",
        syncedAt: 1,
        fromCache: false,
        items: [
          {
            id: "cm-online-full-cf",
            label: "Subgate 默认规则",
            description: "正式版描述",
            url: "/__sg/rules/cm-online-full-cf.ini",
            file: "presets/cm-online-full-cf/routing.ini",
            sha256: "abc",
            tags: [],
          },
        ],
      },
      {
        channel: "test",
        branch: "dev",
        syncedAt: 2,
        fromCache: false,
        items: [
          {
            id: "cm-online-full-cf",
            label: "Subgate 默认规则",
            description: "测试版描述",
            url: "/__sg/rules/cm-online-full-cf--dev.ini",
            file: "presets/cm-online-full-cf/routing.ini",
            sha256: "def",
            tags: [],
          },
          {
            id: "beta-only",
            label: "仅测试版规则",
            description: "仅 dev 存在",
            url: "/__sg/rules/beta-only--dev.ini",
            file: "presets/beta-only.ini",
            sha256: "ghi",
            tags: [],
          },
        ],
      },
    ],
  };

  test("merges stable and test channels and marks existing public remote configs", () => {
    const configs = [{ url: "/__sg/rules/cm-online-full-cf.ini" }];
    const cards = buildMergedPresetCards(sampleReport, (id, channel) =>
      findExistingPresetRemoteConfig(configs, id, channel) ? buildProjectPresetRoute(id, channel) : null,
    );
    expect(cards).toHaveLength(2);
    expect(cards[0]).toMatchObject({
      id: "cm-online-full-cf",
      hasStable: true,
      hasTest: true,
      existingStableId: "/__sg/rules/cm-online-full-cf.ini",
      existingTestId: null,
    });
    expect(cards[1]).toMatchObject({
      id: "beta-only",
      hasStable: false,
      hasTest: true,
      existingStableId: null,
      existingTestId: null,
    });
  });

  test("hides test channel when testMatchesStable is true and returns empty when disabled", () => {
    const sameReport: ProjectRulesReport = { ...sampleReport, testMatchesStable: true };
    const cards = buildMergedPresetCards(sameReport, () => null);
    expect(cards).toHaveLength(1);
    expect(cards[0]?.hasStable).toBe(true);
    expect(cards[0]?.hasTest).toBe(false);

    expect(buildMergedPresetCards({ ...sampleReport, enabled: false }, () => null)).toEqual([]);
    expect(buildMergedPresetCards(null, () => null)).toEqual([]);
  });

  test("matches rules by public raw URL and exposes stableUrl/testUrl on cards", () => {
    const stablePublicUrl =
      "https://raw.githubusercontent.com/geekMus/subgate/main/rules/presets/cm-online-full-cf/routing.ini";
    const testPublicUrl =
      "https://raw.githubusercontent.com/geekMus/subgate/dev/rules/presets/cm-online-full-cf/routing.ini";
    const rules = [
      {
        id: "imported-copy",
        source: { kind: "remote", url: `${stablePublicUrl}?raw=1#top` },
      },
    ];
    expect(findExistingPresetRule(rules, "cm-online-full-cf", "stable", stablePublicUrl)?.id).toBe(
      "imported-copy",
    );
    expect(findExistingPresetRule(rules, "cm-online-full-cf", "test", testPublicUrl)).toBeNull();

    const publicReport: ProjectRulesReport = {
      enabled: true,
      source: "auto",
      includeTest: true,
      ttlSecs: 1800,
      applied: [],
      testMatchesStable: false,
      channels: [
        {
          channel: "stable",
          branch: "main",
          fetchedAt: 1,
          stale: false,
          items: [
            {
              id: "cm-online-full-cf",
              label: "默认规则",
              description: "desc",
              file: "presets/cm-online-full-cf/routing.ini",
              url: stablePublicUrl,
              sha256: "abc",
              kind: "full",
              tags: [],
            },
          ],
        },
        {
          channel: "test",
          branch: "dev",
          fetchedAt: 2,
          stale: false,
          items: [
            {
              id: "cm-online-full-cf",
              label: "默认规则",
              description: "desc",
              file: "presets/cm-online-full-cf/routing.ini",
              url: testPublicUrl,
              sha256: "def",
              kind: "full",
              tags: [],
            },
          ],
        },
      ],
    };
    const cards = buildMergedPresetCards(
      publicReport,
      (id, channel, url) => findExistingPresetRule(rules, id, channel, url)?.id ?? null,
    );
    expect(cards).toHaveLength(1);
    expect(cards[0]?.stableUrl).toBe(stablePublicUrl);
    expect(cards[0]?.testUrl).toBe(testPublicUrl);
    expect(cards[0]?.existingStableId).toBe("imported-copy");
    expect(cards[0]?.existingTestId).toBeNull();
  });
});
