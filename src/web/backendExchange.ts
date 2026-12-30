import type { BackendExchangeInput } from "@shared/types";

/** Mirror the backend’s internal IP and hostname policy; the server remains authoritative. */
export function validCallbackBase(raw: string): boolean {
  const value = raw.trim();
  if (!value) return true;
  if (!/^https?:\/\//i.test(value) || /[\s@?#\\]/.test(value)) return false;
  try {
    const { hostname, pathname } = new URL(value);
    if (pathname !== "/") return false;
    if (hostname.startsWith("[")) return hostname === "[::1]" || /^\[f[cd][0-9a-f]{2}:/.test(hostname);
    if (!/^\d+\.\d+\.\d+\.\d+$/.test(hostname)) {
      return !hostname.includes(".") || hostname.endsWith(".local") || hostname.endsWith(".internal");
    }
    const [first, second = 0] = hostname.split(".").map(Number);
    return first === 10 || first === 127 || (first === 192 && second === 168) ||
      (first === 172 && second >= 16 && second <= 31) || (first === 100 && second >= 64 && second <= 127);
  } catch {
    return false;
  }
}

export function backendExchangeInput(
  mode: BackendExchangeInput["mode"],
  callbackBase: string,
  outbound: string,
  clear: boolean,
): BackendExchangeInput {
  const input: BackendExchangeInput = { mode, callbackBase: callbackBase.trim() };
  if (clear) input.credential = "";
  else if (outbound.trim()) input.credential = outbound.trim();
  return input;
}
