use super::*;

#[tokio::test]
async fn aggregation_source_profile_and_public_link_flow() {
    use axum::response::IntoResponse;

    let (state, public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let body_text = format!(
        "proxies:\n  - {{name: '香港 01', type: ss, server: hk.example.com, port: 8388, cipher: aes-128-gcm, pass{}: secret}}\n  - {{name: '日本 东京', type: ss, server: jp.example.com, port: 8388, cipher: aes-128-gcm, pass{}: secret2}}\n  - {{name: '剩余流量：100GB', type: ss, server: info.example.com, port: 1, cipher: aes-128-gcm, pass{}: x}}\n",
        "word", "word", "word"
    );
    let upstream_router = Router::new().route(
        "/sub",
        axum_get(move || {
            let body = body_text.clone();
            async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/yaml; charset=utf-8")
                    .header(
                        "subscription-userinfo",
                        "upload=100; download=200; total=1000; expire=1798761600",
                    )
                    .body(Body::from(body))
                    .unwrap()
                    .into_response()
            }
        }),
    );
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(upstream_listener, upstream_router).await.unwrap();
    });

    // Unauthenticated admin API must be rejected.
    let unauth = client
        .get(format!("{admin_base}/api/admin/aggregation/sources"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let created_source: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/aggregation/sources")),
    )
    .json(&json!({
        "name": "E2E 机场",
        "url": format!("http://{upstream_addr}/sub?token=source-secret"),
        "note": "测试订阅源"
    }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let source_id = created_source["id"].as_i64().unwrap();
    assert_eq!(created_source["lastStatus"], "ok", "{created_source}");
    assert_eq!(created_source["nodeCount"], 3);
    assert_eq!(created_source["total"], 1000);
    assert_eq!(created_source["download"], 200);
    assert_eq!(created_source["refreshIntervalMinutes"], 0);

    // 订阅源列表返回默认刷新间隔；每源可单独设置分钟间隔并校验下限。
    let listed_sources: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/sources")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(listed_sources["defaultRefreshIntervalMinutes"], 360);
    assert_eq!(listed_sources["items"][0]["refreshIntervalMinutes"], 0);
    let updated_source: serde_json::Value = auth(
        client.patch(format!("{admin_base}/api/admin/aggregation/sources/{source_id}")),
    )
    .json(&json!({ "refreshIntervalMinutes": 1 }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(updated_source["refreshIntervalMinutes"], 1);
    let bad_interval = auth(
        client.patch(format!("{admin_base}/api/admin/aggregation/sources/{source_id}")),
    )
    .json(&json!({ "refreshIntervalMinutes": -1 }))
    .send()
    .await
    .unwrap();
    assert_eq!(bad_interval.status(), StatusCode::BAD_REQUEST);

    // 全局默认刷新间隔可在设置中修改并即时反映到订阅源列表。
    let mut settings: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(settings["aggDefaultRefreshMinutes"], 360);
    settings["aggDefaultRefreshMinutes"] = json!(90);
    let saved_settings: serde_json::Value = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&settings)
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(saved_settings["aggDefaultRefreshMinutes"], 90);
    let listed_after: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/sources")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(listed_after["defaultRefreshIntervalMinutes"], 90);
    settings["aggDefaultRefreshMinutes"] = json!(0);
    let clamped_settings: serde_json::Value = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&settings)
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(clamped_settings["aggDefaultRefreshMinutes"], 1);

    let created_profile: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/aggregation/profiles")),
    )
    .json(&json!({
        "name": "E2E 分组",
        "description": "端到端聚合测试",
        "sourceIds": [source_id],
        "regionGroups": true
    }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let profile_id = created_profile["id"].as_i64().unwrap();
    let token = created_profile["token"].as_str().unwrap().to_string();
    assert_eq!(created_profile["nodeCount"], 2);
    assert_eq!(created_profile["link"], format!("/agg/{token}"));
    assert_eq!(created_profile["blockBrowser"], true);

    // 默认开启禁止浏览器访问：浏览器 UA 返回 404。
    let browser_blocked = client
        .get(format!("{public_base}/agg/{token}"))
        .header(
            "user-agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(browser_blocked.status(), StatusCode::NOT_FOUND);

    // 关闭禁止浏览器访问后，浏览器返回 200 且以 inline + text/plain 直接查看，不触发下载。
    let allow_browser: serde_json::Value = auth(
        client.patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")),
    )
    .json(&json!({ "blockBrowser": false }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(allow_browser["blockBrowser"], false);

    let browser_allowed = client
        .get(format!("{public_base}/agg/{token}"))
        .header(
            "user-agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(browser_allowed.status(), StatusCode::OK);
    assert_eq!(
        browser_allowed.headers().get("content-type").unwrap().to_str().unwrap(),
        "text/plain; charset=utf-8"
    );
    let browser_cd = browser_allowed
        .headers()
        .get("content-disposition")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(browser_cd.starts_with("inline;"));

    let agg = client
        .get(format!("{public_base}/agg/{token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(agg.status(), StatusCode::OK);
    assert_eq!(
        agg.headers().get("content-type").unwrap().to_str().unwrap(),
        "text/yaml; charset=utf-8"
    );
    assert_eq!(
        agg.headers()
            .get("subscription-userinfo")
            .unwrap()
            .to_str()
            .unwrap(),
        "upload=100; download=200; total=1000; expire=1798761600"
    );
    assert!(agg.headers().get("profile-update-interval").is_some());
    let yaml = agg.text().await.unwrap();
    assert!(yaml.contains("proxies:"), "{yaml}");
    assert!(yaml.contains("香港 01"), "{yaml}");
    assert!(yaml.contains("日本 东京"), "{yaml}");
    assert!(yaml.contains("🇭🇰 香港"), "{yaml}");
    assert!(yaml.contains("🇯🇵 日本"), "{yaml}");
    assert!(!yaml.contains("剩余流量"), "{yaml}");
    assert!(!yaml.contains("/sub?token=source-secret"), "{yaml}");

    // Source nodes endpoint must return node details without leaking credentials.
    let source_nodes_resp = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/sources/{source_id}/nodes")),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(source_nodes_resp.status(), StatusCode::OK);
    let source_nodes_text = source_nodes_resp.text().await.unwrap();
    assert!(!source_nodes_text.contains("secret2"), "{source_nodes_text}");
    let source_nodes: serde_json::Value = serde_json::from_str(&source_nodes_text).unwrap();
    assert_eq!(source_nodes["total"], 3);
    assert_eq!(source_nodes["infoCount"], 1);
    assert_eq!(source_nodes["supportedCount"], 3);

    // Profile preview endpoint supports prefix/dedup/sort options.
    let preview_resp: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/aggregation/profiles/preview")),
    )
    .json(&json!({
        "sourceIds": [source_id],
        "regionGroups": true,
        "prefixSourceName": true,
        "dedupNodes": true,
        "nodeSort": "name"
    }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(preview_resp["total"], 2);
    assert_eq!(preview_resp["totalRaw"], 3);
    assert_eq!(preview_resp["filteredOutCount"], 1);
    assert!(preview_resp["nodes"][0]["name"].as_str().unwrap().starts_with("[E2E 机场] "));

    // Profile nodes endpoint returns final filtered output.
    let profile_nodes: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/nodes")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(profile_nodes["total"], 2);
    assert_eq!(profile_nodes["nodes"][0]["sourceName"], "E2E 机场");

    // Subset concurrent refresh endpoint.
    let subset_refresh: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/aggregation/sources/refresh")),
    )
    .json(&json!({ "sourceIds": [source_id] }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(subset_refresh["refreshed"], 1);
    assert_eq!(subset_refresh["failed"], 0);

    // Multi-format public outputs (uri & base64).
    let uri_resp = client
        .get(format!("{public_base}/agg/{token}?format=uri"))
        .send()
        .await
        .unwrap();
    assert_eq!(uri_resp.status(), StatusCode::OK);
    assert_eq!(
        uri_resp.headers().get("content-type").unwrap().to_str().unwrap(),
        "text/plain; charset=utf-8"
    );
    let uri_body = uri_resp.text().await.unwrap();
    assert!(uri_body.starts_with("ss://"), "{uri_body}");
    assert_eq!(uri_body.lines().count(), 2);

    let b64_resp = client
        .get(format!("{public_base}/agg/{token}?format=base64"))
        .send()
        .await
        .unwrap();
    assert_eq!(b64_resp.status(), StatusCode::OK);
    assert_eq!(
        b64_resp.headers().get("content-type").unwrap().to_str().unwrap(),
        "text/plain; charset=utf-8"
    );
    assert_eq!(
        b64_resp.headers().get("vary").unwrap().to_str().unwrap(),
        "User-Agent"
    );
    let b64_body = b64_resp.text().await.unwrap();
    assert!(!b64_body.contains("ss://"), "{b64_body}");
    assert!(!b64_body.is_empty());

    // Auto-detect client via User-Agent & explicit target=singbox override.
    let ua_sb = client
        .get(format!("{public_base}/agg/{token}"))
        .header("user-agent", "sing-box/1.11.0")
        .send()
        .await
        .unwrap();
    assert_eq!(ua_sb.status(), StatusCode::OK);
    assert_eq!(
        ua_sb.headers().get("content-type").unwrap().to_str().unwrap(),
        "application/json; charset=utf-8"
    );
    let ua_sb_json: serde_json::Value = ua_sb.json().await.unwrap();
    assert!(ua_sb_json["outbounds"].is_array());

    let ua_sr = client
        .get(format!("{public_base}/agg/{token}"))
        .header("user-agent", "Shadowrocket/2100 CFNetwork")
        .send()
        .await
        .unwrap();
    assert_eq!(ua_sr.status(), StatusCode::OK);
    assert_eq!(
        ua_sr.headers().get("content-type").unwrap().to_str().unwrap(),
        "text/plain; charset=utf-8"
    );

    let target_sb = client
        .get(format!("{public_base}/agg/{token}?target=singbox"))
        .header("user-agent", "Shadowrocket/2100")
        .send()
        .await
        .unwrap();
    assert_eq!(target_sb.status(), StatusCode::OK);
    assert_eq!(
        target_sb.headers().get("content-type").unwrap().to_str().unwrap(),
        "application/json; charset=utf-8"
    );

    // Reset token invalidates the old link.
    let reset: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/reset-token")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let new_token = reset["token"].as_str().unwrap().to_string();
    assert_ne!(new_token, token);
    assert_eq!(
        client
            .get(format!("{public_base}/agg/{token}"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client
            .get(format!("{public_base}/agg/{new_token}"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // Save default rule URL on profile and verify response exposes it.
    let patched_profile: serde_json::Value = auth(
        client.patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")),
    )
    .json(&json!({ "ruleConfigUrl": "https://example.com/custom-rule.ini" }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(
        patched_profile["ruleConfigUrl"],
        "https://example.com/custom-rule.ini"
    );

    // Clear default rule URL before verifying direct /d short-link aggregation.
    let cleared_rule: serde_json::Value = auth(
        client.patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")),
    )
    .json(&json!({ "ruleConfigUrl": "" }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(cleared_rule["ruleConfigUrl"], "");

    // Create an admin short link targeting /agg/<new_token> directly and fetch via /d/<code>.
    let agg_short_resp = auth(client.post(format!("{admin_base}/api/admin/short-links")))
        .json(&json!({
            "targetPath": format!("/agg/{new_token}"),
            "note": "E2E 短链"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(agg_short_resp.status(), StatusCode::CREATED);
    let agg_short: serde_json::Value = agg_short_resp.json().await.unwrap();
    let agg_short_code = agg_short["code"].as_str().unwrap().to_string();
    let via_short = client
        .get(format!("{public_base}/d/{agg_short_code}"))
        .header("user-agent", "sing-box/1.11.0")
        .send()
        .await
        .unwrap();
    assert_eq!(via_short.status(), StatusCode::OK);
    assert_eq!(
        via_short.headers().get("content-type").unwrap().to_str().unwrap(),
        "application/json; charset=utf-8"
    );

    // Stats endpoint reports issued links (1 direct + 1 active short link) and usage totals.
    let stats_resp: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/stats")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(stats_resp["issuedLinkCount"], 2);
    assert_eq!(stats_resp["activeShortLinkCount"], 1);
    assert_eq!(stats_resp["totalShortLinkCount"], 1);
    assert!(stats_resp["totalAccessCount"].as_i64().unwrap() >= 2);
    assert!(stats_resp["uniqueIpsTotal"].as_i64().unwrap() >= 1);
    assert_eq!(stats_resp["shortLinks"][0]["code"], agg_short_code);

    // Logs endpoint records exact access entries including short-link pull.
    let logs_resp: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/logs?via=short_link")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(logs_resp["total"], 1);
    assert_eq!(logs_resp["items"][0]["via"], "short_link");
    assert_eq!(logs_resp["items"][0]["shortCode"], agg_short_code);
    assert_eq!(logs_resp["items"][0]["format"], "singbox");
    assert!(logs_resp["items"][0]["ts"].as_i64().unwrap() > 0);

    let cleared: serde_json::Value = auth(
        client.delete(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/logs")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(cleared["ok"], true);
    let logs_after: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/logs")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(logs_after["total"], 0);

    // Saving a site-local /__sg/rules/... rule URL must succeed.
    let local_rule_patch: serde_json::Value = auth(
        client.patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")),
    )
    .json(&json!({ "ruleConfigUrl": "/__sg/rules/subgate-default.ini" }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(
        local_rule_patch["ruleConfigUrl"],
        "/__sg/rules/subgate-default.ini"
    );

    // Passing ?raw=1 bypasses the saved rule and returns direct aggregation.
    assert_eq!(
        client
            .get(format!("{public_base}/agg/{new_token}?raw=1"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    // Resetting profile token disables existing short links so dead links stop counting as active.
    let reset_again: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/reset-token")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let new_token = reset_again["token"].as_str().unwrap().to_string();
    let stats_after_reset: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/stats")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(stats_after_reset["activeShortLinkCount"], 0);
    assert_eq!(stats_after_reset["totalShortLinkCount"], 1);
    assert_eq!(stats_after_reset["issuedLinkCount"], 1);

    // Bulk short-link revocation removes all issued short links for the profile.
    let revoked_all: serde_json::Value = auth(
        client.delete(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/short-links")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(revoked_all["ok"], true);
    assert_eq!(revoked_all["deleted"], 1);
    let stats_after_revoke: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/stats")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(stats_after_revoke["totalShortLinkCount"], 0);

    // Closing the public aggregation service makes every existing /agg link
    // return 404 (including OPTIONS); re-enabling restores access.
    let mut live_settings: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    live_settings["publicAggregationEnabled"] = json!(false);
    assert_eq!(
        auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&live_settings)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        client
            .get(format!("{public_base}/agg/{new_token}"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client
            .request(reqwest::Method::OPTIONS, format!("{public_base}/agg/{new_token}"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    live_settings["publicAggregationEnabled"] = json!(true);
    assert_eq!(
        auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&live_settings)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        client
            .get(format!("{public_base}/agg/{new_token}?raw=1"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // Disabling the profile hides the link.
    let disabled: serde_json::Value = auth(
        client.patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")),
    )
    .json(&json!({ "enabled": false }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(disabled["enabled"], false);
    assert_eq!(
        client
            .get(format!("{public_base}/agg/{new_token}"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );

    // Deleting the source cleans profile references; deleting profile succeeds.
    assert_eq!(
        auth(client.delete(format!("{admin_base}/api/admin/aggregation/sources/{source_id}")))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let profiles: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/profiles")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(profiles["items"][0]["sourceIds"].as_array().unwrap().len(), 0);
    assert_eq!(profiles["items"][0]["nodeCount"], 0);
    assert_eq!(
        auth(client.delete(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}")))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let _ = state;
}

#[tokio::test]
async fn agg_profile_backend_rule_conversion_ignores_bogus_public_base_url() {
    use axum::extract::Query;
    use std::sync::{Arc, Mutex};

    let (state, public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    // Configure a bogus display-only publicBaseUrl; backend conversion must never use it.
    let mut settings = (*state.get_settings()).clone();
    settings.public_base_url = "https://bogus-display-only.invalid".into();
    settings.builtin_fetch_mode = "self_hosted".into();
    state.set_settings(settings);

    let body_text = format!(
        "proxies:\n  - {{name: '香港 01', type: ss, server: hk.example.com, port: 8388, cipher: aes-128-gcm, pass{}: secret}}\n",
        "word"
    );
    let source_router = Router::new().route(
        "/sub",
        axum_get(move || {
            let body = body_text.clone();
            async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/yaml; charset=utf-8")
                    .header(
                        "subscription-userinfo",
                        "upload=10; download=20; total=100; expire=1798761600",
                    )
                    .body(Body::from(body))
                    .unwrap()
            }
        }),
    );
    let source_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source_addr = source_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(source_listener, source_router).await.unwrap();
    });

    // Mock subconverter that captures the callback/config URLs and actually fetches the ephemeral callback.
    let seen_queries: Arc<Mutex<Vec<(String, String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_queries_ref = Arc::clone(&seen_queries);
    let mock_sub_router = Router::new().route(
        "/sub",
        axum_get(move |Query(params): Query<std::collections::HashMap<String, String>>| {
            let seen_queries_ref = Arc::clone(&seen_queries_ref);
            async move {
                let target = params.get("target").cloned().unwrap_or_default();
                let url_param = params.get("url").cloned().unwrap_or_default();
                let config_param = params.get("config").cloned().unwrap_or_default();
                let ini = reqwest::get(&config_param).await.unwrap()
                    .error_for_status().unwrap().text().await.unwrap();
                assert!(ini.contains("ruleset="));
                let fetch_res = reqwest::Client::new()
                    .get(&url_param)
                    .send()
                    .await
                    .expect("subconverter must fetch ephemeral callback URL");
                assert_eq!(fetch_res.status(), StatusCode::OK);
                let callback_body = fetch_res.text().await.unwrap();
                assert!(!callback_body.trim().is_empty());
                seen_queries_ref
                    .lock()
                    .unwrap()
                    .push((target, url_param, config_param));
                if callback_body.starts_with("proxies:") {
                    assert!(!callback_body.contains("hk.example.com"));
                    assert!(callback_body.contains("sgmask-"));
                    return Response::builder().status(StatusCode::OK)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .body(Body::from(format!("{callback_body}\nproxy-groups:\n  - {{name: Proxy, type: select, proxies: [DIRECT]}}\nrules: ['MATCH,Proxy']\n"))).unwrap();
                }
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/yaml; charset=utf-8")
                    .body(Body::from("proxies:\n  - {name: 'CONVERTED-HK', type: ss, server: hk.example.com, port: 8388}\nproxy-groups:\n  - {name: Proxy, type: select, proxies: ['CONVERTED-HK']}\nrules: [ 'MATCH,Proxy' ]\n"))
                    .unwrap()
            }
        }),
    );
    let sub_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sub_addr = sub_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(sub_listener, mock_sub_router).await.unwrap();
    });

    state
        .db
        .insert_backend(
            "mock-sub",
            &format!("http://{sub_addr}"),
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

    let source_res: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/aggregation/sources")),
    )
    .json(&json!({
        "name": "Convert Source",
        "url": format!("http://{source_addr}/sub")
    }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let source_id = source_res["id"].as_i64().unwrap();

    let profile_res: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/aggregation/profiles")),
    )
    .json(&json!({
        "name": "Convert Group",
        "sourceIds": [source_id],
        "ruleConfigUrl": "/__sg/rules/subgate-default.ini"
    }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let profile_id = profile_res["id"].as_i64().unwrap();
    let token = profile_res["token"].as_str().unwrap().to_string();

    // 1. Default rule applies inside backend /agg/<token> using live service origin (NOT bogus publicBaseUrl).
    let converted = client
        .get(format!("{public_base}/agg/{token}"))
        .header("user-agent", "ClashVerge/2.0")
        .send()
        .await
        .unwrap();
    assert_eq!(converted.status(), StatusCode::OK);
    assert_eq!(
        converted.headers().get("vary").and_then(|v| v.to_str().ok()),
        Some("User-Agent")
    );
    assert_eq!(
        converted
            .headers()
            .get("subscription-userinfo")
            .and_then(|v| v.to_str().ok()),
        Some("upload=10; download=20; total=100; expire=1798761600")
    );
    let converted_body = converted.text().await.unwrap();
    assert!(converted_body.contains("CONVERTED-HK"), "{converted_body}");

    let callback_token = {
        let captured = seen_queries.lock().unwrap();
        assert_eq!(captured.len(), 1);
        let (target, url_param, config_param) = &captured[0];
        assert_eq!(target, "clash");
        let private = format!("http://{}", state.exchange.listen.get().unwrap());
        assert!(url_param.starts_with(&format!("{private}/__sg/f/")));
        assert!(config_param.starts_with(&format!("{private}/__sg/f/")));
        assert_ne!(url_param, config_param);
        assert!(!url_param.contains("bogus-display-only"));
        assert!(!config_param.contains("bogus-display-only"));
        url_param
            .rsplit('/')
            .next()
            .unwrap()
            .to_string()
    };
    // Ephemeral callback must be removed immediately after request completes.
    assert!(state.node_mask.get_callback(&callback_token).is_none());
    let private = state.exchange.listen.get().unwrap();
    assert_eq!(client.get(format!("http://{private}/__sg/f/{callback_token}")).send().await.unwrap().status(), StatusCode::NOT_FOUND);

    // 2. ?raw=1 bypasses subconverter and returns direct aggregation.
    let raw_res = client
        .get(format!("{public_base}/agg/{token}?raw=1"))
        .header("user-agent", "ClashVerge/2.0")
        .send()
        .await
        .unwrap();
    assert_eq!(raw_res.status(), StatusCode::OK);
    let raw_body = raw_res.text().await.unwrap();
    assert!(raw_body.contains("香港 01"), "{raw_body}");
    assert_eq!(seen_queries.lock().unwrap().len(), 1);

    // 3. Invalid ?config= is rejected with 400 Bad Request.
    let bad_cfg = client
        .get(format!("{public_base}/agg/{token}?config=javascript%3Aalert(1)"))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_cfg.status(), StatusCode::BAD_REQUEST);

    // 4. Exactly 2 agg access logs recorded (1 convert + 1 direct, zero double-logging).
    let logs: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}/logs")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(logs["total"], 2, "{logs}");
    let vias: Vec<&str> = logs["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["via"].as_str().unwrap())
        .collect();
    assert!(vias.contains(&"convert"), "{vias:?}");
    assert!(vias.contains(&"direct"), "{vias:?}");

    // A disabled service cannot silently substitute a raw profile; only explicit raw is allowed.
    let mut next = (*state.get_settings()).clone();
    next.public_convert_enabled = false;
    state.set_settings(next.clone());
    let link = format!("{public_base}/agg/{token}?target=clash");
    let rejected = client.get(&link).send().await.unwrap();
    assert_eq!(rejected.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        rejected.json::<serde_json::Value>().await.unwrap()["reason"],
        "service_disabled"
    );
    assert_eq!(seen_queries.lock().unwrap().len(), 1);
    assert!(
        client
            .get(format!("{link}&raw=1"))
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    next.public_convert_enabled = true;
    next.node_mask_enabled = true;
    next.region_policy_geo_fallback = false;
    state.set_settings(next);
    let restored = client.get(&link).send().await.unwrap();
    assert_eq!(restored.status(), StatusCode::OK);
    let restored = restored.text().await.unwrap();
    assert!(restored.contains("hk.example.com"));
    assert!(!restored.contains("sgmask-") && !restored.contains("/__sg/"));
    assert_eq!(seen_queries.lock().unwrap().len(), 2);
}
