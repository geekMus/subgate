import { beforeAll, describe, expect, test } from "bun:test";
import { initLocale, setLocale, t } from "../src/shared/i18n";
import * as zh from "../src/public/i18n/zh";
import { TARGET_OPTIONS, buildSubPath, createDefaultForm, parseSubPath, validateConverterForm } from "../src/public/converter";
import { applyPresetOptionsToForm, extractPresetOptions } from "../src/public/presets";
import { preflightMode, useConversionRequest } from "../src/public/preflight";
import { buildAggExportPath, ruleExportOptions } from "../src/web/utils/aggUrl";

beforeAll(async () => {
  await initLocale(zh, () => import("../src/public/i18n/en"));
  await setLocale("zh");
});

const source = "https://source.invalid/sub?a=1&b=%2B#node";
const rule = "https://rule.invalid/config?x=1&y=2";
const path = buildSubPath({ ...createDefaultForm(), targetKey: "surge5", sourceSubUrl: source }, "", rule);
const valid = { ok: true, target: "surge", transport: "native_push" };

describe("conversion output selection", () => {
  test("old presets and links can no longer opt out of the default rule", () => {
    const form = { ...createDefaultForm(), sourceSubUrl: source, targetKey: "surge5" };
    const old = { ...extractPresetOptions(form), skipDefaultRule: true };
    applyPresetOptionsToForm(form, old);
    expect(extractPresetOptions(form)).not.toHaveProperty("skipDefaultRule");
    expect(buildSubPath(form, "", rule)).toBe(path);
    const parsed = parseSubPath(`/sub?target=surge&ver=5&url=${encodeURIComponent(source)}`);
    expect(buildSubPath(parsed, "", rule)).toBe(path);
    expect(buildSubPath(parsed)).toBe("");
    expect(validateConverterForm(parsed, rule)).toEqual({});
  });

  test("rejects missing and invalid rules before creating a conversion path", () => {
    const form = { ...createDefaultForm(), sourceSubUrl: source };
    expect(validateConverterForm(form, "  ").remoteConfig).toBe(t("publicTools.chooseRuleConfigEnterRuleUrl"));
    expect(buildSubPath(form)).toBe("");
    for (const remoteConfig of ["not-a-rule", "__subgate_without_rule__", "file:///tmp/example"]) {
      const invalid = { ...form, remoteConfig };
      expect(validateConverterForm(invalid, rule).remoteConfig).toBe(t("publicErrors.invalidConfigUrl"));
      expect(buildSubPath(invalid, "", rule)).toBe("");
    }
    for (const remoteConfig of ["/__sg/rules/dyn-local.ini", "https://example.org/rules.ini?a=1&b=2"]) {
      const custom = { ...form, remoteConfig };
      expect(validateConverterForm(custom)).toEqual({});
      const query = new URL(buildSubPath(custom, "", rule), "https://site.invalid").searchParams;
      expect(query.getAll("config")).toEqual([remoteConfig]);
      expect(parseSubPath(buildSubPath(custom)).remoteConfig).toBe(remoteConfig);
    }
  });

  test("unchecked transport switches do not erase source settings", () => {
    const form = { ...createDefaultForm(), sourceSubUrl: source, remoteConfig: rule };
    expect(buildSubPath(form)).not.toMatch(/&(udp|xudp|tfo|scv)=false/);
    const selected = buildSubPath({ ...form, udp: true, xudp: true, tfo: true, scv: true });
    for (const key of ["udp", "xudp", "tfo", "scv"]) expect(selected).toContain(`&${key}=true`);
  });

  test("all eight node-only formats ignore stale rules and preserve the selected format", () => {
    for (const targetKey of ["mixed", "uri", "v2ray", "ss", "sssub", "ssr", "ssd", "trojan"]) {
      const form = { ...createDefaultForm(), sourceSubUrl: source, targetKey };
      expect(validateConverterForm(form)).toEqual({});
      const plain = buildSubPath(form);
      expect(plain).toStartWith(`/sub?target=${targetKey}&url=${encodeURIComponent(source)}&`);
      expect(plain).not.toMatch(/&(config|expand|dev_id)=/);
      const parsed = parseSubPath(`${plain}&config=${encodeURIComponent(rule)}&expand=true&dev_id=old`);
      expect(parsed.remoteConfig).toBe(rule);
      expect(buildSubPath(parsed, "", rule)).toBe(plain);
      applyPresetOptionsToForm(form, { ...extractPresetOptions(parsed), remoteConfig: "invalid" });
      expect(validateConverterForm(form, rule)).toEqual({});
      expect(buildSubPath(form, "", rule)).toBe(plain);
      form.targetKey = "clash";
      expect(validateConverterForm(form, rule).remoteConfig).toBeTruthy();
      parsed.targetKey = "clash";
      expect(buildSubPath(parsed)).toContain(`&config=${encodeURIComponent(rule)}&`);
    }
  });

  test("rule formats require one rule and round-trip every advertised client and Surge version", () => {
    const keys = ["auto", "clash", "mihomo", "clashr", "singbox", "loon", "quan", "quanx", "surfboard", "mellow",
      "surge2", "surge3", "surge4", "surge5", "surge6"];
    expect(TARGET_OPTIONS).toHaveLength(keys.length + 8);
    for (const targetKey of keys) {
      const form = { ...createDefaultForm(), sourceSubUrl: source, targetKey, surgeDoh: true };
      expect(validateConverterForm(form).remoteConfig).toBeTruthy();
      expect(buildSubPath(form)).toBe("");
      expect(validateConverterForm(form, rule)).toEqual({});
      const output = buildSubPath(form, "", rule);
      const params = new URL(output, "https://site.invalid").searchParams;
      expect(params.getAll("config")).toEqual([rule]);
      expect(params.has("surge.doh")).toBe(["surge4", "surge5", "surge6"].includes(targetKey));
      expect(parseSubPath(output).targetKey).toBe(targetKey);
    }
    expect(() => parseSubPath("/sub?target=surge&ver=7&url=x")).toThrow();
    expect(buildSubPath({ ...createDefaultForm(), targetKey: "unknown" }, "", rule)).toBe("");
  });

  test("list output omits rules and incompatible full-profile settings across links and presets", () => {
    for (const { key } of TARGET_OPTIONS) {
      const form = { ...createDefaultForm(), sourceSubUrl: source, targetKey: key, nodeList: true,
        remoteConfig: rule, expand: true, clashDoh: true, surgeDoh: true, singboxIpv6: true, devid: "old" };
      if (key === "mellow") {
        expect(validateConverterForm(form).targetKey).toBeTruthy();
        expect(buildSubPath(form)).toBe("");
        continue;
      }
      expect(validateConverterForm(form)).toEqual({});
      const output = buildSubPath(form, "", rule);
      expect(output).toContain("&list=true");
      expect(output).not.toMatch(/&(config|expand|clash.doh|surge.doh|singbox.ipv6|dev_id)=/);
      const restored = { ...createDefaultForm(), sourceSubUrl: source };
      applyPresetOptionsToForm(restored, extractPresetOptions(parseSubPath(output)));
      expect(buildSubPath(restored, "", rule)).toBe(output);
    }
  });

  test("keeps native aggregate defaults, allows optional rules for extended targets and bypasses them for nodes", () => {
    const link = "/agg/example";
    expect(buildAggExportPath(link, "auto", rule, rule)).toBe(link);
    expect(buildAggExportPath(link, "auto", "", "")).toBe(link);
    for (const format of ["clash", "singbox"]) {
      expect(buildAggExportPath(link, format, "", "")).toBe(`${link}?target=${format}`);
      expect(buildAggExportPath(link, format, "", rule)).toBe(`${link}?target=${format}&raw=1`);
    }
    for (const format of ["base64", "uri"]) {
      expect(buildAggExportPath(link, format, rule, rule)).toBe(`${link}?target=${format}&raw=1`);
    }
    for (const { value } of ruleExportOptions) {
      const target = value.startsWith("surge") ? `surge&ver=${value.slice(-1)}` : value;
      const nodes = ["ss", "sssub", "ssr", "ssd", "trojan", "v2ray"].includes(value);
      expect(buildAggExportPath(link, value, "", "")).toBe(`${link}?target=${target}${nodes ? "&raw=1" : ""}`);
      expect(buildAggExportPath(link, value, "", rule)).toBe(`${link}?target=${target}&raw=1`);
      expect(buildAggExportPath(link, value, rule, "")).toBe(`${link}?target=${target}&${nodes ? "raw=1" : `config=${encodeURIComponent(rule)}`}`);
    }
    expect(buildAggExportPath(link, "unknown", rule, "")).toBe("");
  });

  test("only emits dev_id for Quantumult X when backend advertises deviceIdSupported", () => {
    const form = { ...createDefaultForm(), sourceSubUrl: source, targetKey: "quanx", devid: "A1B2C3" };
    const defaultOut = buildSubPath(form, "", rule);
    expect(defaultOut).not.toContain("dev_id=");
    const enabledOut = buildSubPath(form, "", rule, true);
    expect(enabledOut).toContain("dev_id=A1B2C3");
    const clashOut = buildSubPath({ ...form, targetKey: "clash" }, "", rule, true);
    expect(clashOut).not.toContain("dev_id=");
  });
});

describe("public preflight", () => {
  test("requires explicit preflight support before any conversion can proceed", async () => {
    const config = { convertEnabled: true, shortLink: { enabled: true } };
    expect(preflightMode({ ...config, preflightEnabled: true })).toBe("enabled");
    expect(preflightMode({ ...config, convertEnabled: false })).toBe("disabled");
    for (const value of [null, {}, config, { convertEnabled: true, preflightEnabled: true },
      { ...config, preflightEnabled: false }, { ...config, preflightEnabled: "true" }]) {
      expect(preflightMode(value)).toBe("failed");
    }
    let calls = 0;
    let proceeded = 0;
    const errors: string[] = [];
    const { run } = useConversionRequest(async () => { calls++; return Response.json(valid); });
    for (const mode of ["disabled", preflightMode(config), "loading"] as const) {
      await run("long", mode, path, () => { proceeded++; }, (error) => errors.push(error));
    }
    expect([calls, proceeded]).toEqual([0, 0]);
    expect(errors).toEqual([
      t("converter.conversionDisabledError"), t("converter.preflightFailed"), t("converter.preflightFailed"),
    ]);
  });

  test("preflights each action on the same origin using the unchanged preview body", async () => {
    const calls: Array<[string, RequestInit]> = [];
    let proceeded = 0;
    for (const transport of ["local", "private_pull", "native_push", "legacy", "auto"]) {
      const { run } = useConversionRequest(async (url, init) => {
        calls.push([url, init]);
        return Response.json({ ...valid, transport });
      });
      for (const action of ["long", "short", "preview", "import"] as const) {
        await run(action, "enabled", path, () => { proceeded++; }, () => {});
      }
    }
    expect(proceeded).toBe(20);
    expect(calls).toHaveLength(20);
    for (const [url, init] of calls) {
      expect(url).toBe("/api/public/preflight");
      expect(init).toMatchObject({ method: "POST", mode: "same-origin", redirect: "error" });
      expect(JSON.parse(String(init.body))).toEqual({ path: "/sub", query: path.slice(5) });
    }
  });

  test("never proceeds on a missing API, offline gateway, incompatible request or malformed response", async () => {
    for (const response of [
      () => { throw new Error("raw diagnostic"); },
      () => new Response("Not found", { status: 404 }),
      () => Response.json({ error: "raw diagnostic" }, { status: 502 }),
      () => Response.json({ ok: true }),
      () => Response.json({ ...valid, transport: "unknown" }),
      () => Response.json({ ...valid, target: "  " }),
      () => Response.json({ ...valid, target: 1 }),
      () => Response.json({ ...valid, transport: null }),
      () => Response.json({ ...valid, ok: false }),
      () => Response.json({ code: "bad_request", reason: "invalid_filter", retryable: false, requestId: "internal-id", error: "raw diagnostic" }, { status: 422 }),
    ]) {
      const { run, pending } = useConversionRequest(async () => response());
      let error = "";
      await run("short", "enabled", path, () => { throw new Error("unexpected submission"); }, (value) => { error = value; });
      expect([t("converter.preflightFailed"), t("publicErrors.invalidFilter")]).toContain(error);
      expect(pending.value).toBeNull();
    }
  });

  test("coalesces clicks and ignores late checks without clearing the next action", async () => {
    const releases: Array<(response: Response) => void> = [];
    const { run, pending, cancel } = useConversionRequest(() => new Promise((resolve) => releases.push(resolve)));
    const outcomes: string[] = [];
    const begin = (action: "long" | "preview") => run(action, "enabled", path, () => { outcomes.push(action); }, () => { outcomes.push("failed"); });
    const first = begin("long");
    await begin("preview");
    expect(releases).toHaveLength(1);
    cancel();
    const second = begin("preview");
    releases[0]!(Response.json(valid));
    await first;
    expect(pending.value).toBe("preview");
    releases[1]!(Response.json(valid));
    await second;
    expect(outcomes).toEqual(["preview"]);
    expect(pending.value).toBeNull();
  });
});
