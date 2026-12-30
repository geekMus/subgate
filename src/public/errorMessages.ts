import { t } from "../shared/i18n";

export interface PublicApiErrorPayload {
  code?: unknown;
  error?: unknown;
  status?: unknown;
}

/**
 * Maps stable backend `PublicErrorCode` values to localized frontend messages.
 * Every code in `server/public_error.rs::PublicErrorCode::as_str` must be
 * represented here (verified by `scripts/check-i18n.ts`).
 */
export function publicErrorMessageByCode(code: string): string | null {
  switch (code) {
    case "bad_request":
      return t("请求参数无效");
    case "forbidden":
      return t("访问被拒绝");
    case "not_found":
      return t("请求的资源不存在或已关闭");
    case "method_not_allowed":
      return t("请求方式不受支持");
    case "gone":
      return t("该链接已达到最大访问次数限制");
    case "payload_too_large":
      return t("请求内容过大");
    case "rate_limited":
      return t("请求过于频繁，请稍后再试");
    case "internal_error":
      return t("服务器内部错误，请稍后重试");
    case "bad_gateway":
      return t("上游转换服务暂不可用，请稍后重试");
    case "service_unavailable":
      return t("服务暂时不可用，请稍后重试");
    case "invalid_url":
      return t("目标地址格式无效");
    case "unsupported_scheme":
      return t("仅支持 http 或 https 协议");
    case "missing_host":
      return t("目标地址缺少主机名");
    case "ssrf_metadata_blocked":
      return t("目标地址指向受保护的元数据服务");
    case "ssrf_private_blocked":
      return t("目标地址指向本地、内网或其他受保护网络");
    case "ssrf_resolved_blocked":
      return t("目标主机解析到了本地、内网或其他受保护地址");
    case "dns_resolve_failed":
      return t("目标主机解析失败");
    case "multiple_config_params":
      return t("不支持同时传入多个不同的 config 参数");
    case "forward_depth_exceeded":
      return t("转换请求嵌套层级过深，请检查后端配置是否形成循环");
    case "source_cycle_detected":
      return t("检测到 url / config 形成循环嵌套，请检查订阅链接是否指向自身");
    case "mask_unsupported_path":
      return t("节点脱敏模式开启时暂不支持该接口");
    case "mask_invalid_request":
      return t("节点脱敏模式下的请求参数无效");
    case "mask_prepare_failed":
      return t("节点脱敏预处理失败，请稍后重试");
    case "mask_restore_failed":
      return t("节点脱敏响应还原失败");
    case "upstream_client_error":
      return t("上游转换服务处理请求失败");
    case "invalid_preview_path":
      return t("不支持或无效的预览转换路径");
    case "missing_query":
      return t("缺少转换查询参数");
    case "invalid_query":
      return t("转换查询参数无效或过长");
    case "invalid_short_link_target":
      return t("短链目标链接无效");
    case "short_link_create_failed":
      return t("短链创建失败，请稍后重试");
    case "invalid_config_url":
      return t("规则链接格式无效");
    case "rule_not_found":
      return t("规则不存在");
    case "rule_inspect_failed":
      return t("规则检验失败，请检查规则地址或内容");
    case "project_rules_disabled":
      return t("项目规则目录未启用");
    default:
      return null;
  }
}

export function resolvePublicApiError(
  data: PublicApiErrorPayload | null | undefined,
  status: number,
  fallback?: string,
): string {
  if (typeof data?.code === "string") {
    const mapped = publicErrorMessageByCode(data.code);
    if (mapped) return mapped;
  }
  if (typeof data?.error === "string" && data.error.trim()) {
    return data.error.trim();
  }
  return fallback ?? t("请求失败（状态码 {status}）", { status });
}

export function resolvePreviewWarning(
  warning: { code?: string; message?: string },
  status?: number,
): string {
  switch (warning.code) {
    case "upstream_unreachable":
      return t("上游订阅或转换后端不可达，请检查订阅链接是否有效或稍后重试");
    case "upstream_http_error":
      return (status ?? 0) >= 500
        ? t("上游服务返回 5xx 错误，请稍后重试或检查订阅源状态")
        : t("上游返回 4xx 错误，请检查订阅链接、参数或访问权限");
    case "response_too_large":
      return t("转换结果超过 4 MB 预览上限，已跳过正文解析");
    case "html_response":
      return t("上游返回了 HTML 网页而非订阅配置，订阅链接可能已失效、需要登录或被拦截");
    case "empty_nodes":
      return t("转换结果为空，未解析到可用节点，请检查原订阅或过滤条件");
    case "unsupported_format":
      return t("当前目标格式暂不支持解析节点明细，仅返回响应状态与大小");
    default:
      return warning.message || t("检查异常");
  }
}
