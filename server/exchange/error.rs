use crate::cache::CachedResponse;
use axum::{
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use rand::RngExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    pub status: u16,
    pub reason: &'static str,
    pub retryable: bool,
}

impl Failure {
    pub const fn new(status: u16, reason: &'static str, retryable: bool) -> Self {
        Self {
            status,
            reason,
            retryable,
        }
    }
    pub const BUSY: Self = Self::new(503, "capacity_exhausted", true);
    pub const INVALID: Self = Self::new(400, "invalid_payload", false);
    pub const LARGE: Self = Self::new(413, "payload_too_large", false);
    pub const UNAVAILABLE: Self = Self::new(503, "backend_unavailable", true);
    pub const UNREACHABLE: Self = Self::new(503, "callback_unreachable", true);
    pub const UNSUPPORTED: Self = Self::new(422, "backend_capability_missing", false);
    pub const SELF: Self = Self::new(422, "backend_self_reference", false);
    pub const CYCLE: Self = Self::new(422, "cascade_loop", false);
    pub const DEPTH: Self = Self::new(422, "cascade_depth_exceeded", false);
    pub const NO_EXECUTOR: Self = Self::new(503, "backend_no_executor", true);
    pub const PROTOCOL: Self = Self::new(422, "native_protocol_missing", false);
    pub const BAD_CAPS: Self = Self::new(422, "backend_capability_invalid", false);
    pub const RULE: Self = Self::new(422, "rule_snapshot_unsupported", false);
    pub const AUTH: Self = Self::new(503, "backend_auth_required", false);
    pub const TIMEOUT: Self = Self::new(504, "backend_timeout", true);
    pub const OUTPUT: Self = Self::new(502, "conversion_result_invalid", false);
    pub const TARGET: Self = Self::new(422, "target_unsupported", false);
    pub const DISABLED: Self = Self::new(404, "service_disabled", false);

    /// A direct 422 can travel back as a valid peer's ready=false (503).
    /// Only the stable cause survives that boundary, not the transport status.
    pub(super) fn relay_cause(self) -> Option<Self> {
        if self.reason == Self::SELF.reason || self.reason == Self::CYCLE.reason {
            Some(Self::CYCLE)
        } else if self.reason == Self::DEPTH.reason {
            Some(Self::DEPTH)
        } else {
            None
        }
    }

    pub fn cached(self) -> CachedResponse {
        let (code, message) = match self.status {
            401 => (
                "credential_required",
                "A valid conversion credential is required.",
            ),
            403 => ("forbidden", "Access denied."),
            404 => ("not_found", "Service is not available."),
            410 => ("gone", "The link has reached its access limit."),
            500 => ("internal_error", "Internal server error."),
            413 => (
                "payload_too_large",
                "Conversion payload exceeds the service limit.",
            ),
            422 if self.reason == "rule_dependency_unsupported" => (
                "conversion_unsupported",
                "A rule dependency is unsupported. Check the selected rule and its lists.",
            ),
            422 => (
                "conversion_unsupported",
                "No compatible backend for the requested conversion.",
            ),
            429 => ("rate_limited", "Too many requests. Try again later."),
            502 => ("bad_gateway", "Conversion result could not be verified."),
            503 if !self.retryable => (
                "service_unavailable",
                "Conversion is unavailable. Contact the service administrator.",
            ),
            503 => (
                "service_unavailable",
                "Conversion service is temporarily unavailable.",
            ),
            504 => ("gateway_timeout", "Conversion timed out. Try again later."),
            _ => ("bad_request", "Invalid conversion request."),
        };
        let code = match self.reason {
            "mask_prepare_failed" => {
                crate::public_error::PublicErrorCode::MaskPrepareFailed.as_str()
            }
            "mask_restore_failed" => {
                crate::public_error::PublicErrorCode::MaskRestoreFailed.as_str()
            }
            _ => code,
        };
        let id = format!("{:032x}", rand::rng().random::<u128>());
        let mut headers = vec![
            (
                "content-type".into(),
                "application/json; charset=utf-8".into(),
            ),
            ("cache-control".into(), "no-store".into()),
            ("x-request-id".into(), id.clone()),
        ];
        if self.status == 401 {
            headers.push(("www-authenticate".into(), "Bearer".into()));
        }
        if self.retryable && matches!(self.status, 429 | 503) {
            headers.push(("retry-after".into(), "30".into()));
        }
        CachedResponse {status:self.status,headers,body: Bytes::from(serde_json::json!({"status":self.status,"code":code,"reason":self.reason,"error":message,"retryable":self.retryable,"requestId":id}).to_string())}
    }
}
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let data = self.cached();
        let mut res = Response::builder()
            .status(StatusCode::from_u16(self.status).unwrap_or(StatusCode::BAD_GATEWAY));
        for (name, value) in data.headers {
            res = res.header(name, value);
        }
        res.header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .body(data.body.into())
            .unwrap()
    }
}
