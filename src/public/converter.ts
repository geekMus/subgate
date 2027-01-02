import { isInternalRuleUrl } from "../shared/remoteConfig";
import { t } from "../shared/i18n";
import { normalizeSourceUrls } from "../shared/urlScheme";
import type { RemoteConfigTag } from "../shared/types";
export interface ConverterForm {
  sourceSubUrl: string;
  targetKey: string;
  remoteConfig: string;
  includeRemarks: string;
  excludeRemarks: string;
  filename: string;
  rename: string;
  devid: string;
  interval: string;
  emoji: boolean;
  insert: boolean;
  nodeList: boolean;
  udp: boolean;
  xudp: boolean;
  tfo: boolean;
  sort: boolean;
  expand: boolean;
  scv: boolean;
  fdn: boolean;
  appendType: boolean;
  tls13: boolean;
  newName: boolean;
  surgeDoh: boolean;
  clashDoh: boolean;
  singboxIpv6: boolean;
}

export type TargetGroupKey = "popular" | "legacy" | "format";

export interface TargetOption {
  key: string;
  label: string;
  target: string;
  ver?: string;
  group: TargetGroupKey;
  /** 可选彩色标签，样式与规则配置标签一致。 */
  tags?: RemoteConfigTag[];
}

export const TARGET_OPTIONS: TargetOption[] = [
  {
    key: "auto",
    get label() {
      return t("common.autoDetectClient");
    },
    get tags() {
      return [{ text: t("common.recommended"), color: "#2563eb" }];
    },
    target: "auto",
    group: "popular",
  },
  { key: "clash", label: "Clash / Verge / Stash", target: "clash", group: "popular" },
  { key: "mihomo", label: "Mihomo (Clash Meta)", target: "mihomo", group: "popular" },
  { key: "singbox", label: "Sing-Box / Hiddify / Karing", target: "singbox", group: "popular" },
  {
    key: "mixed",
    get label() {
      return t("converter.shadowrocketMixedSubscription");
    },
    target: "mixed",
    group: "popular",
  },
  { key: "v2ray", label: "V2Ray / v2rayN / v2rayNG (VMess)", target: "v2ray", group: "popular" },
  { key: "surge6", label: "Surge 6", target: "surge", ver: "6", group: "popular" },
  { key: "surge5", label: "Surge 5", target: "surge", ver: "5", group: "popular" },
  { key: "loon", label: "Loon", target: "loon", group: "popular" },
  { key: "quanx", label: "Quantumult X", target: "quanx", group: "popular" },
  { key: "surfboard", label: "Surfboard", target: "surfboard", group: "popular" },
  {
    key: "surge4",
    get label() {
      return t("converter.surge4Legacy");
    },
    target: "surge",
    ver: "4",
    group: "legacy",
  },
  {
    key: "surge3",
    get label() {
      return t("converter.surge3Legacy");
    },
    target: "surge",
    ver: "3",
    group: "legacy",
  },
  {
    key: "quan",
    get label() {
      return t("converter.quantumultLegacy");
    },
    target: "quan",
    group: "legacy",
  },
  {
    key: "clashr",
    get label() {
      return t("converter.clashRLegacy");
    },
    target: "clashr",
    group: "legacy",
  },
  {
    key: "mellow",
    get label() {
      return t("converter.mellowLegacy");
    },
    target: "mellow",
    group: "legacy",
  },
  {
    key: "surge2",
    get label() {
      return t("converter.surge2Legacy");
    },
    target: "surge",
    ver: "2",
    group: "legacy",
  },
  { key: "uri", get label() { return t("converter.plainUri"); }, target: "uri", group: "format" },
  { key: "ss", label: "Shadowsocks (SIP002)", target: "ss", group: "format" },
  { key: "sssub", label: "Shadowsocks Android (SIP008)", target: "sssub", group: "format" },
  { key: "ssr", label: "ShadowsocksR", target: "ssr", group: "format" },
  { key: "ssd", label: "ShadowsocksD", target: "ssd", group: "format" },
  { key: "trojan", label: "Trojan", target: "trojan", group: "format" },
];

export interface TargetOptionGroup {
  key: TargetGroupKey;
  label: string;
  options: TargetOption[];
}

/** 将生成类型按定位分组，供公开页下拉分组展示；自动判断客户端位于主流客户端分组首位，同 target 的客户端已合并到同一项。 */
export function targetOptionGroups(): TargetOptionGroup[] {
  const groups: TargetOptionGroup[] = [
    { key: "popular", label: t("converter.popularClients"), options: [] },
    { key: "legacy", label: t("converter.otherClients"), options: [] },
    { key: "format", label: t("converter.nodeLinkFormats"), options: [] },
  ];
  for (const option of TARGET_OPTIONS) {
    const group = groups.find((item) => item.key === option.group);
    if (group) group.options.push(option);
  }
  return groups.filter((group) => group.options.length > 0);
}

export function createDefaultForm(): ConverterForm {
  return {
    sourceSubUrl: "",
    targetKey: "auto",
    remoteConfig: "",
    includeRemarks: "",
    excludeRemarks: "",
    filename: "",
    rename: "",
    devid: "",
    interval: "",
    emoji: false,
    insert: false,
    nodeList: false,
    udp: false,
    xudp: false,
    tfo: false,
    sort: false,
    expand: false,
    scv: false,
    fdn: false,
    appendType: false,
    tls13: false,
    newName: true,
    surgeDoh: false,
    clashDoh: false,
    singboxIpv6: false,
  };
}

export function targetOptionByKey(key: string): TargetOption {
  return TARGET_OPTIONS.find((option) => option.key === key) ?? TARGET_OPTIONS[0]!;
}

const NODE_ONLY_TARGETS = new Set(["mixed", "uri", "v2ray", "ss", "sssub", "ssr", "ssd", "trojan"]);

export function isNodeOnlyTarget(key: string): boolean {
  return NODE_ONLY_TARGETS.has(key);
}

export function outputCapabilities({ targetKey, nodeList }: ConverterForm, deviceIdSupported = false) {
  const rules = !nodeList && !isNodeOnlyTarget(targetKey);
  const clash = ["clash", "clashr", "mihomo"].includes(targetKey);
  return {
    rules,
    list: targetKey !== "mellow",
    clash,
    // Auto can resolve to Clash when the client downloads the subscription.
    newName: targetKey === "auto" || clash,
    clashDoh: rules && clash,
    surgeDoh: rules && ["surge4", "surge5", "surge6"].includes(targetKey),
    singboxIpv6: rules && targetKey === "singbox",
    deviceId: deviceIdSupported && rules && targetKey === "quanx",
  };
}

export function effectiveRule(form: ConverterForm, defaultRule: string): string {
  if (!outputCapabilities(form).rules) return "";
  return form.remoteConfig.trim() || defaultRule.trim();
}

export function isRuleUrl(value: string): boolean {
  if (!value || /\s/.test(value)) return false;
  if (value.startsWith("/")) return isInternalRuleUrl(value);
  try {
    const url = new URL(value);
    return ["http:", "https:"].includes(url.protocol) && Boolean(url.hostname);
  } catch {
    return false;
  }
}

export type FormErrors = Partial<Record<"sourceSubUrl" | "targetKey" | "interval" | "remoteConfig", string>>;

export function validateConverterForm(form: ConverterForm, defaultRule = ""): FormErrors {
  const errors: FormErrors = {};
  if (!form.sourceSubUrl.trim()) {
    errors.sourceSubUrl = t("converter.enterSubscriptionUrlSingleNodeLink");
  }
  const caps = outputCapabilities(form);
  if (!TARGET_OPTIONS.some((option) => option.key === form.targetKey)) {
    errors.targetKey = t("converter.outputRequired");
  } else if (form.nodeList && !caps.list) {
    errors.targetKey = t("converter.listUnsupported");
  }
  if (caps.rules) {
    const rule = effectiveRule(form, defaultRule);
    if (!rule) errors.remoteConfig = t("publicTools.chooseRuleConfigEnterRuleUrl");
    else if (!isRuleUrl(rule)) errors.remoteConfig = t("publicErrors.invalidConfigUrl");
  }
  const interval = form.interval.trim();
  if (interval && (!/^[1-9]\d*$/.test(interval) || Number(interval) > 3650)) {
    errors.interval = t("converter.updateIntervalMustInteger13650");
  }
  return errors;
}

export function sourceUrlsForForm(raw: string, preferredBaseUrl?: string): string {
  return normalizeSourceUrls(raw, preferredBaseUrl);
}

/** Build a same-site /sub?... link; the backend is always the current gateway. */
export function buildSubPath(
  form: ConverterForm,
  preferredBaseUrl?: string,
  defaultRule = "",
  deviceIdSupported = false,
): string {
  const option = TARGET_OPTIONS.find((item) => item.key === form.targetKey);
  const caps = outputCapabilities(form, deviceIdSupported);
  const config = effectiveRule(form, defaultRule);
  if (!option || (form.nodeList && !caps.list) || (caps.rules && !isRuleUrl(config))) return "";
  const params: Array<[string, string]> = [["target", option.target]];
  if (option.ver) params.push(["ver", option.ver]);
  params.push(["url", sourceUrlsForForm(form.sourceSubUrl, preferredBaseUrl)]);

  if (config) params.push(["config", config]);
  if (form.excludeRemarks.trim()) params.push(["exclude", form.excludeRemarks.trim()]);
  if (form.includeRemarks.trim()) params.push(["include", form.includeRemarks.trim()]);
  if (form.filename.trim()) params.push(["filename", form.filename.trim()]);
  if (form.rename.trim()) params.push(["rename", form.rename.trim()]);
  if (caps.deviceId && form.devid.trim()) params.push(["dev_id", form.devid.trim()]);
  if (form.interval.trim()) {
    params.push(["interval", String(Number(form.interval.trim()) * 86400)]);
  }

  params.push(["insert", String(form.insert)]);
  params.push(["emoji", String(form.emoji)]);
  params.push(["list", String(form.nodeList)]);
  // Unchecked overrides must preserve source settings and protocol defaults.
  if (form.xudp) params.push(["xudp", "true"]);
  if (form.udp) params.push(["udp", "true"]);
  if (form.tfo) params.push(["tfo", "true"]);
  if (caps.rules) params.push(["expand", String(form.expand)]);
  if (form.scv) params.push(["scv", "true"]);
  params.push(["fdn", String(form.fdn)]);
  if (form.appendType) params.push(["append_type", "true"]);
  if (form.tls13) params.push(["tls13", "true"]);
  if (form.sort) params.push(["sort", "true"]);

  if (caps.newName) params.push(["new_name", String(form.newName)]);
  if (caps.clashDoh && form.clashDoh) params.push(["clash.doh", "true"]);
  if (caps.surgeDoh && form.surgeDoh) params.push(["surge.doh", "true"]);
  if (caps.singboxIpv6 && form.singboxIpv6) {
    params.push(["singbox.ipv6", "1"]);
  }

  const query = params
    .map(([key, value]) => `${encodeURIComponent(key)}=${encodeURIComponent(value)}`)
    .join("&");
  return `/sub?${query}`;
}

function readBool(params: URLSearchParams, key: string, fallback: boolean): boolean {
  const raw = params.get(key);
  if (raw === null) return fallback;
  const value = raw.trim().toLowerCase();
  if (value === "true" || value === "1") return true;
  if (value === "false" || value === "0") return false;
  return fallback;
}

/** Parse a /sub?... long link client-side. Short links are intentionally not resolved. */
export function parseSubPath(raw: string): ConverterForm {
  const trimmed = raw.trim();
  if (!trimmed) throw new Error(t("converter.pasteSubscriptionConversionLink"));
  let parsed: URL;
  try {
    parsed = new URL(trimmed, "https://subgate.local");
  } catch {
    throw new Error(t("converter.invalidLinkFormatPasteFullSub"));
  }
  if (parsed.pathname.startsWith("/d/")) {
    throw new Error(t("converter.privacyHint"));
  }
  if (parsed.pathname !== "/sub") {
    throw new Error(t("converter.enterSubConversionLink"));
  }

  const params = parsed.searchParams;
  const targetRaw = (params.get("target") ?? "").trim().toLowerCase();
  if (!targetRaw) throw new Error(t("converter.linkMissingTargetParameter"));
  const ver = (params.get("ver") ?? "").trim();
  const option = TARGET_OPTIONS.find((item) => item.target === targetRaw &&
    (targetRaw !== "surge" || item.ver === (ver || "3")));
  if (!option) throw new Error(t("converter.outputTypeNotSupportedParsingYet", {
    target: ver ? `${targetRaw} ${ver}` : targetRaw,
  }));

  const urlValue = params.get("url");
  if (!urlValue || !urlValue.trim()) throw new Error(t("converter.linkMissingUrlParameter"));

  const form = createDefaultForm();
  form.targetKey = option.key;
  form.sourceSubUrl = urlValue
    .split("|")
    .map((part) => part.trim())
    .filter(Boolean)
    .join("\n");
  form.remoteConfig = params.get("config")?.trim() ?? "";
  form.excludeRemarks = params.get("exclude")?.trim() ?? "";
  form.includeRemarks = params.get("include")?.trim() ?? "";
  form.filename = params.get("filename")?.trim() ?? "";
  form.rename = params.get("rename")?.trim() ?? "";
  form.devid = params.get("dev_id")?.trim() ?? "";
  const intervalSec = Number(params.get("interval") ?? "");
  if (Number.isFinite(intervalSec) && intervalSec > 0) {
    form.interval = String(Math.ceil(intervalSec / 86400));
  }
  form.emoji = readBool(params, "emoji", form.emoji);
  form.insert = readBool(params, "insert", form.insert);
  form.nodeList = readBool(params, "list", form.nodeList);
  form.xudp = readBool(params, "xudp", form.xudp);
  form.udp = readBool(params, "udp", form.udp);
  form.tfo = readBool(params, "tfo", form.tfo);
  form.expand = readBool(params, "expand", form.expand);
  form.scv = readBool(params, "scv", form.scv);
  form.fdn = readBool(params, "fdn", form.fdn);
  form.appendType = readBool(params, "append_type", form.appendType);
  form.tls13 = readBool(params, "tls13", form.tls13);
  form.sort = readBool(params, "sort", form.sort);
  form.newName = readBool(params, "new_name", form.newName);
  form.clashDoh = readBool(params, "clash.doh", form.clashDoh);
  form.surgeDoh = readBool(params, "surge.doh", form.surgeDoh);
  form.singboxIpv6 =
    params.get("singbox.ipv6") === "1" || readBool(params, "singbox.ipv6", form.singboxIpv6);
  return form;
}
