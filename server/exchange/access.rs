//! Native exchange policy and credentials. Admin routes are merged before require_admin_auth.
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::extract::{Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::Failure;
use crate::app::AppState;
use crate::auth::sha256_hex;
use crate::db::{GuardDatabase, now_ms};

const MODE_KEY: &str = "exchangeMode";
const ANONYMOUS_RPM: u32 = 30;
const MAX_RPM: u32 = 10_000;
const WINDOW: Duration = Duration::from_secs(60);
const MAX_BUCKETS: usize = 8192;
const CONCURRENCY_PER_LANE: usize = 8;

struct Buckets {
    hits: HashMap<String, VecDeque<Instant>>,
    sweep: Instant,
}

impl Buckets {
    fn admit(&mut self, key: String, rpm: u32, now: Instant) -> bool {
        if now >= self.sweep {
            self.hits
                .retain(|_, hits| hits.back().is_some_and(|&t| now.duration_since(t) < WINDOW));
            self.sweep = now + Duration::from_secs(5);
        }
        if self.hits.len() >= MAX_BUCKETS && !self.hits.contains_key(&key) {
            return false;
        }
        let hits = self.hits.entry(key).or_default();
        while hits
            .front()
            .is_some_and(|&t| now.duration_since(t) >= WINDOW)
        {
            hits.pop_front();
        }
        if hits.len() >= rpm as usize {
            return false;
        }
        hits.push_back(now);
        true
    }
}

// Neither IP churn nor anonymous in-flight work can consume credential capacity.
struct Lane {
    slots: Arc<Semaphore>,
    buckets: Mutex<Buckets>,
}

impl Lane {
    fn new() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(CONCURRENCY_PER_LANE)),
            buckets: Mutex::new(Buckets {
                hits: HashMap::new(),
                sweep: Instant::now(),
            }),
        }
    }

    fn acquire(&self, key: String, rpm: u32) -> Result<OwnedSemaphorePermit, Failure> {
        let permit = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Failure::BUSY)?;
        let mut buckets = self.buckets.lock().map_err(|_| Failure::UNAVAILABLE)?;
        if !buckets.admit(key, rpm, Instant::now()) {
            return Err(Failure::new(429, "rate_limited", true));
        }
        Ok(permit)
    }
}

fn denied() -> Failure {
    Failure::new(403, "access_denied", false)
}

fn valid_mode(mode: &str) -> bool {
    matches!(mode, "public" | "credential" | "disabled")
}

pub struct Access {
    mode: RwLock<Option<String>>,
    anonymous: Lane,
    authenticated: Lane,
}

impl Access {
    pub fn new(db: &GuardDatabase) -> Self {
        let mode = db.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS exchange_credentials (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    digest TEXT NOT NULL UNIQUE,
                    enabled INTEGER NOT NULL DEFAULT 1,
                    expires_at INTEGER,
                    rpm INTEGER NOT NULL,
                    last_used_at INTEGER,
                    created_at INTEGER NOT NULL
                );",
            )?;
            // Only seed once. Reopening the master switch must not expose a previously closed site.
            tx.execute(
                "INSERT INTO settings (key, value, updated_at)
                 VALUES (?1, CASE WHEN COALESCE((SELECT value FROM settings WHERE key = 'publicConvertEnabled'), 'true') = 'true'
                              THEN 'public' ELSE 'disabled' END, ?2)
                 ON CONFLICT(key) DO NOTHING",
                params![MODE_KEY, now_ms()],
            )?;
            let mode: String = tx.query_row(
                "SELECT value FROM settings WHERE key = ?1", [MODE_KEY], |r| r.get(0),
            )?;
            tx.commit()?;
            Ok(mode)
        }).ok().filter(|m| valid_mode(m));
        Self {
            mode: RwLock::new(mode),
            anonymous: Lane::new(),
            authenticated: Lane::new(),
        }
    }

    pub fn mode(&self) -> String {
        self.mode
            .read()
            .ok()
            .and_then(|m| m.clone())
            .unwrap_or_else(|| "disabled".into())
    }

    pub fn authorize(
        &self,
        state: &AppState,
        headers: &HeaderMap,
        ip: &str,
    ) -> Result<impl Send + use<>, Failure> {
        let mode = self.mode.read().map_err(|_| Failure::UNAVAILABLE)?;
        let mode = mode.as_deref().ok_or(Failure::UNAVAILABLE)?;
        if !state.get_settings().public_convert_enabled || mode == "disabled" {
            return Err(Failure::DISABLED);
        }
        let mut values = headers.get_all(header::AUTHORIZATION).into_iter();
        let Some(value) = values.next() else {
            if mode != "public" {
                return Err(Failure::new(401, "credential_required", false));
            }
            return self
                .anonymous
                .acquire(crate::ip::normalize_ip(ip), ANONYMOUS_RPM);
        };
        // Explicit credentials must never fall back to the anonymous lane, even in public mode.
        let (scheme, token) = value
            .to_str()
            .ok()
            .and_then(|raw| raw.split_once(' '))
            .ok_or_else(denied)?;
        let token = token.trim_start_matches(' ');
        if values.next().is_some()
            || !scheme.eq_ignore_ascii_case("bearer")
            || !token.starts_with("sgx_")
            || token.len() != 68
        {
            return Err(denied());
        }
        let digest = sha256_hex(token);
        let (id, rpm): (i64, u32) = state
            .db
            .with_read_conn(|conn| {
                conn.query_row(
                    "SELECT id, rpm FROM exchange_credentials WHERE digest = ?1 AND enabled = 1
                     AND (expires_at IS NULL OR expires_at > ?2)",
                    params![digest, now_ms()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
            })
            .map_err(|_| Failure::UNAVAILABLE)?
            .ok_or_else(denied)?;
        let permit = self
            .authenticated
            .acquire(id.to_string(), rpm.min(MAX_RPM))?;
        // Recheck under the writer lock so a concurrent disable/revoke cannot be missed.
        let changed = state
            .db
            .with_conn(|conn| {
                conn.execute(
                    "UPDATE exchange_credentials SET last_used_at = ?1 WHERE id = ?2 AND digest = ?3
                     AND enabled = 1 AND (expires_at IS NULL OR expires_at > ?1)",
                    params![now_ms(), id, digest],
                )
            })
            .map_err(|_| Failure::UNAVAILABLE)?;
        if changed != 1 {
            return Err(denied());
        }
        Ok(permit)
    }
}

pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/exchange", get(list).put(set_mode))
        .route("/api/admin/exchange/credentials", post(create))
        .route(
            "/api/admin/exchange/credentials/{id}",
            put(toggle).delete(revoke),
        )
}

fn error(status: StatusCode, code: &'static str) -> Response {
    (status, Json(json!({"error": code, "code": code}))).into_response()
}

fn db_error() -> Response {
    error(StatusCode::SERVICE_UNAVAILABLE, "backend_unavailable")
}

fn ok() -> Response {
    Json(json!({"ok": true})).into_response()
}

async fn list(State(state): State<AppState>) -> Response {
    let credentials = state.db.with_read_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, name, enabled, expires_at, rpm, last_used_at, created_at
             FROM exchange_credentials ORDER BY id DESC",
        )?;
        stmt.query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?,
                "enabled": r.get::<_, bool>(2)?, "expiresAt": r.get::<_, Option<i64>>(3)?,
                "rpm": r.get::<_, u32>(4)?, "lastUsedAt": r.get::<_, Option<i64>>(5)?,
                "createdAt": r.get::<_, i64>(6)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<Value>>>()
    });
    match credentials {
        Ok(credentials) => {
            let summary = super::backends::runtime_summary(&state);
            let private_listen = state.exchange.listen.get().map(|addr| addr.to_string());
            let runtime = json!({
                "privateExecutors": summary.private_executors,
                "relaysReady": summary.relays_ready,
                "relayCandidates": summary.relay_candidates,
                "ready": summary.ready,
                "privateListen": private_listen,
                "insertLoaded": state.exchange.insert.is_some(),
                "maxHops": super::cascade::MAX_HOPS,
                "maxBytes": super::native::LIMIT,
                "maxSourceBytes": super::native::MAX_SOURCE_BYTES,
                "maxSources": super::native::MAX_SOURCES,
                "maxNodes": super::native::MAX_NODES,
                "anonymousRpm": ANONYMOUS_RPM,
                "concurrencyPerLane": CONCURRENCY_PER_LANE,
                "targets": super::formats::TARGETS,
                "protocols": super::native::V2_PROTOCOLS,
                "features": super::formats::FEATURES,
            });
            Json(json!({
                "mode": state.exchange.access.mode(),
                "credentials": credentials,
                "runtime": runtime,
            }))
            .into_response()
        }
        Err(_) => db_error(),
    }
}

#[derive(Deserialize)]
struct ModeInput {
    mode: String,
}

async fn set_mode(
    State(state): State<AppState>,
    body: Result<Json<ModeInput>, JsonRejection>,
) -> Response {
    let Ok(Json(ModeInput { mode })) = body else {
        return error(StatusCode::BAD_REQUEST, "invalid_mode");
    };
    if !valid_mode(&mode) {
        return error(StatusCode::BAD_REQUEST, "invalid_mode");
    }
    let Ok(mut current) = state.exchange.access.mode.write() else {
        return db_error();
    };
    if current.is_none() || state.db.set_app_setting(MODE_KEY, &mode).is_err() {
        return db_error();
    }
    crate::admin::audit(&state, None, "", "exchange.mode", &mode, "");
    *current = Some(mode);
    ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateInput {
    name: String,
    expires_at: Option<i64>,
    rpm: u32,
}

async fn create(
    State(state): State<AppState>,
    body: Result<Json<CreateInput>, JsonRejection>,
) -> Response {
    let Ok(Json(input)) = body else {
        return error(StatusCode::BAD_REQUEST, "invalid_credential");
    };
    let now = now_ms();
    let name = input.name.trim();
    if name.is_empty()
        || name.chars().count() > 64
        || name.chars().any(char::is_control)
        || !(1..=MAX_RPM).contains(&input.rpm)
        || input.expires_at.is_some_and(|ts| ts <= now)
    {
        return error(StatusCode::BAD_REQUEST, "invalid_credential");
    }
    let token = format!("sgx_{}", hex::encode(rand::random::<[u8; 32]>()));
    let result = state.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO exchange_credentials (name, digest, expires_at, rpm, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![name, sha256_hex(&token), input.expires_at, input.rpm, now],
        )?;
        Ok(conn.last_insert_rowid())
    });
    let Ok(id) = result else { return db_error() };
    crate::admin::audit(
        &state,
        None,
        "",
        "exchange.credential.create",
        &format!("#{id}"),
        "",
    );
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"token": token})),
    )
        .into_response()
}

#[derive(Deserialize)]
struct ToggleInput {
    enabled: bool,
}

async fn toggle(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    body: Result<Json<ToggleInput>, JsonRejection>,
) -> Response {
    let Ok(Json(input)) = body else {
        return error(StatusCode::BAD_REQUEST, "invalid_credential");
    };
    mutate(&state, id, Some(input.enabled))
}

async fn revoke(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    mutate(&state, id, None)
}

fn mutate(state: &AppState, id: i64, enabled: Option<bool>) -> Response {
    let result = state.db.with_conn(|conn| match enabled {
        Some(value) => conn.execute(
            "UPDATE exchange_credentials SET enabled = ?1 WHERE id = ?2",
            params![value, id],
        ),
        None => conn.execute("DELETE FROM exchange_credentials WHERE id = ?1", [id]),
    });
    match result {
        Ok(0) => error(StatusCode::NOT_FOUND, "credential_not_found"),
        Ok(_) => {
            let action = match enabled {
                Some(true) => "exchange.credential.enable",
                Some(false) => "exchange.credential.disable",
                None => "exchange.credential.revoke",
            };
            crate::admin::audit(state, None, "", action, &format!("#{id}"), "");
            ok()
        }
        Err(_) => db_error(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;

    fn state() -> AppState {
        let mut cfg = ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        cfg.docker_api_url.clear();
        AppState::new(cfg).unwrap()
    }

    async fn body(response: Response) -> Value {
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 65536)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn issue(state: &AppState, rpm: u32) -> HeaderMap {
        let response = create(
            State(state.clone()),
            Ok(Json(CreateInput {
                name: "private label".into(),
                expires_at: None,
                rpm,
            })),
        )
        .await;
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let value = body(response).await;
        let token = value["token"].as_str().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        headers
    }

    #[test]
    fn startup_respects_legacy_closure_and_fails_closed() {
        let db = GuardDatabase::open(":memory:").unwrap();
        db.set_app_setting("publicConvertEnabled", "false").unwrap();
        assert_eq!(Access::new(&db).mode(), "disabled");
        db.set_app_setting("publicConvertEnabled", "true").unwrap();
        assert_eq!(Access::new(&db).mode(), "disabled");
        db.set_app_setting(MODE_KEY, "invalid").unwrap();
        assert_eq!(Access::new(&db).mode(), "disabled");
        db.with_conn(|conn| conn.execute_batch("DROP TABLE settings"))
            .unwrap();
        assert_eq!(Access::new(&db).mode(), "disabled");
    }

    #[tokio::test]
    async fn master_switch_mode_and_header_are_all_enforced() {
        let state = state();
        let access = &state.exchange.access;
        let empty = HeaderMap::new();
        let mut headers = issue(&state, 10).await;
        let allowed = |headers: &HeaderMap| access.authorize(&state, headers, "192.0.2.1").is_ok();
        assert_eq!(access.mode(), "public");
        assert!(allowed(&empty));
        let mut bad = HeaderMap::new();
        bad.insert(header::AUTHORIZATION, "Bearer invalid".parse().unwrap());
        assert!(!allowed(&bad));
        for mode in ["credential", "disabled", "public"] {
            let response = set_mode(
                State(state.clone()),
                Ok(Json(ModeInput { mode: mode.into() })),
            )
            .await;
            assert_eq!(body(response).await, json!({"ok": true}));
            assert_eq!(Access::new(&state.db).mode(), mode);
            assert_eq!(allowed(&empty), mode == "public");
            assert_eq!(allowed(&headers), mode != "disabled");
        }
        headers.append(header::AUTHORIZATION, "Bearer invalid".parse().unwrap());
        assert!(!allowed(&headers));
        let mut settings = (*state.get_settings()).clone();
        settings.public_convert_enabled = false;
        state.set_settings(settings);
        assert_eq!(
            access.authorize(&state, &empty, "192.0.2.1").err(),
            Some(Failure::DISABLED)
        );
        assert!(!allowed(&issue(&state, 1).await));
    }

    #[tokio::test]
    async fn credential_lifecycle_does_not_disclose_secrets() {
        let state = state();
        let headers = issue(&state, 10).await;
        let token = headers[header::AUTHORIZATION]
            .to_str()
            .unwrap()
            .strip_prefix("Bearer ")
            .unwrap();
        let digest = state
            .db
            .with_read_conn(|conn| {
                conn.query_row("SELECT digest FROM exchange_credentials", [], |r| {
                    r.get::<_, String>(0)
                })
            })
            .unwrap();
        assert!(digest == sha256_hex(token));
        let allowed = || {
            state
                .exchange
                .access
                .authorize(&state, &headers, "192.0.2.1")
                .is_ok()
        };
        let before = body(list(State(state.clone())).await).await;
        let runtime = &before["runtime"];
        assert_eq!(runtime["maxHops"], super::super::cascade::MAX_HOPS);
        assert_eq!(runtime["maxBytes"], super::super::native::LIMIT);
        assert_eq!(runtime["anonymousRpm"], ANONYMOUS_RPM);
        assert_eq!(runtime["concurrencyPerLane"], CONCURRENCY_PER_LANE);
        assert_eq!(runtime["privateExecutors"], 0);
        assert_eq!(runtime["relaysReady"], 0);
        assert_eq!(runtime["relayCandidates"], 0);
        assert_eq!(runtime["ready"], false);
        assert_eq!(runtime["targets"], json!(super::super::formats::TARGETS));
        for removed in [
            "protocolVersion",
            "v1Ready",
            "v2Ready",
            "v2RelaysReady",
            "v2RelayCandidates",
            "v1Targets",
            "v2Targets",
        ] {
            assert!(runtime.get(removed).is_none());
        }
        assert!(
            runtime["protocols"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        );
        assert!(
            runtime["features"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        );
        assert!(runtime["privateListen"].is_null());
        let item = &before["credentials"][0];
        let id = item["id"].as_i64().unwrap();
        assert_eq!(item.as_object().unwrap().len(), 7);
        assert!(item["lastUsedAt"].is_null());
        assert!(allowed());
        let after = body(list(State(state.clone())).await).await;
        assert!(after["credentials"][0]["lastUsedAt"].is_i64());
        assert!(!after.to_string().contains(token));
        assert!(!after.to_string().contains(&digest));
        for enabled in [false, true] {
            let response = toggle(
                State(state.clone()),
                Path(id),
                Ok(Json(ToggleInput { enabled })),
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(allowed(), enabled);
        }
        state
            .db
            .with_conn(|conn| {
                conn.execute(
                    "UPDATE exchange_credentials SET expires_at = ?1",
                    [now_ms()],
                )
            })
            .unwrap();
        assert!(!allowed());
        assert_eq!(
            revoke(State(state.clone()), Path(id)).await.status(),
            StatusCode::OK
        );
        assert_eq!(
            mutate(&state, id, Some(true)).status(),
            StatusCode::NOT_FOUND
        );
        assert!(!allowed());
        let audit = state.db.list_audit(1, 10).unwrap();
        assert_eq!(
            audit
                .items
                .iter()
                .filter(|r| r.action.starts_with("exchange."))
                .count(),
            4
        );
        let logs = serde_json::to_string(&audit.items).unwrap();
        for sensitive in [token, digest.as_str(), "private label"] {
            assert!(!logs.contains(sensitive));
        }
    }

    #[tokio::test]
    async fn limits_are_per_identity_and_per_lane_and_permits_drop() {
        let state = state();
        let access = &state.exchange.access;
        let empty = HeaderMap::new();
        let first = issue(&state, 1).await;
        let second = issue(&state, 1).await;
        let ip = "192.0.2.1";
        let held: Vec<_> = (0..CONCURRENCY_PER_LANE)
            .map(|_| access.authorize(&state, &empty, ip).unwrap())
            .collect();
        assert_eq!(
            access.authorize(&state, &empty, ip).err(),
            Some(Failure::BUSY)
        );
        assert!(access.authorize(&state, &first, ip).is_ok());
        assert_eq!(
            access.authorize(&state, &first, "192.0.2.2").err(),
            Some(Failure::new(429, "rate_limited", true))
        );
        assert!(access.authorize(&state, &second, ip).is_ok());
        drop(held);
        for _ in CONCURRENCY_PER_LANE..ANONYMOUS_RPM as usize {
            assert!(access.authorize(&state, &empty, ip).is_ok());
        }
        assert!(
            access
                .authorize(&state, &empty, "::ffff:192.0.2.1")
                .is_err()
        );
        assert!(access.authorize(&state, &empty, "192.0.2.2").is_ok());
    }

    #[test]
    fn rejected_hits_do_not_extend_the_rolling_window() {
        let now = Instant::now();
        let mut buckets = Buckets {
            hits: HashMap::new(),
            sweep: now,
        };
        assert!(buckets.admit("a".into(), 1, now));
        assert!(!buckets.admit("a".into(), 1, now + Duration::from_secs(59)));
        assert!(buckets.admit("a".into(), 1, now + WINDOW));
    }
}
