use super::*;

#[tokio::test]
async fn public_short_link_flow_admin_management_and_logs() {
    let upstream_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
        .route(
            "/sub",
            axum_get(
                |axum::extract::Query(q): axum::extract::Query<
                    std::collections::HashMap<String, String>,
                >| async move {
                    let target = q.get("target").map(String::as_str).unwrap_or("unknown");
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/plain; charset=utf-8")
                        .header(
                            "subscription-userinfo",
                            "upload=1; download=2; total=10; expire=1893456000",
                        )
                        .body(Body::from(format!(
                            "proxies:\n  - name: mock-node-{target}\n"
                        )))
                        .unwrap()
                },
            ),
        );
    let up_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up_addr = up_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(up_listener, upstream_router).await.unwrap();
    });

    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_host = "127.0.0.1".into();
    cfg.admin_port = 0;
    cfg.admin_password = Some("shortlink-admin-secret".into());
    cfg.db_path = ":memory:".into();
    cfg.dev_frontend_url = None;
    cfg.default_settings.rate_limit_enabled = false;
    cfg.default_settings.node_mask_enabled = false; // This fixture returns a plain forwarding response.
    cfg.default_settings.sub_id_rate_limit_enabled = false;
    cfg.default_settings.short_link_enabled = true;
    cfg.default_settings.short_link_default_ttl_days = 90;
    cfg.default_settings.short_link_sliding_renewal = true;
    cfg.default_settings.short_link_create_per_minute = 10;
    let state = AppState::new(cfg).unwrap();
    seed_test_backend(&state, "shortlink backend", &format!("http://{up_addr}"), "");
    let (public_base, admin_base) = spawn_dual(state.clone()).await;
    let client = Client::new();
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("shortlink-admin-secret");
    let day = 86_400_000_i64;

    // Admin APIs reject anonymous access.
    assert_eq!(
        client
            .get(format!("{admin_base}/api/admin/short-links"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    // Public creation validates targets and returns a本站 /d path.
    let target = "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dshortlinktoken1234&emoji=true";
    for bad in ["/admin?x=1", "https://evil.example/admin?x=1", "/sub?target=clash"] {
        let res = client
            .post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": bad }))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "bad target {bad}");
    }
    let created_res = client
        .post(format!("{public_base}/api/public/short-links"))
        .json(&json!({ "targetPath": target }))
        .send()
        .await
        .unwrap();
    assert_eq!(created_res.status(), StatusCode::CREATED);
    let created: serde_json::Value = created_res.json().await.unwrap();
    let code = created["code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 8);
    assert_eq!(created["path"], format!("/d/{code}"));
    assert_eq!(created["ttlDays"], 90);
    assert_eq!(created["reused"], false);
    let created_at = now_ms();
    let created_expiry = created["expiresAt"].as_i64().unwrap();
    assert!(created_expiry > created_at + 89 * day);
    assert!(created_expiry <= created_at + 91 * day);

    // Repeating the same conversion reuses the active link instead of creating a duplicate.
    let reused_res = client
        .post(format!("{public_base}/api/public/short-links"))
        .json(&json!({ "targetPath": target }))
        .send()
        .await
        .unwrap();
    assert_eq!(reused_res.status(), StatusCode::OK);
    let reused: serde_json::Value = reused_res.json().await.unwrap();
    assert_eq!(reused["code"], code);
    assert_eq!(reused["path"], format!("/d/{code}"));
    assert_eq!(reused["reused"], true);
    assert_eq!(reused["ttlDays"], 90);
    assert_eq!(reused["expiresAt"], created["expiresAt"]);

    // /d/<code> reuses the conversion pipeline and produces one detailed log row.
    let short_res = client
        .get(format!("{public_base}/d/{code}"))
        .send()
        .await
        .unwrap();
    assert_eq!(short_res.status(), StatusCode::OK);
    assert_eq!(short_res.headers().get("x-subgate-action").unwrap(), "allow");
    let short_body = short_res.text().await.unwrap();
    assert!(short_body.contains("mock-node-clash"), "{short_body}");
    let logs = state
        .db
        .query_logs(&crate::db::LogQueryFilter {
            q: Some(code.clone()),
            page: 1,
            page_size: 20,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(logs.total, 1);
    let log = &logs.items[0];
    assert_eq!(log.path, format!("/d/{code}"));
    assert_eq!(log.short_code.as_deref(), Some(code.as_str()));
    assert_eq!(log.target, "clash");
    assert!(log.resolved_url.as_deref().unwrap().contains("/sub?target=clash"));
    assert!(log.request_url.ends_with(&format!("/d/{code}")));
    assert!(log.sub_ids.iter().any(|id| id == "shortlinktoken1234"));
    assert_eq!(log.response_kind.as_deref(), Some("subscription"));

    // Admin list and log detail expose the short code and resolved link.
    let list: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/short-links?page=1&pageSize=20")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(list["total"], 1);
    assert_eq!(list["items"][0]["code"], code);
    assert_eq!(list["items"][0]["targetPath"], target);
    assert_eq!(list["items"][0]["accessCount"], 1);
    let link_id = list["items"][0]["id"].as_i64().unwrap();
    let detail: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/logs/{}", log.id)),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(detail["shortCode"], code);
    assert!(detail["resolvedUrl"]
        .as_str()
        .unwrap()
        .contains("/sub?target=clash"));
    // Remaining one day -> a valid hit renews expiry to ~90 days from now.
    let renewal_now = now_ms();
    state
        .db
        .insert_short_link(
            "near2345",
            "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub",
            "near expiry",
            90,
            renewal_now + day,
            renewal_now,
        )
        .unwrap();
    let renewed_res = client
        .get(format!("{public_base}/d/near2345"))
        .send()
        .await
        .unwrap();
    assert_eq!(renewed_res.status(), StatusCode::OK);
    let renewed_row = state.db.get_short_link_by_code("near2345").unwrap().unwrap();
    assert!(renewed_row.expires_at >= renewal_now + 89 * day);
    assert_eq!(renewed_row.access_count, 1);

    // Settings expose and validate short link fields.
    let mut settings: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(settings["shortLinkEnabled"], true);
    assert_eq!(settings["shortLinkDefaultTtlDays"], 90);
    assert_eq!(settings["shortLinkSlidingRenewal"], true);
    assert!(settings.get("shortLinkPublicBaseUrl").is_none());
    assert!(settings.get("nodeMaskPublicBaseUrl").is_none());
    assert_eq!(settings["shortLinkCreatePerMinute"], 10);
    settings["publicBaseUrl"] = json!("https://sub.example.com/");
    // Old clients may still submit retired keys; neither overrides the shared address.
    settings["shortLinkPublicBaseUrl"] = json!("https://obsolete.invalid/path");
    settings["nodeMaskPublicBaseUrl"] = json!("https://obsolete.invalid/path");
    settings["shortLinkDefaultTtlDays"] = json!(45);
    settings["shortLinkCreatePerMinute"] = json!(20);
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
    assert_eq!(saved["publicBaseUrl"], "https://sub.example.com");
    assert!(saved.get("shortLinkPublicBaseUrl").is_none());
    assert!(saved.get("nodeMaskPublicBaseUrl").is_none());
    assert_eq!(saved["shortLinkDefaultTtlDays"], 45);
    assert_eq!(saved["shortLinkCreatePerMinute"], 20);
    let mut bad_settings = saved.clone();
    bad_settings["publicBaseUrl"] = json!("https://sub.example.com/path");
    let bad_res = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&bad_settings)
    .send()
    .await
    .unwrap();
    assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);

    // Admin update/disable/renew/delete lifecycle.
    let disabled: serde_json::Value = auth(
        client.patch(format!("{admin_base}/api/admin/short-links/{link_id}")),
    )
    .json(&json!({ "note": "updated note", "enabled": false }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(disabled["enabled"], false);
    assert_eq!(disabled["note"], "updated note");
    assert_eq!(
        client
            .get(format!("{public_base}/d/{code}"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    // A disabled short link is not reused: a fresh code is issued for the same target.
    let disabled_replacement_res = client
        .post(format!("{public_base}/api/public/short-links"))
        .json(&json!({ "targetPath": target }))
        .send()
        .await
        .unwrap();
    assert_eq!(disabled_replacement_res.status(), StatusCode::CREATED);
    let disabled_replacement: serde_json::Value =
        disabled_replacement_res.json().await.unwrap();
    assert_eq!(disabled_replacement["reused"], false);
    assert_ne!(disabled_replacement["code"], code);
    let reenabled: serde_json::Value = auth(
        client.patch(format!("{admin_base}/api/admin/short-links/{link_id}")),
    )
    .json(&json!({ "enabled": true, "ttlDays": 7 }))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(reenabled["enabled"], true);
    assert_eq!(reenabled["ttlDays"], 7);
    let reenabled_expiry = reenabled["expiresAt"].as_i64().unwrap();
    assert!(reenabled_expiry > now_ms() + 6 * day);

    // Duplicate custom code conflict.
    let duplicate = auth(
        client.post(format!("{admin_base}/api/admin/short-links")),
    )
    .json(&json!({
        "targetPath": "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub",
        "code": code
    }))
    .send()
    .await
    .unwrap();
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);

    // Expired links are skipped and replaced with a fresh active code.
    let expired_target = "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fexpired";
    let expired_now = now_ms();
    state
        .db
        .insert_short_link(
            "expired2",
            expired_target,
            "",
            30,
            expired_now - 1,
            expired_now - 30 * day,
        )
        .unwrap();
    let expired_res = client
        .post(format!("{public_base}/api/public/short-links"))
        .json(&json!({ "targetPath": expired_target }))
        .send()
        .await
        .unwrap();
    assert_eq!(expired_res.status(), StatusCode::CREATED);
    let expired_created: serde_json::Value = expired_res.json().await.unwrap();
    assert_eq!(expired_created["reused"], false);
    assert_ne!(expired_created["code"], "expired2");

    // Creation rate limit and global switch.
    let mut live = state.get_settings().as_ref().clone();
    live.short_link_create_per_minute = 1;
    live.public_base_url.clear();
    state.set_settings(live.clone());
    let limited = client
        .post(format!("{public_base}/api/public/short-links"))
        .json(&json!({ "targetPath": target }))
        .send()
        .await
        .unwrap();
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    live.short_link_enabled = false;
    state.set_settings(live.clone());
    assert_eq!(
        client
            .get(format!("{public_base}/d/{code}"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    let disabled_create = client
        .post(format!("{public_base}/api/public/short-links"))
        .json(&json!({ "targetPath": target }))
        .send()
        .await
        .unwrap();
    assert_eq!(disabled_create.status(), StatusCode::NOT_FOUND);
    live.short_link_enabled = true;
    state.set_settings(live);

    let deleted = auth(
        client.delete(format!("{admin_base}/api/admin/short-links/{link_id}")),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(deleted.status(), StatusCode::OK);
    assert_eq!(
        client
            .get(format!("{public_base}/d/{code}"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    // Logs retain the short code and resolved URL even after deletion.
    let retained = state
        .db
        .query_logs(&crate::db::LogQueryFilter {
            q: Some(code.clone()),
            page: 1,
            page_size: 20,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(retained.total, 1);
    assert_eq!(retained.items[0].short_code.as_deref(), Some(code.as_str()));
}

#[tokio::test]
async fn short_link_and_agg_profile_max_access_count_api_and_410() {
    let (_state, public_base, admin_base, client) = test_admin_state().await;
    let auth = "Bearer test-admin-secret";

    // 1. Invalid maxAccessCount on short link create -> 400
    let bad_short = client
        .post(format!("{admin_base}/api/admin/short-links"))
        .header("authorization", auth)
        .json(&serde_json::json!({
            "targetPath": "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fa",
            "maxAccessCount": 0
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_short.status(), StatusCode::BAD_REQUEST);

    let over_short = client
        .post(format!("{admin_base}/api/admin/short-links"))
        .header("authorization", auth)
        .json(&serde_json::json!({
            "targetPath": "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fa",
            "maxAccessCount": 1_000_001
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(over_short.status(), StatusCode::BAD_REQUEST);

    // 2. Invalid maxAccessCount on agg profile create -> 400
    let bad_profile = client
        .post(format!("{admin_base}/api/admin/aggregation/profiles"))
        .header("authorization", auth)
        .json(&serde_json::json!({
            "name": "非法上限分组",
            "maxAccessCount": 0
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_profile.status(), StatusCode::BAD_REQUEST);

    // 3. Create agg profile with maxAccessCount = 1 (blockBrowser = false for direct test)
    let create_profile = client
        .post(format!("{admin_base}/api/admin/aggregation/profiles"))
        .header("authorization", auth)
        .json(&serde_json::json!({
            "name": "限次聚合测试",
            "blockBrowser": false,
            "maxAccessCount": 1
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_profile.status(), StatusCode::CREATED);
    let profile_body: serde_json::Value = create_profile.json().await.unwrap();
    let profile_id = profile_body["id"].as_i64().unwrap();
    let profile_token = profile_body["token"].as_str().unwrap().to_string();
    assert_eq!(profile_body["maxAccessCount"], serde_json::json!(1));

    // First direct hit -> 200; second hit -> 410 Gone
    let hit1 = client
        .get(format!("{public_base}/agg/{profile_token}?target=clash"))
        .header("user-agent", "ClashVerge/1.0")
        .send()
        .await
        .unwrap();
    assert_eq!(hit1.status(), StatusCode::OK);

    let hit2 = client
        .get(format!("{public_base}/agg/{profile_token}?target=clash"))
        .header("user-agent", "ClashVerge/1.0")
        .send()
        .await
        .unwrap();
    assert_eq!(hit2.status(), StatusCode::GONE);
    let hit2_json: serde_json::Value = hit2.json().await.unwrap();
    assert_eq!(hit2_json["code"], "gone");
    assert_eq!(hit2_json["status"], 410);
    assert!(hit2_json["error"].as_str().unwrap().contains("maximum access limit"));

    // HTML browser accept header gets friendly 410 page
    let hit2_html = client
        .get(format!("{public_base}/agg/{profile_token}?target=clash"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(hit2_html.status(), StatusCode::GONE);
    let html_body = hit2_html.text().await.unwrap();
    assert!(html_body.contains("410"), "{html_body}");

    // Disabling profile takes priority over 410 -> returns 404
    let disable_res = client
        .patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}"))
        .header("authorization", auth)
        .json(&serde_json::json!({ "enabled": false }))
        .send()
        .await
        .unwrap();
    assert_eq!(disable_res.status(), StatusCode::OK);

    let hit_disabled = client
        .get(format!("{public_base}/agg/{profile_token}?target=clash"))
        .header("user-agent", "ClashVerge/1.0")
        .send()
        .await
        .unwrap();
    assert_eq!(hit_disabled.status(), StatusCode::NOT_FOUND);

    // Re-enable and clear maxAccessCount (null) -> 200 again
    let uncap_res = client
        .patch(format!("{admin_base}/api/admin/aggregation/profiles/{profile_id}"))
        .header("authorization", auth)
        .json(&serde_json::json!({ "enabled": true, "maxAccessCount": null }))
        .send()
        .await
        .unwrap();
    assert_eq!(uncap_res.status(), StatusCode::OK);
    let uncap_body: serde_json::Value = uncap_res.json().await.unwrap();
    assert!(uncap_body["maxAccessCount"].is_null());

    let hit_uncapped = client
        .get(format!("{public_base}/agg/{profile_token}?target=clash"))
        .header("user-agent", "ClashVerge/1.0")
        .send()
        .await
        .unwrap();
    assert_eq!(hit_uncapped.status(), StatusCode::OK);

    // 4. Short link pointing to this uncapped agg profile with maxAccessCount = 1
    let create_short = client
        .post(format!("{admin_base}/api/admin/short-links"))
        .header("authorization", auth)
        .json(&serde_json::json!({
            "targetPath": format!("/agg/{profile_token}?target=clash"),
            "code": "caplink1",
            "maxAccessCount": 1
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(create_short.status(), StatusCode::CREATED);
    let short_body: serde_json::Value = create_short.json().await.unwrap();
    let short_id = short_body["id"].as_i64().unwrap();
    assert_eq!(short_body["maxAccessCount"], serde_json::json!(1));

    let short_hit1 = client
        .get(format!("{public_base}/d/caplink1"))
        .header("user-agent", "ClashVerge/1.0")
        .send()
        .await
        .unwrap();
    assert_eq!(short_hit1.status(), StatusCode::OK);

    let short_hit2 = client
        .get(format!("{public_base}/d/caplink1"))
        .header("user-agent", "ClashVerge/1.0")
        .send()
        .await
        .unwrap();
    assert_eq!(short_hit2.status(), StatusCode::GONE);

    // Clearing short link maxAccessCount via PATCH null -> 200 again
    let patch_clear = client
        .patch(format!("{admin_base}/api/admin/short-links/{short_id}"))
        .header("authorization", auth)
        .json(&serde_json::json!({ "maxAccessCount": null }))
        .send()
        .await
        .unwrap();
    assert_eq!(patch_clear.status(), StatusCode::OK);
    let patched: serde_json::Value = patch_clear.json().await.unwrap();
    assert!(patched["maxAccessCount"].is_null());

    let short_hit3 = client
        .get(format!("{public_base}/d/caplink1"))
        .header("user-agent", "ClashVerge/1.0")
        .send()
        .await
        .unwrap();
    assert_eq!(short_hit3.status(), StatusCode::OK);
}
