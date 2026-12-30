use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use bytes::Bytes;
use serde_json::json;

use crate::cache::CachedResponse;
use crate::net_guard::OutboundError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicErrorCode {
    BadRequest,
    Forbidden,
    NotFound,
    MethodNotAllowed,
    Gone,
    PayloadTooLarge,
    RateLimited,
    InternalError,
    BadGateway,
    ServiceUnavailable,
    InvalidUrl,
    UnsupportedScheme,
    MissingHost,
    SsrfMetadataBlocked,
    SsrfPrivateBlocked,
    SsrfResolvedBlocked,
    DnsResolveFailed,
    MultipleConfigParams,
    ForwardDepthExceeded,
    SourceCycleDetected,
    MaskUnsupportedPath,
    MaskInvalidRequest,
    MaskPrepareFailed,
    MaskRestoreFailed,
    UpstreamClientError,
    InvalidPreviewPath,
    MissingQuery,
    InvalidQuery,
    InvalidShortLinkTarget,
    ShortLinkCreateFailed,
    InvalidConfigUrl,
    RuleNotFound,
    RuleInspectFailed,
    ProjectRulesDisabled,
}

impl PublicErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BadRequest => "bad_request",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::Gone => "gone",
            Self::PayloadTooLarge => "payload_too_large",
            Self::RateLimited => "rate_limited",
            Self::InternalError => "internal_error",
            Self::BadGateway => "bad_gateway",
            Self::ServiceUnavailable => "service_unavailable",
            Self::InvalidUrl => "invalid_url",
            Self::UnsupportedScheme => "unsupported_scheme",
            Self::MissingHost => "missing_host",
            Self::SsrfMetadataBlocked => "ssrf_metadata_blocked",
            Self::SsrfPrivateBlocked => "ssrf_private_blocked",
            Self::SsrfResolvedBlocked => "ssrf_resolved_blocked",
            Self::DnsResolveFailed => "dns_resolve_failed",
            Self::MultipleConfigParams => "multiple_config_params",
            Self::ForwardDepthExceeded => "forward_depth_exceeded",
            Self::SourceCycleDetected => "source_cycle_detected",
            Self::MaskUnsupportedPath => "mask_unsupported_path",
            Self::MaskInvalidRequest => "mask_invalid_request",
            Self::MaskPrepareFailed => "mask_prepare_failed",
            Self::MaskRestoreFailed => "mask_restore_failed",
            Self::UpstreamClientError => "upstream_client_error",
            Self::InvalidPreviewPath => "invalid_preview_path",
            Self::MissingQuery => "missing_query",
            Self::InvalidQuery => "invalid_query",
            Self::InvalidShortLinkTarget => "invalid_short_link_target",
            Self::ShortLinkCreateFailed => "short_link_create_failed",
            Self::InvalidConfigUrl => "invalid_config_url",
            Self::RuleNotFound => "rule_not_found",
            Self::RuleInspectFailed => "rule_inspect_failed",
            Self::ProjectRulesDisabled => "project_rules_disabled",
        }
    }

    pub fn default_message(self) -> &'static str {
        match self {
            Self::BadRequest => "Bad request.",
            Self::Forbidden => "Access forbidden.",
            Self::NotFound => "Resource not found.",
            Self::MethodNotAllowed => "Method not allowed.",
            Self::Gone => "This link has reached its maximum access limit.",
            Self::PayloadTooLarge => "Request payload is too large.",
            Self::RateLimited => "Too many requests. Please try again later.",
            Self::InternalError => "Internal server error.",
            Self::BadGateway => "Upstream conversion service is unavailable.",
            Self::ServiceUnavailable => "Service is temporarily unavailable.",
            Self::InvalidUrl => "Invalid target URL format.",
            Self::UnsupportedScheme => "Only http and https schemes are supported.",
            Self::MissingHost => "Target URL is missing a hostname.",
            Self::SsrfMetadataBlocked => "Target URL points to a protected metadata service.",
            Self::SsrfPrivateBlocked => "Target URL points to a local, private, or protected network.",
            Self::SsrfResolvedBlocked => "Target host resolved to a local, private, or protected address.",
            Self::DnsResolveFailed => "Failed to resolve target hostname.",
            Self::MultipleConfigParams => "Multiple differing config parameters are not supported.",
            Self::ForwardDepthExceeded => {
                "Request forwarding depth exceeded; check backend configuration for loops."
            }
            Self::SourceCycleDetected => "Circular nesting detected in url or config parameters.",
            Self::MaskUnsupportedPath => {
                "This endpoint is not supported while node masking is enabled."
            }
            Self::MaskInvalidRequest => "Invalid request parameters for node masking mode.",
            Self::MaskPrepareFailed => "Failed to prepare masked subscription payload.",
            Self::MaskRestoreFailed => "Failed to restore masked subscription response.",
            Self::UpstreamClientError => {
                "Upstream conversion service failed to process the request."
            }
            Self::InvalidPreviewPath => "Unsupported or invalid preview conversion path.",
            Self::MissingQuery => "Missing conversion query parameters.",
            Self::InvalidQuery => "Invalid or oversized conversion query parameters.",
            Self::InvalidShortLinkTarget => "Invalid short-link target URL.",
            Self::ShortLinkCreateFailed => "Failed to create short link. Please try again later.",
            Self::InvalidConfigUrl => "Invalid rule configuration URL.",
            Self::RuleNotFound => "Rule not found.",
            Self::RuleInspectFailed => "Failed to inspect rule configuration.",
            Self::ProjectRulesDisabled => "Project rule catalog is disabled.",
        }
    }
}

pub fn code_for_status(status: StatusCode) -> PublicErrorCode {
    match status {
        StatusCode::BAD_REQUEST => PublicErrorCode::BadRequest,
        StatusCode::FORBIDDEN => PublicErrorCode::Forbidden,
        StatusCode::NOT_FOUND => PublicErrorCode::NotFound,
        StatusCode::METHOD_NOT_ALLOWED => PublicErrorCode::MethodNotAllowed,
        StatusCode::GONE => PublicErrorCode::Gone,
        StatusCode::PAYLOAD_TOO_LARGE => PublicErrorCode::PayloadTooLarge,
        StatusCode::TOO_MANY_REQUESTS => PublicErrorCode::RateLimited,
        StatusCode::BAD_GATEWAY => PublicErrorCode::BadGateway,
        StatusCode::SERVICE_UNAVAILABLE => PublicErrorCode::ServiceUnavailable,
        s if s.is_server_error() => PublicErrorCode::InternalError,
        _ => PublicErrorCode::BadRequest,
    }
}

pub fn from_outbound_error(err: OutboundError) -> (StatusCode, PublicErrorCode, &'static str) {
    let code = err.code();
    (StatusCode::BAD_REQUEST, code, err.message())
}

fn contains_han(text: &str) -> bool {
    text.chars().any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch))
}

fn safe_english_message(code: PublicErrorCode, message: Option<&str>) -> String {
    let Some(raw) = message.map(str::trim).filter(|s| !s.is_empty()) else {
        return code.default_message().to_string();
    };
    let translated = crate::i18n::to_english(raw);
    let trimmed = translated.trim();
    if trimmed.is_empty() || contains_han(trimmed) {
        code.default_message().to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn public_error_body_bytes(
    status: StatusCode,
    code: PublicErrorCode,
    message: Option<&str>,
) -> Vec<u8> {
    let error = safe_english_message(code, message);
    let payload = json!({
        "code": code.as_str(),
        "error": error,
        "status": status.as_u16(),
    });
    serde_json::to_vec(&payload).unwrap_or_else(|_| {
        format!(
            "{{\"code\":\"{}\",\"error\":\"{}\",\"status\":{}}}",
            code.as_str(),
            code.default_message(),
            status.as_u16()
        )
        .into_bytes()
    })
}

pub fn public_json_error(
    status: StatusCode,
    code: PublicErrorCode,
    message: Option<&str>,
) -> Response {
    public_json_error_with_head(status, code, message, false)
}

pub fn public_json_error_with_head(
    status: StatusCode,
    code: PublicErrorCode,
    message: Option<&str>,
    head_only: bool,
) -> Response {
    let bytes = public_error_body_bytes(status, code, message);
    let len = bytes.len();
    let body = if head_only {
        Body::empty()
    } else {
        Body::from(bytes)
    };
    let mut res = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CONTENT_LENGTH, len)
        .header(header::CACHE_CONTROL, "no-store")
        .body(body)
        .unwrap();
    res.headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    res
}

pub fn public_cached_json_error(
    status: u16,
    code: PublicErrorCode,
    message: Option<&str>,
) -> CachedResponse {
    let status_code = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    let bytes = public_error_body_bytes(status_code, code, message);
    CachedResponse {
        status: status_code.as_u16(),
        headers: vec![
            ("content-type".into(), "application/json; charset=utf-8".into()),
            ("cache-control".into(), "no-store".into()),
        ],
        body: Bytes::from(bytes),
    }
}

pub async fn normalize_public_json_error(
    res: Response,
    fallback_code: PublicErrorCode,
) -> Response {
    let status = res.status();
    if !status.is_client_error() && !status.is_server_error() {
        return res;
    }
    let (_, body) = res.into_parts();
    let bytes = axum::body::to_bytes(body, 256 * 1024)
        .await
        .unwrap_or_default();
    let parsed_json = serde_json::from_slice::<serde_json::Value>(&bytes).ok();
    let extracted_msg = parsed_json
        .as_ref()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()))
        .map(str::to_string)
        .or_else(|| {
            if parsed_json.is_some() {
                None
            } else {
                let text = String::from_utf8_lossy(&bytes).trim().to_string();
                (!text.is_empty()).then_some(text)
            }
        });
    let code = if fallback_code == PublicErrorCode::RuleInspectFailed {
        match status {
            StatusCode::NOT_FOUND => PublicErrorCode::RuleNotFound,
            StatusCode::TOO_MANY_REQUESTS => PublicErrorCode::RateLimited,
            _ => fallback_code,
        }
    } else {
        fallback_code
    };
    public_json_error(status, code, extracted_msg.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_error_envelope_has_code_english_error_and_status() {
        let bytes = public_error_body_bytes(StatusCode::NOT_FOUND, PublicErrorCode::NotFound, None);
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["code"], "not_found");
        assert_eq!(value["error"], "Resource not found.");
        assert_eq!(value["status"], 404);
    }

    #[test]
    fn untranslated_han_falls_back_to_default_english_message() {
        let bytes = public_error_body_bytes(
            StatusCode::BAD_REQUEST,
            PublicErrorCode::BadRequest,
            Some("这是一段未收录的中文错误测试信息"),
        );
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["code"], "bad_request");
        assert_eq!(value["error"], "Bad request.");
        assert!(!contains_han(value["error"].as_str().unwrap()));
    }

    #[test]
    fn head_json_error_keeps_content_length_and_empty_body() {
        let res = public_json_error_with_head(
            StatusCode::GONE,
            PublicErrorCode::Gone,
            None,
            true,
        );
        assert_eq!(res.status(), StatusCode::GONE);
        assert_eq!(
            res.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json; charset=utf-8"
        );
        assert_eq!(res.headers().get(header::CACHE_CONTROL).unwrap(), "no-store");
        let len: usize = res
            .headers()
            .get(header::CONTENT_LENGTH)
            .unwrap()
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(len > 0);
    }

    #[test]
    fn outbound_error_maps_to_expected_public_error_code() {
        let (status, code, msg) = from_outbound_error(OutboundError::BlockedMetadata);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(code, PublicErrorCode::SsrfMetadataBlocked);
        assert!(!contains_han(msg));
    }
}
