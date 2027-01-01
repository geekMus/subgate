import { localeTag, t } from "@shared/i18n";
import { internalRuleId, isInternalRuleUrl } from "@shared/remoteConfig";
import type { BlacklistType, RequestAction, RequestLogRecord } from "@shared/types";
import { ruleExportOptions } from "./utils/aggUrl";

export const BLACKLIST_TYPE_META: Record<BlacklistType, { label: string; placeholder: string; hint: string }> = {
  ip: {
    label: "IP",
    get placeholder() {
      return t("admin.addressPlaceholder");
    },
    get hint() {
      return t("admin.blockOnlyIpAddressIpv4Ipv6");
    },
  },
  cidr: {
    get label() {
      return t("admin.ipCidr");
    },
    get placeholder() {
      return t("admin.cidrPlaceholder");
    },
    get hint() {
      return t("admin.matchAllIpsCidrRangeE");
    },
  },
  domain: {
    get label() {
      return t("admin.domain");
    },
    get placeholder() {
      return t("admin.domainPlaceholder");
    },
    get hint() {
      return t("admin.matchDomainSubscriptionUrlRuleUrl");
    },
  },
  url: {
    get label() {
      return t("common.subscriptionUrl");
    },
    get placeholder() {
      return t("admin.urlPlaceholder");
    },
    get hint() {
      return t("admin.blockSubscriptionUrlRuleUrlContains");
    },
  },
  sub_id: {
    get label() {
      return t("admin.subscriptionId");
    },
    get placeholder() {
      return t("admin.subscriptionIdPlaceholder");
    },
    get hint() {
      return t("admin.blockOnlyRecognizedSubscriptionId");
    },
  },
  ua: {
    get label() {
      return t("admin.clientIdentifierUa");
    },
    get placeholder() {
      return t("admin.clientPlaceholder");
    },
    get hint() {
      return t("admin.clientMatchHint");
    },
  },
};

export const ACTION_META: Record<RequestAction, { label: string; className: string }> = {
  allow: {
    get label() {
      return t("admin.allowed");
    },
    className: "st-pill--ok",
  },
  block: {
    get label() {
      return t("admin.blockedBlacklist");
    },
    className: "st-pill--danger",
  },
  ratelimit: {
    get label() {
      return t("admin.rateLimited");
    },
    className: "st-pill--warn",
  },
  error: {
    get label() {
      return t("admin.backendError");
    },
    className: "st-pill--error",
  },
};

function decodeTwice(raw: string): string {
  let current = raw;
  for (let i = 0; i < 2; i++) {
    try {
      const next = decodeURIComponent(current);
      if (next === current) break;
      current = next;
    } catch {
      break;
    }
  }
  return current;
}

export function sanitizeConfigUrl(url: string): string {
  const trimmed = (url ?? "").trim();
  if (!trimmed) return "";
  if (isInternalRuleUrl(trimmed)) return "";
  const lower = decodeTwice(trimmed).toLowerCase();
  if (
    lower.includes("/__sg/") ||
    lower.includes("rules.subgate.invalid") ||
    lower.includes("hidden.invalid")
  ) {
    return "";
  }
  return trimmed;
}

export function sanitizeLogUrl(url: string): string {
  const raw = url ?? "";
  if (!raw) return raw;
  const hashIdx = raw.indexOf("#");
  const withoutHash = hashIdx >= 0 ? raw.slice(0, hashIdx) : raw;
  const hash = hashIdx >= 0 ? raw.slice(hashIdx) : "";
  const qIdx = withoutHash.indexOf("?");
  if (qIdx < 0) {
    return sanitizeConfigUrl(withoutHash) ? raw : "";
  }
  const base = withoutHash.slice(0, qIdx);
  const query = withoutHash.slice(qIdx + 1);
  const kept = query.split("&").filter((pair) => {
    const index = pair.indexOf("=");
    const key = index >= 0 ? pair.slice(0, index) : pair;
    if (!/^(?:config|url)$/i.test(key)) return true;
    const rawValue = index >= 0 ? pair.slice(index + 1) : "";
    const decoded = decodeTwice(rawValue);
    const lower = decoded.toLowerCase();
    if (/^config$/i.test(key)) {
      return !(
        internalRuleId(decoded) !== null ||
        lower.includes("/__sg/") ||
        lower.includes("rules.subgate.invalid") ||
        lower.includes("hidden.invalid")
      );
    }
    return !(lower.includes("/__sg/f/") || lower.includes("node-mask.invalid"));
  });
  return kept.length > 0 ? `${base}?${kept.join("&")}${hash}` : `${base}${hash}`;
}

export function requestUrlOf(
  log: Pick<RequestLogRecord, "requestUrl" | "path" | "queryRaw">,
): string {
  const stored = (log.requestUrl || "").trim();
  if (stored) return sanitizeLogUrl(stored);
  const path = log.path || "";
  const query = log.queryRaw || "";
  return sanitizeLogUrl(query ? `${path}?${query}` : path);
}

export function formatTime(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function formatShortTime(ts: number): string {
  return formatTime(ts).slice(0, 11);
}

export function formatClock(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function formatFullTime(ts: number): string {
  return new Date(ts).toLocaleString(localeTag(), { hour12: false });
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function formatExpiry(expiresAt: number | null): string {
  if (expiresAt === null) return t("admin.permanent");
  const diff = expiresAt - Date.now();
  if (diff <= 0) return t("admin.expired");
  const mins = Math.floor(diff / 60000);
  if (mins < 1) return t("admin.lessThan1Minute");
  if (mins < 60) return t("admin.minutesFromNow", { count: mins });
  const hours = Math.floor(mins / 60);
  if (hours < 48) return t("admin.hoursFromNow", { count: hours });
  const days = Math.floor(hours / 24);
  return t("admin.daysFromNow", { count: days });
}

export function formatInterval(sec: number): string {
  if (sec >= 3600 && sec % 3600 === 0) return t("admin.hours", { count: sec / 3600 });
  if (sec >= 60 && sec % 60 === 0) return t("admin.minutes", { count: sec / 60 });
  if (sec >= 60) {
    return t("admin.duration", {
      minutes: Math.floor(sec / 60),
      seconds: sec % 60,
    });
  }
  return t("admin.secondsCount", { count: sec });
}

export function formatLatencyMs(value: number | null | undefined): string {
  if (value == null) return "—";
  return value === 0 ? "<1 ms" : `${value} ms`;
}

export function formatExpireUnix(expireSec?: number): string {
  if (!expireSec || expireSec <= 0) return t("common.unknown");
  return new Date(expireSec * 1000).toLocaleDateString(localeTag());
}

// Sources can wrap a format such as uri-list in Base64. Request logs record the target instead.
export function subscriptionFormatLabel(format: string | null | undefined): string {
  const value = format?.trim() ?? "";
  if (value.toLowerCase().startsWith("base64-")) return "Base64 · " + formatName(value.slice(7));
  return formatName(value);
}

function formatName(value: string): string {
  const key = value.toLowerCase();
  switch (key) {
    case "": return "";
    case "auto": return t("admin.autoDetect");
    case "unknown": return t("common.unknown");
    case "clash": return "Clash";
    case "mihomo": return "Mihomo";
    case "sing-box":
    case "singbox": return "sing-box";
    case "surge": return "Surge";
    case "quantumult-x": return "Quantumult X";
    case "v2ray-json": return "V2Ray JSON";
    case "mixed": return t("sources.mixedSubscription");
    case "uri":
    case "uri-list": return t("sources.nodeLinks");
    case "base64": return "Base64";
    case "json":
    case "ini":
    case "html": return key.toUpperCase();
  }
  return ruleExportOptions.find((option) => option.value === key)?.label ?? value;
}

export function routingStrategyLabel(strategy: string | null | undefined): string {
  const labels: Record<string, string> = {
    weighted_rr: t("admin.weightedRoundRobin"),
    least_latency: t("admin.fastestBackendFirst"),
    sticky: t("admin.stickyBackend"),
  };
  return labels[strategy ?? "weighted_rr"] ?? t("admin.weightedRoundRobin");
}

export function formatTimeWindow(hours: number): string {
  if (hours === 24) return t("admin.last24Hours");
  if (hours === 168) return t("admin.last7Days");
  if (hours === 720) return t("admin.last30Days");
  if (hours > 0 && hours % 24 === 0) return t("admin.lastCountDay", { count: hours / 24 });
  return t("admin.lastCountHour", { count: hours });
}
