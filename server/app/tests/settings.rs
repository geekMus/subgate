use super::*;

#[tokio::test]
async fn network_proxy_settings_validate_persist_and_apply_immediately() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (state, _public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = listener.local_addr().unwrap();
    let proxy_task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0_u8; 512];
        loop {
            let read = stream.read(&mut chunk).await.unwrap();
            if read == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..read]);
            if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let request = String::from_utf8_lossy(&buf).to_string();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nproxied")
            .await
            .unwrap();
        request
    });

    let mut settings: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(settings["proxyMode"], "direct");

    settings["proxyMode"] = json!("proxy");
    settings["proxyUrl"] = json!("ftp://127.0.0.1:21");
    let rejected = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&settings)
    .send()
    .await
    .unwrap();
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);

    settings["proxyMode"] = json!("toggle");
    settings["proxyUrl"] = json!("");
    let rejected_mode = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&settings)
    .send()
    .await
    .unwrap();
    assert_eq!(rejected_mode.status(), StatusCode::BAD_REQUEST);

    // 空标签域名在 DNS 层必然解析失败，避免依赖具体网络环境。
    let target = url::Url::parse("http://proxy..test/").unwrap();
    assert!(state.outbound.check_resolved(&target).await.is_err());

    settings["proxyMode"] = json!("proxy");
    settings["proxyUrl"] = json!(format!("http://{proxy_addr}"));
    settings["proxyBypass"] = json!("example.com, .internal");
    let saved: serde_json::Value = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&settings)
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(saved["proxyMode"], "proxy");
    assert_eq!(saved["proxyUrl"], format!("http://{proxy_addr}/"));
    assert_eq!(saved["proxyBypass"], "example.com, .internal");
    assert!(state.outbound.check_resolved(&target).await.is_ok());

    let http = state.http.current();
    let response = http
        .get("http://proxy-target.test/probe")
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .unwrap();
    assert_eq!(response.text().await.unwrap(), "proxied");
    let request = proxy_task.await.unwrap();
    let first_line = request.lines().next().unwrap_or("");
    assert!(
        first_line.starts_with("GET http://proxy-target.test/probe"),
        "unexpected proxy request line: {first_line}"
    );

    // 系统代理模式允许留空地址，由环境变量决定出站代理
    settings["proxyMode"] = json!("system");
    settings["proxyUrl"] = json!("");
    let saved_system: serde_json::Value = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&settings)
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(saved_system["proxyMode"], "system");
    assert_eq!(saved_system["proxyUrl"], "");

    settings["proxyUrl"] = json!("http://user:pw@127.0.0.1:7890");
    settings["proxyMode"] = json!("direct");
    let saved_disabled: serde_json::Value = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&settings)
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(saved_disabled["proxyMode"], "direct");
    assert!(saved_disabled["proxyUrl"].as_str().unwrap().starts_with("http://user:"));
}

#[tokio::test]
async fn proxy_check_validates_mode_and_settings() {
    let (_state, _public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    for body in [
        json!({ "proxyMode": "toggle" }),
        json!({ "proxyMode": "proxy", "proxyUrl": "" }),
    ] {
        let response = auth(
            client.post(format!("{admin_base}/api/admin/network/proxy-check")),
        )
        .json(&body)
        .send()
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "body={body}");
    }
    let unauthorized = client
        .post(format!("{admin_base}/api/admin/network/proxy-check"))
        .json(&json!({ "proxyMode": "direct" }))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn brand_settings_persist_and_expose_in_auth_state() {
    let (state, public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let icon = "data:image/png;base64,AAAA";
    let mut settings: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    settings["brandName"] = json!("  My Panel  ");
    settings["brandIcon"] = json!(icon);
    let saved: serde_json::Value = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&settings)
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(saved["brandName"], "My Panel");
    assert_eq!(saved["brandIcon"], icon);

    let me: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/me"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["authenticated"], false);
    assert_eq!(me["brandName"], "My Panel");
    assert_eq!(me["brandIcon"], icon);

    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(public_config["brandName"], "My Panel");
    assert_eq!(public_config["brandIcon"], icon);

    let mut bad = saved;
    bad["brandIcon"] = json!("https://example.com/icon.png");
    let rejected = auth(client.put(format!("{admin_base}/api/admin/settings")))
        .json(&bad)
        .send()
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    assert_eq!(state.get_settings().brand_name, "My Panel");
}

#[tokio::test]
async fn settings_revision_conflict_rejects_stale_put() {
    let (state, _public_base, admin_base, client) = test_admin_state().await;
    let get_res = client
        .get(format!("{admin_base}/api/admin/settings"))
        .header("authorization", "Bearer test-admin-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    assert_eq!(
        get_res.headers()["x-subgate-public-port"],
        state.config.port.to_string()
    );
    let rev1 = get_res
        .headers()
        .get("x-settings-revision")
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    let mut settings: serde_json::Value = get_res.json().await.unwrap();
    settings["brandName"] = serde_json::json!("RevTest-1");

    let ok_res = client
        .put(format!("{admin_base}/api/admin/settings"))
        .header("authorization", "Bearer test-admin-secret")
        .header("x-settings-revision", &rev1)
        .json(&settings)
        .send()
        .await
        .unwrap();
    assert_eq!(ok_res.status(), StatusCode::OK);
    let rev2 = ok_res
        .headers()
        .get("x-settings-revision")
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    assert_ne!(rev1, rev2);

    // Sending the stale rev1 again must be rejected with 409 Conflict.
    settings["brandName"] = serde_json::json!("StaleOverwrite");
    let conflict_res = client
        .put(format!("{admin_base}/api/admin/settings"))
        .header("authorization", "Bearer test-admin-secret")
        .header("x-settings-revision", &rev1)
        .json(&settings)
        .send()
        .await
        .unwrap();
    assert_eq!(conflict_res.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn log_batch_writer_commits_concurrent_burst() {
    let db = Arc::new(GuardDatabase::open(":memory:").unwrap());
    let writer = LogBatchWriter::spawn(Arc::clone(&db));
    let now = crate::db::now_ms();
    let mut tasks = tokio::task::JoinSet::new();
    for i in 0..50_i64 {
        let w = writer.clone();
        let d = Arc::clone(&db);
        tasks.spawn(async move {
            let prepared = d.prepare_log(crate::models::NewRequestLog {
                ts: now + i,
                client_ip: format!("198.51.100.{}", (i % 50) + 1),
                user_agent: "burst-test".into(),
                method: "GET".into(),
                path: "/sub".into(),
                query_raw: String::new(),
                request_url: format!("https://gw.example.com/burst/{i}"),
                target: "clash".into(),
                config_url: String::new(),
                sub_urls: Vec::new(),
                sub_domains: Vec::new(),
                sub_ids: Vec::new(),
                status_code: 200,
                upstream_status: Some(200),
                latency_ms: i as u64,
                response_bytes: 128,
                action: crate::models::RequestAction::Allow,
                matched_rule_id: None,
                matched_rule_type: None,
                matched_rule_value: None,
                error_message: None,
                userinfo: None,
                response_kind: None,
                node_count: None,
                backend_id: None,
                backend_name: None,
                attempt_count: 1,
                failover: false,
                attempts: Vec::new(),
                cache_status: None,
                short_code: None,
                resolved_url: None,
            });
            w.write(prepared).await.expect("batch write ok")
        });
    }
    let mut ids = std::collections::HashSet::new();
    while let Some(joined) = tasks.join_next().await {
        let rec = joined.unwrap();
        assert!(ids.insert(rec.id), "duplicate log id {}", rec.id);
    }
    assert_eq!(ids.len(), 50);
    let page = db
        .query_logs(&crate::db::LogQueryFilter {
            page: 1,
            page_size: 100,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.total, 50);
}

#[tokio::test]
async fn node_mask_defaults_on_and_saved_choice_wins_over_startup_settings() {
    let defaults = RuntimeSettings::default();
    assert!(defaults.node_mask_enabled);
    let partial: RuntimeSettings = serde_json::from_value(json!({})).unwrap();
    assert!(partial.node_mask_enabled);
    let (state, _, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let endpoint = format!("{admin_base}/api/admin/settings");
    let mut settings: serde_json::Value = auth(client.get(&endpoint))
        .send().await.unwrap().error_for_status().unwrap()
        .json().await.unwrap();
    let initial = !matches!(
        std::env::var("NODE_MASK_ENABLED").unwrap_or_default().trim().to_ascii_lowercase().as_str(),
        "0" | "false" | "off" | "no"
    );
    assert_eq!(settings["nodeMaskEnabled"], initial);
    for enabled in [false, true] {
        settings["nodeMaskEnabled"] = json!(enabled);
        let saved: serde_json::Value = auth(client.put(&endpoint)).json(&settings)
            .send().await.unwrap().error_for_status().unwrap()
            .json().await.unwrap();
        assert_eq!(saved["nodeMaskEnabled"], enabled);
        let status: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/node-mask/status")))
            .send().await.unwrap().error_for_status().unwrap()
            .json().await.unwrap();
        assert_eq!(status["enabled"], enabled);
        let on_restart = RuntimeSettings { node_mask_enabled: !enabled, ..Default::default() };
        assert_eq!(state.db.load_settings(&on_restart).node_mask_enabled, enabled);
    }
}
