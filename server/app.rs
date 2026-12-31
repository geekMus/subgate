use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode};
use axum::middleware::{Next, map_response};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use tokio::sync::broadcast;

use crate::admin;
use crate::assets::{serve_admin_asset, serve_public_asset, serve_public_index};
use crate::auth::{AdminCredential, SessionStore, hash_secret};
use crate::cache::ResponseCache;
use crate::config::{DEFAULT_ADMIN_PASSWORD, ServerConfig};
use crate::db::{GuardDatabase, now_ms};
use crate::geo::IpGeoResolver;
use crate::guard::GuardEngine;
use crate::ip::{TrustedProxySet, resolve_client_ip_with_set};
use crate::models::{
    PublicShortLinkCreateInput, RequestLogRecord, RoutingSettings, RuntimeSettings,
    ShortLinkCreated,
};
use crate::proxy::{
    handle_guarded_proxy, handle_guarded_short_link, is_blocked_public_admin_path,
    is_guarded_path,
};
use crate::short_links::{
    CreateShortLinkError, create_or_reuse_public_short_link, find_source_cycle_for_target,
    normalize_lookup_code, normalize_short_link_target, own_gateway_authorities,
    split_target_path,
};
use crate::upstream::{BackendPool, build_pool_from_records_with_store, probe_backend};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionDiagnosticEntry {
    pub ts: i64,
    pub report: crate::region_policy::RegionPolicyReport,
}

#[derive(Default)]
pub struct Metrics {
    pub requests_total: AtomicU64,
    pub allowed_total: AtomicU64,
    pub blocked_total: AtomicU64,
    pub ratelimited_total: AtomicU64,
    pub errors_total: AtomicU64,
    pub failover_requests: AtomicU64,
    pub cache_hits: AtomicU64,
    pub cache_stale: AtomicU64,
    pub cache_coalesced: AtomicU64,
    pub cache_misses: AtomicU64,
    pub empty_nodes_retries_total: AtomicU64,
    pub region_policy_applied_total: AtomicU64,
    pub region_policy_errors_total: AtomicU64,
    pub region_policy_groups_created_total: AtomicU64,
    pub region_policy_conflicts_total: AtomicU64,
    pub region_policy_unmatched_total: AtomicU64,
    pub region_geo_lookups_total: AtomicU64,
    pub region_geo_cache_hits_total: AtomicU64,
    pub region_geo_timeouts_total: AtomicU64,
    pub latency_buckets: [AtomicU64; 9],
    pub latency_sum_ms: AtomicU64,
    pub latency_count: AtomicU64,
}

impl Metrics {
    pub fn observe_latency(&self, latency_ms: u64) {
        const BOUNDS: [u64; 8] = [50, 100, 250, 500, 1000, 2500, 5000, 10000];
        let index = BOUNDS
            .iter()
            .position(|bound| latency_ms <= *bound)
            .unwrap_or(BOUNDS.len());
        self.latency_buckets[index].fetch_add(1, Ordering::Relaxed);
        self.latency_sum_ms.fetch_add(latency_ms, Ordering::Relaxed);
        self.latency_count.fetch_add(1, Ordering::Relaxed);
    }
}

const LOG_WRITER_MAX_BATCH: usize = 64;

struct PendingLogWrite {
    log: crate::db::PreparedRequestLog,
    reply: tokio::sync::oneshot::Sender<rusqlite::Result<RequestLogRecord>>,
}

/// 异步请求日志批量提交器（Group Commit）。
/// 使用独立命名 OS 线程而非 `tokio::spawn`，确保 `AppState::new` 可在非 Tokio 同步测试中调用，
/// 并在所有 `AppState` clone 释放后自然退出。
#[derive(Clone)]
pub struct LogBatchWriter {
    tx: std::sync::mpsc::Sender<PendingLogWrite>,
}

impl LogBatchWriter {
    pub fn spawn(db: Arc<GuardDatabase>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<PendingLogWrite>();
        std::thread::Builder::new()
            .name("sg-log-writer".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    let mut batch = Vec::with_capacity(16);
                    let mut replies = Vec::with_capacity(16);
                    batch.push(first.log);
                    replies.push(first.reply);
                    while batch.len() < LOG_WRITER_MAX_BATCH {
                        match rx.try_recv() {
                            Ok(next) => {
                                batch.push(next.log);
                                replies.push(next.reply);
                            }
                            Err(_) => break,
                        }
                    }
                    let results = db.insert_prepared_logs(batch);
                    for (reply, res) in replies.into_iter().zip(results) {
                        let _ = reply.send(res);
                    }
                }
            })
            .expect("failed to spawn sg-log-writer thread");
        Self { tx }
    }

    pub async fn write(
        &self,
        log: crate::db::PreparedRequestLog,
    ) -> rusqlite::Result<RequestLogRecord> {
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        self.tx
            .send(PendingLogWrite {
                log,
                reply: reply_tx,
            })
            .map_err(|_| {
                rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(
                    "log writer stopped",
                )))
            })?;
        reply_rx.await.map_err(|_| {
            rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(
                "log writer dropped reply",
            )))
        })?
    }
}

#[derive(Clone)]
pub struct AppState {
    pub exchange: Arc<crate::exchange::Exchange>,
    pub config: Arc<ServerConfig>,
    pub db: Arc<GuardDatabase>,
    pub log_writer: LogBatchWriter,
    pub guard: Arc<GuardEngine>,
    pub http: crate::net_proxy::DynamicClient,
    pub outbound: crate::net_guard::OutboundClient,
    pub geo: Arc<IpGeoResolver>,
    pub node_geo: Arc<crate::node_geo::NodeGeoResolver>,
    pub log_tx: broadcast::Sender<RequestLogRecord>,
    region_diagnostics: Arc<Mutex<std::collections::VecDeque<RegionDiagnosticEntry>>>,
    pub pool: Arc<BackendPool>,
    pub cache: Arc<ResponseCache>,
    pub started_at: Instant,
    pub metrics: Arc<Metrics>,
    pub sessions: Arc<SessionStore>,
    pub converters: Arc<crate::converters::ConverterService>,
    pub node_mask: Arc<crate::node_mask::NodeMaskService>,
    pub release_notes: Arc<crate::release_notes::ReleaseNotesService>,
    admin_auth: Arc<RwLock<AdminCredential>>,
    settings: Arc<RwLock<Arc<RuntimeSettings>>>,
    settings_revision: Arc<AtomicU64>,
    rule_sets_revision: Arc<AtomicU64>,
    trusted_proxies: Arc<RwLock<Arc<TrustedProxySet>>>,
    pending_totp: Arc<Mutex<Option<String>>>,
}

impl AppState {
    pub fn new(config: ServerConfig) -> rusqlite::Result<Self> {
        let db = Arc::new(GuardDatabase::open(&config.db_path)?);
        crate::converters::migrate_managed_backend_names(&db);
        let admin_auth = if let Some(hash) = db.load_admin_password_hash() {
            AdminCredential::Hashed(hash)
        } else if let Some(plain) = config.admin_password.clone() {
            AdminCredential::Plain(plain)
        } else {
            AdminCredential::Plain(DEFAULT_ADMIN_PASSWORD.to_string())
        };
        let initial_settings = db.load_settings(&config.default_settings);
        let initial_trusted_proxies =
            TrustedProxySet::parse(&initial_settings.trusted_proxies).unwrap_or_default();
        let guard = Arc::new(GuardEngine::new(db.clone()));
        let initial_proxy = crate::net_proxy::ResolvedProxy::from_settings(&initial_settings)
            .ok()
            .flatten();
        let http = crate::net_proxy::DynamicClient::new(
            crate::net_proxy::build_http_client(initial_proxy.as_ref())
                .expect("failed to build reqwest client"),
        );
        let (log_tx, _) = broadcast::channel(512);
        let geo = Arc::new(IpGeoResolver::new(db.clone(), http.clone()));
        let outbound =
            crate::net_guard::OutboundClient::new(config.outbound_policy(), initial_proxy.as_ref())
                .expect("failed to build outbound HTTP client");
        let total_timeout = config.upstream_timeout_ms.clamp(1_000, 300_000);
        let default_routing = RoutingSettings {
            total_timeout_ms: total_timeout,
            attempt_timeout_ms: ((total_timeout * 4) / 7).clamp(500, 30_000).min(total_timeout),
            ..RoutingSettings::default()
        }
        .normalized();
        let routing = db.load_routing(&default_routing);
        crate::converters::retire_legacy_process_instances(&config, &db);
        let records = db.list_backends()?;
        let store = db.secure_store();
        let pool = Arc::new(build_pool_from_records_with_store(
            records,
            routing,
            config.secret_key.as_deref(),
            Some(&store),
        ));

        let log_writer = LogBatchWriter::spawn(Arc::clone(&db));
        let release_notes = Arc::new(crate::release_notes::ReleaseNotesService::new(
            Arc::clone(&db),
            http.clone(),
        ));
        Ok(Self {
            exchange: Arc::new(crate::exchange::Exchange::new(&db)),
            config: Arc::new(config),
            db,
            log_writer,
            guard,
            http,
            outbound,
            geo,
            node_geo: Arc::new(crate::node_geo::NodeGeoResolver::new()),
            log_tx,
            region_diagnostics: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            pool,
            cache: Arc::new(ResponseCache::new()),
            started_at: Instant::now(),
            metrics: Arc::new(Metrics::default()),
            sessions: Arc::new(SessionStore::new()),
            converters: Arc::new(crate::converters::ConverterService::new()),
            node_mask: Arc::new(crate::node_mask::NodeMaskService::new()),
            release_notes,
            admin_auth: Arc::new(RwLock::new(admin_auth)),
            settings: Arc::new(RwLock::new(Arc::new(initial_settings))),
            settings_revision: Arc::new(AtomicU64::new(1)),
            rule_sets_revision: Arc::new(AtomicU64::new(1)),
            trusted_proxies: Arc::new(RwLock::new(Arc::new(initial_trusted_proxies))),
            pending_totp: Arc::new(Mutex::new(None)),
        })
    }

    pub fn get_settings(&self) -> Arc<RuntimeSettings> {
        Arc::clone(&self.settings.read().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn settings_revision(&self) -> u64 {
        self.settings_revision.load(Ordering::Acquire)
    }

    pub fn rule_sets_revision(&self) -> u64 {
        self.rule_sets_revision.load(Ordering::Acquire)
    }

    pub fn bump_rule_sets_revision(&self) {
        self.rule_sets_revision.fetch_add(1, Ordering::AcqRel);
    }

    pub fn set_settings(&self, next: RuntimeSettings) {
        let previous = self.get_settings();
        let proxy_changed = previous.proxy_mode != next.proxy_mode
            || previous.proxy_url != next.proxy_url
            || previous.proxy_bypass != next.proxy_bypass;
        if proxy_changed
            && let Ok(proxy) = crate::net_proxy::ResolvedProxy::from_settings(&next)
        {
            if let Ok(client) = crate::net_proxy::build_http_client(proxy.as_ref()) {
                self.http.replace(client);
            }
            let _ = self.outbound.set_proxy(proxy.as_ref());
        }
        let trusted = TrustedProxySet::parse(&next.trusted_proxies).unwrap_or_default();
        {
            let mut guard = self.settings.write().unwrap_or_else(|e| e.into_inner());
            *guard = Arc::new(next);
        }
        self.settings_revision.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.trusted_proxies.write() {
            *guard = Arc::new(trusted);
        }
    }

    pub fn record_region_diagnostic(&self, report: crate::region_policy::RegionPolicyReport) {
        if let Ok(mut guard) = self.region_diagnostics.lock() {
            guard.push_front(RegionDiagnosticEntry {
                ts: now_ms(),
                report,
            });
            while guard.len() > 24 {
                guard.pop_back();
            }
        }
    }

    pub fn region_diagnostics(&self) -> Vec<RegionDiagnosticEntry> {
        self.region_diagnostics
            .lock()
            .map(|guard| guard.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn get_trusted_proxies(&self) -> Arc<TrustedProxySet> {
        Arc::clone(
            &self
                .trusted_proxies
                .read()
                .expect("trusted proxies rwlock poisoned"),
        )
    }

    pub async fn verify_admin_password_async(&self, candidate: &str) -> bool {
        let state = self.clone();
        let candidate = candidate.to_string();
        tokio::task::spawn_blocking(move || state.verify_admin_password(&candidate))
            .await
            .unwrap_or(false)
    }

    pub fn verify_admin_password(&self, candidate: &str) -> bool {
        self.admin_auth
            .read()
            .map(|credential| credential.verify(candidate))
            .unwrap_or(false)
    }

    pub fn using_default_admin_password(&self) -> bool {
        self.admin_auth
            .read()
            .map(|credential| match &*credential {
                AdminCredential::Plain(plain) => plain == DEFAULT_ADMIN_PASSWORD,
                AdminCredential::Hashed(_) => false,
            })
            .unwrap_or(false)
    }

    pub fn admin_password_needs_rehash(&self) -> bool {
        self.admin_auth
            .read()
            .map(|credential| match &*credential {
                AdminCredential::Hashed(stored) => {
                    crate::auth::is_legacy_secret_hash(stored)
                }
                AdminCredential::Plain(_) => false,
            })
            .unwrap_or(false)
    }

    pub(crate) fn encrypt_secret(&self, plain: &str) -> String {
        let store = self.db.secure_store();
        crate::upstream::encrypt_token_with_store(
            plain,
            self.config.secret_key.as_deref(),
            Some(&store),
        )
    }

    pub(crate) fn decrypt_secret(&self, stored: &str) -> String {
        let store = self.db.secure_store();
        crate::upstream::decrypt_token_with_store(
            stored,
            self.config.secret_key.as_deref(),
            Some(&store),
        )
    }

    pub fn load_totp_secret(&self) -> Option<String> {
        let stored = self.db.get_app_setting("adminTotpSecret")?;
        let secret = self.decrypt_secret(&stored);
        (!secret.is_empty()).then_some(secret)
    }

    pub fn totp_enabled(&self) -> bool {
        self.load_totp_secret().is_some()
    }

    pub fn save_totp_secret(&self, secret_hex: &str) -> rusqlite::Result<()> {
        let stored = self.encrypt_secret(secret_hex);
        self.db.set_app_setting("adminTotpSecret", &stored)
    }

    pub fn clear_totp_secret(&self) -> rusqlite::Result<()> {
        self.set_pending_totp_secret(None);
        self.db.delete_app_setting("adminTotpSecret")
    }

    pub fn pending_totp_secret(&self) -> Option<String> {
        self.pending_totp
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub fn set_pending_totp_secret(&self, secret: Option<String>) {
        if let Ok(mut guard) = self.pending_totp.lock() {
            *guard = secret;
        }
    }

    pub fn verify_totp_now(&self, code: &str) -> bool {
        let Some(secret) = self.load_totp_secret() else {
            return false;
        };
        let Some(step) = crate::auth::verify_totp_code_step(
            &secret,
            code,
            (crate::db::now_ms() / 1000) as u64,
        ) else {
            return false;
        };
        self.sessions.accept_totp_step(step)
    }

    pub fn update_admin_password(&self, new_password: &str) -> Result<(), String> {
        let hash = hash_secret(new_password);
        self.db
            .save_admin_password_hash(&hash)
            .map_err(|error| error.to_string())?;
        let mut credential = self
            .admin_auth
            .write()
            .map_err(|_| "admin auth lock poisoned".to_string())?;
        *credential = AdminCredential::Hashed(hash);
        Ok(())
    }

    pub fn spawn_cleanup_task(&self) -> tokio::task::JoinHandle<()> {
        let mem_state = self.clone();
        tokio::spawn(async move {
            let mut mem_ticker = tokio::time::interval(Duration::from_secs(60));
            mem_ticker.tick().await;
            loop {
                mem_ticker.tick().await;
                let settings = mem_state.get_settings();
                mem_state.guard.prune_memory_buckets(
                    settings.rate_limit_window_sec,
                    settings.sub_id_rate_limit_window_sec,
                );
            }
        });
        let state = self.clone();
        let interval = Duration::from_secs(state.config.cleanup_interval_sec);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            loop {
                // The first tick fires immediately, so retention is enforced at startup too.
                ticker.tick().await;
                let settings = state.get_settings();
                let db = state.db.clone();
                let prune_settings = Arc::clone(&settings);
                let expired = tokio::task::spawn_blocking(move || {
                    let expired = db.cleanup_expired_blacklist().unwrap_or(0);
                    let _ = db.prune_logs_older_than_days(prune_settings.log_retention_days);
                    let _ = db.prune_logs_over_max_rows(prune_settings.log_max_rows);
                    let _ = db.prune_audit(5000);
                    let _ = db.prune_ip_geo(30, 50_000);
                    let _ = db.cleanup_expired_remember_tokens();
                    let _ = db.reclaim_space_if_needed(8 * 1024 * 1024);
                    expired
                })
                .await
                .unwrap_or(0);
                if expired > 0 {
                    state.guard.reload();
                }
                state.guard.prune_memory_buckets(
                    settings.rate_limit_window_sec,
                    settings.sub_id_rate_limit_window_sec,
                );
                state.sessions.cleanup();
            }
        })
    }

    /// Periodically probe every backend's /version endpoint and keep runtime
    /// health/version/latency data fresh.
    pub fn spawn_converter_task(&self) -> tokio::task::JoinHandle<()> {
        let state = self.clone();
        tokio::spawn(async move {
            crate::converters::migrate_managed_container_names(&state).await;
            loop {
                let interval_sec = state.config.converter_auto_update_check_sec.max(10);
                crate::converters::auto_update_sweep(&state).await;
                tokio::time::sleep(Duration::from_secs(interval_sec)).await;
            }
        })
    }

    pub fn spawn_probe_task(&self) -> tokio::task::JoinHandle<()> {
        let state = self.clone();
        tokio::spawn(async move {
            loop {
                let interval_sec = state.pool.routing().probe_interval_sec.max(5);
                probe_all_backends(&state).await;
                crate::exchange::refresh(&state).await;
                tokio::time::sleep(Duration::from_secs(interval_sec)).await;
            }
        })
    }
}

pub async fn probe_all_backends(state: &AppState) {
    let backends = state.pool.backends();
    let mut set = tokio::task::JoinSet::new();
    for backend in backends {
        let http = state.http.current();
        set.spawn(async move { (backend.id, probe_backend(&http, &backend).await) });
    }
    while let Some(res) = set.join_next().await {
        if let Ok((id, outcome)) = res {
            state.pool.record_probe(id, outcome);
        }
    }
}

async fn healthz() -> Response {
    // Public/admin health probes only need a liveness signal; no build or host metadata.
    body_response(
        StatusCode::OK,
        "application/json; charset=utf-8",
        "{\"ok\":true}\n".into(),
        false,
        "no-store",
    )
}

/// Split an authority (Host header or URL authority) into host and optional port.
/// Bracketed IPv6 literals are kept intact, including their brackets.
fn split_host_port(authority: &str) -> (&str, Option<&str>) {
    if let Some(after_open) = authority.strip_prefix('[')
        && let Some(end) = after_open.find(']')
    {
        let host_end = end + 2;
        let host = &authority[..host_end];
        let rest = &authority[host_end..];
        return (host, rest.strip_prefix(':'));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && !port.contains(':') => (host, Some(port)),
        _ => (authority, None),
    }
}

/// Keep loopback DEV_FRONTEND_URL usable from LAN browsers: when the Vite dev
/// origin points at loopback, rewrite its host to the host used to reach the
/// admin listener so LAN clients are sent to the same LAN address (not their
/// own loopback interface). Explicit non-loopback origins are left unchanged.
fn dev_redirect_origin(dev_origin: &str, request_host: Option<&str>) -> String {
    let dev_origin = dev_origin.trim_end_matches('/');
    let Some((scheme, rest)) = dev_origin.split_once("://") else {
        return dev_origin.to_string();
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    let (dev_host, dev_port) = split_host_port(authority);
    let is_loopback = matches!(dev_host, "127.0.0.1" | "localhost" | "::1" | "[::1]");
    if !is_loopback {
        return dev_origin.to_string();
    }
    let Some(request_host) = request_host.map(str::trim).filter(|value| !value.is_empty()) else {
        return dev_origin.to_string();
    };
    let (request_hostname, _) = split_host_port(request_host);
    let valid = !request_hostname.is_empty()
        && request_hostname.chars().all(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | '[' | ']' | ':')
        });
    if !valid {
        return dev_origin.to_string();
    }
    match dev_port {
        Some(port) => format!("{scheme}://{request_hostname}:{port}"),
        None => format!("{scheme}://{request_hostname}"),
    }
}

/// 302 redirect used in dev when DEV_FRONTEND_URL points at the Vite dev server.
fn dev_frontend_redirect(
    dev_origin: &str,
    request_host: Option<&str>,
    path: &str,
    query_raw: &str,
) -> Response {
    let origin = dev_redirect_origin(dev_origin, request_host);
    let mut location = format!("{origin}{path}");
    if !query_raw.is_empty() {
        location.push('?');
        location.push_str(query_raw);
    }

    match header::HeaderValue::from_str(&location) {
        Ok(value) => Response::builder()
            .status(StatusCode::FOUND)
            .header(header::LOCATION, value)
            .header(header::CACHE_CONTROL, "no-store")
            .body(Body::empty())
            .unwrap(),
        Err(_) => Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("Invalid DEV_FRONTEND_URL"))
            .unwrap(),
    }
}

/// Target URL on the public-page Vite dev server for a "/" or "/ui/*" request.
fn dev_public_target_url(dev_origin: &str, path: &str, query_raw: &str) -> String {
    let base = dev_origin.trim_end_matches('/');
    let mapped = if path == "/" { "/ui/" } else { path };
    if query_raw.is_empty() {
        format!("{base}{mapped}")
    } else {
        format!("{base}{mapped}?{query_raw}")
    }
}

/// Proxy the public page shell and its dev assets from the public-page Vite
/// dev server. The browser keeps the public listener origin, so generated
/// subscription links still point at HOST:PORT while code edits hot-reload.
async fn dev_public_proxy_response(
    state: &AppState,
    dev_origin: &str,
    method: &Method,
    path: &str,
    query_raw: &str,
) -> Response {
    let target = dev_public_target_url(dev_origin, path, query_raw);
    let http = state.http.current();
    let upstream = http
        .request(
            if *method == Method::HEAD {
                reqwest::Method::HEAD
            } else {
                reqwest::Method::GET
            },
            &target,
        )
        .send()
        .await;
    let upstream = match upstream {
        Ok(resp) => resp,
        Err(err) => {
            return crate::public_error::public_json_error_with_head(
                StatusCode::BAD_GATEWAY,
                crate::public_error::PublicErrorCode::BadGateway,
                Some(&format!(
                    "Public dev server unavailable: {}",
                    err.without_url()
                )),
                *method == Method::HEAD,
            );
        }
    };
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = upstream.headers().get(header::CONTENT_TYPE).cloned();
    let location = upstream.headers().get(header::LOCATION).cloned();
    let body = if *method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(upstream.bytes().await.unwrap_or_default())
    };
    let mut builder = Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .header(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP_PUBLIC_DEV),
        );
    if let Some(value) = content_type {
        builder = builder.header(header::CONTENT_TYPE, value);
    }
    if let Some(value) = location {
        builder = builder.header(header::LOCATION, value);
    }
    builder.body(body).unwrap()
}

fn not_found() -> Response {
    crate::public_error::public_json_error(
        StatusCode::NOT_FOUND,
        crate::public_error::PublicErrorCode::NotFound,
        None,
    )
}

/// Render the gateway's own /version payload (never proxied to an upstream backend).
fn render_public_version(provider: &str) -> String {
    let version = env!("SUBGATE_VERSION");
    let provider = provider.trim();
    if provider.is_empty() {
        format!("subgate v{version}\n")
    } else {
        format!("subgate v{version} provided by {provider}\n")
    }
}



/// Shared shell for every browser-facing public page (home and error pages).
/// All styling, icons and scripts are inline: zero external assets, zero CDN requests.
const PUBLIC_PAGE_TEMPLATE: &str = r##"<!doctype html>
<!--
  Subgate · __COPYRIGHT__
  Source: https://github.com/geekMus/subgate
  __PROJECT_DESCRIPTION__
-->
<html lang="__HTML_LANG__" data-theme="auto">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <meta name="color-scheme" content="light dark" />
  <meta name="robots" content="__ROBOTS__" />
  <meta name="application-name" content="subgate" />
  <meta name="author" content="geekMus" />
  <meta name="license" content="MIT" />
  <meta name="copyright" content="__COPYRIGHT__" />
  <meta name="source" content="https://github.com/geekMus/subgate" />
  <meta name="version" content="__VERSION__" />
  <meta name="description" content="__PROJECT_DESCRIPTION__" />
  <meta name="theme-color" media="(prefers-color-scheme: light)" content="#f1f3f8" />
  <meta name="theme-color" media="(prefers-color-scheme: dark)" content="#0a0a0a" />
  <title>__PAGE_TITLE__</title>
  <script type="application/ld+json" id="project-jsonld">__PROJECT_JSONLD__</script>
  <script type="application/json" id="app-version-info">__VERSION_INFO__</script>
  <link rel="icon" href="data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNTYgMjU2Ij4KICA8ZGVmcz4KICAgIDxsaW5lYXJHcmFkaWVudCBpZD0iYnJhbmRHcmFkaWVudCIgeDE9IjI4IiB5MT0iMTQiIHgyPSIyMjgiIHkyPSIyNDIiIGdyYWRpZW50VW5pdHM9InVzZXJTcGFjZU9uVXNlIj4KICAgICAgPHN0b3Agb2Zmc2V0PSIwIiBzdG9wLWNvbG9yPSIjMUFBNzlCIi8+CiAgICAgIDxzdG9wIG9mZnNldD0iMC41MiIgc3RvcC1jb2xvcj0iIzBCN0M3NiIvPgogICAgICA8c3RvcCBvZmZzZXQ9IjEiIHN0b3AtY29sb3I9IiMwNzUxNUMiLz4KICAgIDwvbGluZWFyR3JhZGllbnQ+CiAgPC9kZWZzPgogIDxyZWN0IHg9IjQiIHk9IjQiIHdpZHRoPSIyNDgiIGhlaWdodD0iMjQ4IiByeD0iNjIiIGZpbGw9InVybCgjYnJhbmRHcmFkaWVudCkiLz4KICA8cGF0aCBkPSJNODQgNzZIMTQyYTMyIDMyIDAgMCAxIDMyIDMydjMyIiBmaWxsPSJub25lIiBzdHJva2U9IiNGRkZGRkYiIHN0cm9rZS13aWR0aD0iMjciIHN0cm9rZS1saW5lY2FwPSJyb3VuZCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPgogIDxwYXRoIGQ9Ik0xNzIgMTgwSDExNGEzMiAzMiAwIDAgMS0zMi0zMlYxMTYiIGZpbGw9Im5vbmUiIHN0cm9rZT0iI0ZGRkZGRiIgc3Ryb2tlLXdpZHRoPSIyNyIgc3Ryb2tlLWxpbmVjYXA9InJvdW5kIiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8+Cjwvc3ZnPgo=" />
  <script>
    (function () {
      var root = document.documentElement;
      var t = "auto";
      try { var s = localStorage.getItem("sg_theme"); if (s === "light" || s === "dark") t = s; } catch (e) {}
      root.setAttribute("data-theme", t);
    })();
  </script>
  <style>
    *, *::before, *::after { box-sizing: border-box; }
    :root {
      color-scheme: light;
      --bg: #f1f3f8;
      --card: #ffffff;
      --field: #ffffff;
      --ink: #0b1220;
      --ink-2: #445166;
      --muted: #7b899d;
      --accent: #2563eb;
      --accent-ink: #ffffff;
      --line: #dfe5ef;
      --line-strong: #c6d0de;
      --shadow: 0 1px 2px rgba(15, 23, 42, .05), 0 12px 32px -20px rgba(15, 23, 42, .24);
      --card-shadow: 0 1px 2px rgba(15, 23, 42, .04);
      --teal: #0e9384;
      --teal-soft: rgba(14, 147, 132, .10);
      --accent-soft: rgba(37, 99, 235, .08);
      --cta-from: #0b7c76;
      --cta-to: #1d4ed8;
      --hero-from: #0e9384;
      --hero-via: #2563eb;
      --hero-to: #6366f1;
      --hero-ring: rgba(14, 147, 132, .28);
      --grid-dot: rgba(15, 23, 42, .12);
      --glow-teal: rgba(14, 147, 132, .18);
      --glow-blue: rgba(37, 99, 235, .14);
      --scroll-thumb: rgba(95, 110, 130, .36);
      --scroll-thumb-hover: rgba(95, 110, 130, .62);
    }
    @media (prefers-color-scheme: dark) {
      :root:not([data-theme="light"]) {
        color-scheme: dark;
        --bg: #0a0a0a;
        --card: #121212;
        --field: #121212;
        --ink: #f2f2f2;
        --ink-2: #b0b0b0;
        --muted: #808080;
        --accent: #3f70ca;
        --accent-ink: #ffffff;
        --line: #272727;
        --line-strong: #3b3b3b;
        --shadow: 0 2px 8px rgba(0, 0, 0, .5), 0 20px 48px -28px rgba(0, 0, 0, .95);
        --card-shadow: 0 1px 2px rgba(0, 0, 0, .4);
        --teal: #4fb3a6;
        --teal-soft: rgba(79, 179, 166, .12);
        --accent-soft: rgba(74, 112, 192, .18);
        --hero-from: #5eead4;
        --hero-via: #60a5fa;
        --hero-to: #a5b4fc;
        --hero-ring: rgba(94, 234, 212, .22);
        --grid-dot: rgba(255, 255, 255, .10);
        --glow-teal: rgba(45, 212, 191, .16);
        --glow-blue: rgba(96, 165, 250, .14);
        --scroll-thumb: rgba(139, 139, 139, .40);
        --scroll-thumb-hover: rgba(139, 139, 139, .70);
      }
    }
    :root[data-theme="dark"] {
      color-scheme: dark;
      --bg: #0a0a0a;
      --card: #121212;
      --field: #121212;
      --ink: #f2f2f2;
      --ink-2: #b0b0b0;
      --muted: #808080;
      --accent: #3f70ca;
      --accent-ink: #ffffff;
      --line: #272727;
      --line-strong: #3b3b3b;
      --shadow: 0 2px 8px rgba(0, 0, 0, .5), 0 20px 48px -28px rgba(0, 0, 0, .95);
      --card-shadow: 0 1px 2px rgba(0, 0, 0, .4);
      --teal: #4fb3a6;
      --teal-soft: rgba(79, 179, 166, .12);
      --accent-soft: rgba(74, 112, 192, .18);
      --hero-from: #5eead4;
      --hero-via: #60a5fa;
      --hero-to: #a5b4fc;
      --hero-ring: rgba(94, 234, 212, .22);
      --grid-dot: rgba(255, 255, 255, .10);
      --glow-teal: rgba(45, 212, 191, .16);
      --glow-blue: rgba(96, 165, 250, .14);
      --scroll-thumb: rgba(139, 139, 139, .40);
      --scroll-thumb-hover: rgba(139, 139, 139, .70);
    }
    :root[data-theme="light"] { color-scheme: light; }
    html {
      -webkit-text-size-adjust: 100%;
      text-size-adjust: 100%;
      background: var(--bg);
    }
    ::-webkit-scrollbar { width: 8px; height: 8px; }
    ::-webkit-scrollbar-track { background: transparent; }
    ::-webkit-scrollbar-thumb { border: 2px solid transparent; border-radius: 999px; background: var(--scroll-thumb); background-clip: padding-box; }
    @media (hover: hover) and (pointer: fine) {
      ::-webkit-scrollbar-thumb:hover { background-color: var(--scroll-thumb-hover); }
    }
    ::-webkit-scrollbar-corner { background: transparent; }
    body {
      margin: 0;
      min-height: 100svh;
      background: var(--bg);
      color: var(--ink);
      font: 400 14px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Noto Sans SC", sans-serif;
      -webkit-font-smoothing: antialiased;
      text-rendering: optimizeLegibility;
    }
    .shell {
      position: relative;
      z-index: 1;
      display: flex;
      flex-direction: column;
      min-height: 100svh;
      max-width: 940px;
      margin: 0 auto;
      padding: 0 clamp(16px, 4vw, 40px) 32px;
    }
    .top { position: relative; z-index: 3; display: flex; align-items: center; gap: 10px; height: 56px; flex: 0 0 auto; }
    .home { display: inline-flex; align-items: center; gap: 8px; color: inherit; text-decoration: none; padding: 2px 4px; margin: -2px -4px; }
    .home:hover .brand { color: var(--accent); }
    .mark { width: 30px; height: 30px; flex: 0 0 auto; border-radius: 9px; overflow: hidden; background: transparent; display: block; }
    .mark img { width: 100%; height: 100%; display: block; object-fit: cover; }
    .brand { font-size: 14px; font-weight: 650; letter-spacing: -.02em; color: var(--ink); transition: color .15s ease; white-space: nowrap; }
    .top-sp { flex: 1 1 auto; }
    #theme {
      display: inline-flex; align-items: center; justify-content: center; gap: 5px;
      height: 30px; padding: 0 9px; border: 1px solid var(--line); border-radius: 6px;
      background: var(--card); color: var(--ink-2); font: inherit; font-size: 12px; cursor: pointer;
      transition: background-color .15s ease, color .15s ease, border-color .15s ease;
    }
    #theme:hover { background: var(--bg); color: var(--ink); border-color: var(--line-strong); }
    .ti { display: none; line-height: 0; }
    .tl { display: none; }
    :root[data-theme="auto"] .ti-auto, :root[data-theme="auto"] .tl-auto { display: inline-flex; }
    :root[data-theme="light"] .ti-light, :root[data-theme="light"] .tl-light { display: inline-flex; }
    :root[data-theme="dark"] .ti-dark, :root[data-theme="dark"] .tl-dark { display: inline-flex; }
    .stage { flex: 1 1 auto; display: flex; align-items: center; justify-content: center; padding: 24px 0 48px; }
    .stage.home { align-items: flex-start; padding: clamp(24px, 6vh, 56px) 0 48px; }
    .content { display: flex; flex-direction: column; gap: 12px; width: min(860px, 100%); }
    .entry-panel {
      width: 100%;
      padding: 14px;
      border: 1px solid var(--line);
      border-top: 2px solid var(--teal);
      border-radius: 12px;
      background: var(--card);
      box-shadow: var(--shadow);
    }
    .entry-intro { display: flex; flex-direction: column; gap: 3px; margin-bottom: 10px; }
    .entry-title { margin: 0; color: var(--ink); font-size: 15px; font-weight: 650; letter-spacing: -.01em; }
    .entry-desc { margin: 0; color: var(--ink-2); font-size: 12px; line-height: 1.5; }
    .endpoint-row { display: flex; align-items: center; gap: 8px; }
    .endpoint {
      display: flex; align-items: center; flex: 1 1 auto; min-width: 0; height: 40px; padding: 0 12px;
      border: 1px solid var(--line); border-radius: 6px; background: var(--field); color: var(--ink);
      font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace; font-size: 12.5px;
      white-space: nowrap; overflow: hidden; text-overflow: ellipsis; user-select: all;
    }
    #copy {
      display: inline-flex; align-items: center; justify-content: center; gap: 6px;
      height: 40px; padding: 0 15px; border: 0; border-radius: 6px;
      background: var(--accent); color: var(--accent-ink); font: inherit; font-size: 12.5px; font-weight: 600;
      white-space: nowrap; cursor: pointer; transition: filter .15s ease;
    }
    #copy:hover { filter: brightness(1.06); }
    #copy:active { transform: translateY(1px); }
    #copy.done { filter: saturate(.85); }
    .guide-grid { display: grid; grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr); gap: 12px; }
    .guide-card {
      min-width: 0; padding: 16px; border: 1px solid var(--line); border-radius: 12px;
      background: var(--card); box-shadow: var(--card-shadow);
    }
    .guide-head { display: flex; align-items: center; gap: 8px; margin-bottom: 12px; }
    .guide-head h2 { margin: 0; color: var(--ink); font-size: 13.5px; font-weight: 650; }
    .step-badge {
      display: inline-grid; flex: none; place-items: center; width: 24px; height: 24px;
      border-radius: 7px; background: var(--teal-soft); color: var(--teal);
      font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace; font-size: 11px; font-weight: 700;
    }
    .steps { display: flex; flex-direction: column; gap: 8px; margin: 0; padding: 0; list-style: none; counter-reset: step; }
    .steps li { position: relative; padding-left: 24px; color: var(--ink-2); font-size: 12px; line-height: 1.65; }
    .steps li::before {
      counter-increment: step; content: counter(step); position: absolute; top: 2px; left: 0;
      display: grid; place-items: center; width: 17px; height: 17px; border-radius: 999px;
      background: var(--teal-soft); color: var(--teal); font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
      font-size: 10px; font-weight: 700; line-height: 1;
    }
    .k {
      padding: 1px 4px; border: 1px solid var(--line); border-radius: 4px; background: var(--bg);
      color: var(--ink); font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
      font-size: 11px; line-height: 1.45; white-space: nowrap;
    }
    .example { margin-top: 12px; border: 1px solid var(--line); border-radius: 9px; background: var(--bg); overflow: hidden; }
    .example-head {
      display: flex; align-items: center; justify-content: space-between; gap: 8px;
      padding: 6px 8px 6px 10px; border-bottom: 1px solid var(--line); color: var(--muted); font-size: 11px;
    }
    .copy-mini {
      padding: 3px 6px; border: 0; border-radius: 5px; background: transparent; color: var(--accent);
      font: inherit; font-size: 11.5px; font-weight: 600; cursor: pointer;
      transition: background-color .15s ease, color .15s ease;
    }
    .copy-mini:hover { background: var(--accent-soft); }
    .copy-mini.done { color: var(--teal); }
    #example-url {
      display: block; padding: 10px 11px; color: var(--ink);
      font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace; font-size: 11.5px;
      line-height: 1.65; word-break: break-all; user-select: all;
    }
    .params { display: flex; flex-direction: column; margin: 0; }
    .param {
      display: grid; grid-template-columns: 68px minmax(0, 1fr); gap: 10px;
      padding: 9px 0; border-top: 1px solid var(--line); font-size: 12px; line-height: 1.55;
    }
    .param:first-child { padding-top: 0; border-top: 0; }
    .param:last-child { padding-bottom: 0; }
    .param dt, .param dd { margin: 0; }
    .param dt { padding-top: 1px; }
    .param dd { color: var(--ink-2); }
    .req { color: var(--ink); font-weight: 600; }
    .opt { color: var(--muted); font-weight: 500; }
    .tip {
      margin: 12px 0 0; padding: 8px 10px; border-radius: 8px;
      background: var(--teal-soft); color: var(--ink-2); font-size: 11.5px; line-height: 1.6;
    }
    /* ---- Public error page (404 / 403 / 405) ---- */
    .error-stage {
      position: relative;
      padding: clamp(20px, 5vh, 56px) 0 clamp(36px, 7vh, 72px);
    }
    .error-bg {
      position: fixed;
      inset: 0;
      z-index: 0;
      overflow: hidden;
      pointer-events: none;
    }
    .error-bg::before {
      content: "";
      position: absolute;
      inset: 0;
      background-image: radial-gradient(circle, var(--grid-dot) 1px, transparent 1.3px);
      background-size: 26px 26px;
      -webkit-mask-image: radial-gradient(ellipse 68% 62% at 50% 42%, #000 8%, transparent 74%);
      mask-image: radial-gradient(ellipse 68% 62% at 50% 42%, #000 8%, transparent 74%);
    }
    .error-glow {
      position: absolute;
      border-radius: 999px;
      filter: blur(80px);
    }
    .error-glow-a {
      top: -10%;
      left: 0;
      width: min(480px, 66vw);
      height: min(480px, 66vw);
      background: var(--glow-teal);
      animation: errDrift 16s ease-in-out infinite alternate;
    }
    .error-glow-b {
      right: 0;
      bottom: -20%;
      width: min(520px, 70vw);
      height: min(520px, 70vw);
      background: var(--glow-blue);
      animation: errDrift 20s ease-in-out infinite alternate-reverse;
    }
    @keyframes errDrift {
      from { transform: translate3d(-14px, -10px, 0) scale(.94); }
      to { transform: translate3d(16px, 14px, 0) scale(1.08); }
    }
    .error-hero {
      position: relative;
      z-index: 1;
      display: flex;
      flex-direction: column;
      align-items: center;
      width: min(720px, 100%);
      text-align: center;
    }
    .error-pill {
      display: inline-flex;
      align-items: center;
      gap: 8px;
      margin: 0 0 clamp(16px, 4vh, 28px);
      padding: 6px 13px 6px 11px;
      border: 1px solid var(--line);
      border-radius: 999px;
      background: var(--card);
      background: color-mix(in srgb, var(--card) 84%, transparent);
      box-shadow: var(--card-shadow);
      color: var(--ink-2);
      font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
      font-size: 11px;
      font-weight: 600;
      letter-spacing: .09em;
      line-height: 1.4;
      text-transform: uppercase;
      -webkit-backdrop-filter: blur(10px);
      backdrop-filter: blur(10px);
      animation: errRise .6s cubic-bezier(.22, 1, .36, 1) both;
    }
    .error-pulse {
      position: relative;
      flex: none;
      width: 7px;
      height: 7px;
      border-radius: 999px;
      background: var(--teal);
    }
    .error-pulse::after {
      content: "";
      position: absolute;
      inset: -4px;
      border: 1px solid var(--teal);
      border-radius: inherit;
      animation: errPulse 2.4s ease-out infinite;
    }
    @keyframes errPulse {
      0% { opacity: .7; transform: scale(.45); }
      70%, 100% { opacity: 0; transform: scale(1.5); }
    }
    .error-visual {
      position: relative;
      display: grid;
      place-items: center;
      width: 100%;
      padding: 4px 0 clamp(24px, 4vh, 38px);
      animation: errRise .68s cubic-bezier(.22, 1, .36, 1) .06s both;
    }
    .error-orbit {
      position: absolute;
      top: 50%;
      left: 50%;
      width: min(112%, 720px);
      height: auto;
      aspect-ratio: 640 / 300;
      transform: translate(-50%, -50%);
      overflow: visible;
      pointer-events: none;
    }
    .orbit-base {
      fill: none;
      stroke: var(--line);
      stroke-width: 1.4;
    }
    .orbit-trail {
      fill: none;
      stroke-width: 2.4;
      stroke-linecap: round;
      stroke-dasharray: 14 86;
      animation: errOrbit 13s linear infinite;
    }
    .error-orbit .stop-a { stop-color: var(--hero-from); }
    .error-orbit .stop-b { stop-color: var(--hero-via); }
    .error-orbit .stop-c { stop-color: var(--hero-to); }
    @keyframes errOrbit {
      from { stroke-dashoffset: 0; }
      to { stroke-dashoffset: -100; }
    }
    .error-code {
      position: relative;
      z-index: 1;
      padding: 0 .05em 0 .07em;
      font-family: "Segoe UI", -apple-system, BlinkMacSystemFont, "Helvetica Neue", Arial, "PingFang SC", sans-serif;
      font-size: clamp(112px, 23vw, 228px);
      font-weight: 800;
      font-variant-numeric: tabular-nums;
      letter-spacing: -.065em;
      line-height: .88;
      background: linear-gradient(118deg, var(--hero-from) 2%, var(--hero-via) 54%, var(--hero-to) 98%);
      -webkit-background-clip: text;
      background-clip: text;
      color: transparent;
      -webkit-text-fill-color: transparent;
      filter: drop-shadow(0 16px 36px var(--hero-ring));
      user-select: none;
      -webkit-user-select: none;
    }
    .error-hero h1 {
      margin: 6px 0 10px;
      color: var(--ink);
      font-size: clamp(22px, 3vw, 30px);
      font-weight: 700;
      letter-spacing: -.02em;
      line-height: 1.25;
      text-wrap: balance;
      animation: errRise .62s cubic-bezier(.22, 1, .36, 1) .14s both;
    }
    .error-desc {
      max-width: 34em;
      margin: 0;
      color: var(--ink-2);
      font-size: clamp(13px, 1.4vw, 14.5px);
      line-height: 1.72;
      text-wrap: balance;
      animation: errRise .62s cubic-bezier(.22, 1, .36, 1) .2s both;
    }
    .error-actions {
      display: flex;
      flex-wrap: wrap;
      justify-content: center;
      gap: 10px;
      margin-top: clamp(20px, 4vh, 30px);
      animation: errRise .62s cubic-bezier(.22, 1, .36, 1) .26s both;
    }
    .err-btn {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 8px;
      height: 44px;
      padding: 0 20px;
      border-radius: 10px;
      font: inherit;
      font-size: 13.5px;
      font-weight: 600;
      letter-spacing: .01em;
      white-space: nowrap;
      text-decoration: none;
      cursor: pointer;
      transition: transform .18s ease, box-shadow .18s ease, background-color .18s ease, border-color .18s ease, color .18s ease, filter .18s ease;
    }
    .err-btn svg { flex: none; width: 16px; height: 16px; }
    .err-btn:hover { text-decoration: none; }
    .err-btn-primary {
      border: 1px solid transparent;
      background: linear-gradient(135deg, var(--cta-from), var(--cta-to));
      color: #fff;
      box-shadow: 0 12px 26px -14px var(--cta-to), 0 2px 4px rgba(15, 23, 42, .12);
    }
    .err-btn-primary:hover {
      transform: translateY(-1px);
      filter: brightness(1.07);
      box-shadow: 0 16px 30px -14px var(--cta-to), 0 3px 6px rgba(15, 23, 42, .14);
    }
    .err-btn-primary:active { transform: translateY(0); filter: brightness(.98); }
    .err-btn-ghost {
      border: 1px solid var(--line-strong);
      background: var(--card);
      color: var(--ink);
      box-shadow: var(--card-shadow);
    }
    .err-btn-ghost:hover {
      transform: translateY(-1px);
      border-color: var(--teal);
      background: var(--bg);
      color: var(--teal);
    }
    .err-btn-ghost:active { transform: translateY(0); }
    @keyframes errRise {
      from { opacity: 0; transform: translateY(14px); }
      to { opacity: 1; transform: translateY(0); }
    }
    a:focus-visible, button:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
    ::selection { background: var(--accent); color: var(--accent-ink); }
    @media (prefers-reduced-motion: reduce) {
      * { animation: none !important; transition: none !important; }
    }
    @media (max-width: 760px) {
      .guide-grid { grid-template-columns: minmax(0, 1fr); }
    }
    @media (max-width: 620px) {
      .stage.home { padding-top: 16px; }
      .endpoint-row { flex-direction: column; align-items: stretch; }
      .endpoint { height: 40px; font-size: 12px; }
      #copy { width: 100%; height: 40px; }
      .entry-panel { padding: 12px; }
      .guide-card { padding: 14px; }
      .param { grid-template-columns: 60px minmax(0, 1fr); gap: 8px; }
      .error-stage { padding: 12px 0 36px; }
      .error-pill { margin-bottom: 14px; font-size: 10.5px; letter-spacing: .07em; }
      .error-orbit { width: 108%; }
      .error-hero h1 { font-size: 22px; }
      .error-actions { width: 100%; max-width: 300px; flex-direction: column; gap: 8px; }
      .err-btn { width: 100%; height: 44px; }
    }
    @media (max-width: 420px) {
      .shell { padding-left: 16px; padding-right: 16px; }
      .brand { font-size: 13.5px; }
      .top { gap: 8px; }
      #theme { width: 30px; padding: 0; }
      #theme .tl { display: none !important; }
    }
  </style>
</head>
<body
  data-app="subgate"
  data-source="https://github.com/geekMus/subgate"
  data-copyright="__COPYRIGHT__"
  data-author="geekMus"
  data-license="MIT"
  data-description="__PROJECT_DESCRIPTION__"
  data-version="__VERSION__"
>
<div class="shell">
  <header class="top">
    <a class="home" href="/" title="__HOME_TITLE__" aria-label="__HOME_ARIA_LABEL__">
      <span class="mark" aria-hidden="true"><img src="data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNTYgMjU2Ij4KICA8ZGVmcz4KICAgIDxsaW5lYXJHcmFkaWVudCBpZD0iYnJhbmRHcmFkaWVudCIgeDE9IjI4IiB5MT0iMTQiIHgyPSIyMjgiIHkyPSIyNDIiIGdyYWRpZW50VW5pdHM9InVzZXJTcGFjZU9uVXNlIj4KICAgICAgPHN0b3Agb2Zmc2V0PSIwIiBzdG9wLWNvbG9yPSIjMUFBNzlCIi8+CiAgICAgIDxzdG9wIG9mZnNldD0iMC41MiIgc3RvcC1jb2xvcj0iIzBCN0M3NiIvPgogICAgICA8c3RvcCBvZmZzZXQ9IjEiIHN0b3AtY29sb3I9IiMwNzUxNUMiLz4KICAgIDwvbGluZWFyR3JhZGllbnQ+CiAgPC9kZWZzPgogIDxyZWN0IHg9IjQiIHk9IjQiIHdpZHRoPSIyNDgiIGhlaWdodD0iMjQ4IiByeD0iNjIiIGZpbGw9InVybCgjYnJhbmRHcmFkaWVudCkiLz4KICA8cGF0aCBkPSJNODQgNzZIMTQyYTMyIDMyIDAgMCAxIDMyIDMydjMyIiBmaWxsPSJub25lIiBzdHJva2U9IiNGRkZGRkYiIHN0cm9rZS13aWR0aD0iMjciIHN0cm9rZS1saW5lY2FwPSJyb3VuZCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPgogIDxwYXRoIGQ9Ik0xNzIgMTgwSDExNGEzMiAzMiAwIDAgMS0zMi0zMlYxMTYiIGZpbGw9Im5vbmUiIHN0cm9rZT0iI0ZGRkZGRiIgc3Ryb2tlLXdpZHRoPSIyNyIgc3Ryb2tlLWxpbmVjYXA9InJvdW5kIiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8+Cjwvc3ZnPgo=" alt="" width="30" height="30" draggable="false" /></span>
      <span class="brand">Subgate</span>
    </a>
    <span class="top-sp"></span>
    <button id="theme" type="button" aria-label="__THEME_ARIA_LABEL__" title="__THEME_TITLE__">
      <span class="ti ti-auto" aria-hidden="true"><svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.4"><rect x="1.5" y="2.5" width="13" height="9" rx="1"/><path d="M5.5 13.5h5M8 11.5v2" stroke-linecap="round"/></svg></span>
      <span class="ti ti-light" aria-hidden="true"><svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.4"><circle cx="8" cy="8" r="3"/><path d="M8 1v1.5M8 13.5V15M1 8h1.5M13.5 8H15M2.9 2.9l1.1 1.1M12 12l1.1 1.1M13.1 2.9L12 4M4 12l-1.1 1.1" stroke-linecap="round"/></svg></span>
      <span class="ti ti-dark" aria-hidden="true"><svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.4"><path d="M13 9.8A5.6 5.6 0 0 1 6.2 3a5.6 5.6 0 1 0 6.8 6.8Z" stroke-linejoin="round"/></svg></span>
      <span class="tl tl-auto">__THEME_AUTO__</span><span class="tl tl-light">__THEME_LIGHT__</span><span class="tl tl-dark">__THEME_DARK__</span>
    </button>
  </header>
  __PAGE_BODY__
</div>
<script>
  (function () {
    var root = document.documentElement;
    var btn = document.getElementById("theme");
    if (btn) {
      var K = "sg_theme";
      function cur() {
        var t = root.getAttribute("data-theme");
        return (t === "light" || t === "dark") ? t : "auto";
      }
      btn.addEventListener("click", function () {
        var next = { auto: "light", light: "dark", dark: "system" }[cur()];
        root.setAttribute("data-theme", next === "system" ? "auto" : next);
        try { localStorage.setItem(K, next); } catch (e) {}
      });
    }
    var back = document.getElementById("error-back");
    if (back) {
      back.addEventListener("click", function () {
        if (window.history.length > 1) window.history.back();
        else window.location.href = "/";
      });
    }
  })();
</script>
<script>
  (function () {
    var info = null;
    try {
      var el = document.getElementById("app-version-info");
      info = el ? JSON.parse(el.textContent || "{}") : null;
    } catch (e) {}
    if (!info) return;
    try { Object.freeze(info); } catch (e) {}
    ["__SUBGATE_ATTRIBUTION__", "__SUBCONVERTER_GUARD_ATTRIBUTION__"].forEach(function (key) {
      try {
        Object.defineProperty(window, key, {
          value: info,
          writable: false,
          configurable: false,
          enumerable: false
        });
      } catch (e) {}
    });
    if (window.console && console.log) {
      var badge = "background:#0961e8;color:#fff;font-weight:600;padding:2px 6px;border-radius:4px";
      var plain = "color:#6b7280";
      var label = "color:#9ca3af";
      var value = "color:#0961e8;text-decoration:underline";
      var versionLabel = /^\d/.test(info.version) ? "v" + info.version : info.version;
      console.log("%c" + info.title + "%c " + versionLabel + " · " + info.copyright + " · " + info.description, badge, plain);
      console.log("%c__ATTR_REPO__%c " + info.repository + " · __ATTR_DOCS__ " + info.docs, label, value);
      console.log("%c__ATTR_ISSUES__%c " + info.issues + " · __ATTR_HINT__", label, value);
    }
  })();
</script>
</body>
</html>"##;

fn body_response(
    status: StatusCode,
    content_type: &'static str,
    body: String,
    head_only: bool,
    cache_control: &'static str,
) -> Response {
    let len = body.len();
    let payload = if head_only { String::new() } else { body };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, len)
        .header(header::CACHE_CONTROL, cache_control)
        .body(Body::from(payload))
        .unwrap()
}

fn escape_html_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn replace_html_attr(html: &str, marker: &str, value: &str) -> String {
    let Some(start) = html.find(marker) else {
        return html.to_string();
    };
    let value_start = start + marker.len();
    let Some(rel_end) = html[value_start..].find('"') else {
        return html.to_string();
    };
    let end = value_start + rel_end;
    format!("{}{}{}", &html[..value_start], value, &html[end..])
}

fn apply_public_brand(html: &str, brand_name: &str, brand_icon: &str, locale: crate::i18n::Locale) -> String {
    let name = brand_name.trim();
    let name = if name.is_empty() { "Subgate" } else { name };
    let escaped = escape_html_text(name);
    let home_word = crate::i18n::localize_en("Home", locale);
    let mut out = html
        .replace("__HOME_ARIA_LABEL__", &format!("{escaped} {home_word}"))
        .replace(
            "<span class=\"brand\">Subgate</span>",
            &format!("<span class=\"brand\">{}</span>", escaped),
        );
    let icon = brand_icon.trim();
    if !icon.is_empty() {
        out = replace_html_attr(&out, "<link rel=\"icon\" href=\"", icon);
        out = replace_html_attr(
            &out,
            "<span class=\"mark\" aria-hidden=\"true\"><img src=\"",
            icon,
        );
    }
    out
}

const PROJECT_SOURCE: &str = "https://github.com/geekMus/subgate";
const PROJECT_DOCS: &str = "https://github.com/geekMus/subgate/blob/main/docs/GUIDE.md";
const PROJECT_RELEASES: &str = "https://github.com/geekMus/subgate/releases";
const PROJECT_ISSUES: &str = "https://github.com/geekMus/subgate/issues";
const PROJECT_DESCRIPTION: &str = "Subgate is an independently designed subscription conversion protection gateway and operations console.";

fn project_copyright_text() -> String {
    format!("Copyright (c) {} geekMus", chrono::Local::now().format("%Y"))
}

fn project_jsonld(version: &str, description: &str) -> serde_json::Value {
    serde_json::json!({
        "@context": "https://schema.org",
        "@type": "SoftwareApplication",
        "name": "subgate",
        "description": description,
        "applicationCategory": "WebApplication",
        "codeRepository": PROJECT_SOURCE,
        "softwareVersion": version,
        "license": "https://opensource.org/licenses/MIT",
        "copyrightHolder": { "@type": "Person", "name": "geekMus" },
        "author": { "@type": "Person", "name": "geekMus" },
        "sameAs": [PROJECT_DOCS, PROJECT_RELEASES, PROJECT_ISSUES],
    })
}

fn project_attribution_info(copyright: &str, version: &str, description: &str) -> serde_json::Value {
    serde_json::json!({
        "name": "subgate",
        "title": "Subgate",
        "description": description,
        "author": "geekMus",
        "license": "MIT",
        "copyright": copyright,
        "version": version,
        "versionScheme": "date",
        "release": !version.ends_with("+dev"),
        "repository": PROJECT_SOURCE,
        "docs": PROJECT_DOCS,
        "releases": PROJECT_RELEASES,
        "issues": PROJECT_ISSUES,
    })
}

fn render_public_page(
    robots: &str,
    title: &str,
    body: &str,
    brand_name: &str,
    brand_icon: &str,
    locale: crate::i18n::Locale,
) -> String {
    let version = env!("SUBGATE_VERSION");
    let copyright = project_copyright_text();
    let description = crate::i18n::localize_en(PROJECT_DESCRIPTION, locale);
    let escaped_description = escape_html_text(&description);
    let jsonld = serde_json::to_string_pretty(&project_jsonld(version, &description))
        .unwrap_or_else(|_| "{}".to_string());
    let version_info =
        serde_json::to_string(&project_attribution_info(&copyright, version, &description))
            .unwrap_or_else(|_| "{}".to_string());
    let html_lang = if locale == crate::i18n::Locale::Zh {
        "zh-CN"
    } else {
        "en"
    };
    let html = PUBLIC_PAGE_TEMPLATE
        .replace("__HTML_LANG__", html_lang)
        .replace("__ROBOTS__", robots)
        .replace("__PAGE_TITLE__", title)
        .replace("__COPYRIGHT__", &copyright)
        .replace("__PROJECT_DESCRIPTION__", &escaped_description)
        .replace("__VERSION__", version)
        .replace("__PROJECT_JSONLD__", &jsonld)
        .replace("__VERSION_INFO__", &version_info)
        .replace("__HOME_TITLE__", &crate::i18n::localize_en("Home", locale))
        .replace(
            "__THEME_ARIA_LABEL__",
            &crate::i18n::localize_en("Switch theme (System / Light / Dark)", locale),
        )
        .replace("__THEME_TITLE__", &crate::i18n::localize_en("Switch theme", locale))
        .replace("__THEME_AUTO__", &crate::i18n::localize_en("System", locale))
        .replace("__THEME_LIGHT__", &crate::i18n::localize_en("Light", locale))
        .replace("__THEME_DARK__", &crate::i18n::localize_en("Dark", locale))
        .replace("__ATTR_REPO__", &crate::i18n::localize_en("Repository", locale))
        .replace("__ATTR_DOCS__", &crate::i18n::localize_en("Docs", locale))
        .replace("__ATTR_ISSUES__", &crate::i18n::localize_en("Issues", locale))
        .replace(
            "__ATTR_HINT__",
            &crate::i18n::localize_en(
                "Run __SUBGATE_ATTRIBUTION__ in the console for structured project metadata.",
                locale,
            ),
        )
        .replace("__PAGE_BODY__", body);
    apply_public_brand(&html, brand_name, brand_icon, locale)
}

fn render_public_error_page_with_brand(
    status: StatusCode,
    brand_name: &str,
    brand_icon: &str,
    locale: crate::i18n::Locale,
) -> String {
    let (heading, label, description) = match status {
        StatusCode::FORBIDDEN => (
            "Forbidden",
            "Forbidden",
            "You don't have permission to view this page. Contact the site administrator if you need access.",
        ),
        StatusCode::NOT_FOUND => (
            "Page Not Found",
            "Not Found",
            "The page you're looking for doesn't exist. It may have been moved, removed, or the link is incorrect.",
        ),
        StatusCode::GONE => (
            "Link access limit reached",
            "Gone",
            "This link has reached its maximum access count and is no longer available.",
        ),
        StatusCode::METHOD_NOT_ALLOWED => (
            "Unsupported Request",
            "Method Not Allowed",
            "This request method isn't supported. Please use the page entry directly.",
        ),
        _ => (
            "Request Failed",
            "Request Failed",
            "The server couldn't complete this request. Please try again later.",
        ),
    };
    let code = status.as_u16();
    let heading = crate::i18n::localize_en(heading, locale);
    let label = label.to_ascii_uppercase();
    let description = crate::i18n::localize_en(description, locale);
    let home_label = crate::i18n::localize_en("Back to Home", locale);
    let back_label = crate::i18n::localize_en("Go Back", locale);
    let body = format!(
        r##"<main class="stage error-stage">
  <div class="error-bg" aria-hidden="true">
    <span class="error-glow error-glow-a"></span>
    <span class="error-glow error-glow-b"></span>
  </div>
  <section class="error-hero">
    <p class="error-pill"><span class="error-pulse" aria-hidden="true"></span>HTTP {code} · {label}</p>
    <div class="error-visual">
      <svg class="error-orbit" viewBox="0 0 640 300" fill="none" aria-hidden="true">
        <defs>
          <linearGradient id="errorOrbitGrad" x1="40" y1="40" x2="600" y2="260" gradientUnits="userSpaceOnUse">
            <stop class="stop-a" offset="0"/>
            <stop class="stop-b" offset=".55"/>
            <stop class="stop-c" offset="1"/>
          </linearGradient>
        </defs>
        <ellipse class="orbit-base" cx="320" cy="150" rx="292" ry="92"/>
        <ellipse class="orbit-trail" cx="320" cy="150" rx="292" ry="92" pathLength="100" stroke="url(#errorOrbitGrad)"/>
      </svg>
      <div class="error-code" role="img" aria-label="{code}">{code}</div>
    </div>
    <h1>{heading}</h1>
    <p class="error-desc">{description}</p>
    <div class="error-actions">
      <a class="err-btn err-btn-primary" href="/">
        <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 9.7 10 3.5l6.5 6.2"/><path d="M5.4 8.5v7.6c0 .5.4.9.9.9h7.4c.5 0 .9-.4.9-.9V8.5"/></svg>
        <span>{home_label}</span>
      </a>
      <button class="err-btn err-btn-ghost" id="error-back" type="button">
        <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15.8 10H4.4"/><path d="m9.4 4.8-5 5.2 5 5.2"/></svg>
        <span>{back_label}</span>
      </button>
    </div>
  </section>
</main>"##
    );
    let name = brand_name.trim();
    let name = if name.is_empty() { "Subgate" } else { name };
    let title = format!("{code} · {}", escape_html_text(name));
    render_public_page("noindex,nofollow", &title, &body, brand_name, brand_icon, locale)
}

#[cfg(test)]
fn render_public_error_page(status: StatusCode) -> String {
    render_public_error_page_with_brand(status, "Subgate", "", crate::i18n::Locale::En)
}

fn wants_html(method: &Method, headers: &HeaderMap) -> bool {
    if *method != Method::GET && *method != Method::HEAD {
        return false;
    }
    headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value.split(',').any(|part| {
                part.trim()
                    .as_bytes()
                    .get(..9)
                    .is_some_and(|head| head.eq_ignore_ascii_case(b"text/html"))
            })
        })
        .unwrap_or(false)
}

fn public_error_response(
    method: &Method,
    headers: &HeaderMap,
    status: StatusCode,
    state: &AppState,
) -> Response {
    let head_only = *method == Method::HEAD;
    if wants_html(method, headers) {
        let settings = state.get_settings();
        let locale = crate::i18n::public_locale_from_headers(headers);
        let body = render_public_error_page_with_brand(
            status,
            &settings.brand_name,
            &settings.brand_icon,
            locale,
        );
        return body_response(
            status,
            "text/html; charset=utf-8",
            body,
            head_only,
            "no-store",
        );
    }
    crate::public_error::public_json_error_with_head(
        status,
        crate::public_error::code_for_status(status),
        None,
        head_only,
    )
}

/// Methods exposed on the public listener, mirroring vanilla subconverter routes.
fn public_allowed_methods(path: &str) -> Option<&'static str> {
    match path {
        "/sub" => Some("GET,HEAD"),
        "/sub2clashr" | "/surge2clash" | "/getruleset" | "/getprofile" | "/render" | "/convert"
        | "/qx-rewrite" | "/qx-script" | "/version" | "/healthz" => Some("GET"),
        _ if path.starts_with("/d/") => Some("GET,HEAD"),
        _ if path.starts_with("/agg/") => Some("GET,HEAD"),
        _ if path.starts_with(crate::builtin_rules::BUILTIN_RULE_ROUTE_PREFIX) => Some("GET,HEAD"),
        _ => None,
    }
}

const CSP_PUBLIC: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";
/// Dev-only CSP for the Vite-proxied public page: allows the HMR WebSocket
/// (direct connection to the Vite port) while keeping everything else strict.
const CSP_PUBLIC_DEV: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self' ws:; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";
const CSP_ADMIN: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; frame-src 'none'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

fn apply_security_headers(headers: &mut HeaderMap, admin: bool) {
    headers
        .entry(HeaderName::from_static("x-content-type-options"))
        .or_insert(HeaderValue::from_static("nosniff"));
    headers
        .entry(HeaderName::from_static("x-frame-options"))
        .or_insert(HeaderValue::from_static("DENY"));
    headers
        .entry(HeaderName::from_static("referrer-policy"))
        .or_insert(HeaderValue::from_static("no-referrer"));
    headers
        .entry(HeaderName::from_static("permissions-policy"))
        .or_insert(HeaderValue::from_static("camera=(), microphone=(), geolocation=()"));
    headers
        .entry(HeaderName::from_static("cross-origin-opener-policy"))
        .or_insert(HeaderValue::from_static("same-origin"));
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(if admin { CSP_ADMIN } else { CSP_PUBLIC }));
    if admin {
        headers
            .entry(HeaderName::from_static("x-robots-tag"))
            .or_insert(HeaderValue::from_static("noindex, nofollow, noarchive"));
    }
}

/// Original subconverter sends `Access-Control-Allow-Origin: *` on public responses.
/// No build metadata or custom headers are exposed.
async fn public_cors_headers(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers
        .entry(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .or_insert(HeaderValue::from_static("*"));
    apply_security_headers(headers, false);
    res
}

async fn admin_security_headers(req: Request<Body>, next: Next) -> Response {
    let is_api = req.uri().path().starts_with("/api/");
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    apply_security_headers(headers, true);
    if is_api {
        headers
            .entry(header::CACHE_CONTROL)
            .or_insert(HeaderValue::from_static("no-store"));
    }
    res
}

pub(crate) fn public_client_ip(
    state: &AppState,
    settings: &RuntimeSettings,
    headers: &HeaderMap,
    addr: SocketAddr,
) -> String {
    let trusted_proxies = state.get_trusted_proxies();
    resolve_client_ip_with_set(
        headers,
        Some(addr.ip()),
        settings.trust_proxy,
        &trusted_proxies,
    )
}

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .as_bytes()
                .windows(4)
                .any(|window| window.eq_ignore_ascii_case(b"gzip"))
        })
}

fn public_remote_config_value(
    item: &crate::models::RemoteConfigItem,
    settings: &RuntimeSettings,
) -> String {
    if let Some(rule) = item
        .builtin_id
        .as_deref()
        .and_then(crate::builtin_rules::rule_by_id)
    {
        return crate::builtin_rules::public_config_url(rule, settings);
    }
    if let Some(id) = item.dynamic_rule_id.as_deref() {
        return crate::rule_center::dynamic_rule_public_url(id, settings);
    }
    item.url.clone()
}

fn grouped_public_remote_configs(
    items: &[crate::models::RemoteConfigItem],
    settings: &RuntimeSettings,
) -> Vec<serde_json::Value> {
    let mut groups: Vec<(&str, Vec<serde_json::Value>)> = Vec::new();
    for item in items {
        let option = serde_json::json!({
            "label": item.label,
            "value": public_remote_config_value(item, settings),
            "tags": item.tags,
            "builtin": item.builtin_id.is_some(),
            "dynamic": item.dynamic_rule_id.is_some(),
        });
        if let Some((_, options)) = groups
            .iter_mut()
            .find(|(label, _)| *label == item.group.as_str())
        {
            options.push(option);
        } else {
            groups.push((item.group.as_str(), vec![option]));
        }
    }
    groups
        .into_iter()
        .map(|(label, options)| serde_json::json!({ "label": label, "options": options }))
        .collect()
}

/// Public bootstrap config for the embedded converter page: branding, short
/// link capability and public rule-config presets only. No admin metadata,
/// upstream addresses or secrets.
async fn public_converter_config(State(state): State<AppState>) -> Response {
    let settings = state.get_settings();
    let remote_configs = grouped_public_remote_configs(&settings.remote_configs, &settings);
    let default_remote_config = settings
        .remote_configs
        .iter()
        .find(|item| item.is_default)
        .or_else(|| settings.remote_configs.first())
        .map(|item| public_remote_config_value(item, &settings))
        .unwrap_or_default();
    let short_link_disabled_reason = if !settings.short_link_enabled {
        "short_link_disabled"
    } else if !settings.public_convert_enabled {
        "convert_disabled"
    } else {
        ""
    };
    let short_link_effective = short_link_disabled_reason.is_empty();
    let public_base_url = settings.public_base_url.trim();
    let mut res = Json(serde_json::json!({
        "brandName": settings.brand_name,
        "publicBaseUrl": public_base_url,
        "brandIcon": settings.brand_icon,
        "defaultSubscriptionName": crate::naming::render(
            &settings.default_subscription_name,
            &settings.brand_name,
            crate::naming::now_shanghai(),
        ),
        "convertEnabled": settings.public_convert_enabled,
        "preflightEnabled": true,
        "shortLink": {
            "enabled": short_link_effective,
            "serviceEnabled": settings.short_link_enabled,
            "disabledReason": short_link_disabled_reason,
            "defaultTtlDays": settings.short_link_default_ttl_days,
            "slidingRenewal": settings.short_link_sliding_renewal,
        },
        "remoteConfigs": remote_configs,
        "defaultRemoteConfig": default_remote_config,
    }))
    .into_response();
    // Only the development UI can be served on a separate Vite port.
    if state.config.dev_public_url.is_some() {
        res.headers_mut()
            .insert("x-subgate-public-port", HeaderValue::from(state.config.port));
    }
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// Public short link creation. Targets are validated to /sub conversion links
/// only, requests are rate limited per IP. Repeating the same conversion reuses
/// the active link (200 + reused=true); otherwise a new link is created (201 +
/// reused=false) with the admin-configured default TTL.
async fn create_public_short_link(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<PublicShortLinkCreateInput>,
) -> Response {
    let settings = state.get_settings();
    if !settings.public_page_enabled || !settings.short_link_enabled || !settings.public_convert_enabled
    {
        return crate::public_error::public_json_error(
            StatusCode::NOT_FOUND,
            crate::public_error::PublicErrorCode::NotFound,
            None,
        );
    }
    if let Ok(normalized) = normalize_short_link_target(&input.target_path) {
        let peer_trusted_proxy =
            settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
        let own = own_gateway_authorities(
            &headers,
            &settings,
            peer_trusted_proxy,
            Some(&state.config.host),
            Some(state.config.port),
        );
        if let Some(message) = find_source_cycle_for_target(&normalized, &own, &state.db) {
            return crate::public_error::public_json_error(
                StatusCode::BAD_REQUEST,
                crate::public_error::PublicErrorCode::SourceCycleDetected,
                Some(message),
            );
        }
    }
    let client_ip = public_client_ip(&state, &settings, &headers, addr);
    if !state
        .guard
        .allow_short_link_create(&client_ip, &settings)
    {
        return crate::public_error::public_json_error(
            StatusCode::TOO_MANY_REQUESTS,
            crate::public_error::PublicErrorCode::RateLimited,
            Some("Too many short-link creation requests. Please try again later."),
        );
    }
    let now = now_ms();
    match create_or_reuse_public_short_link(
        &state.db,
        &input.target_path,
        settings.short_link_default_ttl_days,
        now,
    ) {
        Ok((link, reused)) => {
            let mut res = (
                if reused {
                    StatusCode::OK
                } else {
                    StatusCode::CREATED
                },
                Json(ShortLinkCreated {
                    path: format!("/d/{}", link.code),
                    code: link.code,
                    expires_at: link.expires_at,
                    ttl_days: link.ttl_days,
                    reused,
                }),
            )
                .into_response();
            res.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            res
        }
        Err(CreateShortLinkError::Invalid(msg)) | Err(CreateShortLinkError::Conflict(msg)) => {
            crate::public_error::public_json_error(
                StatusCode::BAD_REQUEST,
                crate::public_error::PublicErrorCode::InvalidShortLinkTarget,
                Some(&msg),
            )
        }
        Err(CreateShortLinkError::Database(_)) => crate::public_error::public_json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            crate::public_error::PublicErrorCode::ShortLinkCreateFailed,
            None,
        ),
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PublicPreviewInput {
    path: String,
    #[serde(default)]
    query: String,
}

const MAX_PUBLIC_PREVIEW_QUERY_BYTES: usize = 16 * 1024;

async fn public_preflight_handler(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    input: Result<Json<PublicPreviewInput>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, crate::exchange::Failure> {
    use crate::exchange::Failure;
    let settings = state.get_settings();
    if !settings.public_page_enabled || !settings.public_convert_enabled {
        return Err(Failure::DISABLED);
    }
    let Json(input) = input.map_err(|_| Failure::INVALID)?;
    let query = input.query.trim().trim_start_matches('?');
    if input.path != "/sub"
        || query.is_empty()
        || query.len() > MAX_PUBLIC_PREVIEW_QUERY_BYTES
        || query.bytes().any(|b| b.is_ascii_control())
    {
        return Err(Failure::INVALID);
    }
    let ip = public_client_ip(&state, &settings, &headers, addr);
    if !state.guard.allow_preflight(&ip) {
        return Err(Failure::new(429, "rate_limited", true));
    }
    let trusted = settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
    let result = crate::proxy::preflight(&state, query, &headers, &ip, trusted).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)).into_response())
}

/// 公开页订阅快检与转换结果预览：与 /sub 同口，受 public_service_gate、每 IP 限流（默认 6 次/分钟）
/// 及 guard / SSRF / 黑名单约束，不写缓存、不记录响应正文。
async fn public_preview_handler(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<PublicPreviewInput>,
) -> Response {
    let settings = state.get_settings();
    if !settings.public_page_enabled || !settings.public_convert_enabled {
        return crate::public_error::public_json_error(
            StatusCode::NOT_FOUND,
            crate::public_error::PublicErrorCode::NotFound,
            None,
        );
    }
    let path = match crate::proxy::validate_public_preview_path(&input.path) {
        Ok(path) => path,
        Err(message) => {
            return crate::public_error::public_json_error(
                StatusCode::BAD_REQUEST,
                crate::public_error::PublicErrorCode::InvalidPreviewPath,
                Some(message),
            );
        }
    };
    let query = input.query.trim().trim_start_matches('?');
    if query.is_empty() {
        return crate::public_error::public_json_error(
            StatusCode::BAD_REQUEST,
            crate::public_error::PublicErrorCode::MissingQuery,
            None,
        );
    }
    if query.len() > MAX_PUBLIC_PREVIEW_QUERY_BYTES
        || query.bytes().any(|b| b.is_ascii_control())
    {
        return crate::public_error::public_json_error(
            StatusCode::BAD_REQUEST,
            crate::public_error::PublicErrorCode::InvalidQuery,
            None,
        );
    }

    let client_ip = public_client_ip(&state, &settings, &headers, addr);
    if !state.guard.allow_public_preview(&client_ip) {
        return crate::public_error::public_json_error(
            StatusCode::TOO_MANY_REQUESTS,
            crate::public_error::PublicErrorCode::RateLimited,
            Some("Too many preview requests. Please try again later."),
        );
    }
    let peer_trusted_proxy =
        settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());

    match crate::proxy::handle_guarded_preview(
        &state,
        path,
        query,
        &headers,
        client_ip,
        peer_trusted_proxy,
    )
    .await
    {
        Ok(preview) => {
            let mut res = (StatusCode::OK, Json(preview)).into_response();
            res.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            res
        }
        Err(crate::proxy::PublicPreviewError { failure: Some(f), .. }) => f.into_response(),
        Err(err) => crate::public_error::public_json_error(
            err.status,
            err.code,
            Some(&err.message),
        ),
    }
}

/// Public listener fallback: embedded converter page, /d short links, original
/// subconverter endpoints (including /version), and /ui/ assets. Admin routes,
/// management APIs, metrics, the web console and upstream admin endpoints are
/// never exposed here.
async fn public_fallback_handler(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request<Body>,
) -> Response {
    let (parts, _body) = req.into_parts();
    let path = parts.uri.path().trim().to_string();
    let query_raw = parts.uri.query().unwrap_or("").trim().to_string();
    let method = parts.method;
    let headers = parts.headers;

    if is_blocked_public_admin_path(&path) {
        return public_error_response(&method, &headers, StatusCode::FORBIDDEN, &state);
    }

    if path == "/" || path.starts_with("/ui/") {
        if method != Method::GET && method != Method::HEAD {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        if let Some(dev_public) = state.config.dev_public_url.as_deref() {
            return dev_public_proxy_response(&state, dev_public, &method, &path, &query_raw).await;
        }
        let gzip = accepts_gzip(&headers);
        let mut res = if path == "/" {
            serve_public_index(gzip)
        } else {
            serve_public_asset(&path, gzip)
        };
        if method == Method::HEAD {
            *res.body_mut() = Body::empty();
        }
        return res;
    }

    if path == "/version" {
        if method != Method::GET && method != Method::HEAD {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        let settings = state.get_settings();
        let body = render_public_version(&settings.version_provider);
        return body_response(
            StatusCode::OK,
            "text/plain; charset=utf-8",
            body,
            method == Method::HEAD,
            "no-store",
        );
    }

    if path.starts_with(crate::rule_sets::RULE_SET_ROUTE_PREFIX) {
        if method != Method::GET && method != Method::HEAD {
            let mut res =
                public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            res.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
            return res;
        }
        let Some((id, is_yaml)) = crate::rule_sets::parse_public_route(&path) else {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        };
        let record = match state.db.get_rule_set(&id) {
            Ok(None) if crate::project_rules::canonical_set_id(&id) != id => {
                state.db.get_rule_set(crate::project_rules::canonical_set_id(&id))
            }
            record => record,
        };
        let Ok(Some(record)) = record else {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        };
        if !record.public_enabled {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        let (body, content_type) = if is_yaml {
            (
                crate::rule_sets::render_yaml_text(&record),
                "text/yaml; charset=utf-8",
            )
        } else {
            (
                crate::rule_sets::render_list_text(&record),
                "text/plain; charset=utf-8",
            )
        };
        let etag = crate::rule_sets::rule_set_etag(&body);
        let not_modified = headers
            .get(header::IF_NONE_MATCH)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| {
                value
                    .split(',')
                    .any(|part| part.trim() == etag || part.trim() == "*")
            });
        if not_modified {
            let mut res = Response::builder()
                .status(StatusCode::NOT_MODIFIED)
                .header(header::ETAG, etag)
                .header(header::CACHE_CONTROL, "public, max-age=60")
                .body(Body::empty())
                .unwrap();
            apply_security_headers(res.headers_mut(), false);
            return res;
        }
        let mut res = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, content_type)
            .header(header::CACHE_CONTROL, "public, max-age=60")
            .header(header::ETAG, etag)
            .body(if method == Method::HEAD {
                Body::empty()
            } else {
                Body::from(body)
            })
            .unwrap();
        apply_security_headers(res.headers_mut(), false);
        return res;
    }

    if path.starts_with(crate::rule_center::RULE_ROUTE_PREFIX) {
        if method != Method::GET && method != Method::HEAD {
            let mut res = public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            res.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
            return res;
        }
        if let Some(rule) = crate::builtin_rules::rule_from_route_path(&path) {
            let settings = state.get_settings();
            if !settings.builtin_rules_enabled {
                return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
            }
            let rendered = crate::rule_center::render_public_ini_text(
                rule.static_config,
                &state.db,
                &settings,
                true,
            );
            let etag = format!("\"{}\"", crate::auth::sha256_hex(&rendered));
            let not_modified = headers
                .get(header::IF_NONE_MATCH)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.split(',').any(|part| part.trim() == etag || part.trim() == "*"));
            if not_modified {
                let mut res = Response::builder()
                    .status(StatusCode::NOT_MODIFIED)
                    .header(header::ETAG, etag)
                    .header(header::CACHE_CONTROL, "public, max-age=300")
                    .body(Body::empty())
                    .unwrap();
                apply_security_headers(res.headers_mut(), false);
                return res;
            }
            let head_only = method == Method::HEAD;
            let mut res = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header(header::CACHE_CONTROL, "public, max-age=300")
                .header(header::ETAG, etag)
                .body(if head_only {
                    Body::empty()
                } else {
                    Body::from(rendered)
                })
                .unwrap();
            apply_security_headers(res.headers_mut(), false);
            return res;
        }
        if let Some(id) = crate::rule_center::dynamic_rule_id_from_route_path(&path) {
            let settings = state.get_settings();
            if let Some(rule) = crate::rule_center::library_rule(&settings, &id) {
                if rule.status != "published" {
                    return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
                }
                let id = &rule.id;
                let in_public_configs = settings.remote_configs.iter().any(|item| {
                    item.dynamic_rule_id.as_deref() == Some(rule.id.as_str())
                        || crate::rule_center::dynamic_rule_id_from_config_url(&item.url).as_deref()
                            == Some(rule.id.as_str())
                });
                let in_agg_profile = if !in_public_configs {
                    crate::aggregation::list_profiles(&state.db).ok().is_some_and(|profiles| {
                        profiles.iter().any(|p| {
                            crate::rule_center::dynamic_rule_id_from_config_url(&p.rule_config_url)
                                .as_deref()
                                == Some(rule.id.as_str())
                        })
                    })
                } else {
                    false
                };
                if !in_public_configs && !in_agg_profile {
                    return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
                }
                if crate::project_rules::dynamic_rule_is_untouched(rule)
                    && let Some(project_rule) =
                        crate::project_rules::resolve_or_embedded(&settings, id)
                {
                    let content = crate::rule_center::render_public_ini_text(
                        &project_rule.content,
                        &state.db,
                        &settings,
                        true,
                    );
                    let etag = format!("\"{}\"", crate::auth::sha256_hex(&content));
                    let not_modified = headers
                        .get(header::IF_NONE_MATCH)
                        .and_then(|value| value.to_str().ok())
                        .is_some_and(|value| value.split(',').any(|part| part.trim() == etag || part.trim() == "*"));
                    if not_modified {
                        let mut res = Response::builder()
                            .status(StatusCode::NOT_MODIFIED)
                            .header(header::ETAG, etag)
                            .header(header::CACHE_CONTROL, "public, max-age=60")
                            .body(Body::empty())
                            .unwrap();
                        apply_security_headers(res.headers_mut(), false);
                        return res;
                    }
                    let head_only = method == Method::HEAD;
                    let mut res = Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                        .header(header::CACHE_CONTROL, "public, max-age=60")
                        .header(header::ETAG, etag)
                        .body(if head_only {
                            Body::empty()
                        } else {
                            Body::from(content)
                        })
                        .unwrap();
                    apply_security_headers(res.headers_mut(), false);
                    return res;
                }
                let content = crate::rule_center::render_public_ini(rule, &state.db, &settings);
                let etag = format!("\"{}\"", crate::auth::sha256_hex(&content));
                let not_modified = headers
                    .get(header::IF_NONE_MATCH)
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(|value| value.split(',').any(|part| part.trim() == etag || part.trim() == "*"));
                if not_modified {
                    let mut res = Response::builder()
                        .status(StatusCode::NOT_MODIFIED)
                        .header(header::ETAG, etag)
                        .header(header::CACHE_CONTROL, "public, max-age=60")
                        .body(Body::empty())
                        .unwrap();
                    apply_security_headers(res.headers_mut(), false);
                    return res;
                }
                let head_only = method == Method::HEAD;
                let mut res = Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                    .header(header::CACHE_CONTROL, "public, max-age=60")
                    .header(header::ETAG, etag)
                    .body(if head_only {
                        Body::empty()
                    } else {
                        Body::from(content)
                    })
                    .unwrap();
                apply_security_headers(res.headers_mut(), false);
                return res;
            }
        }
        if let Some(project_rule) = crate::project_rules::resolve_or_embedded(
            &state.get_settings(),
            path.trim_start_matches(crate::rule_center::RULE_ROUTE_PREFIX),
        ) {
            // 白名单必须按「请求路径解析出的 id/通道」判定，不能用降级后的实际内容通道：
            // 开发通道与稳定版一致时内容会降级为 stable，但仍要按 --dev 的归属做鉴权。
            let (requested_id, requested_channel) = crate::project_rules::split_route_id(
                path.trim_start_matches(crate::rule_center::RULE_ROUTE_PREFIX)
                    .trim_end_matches(".ini"),
            )
            .unwrap_or((project_rule.id.clone(), project_rule.channel));
            let referenced = state.get_settings().remote_configs.iter().any(|item| {
                crate::project_rules::url_matches_route(&item.url, &requested_id, requested_channel)
            }) || crate::aggregation::list_profiles(&state.db)
                .ok()
                .is_some_and(|profiles| {
                    profiles.iter().any(|p| {
                        crate::project_rules::url_matches_route(
                            &p.rule_config_url,
                            &requested_id,
                            requested_channel,
                        )
                    })
                });
            if !referenced {
                return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
            }
            let settings = state.get_settings();
            let content = crate::rule_center::render_public_ini_text(
                &project_rule.content,
                &state.db,
                &settings,
                true,
            );
            let etag = format!("\"{}\"", crate::auth::sha256_hex(&content));
            let not_modified = headers
                .get(header::IF_NONE_MATCH)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.split(',').any(|part| part.trim() == etag || part.trim() == "*"));
            if not_modified {
                let mut res = Response::builder()
                    .status(StatusCode::NOT_MODIFIED)
                    .header(header::ETAG, etag)
                    .header(header::CACHE_CONTROL, "public, max-age=60")
                    .body(Body::empty())
                    .unwrap();
                apply_security_headers(res.headers_mut(), false);
                return res;
            }
            let head_only = method == Method::HEAD;
            let mut res = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header(header::CACHE_CONTROL, "public, max-age=60")
                .header(header::ETAG, etag)
                .body(if head_only {
                    Body::empty()
                } else {
                    Body::from(content)
                })
                .unwrap();
            apply_security_headers(res.headers_mut(), false);
            return res;
        }
        return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
    }

    if method == Method::OPTIONS {
        let Some(methods) = public_allowed_methods(&path) else {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        };
        let mut res = Response::builder()
            .status(StatusCode::OK)
            .body(Body::empty())
            .unwrap();
        res.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static(methods),
        );
        res.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Accept, Content-Type, Authorization"),
        );
        res.headers_mut().insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("600"),
        );
        return res;
    }

    if let Some(raw_code) = path.strip_prefix("/d/") {
        if raw_code.is_empty() || raw_code.contains('/') {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        if method != Method::GET && method != Method::HEAD {
            let mut res = public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            res.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
            return res;
        }
        let settings = state.get_settings();
        if !settings.short_link_enabled || !settings.public_convert_enabled {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        let Some(code) = normalize_lookup_code(raw_code) else {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        };
        let now = now_ms();
        let db = Arc::clone(&state.db);
        let code_owned = code.clone();
        let renew = settings.short_link_sliding_renewal;
        let touch_res = tokio::task::spawn_blocking(move || {
            db.touch_short_link_access(&code_owned, now, renew)
        })
        .await;
        let link = match touch_res {
            Ok(Ok(crate::db::ShortLinkTouchOutcome::Allowed(link))) => link,
            Ok(Ok(crate::db::ShortLinkTouchOutcome::LimitReached)) => {
                return public_error_response(&method, &headers, StatusCode::GONE, &state);
            }
            Ok(Ok(crate::db::ShortLinkTouchOutcome::NotFound)) => {
                return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
            }
            Ok(Err(_)) | Err(_) => {
                return public_error_response(
                    &method,
                    &headers,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &state,
                );
            }
        };
        let (target_path, target_query) = split_target_path(&link.target_path);
        let client_ip = public_client_ip(&state, &settings, &headers, addr);
        let peer_trusted_proxy =
            settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
        if let Some(raw_token) = target_path.strip_prefix("/agg/") {
            if !settings.public_aggregation_enabled
                || raw_token.is_empty()
                || raw_token.contains('/')
            {
                return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
            }
            return handle_agg_public_request(
                &state,
                method,
                &path,
                &query_raw,
                raw_token,
                target_query,
                &headers,
                client_ip,
                peer_trusted_proxy,
                "short_link",
                Some(&code),
            )
            .await;
        }
        if target_path != "/sub" {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        // /d aliases are read-only GET/HEAD; never buffer client bodies.
        return handle_guarded_short_link(
            &state,
            method,
            &path,
            &query_raw,
            target_path,
            target_query,
            &code,
            &headers,
            Vec::new(),
            client_ip,
            peer_trusted_proxy,
        )
        .await;
    }

    if let Some(raw_token) = path.strip_prefix("/agg/") {
        if raw_token.is_empty() || raw_token.contains('/') {
            return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
        }
        if method != Method::GET && method != Method::HEAD {
            let mut res = public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            res.headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
            return res;
        }
        let settings = state.get_settings();
        let client_ip = public_client_ip(&state, &settings, &headers, addr);
        let peer_trusted_proxy =
            settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
        return handle_agg_public_request(
            &state,
            method,
            &path,
            &query_raw,
            raw_token,
            "",
            &headers,
            client_ip,
            peer_trusted_proxy,
            "direct",
            None,
        )
        .await;
    }

    if is_guarded_path(&path) {
        let allowed = public_allowed_methods(&path).unwrap_or("");
        let method_allowed = match method {
            Method::GET => allowed.contains("GET"),
            Method::HEAD => allowed.contains("HEAD"),
            _ => false,
        };
        if !method_allowed {
            let mut res = public_error_response(&method, &headers, StatusCode::METHOD_NOT_ALLOWED, &state);
            if let Ok(value) = HeaderValue::from_str(allowed) {
                res.headers_mut().insert(header::ALLOW, value);
            }
            return res;
        }
        let settings = state.get_settings();
        let client_ip = public_client_ip(&state, &settings, &headers, addr);
        let peer_trusted_proxy =
            settings.trust_proxy && state.get_trusted_proxies().contains(addr.ip());
        // Guarded public endpoints are read-only (GET/HEAD); never buffer client bodies.
        return handle_guarded_proxy(
            &state,
            method,
            &path,
            &query_raw,
            &headers,
            Vec::new(),
            client_ip,
            peer_trusted_proxy,
        )
        .await;
    }

    public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state)
}

/// Admin listener fallback: serves the embedded web console or redirects to the Vite dev server.
async fn admin_fallback_handler(State(state): State<AppState>, req: Request<Body>) -> Response {
    let path = req.uri().path().to_string();
    let query_raw = req.uri().query().unwrap_or("").to_string();
    let request_host = req
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    if path == "/admin" {
        if let Some(dev) = state.config.dev_frontend_url.as_deref() {
            return dev_frontend_redirect(dev, request_host.as_deref(), "/admin/", &query_raw);
        }
        return Redirect::temporary("/admin/").into_response();
    }
    if path.starts_with("/admin/") {
        if let Some(dev) = state.config.dev_frontend_url.as_deref() {
            return dev_frontend_redirect(dev, request_host.as_deref(), &path, &query_raw);
        }
        let accept_gzip = req
            .headers()
            .get(header::ACCEPT_ENCODING)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| {
                value
                    .as_bytes()
                    .windows(4)
                    .any(|window| window.eq_ignore_ascii_case(b"gzip"))
            });
        return serve_admin_asset(&path, accept_gzip);
    }

    if path == "/" {
        if state.config.redirect_root_to_admin {
            if let Some(dev) = state.config.dev_frontend_url.as_deref() {
                return dev_frontend_redirect(dev, request_host.as_deref(), "/admin/", "");
            }
            return Redirect::temporary("/admin/").into_response();
        }
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("subgate admin"))
            .unwrap();
    }

    not_found()
}

/// 判断公网路径是否因公开服务开关关闭而应统一返回 404。
/// `/healthz`、`/version` 不受公开服务开关影响。
fn public_service_disabled(path: &str, settings: &RuntimeSettings) -> bool {
    if path == "/healthz" || path == "/version" {
        return false;
    }
    if path.starts_with(crate::builtin_rules::BUILTIN_RULE_ROUTE_PREFIX) {
        return !settings.public_convert_enabled;
    }
    if path == "/" || path.starts_with("/ui/") || path == "/api/public/config" {
        return !settings.public_page_enabled;
    }
    if path == "/api/public/short-links" {
        return !settings.public_page_enabled
            || !settings.short_link_enabled
            || !settings.public_convert_enabled;
    }
    if matches!(path,"/api/public/preview"|"/api/public/preflight") {
        return !settings.public_page_enabled || !settings.public_convert_enabled;
    }
    if path.starts_with("/api/public/rules/inspect") {
        return !settings.public_page_enabled;
    }
    if path.starts_with("/d/") {
        return !settings.short_link_enabled || !settings.public_convert_enabled;
    }
    if is_guarded_path(path) {
        return !settings.public_convert_enabled;
    }
    if path.starts_with("/agg/") {
        return !settings.public_aggregation_enabled;
    }
    false
}

/// 公开服务总闸：关闭的公开入口在路由匹配、方法校验和请求解析之前统一返回 404。
async fn public_service_gate(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let settings = state.get_settings();
    let disabled = {
        let path = req.uri().path().trim();
        public_service_disabled(path, &settings)
    };
    if disabled {
        let path = req.uri().path().trim().to_string();
        if path.starts_with("/api/public/") {
            return crate::public_error::public_json_error(
                StatusCode::NOT_FOUND,
                crate::public_error::PublicErrorCode::NotFound,
                None,
            );
        }
        let method = req.method().clone();
        let headers = req.headers().clone();
        return public_error_response(&method, &headers, StatusCode::NOT_FOUND, &state);
    }
    next.run(req).await
}

fn build_agg_public_response(
    output: crate::aggregation::PublicProfileOutput,
    is_head: bool,
    browser_inline: bool,
) -> Response {
    let content_type = if browser_inline {
        "text/plain; charset=utf-8"
    } else {
        output.content_type
    };
    let mut res = body_response(
        StatusCode::OK,
        content_type,
        output.body,
        is_head,
        "no-store",
    );
    res.headers_mut()
        .insert(header::VARY, HeaderValue::from_static("User-Agent"));
    let disposition = if browser_inline {
        crate::naming::content_disposition_inline(&output.filename)
    } else {
        crate::naming::content_disposition(&output.filename)
    };
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, value);
    }
    let title = crate::naming::profile_title_header(&output.filename);
    if let Ok(value) = HeaderValue::from_str(&title) {
        res.headers_mut().insert("profile-title", value);
    }
    if let Some(userinfo) = output.userinfo.as_deref()
        && let Ok(value) = HeaderValue::from_str(userinfo)
    {
        res.headers_mut().insert("subscription-userinfo", value);
    }
    if let Ok(value) = HeaderValue::from_str(&output.update_interval_hours.to_string()) {
        res.headers_mut().insert("profile-update-interval", value);
    }
    res
}

fn agg_query_params(query_raw: &str) -> (Option<String>, Option<String>, bool) {
    let mut explicit_target: Option<String> = None;
    let mut explicit_format: Option<String> = None;
    let mut config_override: Option<String> = None;
    let mut raw_mode = false;
    for (k, v) in url::form_urlencoded::parse(query_raw.as_bytes()) {
        if k.eq_ignore_ascii_case("target") && explicit_target.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                explicit_target = Some(trimmed.to_string());
            }
        } else if k.eq_ignore_ascii_case("format") && explicit_format.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                explicit_format = Some(trimmed.to_string());
            }
        } else if k.eq_ignore_ascii_case("config") && config_override.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                config_override = Some(trimmed.to_string());
            }
        } else if k.eq_ignore_ascii_case("raw") {
            let val = v.trim();
            if val == "1" || val.eq_ignore_ascii_case("true") {
                raw_mode = true;
            }
        }
    }
    (explicit_target.or(explicit_format), config_override, raw_mode)
}

#[allow(clippy::too_many_arguments)]
async fn handle_agg_public_request(
    state: &AppState,
    method: Method,
    origin_path: &str,
    origin_query: &str,
    raw_token: &str,
    target_query: &str,
    headers: &HeaderMap,
    client_ip: String,
    peer_trusted_proxy: bool,
    base_via: &str,
    short_code: Option<&str>,
) -> Response {
    let settings = state.get_settings();
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let default_name = crate::naming::render(
        &settings.default_subscription_name,
        &settings.brand_name,
        crate::naming::now_shanghai(),
    );
    let (target_fmt, target_cfg, target_raw) = agg_query_params(target_query);
    let (origin_fmt, origin_cfg, origin_raw) = agg_query_params(origin_query);
    let explicit_target = origin_fmt.or(target_fmt);
    let config_override = origin_cfg.or(target_cfg);
    let raw_mode = origin_raw || target_raw;

    let (_profile_id, profile_rule_url, block_browser) = {
        let db = Arc::clone(&state.db);
        let token_owned = raw_token.to_string();
        match tokio::task::spawn_blocking(move || {
            crate::aggregation::lookup_enabled_profile_meta_by_token(&db, &token_owned)
        })
        .await
        {
            Ok(Ok(crate::aggregation::ProfileLookupOutcome::Found(id, rule_url, block_browser))) => {
                (id, rule_url, block_browser)
            }
            Ok(Ok(crate::aggregation::ProfileLookupOutcome::LimitReached)) => {
                return public_error_response(&method, headers, StatusCode::GONE, state);
            }
            Ok(Ok(crate::aggregation::ProfileLookupOutcome::NotFound)) => {
                return public_error_response(&method, headers, StatusCode::NOT_FOUND, state);
            }
            Ok(Err(_)) | Err(_) => {
                return public_error_response(
                    &method,
                    headers,
                    StatusCode::INTERNAL_SERVER_ERROR,
                    state,
                );
            }
        }
    };

    let browser_request = crate::proxy::is_browser_request(headers);
    if block_browser && browser_request {
        return public_error_response(&method, headers, StatusCode::NOT_FOUND, state);
    }

    let effective_rule = if raw_mode {
        String::new()
    } else if let Some(cfg) = config_override {
        match crate::aggregation::sanitize_rule_config_url(Some(&cfg)) {
            Ok(url) => url,
            Err(err) => {
                return crate::public_error::public_json_error_with_head(
                    StatusCode::BAD_REQUEST,
                    crate::public_error::PublicErrorCode::InvalidConfigUrl,
                    Some(&err),
                    method == Method::HEAD,
                );
            }
        }
    } else {
        profile_rule_url
    };

    // Enforce IP/CIDR/UA blacklist and rate limits uniformly on both raw and converted /agg requests.
    let guard_parsed = crate::parser::ParsedSubRequest {
        target: explicit_target.clone().unwrap_or_default(),
        config_url: crate::proxy::sanitize_public_rule_url(&effective_rule),
        sub_urls: Vec::new(),
        sub_domains: Vec::new(),
        sub_ids: Vec::new(),
    };
    let decision = state
        .guard
        .evaluate(&client_ip, user_agent, &guard_parsed, &settings);
    if !decision.allowed {
        match decision.action {
            crate::models::RequestAction::Ratelimit => {
                state
                    .metrics
                    .ratelimited_total
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            _ => {
                state
                    .metrics
                    .blocked_total
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        let status = StatusCode::from_u16(decision.status_code).unwrap_or(StatusCode::FORBIDDEN);
        let code = if decision.action == crate::models::RequestAction::Ratelimit {
            crate::public_error::PublicErrorCode::RateLimited
        } else {
            crate::public_error::PublicErrorCode::Forbidden
        };
        let mut res = crate::public_error::public_json_error_with_head(
            status,
            code,
            Some(decision.message),
            method == Method::HEAD,
        );
        if let Ok(value) = HeaderValue::from_str(decision.action.as_str()) {
            res.headers_mut().insert("x-subgate-action", value);
        }
        return res;
    }

    let Some(target) = crate::proxy::map_agg_target_to_sub(explicit_target.as_deref()) else {
        return crate::exchange::Failure::TARGET.into_response();
    };
    let version = crate::exchange::formats::param(origin_query, "ver")
        .or_else(|| crate::exchange::formats::param(target_query, "ver"));
    if let Some(v) = version.as_deref()
        && (target != "surge" || !matches!(v, "2" | "3" | "4" | "5" | "6"))
    {
        return crate::exchange::Failure::TARGET.into_response();
    }
    // An extended target is never a request for fallback Clash YAML, even without a rule.
    let convert = !effective_rule.is_empty() || matches!(target,
        "clashr" | "surge" | "loon" | "quan" | "quanx" | "surfboard" | "mellow");
    if convert && !settings.public_convert_enabled {
        return crate::exchange::Failure::DISABLED.into_response();
    }
    if convert {
        let prepared = {
            let db = Arc::clone(&state.db);
            let token_owned = raw_token.to_string();
            let default_refresh = settings.agg_default_refresh_minutes;
            let default_name_owned = default_name.clone();
            match tokio::task::spawn_blocking(move || {
                crate::aggregation::prepare_profile_for_conversion(
                    &db,
                    &token_owned,
                    default_refresh,
                    &default_name_owned,
                )
            })
            .await
            {
                Ok(Ok(Some(prepared))) => prepared,
                Ok(Ok(None)) => {
                    return public_error_response(&method, headers, StatusCode::NOT_FOUND, state);
                }
                Ok(Err(_)) | Err(_) => {
                    return public_error_response(
                        &method,
                        headers,
                        StatusCode::INTERNAL_SERVER_ERROR,
                        state,
                    );
                }
            }
        };
        let via = if short_code.is_some() {
            "short_link"
        } else {
            "convert"
        };
        return crate::proxy::handle_agg_rule_conversion(
            state,
            method,
            origin_path,
            origin_query,
            headers,
            client_ip,
            peer_trusted_proxy,
            prepared,
            explicit_target.as_deref(),
            version.as_deref(),
            &effective_rule,
            via,
            short_code,
        )
        .await;
    }

    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let output_format =
        crate::aggregation::resolve_output_format(explicit_target.as_deref(), Some(ua));
    let serve_res = {
        let db = Arc::clone(&state.db);
        let token_owned = raw_token.to_string();
        let default_refresh = settings.agg_default_refresh_minutes;
        let client_ip_owned = client_ip.clone();
        let ua_owned = ua.to_string();
        let base_via_owned = base_via.to_string();
        let short_code_owned = short_code.unwrap_or("").to_string();
        let now = now_ms();
        tokio::task::spawn_blocking(move || {
            crate::aggregation::serve_profile_by_token_logged(
                &db,
                &token_owned,
                output_format,
                default_refresh,
                &default_name,
                now,
                &client_ip_owned,
                &ua_owned,
                &base_via_owned,
                &short_code_owned,
                "",
            )
        })
        .await
    };
    match serve_res {
        Ok(Ok(crate::aggregation::ServeProfileOutcome::Served(output))) => {
            build_agg_public_response(output, method == Method::HEAD, browser_request)
        }
        Ok(Ok(crate::aggregation::ServeProfileOutcome::LimitReached)) => {
            public_error_response(&method, headers, StatusCode::GONE, state)
        }
        Ok(Ok(crate::aggregation::ServeProfileOutcome::NotFound)) => {
            public_error_response(&method, headers, StatusCode::NOT_FOUND, state)
        }
        Ok(Err(_)) | Err(_) => public_error_response(
            &method,
            headers,
            StatusCode::INTERNAL_SERVER_ERROR,
            state,
        ),
    }
}

/// Public entrypoint router: converter UI/assets, /d short links, guarded
/// conversion endpoints, public bootstrap/short-link APIs and /healthz.
pub fn build_public_router(state: AppState) -> Router {
    Router::new()
        .merge(crate::exchange::public_routes())
        .route("/healthz", get(healthz))
        .route("/api/public/config", get(public_converter_config))
        .route(
            "/api/public/project-rules",
            get(crate::project_rules::public_catalog_handler),
        )
        .route("/api/public/short-links", post(create_public_short_link))
        .route("/api/public/preview", post(public_preview_handler))
        .route("/api/public/preflight", post(public_preflight_handler))
        .route(
            "/api/public/rules/inspect/sources",
            get(crate::rule_center::list_public_inspect_sources_handler),
        )
        .route(
            "/api/public/rules/inspect",
            post(crate::rule_center::inspect_public_rule_handler),
        )
        .fallback(public_fallback_handler)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            public_service_gate,
        ))
        .layer(map_response(public_cors_headers))
        .layer(axum::middleware::from_fn(crate::i18n::locale_middleware))
        .with_state(state)
}

/// Internal admin router: embedded console, admin APIs and /metrics.
/// Password login is required; keep this listener on trusted networks as well.
pub fn build_admin_router(state: AppState) -> Router {
    let protected_routes: Router<AppState> = Router::new()
        .merge(crate::exchange::access::admin_routes())
        .merge(crate::exchange::admin_routes())
        .route("/metrics", get(admin::metrics))
        .route(
            "/api/admin/password",
            put(admin::change_password),
        )
        .route("/api/admin/stats", get(admin::stats))
        .route("/api/admin/events", get(admin::events))
        .route(
            "/api/admin/logs",
            get(admin::list_logs).delete(admin::delete_logs),
        )
        .route("/api/admin/logs/export", get(|| async { StatusCode::NOT_FOUND }))
        .route("/api/admin/logs/storage", get(admin::log_storage))
        .route("/api/admin/storage", get(admin::storage_overview))
        .route("/api/admin/storage/cleanup", post(admin::cleanup_storage))
        .route("/api/admin/self-check", post(crate::self_check::self_check_handler))
        .route("/api/admin/logs/{id}", get(admin::get_log_detail))
        .route(
            "/api/admin/blacklist",
            get(admin::list_blacklist).post(admin::add_blacklist),
        )
        .route(
            "/api/admin/blacklist/{id}",
            patch(admin::update_blacklist).delete(admin::delete_blacklist),
        )
        .route(
            "/api/admin/short-links",
            get(admin::list_short_links_handler).post(admin::create_short_link_handler),
        )
        .route(
            "/api/admin/short-links/{id}",
            patch(admin::update_short_link_handler).delete(admin::delete_short_link_handler),
        )
        .route(
            "/api/admin/settings",
            get(admin::get_settings).put(admin::save_settings),
        )
        .route(
            "/api/admin/settings/remote-config-import",
            post(admin::fetch_remote_config_import),
        )
        .route(
            "/api/admin/remote-config-presets",
            get(admin::list_remote_config_presets),
        )
        .route(
            "/api/admin/remote-config-presets/{id}",
            get(admin::get_remote_config_preset),
        )
        .route(
            "/api/admin/network/proxy-check",
            post(admin::proxy_check),
        )
        .route("/api/admin/node-mask/status", get(admin::node_mask_status))
        .route("/api/admin/node-mask/tasks/{id}", get(admin::node_mask_task))
        .route("/api/admin/security/totp", get(admin::totp_status_handler))
        .route(
            "/api/admin/security/totp/setup",
            post(admin::totp_setup_handler),
        )
        .route(
            "/api/admin/security/totp/enable",
            post(admin::totp_enable_handler),
        )
        .route(
            "/api/admin/security/totp/disable",
            post(admin::totp_disable_handler),
        )
        .route("/api/admin/backend/status", get(admin::backend_status))
        .route(
            "/api/admin/backends",
            get(admin::list_backends_handler).post(admin::create_backend_handler),
        )
        .route(
            "/api/admin/backends/{id}",
            patch(admin::update_backend_handler).delete(admin::delete_backend_handler),
        )
        .route(
            "/api/admin/backends/{id}/probe",
            post(admin::probe_backend_handler),
        )
        .route(
            "/api/admin/routing",
            get(admin::get_routing_handler).put(admin::save_routing_handler),
        )
        .route(
            "/api/admin/backends/weight-suggestions",
            get(crate::converters::weight_suggestions_handler),
        )
        .route(
            "/api/admin/version/check",
            get(crate::version_check::check_version_handler),
        )
        .route(
            "/api/admin/version/notes",
            get(crate::release_notes::notes_handler),
        )
        .route(
            "/api/admin/version/whats-new/ack",
            post(crate::release_notes::ack_whats_new_handler),
        )
        .route(
            "/api/admin/version/self-update/capability",
            get(crate::self_update::capability_handler),
        )
        .route(
            "/api/admin/version/self-update/status",
            get(crate::self_update::status_handler),
        )
        .route(
            "/api/admin/version/self-update/start",
            post(crate::self_update::start_handler),
        )
        .route(
            "/api/admin/converters/catalog",
            get(crate::converters::catalog_handler),
        )
        .route(
            "/api/admin/converters/settings",
            get(crate::converters::get_settings_handler).put(crate::converters::save_settings_handler),
        )
        .route(
            "/api/admin/converters/settings/test",
            post(crate::converters::test_settings_handler),
        )
        .route(
            "/api/admin/converters/docker/networks",
            get(crate::converters::docker_networks_handler),
        )
        .route(
            "/api/admin/converters",
            get(crate::converters::list_instances_handler).post(crate::converters::install_instance_handler),
        )
        .route(
            "/api/admin/converters/auto-update/run",
            post(crate::converters::auto_update_sweep_handler),
        )
        .route(
            "/api/admin/converters/tasks",
            get(crate::converters::list_tasks_handler),
        )
        .route(
            "/api/admin/converters/tasks/{task_id}",
            get(crate::converters::get_task_handler),
        )
        .route(
            "/api/admin/converters/{id}",
            get(crate::converters::get_instance_handler)
                .patch(crate::converters::patch_instance_handler)
                .delete(crate::converters::delete_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/start",
            post(crate::converters::start_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/stop",
            post(crate::converters::stop_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/restart",
            post(crate::converters::restart_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/check-update",
            post(crate::converters::check_update_handler),
        )
        .route(
            "/api/admin/converters/{id}/update",
            post(crate::converters::update_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/rollback",
            post(crate::converters::rollback_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/logs",
            get(crate::converters::logs_instance_handler),
        )
        .route(
            "/api/admin/converters/{id}/bind-backend",
            post(crate::converters::bind_backend_handler),
        )
        .route(
            "/api/admin/cache",
            get(admin::get_cache_handler).delete(admin::purge_cache_handler),
        )
        .route("/api/admin/audit", get(admin::list_audit_handler))
        .route(
            "/api/admin/subscriptions",
            get(admin::list_subscriptions_handler),
        )
        .route("/api/admin/ip-geo", get(admin::ip_geo_handler))
        .route("/api/admin/region-diagnostics", get(admin::region_diagnostics_handler))
        .route(
            "/api/admin/rule-postprocess/defaults",
            get(admin::rule_postprocess_defaults_handler),
        )
        .route(
            "/api/admin/rules/sources",
            get(crate::rule_center::list_rule_sources_handler),
        )
        .route(
            "/api/admin/rules/parse",
            post(crate::rule_center::parse_rule_source_handler),
        )
        .route(
            "/api/admin/rules/validate",
            post(crate::rule_center::validate_rule_handler),
        )
        .route(
            "/api/admin/rules/preview",
            post(crate::rule_center::preview_rule_handler),
        )
        .route(
            "/api/admin/rules/inspect",
            post(crate::rule_center::inspect_rule_handler),
        )
        .route(
            "/api/admin/rules/inspect/sources",
            get(crate::rule_center::list_inspect_sources_handler),
        )
        .route(
            "/api/admin/rules",
            get(crate::rule_center::list_rules_handler)
                .post(crate::rule_center::create_rule_handler),
        )
        .route(
            "/api/admin/rules/restore-preset",
            post(crate::rule_center::restore_preset_rule_handler),
        )
        .route(
            "/api/admin/rules/import",
            post(crate::rule_center::import_rule_handler),
        )
        .route(
            "/api/admin/rules/{id}",
            get(crate::rule_center::get_rule_handler)
                .put(crate::rule_center::update_rule_handler)
                .delete(crate::rule_center::delete_rule_handler),
        )
        .route(
            "/api/admin/rules/{id}/export",
            get(crate::rule_center::export_rule_handler),
        )
        .route(
            "/api/admin/rules/export-preview",
            post(crate::rule_center::export_rule_preview_handler),
        )
        .route(
            "/api/admin/rule-sets",
            get(crate::rule_sets::list_rule_sets_handler)
                .post(crate::rule_sets::create_rule_set_handler),
        )
        .route(
            "/api/admin/rule-sets/presets",
            get(crate::rule_sets::list_rule_set_presets_handler),
        )
        .route(
            "/api/admin/rule-sets/presets/refresh",
            post(crate::rule_sets::refresh_rule_set_presets_handler),
        )
        .route(
            "/api/admin/rule-sets/import",
            post(crate::rule_sets::import_rule_set_handler),
        )
        .route(
            "/api/admin/rule-sets/validate",
            post(crate::rule_sets::validate_rule_set_handler),
        )
        .route(
            "/api/admin/rule-sets/{id}/reset",
            post(crate::rule_sets::reset_rule_set_handler),
        )
        .route(
            "/api/admin/rule-sets/{id}",
            get(crate::rule_sets::get_rule_set_handler)
                .put(crate::rule_sets::update_rule_set_handler)
                .delete(crate::rule_sets::delete_rule_set_handler),
        )
        .route(
            "/api/admin/rules/{id}/reset",
            post(crate::rule_center::reset_rule_handler),
        )
        .route(
            "/api/admin/rules/{id}/publish",
            post(crate::rule_center::publish_rule_handler),
        )
        .route(
            "/api/admin/rules/{id}/revisions",
            get(crate::rule_center::list_rule_revisions_handler),
        )
        .route(
            "/api/admin/rules/{id}/revisions/{rev_id}",
            get(crate::rule_center::get_rule_revision_handler),
        )
        .route(
            "/api/admin/rules/{id}/revisions/{rev_id}/restore",
            post(crate::rule_center::restore_rule_revision_handler),
        )
        .route(
            "/api/admin/rules/{id}/public-config",
            post(crate::rule_center::add_rule_public_handler)
                .delete(crate::rule_center::remove_rule_public_handler),
        )
        .route(
            "/api/admin/project-rules",
            get(crate::project_rules::admin_list_handler),
        )
        .route(
            "/api/admin/project-rules/refresh",
            post(crate::project_rules::admin_refresh_handler),
        )
        .route(
            "/api/admin/project-rules/apply",
            post(crate::project_rules::admin_apply_handler),
        )
        .route(
            "/api/admin/project-rules/remove",
            post(crate::project_rules::admin_remove_handler),
        )
        .route(
            "/api/admin/config/export",
            get(admin::export_config_handler),
        )
        .route(
            "/api/admin/config/import",
            post(admin::import_config_handler),
        )
        .route(
            "/api/admin/aggregation/sources",
            get(crate::aggregation::list_sources_handler)
                .post(crate::aggregation::create_source_handler),
        )
        .route(
            "/api/admin/aggregation/sources/refresh",
            post(crate::aggregation::refresh_all_sources_handler),
        )
        .route(
            "/api/admin/aggregation/sources/reorder",
            put(crate::aggregation::reorder_sources_handler),
        )
        .route(
            "/api/admin/aggregation/sources/{id}",
            patch(crate::aggregation::update_source_handler)
                .delete(crate::aggregation::delete_source_handler),
        )
        .route(
            "/api/admin/aggregation/sources/{id}/nodes",
            get(crate::aggregation::source_nodes_handler),
        )
        .route(
            "/api/admin/aggregation/sources/{id}/refresh",
            post(crate::aggregation::refresh_source_handler),
        )
        .route(
            "/api/admin/aggregation/sources/{id}/logs",
            get(crate::aggregation::source_logs_handler),
        )
        .route(
            "/api/admin/aggregation/profiles",
            get(crate::aggregation::list_profiles_handler)
                .post(crate::aggregation::create_profile_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/preview",
            post(crate::aggregation::preview_profile_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/reorder",
            put(crate::aggregation::reorder_profiles_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}",
            patch(crate::aggregation::update_profile_handler)
                .delete(crate::aggregation::delete_profile_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/nodes",
            get(crate::aggregation::profile_nodes_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/stats",
            get(crate::aggregation::profile_stats_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/logs",
            get(crate::aggregation::profile_logs_handler)
                .delete(crate::aggregation::clear_profile_logs_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/short-links",
            delete(crate::aggregation::clear_profile_short_links_handler),
        )
        .route(
            "/api/admin/aggregation/profiles/{id}/reset-token",
            post(crate::aggregation::reset_profile_token_handler),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            admin::require_admin_auth,
        ));

    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/admin/me", get(admin::me))
        .route("/api/admin/login", post(admin::login))
        .route("/api/admin/logout", post(admin::logout))
        .merge(protected_routes)
        .fallback(admin_fallback_handler)
        .layer(axum::middleware::from_fn(admin_security_headers))
        .layer(axum::middleware::from_fn(crate::i18n::locale_middleware))
        .with_state(state)
}

#[cfg(test)]
mod tests;
