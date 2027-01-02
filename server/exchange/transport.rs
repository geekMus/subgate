use super::{
    Failure, backends,
    planner::{self, Route},
};
use crate::{
    app::AppState,
    cache::CachedResponse,
    models::AttemptRecord,
    node_mask,
    proxy::DispatchResult,
    upstream::{Backend, SelectionContext},
};
use axum::http::HeaderMap;
use bytes::Bytes;
use std::time::{Duration, Instant};
use url::form_urlencoded;

pub struct Job<'a> {
    pub target: &'a str,
    pub query: &'a str,
    pub headers: &'a HeaderMap,
    pub sources: Option<&'a crate::proxy::aggregate_sources::Sources>,
    pub aggregate: Option<&'a [u8]>,
    pub canonical: Option<&'a crate::aggregation::ConversionSnapshot>,
    pub short_code: Option<&'a str>,
    pub ini: Option<String>,
}

pub(super) async fn read(res: reqwest::Response) -> Result<CachedResponse, Failure> {
    let status = res.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(match status {
            401 | 403 => Failure::AUTH,
            429 => Failure::BUSY,
            504 => Failure::TIMEOUT,
            500..=599 => Failure::UNAVAILABLE,
            _ => Failure::OUTPUT,
        });
    }
    let headers = res
        .headers()
        .iter()
        .filter(|(key, _)| {
            matches!(
                key.as_str(),
                "content-type" | "profile-update-interval" | "subscription-userinfo"
            )
        })
        .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_owned())))
        .collect();
    let body = crate::net_guard::read_response_bytes_limited(res, 16 * 1024 * 1024)
        .await
        .map_err(|_| Failure::OUTPUT)?;
    if body.is_empty() || body.starts_with(b"<") {
        return Err(Failure::OUTPUT);
    }
    Ok(CachedResponse {
        status,
        headers,
        body: body.into(),
    })
}

/// The private converter receives only short-lived anonymous sources. It never
/// receives the original query, client filters, real names or rule dependencies.
pub(super) async fn normalize(
    state: &AppState,
    b: &Backend,
    sources: &[String],
    budget: Duration,
) -> Result<CachedResponse, Failure> {
    let endpoint = backends::resolve(state, b).await?;
    let mut resources = state
        .exchange
        .store
        .lease(&endpoint.base, endpoint.peer, budget);
    let urls = sources
        .iter()
        .map(|s| resources.publish(Bytes::copy_from_slice(s.as_bytes())))
        .collect::<Result<Vec<_>, _>>()?;
    let query = form_urlencoded::Serializer::new(String::from(
        "target=clash&new_name=true&list=true&emoji=false&insert=false&sort=false",
    ))
    .append_pair("url", &urls.join("|"))
    .finish();
    let target = b
        .adapter()
        .build_proxy_request(&endpoint.origin, "/sub", &query, &b.token)
        .map_err(|_| Failure::UNSUPPORTED)?;
    let response = endpoint
        .client
        .get(target.url)
        .header("x-subgate-executor", "private")
        .header(
            crate::short_links::SUBGATE_DEPTH_HEADER,
            crate::short_links::MAX_SUBGATE_FORWARD_DEPTH.to_string(),
        )
        .send()
        .await
        .map_err(|_| Failure::UNAVAILABLE)?;
    let data = read(response).await?;
    if !resources.all_read() {
        return Err(Failure::UNREACHABLE);
    }
    Ok(data)
}

pub(super) async fn probe_private(state: &AppState, b: &Backend) -> Result<(), Failure> {
    let source =
        "proxies:\n  - {name: 'SG-CHECK', type: http, server: example.invalid, port: 443}\n"
            .to_owned();
    let res = normalize(state, b, &[source], Duration::from_secs(6)).await?;
    let clean = super::rules::check_output(&res.body, None)?;
    let doc: serde_yaml::Value = serde_yaml::from_slice(&clean).map_err(|_| Failure::OUTPUT)?;
    let nodes = doc["proxies"].as_sequence().ok_or(Failure::OUTPUT)?;
    if nodes.len() != 1
        || nodes[0]["name"] != "SG-CHECK"
        || nodes[0]["server"] != "example.invalid"
        || nodes[0]["type"] != "http"
        || nodes[0]["port"] != 443
    {
        return Err(Failure::OUTPUT);
    }
    Ok(())
}

pub(super) fn convert_error(e: node_mask::MaskedRequestError) -> Failure {
    match e.status {
        400 => Failure::INVALID,
        404 => Failure::new(404, "not_found", false),
        410 => Failure::new(410, "gone", false),
        413 => Failure::LARGE,
        503 => Failure::BUSY,
        _ => Failure::new(502, "mask_prepare_failed", true),
    }
}

pub(crate) async fn execute(
    state: &AppState,
    job: Job<'_>,
    ctx: &SelectionContext,
    pinned: Option<i64>,
) -> DispatchResult {
    let Ok(_permit) = state.exchange.slots.clone().try_acquire_owned() else {
        return DispatchResult::rejected(Failure::BUSY);
    };
    let routing = state.pool.routing();
    let deadline = Instant::now() + Duration::from_millis(routing.total_timeout_ms);
    match job.local(state) {
        Err(e) => return DispatchResult::rejected(e),
        Ok(true) => {
            let mut origin = super::origin::Origin::default();
            let result = tokio::time::timeout(
                deadline.saturating_duration_since(Instant::now()),
                origin.run(state, &job, None),
            )
            .await
            .unwrap_or(Err(Failure::TIMEOUT));
            match result {
                Ok(response) => {
                    return DispatchResult {
                        canonical: Some(response.body.clone()),
                        pending_mask: origin.take(),
                        failure: None,
                        response,
                        attempts: Vec::new(),
                        backend_id: None,
                        backend_name: None,
                        from_upstream: true,
                        upstream_status: None,
                        error_detail: None,
                        geo_degraded: false,
                    };
                }
                Err(e) => {
                    if let Some(mask) = origin.take() {
                        mask.finish_failure(e.reason)
                    }
                    return DispatchResult::rejected(e);
                }
            }
        }
        Ok(false) => {}
    }
    let planner::Choices {
        methods,
        mut failed,
        count,
    } = planner::candidates(state, &job, pinned, deadline).await;
    let mut origin = super::origin::Origin::default();
    let mut attempts = Vec::new();
    let mut tried = Vec::new();
    let mut eligible = methods.keys().copied().collect::<Vec<_>>();
    for _ in 0..routing.max_attempts.max(1) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            failed = Failure::TIMEOUT;
            break;
        }
        let private = eligible
            .iter()
            .copied()
            .filter(|id| methods[id].0 == Route::Private && !tried.contains(id))
            .collect::<Vec<_>>();
        let candidates = if private.is_empty() {
            &eligible
        } else {
            &private
        };
        let Some(lease) = state.pool.pick_compatible(ctx, &tried, candidates) else {
            break;
        };
        let b = lease.backend_arc();
        tried.push(b.id);
        let (mode, version, url, internal) = &methods[&b.id];
        if (*version, url, internal) != (b.updated_at, &b.url, &b.internal_url) {
            lease.finish_neutral(0);
            failed = Failure::UNAVAILABLE;
            continue;
        }
        let started = Instant::now();
        let budget = left.min(Duration::from_millis(
            b.timeout_ms.unwrap_or(routing.attempt_timeout_ms),
        ));
        let result = tokio::time::timeout(
            left,
            origin.run(state, &job, Some((&b, *mode, budget, deadline))),
        )
        .await
        .unwrap_or(Err(Failure::TIMEOUT))
        .and_then(|mut response| {
            if String::from_utf8_lossy(&response.body).contains("/__sg/f/") {
                return Err(Failure::OUTPUT);
            }
            response.headers.retain(|(_, v)| !v.contains("/__sg/"));
            Ok(response)
        });
        let ms = started.elapsed().as_millis() as u64;
        let error = result.as_ref().err().copied();
        attempts.push(AttemptRecord {
            backend_id: b.id,
            backend_name: b.name.clone(),
            status: result.as_ref().ok().map(|r| r.status),
            latency_ms: ms,
            outcome: error.map_or("success", |e| e.reason).into(),
            error: error.map(|e| e.reason.to_string()),
        });
        match result {
            Ok(response) => {
                lease.finish_success(ms);
                return DispatchResult {
                    pending_mask: origin.take(),
                    canonical: Some(response.body.clone()),
                    failure: None,
                    upstream_status: Some(response.status),
                    response,
                    attempts,
                    backend_id: Some(b.id),
                    backend_name: Some(b.name.clone()),
                    from_upstream: true,
                    error_detail: None,
                    geo_degraded: false,
                };
            }
            Err(e) => {
                if *mode == Route::Native && (e.retryable || e == Failure::AUTH) {
                    backends::invalidate_native(state, &b);
                }
                failed = e;
                let backend_fault = matches!(
                    e,
                    Failure::TIMEOUT | Failure::UNAVAILABLE | Failure::UNREACHABLE | Failure::OUTPUT
                );
                if backend_fault {
                    lease.finish_failure(ms, e.reason);
                } else {
                    lease.finish_neutral(ms);
                }
                if !e.retryable {
                    eligible.retain(|id| methods[id].0 != *mode);
                }
                if eligible.iter().any(|id| !tried.contains(id)) {
                    state.pool.mark_failover_out(b.id);
                } else {
                    break;
                }
            }
        }
    }
    if let Some(mask) = origin.take() {
        mask.finish_failure(failed.reason);
    }
    let mut rejection = DispatchResult::rejected(failed);
    rejection.error_detail = Some(format!(
        "{}; configured={count}; compatible={}; attempts={}",
        rejection.error_detail.unwrap_or_default(),
        methods.len(),
        attempts.len()
    ));
    rejection.attempts = attempts;
    rejection
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;
    use axum::http::HeaderMap;
    use serde_yaml::Value;

    #[tokio::test]
    async fn remote_rule_and_aggregate_roundtrip_uses_real_names_only_locally() {
        let mut cfg = ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        let state = AppState::new(cfg).unwrap();
        let raw=b"proxies:\n- {name: HK-01, type: socks5, server: one.example.test, port: 443}\n- {name: JP-02, type: socks5, server: two.example.test, port: 8443}\n";
        let headers = HeaderMap::new();
        let job = Job {
            target: "clash",
            query: "target=clash&new_name=true",
            headers: &headers,
            aggregate: Some(raw),
            sources: None,
            canonical: None,
            short_code: None,
            ini: Some(
                "[custom]\nruleset=Proxy,[]FINAL\ncustom_proxy_group=Proxy`select`HK`[]DIRECT\n"
                    .into(),
            ),
        };
        let mut origin = super::super::origin::Origin::default();
        let response = origin.run(&state, &job, None).await.unwrap();
        let mask = origin.take().unwrap();
        let task = super::super::v2::Submission::build(&job, &mask).unwrap();
        let wire = serde_json::to_string(&task).unwrap();
        for field in [
            "HK-01",
            "JP-02",
            "one.example.test",
            "two.example.test",
            "`HK`",
            "ruleset",
            "Proxy",
            "/__sg/f/",
        ] {
            assert!(!wire.contains(field));
        }
        let mut request: super::super::v2::Submission = serde_json::from_str(&wire).unwrap();
        request.validate().unwrap();
        let final_doc: Value = serde_yaml::from_slice(&response.body).unwrap();
        assert_eq!(final_doc["proxies"][0]["server"], "one.example.test");
        assert_eq!(final_doc["proxies"][1]["name"], "JP-02");
        assert_eq!(
            final_doc["proxy-groups"][0]["proxies"],
            serde_yaml::to_value(["HK-01", "DIRECT"]).unwrap()
        );
        assert_eq!(final_doc["rules"][0], "MATCH,Proxy");
        mask.finish_success();
    }

    #[tokio::test]
    async fn execute_records_failure_and_opens_circuit_breaker_on_502() {
        use axum::{Router, extract::Query, http::StatusCode, response::IntoResponse, routing::get};
        use std::collections::HashMap;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let mut cfg = ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        let state = AppState::new(cfg).unwrap();
        let private_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let private_addr = private_listener.local_addr().unwrap();
        let _ = state.exchange.listen.set(private_addr);
        let cb_router = crate::exchange::private_router(state.clone());
        tokio::spawn(async move {
            axum::serve(
                private_listener,
                cb_router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });

        let admin_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let admin_addr = admin_listener.local_addr().unwrap();
        let admin_app = super::backends::admin_routes().with_state(state.clone());
        tokio::spawn(async move {
            axum::serve(admin_listener, admin_app).await.unwrap();
        });

        let fail_now = Arc::new(AtomicBool::new(false));
        let fail_flag = Arc::clone(&fail_now);
        let mock_router = Router::new().route(
            "/sub",
            get(move |Query(q): Query<HashMap<String, String>>| {
                let fail_flag = Arc::clone(&fail_flag);
                async move {
                    if fail_flag.load(Ordering::SeqCst) {
                        return (StatusCode::BAD_GATEWAY, "upstream boom").into_response();
                    }
                    let cb = q.get("url").cloned().unwrap_or_default();
                    let client = reqwest::Client::builder().no_proxy().build().unwrap();
                    let body = client.get(&cb).send().await.unwrap().text().await.unwrap();
                    (StatusCode::OK, body).into_response()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, mock_router).await.unwrap();
        });

        let rec = state
            .db
            .insert_backend(
                "failing-after-probe",
                &origin,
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
        state.pool.set_routing(crate::models::RoutingSettings {
            failure_threshold: 1,
            cooldown_sec: 60,
            max_attempts: 1,
            ..crate::models::RoutingSettings::default()
        });
        let private_base = format!("http://{private_addr}");
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let update_res = http
            .put(format!("http://{admin_addr}/api/admin/exchange/backends/{}", rec.id))
            .json(&serde_json::json!({ "callbackBase": private_base }))
            .send()
            .await
            .unwrap();
        assert_eq!(update_res.status(), StatusCode::OK);
        let probe_res = http
            .post(format!(
                "http://{admin_addr}/api/admin/exchange/backends/{}/probe",
                rec.id
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(probe_res.status(), StatusCode::OK);

        // Now flip mock backend to 502 and execute a real masked job.
        fail_now.store(true, Ordering::SeqCst);
        let raw = b"proxies:\n- {name: HK-01, type: socks5, server: one.example.test, port: 443}\n";
        let headers = HeaderMap::new();
        let job = Job {
            target: "clash",
            query: "target=clash&new_name=true",
            headers: &headers,
            aggregate: Some(raw),
            sources: None,
            canonical: None,
            short_code: None,
            ini: Some(
                "[custom]\nruleset=Proxy,[]FINAL\ncustom_proxy_group=Proxy`select`HK`[]DIRECT\n"
                    .into(),
            ),
        };
        let res = execute(&state, job, &SelectionContext::default(), None).await;
        assert!(!res.from_upstream);
        assert_eq!(res.response.status, 503);
        assert_eq!(res.failure, Some(Failure::UNAVAILABLE));

        let snap = state.pool.snapshot();
        let view = snap.items.iter().find(|i| i.id == rec.id).unwrap();
        assert!(view.failures >= 1, "expected failures >= 1, got {}", view.failures);
        assert_eq!(view.circuit, "open", "expected circuit breaker to open");
    }
}
