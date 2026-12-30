use super::{Failure, native, transport};
use crate::{
    app::AppState,
    db::{GuardDatabase, now_ms},
    upstream::Backend,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::Duration,
};
use url::{Host, Url};

const KEY: &str = "exchangeBackendSettings";
const TTL: i64 = 300_000;
#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    #[default]
    Auto,
    PrivatePull,
    NativePush,
    Legacy,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Config {
    mode: Mode,
    callback: String,
    encrypted: String,
    destination: String,
    #[cfg(test)]
    #[serde(skip)]
    test_force_legacy: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Update {
    #[serde(default)]
    allow_legacy: Option<bool>,
    #[serde(default)]
    mode: Option<Mode>,
    #[serde(default)]
    callback_base: String,
    credential: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    PrivatePull,
    NativePush,
    Legacy,
    Unknown,
}
#[derive(Clone)]
struct Check {
    key: String,
    transport: Transport,
    failure: Option<Failure>,
    checked: i64,
    rule: bool,
    caps: Option<native::Capabilities>,
}
#[derive(Default)]
struct Data {
    configs: HashMap<i64, Config>,
    checks: HashMap<i64, Check>,
    relay_after: HashMap<i64, i64>,
}
pub(super) struct Registry {
    inner: Mutex<Data>,
    scan: [tokio::sync::Mutex<()>; 8],
}
impl Registry {
    pub(super) fn new(db: &GuardDatabase) -> Self {
        let configs = db
            .get_app_setting(KEY)
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self {
            inner: Mutex::new(Data {
                configs,
                ..Default::default()
            }),
            scan: Default::default(),
        }
    }
    fn config(&self, b: &Backend) -> Config {
        self.inner
            .lock()
            .unwrap()
            .configs
            .get(&b.id)
            .cloned()
            .unwrap_or_default()
    }
    fn check(&self, b: &Backend) -> Option<Check> {
        self.inner
            .lock()
            .unwrap()
            .checks
            .get(&b.id)
            .filter(|v| {
                v.key == identity(b)
                    && now_ms().saturating_sub(v.checked)
                        < if v.transport == Transport::NativePush
                            || v.failure.is_some_and(|e| e.retryable)
                        {
                            30_000
                        } else {
                            TTL
                        }
            })
            .cloned()
    }
}
fn identity(b: &Backend) -> String {
    format!("{}:{}:{}:{}", b.id, b.updated_at, b.url, b.internal_url)
}
fn private_ip(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    if ip.is_loopback() {
        return true;
    }
    match ip {
        IpAddr::V4(v) => {
            v.is_private() || (v.octets()[0] == 100 && (64..128).contains(&v.octets()[1]))
        }
        IpAddr::V6(v) => v.is_unique_local(),
    }
}
fn ip(url: &Url) -> Option<IpAddr> {
    match url.host()? {
        Host::Ipv4(v) => Some(v.into()),
        Host::Ipv6(v) => Some(v.into()),
        _ => None,
    }
}
fn internal_name(url: &Url) -> bool {
    ip(url).map(private_ip).unwrap_or_else(|| {
        url.host_str()
            .is_some_and(|s| !s.contains('.') || s.ends_with(".local") || s.ends_with(".internal"))
    })
}
fn endpoint(b: &Backend) -> &str {
    if !b.internal_url.is_empty() {
        &b.internal_url
    } else {
        &b.url
    }
}
fn is_private_backend(b: &Backend) -> bool {
    b.source == "managed"
        || !b.internal_url.is_empty()
        || Url::parse(&b.url).is_ok_and(|u| internal_name(&u))
}

fn auto_transport(b: &Backend) -> Transport {
    if is_private_backend(b) {
        Transport::PrivatePull
    } else if b.url.starts_with("https://") {
        Transport::NativePush
    } else {
        Transport::Legacy
    }
}

fn can_allow_legacy(b: &Backend, checked: Option<&Check>) -> bool {
    !is_private_backend(b)
        && b.url.starts_with("https://")
        && !checked.is_some_and(|v| {
            v.transport == Transport::NativePush
                && v.failure.is_none_or(|e| {
                    e.relay_cause().is_some()
                        || e.reason == Failure::NO_EXECUTOR.reason
                        || e.reason == Failure::DISABLED.reason
                })
        })
}

fn preferred(b: &Backend, c: &Config) -> Transport {
    #[cfg(test)]
    if c.test_force_legacy {
        return Transport::Legacy;
    }
    if is_private_backend(b) {
        return Transport::PrivatePull;
    }
    if b.url.starts_with("https://") {
        if c.mode == Mode::Legacy {
            Transport::Legacy
        } else {
            Transport::NativePush
        }
    } else {
        Transport::Legacy
    }
}
fn checked_base(raw: &str) -> Option<String> {
    let u = crate::net_guard::validate_internal_url(raw).ok()?;
    let parsed = Url::parse(&u).ok()?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || parsed.path() != "/"
        || !internal_name(&parsed)
    {
        return None;
    }
    Some(u)
}
fn callback(state: &AppState, c: &Config, peer: IpAddr) -> Option<String> {
    let listen = state.exchange.listen.get()?;
    if !c.callback.is_empty() {
        return Some(c.callback.clone());
    }
    if let Ok(explicit) = std::env::var("NODE_MASK_INTERNAL_BASE_URL")
        && !explicit.trim().is_empty()
    {
        return checked_base(&explicit);
    }
    let bind = listen.ip();
    let source = if !bind.is_unspecified() {
        bind
    } else if peer.is_loopback() {
        peer
    } else {
        // Ask the kernel for the source address on the route to THIS backend. Sends no datagram.
        let sock = std::net::UdpSocket::bind(if peer.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        })
        .ok()?;
        sock.connect(SocketAddr::new(peer, 9)).ok()?;
        sock.local_addr().ok()?.ip()
    };
    if !private_ip(source) || source.is_loopback() != peer.is_loopback() {
        return None;
    }
    Some(format!("http://{}", SocketAddr::new(source, listen.port())))
}
pub fn private_base(state: &AppState, b: &Backend) -> Option<String> {
    let cfg = state.exchange.backends.config(b);
    if preferred(b, &cfg) != Transport::PrivatePull {
        return None;
    }
    let url = Url::parse(endpoint(b)).ok()?;
    if !cfg.callback.is_empty() {
        return Some(cfg.callback);
    }
    let peer = ip(&url).or_else(|| {
        (url.host_str() == Some("localhost")).then_some(IpAddr::from([127, 0, 0, 1]))
    })?;
    callback(state, &cfg, peer)
}
pub(super) struct PrivateEndpoint {
    pub client: reqwest::Client,
    pub origin: String,
    pub base: String,
    pub peer: IpAddr,
}
pub(super) async fn resolve(state: &AppState, b: &Backend) -> Result<PrivateEndpoint, Failure> {
    let origin =
        crate::net_guard::validate_internal_url(endpoint(b)).map_err(|_| Failure::UNREACHABLE)?;
    let url = Url::parse(&origin).map_err(|_| Failure::UNREACHABLE)?;
    let host = url.host_str().ok_or(Failure::UNREACHABLE)?;
    let peer = if let Some(addr) = ip(&url) {
        addr
    } else {
        let mut ips = tokio::net::lookup_host((host, url.port_or_known_default().unwrap_or(80)))
            .await
            .map_err(|_| Failure::UNREACHABLE)?
            .map(|a| a.ip())
            .collect::<Vec<_>>();
        if !ips.iter().all(|v| private_ip(*v)) {
            return Err(Failure::UNREACHABLE);
        }
        ips.sort_by_key(IpAddr::is_ipv6);
        *ips.first().ok_or(Failure::UNREACHABLE)?
    };
    if !private_ip(peer) {
        return Err(Failure::UNREACHABLE);
    }
    let cfg = state.exchange.backends.config(b);
    let base = callback(state, &cfg, peer).ok_or(Failure::UNREACHABLE)?;
    let client = if ip(&url).is_some() {
        state.exchange.http.clone()
    } else {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .resolve(host, SocketAddr::new(peer, 0))
            .build()
            .map_err(|_| Failure::UNREACHABLE)?
    };
    Ok(PrivateEndpoint {
        client,
        origin,
        peer,
        base,
    })
}

pub(super) fn credential(state: &AppState, b: &Backend) -> Result<Option<String>, Failure> {
    let c = state.exchange.backends.config(b);
    if c.encrypted.is_empty() {
        return Ok(None);
    }
    if c.destination != b.url {
        return Err(Failure::AUTH);
    }
    let plain = state.decrypt_secret(&c.encrypted);
    if plain.is_empty() {
        return Err(Failure::AUTH);
    }
    Ok(Some(plain))
}

async fn inspect(state: &AppState, b: &Backend, deep: bool) -> Check {
    let reg = &state.exchange.backends;
    let cfg = reg.config(b);
    let transport = preferred(b, &cfg);
    let mut rule = false;
    let mut caps = None;
    let result = tokio::time::timeout(Duration::from_secs(6), async {
        match transport {
            Transport::PrivatePull => {
                if deep {
                    transport::probe_private(state, b).await?;
                }
                rule = true;
            }
            Transport::NativePush => {
                let negotiated = native::discover(state, b, None).await?;
                rule = negotiated.rule_snapshot;
                caps = Some(negotiated);
            }
            _ => return Err(Failure::UNSUPPORTED),
        }
        Ok(())
    })
    .await
    .unwrap_or(Err(Failure::TIMEOUT));
    let check = Check {
        key: identity(b),
        transport,
        rule,
        caps,
        failure: result.err(),
        checked: now_ms(),
    };
    if deep || transport != Transport::PrivatePull {
        reg.inner.lock().unwrap().checks.insert(b.id, check.clone());
    }
    check
}

pub(super) fn native_candidate(state: &AppState, b: &Backend) -> bool {
    b.enabled
        && !b.drain
        && preferred(b, &state.exchange.backends.config(b)) == Transport::NativePush
}

/// Never cache a path-specific failure as an origin-wide incompatibility.
pub(super) async fn probe_v2(
    state: &AppState,
    b: &Backend,
    path: super::cascade::Trace,
) -> Result<native::Capabilities, Failure> {
    let reg = &state.exchange.backends;
    let _gate = tokio::time::timeout(
        Duration::from_millis(250),
        reg.scan[b.id as usize % reg.scan.len()].lock(),
    )
    .await
    .map_err(|_| Failure::TIMEOUT)?;
    if !native_candidate(state, b) {
        return Err(Failure::UNAVAILABLE);
    }
    if let Some(c) = reg.check(b) {
        return c
            .caps
            .filter(|c| c.version == 2)
            .ok_or(c.failure.unwrap_or(Failure::PROTOCOL));
    }
    {
        let mut data = reg.inner.lock().map_err(|_| Failure::BUSY)?;
        let now = now_ms();
        if data.relay_after.get(&b.id).is_some_and(|&t| t > now) {
            return Err(Failure::UNAVAILABLE);
        }
        data.relay_after.retain(|_, t| *t > now);
        data.relay_after.insert(b.id, now + 2000);
    }
    let caps = native::discover(state, b, Some(path)).await?;
    let check = Check {
        key: identity(b),
        transport: Transport::NativePush,
        failure: None,
        checked: now_ms(),
        rule: caps.rule_snapshot,
        caps: Some(caps.clone()),
    };
    reg.inner
        .lock()
        .map_err(|_| Failure::BUSY)?
        .checks
        .insert(b.id, check);
    Ok(caps)
}

pub(super) fn invalidate_native(state: &AppState, b: &Backend) {
    let mut data = state.exchange.backends.inner.lock().unwrap();
    if data
        .checks
        .get(&b.id)
        .is_some_and(|c| c.key == identity(b) && c.transport == Transport::NativePush)
    {
        data.checks.remove(&b.id);
    }
}

pub(super) async fn capability(
    state: &AppState,
    b: &Backend,
    rule: bool,
) -> Result<Transport, Failure> {
    let reg = &state.exchange.backends;
    let cfg = reg.config(b);
    let method = preferred(b, &cfg);
    let check = if let Some(check) = reg.check(b) {
        check
    } else if method == Transport::NativePush {
        let _lock = reg.scan[b.id as usize % reg.scan.len()].lock().await;
        if let Some(check) = reg.check(b) {
            check
        } else {
            inspect(state, b, false).await
        }
    } else {
        inspect(state, b, false).await
    };
    if let Some(e) = check.failure {
        return Err(if rule && e == Failure::UNSUPPORTED {
            Failure::RULE
        } else {
            e
        });
    }
    if rule && !check.rule {
        return Err(Failure::RULE);
    }
    if check.transport != method {
        return Err(Failure::UNSUPPORTED);
    }
    Ok(method)
}

pub async fn refresh(state: &AppState) {
    for b in state.pool.backends() {
        if !b.enabled || b.drain || state.exchange.backends.check(&b).is_some() {
            continue;
        }
        let reg = &state.exchange.backends;
        if let Ok(_lock) = reg.scan[b.id as usize % reg.scan.len()].try_lock() {
            inspect(state, &b, true).await;
        }
    }
}
async fn list(State(s): State<AppState>) -> Json<Value> {
    let r = &s.exchange.backends;
    let items = s.pool.backends().iter().map(|b| {
        let c = r.config(b);
        let checked = r.check(b);
        let transport = checked.as_ref().map(|v| v.transport).unwrap_or(Transport::Unknown);
        let auto_tr = auto_transport(b);
        let allow_legacy = !is_private_backend(b) && b.url.starts_with("https://") && c.mode == Mode::Legacy;
        let can_legacy = {
            let guard = r.inner.lock().unwrap();
            can_allow_legacy(b, guard.checks.get(&b.id).filter(|v| v.key == identity(b)))
        };
        let effective_mode = if allow_legacy { Mode::Legacy } else { Mode::Auto };
        let caps=checked.as_ref().and_then(|v|v.caps.as_ref());
        let ok = checked.as_ref().is_some_and(|v| v.failure.is_none());
        json!({
            "id": b.id, "mode": effective_mode, "autoTransport": auto_tr,
            "allowLegacy": allow_legacy, "canAllowLegacy": can_legacy,
            "callbackBase": c.callback,
            "hasCredential": !c.encrypted.is_empty() && b.url == c.destination,
            "version":caps.map(|c|c.version),"targets":caps.map(|c|c.targets.as_slice()).unwrap_or_default(),
            "features":caps.map(|c|c.features.as_slice()).unwrap_or_default(),"protocols":caps.map(|c|c.protocols.as_slice()).unwrap_or_default(),"maxBytes":caps.map(|c|c.max_bytes),
            "transport": transport, "mask": ok,
            "ruleSnapshot": ok && checked.as_ref().is_some_and(|v| v.rule),
            "reason": checked.as_ref().and_then(|v| v.failure).map(|e| e.reason).unwrap_or_default(),
            "checkedAt": checked.map(|v| v.checked)
        })
    }).collect::<Vec<_>>();
    Json(json!({"items":items}))
}
async fn update(
    State(s): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Update>,
) -> Result<Json<Value>, Failure> {
    let b = s.pool.backend_by_id(id).ok_or(Failure::INVALID)?;
    if matches!(body.mode, Some(Mode::PrivatePull | Mode::NativePush)) {
        return Err(Failure::INVALID);
    }
    if let (Some(allow), Some(mode)) = (body.allow_legacy, body.mode)
        && ((allow && mode == Mode::Auto) || (!allow && mode == Mode::Legacy))
    {
        return Err(Failure::INVALID);
    }
    let want_legacy = body.allow_legacy.unwrap_or(body.mode == Some(Mode::Legacy));
    let private_backend = is_private_backend(&b);
    let _scan = s.exchange.backends.scan[id as usize % 8].lock().await;
    let mut data = s
        .exchange
        .backends
        .inner
        .lock()
        .map_err(|_| Failure::BUSY)?;
    if want_legacy {
        let checked = data.checks.get(&id).filter(|v| v.key == identity(&b));
        if !can_allow_legacy(&b, checked) {
            return Err(Failure::INVALID);
        }
    }
    let trimmed_callback = body.callback_base.trim();
    let callback = if trimmed_callback.is_empty() {
        String::new()
    } else {
        if !private_backend {
            return Err(Failure::INVALID);
        }
        checked_base(trimmed_callback).ok_or(Failure::INVALID)?
    };
    let mut configs = data.configs.clone();
    let c = configs.entry(id).or_default();
    c.mode = if want_legacy {
        Mode::Legacy
    } else {
        Mode::Auto
    };
    c.callback = if private_backend {
        callback
    } else {
        String::new()
    };
    if let Some(key) = body.credential {
        if key.len() > 512
            || !key.bytes().all(|b| b.is_ascii_graphic())
            || (!key.is_empty()
                && (!b.url.starts_with("https://") || private_backend || want_legacy))
        {
            return Err(Failure::INVALID);
        }
        c.destination = b.url.clone();
        c.encrypted = if key.is_empty() {
            String::new()
        } else {
            s.encrypt_secret(&key)
        };
    }
    if !c.encrypted.is_empty() && c.destination != b.url {
        c.encrypted.clear();
        c.destination.clear();
    }
    s.db.set_app_setting(
        KEY,
        &serde_json::to_string(&configs).map_err(|_| Failure::INVALID)?,
    )
    .map_err(|_| Failure::UNAVAILABLE)?;
    data.configs = configs;
    data.checks.remove(&id);
    data.relay_after.remove(&id);
    drop(data);
    s.cache.purge();
    crate::admin::audit(
        &s,
        None,
        "",
        "exchange.backend.update",
        &id.to_string(),
        if want_legacy {
            "allowLegacy=true"
        } else {
            "auto"
        },
    );
    Ok(Json(json!({"ok":true})))
}
async fn probe(State(s): State<AppState>, Path(id): Path<i64>) -> Result<Json<Value>, Failure> {
    let b = s.pool.backend_by_id(id).ok_or(Failure::INVALID)?;
    let _lock = s.exchange.backends.scan[id as usize % 8].lock().await;
    inspect(&s, &b, true).await;
    Ok(Json(json!({"ok":true})))
}
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/exchange/backends", get(list))
        .route("/api/admin/exchange/backends/{id}", put(update))
        .route("/api/admin/exchange/backends/{id}/probe", post(probe))
}

pub(super) fn can_execute(state: &AppState, b: &Backend) -> bool {
    let reg = &state.exchange.backends;
    preferred(b, &reg.config(b)) == Transport::PrivatePull
        && reg.check(b).is_none_or(|v| v.failure.is_none())
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RuntimeSummary {
    pub private_executors: usize,
    pub v2_relays_ready: usize,
    pub v2_relay_candidates: usize,
    pub v1_ready: bool,
    pub v2_ready: bool,
}

pub(super) fn runtime_summary(state: &AppState) -> RuntimeSummary {
    let mut private_executors = 0usize;
    let mut v2_relays_ready = 0usize;
    let mut v2_relay_candidates = 0usize;
    for b in state.pool.backends() {
        if !b.enabled || b.drain {
            continue;
        }
        if can_execute(state, &b) {
            private_executors += 1;
        }
        if native_candidate(state, &b) {
            v2_relay_candidates += 1;
            if negotiated(state, &b).is_some_and(|c| c.version == 2 && c.ready) {
                v2_relays_ready += 1;
            }
        }
    }
    RuntimeSummary {
        private_executors,
        v2_relays_ready,
        v2_relay_candidates,
        v1_ready: private_executors > 0,
        v2_ready: private_executors > 0 || v2_relays_ready > 0,
    }
}

pub(super) fn has_executor(state: &AppState) -> bool {
    state
        .pool
        .backends()
        .iter()
        .any(|b| b.enabled && !b.drain && can_execute(state, b))
}

pub fn legacy_only(state: &AppState, pinned: Option<i64>) -> bool {
    let reg = &state.exchange.backends;
    let backends = state.pool.backends();
    let mut enabled = backends
        .iter()
        .filter(|b| b.enabled && !b.drain && pinned.is_none_or(|id| b.id == id))
        .peekable();
    enabled.peek().is_some() && enabled.all(|b| preferred(b, &reg.config(b)) == Transport::Legacy)
}

#[cfg(test)]
pub(crate) async fn opt_in_legacy(state: &AppState, id: i64) {
    let _scan = state.exchange.backends.scan[id as usize % 8].lock().await;
    let mut data = state.exchange.backends.inner.lock().unwrap();
    let c = data.configs.entry(id).or_default();
    c.mode = Mode::Legacy;
    c.test_force_legacy = true;
    data.checks.remove(&id);
    data.relay_after.remove(&id);
    drop(data);
    state.cache.purge();
}

pub(super) fn negotiated(s: &AppState, b: &Backend) -> Option<native::Capabilities> {
    s.exchange.backends.check(b)?.caps
}

/// A native candidate must never be selected by the ordinary URL-forwarding pool.
/// A failed discovery (including two 404s) is not permission to disclose a source.
/// Traditional HTTPS converters can still be selected explicitly as legacy.
pub(crate) fn requires_native(s: &AppState) -> bool {
    s.pool.backends().iter().any(|b| {
        b.enabled
            && !b.drain
            && preferred(b, &s.exchange.backends.config(b)) == Transport::NativePush
    })
}
