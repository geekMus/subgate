pub(crate) mod aggregate_sources;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::Response;
use bytes::Bytes;
use serde::Serialize;
use url::form_urlencoded;

use crate::app::AppState;
use crate::cache::{CachedHit, CachedResponse, FlightResult, FlightRole, ResponseMeta};
use crate::db::now_ms;
use crate::models::{AttemptRecord, NewRequestLog, RequestAction, SubscriptionUserInfo};
use crate::parser::{
    ParsedSubRequest, ResponseKind, classify_upstream_response, extract_node_count,
    parse_subscription_request, parse_subscription_userinfo, rewrite_auto_target_query,
    rewrite_config_query,
};
use crate::upstream::SelectionContext;

pub fn is_guarded_path(path: &str) -> bool {
    matches!(
        path,
        "/sub"
            | "/getprofile"
            | "/getruleset"
            | "/render"
            | "/convert"
            | "/qx-rewrite"
            | "/qx-script"
            | "/sub2clashr"
            | "/surge2clash"
    )
}

/// 校验公开预览请求路径：仅允许现有公开转换路径白名单，拒绝绝对 URL 或异常字符。
pub fn validate_public_preview_path(raw: &str) -> Result<&str, &'static str> {
    let path = raw.trim();
    if path.is_empty() {
        return Err("Conversion path is required.");
    }
    if path.contains("://")
        || path.starts_with("//")
        || path.contains('?')
        || path.contains('#')
        || path.contains('\\')
        || path.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err("Only relative public conversion paths on this gateway are allowed.");
    }
    if !is_guarded_path(path) {
        return Err("Unsupported preview conversion path.");
    }
    Ok(path)
}

pub fn is_blocked_public_admin_path(path: &str) -> bool {
    matches!(path, "/readconf" | "/updateconf" | "/refreshrules" | "/flushcache")
}

fn is_hop_by_hop(name: &str) -> bool {
    const HOP_BY_HOP: &[&str] = &[
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        "host",
        "content-length",
    ];
    HOP_BY_HOP
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

fn is_blocked_forward_header(name: &str) -> bool {
    const BLOCKED: &[&str] = &[
        "cookie",
        "authorization",
        "x-forwarded-for",
        "x-real-ip",
        "forwarded",
        "user-agent",
        // Strip the legacy anti-nesting marker and the internal depth marker
        // supplied by clients; forwarding adds its own depth value.
        "x-subgate-hop",
        "x-subgate-depth",
        "referer",
    ];
    BLOCKED
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

const BROWSER_FALLBACK_USER_AGENT: &str = "clash-verge/v2.6.0";
const MAX_EMPTY_NODE_RETRIES_PER_REQUEST: usize = 16;

const PROXY_CLIENT_MARKERS: &[&str] = &[
    "clash",
    "mihomo",
    "flclash",
    "verge",
    "shadowrocket",
    "surge",
    "loon",
    "quantumult",
    "sing-box",
    "singbox",
    "v2ray",
    "stash",
    "nekobox",
    "nekoray",
    "hiddify",
    "karing",
    "egern",
    "subconverter",
    "sub-store",
    "substore",
];

fn is_proxy_client_ua(ua_lower: &str) -> bool {
    PROXY_CLIENT_MARKERS
        .iter()
        .any(|marker| ua_lower.contains(marker))
}

fn should_rewrite_browser_ua(ua: &str) -> bool {
    let ua_lower = ua.trim_start().to_ascii_lowercase();
    ua_lower.starts_with("mozilla/") && !is_proxy_client_ua(&ua_lower)
}

/// 判断请求是否来自常见浏览器（用于聚合分组禁止浏览器访问与浏览器在线预览）。
/// 已知代理客户端即使携带 `Mozilla/` 也不会被误判为浏览器。
pub(crate) fn is_browser_request(headers: &HeaderMap) -> bool {
    let ua = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .trim();
    let ua_lower = ua.to_ascii_lowercase();
    if is_proxy_client_ua(&ua_lower) {
        return false;
    }
    if headers
        .get("sec-fetch-mode")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("navigate"))
        || headers
            .get("sec-fetch-dest")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.eq_ignore_ascii_case("document"))
    {
        return true;
    }
    if ua_lower.starts_with("mozilla/") {
        return true;
    }
    headers
        .get(axum::http::header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().contains("text/html"))
}

pub(crate) fn upstream_user_agent(headers: &HeaderMap) -> Option<HeaderValue> {
    let value = headers.get("user-agent")?;
    let is_browser = value
        .to_str()
        .map(should_rewrite_browser_ua)
        .unwrap_or(false);
    if is_browser {
        Some(HeaderValue::from_static(BROWSER_FALLBACK_USER_AGENT))
    } else {
        Some(value.clone())
    }
}

fn header_first_token<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(',').next().unwrap_or("").trim())
        .filter(|value| !value.is_empty())
}

fn sanitize_request_host(raw: &str) -> Option<String> {
    let host = raw.trim();
    if host.is_empty() || host.len() > 255 {
        return None;
    }
    if host
        .bytes()
        .any(|c| c.is_ascii_control() || c.is_ascii_whitespace() || matches!(c, b'/' | b'?' | b'#' | b'@' | b'\\'))
    {
        return None;
    }
    Some(host.to_string())
}

pub(crate) fn extract_url_origin(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?;
    let host_port = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    Some(format!("{}://{host_port}", parsed.scheme()))
}

pub(crate) fn is_loopback_origin(origin: &str) -> bool {
    let Ok(parsed) = url::Url::parse(origin) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    lower == "localhost"
        || lower == "::1"
        || lower == "0.0.0.0"
        || lower.starts_with("127.")
}

pub(crate) fn is_trusted_callback_origin(
    origin: &str,
    state: &AppState,
    settings: &crate::models::RuntimeSettings,
    peer_trusted_proxy: bool,
) -> bool {
    let Ok(parsed) = url::Url::parse(origin) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower_host = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if matches!(
        lower_host.as_str(),
        "metadata.google.internal"
            | "metadata.goog"
            | "metadata"
            | "instance-data"
            | "instance-data.ec2.internal"
            | "metadata.azure.internal"
    ) {
        return false;
    }
    if let Ok(ip) = lower_host.parse::<std::net::IpAddr>() {
        let blocked_always = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || v4.is_broadcast()
                    || v4 == std::net::Ipv4Addr::new(100, 100, 100, 200)
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_unicast_link_local()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || v6 == std::net::Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254)
            }
        };
        if blocked_always {
            return false;
        }
    }
    let matches_base = |raw: &str| {
        extract_url_origin(raw)
            .and_then(|o| url::Url::parse(&o).ok())
            .is_some_and(|base| {
                base.host_str()
                    .is_some_and(|bh| bh.eq_ignore_ascii_case(host))
                    && base.port_or_known_default() == parsed.port_or_known_default()
            })
    };
    if matches_base(&settings.public_base_url) {
        return true;
    }
    if is_loopback_origin(origin) {
        let port = parsed.port_or_known_default().unwrap_or(0);
        return state.config.port == 0 || port == state.config.port;
    }
    if !peer_trusted_proxy {
        return false;
    }
    if let Ok(ip) = lower_host.parse::<std::net::IpAddr>() {
        let is_private_literal = match ip {
            std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_loopback(),
            std::net::IpAddr::V6(v6) => v6.is_unique_local() || v6.is_loopback(),
        };
        if is_private_literal {
            return false;
        }
    }
    true
}

fn docker_internal_callback_origin_from_hostname(hostname: &str, port: u16) -> Option<String> {
    let host = hostname.trim();
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return None;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>()
        && ip.is_loopback()
    {
        return None;
    }
    Some(format!("http://{host}:{port}"))
}

fn docker_internal_callback_origin(port: u16) -> Option<String> {
    if !std::path::Path::new("/.dockerenv").exists() {
        return None;
    }
    let hostname = std::env::var("HOSTNAME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())?;
    docker_internal_callback_origin_from_hostname(&hostname, port)
}

pub(crate) fn resolve_service_callback_origin_for_peer(
    state: &AppState,
    settings: &crate::models::RuntimeSettings,
    headers: &HeaderMap,
    peer_trusted_proxy: bool,
) -> String {
    if state.pool.has_enabled_managed_backend()
        && let Some(origin) = docker_internal_callback_origin(state.config.port)
    {
        return origin;
    }
    let req_url = build_request_url(headers, "/", "", peer_trusted_proxy);
    if let Some(origin) = extract_url_origin(&req_url)
        && is_trusted_callback_origin(&origin, state, settings, peer_trusted_proxy)
    {
        return origin;
    }
    let public_base = settings.public_base_url.trim().trim_end_matches('/');
    if !public_base.is_empty() {
        return public_base.to_string();
    }
    format!("http://127.0.0.1:{}", state.config.port)
}

/// Only a configured reverse proxy may supply the client-facing scheme and host.
pub(crate) fn request_origin(headers: &HeaderMap, trust_forwarded: bool) -> Option<String> {
    let host = if trust_forwarded {
        header_first_token(headers, "x-forwarded-host").or_else(|| header_first_token(headers, "host"))
    } else {
        header_first_token(headers, "host")
    };
    let scheme = if trust_forwarded {
        header_first_token(headers, "x-forwarded-proto")
            .filter(|value| value.eq_ignore_ascii_case("http") || value.eq_ignore_ascii_case("https"))
            .map(|value| if value.eq_ignore_ascii_case("https") { "https" } else { "http" })
            .unwrap_or("http")
    } else {
        "http"
    };
    let host = host.and_then(sanitize_request_host)?;
    Some(format!("{scheme}://{host}"))
}

fn build_request_url(
    headers: &HeaderMap,
    path: &str,
    query_raw: &str,
    trust_forwarded: bool,
) -> String {
    let mut url = request_origin(headers, trust_forwarded).unwrap_or_default();
    url.push_str(path);
    if !query_raw.is_empty() {
        url.push('?');
        url.push_str(query_raw);
    }
    url
}

fn cache_key_for(
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    policy_fingerprint: Option<&str>,
) -> String {
    let user_agent: Cow<'_, str> = match headers.get("user-agent") {
        Some(value) => match value.to_str() {
            Ok(ua) => {
                if should_rewrite_browser_ua(ua) {
                    Cow::Borrowed(BROWSER_FALLBACK_USER_AGENT)
                } else {
                    Cow::Borrowed(ua)
                }
            }
            Err(_) => Cow::Owned(String::from_utf8_lossy(value.as_bytes()).into_owned()),
        },
        None => Cow::Borrowed(""),
    };
    let mut key = String::with_capacity(path.len() + query_raw.len() + user_agent.len() + 8);
    key.push_str(path);
    key.push('?');
    key.push_str(query_raw);
    key.push_str("\nua=");
    key.push_str(&user_agent);
    if let Some(fingerprint) = policy_fingerprint {
        key.push_str("\nregion-policy=");
        key.push_str(fingerprint);
    }
    key
}

fn builtin_region_policy_fingerprint(
    rule: &crate::builtin_rules::BuiltinRule,
    settings: &crate::models::RuntimeSettings,
) -> String {
    let profile_json = serde_json::to_string(&settings.rule_postprocess).unwrap_or_default();
    let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
    sha2::Digest::update(&mut hasher, profile_json.as_bytes());
    let profile_hash = hex::encode(sha2::Digest::finalize(hasher));
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        rule.id,
        crate::builtin_rules::asset_hash(rule),
        settings.region_policy_geo_fallback,
        settings.region_priority.join(","),
        settings.geo_mode,
        settings.geo_local_db_path,
        profile_hash
    )
}

fn policy_fingerprint_for(
    parsed: &ParsedSubRequest,
    settings: &crate::models::RuntimeSettings,
    dynamic_rule: Option<&crate::rule_center::DynamicRule>,
) -> Option<String> {
    if let Some(rule) = dynamic_rule {
        return Some(crate::rule_center::dynamic_rule_cache_fingerprint(
            rule, settings,
        ));
    }
    if !settings.builtin_rules_enabled {
        return None;
    }
    crate::builtin_rules::rule_from_config_url(&parsed.config_url)
        .map(|rule| builtin_region_policy_fingerprint(rule, settings))
}

fn collect_response_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    let mut out = Vec::with_capacity(headers.len());
    for (name, value) in headers.iter() {
        if is_hop_by_hop(name.as_str()) {
            continue;
        }
        if let Ok(v) = value.to_str() {
            out.push((name.as_str().to_string(), v.to_string()));
        }
    }
    out
}

fn header_from_pairs<'a>(headers: &'a [(String, String)], key: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

fn sample_text(bytes: &[u8]) -> String {
    let sample = &bytes[..bytes.len().min(300)];
    String::from_utf8_lossy(sample).trim().to_string()
}

fn response_from_cached(
    cached: &CachedResponse,
    action: &str,
    attempts: usize,
    cache_header: Option<&str>,
) -> Response {
    let mut builder =
        Response::builder().status(StatusCode::from_u16(cached.status).unwrap_or(StatusCode::OK));
    for (name, value) in &cached.headers {
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            builder = builder.header(hn, hv);
        }
    }
    builder = builder.header("x-subgate-action", action);
    if attempts > 0 {
        builder = builder.header("x-subgate-attempts", attempts.to_string());
    }
    if let Some(tag) = cache_header {
        builder = builder.header("x-subgate-cache", tag);
    }
    builder.body(Body::from(cached.body.clone())).unwrap()
}

struct RequestMeta<'a> {
    ts: i64,
    start: Instant,
    method: &'a Method,
    query_raw: &'a str,
    origin_path: &'a str,
    origin_query: &'a str,
    request_url: &'a str,
    resolved_url: Option<&'a str>,
    short_code: Option<&'a str>,
    client_ip: &'a str,
    user_agent: &'a str,
    parsed: &'a ParsedSubRequest,
}

struct LogDetails {
    status_code: u16,
    upstream_status: Option<u16>,
    response_bytes: u64,
    action: RequestAction,
    error_message: Option<String>,
    userinfo: Option<SubscriptionUserInfo>,
    response_kind: Option<String>,
    node_count: Option<u32>,
    matched_rule_id: Option<i64>,
    matched_rule_type: Option<crate::models::BlacklistType>,
    matched_rule_value: Option<String>,
    backend_id: Option<i64>,
    backend_name: Option<String>,
    attempts: Vec<AttemptRecord>,
    cache_status: Option<String>,
}

struct SubscriptionLogFields {
    sub_urls: Vec<String>,
    sub_domains: Vec<String>,
    sub_ids: Vec<String>,
    userinfo: Option<SubscriptionUserInfo>,
    node_count: Option<u32>,
}

/// 只有后端明确返回可识别的订阅配置时才确认订阅身份；
/// 仅记录订阅链接、域名、订阅 ID、节点数量与流量 / 到期信息，不保存响应原文。
fn confirmed_subscription_fields(
    response_kind: Option<&str>,
    parsed: &ParsedSubRequest,
    userinfo: Option<SubscriptionUserInfo>,
    node_count: Option<u32>,
) -> SubscriptionLogFields {
    if response_kind == Some("subscription") {
        SubscriptionLogFields {
            sub_urls: parsed.sub_urls.clone(),
            sub_domains: parsed.sub_domains.clone(),
            sub_ids: parsed.sub_ids.clone(),
            userinfo,
            node_count,
        }
    } else {
        SubscriptionLogFields {
            sub_urls: Vec::new(),
            sub_domains: Vec::new(),
            sub_ids: Vec::new(),
            userinfo: None,
            node_count: None,
        }
    }
}

async fn write_log(state: &AppState, meta: &RequestMeta<'_>, details: LogDetails) {
    let latency_ms = meta.start.elapsed().as_millis() as u64;
    state.metrics.observe_latency(latency_ms);
    let failover = details.attempts.len() > 1;
    let attempt_count = details.attempts.len() as i64;
    let confirmed = {
        let mut c = confirmed_subscription_fields(
            details.response_kind.as_deref(),
            meta.parsed,
            details.userinfo,
            details.node_count,
        );
        // Never persist ephemeral internal callback URLs (/__sg/f/<token>) into logs or analytics.
        let before_len = c.sub_urls.len();
        c.sub_urls.retain(|u| !is_internal_callback_url(u));
        if c.sub_urls.len() != before_len {
            c.sub_domains.clear();
            c.sub_ids.clear();
            for u in &c.sub_urls {
                if let Ok(parsed_url) = url::Url::parse(u)
                    && let Some(host) = parsed_url.host_str()
                {
                    let h = host.trim_end_matches('.').to_ascii_lowercase();
                    if !c.sub_domains.contains(&h) {
                        c.sub_domains.push(h);
                    }
                }
            }
        }
        c
    };
    let sanitized_config_url = sanitize_public_rule_url(&meta.parsed.config_url);
    let prepared = state.db.prepare_log(NewRequestLog {
        ts: meta.ts,
        client_ip: meta.client_ip.to_string(),
        user_agent: meta.user_agent.to_string(),
        method: meta.method.to_string(),
        path: meta.origin_path.to_string(),
        query_raw: public_log_query(meta.origin_query),
        request_url: public_log_url(meta.request_url),
        target: meta.parsed.target.clone(),
        config_url: sanitized_config_url,
        sub_urls: confirmed.sub_urls,
        sub_domains: confirmed.sub_domains,
        sub_ids: confirmed.sub_ids,
        status_code: details.status_code,
        upstream_status: details.upstream_status,
        latency_ms,
        response_bytes: details.response_bytes,
        action: details.action,
        matched_rule_id: details.matched_rule_id,
        matched_rule_type: details.matched_rule_type,
        matched_rule_value: details.matched_rule_value,
        error_message: details.error_message,
        userinfo: confirmed.userinfo,
        response_kind: details.response_kind,
        node_count: confirmed.node_count,
        backend_id: details.backend_id,
        backend_name: details.backend_name,
        attempt_count,
        failover,
        attempts: details.attempts,
        cache_status: details.cache_status,
        short_code: meta.short_code.map(str::to_string),
        resolved_url: meta.resolved_url.map(public_log_url),
    });
    if let Ok(log) = state.log_writer.write(prepared).await {
        let _ = state.log_tx.send(log);
    }
    let _ = meta.query_raw;
}

pub(crate) struct DispatchResult {
    pub(crate) canonical: Option<Bytes>,
    pub(crate) pending_mask: Option<crate::node_mask::MaskedRequest>,
    pub(crate) failure: Option<crate::exchange::Failure>,
    pub(crate) response: CachedResponse,
    pub(crate) attempts: Vec<AttemptRecord>,
    pub(crate) backend_id: Option<i64>,
    pub(crate) backend_name: Option<String>,
    pub(crate) from_upstream: bool,
    /// Original upstream status code, if an upstream response was received.
    pub(crate) upstream_status: Option<u16>,
    /// Detailed failure reason for admin logs; never sent in the public response body.
    pub(crate) error_detail: Option<String>,
    /// True when region geo enrichment degraded or timed out; caller must skip caching.
    pub(crate) geo_degraded: bool,
}

impl DispatchResult {
    pub(crate) fn rejected(f: crate::exchange::Failure) -> Self {
        let response = f.cached();
        let id = response
            .headers
            .iter()
            .find(|(k, _)| k == "x-request-id")
            .map(|(_, v)| v.as_str())
            .unwrap_or_default();
        Self {
            canonical: None,
            pending_mask: None,
            failure: Some(f),
            error_detail: Some(format!(
                "{}; requestId={id}; retryable={}",
                f.reason, f.retryable
            )),
            response,
            attempts: Vec::new(),
            backend_id: None,
            backend_name: None,
            from_upstream: false,
            upstream_status: None,
            geo_degraded: false,
        }
    }
}

fn is_retryable_status(status: u16) -> bool {
    status == 429 || status >= 500
}

/// Forward one guarded request through the backend pool with failover, circuit
/// breaker accounting and optional per-backend pinning (admin test console).
#[allow(clippy::too_many_arguments)]
async fn dispatch_upstream(
    state: &AppState,
    method: &Method,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    body_bytes: &[u8],
    client_ip: &str,
    parsed: &ParsedSubRequest,
    pinned_backend: Option<i64>,
    ctx: &SelectionContext,
) -> DispatchResult {
    let routing = state.pool.routing();
    let started = Instant::now();
    let deadline = started + Duration::from_millis(routing.total_timeout_ms);
    let retryable_method = matches!(*method, Method::GET | Method::HEAD);
    let mut max_attempts = routing.max_attempts.max(1) as usize;
    if pinned_backend.is_some() || !retryable_method {
        max_attempts = 1;
    }
    // Converter-specific routes have no anonymous wire representation. Never send
    // their query, headers or body to a backend selected for native exchange.
    let forward_ids = crate::exchange::requires_native(state).then(|| {
        state.pool.backends().iter()
            .filter(|b| b.enabled && !b.drain && crate::exchange::allows_forward(state, b))
            .map(|b| b.id)
            .collect::<Vec<_>>()
    });
    if forward_ids.as_ref().is_some_and(Vec::is_empty) {
        return DispatchResult::rejected(crate::exchange::Failure::UNSUPPORTED);
    }
    let allow_empty_retry = retryable_method && pinned_backend.is_none();
    let max_empty_retries = if allow_empty_retry {
        MAX_EMPTY_NODE_RETRIES_PER_REQUEST
    } else {
        0
    };
    let mut empty_retries_used = 0usize;
    let mut transient_same_backend_retries_used = 0usize;

    let req_method =
        reqwest::Method::from_bytes(method.as_str().as_bytes()).unwrap_or(reqwest::Method::GET);
    let mut ctx = ctx.clone();
    if ctx.sticky_url.is_empty() {
        ctx.sticky_url = if !parsed.sub_urls.is_empty() {
            parsed.sub_urls.join("|")
        } else {
            parsed.config_url.clone()
        };
    }

    let forward_headers: Vec<(HeaderName, HeaderValue)> = headers
        .iter()
        .filter(|(name, _)| {
            let name = name.as_str();
            !is_hop_by_hop(name) && !is_blocked_forward_header(name)
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let user_agent_header = upstream_user_agent(headers);
    let forward_depth = crate::short_links::request_forward_depth(headers).saturating_add(1);
    let forward_depth_header = forward_depth.to_string();
    let request_body: Option<Bytes> =
        if *method != Method::GET && *method != Method::HEAD && !body_bytes.is_empty() {
            Some(Bytes::copy_from_slice(body_bytes))
        } else {
            None
        };

    let mut attempts: Vec<AttemptRecord> = Vec::new();
    let mut tried: Vec<i64> = Vec::new();
    let mut last_response: Option<(CachedResponse, Option<i64>, Option<String>)> = None;
    let mut last_error: Option<String> = None;

    for attempt_idx in 0..(max_attempts + max_empty_retries) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            last_error = Some("total timeout budget exhausted".into());
            break;
        }
        let lease = if let Some(id) = pinned_backend {
            if attempt_idx > 0 {
                break;
            }
            state.pool.reserve_specific(id)
        } else if let Some(ids) = &forward_ids {
            state.pool.pick_compatible(&ctx, &tried, ids)
        } else {
            state.pool.pick_next(&ctx, &tried)
        };
        let Some(lease) = lease else {
            if attempts.is_empty() {
                last_error = Some("no available upstream backend".into());
            }
            break;
        };
        let backend = lease.backend_arc();
        if !crate::exchange::allows_forward(state, &backend) {
            lease.finish_neutral(0);
            return DispatchResult::rejected(crate::exchange::Failure::UNSUPPORTED);
        }
        tried.push(backend.id);

        let attempt_timeout_ms = backend
            .timeout_ms
            .unwrap_or(routing.attempt_timeout_ms)
            .min(remaining.as_millis().max(100) as u64)
            .max(100);
        let attempt_start = Instant::now();
        let can_retry = retryable_method && attempt_idx + 1 < max_attempts;
        type UpstreamSendResult =
            Result<(u16, Vec<(String, String)>, Bytes), (&'static str, String)>;
        let adapter = backend.adapter();
        let candidates = backend.endpoint_candidates();
        let cache_key = backend.endpoint_cache_key();
        let mut internal_err: Option<String> = None;
        let mut public_err: Option<String> = None;
        let mut last_outcome: &'static str = "connect_error";
        let mut send_result: UpstreamSendResult = Err(("connect_error", "未配置可用的访问地址".to_string()));

        for (cand_idx, cand) in candidates.iter().enumerate() {
            let cand_timeout_ms = if cand_idx == 0 {
                attempt_timeout_ms
            } else {
                let left = deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .max(100) as u64;
                attempt_timeout_ms.min(left)
            };
            let res: UpstreamSendResult = match adapter.build_proxy_request(
                &cand.url,
                path,
                query_raw,
                &backend.token,
            ) {
                Err(err) => Err(("adapter_error", err)),
                Ok(target) => {
                    let use_direct = cand.kind == crate::net_guard::EndpointKind::Internal
                        || backend.source == "managed";
                    let upstream_http = if use_direct {
                        crate::converters::direct_http()
                    } else {
                        state.http.current()
                    };
                    let mut req_builder = upstream_http
                        .request(req_method.clone(), &target.url)
                        .timeout(Duration::from_millis(cand_timeout_ms));
                    for (name, value) in &target.headers {
                        req_builder = req_builder.header(name, value);
                    }
                    for (name, value) in &forward_headers {
                        req_builder = req_builder.header(name, value);
                    }
                    if let Some(user_agent) = &user_agent_header {
                        req_builder = req_builder.header("user-agent", user_agent);
                    }
                    req_builder = req_builder
                        .header(
                            crate::short_links::SUBGATE_DEPTH_HEADER,
                            forward_depth_header.as_str(),
                        )
                        .header("x-forwarded-for", client_ip)
                        .header("x-real-ip", client_ip);
                    if let Some(body) = &request_body {
                        req_builder = req_builder.body(body.clone());
                    }
                    match req_builder.send().await {
                        Ok(upstream_res) => {
                            let status_code = upstream_res.status().as_u16();
                            let resp_headers = collect_response_headers(upstream_res.headers());
                            match upstream_res.bytes().await {
                                Ok(bytes) => Ok((status_code, resp_headers, bytes)),
                                Err(err) => Err((
                                    "body_error",
                                    format!("response body error: {}", err.without_url()),
                                )),
                            }
                        }
                        Err(err) => {
                            let outcome = if err.is_timeout() {
                                "timeout"
                            } else {
                                "connect_error"
                            };
                            let message = if err.is_timeout() {
                                format!("upstream timeout after {cand_timeout_ms}ms")
                            } else {
                                // Never include the request URL in logs/API responses: it carries the upstream token.
                                err.without_url().to_string()
                            };
                            Err((outcome, message))
                        }
                    }
                }
            };
            match res {
                Ok((status_code, resp_headers, bytes)) => {
                    if !backend.internal_url.is_empty() && !is_retryable_status(status_code) {
                        crate::net_guard::shared_endpoint_cache()
                            .record_success(&cache_key, cand.kind, now_ms());
                    }
                    send_result = Ok((status_code, resp_headers, bytes));
                    break;
                }
                Err((outcome, msg)) => {
                    last_outcome = outcome;
                    match cand.kind {
                        crate::net_guard::EndpointKind::Internal => internal_err = Some(msg),
                        crate::net_guard::EndpointKind::Public => public_err = Some(msg),
                    }
                }
            }
        }
        if send_result.is_err() && !backend.internal_url.is_empty() {
            send_result = Err((
                last_outcome,
                crate::net_guard::format_endpoint_failure(
                    internal_err.as_deref(),
                    public_err.as_deref(),
                    !backend.url.trim().is_empty(),
                ),
            ));
        } else if send_result.is_err()
            && let Some(msg) = public_err.or(internal_err)
        {
            send_result = Err((last_outcome, msg));
        }
        match send_result {
            Ok((status_code, resp_headers, body_bytes)) => {
                let latency_ms = attempt_start.elapsed().as_millis() as u64;
                if is_retryable_status(status_code) {
                    let sample = sample_text(&body_bytes);
                    let outcome = if status_code == 429 {
                        "rate_limited"
                    } else {
                        "http_5xx"
                    };
                    attempts.push(AttemptRecord {
                        backend_id: backend.id,
                        backend_name: backend.name.clone(),
                        status: Some(status_code),
                        latency_ms,
                        outcome: outcome.into(),
                        error: if sample.is_empty() {
                            None
                        } else {
                            Some(sample.clone())
                        },
                    });
                    let failure_message = format!("HTTP {status_code}: {sample}");
                    lease.finish_failure(latency_ms, &failure_message);
                    last_error = Some(failure_message);
                    last_response = Some((
                        CachedResponse {
                            status: status_code,
                            headers: resp_headers,
                            body: body_bytes,
                        },
                        Some(backend.id),
                        Some(backend.name.clone()),
                    ));
                    if can_retry
                        && !deadline.saturating_duration_since(Instant::now()).is_zero()
                    {
                        state.pool.mark_failover_out(backend.id);
                        continue;
                    }
                    break;
                }
                let response = CachedResponse {
                    status: status_code,
                    headers: resp_headers,
                    body: body_bytes,
                };
                let adapter_retry_limit = adapter.empty_nodes_retry_limit();
                if allow_empty_retry
                    && adapter.is_empty_nodes_response(status_code, &response.body)
                    && empty_retries_used
                        < adapter_retry_limit.min(MAX_EMPTY_NODE_RETRIES_PER_REQUEST)
                    && !deadline.saturating_duration_since(Instant::now()).is_zero()
                {
                    empty_retries_used += 1;
                    let message = adapter.empty_nodes_message();
                    state
                        .metrics
                        .empty_nodes_retries_total
                        .fetch_add(1, Ordering::Relaxed);
                    attempts.push(AttemptRecord {
                        backend_id: backend.id,
                        backend_name: backend.name.clone(),
                        status: Some(status_code),
                        latency_ms,
                        outcome: "empty_nodes".into(),
                        error: Some(message.into()),
                    });
                    lease.finish_neutral(latency_ms);
                    last_error = Some(message.into());
                    last_response = Some((response, Some(backend.id), Some(backend.name.clone())));
                    tried.retain(|id| *id != backend.id);
                    continue;
                }
                let (response, error_detail) = if status_code >= 400 {
                    let raw_error = sample_text(&response.body);
                    attempts.push(AttemptRecord {
                        backend_id: backend.id,
                        backend_name: backend.name.clone(),
                        status: Some(status_code),
                        latency_ms,
                        outcome: "client_error".into(),
                        error: Some(raw_error.clone()),
                    });
                    lease.finish_neutral(latency_ms);
                    let sanitized = scrub_upstream_client_error(response);
                    let detail = if sanitized.1 { Some(raw_error) } else { None };
                    (sanitized.0, detail)
                } else {
                    attempts.push(AttemptRecord {
                        backend_id: backend.id,
                        backend_name: backend.name.clone(),
                        status: Some(status_code),
                        latency_ms,
                        outcome: "success".into(),
                        error: None,
                    });
                    lease.finish_success(latency_ms);
                    (response, None)
                };
                return DispatchResult {
                    canonical: None,
                    pending_mask: None,
                    failure: None,
                    response,
                    attempts,
                    backend_id: Some(backend.id),
                    backend_name: Some(backend.name.clone()),
                    from_upstream: true,
                    upstream_status: Some(status_code),
                    error_detail,
                    geo_degraded: false,
                };
            }
            Err((outcome, message)) => {
                let latency_ms = attempt_start.elapsed().as_millis() as u64;
                attempts.push(AttemptRecord {
                    backend_id: backend.id,
                    backend_name: backend.name.clone(),
                    status: None,
                    latency_ms,
                    outcome: outcome.into(),
                    error: Some(message.clone()),
                });
                let is_transient_transport = matches!(outcome, "connect_error" | "body_error");
                let has_time_left = !deadline.saturating_duration_since(Instant::now()).is_zero();
                if can_retry
                    && has_time_left
                    && is_transient_transport
                    && transient_same_backend_retries_used == 0
                    && !state.pool.has_untried_candidate(&tried)
                {
                    // Single-backend pool hit a stale keep-alive EOF or transient reset:
                    // retry once on the same backend without penalizing its circuit breaker.
                    transient_same_backend_retries_used += 1;
                    lease.finish_neutral(latency_ms);
                    last_error = Some(message);
                    tried.retain(|id| *id != backend.id);
                    continue;
                }
                lease.finish_failure(latency_ms, &message);
                last_error = Some(message);
                if can_retry && has_time_left {
                    state.pool.mark_failover_out(backend.id);
                    continue;
                }
                break;
            }
        }
    }

    if let Some((mut response, backend_id, backend_name)) = last_response {
        let original_status = response.status;
        let error_detail = if original_status >= 500 {
            Some(last_error.unwrap_or_else(|| format!("upstream returned HTTP {original_status}")))
        } else {
            None
        };
        let (from_upstream, upstream_status) = if original_status >= 500 {
            response = crate::public_error::public_cached_json_error(
                502,
                crate::public_error::PublicErrorCode::BadGateway,
                None,
            );
            (false, Some(original_status))
        } else {
            (true, Some(original_status))
        };
        return DispatchResult {
            canonical: None,
            pending_mask: None,
            failure: None,
            response,
            attempts,
            backend_id,
            backend_name,
            from_upstream,
            upstream_status,
            error_detail,
            geo_degraded: false,
        };
    }

    let detail = last_error.unwrap_or_else(|| "upstream request failed".into());
    let last_attempt = attempts.last();
    DispatchResult {
        canonical: None,
        pending_mask: None,
        failure: None,
        response: crate::public_error::public_cached_json_error(
            502,
            crate::public_error::PublicErrorCode::BadGateway,
            None,
        ),
        backend_id: last_attempt.map(|a| a.backend_id),
        backend_name: last_attempt.map(|a| a.backend_name.clone()),
        attempts,
        from_upstream: false,
        upstream_status: None,
        error_detail: Some(detail),
        geo_degraded: false,
    }
}

fn build_response_meta(response: &CachedResponse) -> ResponseMeta {
    let status = response.status;
    let userinfo = parse_subscription_userinfo(header_from_pairs(
        &response.headers,
        "subscription-userinfo",
    ));
    let response_kind =
        classify_upstream_response(status, &response.headers, &response.body);
    let node_count = if response_kind == ResponseKind::Subscription {
        extract_node_count(&response.headers, &response.body)
    } else {
        None
    };
    let error_sample = if status >= 400 {
        let sample = sample_text(&response.body);
        (!sample.is_empty()).then_some(sample)
    } else {
        None
    };
    ResponseMeta {
        response_kind,
        node_count,
        userinfo,
        error_sample,
    }
}

fn bump_response_metrics(state: &AppState, status: u16, failover: bool) {
    if status >= 400 {
        state.metrics.errors_total.fetch_add(1, Ordering::Relaxed);
    } else {
        state.metrics.allowed_total.fetch_add(1, Ordering::Relaxed);
    }
    if failover {
        state.metrics.failover_requests.fetch_add(1, Ordering::Relaxed);
    }
}

async fn log_flight(
    state: &AppState,
    meta: &RequestMeta<'_>,
    flight: &FlightResult,
    cache_status: Option<&str>,
    header_cache_tag: Option<&str>,
) -> Response {
    let response = flight.response.as_ref();
    let status = response.status;
    let action = if status >= 400 {
        RequestAction::Error
    } else {
        RequestAction::Allow
    };
    let error_message = if status >= 400 {
        flight
            .error_message
            .clone()
            .or_else(|| flight.meta.error_sample.clone())
    } else {
        None
    };
    write_log(
        state,
        meta,
        LogDetails {
            status_code: status,
            upstream_status: flight.upstream_status,
            response_bytes: response.body.len() as u64,
            action,
            error_message,
            userinfo: flight.meta.userinfo.clone(),
            response_kind: Some(flight.meta.response_kind.as_str().into()),
            node_count: flight.meta.node_count,
            matched_rule_id: None,
            matched_rule_type: None,
            matched_rule_value: None,
            backend_id: flight.backend_id,
            backend_name: flight.backend_name.clone(),
            attempts: flight.attempts.clone(),
            cache_status: cache_status.map(str::to_string),
        },
    )
    .await;
    bump_response_metrics(state, status, flight.failover());
    response_from_cached(
        response,
        action.as_str(),
        flight.attempt_count() as usize,
        header_cache_tag,
    )
}

async fn finish_dispatch_response(
    state: &AppState,
    meta: &RequestMeta<'_>,
    result: DispatchResult,
) -> Response {
    let DispatchResult {
        response,
        attempts,
        backend_id,
        backend_name,
        upstream_status,
        error_detail,
        ..
    } = result;
    let response = Arc::new(response);
    let response_meta = Arc::new(build_response_meta(&response));
    let flight = FlightResult {
        response,
        meta: response_meta,
        used_stale: false,
        backend_id,
        backend_name,
        attempts,
        upstream_status,
        error_message: error_detail,
    };
    log_flight(state, meta, &flight, None, None).await
}

async fn log_cache_hit(
    state: &AppState,
    meta: &RequestMeta<'_>,
    cached: &CachedHit,
    cache_status: &str,
) {
    let response = cached.response.as_ref();
    let status = response.status;
    let action = if status >= 400 {
        RequestAction::Error
    } else {
        RequestAction::Allow
    };
    let error_message = if status >= 400 {
        cached.meta.error_sample.clone()
    } else {
        None
    };
    write_log(
        state,
        meta,
        LogDetails {
            status_code: status,
            upstream_status: Some(status),
            response_bytes: response.body.len() as u64,
            action,
            error_message,
            userinfo: cached.meta.userinfo.clone(),
            response_kind: Some(cached.meta.response_kind.as_str().into()),
            node_count: cached.meta.node_count,
            matched_rule_id: None,
            matched_rule_type: None,
            matched_rule_value: None,
            backend_id: None,
            backend_name: None,
            attempts: Vec::new(),
            cache_status: Some(cache_status.to_string()),
        },
    )
    .await;
}

async fn mask_block_response(
    state: &AppState,
    meta: &RequestMeta<'_>,
    status: StatusCode,
    code: crate::public_error::PublicErrorCode,
    message: &str,
) -> Response {
    let status_code = status.as_u16();
    let payload_len = crate::public_error::public_error_body_bytes(status, code, Some(message)).len() as u64;
    state.metrics.blocked_total.fetch_add(1, Ordering::Relaxed);
    write_log(
        state,
        meta,
        LogDetails {
            status_code,
            upstream_status: None,
            response_bytes: payload_len,
            action: RequestAction::Block,
            error_message: Some(message.to_string()),
            userinfo: None,
            response_kind: None,
            node_count: None,
            matched_rule_id: None,
            matched_rule_type: None,
            matched_rule_value: None,
            backend_id: None,
            backend_name: None,
            attempts: Vec::new(),
            cache_status: None,
        },
    )
    .await;
    let mut res = crate::public_error::public_json_error(status, code, Some(message));
    res.headers_mut()
        .insert("x-subgate-action", HeaderValue::from_static("block"));
    res
}

fn query_target_lower(query_raw: &str) -> String {
    form_urlencoded::parse(query_raw.as_bytes())
        .find(|(key, _)| key.eq_ignore_ascii_case("target"))
        .map(|(_, value)| value.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

fn is_clash_family_target(target: &str) -> bool {
    matches!(target, "clash" | "clashr" | "mihomo")
}

/// 解析本次响应实际对应的输出格式：`target=auto` 由后端按 UA 改写为具体目标，
/// 后处理必须用同一套解析结果判断，否则客户端拿到的 Clash 配置会跳过地区策略。
fn effective_output_target(query_raw: &str, headers: &HeaderMap) -> String {
    let requested = query_target_lower(query_raw);
    if requested != "auto" {
        return requested;
    }
    let user_agent = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    crate::parser::resolve_auto_target(user_agent)
        .target
        .to_string()
}

fn decode_percent_twice(raw: &str) -> String {
    let once = percent_encoding::percent_decode_str(raw).decode_utf8_lossy();
    let twice = percent_encoding::percent_decode_str(&once).decode_utf8_lossy();
    twice.into_owned()
}

pub(crate) fn is_internal_callback_url(raw: &str) -> bool {
    let decoded = decode_percent_twice(raw.trim()).to_ascii_lowercase();
    decoded.contains("/__sg/f/")
        || decoded.ends_with("/__sg/f")
        || decoded.contains("node-mask.invalid")
}

pub(crate) fn is_internal_rule_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if crate::builtin_rules::rule_from_config_url(trimmed).is_some()
        || crate::rule_center::dynamic_rule_id_from_config_url(trimmed).is_some()
    {
        return true;
    }
    let decoded = decode_percent_twice(trimmed).to_ascii_lowercase();
    decoded.contains("/__sg/")
        || decoded.contains("rules.subgate.invalid")
        || decoded.contains("hidden.invalid")
}

pub(crate) fn sanitize_public_rule_url(raw: &str) -> String {
    if is_internal_rule_url(raw) {
        String::new()
    } else {
        raw.trim().to_string()
    }
}

/// Scrub upstream 4xx response bodies that would otherwise expose internal
/// callback origins, `/__sg/` routes, or `sgmask-` placeholders to public clients.
fn scrub_upstream_client_error(response: CachedResponse) -> (CachedResponse, bool) {
    let body_text = String::from_utf8_lossy(&response.body);
    let lower = body_text.to_ascii_lowercase();
    let leaks_internal = lower.contains("/__sg/")
        || lower.contains("rules.subgate.invalid")
        || lower.contains("hidden.invalid")
        || lower.contains("sgmask-")
        || lower.contains("host.docker.internal")
        || lower.contains("127.0.0.1")
        || lower.contains("0.0.0.0")
        || lower.contains("[::1]")
        || lower.contains("localhost");
    if !leaks_internal {
        return (response, false);
    }
    (
        crate::public_error::public_cached_json_error(
            response.status,
            crate::public_error::PublicErrorCode::UpstreamClientError,
            None,
        ),
        true,
    )
}

/// 判断查询对中是否为指向内部规则渲染的 config 参数（`__sg` 路径或内部占位域名）。
fn is_internal_config_pair(pair: &str) -> bool {
    let mut parts = pair.splitn(2, '=');
    let key = parts.next().unwrap_or("");
    if !key.eq_ignore_ascii_case("config") {
        return false;
    }
    let value = parts.next().unwrap_or("");
    is_internal_rule_url(value)
}

/// 日志与界面不展示内部 `__sg` 规则地址：去掉这类 config 参数，其余参数原样保留。
fn public_log_query(query: &str) -> String {
    if query.is_empty() {
        return String::new();
    }
    query
        .split('&')
        .filter(|pair| !is_internal_config_pair(pair))
        .collect::<Vec<_>>()
        .join("&")
}

fn public_log_url(url: &str) -> String {
    if is_internal_rule_url(url) && !url.contains('?') {
        return String::new();
    }
    match url.split_once('?') {
        Some((base, query)) => {
            let cleaned = public_log_query(query);
            if cleaned.is_empty() {
                base.to_string()
            } else {
                format!("{base}?{cleaned}")
            }
        }
        None => url.to_string(),
    }
}

fn has_multiple_config_params(query_raw: &str) -> bool {
    let mut seen: Option<String> = None;
    for (key, value) in form_urlencoded::parse(query_raw.as_bytes()) {
        if key.eq_ignore_ascii_case("config") {
            let trimmed = value.trim().to_string();
            if let Some(prev) = &seen {
                if prev != &trimmed {
                    return true;
                }
            } else {
                seen = Some(trimmed);
            }
        }
    }
    false
}

fn extract_explicit_filename(query_raw: &str) -> Option<String> {
    form_urlencoded::parse(query_raw.as_bytes()).find_map(|(key, value)| {
        if key.eq_ignore_ascii_case("filename") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        None
    })
}

/// 统一设置订阅响应的 `content-disposition` 与 `profile-title`（不附加文件扩展名）：
/// - 若请求显式传了 `filename`，直接使用该名称；
/// - 否则按设置中的默认订阅命名模板（默认 `{date}-{time}`）实时渲染。
fn apply_default_subscription_filename(
    state: &AppState,
    response: &mut Response,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
) {
    if !is_guarded_path(path)
        || path.eq_ignore_ascii_case("/getruleset")
        || !(200..300).contains(&response.status().as_u16())
    {
        return;
    }
    let sub_name = if let Some(custom) = extract_explicit_filename(query_raw) {
        crate::naming::subscription_name(&custom, &custom)
    } else {
        let settings = state.get_settings();
        let rendered = crate::naming::render(
            &settings.default_subscription_name,
            &settings.brand_name,
            crate::naming::now_shanghai(),
        );
        crate::naming::subscription_name(&rendered, &rendered)
    };
    let browser_inline = is_browser_request(headers);
    let value = if browser_inline {
        crate::naming::content_disposition_inline(&sub_name)
    } else {
        crate::naming::content_disposition(&sub_name)
    };
    if let Ok(header) = HeaderValue::from_str(&value) {
        response
            .headers_mut()
            .insert(axum::http::header::CONTENT_DISPOSITION, header);
    }
    let title = crate::naming::profile_title_header(&sub_name);
    if let Ok(header) = HeaderValue::from_str(&title) {
        response.headers_mut().insert("profile-title", header);
    }
    if browser_inline {
        response.headers_mut().insert(
            axum::http::header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
    }
}

fn is_default_remote_config(
    requested: &str,
    configs: &[crate::models::RemoteConfigItem],
) -> bool {
    let requested = requested.trim();
    if requested.is_empty() {
        return false;
    }
    configs
        .iter()
        .find(|item| item.is_default)
        .or_else(|| configs.first())
        .is_some_and(|item| item.url.trim() == requested)
}

fn allow_create_region_groups(state: &AppState, parsed: &ParsedSubRequest) -> bool {
    let settings = state.get_settings();
    is_default_remote_config(&parsed.config_url, &settings.remote_configs)
}

fn apply_region_group_repair(response: &mut CachedResponse, target: &str, allow_create: bool) {
    if !(200..300).contains(&response.status) || response.body.is_empty() {
        return;
    }
    if !is_clash_family_target(target) {
        return;
    }
    let Some(repaired) = crate::region_groups::repair_clash_yaml(&response.body, allow_create)
    else {
        return;
    };
    response.body = Bytes::from(repaired);
    response.headers.retain(|(key, _)| {
        !matches!(
            key.to_ascii_lowercase().as_str(),
            "content-encoding" | "content-md5" | "digest" | "etag" | "last-modified"
        )
    });
}

async fn apply_region_policy_with_profile(
    state: &AppState,
    response: &mut CachedResponse,
    target: &str,
    rule_id: &str,
    profile: &crate::region_policy::RulePostprocessProfile,
    settings: &crate::models::RuntimeSettings,
) -> (bool, bool) {
    if !is_clash_family_target(target) {
        return (true, false);
    }
    if response.body.is_empty() {
        return (false, false);
    }
    let config = crate::region_policy::RegionPolicyConfig::from_profile(profile, settings);
    let prepared = crate::region_policy::parse_clash_document(&response.body);
    let mut enrichment = crate::node_geo::GeoEnrichment::default();
    if let Ok(doc) = &prepared
        && config.geo_enabled
    {
        let candidates = crate::region_policy::collect_geo_candidates_from_document(doc, &config);
        if !candidates.is_empty() {
            enrichment = state.node_geo.enrich(&candidates, &state.geo, settings).await;
            if enrichment.timed_out {
                state.metrics.region_geo_timeouts_total.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    let mut outcome = match prepared {
        Ok(doc) => crate::region_policy::process_clash_document(
            doc,
            &enrichment.decisions,
            &config,
        ),
        Err(reason) => crate::region_policy::skipped_clash_outcome(reason),
    };
    outcome.report.rule_id = Some(rule_id.to_string());
    outcome.report.geo_lookups = enrichment.lookups;
    outcome.report.geo_cache_hits = enrichment.cache_hits;
    outcome.report.geo_degraded = enrichment.degraded;
    state
        .metrics
        .region_geo_lookups_total
        .fetch_add(enrichment.lookups as u64, Ordering::Relaxed);
    state
        .metrics
        .region_geo_cache_hits_total
        .fetch_add(enrichment.cache_hits as u64, Ordering::Relaxed);
    if let Some(reason) = outcome.report.fallback_reason.as_deref()
        && matches!(reason, "parse_failed" | "serialize_failed" | "body_too_large" | "not_utf8")
    {
        state
            .metrics
            .region_policy_errors_total
            .fetch_add(1, Ordering::Relaxed);
    }
    let success = outcome.report.fallback_reason.is_none();
    state.record_region_diagnostic(outcome.report.clone());
    if let Some(rewritten) = outcome.body {
        response.body = Bytes::from(rewritten);
        response.headers.retain(|(key, _)| {
            !matches!(
                key.to_ascii_lowercase().as_str(),
                "content-encoding" | "content-md5" | "digest" | "etag" | "last-modified"
            )
        });
        state
            .metrics
            .region_policy_applied_total
            .fetch_add(1, Ordering::Relaxed);
        state.metrics.region_policy_groups_created_total.fetch_add(
            outcome.report.groups_created.len() as u64,
            Ordering::Relaxed,
        );
        state.metrics.region_policy_conflicts_total.fetch_add(
            outcome.report.conflicts as u64,
            Ordering::Relaxed,
        );
        state.metrics.region_policy_unmatched_total.fetch_add(
            outcome.report.unmatched as u64,
            Ordering::Relaxed,
        );
    }
    (success, enrichment.degraded)
}

/// Borrow a single settings generation from admission through retries and postprocessing.
struct RuleExecutionPlan<'a> {
    settings: &'a crate::models::RuntimeSettings,
    builtin: Option<&'static crate::builtin_rules::BuiltinRule>,
    dynamic: Option<&'a crate::rule_center::DynamicRule>,
}

impl RuleExecutionPlan<'_> {
    fn prepare<'q>(
        mut self,
        path: &str,
        parsed: &ParsedSubRequest,
        target: &str,
        query: &'q str,
    ) -> Result<(Self, Cow<'q, str>), crate::exchange::Failure> {
        use crate::exchange::{Failure, formats};
        if (self.dynamic.is_none()
            && crate::rule_center::dynamic_rule_id_from_config_url(&parsed.config_url).is_some())
            || (self.builtin.is_none()
                && crate::builtin_rules::rule_from_config_url(&parsed.config_url).is_some())
        {
            return Err(Failure::RULE);
        }
        if matches!(
            target,
            "surge" | "loon" | "surfboard" | "quan" | "quanx" | "mellow"
        ) && (self.dynamic.is_some_and(|r| r.profile.prevent_dns_leak)
            || (self.builtin.is_some_and(|b| b.has_region_policy())
                && self.settings.rule_postprocess.prevent_dns_leak))
        {
            return Err(formats::UNREPRESENTABLE);
        }
        if self.dynamic.is_some() && !formats::TARGETS.contains(&target) {
            return Err(Failure::TARGET);
        }
        let node_only = formats::node_only(target);
        let list = formats::flag(query, "list");
        if path == "/sub"
            && parsed.target == "auto"
            && node_only
            && !list
            && !parsed.config_url.is_empty()
        {
            // Keep the original config for guards and other clients of this link.
            // The UA selected a node format: neither fetch nor apply the rule.
            self.builtin = None;
            self.dynamic = None;
            let nodes = form_urlencoded::Serializer::new(String::with_capacity(query.len()))
                .extend_pairs(
                    form_urlencoded::parse(query.as_bytes()).filter(|(key, _)| {
                        !key.eq_ignore_ascii_case("config") && !key.eq_ignore_ascii_case("expand")
                    }),
                )
                .finish();
            return Ok((self, Cow::Owned(nodes)));
        }
        if (self.dynamic.is_some() || self.builtin.is_some()) && (node_only || list) {
            return Err(formats::UNREPRESENTABLE);
        }
        let managed_profile = self
            .dynamic
            .map(|r| &r.profile)
            .or_else(|| {
                self.builtin
                    .is_some_and(|b| b.has_region_policy())
                    .then_some(&self.settings.rule_postprocess)
            });
        if let Some(profile) = managed_profile {
            let apple_target = matches!(
                target,
                "surge" | "loon" | "surfboard" | "quan" | "quanx" | "mellow"
            );
            if profile.region_groups_enabled && profile.region_fallback_enabled {
                let kind = profile.region_group_template.kind.trim().to_ascii_lowercase();
                let timeout = profile.region_group_template.timeout.unwrap_or(0);
                let bad_group = target == "mellow"
                    || (target == "quan" && kind != "select")
                    || (matches!(target, "singbox" | "quanx")
                        && !matches!(kind.as_str(), "select" | "url-test"))
                    || (matches!(target, "singbox" | "quanx" | "loon")
                        && kind != "select"
                        && timeout > 0);
                if bad_group {
                    return Err(formats::UNREPRESENTABLE);
                }
            }
            let bad_extra = profile.extra_rules.iter().any(|raw| {
                let rule = raw.trim();
                if rule.is_empty() {
                    return false;
                }
                let upper = rule.to_ascii_uppercase();
                match target {
                    "singbox" => upper.starts_with("GEOIP,") || upper.starts_with("GEOSITE,"),
                    _ if apple_target => {
                        if upper.starts_with("GEOSITE,") {
                            return true;
                        }
                        let mut parts = rule.split(',');
                        if parts.next().is_some_and(|k| k.eq_ignore_ascii_case("GEOIP")) {
                            return !parts.next().is_some_and(|v| {
                                v.len() == 2 && v.bytes().all(|b| b.is_ascii_alphabetic())
                            });
                        }
                        false
                    }
                    _ => false,
                }
            });
            if bad_extra {
                return Err(formats::UNREPRESENTABLE);
            }
        }
        Ok((self, Cow::Borrowed(query)))
    }

    fn snapshot(&self, query: &str, protected: bool) -> Option<String> {
        if let Some(rule) = self.dynamic {
            return Some(crate::rule_center::render_ini(rule));
        }
        let rule = self.builtin?;
        if protected
            && self.settings.builtin_fetch_mode != "mirror"
            && !self
                .settings
                .rule_postprocess
                .base_source
                .eq_ignore_ascii_case("upstream")
        {
            return Some(rule.static_config.to_owned());
        }
        // Mirror and administrator-selected upstream rules remain normal external resources.
        let config = parse_subscription_request("/sub", query).config_url;
        crate::builtin_rules::rule_from_config_url(&config).map(|_| rule.static_config.to_string())
    }

    async fn finish(
        &self,
        state: &AppState,
        response: &mut CachedResponse,
        target: &str,
        allow_create: bool,
    ) -> (bool, bool) {
        let policy = self
            .dynamic
            .map(|r| (r.id.as_str(), &r.profile))
            .or_else(|| {
                self.builtin
                    .filter(|b| b.has_region_policy())
                    .map(|b| (b.id, &self.settings.rule_postprocess))
            });
        if let Some((id, profile)) = policy {
            return apply_region_policy_with_profile(
                state,
                response,
                target,
                id,
                profile,
                self.settings,
            )
            .await;
        }
        apply_region_group_repair(response, target, allow_create);
        (true, false)
    }
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_with_optional_mask(
    state: &AppState,
    method: &Method,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    body_bytes: &[u8],
    client_ip: &str,
    parsed: &ParsedSubRequest,
    pinned_backend: Option<i64>,
    sel_ctx: &SelectionContext,
    settings: &crate::models::RuntimeSettings,
    short_code: Option<&str>,
    builtin: Option<&'static crate::builtin_rules::BuiltinRule>,
    dynamic: Option<crate::rule_center::DynamicRule>,
    aggregate: Option<&crate::aggregation::PreparedAggProfile>,
    sources: Option<&aggregate_sources::Sources>,
) -> DispatchResult {
    use crate::exchange::{Failure, Job};
    let target = effective_output_target(query_raw, headers);
    let plan = RuleExecutionPlan {
        settings,
        builtin,
        dynamic: dynamic.as_ref(),
    };
    let mask = settings.node_mask_enabled && path == crate::node_mask::MASK_SUPPORTED_PATH;
    let protected = mask || aggregate.is_some() || sources.is_some_and(|s| !s.is_empty())
        || (path == "/sub" && crate::exchange::requires_native(state));
    let (plan, query) = match plan.prepare(path, parsed, &target, query_raw) {
        Ok(prepared) => prepared,
        Err(e) => return DispatchResult::rejected(e),
    };
    let query_raw = query.as_ref();
    let ini = plan.snapshot(query_raw, protected);
    let mut result = if path == "/sub" && (protected || ini.is_some()) {
        crate::exchange::execute(
            state,
            Job {
                target: &target,
                query: query_raw,
                headers,
                sources,
                aggregate: aggregate.map(|a| a.output.body.as_bytes()),
                canonical: aggregate.and_then(|a| a.canonical.as_ref()),
                short_code,
                ini,
            },
            sel_ctx,
            pinned_backend,
        )
        .await
    } else {
        dispatch_upstream(
            state,
            method,
            path,
            query_raw,
            headers,
            body_bytes,
            client_ip,
            parsed,
            pinned_backend,
            sel_ctx,
        )
        .await
    };
    if result.from_upstream
        && (200..300).contains(&result.response.status)
        && !(method == Method::HEAD && result.canonical.is_none() && result.response.body.is_empty())
    {
        // Apply the pinned policy before serializing to the requested format.
        let policy_target = if result.canonical.is_some() {
            "clash"
        } else {
            target.as_str()
        };
        let (finished_ok, geo_degraded) = plan
            .finish(
                state,
                &mut result.response,
                policy_target,
                allow_create_region_groups(state, parsed),
            )
            .await;
        result.geo_degraded = geo_degraded;
        let outcome = if !finished_ok {
            Err(Failure::new(502, "rule_postprocess_failed", false))
        } else if result.canonical.is_some() {
            result.canonical = Some(result.response.body.clone());
            let agent = upstream_user_agent(headers);
            let ua = agent.as_ref().and_then(|h| h.to_str().ok()).unwrap_or_default();
            let provider = crate::exchange::formats::supports_inline_provider(&target, ua).then(|| {
                aggregate.map(|a| a.output.filename.clone())
                    .or_else(|| extract_explicit_filename(query_raw))
                    .unwrap_or_else(|| "Subgate".to_owned())
            });
            crate::exchange::formats::finish(&mut result.response, &target, query_raw, provider.as_deref())
        } else {
            Ok(())
        };
        if let Err(err) = outcome {
            if let Some(mask) = result.pending_mask.take() {
                mask.finish_failure(err.reason);
            }
            let mut failure = DispatchResult::rejected(err);
            failure.attempts = result.attempts;
            failure.backend_id = result.backend_id;
            failure.backend_name = result.backend_name;
            failure.upstream_status = result.upstream_status;
            return failure;
        }
        if let Some(mask) = result.pending_mask.take() {
            mask.finish_success();
        }
    }
    if method == Method::HEAD {
        result.response.body = Bytes::new();
    }
    result
}

pub const PREVIEW_MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
pub const PREVIEW_SAMPLE_LIMIT: usize = 8;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewSampleNode {
    pub name: String,
    pub protocol: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewWarning {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicPreviewResponse {
    pub ok: bool,
    pub format: String,
    pub status: u16,
    pub bytes: usize,
    pub elapsed_ms: u64,
    pub node_count: Option<usize>,
    pub protocol_counts: BTreeMap<String, usize>,
    pub sample: Vec<PreviewSampleNode>,
    pub group_count: Option<usize>,
    pub rule_count: Option<usize>,
    pub warnings: Vec<PreviewWarning>,
}

#[derive(Debug, Clone)]
pub struct PublicPreviewError {
    pub failure: Option<crate::exchange::Failure>,
    pub status: StatusCode,
    pub code: crate::public_error::PublicErrorCode,
    pub message: String,
}

enum GuardedReject {
    Guard(Box<crate::guard::GuardDecision>),
    Block(StatusCode, crate::public_error::PublicErrorCode, String),
}

#[allow(clippy::too_many_arguments)]
fn resolve_upstream_query_and_rules(
    state: &AppState,
    settings: &crate::models::RuntimeSettings,
    headers: &HeaderMap,
    query_raw: &str,
    safe_request_url: Option<&str>,
    parsed: &ParsedSubRequest,
    peer_trusted_proxy: bool,
) -> (
    Option<String>,
    Option<&'static crate::builtin_rules::BuiltinRule>,
    Option<crate::rule_center::DynamicRule>,
) {
    let auto_target_query = if parsed.target == "auto" {
        let effective_ua = upstream_user_agent(headers)
            .and_then(|value| value.to_str().ok().map(str::to_owned))
            .unwrap_or_default();
        rewrite_auto_target_query(query_raw, &effective_ua)
    } else {
        None
    };
    let mut upstream_query_owned = auto_target_query;
    let builtin_config_rule = crate::builtin_rules::rule_from_config_url(&parsed.config_url);
    let dynamic_config_rule =
        crate::rule_center::dynamic_rule_id_from_config_url(&parsed.config_url).and_then(|id| {
            crate::rule_center::library_rule(settings, &id)
                .filter(|rule| rule.status == "published")
                .cloned()
        });
    if let Some(rule) = &dynamic_config_rule {
        let service_origin =
            resolve_service_callback_origin_for_peer(state, settings, headers, peer_trusted_proxy);
        let fetch_url = crate::rule_center::dynamic_rule_fetch_url(
            &rule.id,
            settings,
            Some(service_origin.as_str()),
        );
        let base_query = upstream_query_owned.as_deref().unwrap_or(query_raw);
        if let Some(rewritten) = rewrite_config_query(base_query, &fetch_url) {
            upstream_query_owned = Some(rewritten);
        }
    } else if let Some(rule) = builtin_config_rule {
        let fetch_url = crate::builtin_rules::upstream_fetch_url_for_request(
            rule,
            settings,
            safe_request_url,
        );
        let base_query = upstream_query_owned.as_deref().unwrap_or(query_raw);
        if let Some(rewritten) = rewrite_config_query(base_query, &fetch_url) {
            upstream_query_owned = Some(rewritten);
        }
    }
    (upstream_query_owned, builtin_config_rule, dynamic_config_rule)
}

#[allow(clippy::too_many_arguments)]
fn validate_guarded_execution(
    state: &AppState,
    settings: &crate::models::RuntimeSettings,
    headers: &HeaderMap,
    path: &str,
    query_raw: &str,
    client_ip: &str,
    user_agent: &str,
    parsed: &ParsedSubRequest,
    has_internal_rule_config: bool,
    peer_trusted_proxy: bool,
    preflight: bool,
) -> Result<(SelectionContext, aggregate_sources::Sources), GuardedReject> {
    if headers.contains_key("x-subgate-executor") {
        let code = crate::public_error::PublicErrorCode::Forbidden;
        return Err(GuardedReject::Block(StatusCode::FORBIDDEN,code,code.default_message().into()));
    }
    if has_multiple_config_params(query_raw) {
        return Err(GuardedReject::Block(
            StatusCode::BAD_REQUEST,
            crate::public_error::PublicErrorCode::MultipleConfigParams,
            crate::public_error::PublicErrorCode::MultipleConfigParams
                .default_message()
                .into(),
        ));
    }

    let decision = state
        .guard
        .check(client_ip, user_agent, parsed, settings,preflight);
    if !decision.allowed {
        return Err(GuardedReject::Guard(Box::new(decision)));
    }

    let config_for_validation = if has_internal_rule_config {
        ""
    } else {
        parsed.config_url.as_str()
    };
    let specs = if path == "/sub" && !parsed.sub_urls.is_empty() {
        crate::node_mask::parse_url_sources(query_raw).unwrap_or_default()
    } else {
        Vec::new()
    };
    let sources = aggregate_sources::Sources::inspect(
        state, settings, headers, peer_trusted_proxy, &specs, preflight,
    )?;
    // The general request parser decodes inner escapes (e.g. an encoded config).
    // For protected aggregate jobs validate the exact URLs the downloader will use.
    let checked_urls = if sources.is_empty() {
        Cow::Borrowed(parsed.sub_urls.as_slice())
    } else {
        Cow::Owned(specs.into_iter().map(|s| s.source)
            .filter(|source| sources.needs_validation(source)).collect::<Vec<_>>())
    };
    if let Err(err) = crate::net_guard::validate_forward_targets(
        &checked_urls, config_for_validation, state.outbound.policy(),
    ) {
        let (status, code, msg) = crate::public_error::from_outbound_error(err);
        return Err(GuardedReject::Block(status, code, msg.to_string()));
    }

    let forward_depth = crate::short_links::request_forward_depth(headers);
    if forward_depth > crate::short_links::MAX_SUBGATE_FORWARD_DEPTH {
        return Err(GuardedReject::Block(
            StatusCode::BAD_REQUEST,
            crate::public_error::PublicErrorCode::ForwardDepthExceeded,
            crate::public_error::PublicErrorCode::ForwardDepthExceeded
                .default_message()
                .into(),
        ));
    }
    if let Some(message) = crate::short_links::find_source_cycle_request(
        path,
        query_raw,
        headers,
        settings,
        peer_trusted_proxy,
        Some(&state.config.host),
        Some(state.config.port),
        &state.db,
    ) {
        return Err(GuardedReject::Block(
            StatusCode::BAD_REQUEST,
            crate::public_error::PublicErrorCode::SourceCycleDetected,
            message.to_string(),
        ));
    }

    if settings.node_mask_enabled || !sources.is_empty() {
        if crate::node_mask::is_unsupported_path_in_mask_mode(path) {
            return Err(GuardedReject::Block(
                StatusCode::FORBIDDEN,
                crate::public_error::PublicErrorCode::MaskUnsupportedPath,
                crate::public_error::PublicErrorCode::MaskUnsupportedPath
                    .default_message()
                    .into(),
            ));
        }
        if path == crate::node_mask::MASK_SUPPORTED_PATH
            && let Err(message) = crate::node_mask::validate_mask_request_query(query_raw)
        {
            return Err(GuardedReject::Block(
                StatusCode::BAD_REQUEST,
                crate::public_error::PublicErrorCode::MaskInvalidRequest,
                message,
            ));
        }
    }

    let context = SelectionContext {
        client_ip: client_ip.to_string(),
        sub_id: parsed.sub_ids.first().cloned(),
        sticky_url: if !parsed.sub_urls.is_empty() {
            parsed.sub_urls.join("|")
        } else {
            parsed.config_url.clone()
        },
    };
    Ok((context, sources))
}

/// Plan only: no subscription downloads, admission counters or short-link access records.
pub(crate) async fn preflight(
    state: &AppState,
    query: &str,
    headers: &HeaderMap,
    ip: &str,
    peer_trusted_proxy: bool,
) -> Result<crate::exchange::Readiness, crate::exchange::Failure> {
    use crate::exchange::{self, Failure, Job, Readiness};
    let settings = state.get_settings();
    let parsed = parse_subscription_request("/sub", query);
    if parsed.sub_urls.is_empty() || parsed.target.is_empty() {
        return Err(Failure::INVALID);
    }
    let ua = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let (rewritten, builtin, dynamic) = resolve_upstream_query_and_rules(
        state,
        &settings,
        headers,
        query,
        None,
        &parsed,
        peer_trusted_proxy,
    );
    let (_, sources) = validate_guarded_execution(
        state,
        &settings,
        headers,
        "/sub",
        query,
        ip,
        ua,
        &parsed,
        builtin.is_some() || dynamic.is_some(),
        peer_trusted_proxy,
        true,
    )
    .map_err(|reason| match reason {
        GuardedReject::Guard(_) => Failure::new(403, "access_denied", false),
        GuardedReject::Block(status, code, _) => {
            Failure::new(status.as_u16(), code.as_str(), false)
        }
    })?;
    let upstream = rewritten.as_deref().unwrap_or(query);
    let target = effective_output_target(upstream, headers);
    let plan = RuleExecutionPlan {
        settings: &settings,
        builtin: builtin.filter(|_| settings.builtin_rules_enabled),
        dynamic: dynamic.as_ref(),
    };
    let (plan, prepared_query) = plan.prepare("/sub", &parsed, &target, upstream)?;
    let upstream = prepared_query.as_ref();
    let protected = settings.node_mask_enabled || exchange::requires_native(state) || !sources.is_empty();
    let ini = plan.snapshot(upstream, protected);
    if !state.pool.backends().iter().any(|b| b.enabled && !b.drain) && !protected {
        return Err(Failure::UNAVAILABLE);
    }
    if ini.is_none() && !protected {
        return Ok(Readiness::new(&target, "legacy"));
    }
    exchange::preflight(
        state,
        &Job {
            target: &target,
            query: upstream,
            headers,
            sources: Some(&sources),
            aggregate: None,
            canonical: None,
            short_code: None,
            ini,
        },
    )
    .await
}

/// 公开页订阅快检与转换预览：复用与 `/sub` 相同的 guard / SSRF / 黑名单 / 规则改写 / 后端选择管道，
/// 但不读写响应缓存，也不记录响应正文。
pub async fn handle_guarded_preview(
    state: &AppState,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    client_ip: String,
    peer_trusted_proxy: bool,
) -> Result<PublicPreviewResponse, PublicPreviewError> {
    let start = Instant::now();
    let user_agent = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let settings = state.get_settings();
    let request_url = build_request_url(headers, path, query_raw, peer_trusted_proxy);
    let trusted_request_origin = extract_url_origin(&request_url)
        .filter(|origin| is_trusted_callback_origin(origin, state, &settings, peer_trusted_proxy));
    let safe_request_url = trusted_request_origin
        .as_deref()
        .map(|origin| format!("{origin}{path}"));
    let parsed = parse_subscription_request(path, query_raw);
    let (upstream_query_owned, builtin_config_rule, dynamic_config_rule) =
        resolve_upstream_query_and_rules(
            state,
            &settings,
            headers,
            query_raw,
            safe_request_url.as_deref(),
            &parsed,
            peer_trusted_proxy,
        );
    let upstream_query = upstream_query_owned.as_deref().unwrap_or(query_raw);

    let (sel_ctx, sources) = match validate_guarded_execution(
        state,
        &settings,
        headers,
        path,
        query_raw,
        &client_ip,
        user_agent,
        &parsed,
        builtin_config_rule.is_some() || dynamic_config_rule.is_some(),
        peer_trusted_proxy,
        false,
    ) {
        Ok(ctx) => ctx,
        Err(GuardedReject::Guard(decision)) => {
            let status =
                StatusCode::from_u16(decision.status_code).unwrap_or(StatusCode::FORBIDDEN);
            let code = if decision.action == RequestAction::Ratelimit {
                crate::public_error::PublicErrorCode::RateLimited
            } else {
                crate::public_error::PublicErrorCode::Forbidden
            };
            return Err(PublicPreviewError {
                failure: None,
                status,
                code,
                message: decision.message.to_string(),
            });
        }
        Err(GuardedReject::Block(status, code, message)) => {
            return Err(PublicPreviewError {
                failure: None,
                status,
                code,
                message,
            });
        }
    };

    let result = dispatch_with_optional_mask(
        state,
        &Method::GET,
        path,
        upstream_query,
        headers,
        &[],
        &client_ip,
        &parsed,
        None,
        &sel_ctx,
        &settings,
        None,
        if settings.builtin_rules_enabled {
            builtin_config_rule
        } else {
            None
        },
        dynamic_config_rule,
        None,
        Some(&sources),
    )
    .await;

    if let Some(failure) = result.failure {
        return Err(PublicPreviewError {
            status: StatusCode::from_u16(failure.status).unwrap_or(StatusCode::BAD_GATEWAY),
            code: crate::public_error::code_for_status(
                StatusCode::from_u16(failure.status).unwrap_or(StatusCode::BAD_GATEWAY),
            ),
            message: failure.reason.to_string(),
            failure: Some(failure),
        });
    }
    let effective_target = effective_output_target(upstream_query, headers);
    let elapsed_ms = start.elapsed().as_millis() as u64;
    if let Some(canonical) = result.canonical.as_ref() {
        let mut preview = analyze_preview_response(
            result.response.status,
            true,
            result.upstream_status,
            &[],
            canonical,
            "clash",
            elapsed_ms,
        );
        preview.bytes = result.response.body.len();
        if header_from_pairs(&result.response.headers, crate::exchange::formats::SKIPPED_URL_REGEX).is_some() {
            preview.warnings.push(preview_warning(
                "url_regex_skipped",
                "Clash cannot apply URL-REGEX entries in mixed rule lists. Other rules were preserved.",
            ));
        }
        if preview.format != "oversized" {
            preview.format = match effective_target.as_str() {
                "clash" | "clashr" | "mihomo" => "clash_yaml",
                "singbox" => "singbox_json",
                "mixed" | "v2ray" if crate::exchange::formats::flag(upstream_query, "list") => "uri_list",
                "mixed" | "v2ray" => "base64",
                other => other,
            }
            .to_owned();
        }
        return Ok(preview);
    }
    Ok(analyze_preview_response(
        result.response.status,
        result.from_upstream,
        result.upstream_status,
        &result.response.headers,
        &result.response.body,
        &effective_target,
        elapsed_ms,
    ))
}

fn preview_warning(code: &str, message: &str) -> PreviewWarning {
    PreviewWarning {
        code: code.to_string(),
        message: message.to_string(),
    }
}

fn normalize_preview_protocol(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "" => "unknown".to_string(),
        "hy2" => "hysteria2".to_string(),
        "wg" => "wireguard".to_string(),
        "naive+https" => "naive".to_string(),
        _ => lower,
    }
}

fn sanitize_preview_node_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    if cleaned.is_empty() {
        "Unnamed node".to_string()
    } else {
        cleaned
    }
}

fn is_html_preview(headers: &[(String, String)], trimmed: &str) -> bool {
    if header_from_pairs(headers, "content-type")
        .is_some_and(|v| v.to_ascii_lowercase().contains("text/html"))
    {
        return true;
    }
    let head = trimmed
        .as_bytes()
        .get(..15)
        .unwrap_or(trimmed.as_bytes());
    let head_lower = String::from_utf8_lossy(head).to_ascii_lowercase();
    head_lower.starts_with("<!doctype html") || head_lower.starts_with("<html")
}

struct ParsedClashPreview {
    node_count: usize,
    protocol_counts: BTreeMap<String, usize>,
    sample: Vec<PreviewSampleNode>,
    group_count: Option<usize>,
    rule_count: Option<usize>,
}

fn yaml_get_case_insensitive<'a>(
    map: &'a serde_yaml::Mapping,
    key: &str,
) -> Option<&'a serde_yaml::Value> {
    map.get(key).or_else(|| {
        map.iter().find_map(|(k, v)| {
            k.as_str()
                .filter(|s| s.eq_ignore_ascii_case(key))
                .map(|_| v)
        })
    })
}

fn looks_like_clash_yaml(trimmed: &str) -> bool {
    trimmed.lines().take(120).any(|line| {
        let l = line.trim_start();
        l.starts_with("proxies:")
            || l.starts_with("Proxy:")
            || l.starts_with("proxy-groups:")
            || l.starts_with("Proxy Group:")
            || l.starts_with("rules:")
            || l.starts_with("Rule:")
    })
}

fn parse_clash_yaml_preview(trimmed: &str) -> Option<ParsedClashPreview> {
    let value: serde_yaml::Value = serde_yaml::from_str(trimmed).ok()?;
    let map = value.as_mapping()?;

    let proxies_val = yaml_get_case_insensitive(map, "proxies")
        .or_else(|| yaml_get_case_insensitive(map, "Proxy"));
    let groups_val = yaml_get_case_insensitive(map, "proxy-groups")
        .or_else(|| yaml_get_case_insensitive(map, "Proxy Group"));
    let rules_val = yaml_get_case_insensitive(map, "rules")
        .or_else(|| yaml_get_case_insensitive(map, "Rule"));

    if proxies_val.is_none() && groups_val.is_none() && rules_val.is_none() {
        return None;
    }

    let mut protocol_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut sample: Vec<PreviewSampleNode> = Vec::new();
    let mut node_count = 0usize;

    if let Some(serde_yaml::Value::Sequence(proxies)) = proxies_val {
        node_count = proxies.len();
        for item in proxies {
            let (name, protocol) = if let Some(obj) = item.as_mapping() {
                let raw_name = yaml_get_case_insensitive(obj, "name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let raw_type = yaml_get_case_insensitive(obj, "type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                (
                    sanitize_preview_node_name(raw_name),
                    normalize_preview_protocol(raw_type),
                )
            } else {
                (
                    "Unnamed node".to_string(),
                    "unknown".to_string(),
                )
            };
            *protocol_counts.entry(protocol.clone()).or_insert(0) += 1;
            if sample.len() < PREVIEW_SAMPLE_LIMIT {
                sample.push(PreviewSampleNode { name, protocol });
            }
        }
    }

    let group_count = groups_val.and_then(|v| match v {
        serde_yaml::Value::Sequence(seq) => Some(seq.len()),
        serde_yaml::Value::Null => Some(0),
        _ => None,
    });
    let rule_count = rules_val.and_then(|v| match v {
        serde_yaml::Value::Sequence(seq) => Some(seq.len()),
        serde_yaml::Value::Null => Some(0),
        _ => None,
    });

    Some(ParsedClashPreview {
        node_count,
        protocol_counts,
        sample,
        group_count,
        rule_count,
    })
}

fn match_preview_uri_scheme(line: &str) -> Option<(&'static str, &str)> {
    const SCHEMES: &[&str] = &[
        "vmess",
        "vless",
        "trojan",
        "ss",
        "ssr",
        "hysteria2",
        "hysteria",
        "hy2",
        "tuic",
        "anytls",
        "socks5",
        "socks",
        "snell",
        "wireguard",
        "wg",
        "naive+https",
        "naive",
        "juicity",
        "mieru",
        "ssh",
    ];
    let trimmed = line.trim();
    let idx = trimmed.find("://")?;
    let head = &trimmed[..idx];
    let rest = &trimmed[idx + 3..];
    for &scheme in SCHEMES {
        if head.eq_ignore_ascii_case(scheme) {
            return Some((scheme, rest));
        }
    }
    None
}

fn extract_uri_node_name(scheme: &str, rest: &str) -> String {
    if scheme == "vmess" {
        let payload = rest.split('#').next().unwrap_or(rest).trim();
        if let Some(decoded) = crate::parser::decode_base64_loose(payload)
            && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&decoded)
            && let Some(ps) = val.get("ps").and_then(|v| v.as_str())
            && !ps.trim().is_empty()
        {
            return sanitize_preview_node_name(ps);
        }
    }
    if scheme == "ssr" {
        let payload = rest.split('#').next().unwrap_or(rest).trim();
        if let Some(decoded) = crate::parser::decode_base64_loose(payload) {
            let text = String::from_utf8_lossy(&decoded);
            if let Some((_, query)) = text.split_once("/?") {
                for pair in query.split('&') {
                    if let Some((k, v)) = pair.split_once('=')
                        && k.eq_ignore_ascii_case("remarks")
                        && let Some(rem_bytes) = crate::parser::decode_base64_loose(v.trim())
                    {
                        let rem = String::from_utf8_lossy(&rem_bytes);
                        if !rem.trim().is_empty() {
                            return sanitize_preview_node_name(&rem);
                        }
                    }
                }
            }
        }
    }
    if let Some((_, fragment)) = rest.rsplit_once('#') {
        let decoded = percent_encoding::percent_decode_str(fragment.trim()).decode_utf8_lossy();
        if !decoded.trim().is_empty() {
            return sanitize_preview_node_name(&decoded);
        }
    }
    "Unnamed node".to_string()
}

struct ParsedUriPreview {
    node_count: usize,
    protocol_counts: BTreeMap<String, usize>,
    sample: Vec<PreviewSampleNode>,
}

fn parse_uri_lines_preview(text: &str) -> Option<ParsedUriPreview> {
    let mut node_count = 0usize;
    let mut protocol_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut sample: Vec<PreviewSampleNode> = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((scheme, rest)) = match_preview_uri_scheme(trimmed) else {
            continue;
        };
        let protocol = normalize_preview_protocol(scheme);
        let name = extract_uri_node_name(scheme, rest);
        node_count += 1;
        *protocol_counts.entry(protocol.clone()).or_insert(0) += 1;
        if sample.len() < PREVIEW_SAMPLE_LIMIT {
            sample.push(PreviewSampleNode { name, protocol });
        }
    }

    (node_count > 0).then_some(ParsedUriPreview {
        node_count,
        protocol_counts,
        sample,
    })
}

pub(crate) fn analyze_preview_response(
    status: u16,
    from_upstream: bool,
    upstream_status: Option<u16>,
    headers: &[(String, String)],
    body: &[u8],
    effective_target: &str,
    elapsed_ms: u64,
) -> PublicPreviewResponse {
    let effective_status = upstream_status.unwrap_or(status);
    let bytes = body.len();

    if !from_upstream && upstream_status.is_none() {
        return PublicPreviewResponse {
            ok: false,
            format: "error".to_string(),
            status: effective_status,
            bytes: 0,
            elapsed_ms,
            node_count: None,
            protocol_counts: BTreeMap::new(),
            sample: Vec::new(),
            group_count: None,
            rule_count: None,
            warnings: vec![preview_warning(
                "upstream_unreachable",
                "Upstream subscription or conversion backend is unreachable. Verify the URL or try again later.",
            )],
        };
    }

    if effective_status >= 400 {
        let msg = if effective_status >= 500 {
            "Upstream service returned a 5xx error. Please try again later or check the subscription source."
        } else {
            "Upstream service returned a 4xx error. Check the subscription URL, parameters, or access permissions."
        };
        return PublicPreviewResponse {
            ok: false,
            format: "error".to_string(),
            status: effective_status,
            bytes,
            elapsed_ms,
            node_count: None,
            protocol_counts: BTreeMap::new(),
            sample: Vec::new(),
            group_count: None,
            rule_count: None,
            warnings: vec![preview_warning("upstream_http_error", msg)],
        };
    }

    if bytes > PREVIEW_MAX_BODY_BYTES {
        return PublicPreviewResponse {
            ok: false,
            format: "oversized".to_string(),
            status: effective_status,
            bytes,
            elapsed_ms,
            node_count: None,
            protocol_counts: BTreeMap::new(),
            sample: Vec::new(),
            group_count: None,
            rule_count: None,
            warnings: vec![preview_warning(
                "response_too_large",
                "Converted output exceeds the 4 MB preview limit; body parsing was skipped.",
            )],
        };
    }

    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim_start_matches('\u{feff}').trim();

    if is_html_preview(headers, trimmed) {
        return PublicPreviewResponse {
            ok: false,
            format: "html".to_string(),
            status: effective_status,
            bytes,
            elapsed_ms,
            node_count: None,
            protocol_counts: BTreeMap::new(),
            sample: Vec::new(),
            group_count: None,
            rule_count: None,
            warnings: vec![preview_warning(
                "html_response",
                "Upstream returned an HTML page instead of a subscription configuration. The link may be expired, require login, or be blocked.",
            )],
        };
    }

    if trimmed.is_empty() {
        return PublicPreviewResponse {
            ok: false,
            format: "empty".to_string(),
            status: effective_status,
            bytes,
            elapsed_ms,
            node_count: Some(0),
            protocol_counts: BTreeMap::new(),
            sample: Vec::new(),
            group_count: None,
            rule_count: None,
            warnings: vec![preview_warning(
                "empty_nodes",
                "Converted output is empty with no usable nodes. Check the source subscription or filters.",
            )],
        };
    }

    if (is_clash_family_target(effective_target) || looks_like_clash_yaml(trimmed))
        && let Some(clash) = parse_clash_yaml_preview(trimmed)
    {
        let mut warnings = Vec::new();
        let ok = if clash.node_count == 0 {
            warnings.push(preview_warning(
                "empty_nodes",
                "No nodes were found in the converted output. Check the source subscription or filter rules.",
            ));
            false
        } else {
            true
        };
        return PublicPreviewResponse {
            ok,
            format: "clash_yaml".to_string(),
            status: effective_status,
            bytes,
            elapsed_ms,
            node_count: Some(clash.node_count),
            protocol_counts: clash.protocol_counts,
            sample: clash.sample,
            group_count: clash.group_count,
            rule_count: clash.rule_count,
            warnings,
        };
    }

    if let Some(plain_uris) = parse_uri_lines_preview(trimmed) {
        return PublicPreviewResponse {
            ok: true,
            format: "uri_list".to_string(),
            status: effective_status,
            bytes,
            elapsed_ms,
            node_count: Some(plain_uris.node_count),
            protocol_counts: plain_uris.protocol_counts,
            sample: plain_uris.sample,
            group_count: None,
            rule_count: None,
            warnings: Vec::new(),
        };
    }

    if let Some(decoded) = crate::parser::decode_base64_loose(trimmed) {
        let decoded_text = String::from_utf8_lossy(&decoded);
        if decoded_text.trim().is_empty() {
            return PublicPreviewResponse {
                ok: false,
                format: "base64_uri".to_string(),
                status: effective_status,
                bytes,
                elapsed_ms,
                node_count: Some(0),
                protocol_counts: BTreeMap::new(),
                sample: Vec::new(),
                group_count: None,
                rule_count: None,
                warnings: vec![preview_warning(
                    "empty_nodes",
                    "No nodes were found in the converted output. Check the source subscription or filter rules.",
                )],
            };
        }
        if let Some(b64_uris) = parse_uri_lines_preview(&decoded_text) {
            return PublicPreviewResponse {
                ok: true,
                format: "base64_uri".to_string(),
                status: effective_status,
                bytes,
                elapsed_ms,
                node_count: Some(b64_uris.node_count),
                protocol_counts: b64_uris.protocol_counts,
                sample: b64_uris.sample,
                group_count: None,
                rule_count: None,
                warnings: Vec::new(),
            };
        }
    }

    PublicPreviewResponse {
        ok: true,
        format: if effective_target.is_empty() {
            "other".to_string()
        } else {
            effective_target.to_string()
        },
        status: effective_status,
        bytes,
        elapsed_ms,
        node_count: None,
        protocol_counts: BTreeMap::new(),
        sample: Vec::new(),
        group_count: None,
        rule_count: None,
        warnings: vec![preview_warning(
            "unsupported_format",
            "Node detail parsing is not supported for this target format; showing status and size only.",
        )],
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn handle_guarded_proxy(
    state: &AppState,
    method: Method,
    path: &str,
    query_raw: &str,
    headers: &HeaderMap,
    body_bytes: Vec<u8>,
    client_ip: String,
    peer_trusted_proxy: bool,
) -> Response {
    handle_guarded_request(
        state,
        method,
        path,
        query_raw,
        path,
        query_raw,
        None,
        headers,
        body_bytes,
        client_ip,
        peer_trusted_proxy,
    )
    .await
}

/// Serve /d/<code> through the exact same guard/cache/upstream/log pipeline as
/// /sub while keeping the public path and resolved long URL in the log.
#[allow(clippy::too_many_arguments)]
pub async fn handle_guarded_short_link(
    state: &AppState,
    method: Method,
    original_path: &str,
    original_query: &str,
    target_path: &str,
    target_query: &str,
    code: &str,
    headers: &HeaderMap,
    body_bytes: Vec<u8>,
    client_ip: String,
    peer_trusted_proxy: bool,
) -> Response {
    handle_guarded_request(
        state,
        method,
        target_path,
        target_query,
        original_path,
        original_query,
        Some(code),
        headers,
        body_bytes,
        client_ip,
        peer_trusted_proxy,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn handle_guarded_request(
    state: &AppState,
    method: Method,
    path: &str,
    query_raw: &str,
    origin_path: &str,
    origin_query: &str,
    short_code: Option<&str>,
    headers: &HeaderMap,
    body_bytes: Vec<u8>,
    client_ip: String,
    peer_trusted_proxy: bool,
) -> Response {
    let start = Instant::now();
    let ts = now_ms();
    state.metrics.requests_total.fetch_add(1, Ordering::Relaxed);
    let user_agent = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let settings = state.get_settings();
    let request_url = build_request_url(headers, origin_path, origin_query, peer_trusted_proxy);
    let resolved_url = short_code
        .map(|_| build_request_url(headers, path, query_raw, peer_trusted_proxy));
    let trusted_request_origin = extract_url_origin(&request_url)
        .filter(|origin| is_trusted_callback_origin(origin, state, &settings, peer_trusted_proxy));
    let safe_request_url = trusted_request_origin
        .as_deref()
        .map(|origin| format!("{origin}{origin_path}"));
    let parsed = parse_subscription_request(path, query_raw);
    let (upstream_query_owned, builtin_config_rule, dynamic_config_rule) =
        resolve_upstream_query_and_rules(
            state,
            &settings,
            headers,
            query_raw,
            safe_request_url.as_deref(),
            &parsed,
            peer_trusted_proxy,
        );
    let upstream_query = upstream_query_owned.as_deref().unwrap_or(query_raw);

    let meta = RequestMeta {
        ts,
        start,
        method: &method,
        query_raw,
        origin_path,
        origin_query,
        request_url: &request_url,
        resolved_url: resolved_url.as_deref(),
        short_code,
        client_ip: &client_ip,
        user_agent,
        parsed: &parsed,
    };

    let (sel_ctx, sources) = match validate_guarded_execution(
        state,
        &settings,
        headers,
        path,
        query_raw,
        &client_ip,
        user_agent,
        &parsed,
        builtin_config_rule.is_some() || dynamic_config_rule.is_some(),
        peer_trusted_proxy,
        false,
    ) {
        Ok(ctx) => ctx,
        Err(GuardedReject::Guard(decision)) => {
            match decision.action {
                RequestAction::Ratelimit => {
                    state.metrics.ratelimited_total.fetch_add(1, Ordering::Relaxed);
                }
                _ => {
                    state.metrics.blocked_total.fetch_add(1, Ordering::Relaxed);
                }
            }
            let matched = decision.matched_rule;
            write_log(
                state,
                &meta,
                LogDetails {
                    status_code: decision.status_code,
                    upstream_status: None,
                    response_bytes: 0,
                    action: decision.action,
                    error_message: Some(decision.message.to_string()),
                    userinfo: None,
                    response_kind: None,
                    node_count: None,
                    matched_rule_id: matched.as_ref().map(|r| r.id),
                    matched_rule_type: matched.as_ref().map(|r| r.rule_type),
                    matched_rule_value: matched.map(|r| r.pattern),
                    backend_id: None,
                    backend_name: None,
                    attempts: Vec::new(),
                    cache_status: None,
                },
            )
            .await;
            let status = StatusCode::from_u16(decision.status_code).unwrap_or(StatusCode::FORBIDDEN);
            let code = if decision.action == RequestAction::Ratelimit {
                crate::public_error::PublicErrorCode::RateLimited
            } else {
                crate::public_error::PublicErrorCode::Forbidden
            };
            let mut res = crate::public_error::public_json_error(status, code, Some(decision.message));
            if let Ok(value) = HeaderValue::from_str(decision.action.as_str()) {
                res.headers_mut().insert("x-subgate-action", value);
            }
            return res;
        }
        Err(GuardedReject::Block(status, code, message)) => {
            return mask_block_response(state, &meta, status, code, &message).await;
        }
    };

    let mask_enabled = settings.node_mask_enabled;
    let routing = state.pool.routing();

    let policy_fingerprint = {
        let base = policy_fingerprint_for(&parsed, &settings, dynamic_config_rule.as_ref())
            .unwrap_or_default();
        let allow_create = is_default_remote_config(&parsed.config_url, &settings.remote_configs);
        let rs_rev = state.rule_sets_revision();
        let mut extra = format!(
            "mask={mask_enabled}|ac={allow_create}|rs={rs_rev}|name={}|brand={}",
            settings.default_subscription_name, settings.brand_name
        );
        if upstream_query != query_raw {
            use sha2::Digest;
            let hash = hex::encode(sha2::Sha256::digest(upstream_query.as_bytes()));
            extra.push_str("|uq=");
            extra.push_str(&hash[..16]);
        }
        Some(if base.is_empty() {
            extra
        } else {
            format!("{base}|{extra}")
        })
    };
    let cache_eligible =
        sources.is_empty() && routing.cache_enabled && method == Method::GET && body_bytes.is_empty();
    if cache_eligible {
        let cache_key = cache_key_for(path, query_raw, headers, policy_fingerprint.as_deref());
        if let Some(hit) = state.cache.get_fresh(&cache_key) {
            state.metrics.cache_hits.fetch_add(1, Ordering::Relaxed);
            log_cache_hit(state, &meta, &hit, "hit").await;
            if hit.response.status < 400 {
                state.metrics.allowed_total.fetch_add(1, Ordering::Relaxed);
            } else {
                state.metrics.errors_total.fetch_add(1, Ordering::Relaxed);
            }
            let action = if hit.response.status >= 400 {
                "error"
            } else {
                "allow"
            };
            let mut response = response_from_cached(&hit.response, action, 0, Some("hit"));
            apply_default_subscription_filename(state, &mut response, path, query_raw, headers);
            return response;
        }

        loop {
            match state.cache.begin_flight(&cache_key) {
                FlightRole::Leader(leader) => {
                    state.cache.note_miss();
                    state.metrics.cache_misses.fetch_add(1, Ordering::Relaxed);
                    let result = dispatch_with_optional_mask(
                        state,
                        &method,
                        path,
                        upstream_query,
                        headers,
                        &body_bytes,
                        &client_ip,
                        &parsed,
                        None,
                        &sel_ctx,
                        &settings,
                        short_code,
                        if settings.builtin_rules_enabled {
                            builtin_config_rule
                        } else {
                            None
                        },
                        dynamic_config_rule.clone(),
                        None,
                        None,
                    )
                    .await;
                    let cacheable = result.from_upstream
                        && !result.geo_degraded
                        && (200..300).contains(&result.response.status)
                        && result.response.body.len() as u64 <= routing.cache_max_body_bytes;
                    let stale = if routing.cache_stale_if_error
                        && result.response.status >= 500
                        && result.failure.is_none_or(|f| f.retryable)
                    {
                        let max_age_ms =
                            (routing.cache_ttl_sec as i64 * 1000 * 10).max(3_600_000);
                        state.cache.get_stale(&cache_key, max_age_ms)
                    } else {
                        None
                    };
                    let DispatchResult {
                        response,
                        attempts,
                        backend_id,
                        backend_name,
                        upstream_status,
                        error_detail,
                        ..
                    } = result;
                    let mut used_stale = false;
                    let (response, response_meta, final_status, final_error) =
                        if let Some(hit) = stale {
                            state.cache.note_stale_hit();
                            state.metrics.cache_stale.fetch_add(1, Ordering::Relaxed);
                            used_stale = true;
                            (hit.response, hit.meta, None, None)
                        } else {
                            let response = Arc::new(response);
                            let meta = Arc::new(build_response_meta(&response));
                            (response, meta, upstream_status, error_detail)
                        };
                    if cacheable && !used_stale {
                        let to_cache = if response
                            .headers
                            .iter()
                            .any(|(key, _)| key.eq_ignore_ascii_case("set-cookie"))
                        {
                            Arc::new(CachedResponse {
                                status: response.status,
                                headers: response
                                    .headers
                                    .iter()
                                    .filter(|(key, _)| {
                                        !key.eq_ignore_ascii_case("set-cookie")
                                    })
                                    .cloned()
                                    .collect(),
                                body: response.body.clone(),
                            })
                        } else {
                            Arc::clone(&response)
                        };
                        state.cache.insert(
                            cache_key.clone(),
                            to_cache,
                            Arc::clone(&response_meta),
                            routing.cache_ttl_sec,
                            routing.cache_max_entries,
                        );
                    }
                    let flight = Arc::new(FlightResult {
                        response: Arc::clone(&response),
                        meta: Arc::clone(&response_meta),
                        used_stale,
                        backend_id,
                        backend_name,
                        attempts,
                        upstream_status: final_status,
                        error_message: final_error,
                    });
                    leader.complete(Arc::clone(&flight));
                    let log_status = if used_stale { "stale" } else { "miss" };
                    let mut response = log_flight(
                        state,
                        &meta,
                        flight.as_ref(),
                        Some(log_status),
                        Some(log_status),
                    )
                    .await;
                    apply_default_subscription_filename(
                        state,
                        &mut response,
                        path,
                        query_raw,
                        headers,
                    );
                    return response;
                }
                FlightRole::Waiter(mut rx) => {
                    let flight = loop {
                        let current = rx.borrow().clone();
                        if let Some(value) = current {
                            break Some(value);
                        }
                        if rx.changed().await.is_err() {
                            break None;
                        }
                    };
                    let Some(flight) = flight else {
                        // Leader was cancelled; re-check cache / become leader.
                        if let Some(hit) = state.cache.get_fresh(&cache_key) {
                            state.metrics.cache_hits.fetch_add(1, Ordering::Relaxed);
                            log_cache_hit(state, &meta, &hit, "hit").await;
                            if hit.response.status < 400 {
                                state.metrics.allowed_total.fetch_add(1, Ordering::Relaxed);
                            } else {
                                state.metrics.errors_total.fetch_add(1, Ordering::Relaxed);
                            }
                            let action = if hit.response.status >= 400 {
                                "error"
                            } else {
                                "allow"
                            };
                            let mut response =
                                response_from_cached(&hit.response, action, 0, Some("hit"));
                            apply_default_subscription_filename(
                                state,
                                &mut response,
                                path,
                                query_raw,
                                headers,
                            );
                            return response;
                        }
                        continue;
                    };
                    state.cache.note_coalesced();
                    state.metrics.cache_coalesced.fetch_add(1, Ordering::Relaxed);
                    let cache_tag = if flight.used_stale {
                        "stale"
                    } else {
                        "coalesced"
                    };
                    let mut response = log_flight(
                        state,
                        &meta,
                        flight.as_ref(),
                        Some(cache_tag),
                        Some(cache_tag),
                    )
                    .await;
                    apply_default_subscription_filename(
                        state,
                        &mut response,
                        path,
                        query_raw,
                        headers,
                    );
                    return response;
                }
            }
        }
    }

    let mut result = dispatch_with_optional_mask(
        state,
        &method,
        path,
        upstream_query,
        headers,
        &body_bytes,
        &client_ip,
        &parsed,
        None,
        &sel_ctx,
        &settings,
        short_code,
        if settings.builtin_rules_enabled {
            builtin_config_rule
        } else {
            None
        },
        dynamic_config_rule,
        None,
        Some(&sources),
    )
    .await;
    if !sources.is_empty() && method != Method::HEAD && result.from_upstream
        && (200..300).contains(&result.response.status)
    {
        let body = result.canonical.as_ref().unwrap_or(&result.response.body);
        let count = extract_node_count(&result.response.headers, body).unwrap_or_default() as usize;
        if let Err(err) = sources.charge(state, &meta, is_browser_request(headers), count, result.response.status).await {
            result = DispatchResult::rejected(err);
        }
    }
    let mut response = finish_dispatch_response(state, &meta, result).await;
    apply_default_subscription_filename(state, &mut response, path, query_raw, headers);
    response
}

pub(crate) fn map_agg_target_to_sub(explicit_target: Option<&str>) -> Option<&'static str> {
    let name = explicit_target
        .unwrap_or("auto")
        .trim()
        .to_ascii_lowercase();
    match name.as_str() {
        "" | "auto" => Some("auto"),
        "sing-box" | "sfa" | "sfi" | "sfm" | "hiddify" | "karing" | "json" => Some("singbox"),
        "yaml" => Some("clash"),
        "vmess" => Some("v2ray"),
        "base64" | "shadowrocket" | "b64" => Some("mixed"),
        "plain" | "text" | "links" => Some("uri"),
        _ => crate::exchange::formats::TARGETS
            .iter()
            .copied()
            .find(|t| *t == name),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn handle_agg_rule_conversion(
    state: &AppState,
    method: Method,
    origin_path: &str,
    origin_query: &str,
    headers: &HeaderMap,
    client_ip: String,
    peer_trusted_proxy: bool,
    prepared: crate::aggregation::PreparedAggProfile,
    explicit_target: Option<&str>,
    version: Option<&str>,
    effective_rule_url: &str,
    via: &str,
    short_code: Option<&str>,
) -> Response {
    let start = Instant::now();
    let ts = now_ms();
    state.metrics.requests_total.fetch_add(1, Ordering::Relaxed);
    let user_agent = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let settings = state.get_settings();
    let request_url = build_request_url(headers, origin_path, origin_query, peer_trusted_proxy);
    let trusted_request_origin = extract_url_origin(&request_url)
        .filter(|origin| is_trusted_callback_origin(origin, state, &settings, peer_trusted_proxy));
    let safe_request_url = trusted_request_origin
        .as_deref()
        .map(|origin| format!("{origin}{origin_path}"));
    let builtin_config_rule = crate::builtin_rules::rule_from_config_url(effective_rule_url);
    let dynamic_config_rule =
        crate::rule_center::dynamic_rule_id_from_config_url(effective_rule_url).and_then(|id| {
            crate::rule_center::library_rule(&settings, &id)
                .filter(|rule| rule.status == "published")
                .cloned()
        });
    if !effective_rule_url.is_empty() && builtin_config_rule.is_none() && dynamic_config_rule.is_none() {
        if effective_rule_url.starts_with('/') {
            return crate::public_error::public_json_error(
                StatusCode::BAD_REQUEST,
                crate::public_error::PublicErrorCode::InvalidConfigUrl,
                None,
            );
        }
        if let Err(err) = crate::net_guard::validate_forward_targets(
            &[],
            effective_rule_url,
            state.outbound.policy(),
        ) {
            let (status, code, msg) = crate::public_error::from_outbound_error(err);
            return crate::public_error::public_json_error(status, code, Some(msg));
        }
    }

    // No synthetic public subscription or HTTP self-fetch. The selected backend receives
    // a fresh, private lease or a verified native payload for this exact aggregation.
    let upstream_config_url = if dynamic_config_rule.is_some() {
        effective_rule_url.to_owned()
    } else if let Some(rule) = builtin_config_rule {
        crate::builtin_rules::upstream_fetch_url_for_request(rule, &settings, safe_request_url.as_deref())
    } else {
        effective_rule_url.to_owned()
    };

    let Some(requested_target) = map_agg_target_to_sub(explicit_target) else {return axum::response::IntoResponse::into_response(crate::exchange::Failure::TARGET)};
    let base_query = {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        ser.append_pair("target", requested_target);
        if let Some(ver)=version{ser.append_pair("ver",ver);}
        if !upstream_config_url.is_empty() {
            ser.append_pair("config", &upstream_config_url);
        }
        if let Some(expand) = crate::exchange::formats::param(origin_query, "expand")
            .filter(|v| matches!(v.as_str(), "0" | "1" | "true" | "false"))
        {
            ser.append_pair("expand", &expand);
        }
        // Managed rules control naming themselves. Inferring a flag here would
        // alter original names before the independent geo policies run.
        let managed = dynamic_config_rule.is_some()
            || (settings.builtin_rules_enabled
                && builtin_config_rule.is_some_and(|r| r.has_region_policy()));
        if !managed || crate::exchange::formats::flag(origin_query, "emoji") {
            ser.append_pair("emoji", "true");
        }
        ser.append_pair("new_name", "true");
        ser.finish()
    };

    // Parse before rewriting target=auto so RuleExecutionPlan::prepare can skip rules
    // for auto-detected node-only clients (e.g. Shadowrocket/v2rayNG), matching /sub.
    let parsed = parse_subscription_request("/sub", &base_query);
    let upstream_query = if requested_target == "auto" {
        let effective_ua = upstream_user_agent(headers)
            .and_then(|value| value.to_str().ok().map(str::to_owned))
            .unwrap_or_default();
        rewrite_auto_target_query(&base_query, &effective_ua).unwrap_or(base_query)
    } else {
        base_query
    };
    let resolved_target = effective_output_target(&upstream_query, headers);

    let sanitized_rule_url = sanitize_public_rule_url(effective_rule_url);
    // Keep internal ephemeral callback URLs (/__sg/f/<token>) out of audit logs,
    // analytics, and domain/sub-id guard matching.
    let log_parsed = ParsedSubRequest {
        target: resolved_target.clone(),
        config_url: sanitized_rule_url.clone(),
        sub_urls: Vec::new(),
        sub_domains: Vec::new(),
        sub_ids: Vec::new(),
    };
    let meta = RequestMeta {
        ts,
        start,
        method: &method,
        query_raw: &upstream_query,
        origin_path,
        origin_query,
        request_url: &request_url,
        resolved_url: None,
        short_code,
        client_ip: &client_ip,
        user_agent,
        parsed: &log_parsed,
    };

    let sel_ctx = SelectionContext {
        client_ip: client_ip.clone(),
        sub_id: None,
        sticky_url: format!("agg:{}", prepared.profile_id),
    };

    let result = dispatch_with_optional_mask(
        state,
        &method,
        "/sub",
        &upstream_query,
        headers,
        &[],
        &client_ip,
        &parsed,
        None,
        &sel_ctx,
        &settings,
        short_code,
        if settings.builtin_rules_enabled {
            builtin_config_rule
        } else {
            None
        },
        dynamic_config_rule,
        Some(&prepared),
        None,
    )
    .await;

    let response_status = result.response.status;
    let is_head = method == Method::HEAD;
    let mut response = finish_dispatch_response(state, &meta, result).await;
    response
        .headers_mut()
        .insert(axum::http::header::VARY, HeaderValue::from_static("User-Agent"));
    if (200..300).contains(&response.status().as_u16()) {
        let browser_inline = is_browser_request(headers);
        let disposition = if browser_inline {
            crate::naming::content_disposition_inline(&prepared.output.filename)
        } else {
            crate::naming::content_disposition(&prepared.output.filename)
        };
        if let Ok(value) = HeaderValue::from_str(&disposition) {
            response
                .headers_mut()
                .insert(axum::http::header::CONTENT_DISPOSITION, value);
        }
        if browser_inline {
            response.headers_mut().insert(
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            );
        }
        let title = crate::naming::profile_title_header(&prepared.output.filename);
        if let Ok(value) = HeaderValue::from_str(&title) {
            response.headers_mut().insert("profile-title", value);
        }
    }
    if (200..300).contains(&response.status().as_u16()) {
        if let Some(userinfo) = prepared.output.userinfo.as_deref()
            && let Ok(value) = HeaderValue::from_str(userinfo)
        {
            response
                .headers_mut()
                .insert("subscription-userinfo", value);
        } else {
            response.headers_mut().remove("subscription-userinfo");
        }
    }
    if !response.headers().contains_key("profile-update-interval")
        && let Ok(value) = HeaderValue::from_str(&prepared.output.update_interval_hours.to_string())
    {
        response
            .headers_mut()
            .insert("profile-update-interval", value);
    }
    if is_head {
        *response.body_mut() = Body::empty();
    }

    if !is_head && (200..300).contains(&response_status) {
        let db = Arc::clone(&state.db);
        let profile_id = prepared.profile_id;
        let client_ip_owned = client_ip.clone();
        let ua_owned = user_agent.to_string();
        let format_owned = resolved_target;
        let via_owned = via.to_string();
        let short_code_owned = short_code.unwrap_or("").to_string();
        let rule_url_owned = sanitized_rule_url.clone();
        let node_count = prepared.output.node_count;
        let renew = settings.short_link_sliding_renewal;
        let outcome = tokio::task::spawn_blocking(move || {
            if !short_code_owned.is_empty() {
                match db.touch_short_link_access(&short_code_owned, ts, renew) {
                    Ok(crate::db::ShortLinkTouchOutcome::Allowed(_)) => {}
                    Ok(crate::db::ShortLinkTouchOutcome::LimitReached) => {
                        return Ok(crate::aggregation::ProfileAccessOutcome::LimitReached);
                    }
                    Ok(crate::db::ShortLinkTouchOutcome::NotFound) => {
                        return Ok(crate::aggregation::ProfileAccessOutcome::NotFound);
                    }
                    Err(e) => return Err(e.to_string()),
                }
            }
            crate::aggregation::record_profile_access_by_id(
                &db,
                profile_id,
                crate::aggregation::AggAccessLogInput {
                    client_ip: &client_ip_owned,
                    user_agent: &ua_owned,
                    format: &format_owned,
                    via: &via_owned,
                    short_code: &short_code_owned,
                    rule_url: &rule_url_owned,
                    node_count,
                    status: response_status,
                    ts,
                },
            )
        })
        .await;
        match outcome {
            Ok(Ok(crate::aggregation::ProfileAccessOutcome::Allowed)) => {}
            Ok(Ok(crate::aggregation::ProfileAccessOutcome::LimitReached)) => {
                return crate::public_error::public_json_error_with_head(
                    StatusCode::GONE,
                    crate::public_error::PublicErrorCode::Gone,
                    None,
                    is_head,
                );
            }
            Ok(Ok(crate::aggregation::ProfileAccessOutcome::NotFound)) => {
                return crate::public_error::public_json_error_with_head(
                    StatusCode::NOT_FOUND,
                    crate::public_error::PublicErrorCode::NotFound,
                    None,
                    is_head,
                );
            }
            Ok(Err(_)) | Err(_) => {
                return crate::public_error::public_json_error_with_head(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    crate::public_error::PublicErrorCode::InternalError,
                    None,
                    is_head,
                );
            }
        }
    }

    response
}

#[cfg(test)]
mod tests {
    use super::upstream_user_agent;
    use axum::http::{HeaderMap, HeaderValue};
    use crate::parser::parse_subscription_request;

    #[test]
    fn subscription_identity_requires_confirmed_subscription_response() {
        let parsed = parse_subscription_request(
            "/sub",
            "target=clash&url=https%3A%2F%2Fairport.example.com%2Fsub%3Ftoken%3Dtok_alpha123",
        );
        let info = crate::parser::parse_subscription_userinfo(Some(
            "upload=1; download=2; total=3; expire=4",
        ));
        let confirmed = super::confirmed_subscription_fields(
            Some("subscription"),
            &parsed,
            info.clone(),
            Some(12),
        );
        assert_eq!(
            confirmed.sub_urls,
            vec!["https://airport.example.com/sub?token=tok_alpha123"]
        );
        assert_eq!(confirmed.sub_domains, vec!["airport.example.com"]);
        assert_eq!(confirmed.sub_ids, vec!["tok_alpha123"]);
        assert_eq!(confirmed.node_count, Some(12));
        assert!(confirmed.userinfo.is_some());

        for response_kind in [Some("other"), None] {
            let fields =
                super::confirmed_subscription_fields(response_kind, &parsed, info.clone(), Some(12));
            assert!(fields.sub_urls.is_empty());
            assert!(fields.sub_domains.is_empty());
            assert!(fields.sub_ids.is_empty());
            assert!(fields.userinfo.is_none());
            assert!(fields.node_count.is_none());
        }
    }

    #[test]
    fn log_urls_hide_internal_rule_paths() {
        let query = "target=clash&config=https%3A%2F%2Frules.subgate.invalid%2F__sg%2Frules%2Fcm-online-full-cf.ini&insert=false";
        let cleaned = super::public_log_query(query);
        assert!(!cleaned.contains("__sg"));
        assert!(!cleaned.contains("rules.subgate.invalid"));
        assert!(cleaned.contains("target=clash"));
        assert!(cleaned.contains("insert=false"));

        let plain = super::public_log_query("target=clash&config=https%3A%2F%2Fexample.com%2Fr.ini");
        assert_eq!(plain, "target=clash&config=https%3A%2F%2Fexample.com%2Fr.ini");

        let url = super::public_log_url(
            "https://sub.example.com/agg/2a6xunjd3wyx9e74qq64u4ry?target=clash&config=https%3A%2F%2Frules.subgate.invalid%2F__sg%2Frules%2Fcm-online-full-cf.ini",
        );
        assert_eq!(
            url,
            "https://sub.example.com/agg/2a6xunjd3wyx9e74qq64u4ry?target=clash"
        );
        assert!(super::is_internal_config_pair(
            "config=https%3A%2F%2Frules.subgate.invalid%2F__sg%2Frules%2Fcm-online-full-cf.ini"
        ));
        assert!(!super::is_internal_config_pair("config=https://example.com/r.ini"));
    }

    #[test]
    fn default_filename_helpers_follow_explicit_input_and_strip_extensions() {
        assert_eq!(
            super::extract_explicit_filename("filename=my-sub&target=clash").as_deref(),
            Some("my-sub")
        );
        assert_eq!(
            super::extract_explicit_filename("filename=%E4%B8%BB%E5%8A%9B%E8%AE%A2%E9%98%85&target=clash").as_deref(),
            Some("主力订阅")
        );
        assert_eq!(super::extract_explicit_filename("filename=%20&target=clash"), None);
        assert_eq!(super::extract_explicit_filename("target=clash"), None);
    }

    #[test]
    fn auto_target_resolves_to_concrete_output_for_post_processing() {
        let mut headers = HeaderMap::new();
        headers.insert("user-agent", HeaderValue::from_static("clash-verge/v2.6.0"));
        assert_eq!(
            super::effective_output_target("target=auto&url=x", &headers),
            "clash"
        );

        headers.insert("user-agent", HeaderValue::from_static("Surge iOS/3300"));
        assert_eq!(
            super::effective_output_target("target=auto&url=x", &headers),
            "surge"
        );

        headers.insert("user-agent", HeaderValue::from_static("Mozilla/5.0"));
        assert_eq!(
            super::effective_output_target("target=clash&url=x", &headers),
            "clash"
        );
        assert_eq!(
            super::effective_output_target("target=mihomo&url=x", &headers),
            "mihomo"
        );
        assert!(super::is_clash_family_target("clash"));
        assert!(super::is_clash_family_target("clashr"));
        assert!(super::is_clash_family_target("mihomo"));
        assert!(!super::is_clash_family_target("surge"));
        assert!(!super::is_clash_family_target("auto"));
    }

    #[test]
    fn browser_request_detection_distinguishes_browsers_from_proxy_clients() {
        let mut chrome = HeaderMap::new();
        chrome.insert(
            "user-agent",
            HeaderValue::from_static(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
            ),
        );
        assert!(super::is_browser_request(&chrome));

        let mut sec_fetch = HeaderMap::new();
        sec_fetch.insert("sec-fetch-mode", HeaderValue::from_static("navigate"));
        assert!(super::is_browser_request(&sec_fetch));

        let mut clash = HeaderMap::new();
        clash.insert("user-agent", HeaderValue::from_static("clash-verge/v2.6.0"));
        assert!(!super::is_browser_request(&clash));

        let mut clash_mozilla = HeaderMap::new();
        clash_mozilla.insert(
            "user-agent",
            HeaderValue::from_static("Mozilla/5.0 ClashMetaForAndroid/2.11"),
        );
        assert!(!super::is_browser_request(&clash_mozilla));

        let mut curl = HeaderMap::new();
        curl.insert("user-agent", HeaderValue::from_static("curl/8.7.1"));
        assert!(!super::is_browser_request(&curl));
    }

    #[test]
    fn browser_user_agent_is_normalized_for_upstream_requests() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "user-agent",
            HeaderValue::from_static(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/159 Safari/537.36 Edg/159",
            ),
        );
        assert_eq!(
            upstream_user_agent(&headers).unwrap().to_str().unwrap(),
            "clash-verge/v2.6.0"
        );

        headers.insert("user-agent", HeaderValue::from_static("FlClash/0.8.80"));
        assert_eq!(
            upstream_user_agent(&headers).unwrap().to_str().unwrap(),
            "FlClash/0.8.80"
        );

        headers.remove("user-agent");
        assert!(upstream_user_agent(&headers).is_none());
    }

    #[test]
    fn cache_key_includes_effective_user_agent() {
        let mut browser = HeaderMap::new();
        browser.insert("user-agent", HeaderValue::from_static("Mozilla/5.0 Firefox/120"));
        let mut clash = HeaderMap::new();
        clash.insert("user-agent", HeaderValue::from_static("clash-verge/v2.6.0"));
        let mut flclash = HeaderMap::new();
        flclash.insert("user-agent", HeaderValue::from_static("FlClash/0.8.80"));

        let browser_key = super::cache_key_for("/sub", "target=auto&url=x", &browser, None);
        assert_eq!(browser_key, super::cache_key_for("/sub", "target=auto&url=x", &clash, None));
        assert_ne!(browser_key, super::cache_key_for("/sub", "target=auto&url=x", &flclash, None));
        assert_eq!(browser_key, super::cache_key_for("/sub", "target=auto&url=x", &browser, None));
    }

    #[test]
    fn request_url_uses_host_and_optional_forwarded_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("host", HeaderValue::from_static("sub.example.com:27100"));
        assert_eq!(
            super::build_request_url(&headers, "/sub", "target=clash&url=x", false),
            "http://sub.example.com:27100/sub?target=clash&url=x"
        );
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https, http"));
        headers.insert(
            "x-forwarded-host",
            HeaderValue::from_static("edge.example.com, internal"),
        );
        assert_eq!(
            super::build_request_url(&headers, "/sub", "", false),
            "http://sub.example.com:27100/sub"
        );
        assert_eq!(
            super::build_request_url(&headers, "/sub", "target=clash", true),
            "https://edge.example.com/sub?target=clash"
        );
        let mut bad = HeaderMap::new();
        bad.insert("host", HeaderValue::from_static("bad host/path"));
        assert_eq!(
            super::build_request_url(&bad, "/sub", "a=1", false),
            "/sub?a=1"
        );
    }

    #[test]
    fn create_missing_region_groups_only_for_default_remote_config() {
        use crate::models::RemoteConfigItem;
        let item = |url: &str, is_default: bool| RemoteConfigItem {
            group: "g".into(),
            label: url.into(),
            url: url.into(),
            tags: Vec::new(),
            is_default,
            builtin_id: None,
            dynamic_rule_id: None,
        };
        let fallback = vec![item("https://cfg.example/a.ini", false), item("https://cfg.example/b.ini", false)];
        assert!(super::is_default_remote_config(" https://cfg.example/a.ini ", &fallback));
        assert!(!super::is_default_remote_config("https://cfg.example/b.ini", &fallback));
        assert!(!super::is_default_remote_config("", &fallback));
        assert!(!super::is_default_remote_config("https://cfg.example/a.ini", &[]));
        let explicit = vec![item("https://cfg.example/a.ini", false), item("https://cfg.example/b.ini", true)];
        assert!(super::is_default_remote_config("https://cfg.example/b.ini", &explicit));
        assert!(!super::is_default_remote_config("https://cfg.example/a.ini", &explicit));
    }
    #[test]
    fn region_group_repair_is_target_gated_and_refreshes_headers() {
        let yaml = r#"proxies:
  - name: "🇭🇰 net-hk-01"
    type: vless
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "DIRECT"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: ["DIRECT"]
    url: http://www.gstatic.com/generate_204
    interval: 300
"#;
        let make_response = || crate::cache::CachedResponse {
            status: 200,
            headers: vec![
                ("content-type".into(), "text/yaml; charset=utf-8".into()),
                ("etag".into(), "\"upstream\"".into()),
            ],
            body: bytes::Bytes::from(yaml),
        };

        let mut non_clash = make_response();
        super::apply_region_group_repair(&mut non_clash, "singbox", false);
        assert_eq!(non_clash.body.as_ref(), yaml.as_bytes());
        assert!(non_clash.headers.iter().any(|(key, _)| key == "etag"));

        let mut auto_target = make_response();
        super::apply_region_group_repair(&mut auto_target, "auto", false);
        assert_eq!(auto_target.body.as_ref(), yaml.as_bytes());

        let mut mihomo = make_response();
        super::apply_region_group_repair(&mut mihomo, "mihomo", false);
        assert_ne!(mihomo.body.as_ref(), yaml.as_bytes());

        let mut clash = make_response();
        super::apply_region_group_repair(&mut clash, "clash", false);
        let repaired = String::from_utf8(clash.body.to_vec()).unwrap();
        let doc: serde_yaml::Value = serde_yaml::from_str(&repaired).unwrap();
        let hk_members = doc
            .get("proxy-groups")
            .and_then(serde_yaml::Value::as_sequence)
            .unwrap()
            .iter()
            .find(|group| {
                group.get("name").and_then(serde_yaml::Value::as_str)
                    == Some("🇭🇰 香港节点")
            })
            .and_then(|group| group.get("proxies"))
            .and_then(serde_yaml::Value::as_sequence)
            .unwrap()
            .iter()
            .filter_map(serde_yaml::Value::as_str)
            .collect::<Vec<_>>();
        assert_eq!(hk_members, vec!["🇭🇰 net-hk-01"]);
        assert!(clash.headers.iter().all(|(key, _)| key != "etag"));

        let mut malformed = crate::cache::CachedResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/plain".into())],
            body: bytes::Bytes::from_static(b"not: [valid"),
        };
        super::apply_region_group_repair(&mut malformed, "clash", false);
        assert_eq!(malformed.body.as_ref(), b"not: [valid");
    }

    #[test]
    fn internal_rule_and_duplicate_config_helpers_work() {
        assert!(super::is_internal_rule_url("/__sg/rules/cm-online-full-cf.ini"));
        assert!(super::is_internal_rule_url(
            "https://sub.example.com/__sg/rules/cm-online-full-cf.ini"
        ));
        assert!(super::is_internal_rule_url(
            "https%253A%252F%252Frules.subgate.invalid%252F__sg%252Frules%252Ffoo.ini"
        ));
        assert!(super::is_internal_callback_url(
            "http://127.0.0.1:27100/__sg/f/abc123"
        ));
        assert_eq!(
            super::sanitize_public_rule_url("https://sub.example.com/__sg/rules/a.ini"),
            ""
        );
        assert_eq!(
            super::sanitize_public_rule_url("https://example.com/r.ini"),
            "https://example.com/r.ini"
        );
        assert!(super::has_multiple_config_params(
            "target=clash&config=https://a.com/1.ini&config=https://b.com/2.ini"
        ));
        assert!(!super::has_multiple_config_params(
            "target=clash&config=https://a.com/1.ini"
        ));
    }

    #[test]
    fn docker_internal_callback_origin_validates_hostname() {
        assert_eq!(
            super::docker_internal_callback_origin_from_hostname("subgate", 27100).as_deref(),
            Some("http://subgate:27100")
        );
        assert_eq!(
            super::docker_internal_callback_origin_from_hostname("a1b2c3d4e5f6", 27100).as_deref(),
            Some("http://a1b2c3d4e5f6:27100")
        );
        assert_eq!(
            super::docker_internal_callback_origin_from_hostname("node-1.local", 27100).as_deref(),
            Some("http://node-1.local:27100")
        );
        assert!(super::docker_internal_callback_origin_from_hostname("localhost", 27100).is_none());
        assert!(super::docker_internal_callback_origin_from_hostname("127.0.0.1", 27100).is_none());
        assert!(super::docker_internal_callback_origin_from_hostname("::1", 27100).is_none());
        assert!(super::docker_internal_callback_origin_from_hostname("bad host/path", 27100).is_none());
        assert!(super::docker_internal_callback_origin_from_hostname(" ", 27100).is_none());
    }

    #[test]
    fn default_routing_and_app_timeouts_allow_slow_conversions() {
        let defaults = crate::models::RoutingSettings::default();
        assert_eq!(defaults.attempt_timeout_ms, 20_000);
        assert_eq!(defaults.total_timeout_ms, 35_000);

        let mut cfg = crate::config::ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        cfg.upstream_timeout_ms = 60_000;
        let state = crate::app::AppState::new(cfg).unwrap();
        let routing = state.pool.routing();
        assert_eq!(routing.total_timeout_ms, 60_000);
        assert_eq!(routing.attempt_timeout_ms, 30_000);
    }

    #[test]
    fn callback_origin_falls_back_to_public_base_url_before_loopback() {
        let mut cfg = crate::config::ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        cfg.port = 27100;
        let state = crate::app::AppState::new(cfg).unwrap();
        let mut settings = (*state.get_settings()).clone();
        settings.public_base_url = "https://sub.example.com/".into();
        let headers = HeaderMap::new();
        let origin = super::resolve_service_callback_origin_for_peer(&state, &settings, &headers, false);
        assert_eq!(origin, "https://sub.example.com");

        let fetch_url = crate::rule_center::dynamic_rule_fetch_url("cm-online-full-cf", &settings, Some(&origin));
        assert_eq!(fetch_url, "https://sub.example.com/__sg/rules/cm-online-full-cf.ini");
    }

    #[tokio::test]
    async fn single_backend_retries_once_on_transient_eof_instead_of_502() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let n = hits_clone.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                if n == 0 {
                    // Simulate stale keep-alive / abrupt upstream EOF on first attempt.
                    drop(socket);
                } else {
                    let body = "proxies:
  - {name: HK, type: ss, server: 1.1.1.1, port: 443}
";
                    let resp = format!(
                        "HTTP/1.1 200 OK
Content-Type: text/plain
Content-Length: {}
Connection: close

{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                }
            }
        });

        let mut cfg = crate::config::ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        let state = crate::app::AppState::new(cfg).unwrap();
        state
            .db
            .insert_backend(
                "solo",
                &format!("http://{addr}"),
                "",
                1,
                true,
                false,
                None,
                "",
                "manual",
            )
            .unwrap();
        crate::admin::reload_pool_from_db(&state).unwrap();

        let headers = HeaderMap::new();
        let parsed = super::parse_subscription_request("/sub", "target=clash&url=https://a.example/sub");
        let ctx = crate::upstream::SelectionContext::default();
        let result = super::dispatch_upstream(
            &state,
            &axum::http::Method::GET,
            "/sub",
            "target=clash&url=https://a.example/sub",
            &headers,
            &[],
            "127.0.0.1",
            &parsed,
            None,
            &ctx,
        )
        .await;

        let _ = server.await;
        assert_eq!(result.response.status, 200);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(result.attempts.len(), 2);
        assert_eq!(result.attempts[0].outcome, "connect_error");
        assert_eq!(result.attempts[1].outcome, "success");
    }

    fn encode_b64_for_test(input: &[u8]) -> String {
        const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
        for chunk in input.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = *chunk.get(1).unwrap_or(&0) as u32;
            let b2 = *chunk.get(2).unwrap_or(&0) as u32;
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(TABLE[(n & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    #[test]
    fn preview_parses_clash_yaml_with_counts_and_sample_limit() {
        let mut yaml = String::from("proxies:\n");
        for i in 1..=10 {
            let proto = if i % 2 == 0 { "trojan" } else { "vmess" };
            yaml.push_str(&format!(
                "  - name: Node-{i}\n    type: {proto}\n    server: secret-{i}.example.com\n    port: 443\n    password: super-secret-{i}\n    uuid: 11111111-1111-1111-1111-11111111111{i}\n"
            ));
        }
        yaml.push_str(
            "proxy-groups:\n  - name: Proxy\n    type: select\n    proxies: [Node-1]\n  - name: Auto\n    type: url-test\n    proxies: [Node-1]\nrules:\n  - DOMAIN-SUFFIX,google.com,Proxy\n  - GEOIP,CN,DIRECT\n  - MATCH,Proxy\n",
        );

        let res = super::analyze_preview_response(
            200,
            true,
            Some(200),
            &[("content-type".into(), "text/yaml; charset=utf-8".into())],
            yaml.as_bytes(),
            "clash",
            42,
        );
        assert!(res.ok);
        assert_eq!(res.format, "clash_yaml");
        assert_eq!(res.status, 200);
        assert_eq!(res.bytes, yaml.len());
        assert_eq!(res.elapsed_ms, 42);
        assert_eq!(res.node_count, Some(10));
        assert_eq!(res.group_count, Some(2));
        assert_eq!(res.rule_count, Some(3));
        assert_eq!(res.protocol_counts.get("vmess"), Some(&5));
        assert_eq!(res.protocol_counts.get("trojan"), Some(&5));
        assert_eq!(res.sample.len(), super::PREVIEW_SAMPLE_LIMIT);
        assert_eq!(res.sample[0].name, "Node-1");
        assert_eq!(res.sample[0].protocol, "vmess");
        assert!(res.warnings.is_empty());
        let json = serde_json::to_string(&res).unwrap();
        assert!(!json.contains("secret-1.example.com"));
        assert!(!json.contains("super-secret"));
        assert!(!json.contains("11111111-1111"));
    }

    #[test]
    fn preview_parses_base64_uri_list_without_leaking_credentials() {
        let vmess_json = r#"{"v":"2","ps":"HK-VMess","add":"secret.vmess.host","port":"443","id":"deadbeef-uuid"}"#;
        let vmess_uri = format!("vmess://{}", encode_b64_for_test(vmess_json.as_bytes()));
        let lines = format!(
            "{vmess_uri}\nvless://secret-uuid@secret.vless.host:443?security=tls#JP%20VLESS\ntrojan://secret-pass@secret.trojan.host:443#US-Trojan\nhy2://secret-pw@secret.hy2.host:443#SG-Hy2\n"
        );
        let b64 = encode_b64_for_test(lines.as_bytes());

        let res = super::analyze_preview_response(
            200,
            true,
            Some(200),
            &[("content-type".into(), "text/plain; charset=utf-8".into())],
            b64.as_bytes(),
            "v2ray",
            18,
        );
        assert!(res.ok);
        assert_eq!(res.format, "base64_uri");
        assert_eq!(res.node_count, Some(4));
        assert_eq!(res.group_count, None);
        assert_eq!(res.rule_count, None);
        assert_eq!(res.protocol_counts.get("vmess"), Some(&1));
        assert_eq!(res.protocol_counts.get("vless"), Some(&1));
        assert_eq!(res.protocol_counts.get("trojan"), Some(&1));
        assert_eq!(res.protocol_counts.get("hysteria2"), Some(&1));
        assert_eq!(res.sample[0].name, "HK-VMess");
        assert_eq!(res.sample[1].name, "JP VLESS");
        assert_eq!(res.sample[2].name, "US-Trojan");
        assert_eq!(res.sample[3].name, "SG-Hy2");
        let json = serde_json::to_string(&res).unwrap();
        assert!(!json.contains("secret.vmess.host"));
        assert!(!json.contains("deadbeef-uuid"));
        assert!(!json.contains("secret-pass"));
    }

    #[test]
    fn preview_detects_html_response() {
        let html = b"<!DOCTYPE html><html><body>Login Required</body></html>";
        let res = super::analyze_preview_response(
            200,
            true,
            Some(200),
            &[("content-type".into(), "text/html; charset=utf-8".into())],
            html,
            "clash",
            25,
        );
        assert!(!res.ok);
        assert_eq!(res.format, "html");
        assert_eq!(res.node_count, None);
        assert!(res.warnings.iter().any(|w| w.code == "html_response"));
    }

    #[test]
    fn preview_detects_zero_nodes_in_clash_yaml_and_empty_body() {
        let yaml = b"proxies: []\nproxy-groups:\n  - name: Proxy\n    type: select\nrules:\n  - MATCH,DIRECT\n";
        let res = super::analyze_preview_response(
            200,
            true,
            Some(200),
            &[],
            yaml,
            "clash",
            12,
        );
        assert!(!res.ok);
        assert_eq!(res.format, "clash_yaml");
        assert_eq!(res.node_count, Some(0));
        assert_eq!(res.group_count, Some(1));
        assert_eq!(res.rule_count, Some(1));
        assert!(res.warnings.iter().any(|w| w.code == "empty_nodes"));

        let empty = super::analyze_preview_response(200, true, Some(200), &[], b"   ", "clash", 5);
        assert!(!empty.ok);
        assert_eq!(empty.node_count, Some(0));
        assert!(empty.warnings.iter().any(|w| w.code == "empty_nodes"));
    }

    #[test]
    fn preview_rejects_oversized_response_over_4mb() {
        let body = vec![b'a'; super::PREVIEW_MAX_BODY_BYTES + 1];
        let res = super::analyze_preview_response(
            200,
            true,
            Some(200),
            &[],
            &body,
            "clash",
            99,
        );
        assert!(!res.ok);
        assert_eq!(res.format, "oversized");
        assert_eq!(res.bytes, super::PREVIEW_MAX_BODY_BYTES + 1);
        assert!(res.warnings.iter().any(|w| w.code == "response_too_large"));
    }

    #[test]
    fn preview_maps_unreachable_http_error_and_unsupported_target() {
        let unreachable = super::analyze_preview_response(502, false, None, &[], b"", "clash", 100);
        assert!(!unreachable.ok);
        assert!(unreachable.warnings.iter().any(|w| w.code == "upstream_unreachable"));

        let http_err = super::analyze_preview_response(403, true, Some(403), &[], b"forbidden", "clash", 30);
        assert!(!http_err.ok);
        assert_eq!(http_err.status, 403);
        assert!(http_err.warnings.iter().any(|w| w.code == "upstream_http_error"));

        let surge = super::analyze_preview_response(
            200,
            true,
            Some(200),
            &[],
            b"[General]\nloglevel = notify\n",
            "surge",
            22,
        );
        assert!(surge.ok);
        assert_eq!(surge.format, "surge");
        assert_eq!(surge.status, 200);
        assert_eq!(surge.bytes, 28);
        assert_eq!(surge.node_count, None);
        assert!(surge.warnings.iter().any(|w| w.code == "unsupported_format"));
    }

    #[test]
    fn preview_path_validation_enforces_whitelist() {
        assert_eq!(super::validate_public_preview_path("/sub"), Ok("/sub"));
        assert_eq!(super::validate_public_preview_path("/sub2clashr"), Ok("/sub2clashr"));
        assert!(super::validate_public_preview_path("https://example.com/sub").is_err());
        assert!(super::validate_public_preview_path("//example.com/sub").is_err());
        assert!(super::validate_public_preview_path("/sub?target=clash").is_err());
        assert!(super::validate_public_preview_path("/readconf").is_err());
        assert!(super::validate_public_preview_path("/api/admin/settings").is_err());
    }

    #[test]
    fn mozilla_prefixed_proxy_client_ua_is_not_rewritten_as_browser() {
        assert!(!super::should_rewrite_browser_ua(
            "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) Shadowrocket/2.2.50"
        ));
        assert!(!super::should_rewrite_browser_ua("Mozilla/5.0 Clash/1.0"));
        assert!(super::should_rewrite_browser_ua(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0"
        ));

        let mut proxy_headers = axum::http::HeaderMap::new();
        let shadow_ua =
            "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) Shadowrocket/2.2.50";
        proxy_headers.insert(
            "user-agent",
            axum::http::HeaderValue::from_static(shadow_ua),
        );
        assert_eq!(
            super::upstream_user_agent(&proxy_headers)
                .and_then(|v| v.to_str().ok().map(str::to_owned))
                .as_deref(),
            Some(shadow_ua)
        );
        assert!(!super::is_browser_request(&proxy_headers));

        let mut browser_headers = axum::http::HeaderMap::new();
        browser_headers.insert(
            "user-agent",
            axum::http::HeaderValue::from_static(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0",
            ),
        );
        assert_eq!(
            super::upstream_user_agent(&browser_headers)
                .and_then(|v| v.to_str().ok().map(str::to_owned))
                .as_deref(),
            Some(super::BROWSER_FALLBACK_USER_AGENT)
        );
    }

    #[test]
    fn rule_execution_plan_rejects_builtin_list_and_incompatible_profile_fields() {
        let builtin = crate::builtin_rules::all().first().unwrap();
        let mut settings = crate::models::RuntimeSettings::default();
        let query = format!(
            "target=clash&list=true&url=https://example.com/sub&config={}",
            builtin.route_path()
        );
        let parsed = super::parse_subscription_request("/sub", &query);
        let plan = super::RuleExecutionPlan {
            settings: &settings,
            builtin: Some(builtin),
            dynamic: None,
        };
        assert_eq!(
            plan.prepare("/sub", &parsed, "clash", &query).err(),
            Some(crate::exchange::formats::UNREPRESENTABLE)
        );

        // Region group template kind/timeout incompatibility
        let q_plain = format!(
            "target=singbox&url=https://example.com/sub&config={}",
            builtin.route_path()
        );
        let p_plain = super::parse_subscription_request("/sub", &q_plain);
        settings.rule_postprocess.region_groups_enabled = true;
        settings.rule_postprocess.region_group_template.kind = "fallback".into();
        let plan_bad_kind = super::RuleExecutionPlan {
            settings: &settings,
            builtin: Some(builtin),
            dynamic: None,
        };
        assert_eq!(
            plan_bad_kind.prepare("/sub", &p_plain, "singbox", &q_plain).err(),
            Some(crate::exchange::formats::UNREPRESENTABLE)
        );

        settings.rule_postprocess.region_group_template.kind = "url-test".into();
        settings.rule_postprocess.region_group_template.timeout = Some(5);
        let plan_bad_timeout = super::RuleExecutionPlan {
            settings: &settings,
            builtin: Some(builtin),
            dynamic: None,
        };
        assert_eq!(
            plan_bad_timeout.prepare("/sub", &p_plain, "singbox", &q_plain).err(),
            Some(crate::exchange::formats::UNREPRESENTABLE)
        );

        // Incompatible extra_rules on Apple targets (non-ISO2 GEOIP)
        settings.rule_postprocess.region_group_template.timeout = None;
        settings.rule_postprocess.prevent_dns_leak = false;
        settings.rule_postprocess.extra_rules = vec!["GEOIP,cloudflare,DIRECT".into()];
        let q_surge = format!(
            "target=surge&ver=5&url=https://example.com/sub&config={}",
            builtin.route_path()
        );
        let p_surge = super::parse_subscription_request("/sub", &q_surge);
        let plan_bad_extra = super::RuleExecutionPlan {
            settings: &settings,
            builtin: Some(builtin),
            dynamic: None,
        };
        assert_eq!(
            plan_bad_extra.prepare("/sub", &p_surge, "surge", &q_surge).err(),
            Some(crate::exchange::formats::UNREPRESENTABLE)
        );
    }
}

