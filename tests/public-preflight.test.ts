import { beforeAll, describe, expect, test } from "bun:test";
import { initLocale, setLocale, t } from "../src/shared/i18n";
import * as zh from "../src/public/i18n/zh";
import { buildSubPath, createDefaultForm, parseSubPath, validateConverterForm } from "../src/public/converter";
import { preflightMode, useConversionRequest } from "../src/public/preflight";
import { buildAggExportPath, ruleExportOptions } from "../src/web/utils/aggUrl";

beforeAll(async () => {
  await initLocale(zh, () => import("../src/public/i18n/en"));
  await setLocale("zh");
});

const source = "https://source.invalid/sub?a=1&b=%2B#node";
const rule = "https://rule.invalid/config?x=1&y=2";
const path = buildSubPath({ ...createDefaultForm(), targetKey: "surge5", sourceSubUrl: source }, "", rule);
const valid = { ok: true, target: "surge", transport: "native_push", version: 2 };

describe("conversion output selection", () => {
  test("explicit no-rule output survives parsing even when the site has a default", () => {
    const form = { ...createDefaultForm(), sourceSubUrl: source, targetKey: "surge5", skipDefaultRule: true };
    const path = buildSubPath(form, "", rule);
    expect(path).not.toContain("&config=");
    expect(buildSubPath(parseSubPath(path), "", rule)).toBe(path);
  });

  test("unchecked transport switches do not erase source settings", () => {
    const form = { ...createDefaultForm(), sourceSubUrl: source };
    expect(buildSubPath(form)).not.toMatch(/&(udp|xudp|tfo|scv)=false/);
    const selected = buildSubPath({ ...form, udp: true, xudp: true, tfo: true, scv: true });
    for (const key of ["udp", "xudp", "tfo", "scv"]) expect(selected).toContain(`&${key}=true`);
  });

  test("preserves the encoded query and does not turn a default into a forced node rule", () => {
    expect(path).toStartWith(`/sub?target=surge&ver=5&url=${encodeURIComponent(source)}&config=${encodeURIComponent(rule)}&`);
    for (const targetKey of ["mixed", "v2ray", "ss", "sssub", "ssr", "ssd", "trojan"]) {
      const form = { ...createDefaultForm(), sourceSubUrl: source, targetKey };
      expect(buildSubPath(form, "", rule)).not.toContain("&config=");
      expect(validateConverterForm(form)).toEqual({});
      const explicit = parseSubPath(buildSubPath({ ...form, remoteConfig: rule }));
      expect(explicit.remoteConfig).toBe(rule);
      expect(validateConverterForm(explicit).remoteConfig).toBe(t("publicErrors.ruleNotRepresentable"));
    }
    const list = { ...createDefaultForm(), sourceSubUrl: source, targetKey: "clash", nodeList: true };
    expect(buildSubPath(list, "", rule)).not.toContain("&config=");
    expect(validateConverterForm({ ...list, remoteConfig: rule }).remoteConfig).toBe(t("publicErrors.ruleNotRepresentable"));
    for (const targetKey of ["auto", "clash", "singbox", "loon", "quanx"]) {
      expect(buildSubPath({ ...createDefaultForm(), targetKey }, "", rule)).toContain(`&config=${encodeURIComponent(rule)}`);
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
});

describe("public preflight", () => {
  test("only a successful old config skips the endpoint", async () => {
    const old = { convertEnabled: true, shortLink: { enabled: true } };
    expect(preflightMode(old)).toBe("legacy");
    expect(preflightMode({ ...old, preflightEnabled: true })).toBe("enabled");
    expect(preflightMode({ ...old, convertEnabled: false })).toBe("disabled");
    for (const value of [null, {}, { convertEnabled: true }, { ...old, preflightEnabled: false }, { ...old, preflightEnabled: "true" }]) {
      expect(preflightMode(value)).toBe("failed");
    }
    let calls = 0;
    let proceeded = 0;
    const { run } = useConversionRequest(async () => { calls++; return Response.json(valid); });
    for (const mode of ["disabled", "failed", "loading", "legacy"] as const) {
      await run("long", mode, path, () => { proceeded++; }, () => {});
    }
    expect([calls, proceeded]).toEqual([0, 1]);
  });

  test("preflights each action on the same origin using the unchanged preview body", async () => {
    const calls: Array<[string, RequestInit]> = [];
    let proceeded = 0;
    for (const [transport, version] of [["local", null], ["private_pull", null], ["native_push", 1], ["native_push", 2], ["legacy", null], ["auto", null]]) {
      const { run } = useConversionRequest(async (url, init) => {
        calls.push([url, init]);
        return Response.json({ ...valid, transport, version });
      });
      for (const action of ["long", "short", "preview", "import"] as const) {
        await run(action, "enabled", path, () => { proceeded++; }, () => {});
      }
    }
    expect(proceeded).toBe(24);
    expect(calls).toHaveLength(24);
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
      () => Response.json({ ...valid, version: "2" }),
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
