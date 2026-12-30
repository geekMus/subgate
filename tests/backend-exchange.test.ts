import { describe, expect, test } from "bun:test";
import {
  backendExchangeInput,
  exchangeReasonKey,
  parseSurgeVersions,
  summarizeTargets,
  validCallbackBase,
} from "../src/web/backendExchange";

describe("backend exchange settings", () => {
  test("only sends an outbound credential when replacing or explicitly clearing it", () => {
    const unchanged = backendExchangeInput("auto", " http://subgate:27104 ", " ", false);
    expect(unchanged).toEqual({ mode: "auto", callbackBase: "http://subgate:27104" });
    expect(Object.hasOwn(unchanged, "credential")).toBe(false);
    expect(backendExchangeInput("native_push", "", " replacement ", false).credential).toBe("replacement");
    expect(backendExchangeInput("legacy", "", "replacement", true).credential).toBe("");
  });

  test("permits optional internal bases but rejects public literals and non-base URLs", () => {
    for (const base of ["", "http://subgate:27104", "https://gateway.internal", "http://100.64.0.1", "http://172.16.0.1:27104/", "https://[fd00::2]:27104"]) {
      expect(validCallbackBase(base)).toBe(true);
    }
    for (const base of ["https://public.example.com", "http://100.128.0.1", "http://203.0.113.1", "http://[2001:db8::1]", "http://172.32.0.1", "http://user@subgate",
      "https://subgate/path", "https://subgate?q=1", "http://subgate/#x", "ftp://subgate", "not a URL"]) {
      expect(validCallbackBase(base)).toBe(false);
    }
  });

  test("formats Surge version ranges cleanly", () => {
    expect(parseSurgeVersions([])).toBe("");
    expect(parseSurgeVersions(["canonical-nodes", "surge:2,3,4,5,6"])).toBe("Surge 2–6");
    expect(parseSurgeVersions(["surge:2,4,5,6"])).toBe("Surge 2, 4–6");
    expect(parseSurgeVersions(["surge:5"])).toBe("Surge 5");
  });

  test("summarizes prioritized output formats with overflow count", () => {
    expect(summarizeTargets([])).toEqual({ items: [], more: 0, full: "" });
    const summary = summarizeTargets(["trojan", "surge", "clash", "singbox", "loon", "mihomo"], 4);
    expect(summary.items).toEqual(["Clash", "Mihomo", "Sing-box", "Surge"]);
    expect(summary.more).toBe(2);
    expect(summary.full).toBe("Clash, Mihomo, Sing-box, Surge, Loon, Trojan");
  });

  test("maps exchange diagnostic codes to safe i18n keys", () => {
    expect(exchangeReasonKey("")).toBe("");
    expect(exchangeReasonKey("ok")).toBe("");
    expect(exchangeReasonKey("credential_required")).toBe("exchange.checkCredential");
    expect(exchangeReasonKey("callback_unreachable")).toBe("exchange.checkCallback");
    expect(exchangeReasonKey("service_disabled")).toBe("exchange.remoteDisabled");
    expect(exchangeReasonKey("something_unknown")).toBe("exchange.checkSettings");
  });
});
