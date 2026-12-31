import type { BackendExchange, BackendExchangeInput } from "@shared/types";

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

export function isVerifiedNative(item: Pick<BackendExchange,
  "autoTransport" | "transport" | "checkedAt" | "reason" | "canAllowLegacy" | "allowLegacy"
> | null): boolean {
  return item?.autoTransport === "native_push" && item.transport === "native_push" &&
    item.checkedAt != null && (!item.reason || item.reason === "ok") && !item.canAllowLegacy && !item.allowLegacy;
}

export function backendExchangeInput(params: {
  autoTransport: BackendExchange["autoTransport"];
  allowLegacy: boolean;
  callbackBase: string;
  outbound: string;
  clear: boolean;
}): BackendExchangeInput {
  if (params.autoTransport === "private_pull") {
    return { callbackBase: params.callbackBase.trim() };
  }
  if (params.autoTransport === "native_push") {
    const input: BackendExchangeInput = { allowLegacy: params.allowLegacy };
    if (params.clear) input.credential = "";
    else if (!params.allowLegacy && params.outbound.trim()) input.credential = params.outbound.trim();
    return input;
  }
  return {};
}

const TARGET_LABELS: Record<string, string> = {
  clash: "Clash",
  mihomo: "Mihomo",
  clashr: "ClashR",
  singbox: "Sing-box",
  mixed: "Mixed",
  v2ray: "V2Ray",
  uri: "URI",
  ss: "SS",
  sssub: "SS-Sub",
  ssr: "SSR",
  ssd: "SSD",
  trojan: "Trojan",
  surge: "Surge",
  loon: "Loon",
  quan: "Quan",
  quanx: "QuanX",
  surfboard: "Surfboard",
  mellow: "Mellow",
};

const TARGET_PRIORITY = ["clash", "mihomo", "singbox", "surge", "loon", "quanx"];

export function formatTargetName(target: string): string {
  return TARGET_LABELS[target.toLowerCase()] ?? target;
}

/** Collapse contiguous integer versions like `surge:2,3,4,5,6` -> `Surge 2–6`. */
export function parseSurgeVersions(features: readonly string[] = []): string {
  const nums = new Set<number>();
  for (const feature of features) {
    if (!feature.startsWith("surge:")) continue;
    for (const part of feature.slice(6).split(",")) {
      const n = Number(part.trim());
      if (Number.isInteger(n) && n > 0) nums.add(n);
    }
  }
  const sorted = [...nums].sort((a, b) => a - b);
  const first = sorted[0];
  if (first === undefined) return "";
  if (sorted.length === 1) return `Surge ${first}`;
  const ranges: string[] = [];
  let start = first;
  let prev = first;
  for (let i = 1; i < sorted.length; i++) {
    const curr = sorted[i]!;
    if (curr === prev + 1) {
      prev = curr;
      continue;
    }
    ranges.push(start === prev ? `${start}` : `${start}–${prev}`);
    start = curr;
    prev = curr;
  }
  ranges.push(start === prev ? `${start}` : `${start}–${prev}`);
  return `Surge ${ranges.join(", ")}`;
}

export function summarizeTargets(
  targets: readonly string[] = [],
  limit = 4,
): { items: string[]; more: number; full: string } {
  const unique = [...new Set(targets.map((item) => item.trim()).filter(Boolean))];
  if (!unique.length) return { items: [], more: 0, full: "" };
  const sorted = [...unique].sort((a, b) => {
    const ai = TARGET_PRIORITY.indexOf(a.toLowerCase());
    const bi = TARGET_PRIORITY.indexOf(b.toLowerCase());
    if (ai !== -1 && bi !== -1) return ai - bi;
    if (ai !== -1) return -1;
    if (bi !== -1) return 1;
    return 0;
  });
  const names = sorted.map(formatTargetName);
  const shown = names.slice(0, Math.max(1, limit));
  return {
    items: shown,
    more: Math.max(0, names.length - shown.length),
    full: names.join(", "),
  };
}

export function exchangeReasonKey(reason?: string): string {
  switch (reason) {
    case "backend_self_reference":
      return "exchange.checkSelfReference";
    case "cascade_loop":
      return "exchange.checkCascadeLoop";
    case "cascade_depth_exceeded":
      return "exchange.checkCascadeDepth";
    case "backend_no_executor":
      return "exchange.checkNoExecutor";
    case "backend_capability_invalid":
      return "exchange.checkCapabilityResponse";
    case "native_protocol_missing":
      return "exchange.checkNativeProtocol";
    case "capacity_exhausted":
      return "exchange.checkCapacity";
    case "target_unsupported":
      return "exchange.checkTargets";
    case "credential_required":
    case "backend_auth_required":
    case "access_denied":
      return "exchange.checkCredential";
    case "callback_unreachable":
      return "exchange.checkCallback";
    case "backend_timeout":
      return "backends.connectionTimedOut";
    case "backend_unavailable":
      return "backends.connectionFailedNoResponseBackend";
    case "backend_capability_missing":
    case "rule_snapshot_unsupported":
      return "exchange.checkCapability";
    case "service_disabled":
      return "exchange.remoteDisabled";
    case "ok":
    case "":
    case undefined:
      return "";
    default:
      return "exchange.checkSettings";
  }
}
