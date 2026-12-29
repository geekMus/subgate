import { describe, expect, test } from "bun:test";
import {
  findExistingPresetRule,
  normalizeProjectRuleRoutePath,
} from "../src/web/components/rule-manager/presetMatch";

describe("normalizeProjectRuleRoutePath", () => {
  test("normalizes relative and absolute project rule URLs", () => {
    expect(normalizeProjectRuleRoutePath("/__sg/rules/subgate-default.ini")).toBe(
      "/__sg/rules/subgate-default.ini",
    );
    expect(
      normalizeProjectRuleRoutePath("https://sub.example.com/__sg/rules/subgate-default--dev.ini?v=1#top"),
    ).toBe("/__sg/rules/subgate-default--dev.ini");
    expect(normalizeProjectRuleRoutePath("  ")).toBe("");
  });
});

describe("findExistingPresetRule", () => {
  test("matches auto-seeded default rule by id on stable channel only", () => {
    const rules = [
      {
        id: "subgate-default",
        source: { kind: "default", url: "" },
      },
    ];
    expect(findExistingPresetRule(rules, "subgate-default", "stable")?.id).toBe("subgate-default");
    expect(findExistingPresetRule(rules, "subgate-default", "test")).toBeNull();
  });

  test("matches imported rules by normalized source URL regardless of generated id", () => {
    const rules = [
      {
        id: "custom-copy-1",
        source: { kind: "builtin", url: "https://example.com/__sg/rules/subgate-default.ini" },
      },
      {
        id: "custom-dev-1",
        source: { kind: "builtin", url: "/__sg/rules/subgate-default--dev.ini" },
      },
    ];
    expect(findExistingPresetRule(rules, "subgate-default", "stable")?.id).toBe("custom-copy-1");
    expect(findExistingPresetRule(rules, "subgate-default", "test")?.id).toBe("custom-dev-1");
  });

  test("returns null when rule library is empty or preset not imported", () => {
    expect(findExistingPresetRule([], "subgate-default", "stable")).toBeNull();
    expect(
      findExistingPresetRule(
        [{ id: "my-rule", source: { kind: "manual", url: "" } }],
        "subgate-default",
        "stable",
      ),
    ).toBeNull();
  });
});
