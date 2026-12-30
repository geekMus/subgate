//! v1 is a one-hop conversion protocol, not a general URL proxy. Only the origin
//! gateway owns the restoration map and applies the selected rule's postprocessor.
use super::{Failure, backends, rules::RuleSnapshot, transport};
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
const LIMIT: usize = 16 * 1024 * 1024;
const CAP: &str = "/api/exchange/v1/capabilities";
const SUBMIT: &str = "/api/exchange/v1/convert";
const TARGETS: &[&str] = &["clash", "mihomo", "clashr"];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Payload {
    version: u8,
    pub target: String,
    pub sources: Vec<String>,
    pub options: BTreeMap<String, String>,
    pub rule: Option<RuleSnapshot>,
}

impl Payload {
    pub(super) fn validate(&self) -> Result<(), Failure> {
        if self.version != VERSION || !TARGETS.contains(&self.target.as_str()) {
            return Err(Failure::TARGET);
        }
        if self.sources.is_empty()
            || self.sources.len() > 16
            || self.sources.iter().map(String::len).sum::<usize>() > 8 * 1024 * 1024
        {
            return Err(Failure::LARGE);
        }
        if self
            .sources
            .iter()
            .any(|src| !crate::node_mask::validate_snapshot_body(src.as_bytes()))
        {
            return Err(Failure::INVALID);
        }
        if self
            .sources
            .iter()
            .map(|s| s.lines().filter(|l| l.starts_with("- ")).count())
            .sum::<usize>()
            > 3000
        {
            return Err(Failure::LARGE);
        }
        for (k, v) in &self.options {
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
        if let Some(rule) = &self.rule {
            rule.validate()?;
        }
        Ok(())
    }
    pub(super) fn build(
        target: &str,
        query: &str,
        sources: &[(String, bytes::Bytes)],
        rule: Option<RuleSnapshot>,
    ) -> Result<Self, Failure> {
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
        let sources = sources
            .iter()
            .map(|(prefix, b)| {
                if !prefix.is_empty() {
                    return Err(Failure::UNSUPPORTED);
                }
                String::from_utf8(b.to_vec()).map_err(|_| Failure::INVALID)
            })
            .collect::<Result<_, _>>()?;
        // Name-derived decorations must be applied after local restoration.
        options.insert("emoji".into(), "false".into());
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

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Capabilities {
    protocol: String,
    version: u8,
    access: String,
    rule_snapshot: bool,
    targets: Vec<String>,
    max_bytes: usize,
    ready: bool,
}
async fn capabilities(State(state): State<AppState>) -> Result<Response, Failure> {
    let access = state.exchange.access.mode();
    if access == "disabled" || !state.get_settings().public_convert_enabled {
        return Err(Failure::DISABLED);
    }
    let ready = backends::has_executor(&state);
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(Capabilities {
            protocol: "subgate".into(),
            version: VERSION,
            access,
            targets: TARGETS.iter().map(|s| s.to_string()).collect(),
            rule_snapshot: true,
            max_bytes: LIMIT,
            ready,
        }),
    )
        .into_response())
}
async fn convert(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    request: Request,
) -> Result<Response, Failure> {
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
pub(super) async fn discover(s: &AppState, b: &Backend) -> Result<bool, Failure> {
    let res = s
        .exchange
        .http
        .get(endpoint(b, CAP)?)
        .send()
        .await
        .map_err(|_| Failure::UNAVAILABLE)?;
    if !res.status().is_success() {
        return Err(match res.status().as_u16() {
            401 | 403 => Failure::AUTH,
            429 | 500..=599 => Failure::UNAVAILABLE,
            _ => Failure::UNSUPPORTED,
        });
    }
    let bytes = read_response_bytes_limited(res, 8192)
        .await
        .map_err(|_| Failure::UNSUPPORTED)?;
    let caps: Capabilities = serde_json::from_slice(&bytes).map_err(|_| Failure::UNSUPPORTED)?;
    if caps.protocol != "subgate"
        || caps.version != VERSION
        || !caps.targets.iter().any(|t| t == "clash")
        || !matches!(caps.access.as_str(), "public" | "credential")
    {
        return Err(Failure::UNSUPPORTED);
    }
    if caps.access == "credential" && backends::credential(s, b)?.is_none() {
        return Err(Failure::AUTH);
    }
    if !caps.ready {
        return Err(Failure::UNAVAILABLE);
    }
    Ok(caps.rule_snapshot)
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
    let mut req = s
        .exchange
        .http
        .post(endpoint(b, SUBMIT)?)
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
            422 if payload.rule.is_some() => Failure::RULE,
            422 => Failure::UNSUPPORTED,
            429 => Failure::BUSY,
            504 => Failure::TIMEOUT,
            500..=599 => Failure::UNAVAILABLE,
            _ => Failure::OUTPUT,
        });
    }
    transport::read(res).await
}
