import { computed, readonly, shallowRef } from "vue";

export type Locale = "zh" | "en";
export type MessageParams = Record<string, string | number | null | undefined>;

const STORAGE_KEY = "sg_locale";
const DEFAULT_LOCALE: Locale = "zh";

type Schema = typeof import("../web/i18n/zh") & typeof import("../public/i18n/zh");
export type MessageKey = {
  [N in keyof Schema]: `${N}.${keyof Schema[N] & string}`;
}[keyof Schema];

type Catalog = Readonly<Record<string, Readonly<Record<string, string>>>>;
type LoadEnglish = () => Promise<Catalog>;

const localeRef = shallowRef<Locale>(DEFAULT_LOCALE);
let chinese: Catalog = {};
let english: Catalog | undefined;
let loadEnglish: LoadEnglish;
let pending: Promise<Catalog> | undefined;
let revision = 0;

export const locale = readonly(localeRef);
export const isEnglish = computed(() => localeRef.value === "en");

export function localeTag(value: Locale = localeRef.value): string {
  return value === "en" ? "en" : "zh-CN";
}

export function localeLanguageName(value: Locale): string {
  return value === "en" ? "English" : "中文";
}

const NATIVE_LANGUAGE_NAMES: Record<Locale, string> = {
  zh: "简体中文",
  en: "English",
};

/** 语言原生名称，供语言菜单始终以该语言自身写法展示。 */
export function localeNativeName(value: Locale): string {
  return NATIVE_LANGUAGE_NAMES[value] ?? NATIVE_LANGUAGE_NAMES.zh;
}

export function acceptLanguage(value: Locale = localeRef.value): string {
  return value === "en" ? "en-US,en;q=0.9" : "zh-CN,zh;q=0.9";
}

function interpolate(template: string, params?: MessageParams): string {
  if (!params) return template;
  return template.replace(/\{([A-Za-z0-9_]+)\}/g, (match, key: string) => {
    const value = params[key];
    return value === undefined || value === null ? match : String(value);
  });
}

function selectPlural(message: string, count: number | undefined): string {
  if (count === undefined || !message.includes("|")) return message;
  const forms = message.split("|");
  const one = forms[0] ?? message;
  const other = forms[1] ?? one;
  return count === 1 ? one : other;
}

/** Verbatim help text can describe user-facing syntax such as {date} without interpolating it. */
export function literalMessage(key: MessageKey, language: Locale = localeRef.value): string {
  const dot = key.indexOf(".");
  const domain = key.slice(0, dot);
  const id = key.slice(dot + 1);
  const translated = language === "en" ? english?.[domain]?.[id] : undefined;
  return translated ?? chinese[domain]?.[id] ?? key;
}

export function t(key: MessageKey, params?: MessageParams): string {
  const raw = literalMessage(key);
  let count: number | undefined;
  if (typeof params?.count === "number") count = params.count;
  else if (typeof params?.count === "string" && params.count.trim() !== "") {
    const parsed = Number(params.count.replace(/,/g, ""));
    if (Number.isFinite(parsed)) count = parsed;
  }
  const selected = selectPlural(raw, count);
  return interpolate(selected, params);
}

function readStoredLocale(): Locale {
  try {
    const stored = window.localStorage.getItem(STORAGE_KEY);
    return stored === "en" ? "en" : DEFAULT_LOCALE;
  } catch {
    return DEFAULT_LOCALE;
  }
}

function applyDocumentLocale(value: Locale): void {
  if (typeof document !== "undefined") {
    document.documentElement.lang = localeTag(value);
  }
}

/** Each entry point supplies only its own namespaces. English stays out of the initial bundle. */
export async function initLocale<T extends Catalog>(zh: T, loader: () => Promise<NoInfer<T>>): Promise<void> {
  chinese = zh;
  loadEnglish = loader;
  english = undefined;
  pending = undefined;
  localeRef.value = DEFAULT_LOCALE;
  applyDocumentLocale(DEFAULT_LOCALE);
  await activate(readStoredLocale());
}

async function activate(next: Locale): Promise<boolean> {
  // A later choice wins even if an earlier language download is still in flight.
  const request = ++revision;
  if (next === "en" && !english) {
    const loading = (pending ??= Promise.resolve().then(loadEnglish));
    try {
      const messages = await loading;
      if (request !== revision) return false;
      english = messages;
    } catch {
      // Keep the current locale and let the user retry a failed chunk download.
      return false;
    } finally {
      if (pending === loading) pending = undefined;
    }
  }
  localeRef.value = next;
  applyDocumentLocale(next);
  return true;
}

export async function setLocale(next: Locale): Promise<void> {
  if (!(await activate(next)) || localeRef.value !== next) return;
  try {
    window.localStorage.setItem(STORAGE_KEY, next);
  } catch {
    // Storage may be disabled. The active language still applies to this tab.
  }
}

export async function toggleLocale(): Promise<void> {
  await setLocale(localeRef.value === "en" ? "zh" : "en");
}
