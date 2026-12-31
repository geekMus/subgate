use super::*;

#[tokio::test]
async fn multi_backend_failover_cache_admin_apis() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};

    let hits = Arc::new(AtomicUsize::new(0));
    let healthy_ok = Arc::new(AtomicBool::new(true));
    let hits_h = Arc::clone(&hits);
    let ok_h = Arc::clone(&healthy_ok);
    let healthy_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v1.0" }))
        .route(
            "/sub",
            axum_get(move || {
                let hits = Arc::clone(&hits_h);
                let ok = Arc::clone(&ok_h);
                async move {
                    hits.fetch_add(1, AtomicOrdering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    if ok.load(AtomicOrdering::SeqCst) {
                        Response::builder()
                            .status(200)
                            .header("content-type", "text/plain")
                            .header(
                                "subscription-userinfo",
                                "upload=1; download=2; total=100; expire=1893456000",
                            )
                            .body(Body::from("proxies:\n  - name: ok\n"))
                            .unwrap()
                    } else {
                        Response::builder()
                            .status(503)
                            .body(Body::from("upstream temporarily down"))
                            .unwrap()
                    }
                }
            }),
        );
    let failing_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v0.9" }))
        .route(
            "/sub",
            axum_get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
        );

    let healthy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let healthy_addr = healthy_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(healthy_listener, healthy_router).await.unwrap();
    });
    let failing_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let failing_addr = failing_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(failing_listener, failing_router).await.unwrap();
    });

    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.db_path = ":memory:".into();
    cfg.admin_password = Some("test-admin-secret".into());
    cfg.secret_key = Some("test-master-key".into());
    cfg.dev_frontend_url = None;
    cfg.default_settings = RuntimeSettings {
        node_mask_enabled: false, // Exercise ordinary upstream retries and caching.
        rate_limit_enabled: false,
        ..RuntimeSettings::default()
    };

    let state = AppState::new(cfg).unwrap();
    let (public_base, admin_base) = spawn_dual(state).await;
    let base = admin_base;
    let client = Client::new();
    // Authenticate admin API calls with the configured admin password.
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    // A fresh instance has no default backend; add failing + healthy backends.
    let list: serde_json::Value = auth(client.get(format!("{base}/api/admin/backends")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 0);

    let create_failing = auth(client.post(format!("{base}/api/admin/backends")))
        .json(&json!({
            "name": "failing",
            "url": format!("http://{failing_addr}"),
            "token": "failing-secret-token",
            "weight": 1,
            "enabled": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_failing.status(), StatusCode::CREATED);
    let create_failing_text = create_failing.text().await.unwrap();
    assert!(!create_failing_text.contains("failing-secret-token"));
    let create_failing_json: serde_json::Value =
        serde_json::from_str(&create_failing_text).unwrap();
    let _failing_id = create_failing_json["backend"]["id"].as_i64().unwrap();
    assert_eq!(create_failing_json["backend"]["hasToken"], true);

    let create_healthy = auth(client.post(format!("{base}/api/admin/backends")))
        .json(&json!({
            "name": "healthy",
            "url": format!("http://{healthy_addr}"),
            "weight": 1,
            "enabled": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_healthy.status(), StatusCode::CREATED);
    let healthy_json: serde_json::Value = create_healthy.json().await.unwrap();
    let healthy_id = healthy_json["backend"]["id"].as_i64().unwrap();

    // 1) Failover: failing backend returns 500, healthy backend serves the request.
    let sub_url = format!(
        "{public_base}/sub?target=clash&url=https%3A%2F%2Fairport.example.com%2Fsub%3Ftoken%3Dsubtest1"
    );
    let res = client.get(&sub_url).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers().get("x-subgate-attempts").unwrap(), "2");
    assert_eq!(res.headers().get("x-subgate-action").unwrap(), "allow");
    assert!(res.text().await.unwrap().contains("ok"));

    let logs: serde_json::Value = auth(client.get(format!("{base}/api/admin/logs?pageSize=5")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let latest = &logs["items"][0];
    assert_eq!(latest["backendName"], "healthy");
    assert_eq!(latest["attemptCount"], 2);
    assert_eq!(latest["failover"], true);
    assert_eq!(latest["attempts"].as_array().unwrap().len(), 2);
    assert_eq!(latest["attempts"][0]["outcome"], "http_5xx");
    assert_eq!(latest["attempts"][0]["status"], 500);
    assert_eq!(latest["attempts"][1]["outcome"], "success");

    // 2) Probe + routing update.
    let probe: serde_json::Value =
        auth(client.post(format!("{base}/api/admin/backends/{healthy_id}/probe")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(probe["ok"], true);
    assert_eq!(probe["version"], "subconverter v1.0");
    assert_eq!(probe["backend"]["online"], true);

    let routing: serde_json::Value = auth(client.put(format!("{base}/api/admin/routing")))
        .json(&json!({
            "cacheEnabled": true,
            "cacheTtlSec": 1,
            "failureThreshold": 5,
            "maxAttempts": 2
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(routing["cacheEnabled"], true);
    assert_eq!(routing["failureThreshold"], 5);

    // 3) Singleflight + cache: 6 concurrent identical requests hit upstream only once.
    hits.store(0, AtomicOrdering::SeqCst);
    let cache_url = format!(
        "{public_base}/sub?target=clash&url=https%3A%2F%2Fcache.example.com%2Fsub%3Ftoken%3Dcachetoken"
    );
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..6 {
        let c = client.clone();
        let u = cache_url.clone();
        set.spawn(async move {
            let r = c.get(&u).send().await.unwrap();
            let status = r.status().as_u16();
            let tag = r
                .headers()
                .get("x-subgate-cache")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            (status, tag, r.text().await.unwrap())
        });
    }
    let mut tags = Vec::new();
    while let Some(joined) = set.join_next().await {
        let (status, tag, body) = joined.unwrap();
        assert_eq!(status, 200);
        assert!(body.contains("ok"));
        tags.push(tag);
    }
    assert_eq!(hits.load(AtomicOrdering::SeqCst), 1, "singleflight should coalesce");
    assert!(tags.iter().any(|t| t == "coalesced" || t == "miss"), "tags: {tags:?}");

    let cached = client.get(&cache_url).send().await.unwrap();
    assert_eq!(cached.headers().get("x-subgate-cache").unwrap(), "hit");
    assert_eq!(hits.load(AtomicOrdering::SeqCst), 1);

    // 4) Stale-if-error: expire TTL, break all upstreams, still get last good response.
    tokio::time::sleep(Duration::from_millis(1150)).await;
    healthy_ok.store(false, AtomicOrdering::SeqCst);
    let stale = client.get(&cache_url).send().await.unwrap();
    assert_eq!(stale.status(), 200);
    assert_eq!(stale.headers().get("x-subgate-cache").unwrap(), "stale");
    assert!(stale.text().await.unwrap().contains("proxies"));
    healthy_ok.store(true, AtomicOrdering::SeqCst);

    // 5) Subscriptions insight, audit, metrics, config export/import.
    let subs: serde_json::Value =
        auth(client.get(format!("{base}/api/admin/subscriptions?hours=24")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert!(subs.as_array().unwrap().iter().any(|s| s["subId"] == "subtest1"));

    let audit: serde_json::Value =
        auth(client.get(format!("{base}/api/admin/audit?pageSize=50")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    let actions: Vec<&str> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["action"].as_str())
        .collect();
    assert!(actions.contains(&"backend.create"));
    assert!(actions.contains(&"routing.update"));

    let metrics = client
        .get(format!("{base}/metrics"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(metrics.contains("subgate_build_info{version=\""), "{metrics}");
    assert!(metrics.contains("subgate_uptime_seconds "), "{metrics}");
    assert!(metrics.contains("subgate_backends_total 2"));
    assert!(metrics.contains("subgate_converters_total 0"));
    assert!(metrics.contains("subgate_converters_running 0"));
    assert!(metrics.contains("subgate_failover_requests_total"));
    assert!(metrics.contains("subgate_cache_entries"));
    assert!(metrics.contains("subgate_requests_latency_ms_bucket{le=\"50\"}"));
    assert!(metrics.contains("subgate_requests_latency_ms_count"));
    assert!(metrics.contains("subgate_database_disk_bytes"));
    assert!(metrics.contains("subgate_empty_nodes_retries_total"));

    let exported: serde_json::Value = auth(client.get(format!("{base}/api/admin/config/export")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(exported["backends"].as_array().unwrap().len(), 2);
    assert!(exported["backends"][0].get("token").is_none());
    let imported: serde_json::Value = auth(client.post(format!("{base}/api/admin/config/import")))
        .json(&exported)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(imported["ok"], true);
    assert_eq!(imported["importedBackends"], 2);

    // A later invalid section must not partially apply earlier sections.
    let before_backends: serde_json::Value =
        auth(client.get(format!("{base}/api/admin/backends")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    let before_names: Vec<String> = before_backends["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap().to_string())
        .collect();
    let bad_import = json!({
        "backends": [{ "name": "should-not-apply", "url": "http://127.0.0.1:9" }],
        "settings": { "trustProxy": true, "trustedProxies": "definitely-not-an-ip" }
    });
    let bad_res = auth(client.post(format!("{base}/api/admin/config/import")))
        .json(&bad_import)
        .send()
        .await
        .unwrap();
    assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);
    let after_backends: serde_json::Value =
        auth(client.get(format!("{base}/api/admin/backends")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    let after_names: Vec<String> = after_backends["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(after_names, before_names);
}

#[tokio::test]
async fn routing_endpoints_removed_and_subconverter_backend_flow() {
    let base_a = spawn_marker_upstream("backend-a").await;
    let base_b = spawn_marker_upstream("backend-b").await;

    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_password = Some("test-admin-secret".into());
    cfg.db_path = ":memory:".into();
    cfg.dev_frontend_url = None;
    cfg.default_settings.rate_limit_enabled = false;
    cfg.default_settings.node_mask_enabled = false; // Ordinary converter adapter.
    let state = AppState::new(cfg).unwrap();
    let (public_base, admin_base) = spawn_dual(state).await;
    let client = Client::new();
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    let backends: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(
        backends["items"].as_array().unwrap().len(),
        0,
        "fresh instance must not seed a default backend"
    );

    // Capability probing and route simulation endpoints are removed.
    let probe_req = client.post(format!(
        "{admin_base}/api/admin/backends/1/capabilities/probe"
    ));
    let probe_removed = auth(probe_req).send().await.unwrap();
    assert_eq!(probe_removed.status(), StatusCode::NOT_FOUND);
    let simulate_req = client
        .post(format!("{admin_base}/api/admin/routing/simulate"))
        .json(&json!({ "target": "clash" }));
    let simulate_removed = auth(simulate_req).send().await.unwrap();
    assert_eq!(simulate_removed.status(), StatusCode::NOT_FOUND);
    for path in [
        "/api/admin/backends/1/action",
        "/api/admin/backends/action",
        "/api/admin/backend/action",
    ] {
        let removed = auth(
            client
                .post(format!("{admin_base}{path}"))
                .json(&json!({ "action": "readconf" })),
        )
        .send()
        .await
        .unwrap();
        assert!(
            matches!(
                removed.status(),
                StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
            ),
            "{path} should be removed, got {}",
            removed.status()
        );
    }

    // Legacy engine/capabilities fields are ignored; backends are plain subconverter nodes.
    let create_a = auth(client.post(format!("{admin_base}/api/admin/backends")))
        .json(&json!({
            "name": "backend-a",
            "url": base_a,
            "engine": "subconverter",
            "weight": 1,
            "enabled": true
        }))
        .send().await.unwrap();
    assert_eq!(create_a.status(), StatusCode::CREATED);
    let create_a_json: serde_json::Value = create_a.json().await.unwrap();
    assert!(create_a_json["backend"].get("engine").is_none());
    assert!(create_a_json["backend"].get("capabilities").is_none());

    let create_b = auth(client.post(format!("{admin_base}/api/admin/backends")))
        .json(&json!({
            "name": "backend-b",
            "url": base_b,
            "weight": 1,
            "enabled": true
        }))
        .send().await.unwrap();
    assert_eq!(create_b.status(), StatusCode::CREATED);

    // Legacy routing rules / capability filter fields are ignored and not persisted.
    let routing_saved: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/routing")))
        .json(&json!({
            "cacheEnabled": false,
            "capabilityFilterEnabled": true,
            "rules": [{
                "id": "rename-rule",
                "name": "legacy rule",
                "enabled": true,
                "match": { "targets": ["clash"] },
                "action": { "requireTarget": true }
            }]
        }))
        .send().await.unwrap().json().await.unwrap();
    assert!(routing_saved.get("capabilityFilterEnabled").is_none());
    assert!(routing_saved.get("rules").is_none());

    let proxied = client
        .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&rename=true&cb=route1"))
        .send().await.unwrap();
    assert_eq!(proxied.status(), StatusCode::OK);
    let proxied_text = proxied.text().await.unwrap();
    assert!(proxied_text.contains("backend-"), "unexpected body: {proxied_text}");

    let logs: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/logs?pageSize=10")))
        .send().await.unwrap().json().await.unwrap();
    let log = logs["items"].as_array().unwrap().first().expect("log entry");
    assert!(log.get("routeRule").is_none());
    assert!(log.get("routeReason").is_none());
    assert!(["backend-a", "backend-b"].contains(&log["backendName"].as_str().unwrap_or("")));
}

#[tokio::test]
async fn subgate_can_chain_as_backend_with_bounded_cycle_guard() {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use axum::Router;
    use axum::extract::Query;
    use axum::http::HeaderMap;
    use axum::routing::get as axum_get;
    use tokio::net::TcpListener;

    let mock_body = "proxies:\n  - name: chained-node\n    type: vless\n    server: chain.example.com\n    port: 443\n";
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let seen = std::sync::Arc::new(std::sync::Mutex::new((
        String::new(),
        String::new(),
        String::new(),
    )));
    let calls_route = std::sync::Arc::clone(&calls);
    let seen_route = std::sync::Arc::clone(&seen);
    let upstream_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
        .route(
            "/sub",
            axum_get(
                move |Query(query): Query<HashMap<String, String>>, headers: HeaderMap| {
                    let calls = std::sync::Arc::clone(&calls_route);
                    let seen = std::sync::Arc::clone(&seen_route);
                    async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        *seen.lock().unwrap() = (
                            query.get("target").cloned().unwrap_or_default(),
                            headers
                                .get("x-subgate-hop")
                                .and_then(|value| value.to_str().ok())
                                .unwrap_or("")
                                .to_string(),
                            headers
                                .get("x-subgate-depth")
                                .and_then(|value| value.to_str().ok())
                                .unwrap_or("")
                                .to_string(),
                        );
                        Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", "text/yaml; charset=utf-8")
                            .header(
                                "subscription-userinfo",
                                "upload=1; download=2; total=3; expire=1893456000",
                            )
                            .body(Body::from(mock_body))
                            .unwrap()
                    }
                },
            ),
        );
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(upstream_listener, upstream_router).await.unwrap();
    });

    let make_state = |backend_url: Option<&str>| {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.allow_private_outbound = true;
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.dev_public_url = None;
        cfg.default_settings.rate_limit_enabled = false;
        cfg.default_settings.node_mask_enabled = false; // Test the /sub forwarding depth guard.
        cfg.default_settings.geo_mode = "off".into();
        cfg.default_settings.short_link_enabled = true;
        cfg.default_settings.short_link_create_per_minute = 20;
        let state = AppState::new(cfg).unwrap();
        if let Some(url) = backend_url {
            seed_test_backend(&state, "upstream", url, "");
        }
        state
    };

    let state_b = make_state(Some(&format!("http://{upstream_addr}")));
    let (public_b, _admin_b) = spawn_dual(state_b.clone()).await;
    let state_a = make_state(Some(&public_b));
    let (public_a, _admin_a) = spawn_dual(state_a.clone()).await;
    let client = Client::new();

    // Subgate B's /version is accepted by the normal backend probe.
    let backend = state_a.pool.backends().into_iter().next().expect("backend");
    let probe_http = state_a.http.current();
    let probe = crate::upstream::probe_backend(&probe_http, &backend)
        .await
        .expect("subgate backend probe should succeed");
    assert!(
        probe.0.to_ascii_lowercase().contains("subgate"),
        "unexpected probe version: {}",
        probe.0
    );

    let encode = |pairs: &[(&str, &str)]| {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in pairs {
            serializer.append_pair(key, value);
        }
        serializer.finish()
    };
    let source = "https://example.com/sub";
    let query = encode(&[
        ("target", "auto"),
        ("url", source),
        ("config", "https://example.com/config.ini"),
    ]);
    let chained = client
        .get(format!("{public_a}/sub?{query}"))
        .header("user-agent", "FlClash/0.8.80")
        .send()
        .await
        .unwrap();
    assert_eq!(chained.status(), StatusCode::OK);
    let body = chained.text().await.unwrap();
    assert!(body.contains("chained-node"), "{body}");
    let (seen_target, seen_hop, seen_depth) = seen.lock().unwrap().clone();
    assert_eq!(seen_target, "clash");
    assert!(seen_hop.is_empty(), "legacy hop header leaked: {seen_hop}");
    assert_eq!(seen_depth, "2");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // The legacy x-subgate-hop marker no longer blocks an upstream Subgate.
    let legacy = client
        .get(format!(
            "{public_b}/sub?{}",
            encode(&[("target", "clash"), ("url", source)])
        ))
        .header("x-subgate-hop", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(legacy.status(), StatusCode::OK);
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    // Forwarding depth is bounded before cache/singleflight work.
    let too_deep = client
        .get(format!(
            "{public_a}/sub?{}",
            encode(&[("target", "clash"), ("url", source)])
        ))
        .header("x-subgate-depth", "17")
        .send()
        .await
        .unwrap();
    assert_eq!(too_deep.status(), StatusCode::BAD_REQUEST);
    let too_deep_json: serde_json::Value = too_deep.json().await.unwrap();
    assert_eq!(too_deep_json["code"], "forward_depth_exceeded");
    assert!(too_deep_json["error"].as_str().unwrap().contains("forwarding depth"));

    // Finite nesting through this site's own short link remains allowed.
    let now = crate::db::now_ms();
    let finite_url = format!("{public_a}/d/finite12");
    state_a
        .db
        .insert_short_link(
            "finite12",
            "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub",
            "finite",
            90,
            now + 86_400_000,
            now,
        )
        .unwrap();
    let finite = client
        .get(format!(
            "{public_a}/sub?{}",
            encode(&[("target", "clash"), ("url", &finite_url)])
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(finite.status(), StatusCode::OK);
    assert!(finite.text().await.unwrap().contains("chained-node"));
    let create_finite = client
        .post(format!("{public_a}/api/public/short-links"))
        .json(&json!({
            "targetPath": format!("/sub?{}", encode(&[("target", "clash"), ("url", &finite_url)]))
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_finite.status(), StatusCode::CREATED);

    // A self-referencing short link is still rejected to avoid infinite recursion.
    let loop_url = format!("{public_a}/d/loop1234");
    let loop_query = encode(&[("target", "clash"), ("url", &loop_url)]);
    state_a
        .db
        .insert_short_link(
            "loop1234",
            &format!("/sub?{loop_query}"),
            "cycle",
            90,
            now + 86_400_000,
            now,
        )
        .unwrap();
    for (url, expected_code) in [
        (format!("{public_a}/d/loop1234"), "source_cycle_detected"),
        (
            format!(
                "{public_a}/sub?{}",
                encode(&[("target", "clash"), ("url", &loop_url)])
            ),
            "source_cycle_detected",
        ),
    ] {
        let cyclic = client.get(url).send().await.unwrap();
        assert_eq!(cyclic.status(), StatusCode::BAD_REQUEST);
        let body: serde_json::Value = cyclic.json().await.unwrap();
        assert_eq!(body["code"], expected_code);
        assert!(body["error"].as_str().unwrap().contains("Circular nesting"));
    }
    let create_cycle = client
        .post(format!("{public_a}/api/public/short-links"))
        .json(&json!({
            "targetPath": format!("/sub?{}", encode(&[("target", "clash"), ("url", &loop_url)]))
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_cycle.status(), StatusCode::BAD_REQUEST);
    let cycle_json: serde_json::Value = create_cycle.json().await.unwrap();
    assert_eq!(cycle_json["code"], "source_cycle_detected");
    assert!(cycle_json["error"].as_str().unwrap().contains("Circular nesting"));
    // Rejected cyclic requests must not have reached any backend.
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn backend_adapter_api_accepts_default_and_rejects_unknown_adapters() {
    let (_state, _public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let created: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/backends")),
    )
    .json(&json!({"name": "adapter-default", "url": "http://127.0.0.1:25560"}))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(created["backend"]["adapter"], "subconverter", "{created}");
    let created_id = created["backend"]["id"].as_i64().unwrap();
    let updated: serde_json::Value = auth(
        client.patch(format!("{admin_base}/api/admin/backends/{created_id}")),
    )
    .json(&json!({"adapter": "subconverter", "name": "adapter-renamed"}))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(updated["backend"]["adapter"], "subconverter", "{updated}");
    let bad = auth(
        client.post(format!("{admin_base}/api/admin/backends")),
    )
    .json(&json!({
        "name": "adapter-unknown",
        "url": "http://127.0.0.1:25561",
        "adapter": "unknown-kind"
    }))
    .send()
    .await
    .unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    let bad_text = bad.text().await.unwrap();
    assert!(bad_text.contains("不支持的后端适配器类型"), "{bad_text}");
}
