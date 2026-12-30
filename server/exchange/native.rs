//! v1 is a one-hop conversion protocol, not a general URL proxy. Only the origin
//! gateway owns the restoration map and applies the selected rule's postprocessor.
use super::{Failure, backends, cascade, rules::RuleSnapshot, transport};
use crate::{
    app::AppState, cache::CachedResponse, net_guard::read_response_bytes_limited, upstream::Backend,
};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::SocketAddr, time::Duration};

const VERSION: u8 = 1;
pub(super) const LIMIT: usize = 16 * 1024 * 1024;
const CAP: &str = "/api/exchange/v1/capabilities";
const SUBMIT: &str = "/api/exchange/v1/convert";
pub(super) const TARGETS: &[&str] = &["clash", "mihomo", "clashr"];
pub(super) const MAX_SOURCES: usize = 16;
pub(super) const MAX_NODES: usize = 3000;
pub(super) const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
pub(super) const V2_PROTOCOLS: &[&str] = &[
    "ss",
    "ssr",
    "vmess",
    "vless",
    "trojan",
    "hysteria",
    "hysteria2",
    "tuic",
    "anytls",
    "socks5",
    "http",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Payload {
    pub(super) version: u8,
    pub target: String,
    pub sources: Vec<String>,
    pub options: BTreeMap<String, String>,
    pub rule: Option<RuleSnapshot>,
}

pub(super) fn validate_sources(sources: &[String], v2: bool) -> Result<(), Failure> {
    if sources.is_empty()
        || sources.len() > 16
        || sources.iter().map(String::len).sum::<usize>() > 8 * 1024 * 1024
    {
        return Err(Failure::LARGE);
    }
    if sources.iter().any(|src| {
        if v2 {
            !crate::node_mask::validate_v2_body(src.as_bytes())
        } else {
            !crate::node_mask::validate_snapshot_body(src.as_bytes())
        }
    }) {
        return Err(Failure::INVALID);
    }
    if sources
        .iter()
        .map(|s| s.lines().filter(|l| l.starts_with("- ")).count())
        .sum::<usize>()
        > 3000
    {
        return Err(Failure::LARGE);
    }
    Ok(())
}

impl Payload {
    fn validate_options(options: &BTreeMap<String, String>) -> Result<(), Failure> {
        for (k, v) in options {
            if !matches!(
                k.as_str(),
                "emoji"
                    | "udp"
                    | "xudp"
                    | "tfo"
                    | "scv"
                    | "fdn"
                    | "append_type"
                    | "tls13"
                    | "sort"
                    | "new_name"
                    | "clash.doh"
                    | "expand"
                    | "list"
                    | "insert"
            ) || !matches!(v.as_str(), "true" | "false" | "1" | "0")
            {
                return Err(Failure::INVALID);
            }
            if k == "insert" && matches!(v.as_str(), "1" | "true") {
                return Err(Failure::UNSUPPORTED);
            }
        }
        Ok(())
    }
    pub(super) fn validate(&self) -> Result<(), Failure> {
        if self.version != VERSION || !TARGETS.contains(&self.target.as_str()) {
            return Err(Failure::TARGET);
        }
        validate_sources(&self.sources, false)?;
        Self::validate_options(&self.options)?;
        if let Some(rule) = &self.rule {
            rule.validate()?;
        }
        Ok(())
    }
    pub(super) fn options(query: &str) -> Result<BTreeMap<String, String>, Failure> {
        let mut options = BTreeMap::new();
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            let name = k.to_ascii_lowercase();
            match name.as_str() {
                "url" | "config" | "target" | "filename" | "token" => continue,
                "interval" if v.parse::<u32>().is_ok() => continue,
                "exclude" | "include" | "rename" | "dev_id" if v.is_empty() => continue,
                "surge.doh" | "singbox.ipv6" => continue,
                "insert" if v == "true" || v == "1" => return Err(Failure::UNSUPPORTED),
                _ => {
                    if options.insert(name, v.into_owned()).is_some() {
                        return Err(Failure::INVALID);
                    }
                }
            }
        }
        options.insert("emoji".into(), "false".into());
        Self::validate_options(&options).map_err(|_| Failure::UNSUPPORTED)?;
        Ok(options)
    }
    pub(super) fn build(
        target: &str,
        query: &str,
        sources: &[(String, bytes::Bytes)],
        rule: Option<RuleSnapshot>,
    ) -> Result<Self, Failure> {
        let options = Self::options(query)?;
        let sources = sources
            .iter()
            .map(|(prefix, b)| {
                if !prefix.is_empty() {
                    return Err(Failure::UNSUPPORTED);
                }
                String::from_utf8(b.to_vec()).map_err(|_| Failure::INVALID)
            })
            .collect::<Result<_, _>>()?;
        let payload = Self {
            version: VERSION,
            target: target.into(),
            sources,
            options,
            rule,
        };
        payload.validate().map_err(|e| {
            if e == Failure::INVALID {
                Failure::UNSUPPORTED
            } else {
                e
            }
        })?;
        Ok(payload)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Capabilities {
    protocol: String,
    pub version: u8,
    access: String,
    pub rule_snapshot: bool,
    pub targets: Vec<String>,
    pub max_bytes: usize,
    pub ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    #[serde(default)]
    pub max_sources: usize,
    #[serde(default)]
    pub max_nodes: usize,
    #[serde(default)]
    pub max_source_bytes: usize,
    #[serde(default)]
    pub protocols: Vec<String>,
}
async fn capabilities(
    State(state): State<AppState>,
    uri: axum::http::Uri,
    headers: axum::http::HeaderMap,
) -> Result<Response, Failure> {
    let access = state.exchange.access.mode();
    if access == "disabled" || !state.get_settings().public_convert_enabled {
        return Err(Failure::DISABLED);
    }
    let v2 = uri.path() == super::v2::CAP;
    let targets = if v2 { super::formats::TARGETS } else { TARGETS };
    let features = if v2 {
        super::formats::FEATURES
            .iter()
            .map(|s| s.to_string())
            .collect()
    } else {
        Vec::new()
    };
    let mut caps = Capabilities {
        protocol: "subgate".into(),
        version: if v2 { 2 } else { 1 },
        access,
        rule_snapshot: true,
        targets: targets.iter().map(|s| s.to_string()).collect(),
        features,
        max_bytes: LIMIT,
        max_sources: 16,
        max_nodes: 3000,
        max_source_bytes: 8 * 1024 * 1024,
        protocols: [
            "ss",
            "ssr",
            "vmess",
            "vless",
            "trojan",
            "hysteria",
            "hysteria2",
            "tuic",
            "anytls",
            "socks5",
        ]
        .iter()
        .copied()
        .chain(v2.then_some("http"))
        .map(|s| s.to_string())
        .collect(),
        ready: backends::has_executor(&state),
        reason: None,
    };
    if v2 {
        let path = cascade::Trace::probe(&state, &headers)?;
        cascade::advertise(&state, &mut caps, &path).await;
    }
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(caps)).into_response())
}

async fn convert(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    request: Request,
) -> Result<Response, Failure> {
    let started = std::time::Instant::now();
    let (parts, body) = request.into_parts();
    let settings = state.get_settings();
    let ip = crate::app::public_client_ip(&state, &settings, &parts.headers, addr);
    let _permit = state
        .exchange
        .access
        .authorize(&state, &parts.headers, &ip)?;
    if parts.uri.query().is_some()
        || parts.headers.contains_key(header::CONTENT_ENCODING)
        || parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .map(str::trim)
            != Some("application/json")
    {
        return Err(Failure::INVALID);
    }
    let parsed = crate::parser::parse_subscription_request("/sub", "");
    let user_agent = parts
        .headers
        .get(header::USER_AGENT)
        .and_then(|s| s.to_str().ok())
        .unwrap_or_default();
    let decision = state.guard.evaluate(&ip, user_agent, &parsed, &settings);
    if !decision.allowed {
        return Err(if decision.status_code == 429 {
            Failure::new(429, "rate_limited", true)
        } else {
            Failure::new(403, "access_denied", false)
        });
    }
    // Reserve the declared body size before buffering. Unknown-length uploads reserve the full limit.
    let bytes = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|n| n.to_str().ok()?.parse::<usize>().ok())
        .unwrap_or(LIMIT);
    if bytes > LIMIT {
        return Err(Failure::LARGE);
    }
    let _budget = state
        .exchange
        .input_bytes
        .clone()
        .try_acquire_many_owned(bytes.max(1) as u32)
        .map_err(|_| Failure::BUSY)?;
    let data = tokio::time::timeout(Duration::from_secs(10), to_bytes(body, bytes))
        .await
        .map_err(|_| Failure::TIMEOUT)?
        .map_err(|_| Failure::LARGE)?;
    if parts.uri.path() == super::v2::SUBMIT {
        let job = tokio::task::spawn_blocking(move || {
            let mut item: super::v2::Submission =
                serde_json::from_slice(&data).map_err(|_| Failure::INVALID)?;
            item.validate()?;
            Ok::<_, Failure>(item)
        })
        .await
        .map_err(|_| Failure::INVALID)??;
        return super::v2::receive(&state, &ip, job, started).await;
    }
    let payload = tokio::task::spawn_blocking(move || {
        let payload: Payload = serde_json::from_slice(&data).map_err(|_| Failure::INVALID)?;
        payload.validate()?;
        Ok::<_, Failure>(payload)
    })
    .await
    .map_err(|_| Failure::INVALID)??;
    let response = transport::receive(&state, &ip, &payload).await?;
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(response.body))
        .unwrap())
}

pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route(super::v2::CAP, get(capabilities))
        .route(super::v2::SUBMIT, post(convert))
        .route(CAP, get(capabilities))
        .route(SUBMIT, post(convert))
}

fn endpoint(b: &Backend, path: &str) -> Result<String, Failure> {
    let url = url::Url::parse(&b.url).map_err(|_| Failure::UNSUPPORTED)?;
    if url.scheme() != "https"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Failure::UNSUPPORTED);
    }
    Ok(format!("{}{path}", b.url.trim_end_matches('/')))
}

// Never relay peer-provided text, URLs or arbitrary reason strings to operators.
async fn response_reason(res: reqwest::Response) -> Option<String> {
    #[derive(Deserialize)]
    struct Reason {
        reason: String,
        status: u16,
    }
    let status = res.status().as_u16();
    let bytes = read_response_bytes_limited(res, 8192).await.ok()?;
    let error: Reason = serde_json::from_slice(&bytes).ok()?;
    (error.status == status).then_some(error.reason)
}

fn cascade_failure(reason: Option<&str>, direct: bool) -> Option<Failure> {
    match reason? {
        // Older receivers used cascade_limit for any repeated marker. On the
        // first probe the only marker is ours; a relay cannot make that claim.
        "backend_self_reference" | "cascade_limit" if direct => Some(Failure::SELF),
        "backend_self_reference" | "cascade_limit" | "cascade_loop" => Some(Failure::CYCLE),
        "cascade_depth_exceeded" => Some(Failure::DEPTH),
        _ => None,
    }
}

pub(super) async fn discover(
    s: &AppState,
    b: &Backend,
    transit: Option<cascade::Trace>,
) -> Result<Capabilities, Failure> {
    // Fall back only when the v2 route is not implemented. Never treat an authentication,
    // transport, schema or capacity failure as permission to send a less protected request.
    for (version, path) in [(2, super::v2::CAP), (1, CAP)] {
        if version == 1 && transit.is_some() {
            return Err(Failure::PROTOCOL);
        }
        let mut request = s.exchange.http.get(endpoint(b, path)?);
        if version == 2 {
            let route = transit
                .clone()
                .unwrap_or_else(|| cascade::Trace::origin(s, Duration::from_secs(6)));
            request = request.header(
                cascade::HEADER,
                serde_json::to_string(&route).map_err(|_| Failure::INVALID)?,
            );
        }
        let res = request.send().await.map_err(|_| Failure::UNAVAILABLE)?;
        let status = res.status().as_u16();
        if matches!(status, 404 | 405) {
            if status == 404
                && response_reason(res).await.as_deref() == Some(Failure::DISABLED.reason)
            {
                return Err(Failure::new(503, Failure::DISABLED.reason, false));
            }
            continue;
        }
        if !res.status().is_success() {
            return Err(match status {
                401 | 403 => Failure::AUTH,
                422 if version == 2 => {
                    cascade_failure(response_reason(res).await.as_deref(), transit.is_none())
                        .unwrap_or(Failure::BAD_CAPS)
                }
                429 => Failure::BUSY,
                500..=599 => Failure::UNAVAILABLE,
                _ => Failure::BAD_CAPS,
            });
        }
        let bytes = read_response_bytes_limited(res, 8192)
            .await
            .map_err(|_| Failure::BAD_CAPS)?;
        let mut caps: Capabilities =
            serde_json::from_slice(&bytes).map_err(|_| Failure::BAD_CAPS)?;
        if caps.protocol != "subgate"
            || caps.version != version
            || caps.max_bytes == 0
            || !matches!(caps.access.as_str(), "public" | "credential")
            || version == 2 && !caps.features.iter().any(|f| f == super::v2::IDENTITY)
        {
            return Err(Failure::BAD_CAPS);
        }
        if caps.access == "credential" && backends::credential(s, b)?.is_none() {
            return Err(Failure::AUTH);
        }
        if !caps.ready {
            let reason =
                cascade_failure(caps.reason.as_deref(), false).unwrap_or(Failure::NO_EXECUTOR);
            // Preserve the existing unavailable status for a valid but unready remote.
            return Err(Failure::new(503, reason.reason, reason.retryable));
        }
        caps.targets.retain(|t| {
            if version == 1 {
                TARGETS.contains(&t.as_str())
            } else {
                super::formats::TARGETS.contains(&t.as_str())
            }
        });
        caps.features
            .retain(|f| super::formats::FEATURES.contains(&f.as_str()));
        caps.max_bytes = caps.max_bytes.min(LIMIT);
        if caps.targets.is_empty() {
            return Err(Failure::TARGET);
        }
        if version == 2
            && (caps.max_nodes == 0
                || caps.max_source_bytes == 0
                || caps.max_sources == 0
                || caps.protocols.is_empty())
        {
            return Err(Failure::BAD_CAPS);
        }
        return Ok(caps);
    }
    Err(Failure::PROTOCOL)
}
pub(super) async fn push(
    s: &AppState,
    b: &Backend,
    payload: &Payload,
) -> Result<CachedResponse, Failure> {
    let data = serde_json::to_vec(payload).map_err(|_| Failure::INVALID)?;
    if data.len() > LIMIT {
        return Err(Failure::LARGE);
    }
    let res = submit(s, b, SUBMIT, data, payload.rule.is_some()).await?;
    transport::read(res).await
}

pub(super) async fn submit(
    s: &AppState,
    b: &Backend,
    path: &str,
    data: Vec<u8>,
    has_rule: bool,
) -> Result<reqwest::Response, Failure> {
    let mut req = s
        .exchange
        .http
        .post(endpoint(b, path)?)
        .header(header::CONTENT_TYPE, "application/json")
        .body(data);
    if let Some(key) = backends::credential(s, b)? {
        req = req.bearer_auth(key);
    }
    let res = req.send().await.map_err(|_| Failure::UNAVAILABLE)?;
    if !res.status().is_success() {
        return Err(match res.status().as_u16() {
            401 | 403 => Failure::AUTH,
            404 | 405 => Failure::UNSUPPORTED,
            413 => Failure::LARGE,
            502 if path == super::v2::SUBMIT => Failure::OUTPUT,
            status @ (422 | 503) if path == super::v2::SUBMIT => {
                let reason = response_reason(res).await;
                match cascade_failure(reason.as_deref(), false) {
                    Some(cause) => cause,
                    None if status == 422 => Failure::UNSUPPORTED,
                    None if reason.as_deref() == Some(Failure::NO_EXECUTOR.reason) => {
                        Failure::NO_EXECUTOR
                    }
                    None => Failure::UNAVAILABLE,
                }
            }
            422 if has_rule => Failure::RULE,
            422 => Failure::UNSUPPORTED,
            429 => Failure::BUSY,
            504 => Failure::TIMEOUT,
            500..=599 => Failure::UNAVAILABLE,
            _ => Failure::OUTPUT,
        });
    }
    Ok(res)
}
