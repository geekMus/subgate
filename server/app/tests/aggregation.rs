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
    .json(&json!({ "ruleConfigUrl": "/__sg/rules/cm-online-full-cf.ini" }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(
        local_rule_patch["ruleConfigUrl"],
        "/__sg/rules/cm-online-full-cf.ini"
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
    settings.node_mask_enabled = false;
    settings.region_policy_geo_fallback = false;
    settings.dynamic_rules.push(crate::rule_center::DynamicRule {
        id: "dyn-agg-offline".into(),
        name: "Local aggregation rule".into(),
        status: "published".into(),
        spec: crate::rule_center::parse_ini_content(
            "[custom]\ncustom_proxy_group=LocalChoice`select`!!GROUP=^Convert Source$!!香港 01$`[]DIRECT\nruleset=LocalChoice,[]DOMAIN-SUFFIX,route.example.test\nruleset=DIRECT,[]FINAL\n",
        ).unwrap(),
        ..Default::default()
    });
    state.set_settings(settings);

    // Aggregated Clash feeds can carry empty options and string-typed client settings.
    let credential = concat!("pass", "word");
    let body_text = format!(
        "proxies:
  - {{name: '香港 01', type: ss, server: hk.example.com, port: 8388, cipher: aes-128-gcm, {credential}: secret}}
  - {{name: Extra, type: vmess, server: extra.example.test, port: 443, uuid: fixture-id, cipher: aes-128-gcm, alterId: '0', servername: '', tls: true}}
  - {{name: Quic, type: tuic, server: quic.example.test, port: 443, uuid: fixture-quic, {credential}: ''}}
  - {{name: Relay, type: ssr, server: relay.example.test, port: 8443, cipher: aes-128-cfb, {credential}: fixture-ssr, protocol: '', obfs: null}}
"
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

    // Only the anonymous list may cross the private executor boundary.
    let seen_queries = Arc::new(Mutex::new(Vec::new()));
    let seen_queries_ref = Arc::clone(&seen_queries);
    let private_base = format!("http://{}", state.exchange.listen.get().unwrap());
    let public = public_base.clone();
    let mock_sub_router = Router::new().route(
        "/sub",
        axum_get(move |Query(params): Query<std::collections::HashMap<String, String>>| {
            let seen_queries_ref = Arc::clone(&seen_queries_ref);
            let private_base = private_base.clone();
            let public = public.clone();
            async move {
                assert_eq!(params["target"], "clash");
                assert_eq!(params["list"], "true");
                assert!(!params.contains_key("config"));
                let url = &params["url"];
                let path = url.strip_prefix(&private_base).expect("must use private listener");
                assert!(path.starts_with("/__sg/f/") && !path.contains('|'));
                assert!(!url.contains("bogus-display-only"));
                let client = Client::builder().no_proxy().build().unwrap();
                for method in [Method::GET, Method::HEAD] {
                    let public_res = client.request(method, format!("{public}{path}")).send().await.unwrap();
                    assert_eq!(public_res.status(), StatusCode::NOT_FOUND);
                }
                let fetched = client.get(url).send().await.unwrap();
                assert_eq!(fetched.status(), StatusCode::OK);
                assert_eq!(fetched.headers()[header::CACHE_CONTROL], "no-store");
                let body = fetched.text().await.unwrap();
                assert!(crate::node_mask::validate_v2_body(body.as_bytes()));
                let wire: serde_yaml::Value = serde_yaml::from_str(&body).unwrap();
                let vmess = &wire["proxies"][1];
                assert_eq!(vmess["type"], "vmess");
                assert_eq!(vmess["cipher"], "auto");
                assert_eq!(vmess["alterId"], 0);
                assert!(vmess.get("servername").is_none());
                assert!(wire["proxies"][2].get(credential).is_none());
                assert!(wire["proxies"][3].get("protocol").is_none());
                assert!(wire["proxies"][3].get("obfs").is_none());
                for real in [
                    "hk.example.com", "香港 01", "secret", "example.test", "fixture-",
                    "Convert Source", "LocalChoice", "bogus-display-only",
                ] {
                    assert!(!body.contains(real));
                }
                seen_queries_ref.lock().unwrap().push(url.clone());
                body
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
        "ruleConfigUrl": "/__sg/rules/dyn-agg-offline.ini"
    }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let profile_id = profile_res["id"].as_i64().unwrap();
    let token = profile_res["token"].as_str().unwrap().to_string();

    // 1. Even with masking disabled, apply the rule locally to the restored nodes.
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
    let check_result = |text: &str| {
        assert!(!text.contains("sgmask-") && !text.contains("/__sg/"));
        let doc: serde_yaml::Value = serde_yaml::from_str(text).unwrap();
        let nodes = doc["proxies"].as_sequence().unwrap();
        assert_eq!(nodes.len(), 4);
        let extra = &nodes[1];
        assert_eq!(extra["type"], "vmess");
        assert_eq!(extra["server"], "extra.example.test");
        assert_eq!(extra["uuid"], "fixture-id");
        assert_eq!(extra["cipher"], "aes-128-gcm");
        assert_eq!(extra["alterId"], "0");
        assert_eq!(extra["servername"], "");
        assert_eq!(extra["tls"], true);
        assert_eq!(nodes[2]["uuid"], "fixture-quic");
        assert_eq!(nodes[2][credential], "");
        assert_eq!(nodes[3][credential], "fixture-ssr");
        assert_eq!(nodes[3]["protocol"], "");
        assert_eq!(nodes[0]["name"], "香港 01");
        assert_eq!(nodes[0]["server"], "hk.example.com");
        assert_eq!(nodes[0]["port"], 8388);
        assert_eq!(nodes[0][credential], "secret");
        let groups = doc["proxy-groups"].as_sequence().unwrap();
        let choice = groups.iter().find(|g| g["name"] == "LocalChoice").unwrap();
        assert_eq!(choice["proxies"][0], nodes[0]["name"]);
        assert!(text.contains("DOMAIN-SUFFIX,route.example.test,LocalChoice"));
    };
    check_result(&converted_body);
    let assert_provider = |body: &str| {
        let config: serde_yaml::Value = serde_yaml::from_str(body).unwrap();
        let provider = &config["proxy-providers"]["Convert Group"];
        assert_eq!(provider["type"], "inline");
        assert_eq!(provider["payload"], config["proxies"]);
        assert!(provider["payload"][3].get("obfs").is_none());
        assert!(!body.contains("Convert Source"));
    };
    assert_provider(&converted_body);
    let url = seen_queries.lock().unwrap()[0].clone();
    assert_eq!(client.get(&url).send().await.unwrap().status(), StatusCode::NOT_FOUND);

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
    assert_provider(&raw_body);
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
    check_result(&restored);
    let classic: serde_yaml::Value = serde_yaml::from_str(&restored).unwrap();
    assert!(classic.get("proxy-providers").is_none());
    assert_eq!(
        classic["proxies"][3].get("obfs"),
        Some(&serde_yaml::Value::Null)
    );
    let seen = seen_queries.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert_ne!(seen[0], seen[1]);
    assert_eq!(client.get(&seen[1]).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    let status = state.node_mask.status_json_for_state(&state, &state.get_settings());
    assert_eq!(status["stats"]["succeeded"], 2);
    assert_eq!(status["stats"]["tokensCreated"], 2);
    assert_eq!(status["stats"]["callbackHits"], 2);
    assert_eq!(status["stats"]["tokensActive"], 0);
}

#[tokio::test]
async fn agg_profile_auto_node_clients_skip_rules_without_unrepresentable_error() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let (state, public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    let mut settings = (*state.get_settings()).clone();
    settings.node_mask_enabled = false;
    settings.region_policy_geo_fallback = false;
    settings.dynamic_rules.push(crate::rule_center::DynamicRule {
        id: "dyn-agg-offline".into(),
        name: "Local aggregation rule".into(),
        status: "published".into(),
        spec: crate::rule_center::parse_ini_content(
            "[custom]\ncustom_proxy_group=LocalChoice`select`[]DIRECT\nruleset=LocalChoice,[]DOMAIN-SUFFIX,route.example.test\nruleset=DIRECT,[]FINAL\n",
        )
        .unwrap(),
        ..Default::default()
    });
    state.set_settings(settings);

    let credential = concat!("pass", "word");
    let body_text = format!(
        "proxies:
  - {{name: '香港 01', type: ss, server: hk.example.test, port: 8388, cipher: aes-128-gcm, {credential}: secret}}
  - {{name: '美国 01', type: vmess, server: us.example.test, port: 443, uuid: 11111111-1111-1111-1111-111111111111, cipher: aes-128-gcm, alterId: 0, tls: true}}
"
    );
    let source_router = Router::new().route(
        "/sub",
        axum_get(move || {
            let body = body_text.clone();
            async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/yaml; charset=utf-8")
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

    let backend_hits = Arc::new(AtomicUsize::new(0));
    let backend_hits_ref = Arc::clone(&backend_hits);
    let mock_sub_router = Router::new().route(
        "/sub",
        axum_get(move || {
            backend_hits_ref.fetch_add(1, Ordering::Relaxed);
            async move { "unexpected backend call" }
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
        "name": "Auto Node Source",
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
        "name": "Auto Node Group",
        "sourceIds": [source_id],
        "ruleConfigUrl": "/__sg/rules/dyn-agg-offline.ini"
    }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let token = profile_res["token"].as_str().unwrap().to_string();

    let sr_res = client
        .get(format!("{public_base}/agg/{token}"))
        .header("user-agent", "Shadowrocket/2.2")
        .send()
        .await
        .unwrap();
    assert_eq!(sr_res.status(), StatusCode::OK);
    let sr_body = crate::parser::decode_base64_loose(&sr_res.text().await.unwrap()).unwrap();
    let sr_text = String::from_utf8(sr_body).unwrap();
    assert!(sr_text.contains("ss://"), "{sr_text}");
    assert!(sr_text.contains("vmess://"), "{sr_text}");

    let v2_res = client
        .get(format!("{public_base}/agg/{token}"))
        .header("user-agent", "v2rayNG/1.9")
        .send()
        .await
        .unwrap();
    assert_eq!(v2_res.status(), StatusCode::OK);
    let v2_body = crate::parser::decode_base64_loose(&v2_res.text().await.unwrap()).unwrap();
    let v2_text = String::from_utf8(v2_body).unwrap();
    assert!(v2_text.contains("vmess://"), "{v2_text}");

    let explicit_res = client
        .get(format!("{public_base}/agg/{token}?target=mixed"))
        .send()
        .await
        .unwrap();
    assert_eq!(explicit_res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        explicit_res.json::<serde_json::Value>().await.unwrap()["reason"],
        "rule_not_representable"
    );

    assert_eq!(backend_hits.load(Ordering::Relaxed), 0);
}
