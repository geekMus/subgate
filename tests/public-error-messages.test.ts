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

  test("localizes preview warnings by code and HTTP status", async () => {
    await initLocale(zh, () => import("../src/public/i18n/en"));
    await setLocale("zh");
    expect(resolvePreviewWarning({ code: "upstream_http_error", message: "5xx" }, 502)).toBe(
      "上游服务返回 5xx 错误，请稍后重试或检查订阅源状态",
    );
    expect(resolvePreviewWarning({ code: "upstream_http_error", message: "4xx" }, 403)).toBe(
      "上游返回 4xx 错误，请检查订阅链接、参数或访问权限",
    );
    await setLocale("en");
    expect(resolvePreviewWarning({ code: "empty_nodes", message: "Empty" }, 200)).toBe(
      "Converted output is empty with no usable nodes. Check the source subscription or filters.",
    );
  });
});
