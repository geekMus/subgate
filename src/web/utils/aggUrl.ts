import { sameRuleConfigUrl } from "../../shared/remoteConfig";

/** Additional formats are rendered by the conversion service, never by native /agg output. */
export const ruleExportOptions = [
  { value: "surge5", label: "Surge 5 / 6", target: "surge", ver: "5" },
  { value: "surge4", label: "Surge 4", target: "surge", ver: "4" },
  { value: "surge3", label: "Surge 3", target: "surge", ver: "3" },
  { value: "surge2", label: "Surge 2", target: "surge", ver: "2" },
  { value: "loon", label: "Loon" },
  { value: "surfboard", label: "Surfboard" },
  { value: "quanx", label: "Quantumult X" },
  { value: "quan", label: "Quantumult" },
  { value: "mellow", label: "Mellow" },
  { value: "clashr", label: "ClashR" },
  { value: "ss", label: "Shadowsocks (SIP002)" },
  { value: "sssub", label: "Shadowsocks (SIP008)" },
  { value: "ssr", label: "ShadowsocksR" },
  { value: "ssd", label: "ShadowsocksD" },
  { value: "trojan", label: "Trojan" },
  { value: "v2ray", label: "VMess" },
];

export function isRawAggFormat(format: string): boolean {
  return ["base64", "uri", "ss", "sssub", "ssr", "ssd", "trojan", "v2ray"].includes(format);
}

export function buildAggExportPath(link: string, format: string, chosenRule: string, defaultRule: string): string {
  const option = ruleExportOptions.find((item) => item.value === format);
  const raw = isRawAggFormat(format);
  if (!option && !raw && !["auto", "clash", "singbox"].includes(format)) return "";
  const params: Array<[string, string]> = [];
  if (format !== "auto") params.push(["target", option?.target ?? format]);
  if (option?.ver) params.push(["ver", option.ver]);
  if (raw || (!chosenRule && defaultRule)) params.push(["raw", "1"]);
  else if (chosenRule && !sameRuleConfigUrl(chosenRule, defaultRule)) params.push(["config", chosenRule]);
  if (!params.length) return link;
  const query = params.map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`).join("&");
  return `${link}?${query}`;
}

export interface AggUrlParts {
  origin: string;
  prefix: string;
  token: string;
  query: string;
}

/**
 * Splits an aggregation subscription URL (absolute or relative) into
 * semantic segments around `/agg/<token>` so the UI can emphasize the
 * subscription ID without breaking native copy / select-all behavior.
 */
export function splitAggSubscriptionUrl(raw: string): AggUrlParts | null {
  const value = raw.trim();
  if (!value) return null;
  const marker = "/agg/";
  const idx = value.indexOf(marker);
  if (idx === -1) return null;
  const origin = value.slice(0, idx);
  const after = value.slice(idx + marker.length);
  const queryIdx = after.search(/[?#]/);
  const token = queryIdx === -1 ? after : after.slice(0, queryIdx);
  if (!token) return null;
  const query = queryIdx === -1 ? "" : after.slice(queryIdx);
  return { origin, prefix: marker, token, query };
}
