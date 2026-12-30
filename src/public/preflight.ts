import { shallowRef } from "vue";
import { acceptLanguage, t } from "../shared/i18n";
import { resolvePublicApiError, type PublicApiErrorPayload } from "./errorMessages";

export type PreflightMode = "loading" | "failed" | "disabled" | "legacy" | "enabled";
type Action = "preview" | "long" | "short" | "import";

/** Only a valid, older config can opt out. A failed request or a false flag is not that signal. */
export function preflightMode(data: unknown): PreflightMode {
  if (!data || typeof data !== "object" || !("convertEnabled" in data)) return "failed";
  if (data.convertEnabled === false) return "disabled";
  if (data.convertEnabled !== true || !("shortLink" in data) || !data.shortLink ||
      typeof data.shortLink !== "object" || !("enabled" in data.shortLink) ||
      typeof data.shortLink.enabled !== "boolean") return "failed";
  if (!("preflightEnabled" in data)) return "legacy";
  return data.preflightEnabled === true ? "enabled" : "failed";
}

export function conversionBody(subPath: string): string {
  // Keep the original encoding (including escaped delimiters in nested source URLs).
  return JSON.stringify({ path: "/sub", query: subPath.slice("/sub?".length) });
}

const transports = new Set(["local", "private_pull", "native_push", "legacy", "auto"]);
type Request = (url: string, init: RequestInit) => Promise<Response>;

async function checkConversion(mode: PreflightMode, path: string, signal: AbortSignal, request: Request) {
  if (mode === "disabled") return t("converter.conversionDisabledError");
  if (mode === "legacy") return null;
  const failure = t("converter.preflightFailed");
  if (mode !== "enabled") return failure;
  try {
    const res = await request("/api/public/preflight", {
      method: "POST",
      mode: "same-origin",
      redirect: "error",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
        "Accept-Language": acceptLanguage(),
      },
      body: conversionBody(path),
      signal,
    });
    const data = await res.json() as PublicApiErrorPayload & {
      ok?: unknown; target?: unknown; transport?: unknown; version?: unknown;
    };
    if (!res.ok || data?.ok !== true) {
      // Never surface a server's raw error text or request contents.
      return resolvePublicApiError({ ...data, error: undefined }, res.status, failure);
    }
    if (typeof data.target !== "string" || !data.target.trim() ||
        typeof data.transport !== "string" || !transports.has(data.transport) ||
        !(data.version === null || Number.isInteger(data.version))) return failure;
    return null;
  } catch {
    return failure;
  }
}

/** One snapshot per action; cancelling invalidates even a response already queued for delivery. */
export function useConversionRequest(request: Request = fetch) {
  const pending = shallowRef<Action | null>(null);
  let controller: AbortController | null = null;

  function cancel() {
    controller?.abort();
    controller = null;
    pending.value = null;
  }

  async function run(
    action: Action,
    mode: PreflightMode,
    path: string,
    proceed: (signal: AbortSignal) => void | Promise<void>,
    failed: (message: string) => void,
  ) {
    if (pending.value) return;
    controller = new AbortController();
    const { signal } = controller;
    pending.value = action;
    try {
      const error = await checkConversion(mode, path, signal, request);
      if (signal.aborted) return;
      if (error) failed(error);
      else await proceed(signal);
    } finally {
      if (!signal.aborted) {
        controller = null;
        pending.value = null;
      }
    }
  }

  return { pending, run, cancel };
}
