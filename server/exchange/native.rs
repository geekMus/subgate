//! Native exchange accepts only anonymous node material. The origin owns restoration and policy.
use super::{Failure, backends, cascade, formats, v2};
use crate::{app::AppState, net_guard::read_response_bytes_limited, upstream::Backend};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{ConnectInfo, Request, State},
    http::header,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, time::Duration};

pub(super) const LIMIT: usize = 16 * 1024 * 1024;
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

pub(super) fn validate_sources(sources: &[String]) -> Result<(), Failure> {
    if sources.is_empty()
        || sources.len() > MAX_SOURCES
        || sources.iter().map(String::len).sum::<usize>() > MAX_SOURCE_BYTES
    {
        return Err(Failure::LARGE);
    }
    if sources
        .iter()
        .any(|src| !crate::node_mask::validate_v2_body(src.as_bytes()))
    {
        return Err(Failure::INVALID);
    }
    if sources
        .iter()
        .map(|s| s.lines().filter(|l| l.starts_with("- ")).count())
        .sum::<usize>()
        > MAX_NODES
    {
        return Err(Failure::LARGE);
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Capabilities {
    protocol: String,
    version: u8,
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
    headers: axum::http::HeaderMap,
) -> Result<Response, Failure> {
    let access = state.exchange.access.mode();
    if access == "disabled" || !state.get_settings().public_convert_enabled {
        return Err(Failure::DISABLED);
    }
    let mut caps = Capabilities {
        protocol: "subgate".into(),
        version: 2,
        access,
        rule_snapshot: true,
        targets: formats::TARGETS.iter().map(|s| s.to_string()).collect(),
        features: formats::FEATURES.iter().map(|s| s.to_string()).collect(),
        max_bytes: LIMIT,
        max_sources: MAX_SOURCES,
        max_nodes: MAX_NODES,
        max_source_bytes: MAX_SOURCE_BYTES,
        protocols: V2_PROTOCOLS.iter().map(|s| s.to_string()).collect(),
        ready: backends::has_executor(&state),
        reason: None,
    };
    let path = cascade::Trace::probe(&state, &headers)?;
    cascade::advertise(&state, &mut caps, &path).await;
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
    let job = tokio::task::spawn_blocking(move || {
        let mut item: v2::Submission =
            serde_json::from_slice(&data).map_err(|_| Failure::INVALID)?;
        item.validate()?;
        Ok::<_, Failure>(item)
    })
    .await
    .map_err(|_| Failure::INVALID)??;
    v2::receive(&state, &ip, job, started).await
}

pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route(v2::CAP, get(capabilities))
        .route(v2::SUBMIT, post(convert))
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
        "backend_self_reference" if direct => Some(Failure::SELF),
        "backend_self_reference" | "cascade_loop" => Some(Failure::CYCLE),
        "cascade_depth_exceeded" => Some(Failure::DEPTH),
        _ => None,
    }
}

pub(super) async fn discover(
    s: &AppState,
    b: &Backend,
    transit: Option<cascade::Trace>,
) -> Result<Capabilities, Failure> {
    let direct = transit.is_none();
    let route = transit.unwrap_or_else(|| cascade::Trace::origin(s, Duration::from_secs(6)));
    let res = s
        .exchange
        .http
        .get(endpoint(b, v2::CAP)?)
        .header(
            cascade::HEADER,
            serde_json::to_string(&route).map_err(|_| Failure::INVALID)?,
        )
        .send()
        .await
        .map_err(|_| Failure::UNAVAILABLE)?;
    if !res.status().is_success() {
        return Err(match res.status().as_u16() {
            401 | 403 => Failure::AUTH,
            404 => {
                if response_reason(res).await.as_deref() == Some(Failure::DISABLED.reason) {
                    Failure::new(503, Failure::DISABLED.reason, false)
                } else {
                    Failure::PROTOCOL
                }
            }
            405 => Failure::PROTOCOL,
            422 => cascade_failure(response_reason(res).await.as_deref(), direct)
                .unwrap_or(Failure::BAD_CAPS),
            429 => Failure::BUSY,
            500..=599 => Failure::UNAVAILABLE,
            _ => Failure::BAD_CAPS,
        });
    }
    let bytes = read_response_bytes_limited(res, 8192)
        .await
        .map_err(|_| Failure::BAD_CAPS)?;
    let mut caps: Capabilities = serde_json::from_slice(&bytes).map_err(|_| Failure::BAD_CAPS)?;
    if caps.protocol != "subgate"
        || caps.version != 2
        || caps.max_bytes == 0
        || !matches!(caps.access.as_str(), "public" | "credential")
        || !caps.features.iter().any(|f| f == v2::IDENTITY)
        || !caps.features.iter().any(|f| f == cascade::FEATURE)
    {
        return Err(Failure::BAD_CAPS);
    }
    if caps.access == "credential" && backends::credential(s, b)?.is_none() {
        return Err(Failure::AUTH);
    }
    if !caps.ready {
        let reason = cascade_failure(caps.reason.as_deref(), false).unwrap_or(Failure::NO_EXECUTOR);
        return Err(Failure::new(503, reason.reason, reason.retryable));
    }
    caps.targets
        .retain(|t| formats::TARGETS.contains(&t.as_str()));
    caps.features
        .retain(|f| formats::FEATURES.contains(&f.as_str()));
    caps.max_bytes = caps.max_bytes.min(LIMIT);
    if caps.targets.is_empty() {
        return Err(Failure::TARGET);
    }
    if caps.max_nodes == 0
        || caps.max_source_bytes == 0
        || caps.max_sources == 0
        || caps.protocols.is_empty()
    {
        return Err(Failure::BAD_CAPS);
    }
    Ok(caps)
}

pub(super) async fn submit(
    s: &AppState,
    b: &Backend,
    data: Vec<u8>,
) -> Result<reqwest::Response, Failure> {
    let mut req = s
        .exchange
        .http
        .post(endpoint(b, v2::SUBMIT)?)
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
            502 => Failure::OUTPUT,
            status @ (422 | 503) => {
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
            429 => Failure::BUSY,
            504 => Failure::TIMEOUT,
            500..=599 => Failure::UNAVAILABLE,
            _ => Failure::OUTPUT,
        });
    }
    Ok(res)
}
