import { describe, expect, test } from "bun:test";
import {
  backendExchangeInput,
  exchangeReasonKey,
  isVerifiedNative,
  parseSurgeVersions,
  summarizeTargets,
  validCallbackBase,
} from "../src/web/backendExchange";

describe("backend exchange settings", () => {
  test("builds context-scoped exchange payloads and only sends credential when replacing or clearing", () => {
    expect(
      backendExchangeInput({
        autoTransport: "private_pull",
        allowLegacy: true,
        callbackBase: " http://subgate:27104 ",
        outbound: "ignored",
        clear: true,
      }),
    ).toEqual({ callbackBase: "http://subgate:27104" });

    const unchanged = backendExchangeInput({
      autoTransport: "native_push",
      allowLegacy: false,
      callbackBase: "http://subgate:27104",
      outbound: " ",
      clear: false,
    });
    expect(unchanged).toEqual({ allowLegacy: false });
    expect(Object.hasOwn(unchanged, "credential")).toBe(false);

    expect(
      backendExchangeInput({
        autoTransport: "native_push",
        allowLegacy: false,
        callbackBase: "",
        outbound: " replacement ",
        clear: false,
      }),
    ).toEqual({ allowLegacy: false, credential: "replacement" });

    expect(
      backendExchangeInput({
        autoTransport: "native_push",
        allowLegacy: true,
        callbackBase: "",
        outbound: "ignored-for-third-party",
        clear: false,
      }),
    ).toEqual({ allowLegacy: true });

    expect(
      backendExchangeInput({
        autoTransport: "native_push",
        allowLegacy: true,
        callbackBase: "",
        outbound: "",
        clear: true,
      }),
    ).toEqual({ allowLegacy: true, credential: "" });

    expect(
      backendExchangeInput({
        autoTransport: "legacy",
        allowLegacy: false,
        callbackBase: "http://subgate:27104",
        outbound: "ignored",
        clear: false,
      }),
    ).toEqual({});
  });

  test("only successful, locked native probes count as verified", () => {
    const native = {
      autoTransport: "native_push",
      transport: "native_push",
      checkedAt: 1,
      reason: "",
      canAllowLegacy: false,
      allowLegacy: false,
    } as const;
    expect(isVerifiedNative(native)).toBe(true);
    expect(isVerifiedNative({ ...native, reason: "ok" })).toBe(true);
    expect(isVerifiedNative(null)).toBe(false);
    expect(isVerifiedNative({ ...native, checkedAt: null })).toBe(false);
    expect(isVerifiedNative({ ...native, reason: "backend_no_executor" })).toBe(false);
    expect(isVerifiedNative({ ...native, canAllowLegacy: true })).toBe(false);
    expect(isVerifiedNative({ ...native, allowLegacy: true })).toBe(false);
    for (const transport of ["unknown", "private_pull", "legacy"] as const) {
      expect(isVerifiedNative({ ...native, transport })).toBe(false);
    }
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
    expect(exchangeReasonKey("backend_self_reference")).toBe("exchange.checkSelfReference");
    expect(exchangeReasonKey("cascade_loop")).toBe("exchange.checkCascadeLoop");
    expect(exchangeReasonKey("cascade_depth_exceeded")).toBe("exchange.checkCascadeDepth");
    expect(exchangeReasonKey("backend_no_executor")).toBe("exchange.checkNoExecutor");
    expect(exchangeReasonKey("backend_capability_invalid")).toBe("exchange.checkCapabilityResponse");
    expect(exchangeReasonKey("native_protocol_missing")).toBe("exchange.checkNativeProtocol");
    expect(exchangeReasonKey("capacity_exhausted")).toBe("exchange.checkCapacity");
    expect(exchangeReasonKey("target_unsupported")).toBe("exchange.checkTargets");
    expect(exchangeReasonKey("something_unknown")).toBe("exchange.checkSettings");
  });
});
