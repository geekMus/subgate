import { describe, expect, test } from "bun:test";
import { publicErrorMessageByCode, resolvePreviewWarning, resolvePublicApiError } from "../src/public/errorMessages";
import { setLocale, initLocale } from "../src/shared/i18n";
import * as zh from "../src/public/i18n/zh";

describe("public error message mapping", () => {
  test("maps known backend codes in zh and en locales", async () => {
    await initLocale(zh, () => import("../src/public/i18n/en"));
    await setLocale("zh");
    expect(publicErrorMessageByCode("not_found")).toBe("请求的资源不存在或已关闭");
    expect(
      resolvePublicApiError({ code: "rate_limited", error: "Too many requests.", status: 429 }, 429),
    ).toBe("请求过于频繁，请稍后再试");

    await setLocale("en");
    expect(publicErrorMessageByCode("not_found")).toBe("The requested resource does not exist or is disabled.");
    expect(
      resolvePublicApiError({ code: "ssrf_private_blocked", error: "Blocked.", status: 400 }, 400),
    ).toBe("Target URL points to a local, private, or protected network.");
  });

  test("falls back to backend error string or status fallback for unknown codes", async () => {
    await initLocale(zh, () => import("../src/public/i18n/en"));
    await setLocale("en");
    expect(resolvePublicApiError({ code: "future_code", error: "Custom backend error." }, 418)).toBe(
      "Custom backend error.",
    );
    expect(resolvePublicApiError({}, 502, "Fallback")).toBe("Fallback");
  });

  test("prefers safe localized conversion reasons to generic codes and raw diagnostics", async () => {
    await initLocale(zh, () => import("../src/public/i18n/en"));
    const reasons = [
      "backend_self_reference", "cascade_loop", "cascade_depth_exceeded", "backend_no_executor",
      "backend_capability_invalid", "native_protocol_missing",
      "invalid_filter", "rule_not_representable", "unsupported_options", "node_not_representable", "insert_unavailable",
      "backend_capability_missing", "rule_snapshot_unsupported", "inline_limit_exceeded",
      "rule_dependency_unsupported", "target_unsupported", "payload_too_large", "credential_required",
      "access_denied", "rate_limited", "conversion_result_invalid", "mask_restore_failed",
      "backend_unavailable", "backend_auth_required", "capacity_exhausted", "backend_timeout",
      "service_disabled", "callback_unreachable", "rule_postprocess_failed", "invalid_payload",
    ];
    for (const locale of ["zh", "en"] as const) {
      await setLocale(locale);
      for (const reason of reasons) {
        const message = resolvePublicApiError({
          code: "internal_error", reason, retryable: false, requestId: "internal-id", error: "raw diagnostic",
        }, 500);
        expect(message).not.toBe(publicErrorMessageByCode("internal_error"));
        expect(message).not.toMatch(/raw diagnostic|internal-id|publicErrors\./);
        expect(/\p{Script=Han}/u.test(message)).toBe(locale === "zh");
      }
      const unknown = { reason: "future_reason", error: "raw diagnostic" };
      expect(resolvePublicApiError({ ...unknown, code: "conversion_unsupported" }, 422)).toBe(
        locale === "zh" ? "当前转换服务不支持这项请求" : "The current conversion service does not support this request.",
      );
      expect(resolvePublicApiError(unknown, 422, "Fallback")).toBe("Fallback");
      expect(resolvePublicApiError({ code: "conversion_unsupported", reason: "rate_limited" }, 429))
        .toBe(publicErrorMessageByCode("rate_limited"));
    }
  });

  test("localizes preview warnings by code and HTTP status", async () => {
    await initLocale(zh, () => import("../src/public/i18n/en"));
    await setLocale("zh");
    expect(resolvePreviewWarning({ code: "url_regex_skipped" })).toContain("已跳过");
    expect(resolvePreviewWarning({ code: "upstream_http_error", message: "5xx" }, 502)).toBe(
      "上游服务返回 5xx 错误，请稍后重试或检查订阅源状态",
    );
    expect(resolvePreviewWarning({ code: "upstream_http_error", message: "4xx" }, 403)).toBe(
      "上游返回 4xx 错误，请检查订阅链接、参数或访问权限",
    );
    await setLocale("en");
    expect(resolvePreviewWarning({ code: "url_regex_skipped" })).toContain("were skipped");
    expect(resolvePreviewWarning({ code: "empty_nodes", message: "Empty" }, 200)).toBe(
      "Converted output is empty with no usable nodes. Check the source subscription or filters.",
    );
  });
});
