import { describe, expect, test } from "bun:test";
import { computed } from "vue";
import { acceptLanguage, initLocale, literalMessage, locale, localeTag, setLocale, t } from "../src/shared/i18n";
import * as zh from "../src/web/i18n/zh";
import * as en from "../src/web/i18n/en";

const loadEnglish = async () => en;

describe("localized messages", () => {
  test("updates existing computed values, including plural forms and numeric strings", async () => {
    await initLocale(zh, loadEnglish);
    const label = computed(() => t("common.save"));
    expect(label.value).toBe("保存");
    expect(t("admin.unsavedCount", { count: 2 })).toBe("2 项修改未保存");
    await setLocale("en");
    expect(label.value).toBe("Save");
    expect(literalMessage("publicPage.namingHint")).toContain("{date}-{time}");
    expect(t("common.itemCount", { count: 1 })).toBe("1 item");
    expect(t("common.itemCount", { count: "1,000" })).toBe("1,000 items");
    expect(t("common.itemCount", { count: 0 })).toBe("0 items");
    expect(acceptLanguage()).toStartWith("en-US");
    await setLocale("zh");
    expect(label.value).toBe("保存");
    expect(localeTag()).toBe("zh-CN");
  });

  test("does not fetch English on Chinese startup and shares a pending download", async () => {
    let calls = 0;
    await initLocale(zh, async () => { calls++; return en; });
    expect(calls).toBe(0);
    await Promise.all([setLocale("en"), setLocale("en")]);
    expect(locale.value).toBe("en");
    await setLocale("zh");
    await setLocale("en");
    expect(calls).toBe(1);
  });

  test("a late download cannot undo a newer language choice", async () => {
    const { promise, resolve } = Promise.withResolvers<typeof en>();
    await initLocale(zh, () => promise);
    const first = setLocale("en");
    await setLocale("zh");
    resolve(en);
    await first;
    expect(locale.value).toBe("zh");
    expect(t("common.save")).toBe("保存");
  });

  test("keeps Chinese on failure and permits retry", async () => {
    let calls = 0;
    await initLocale(zh, async () => {
      if (!calls++) throw new Error("offline");
      return en;
    });
    await setLocale("en");
    expect(locale.value).toBe("zh");
    await setLocale("en");
    expect(t("common.save")).toBe("Save");
    expect(calls).toBe(2);
  });
});
