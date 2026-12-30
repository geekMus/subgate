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
      return t("publicErrors.badRequest");
    case "forbidden":
      return t("publicErrors.forbidden");
    case "not_found":
      return t("publicErrors.notFound");
    case "method_not_allowed":
      return t("publicErrors.methodNotAllowed");
    case "gone":
      return t("publicErrors.gone");
    case "payload_too_large":
      return t("publicErrors.payloadTooLarge");
    case "rate_limited":
      return t("publicErrors.rateLimited");
    case "internal_error":
      return t("publicErrors.internalError");
    case "bad_gateway":
      return t("publicErrors.badGateway");
    case "service_unavailable":
      return t("publicErrors.serviceUnavailable");
    case "invalid_url":
      return t("publicErrors.invalidUrl");
    case "unsupported_scheme":
      return t("publicErrors.unsupportedScheme");
    case "missing_host":
      return t("publicErrors.missingHost");
    case "ssrf_metadata_blocked":
      return t("publicErrors.ssrfMetadataBlocked");
    case "ssrf_private_blocked":
      return t("publicErrors.ssrfPrivateBlocked");
    case "ssrf_resolved_blocked":
      return t("publicErrors.ssrfResolvedBlocked");
    case "dns_resolve_failed":
      return t("publicErrors.dnsResolveFailed");
    case "multiple_config_params":
      return t("publicErrors.multipleConfigParams");
    case "forward_depth_exceeded":
      return t("publicErrors.forwardDepthExceeded");
    case "source_cycle_detected":
      return t("publicErrors.sourceCycleDetected");
    case "mask_unsupported_path":
      return t("publicErrors.maskUnsupportedPath");
    case "mask_invalid_request":
      return t("publicErrors.maskInvalidRequest");
    case "mask_prepare_failed":
      return t("publicErrors.maskPrepareFailed");
    case "mask_restore_failed":
      return t("publicErrors.maskRestoreFailed");
    case "upstream_client_error":
      return t("publicErrors.upstreamClientError");
    case "invalid_preview_path":
      return t("publicErrors.invalidPreviewPath");
    case "missing_query":
      return t("publicErrors.missingQuery");
    case "invalid_query":
      return t("publicErrors.invalidQuery");
    case "invalid_short_link_target":
      return t("publicErrors.invalidShortLinkTarget");
    case "short_link_create_failed":
      return t("publicErrors.shortLinkCreateFailed");
    case "invalid_config_url":
      return t("publicErrors.invalidConfigUrl");
    case "rule_not_found":
      return t("publicErrors.ruleNotFound");
    case "rule_inspect_failed":
      return t("publicErrors.ruleInspectFailed");
    case "project_rules_disabled":
      return t("publicErrors.projectRulesDisabled");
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
  return fallback ?? t("common.requestFailed", { status });
}

export function resolvePreviewWarning(
  warning: { code?: string; message?: string },
  status?: number,
): string {
  switch (warning.code) {
    case "upstream_unreachable":
      return t("publicErrors.upstreamUnreachable");
    case "upstream_http_error":
      return (status ?? 0) >= 500
        ? t("publicErrors.upstreamServiceReturned5xxErrorTry")
        : t("publicErrors.upstreamServiceReturned4xxErrorCheck");
    case "response_too_large":
      return t("publicErrors.responseTooLarge");
    case "html_response":
      return t("publicErrors.htmlResponse");
    case "empty_nodes":
      return t("publicErrors.emptyNodes");
    case "unsupported_format":
      return t("publicErrors.unsupportedFormat");
    default:
      return warning.message || t("publicTools.checkFailed");
  }
}
