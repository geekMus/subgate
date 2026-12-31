use super::*;

#[tokio::test]
async fn full_gateway_integration_flow() {
    // Spawn mock subconverter upstream
    let upstream_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
        .route(
            "/sub",
            axum_get(
                |axum::extract::Query(q): axum::extract::Query<
                    std::collections::HashMap<String, String>,
                >| async move {
                    if q.get("token").map(String::as_str) != Some("up-secret") {
                        return Response::builder()
                            .status(StatusCode::FORBIDDEN)
                            .header("content-type", "text/plain; charset=utf-8")
                            .body(Body::from("Unauthorized: missing upstream token"))
                            .unwrap();
                    }
                    if q.get("simulate").map(String::as_str) == Some("other") {
                        return Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", "text/html; charset=utf-8")
                            .body(Body::from("<!doctype html><html><body>Not a subscription</body></html>"))
                            .unwrap();
                    }
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/plain; charset=utf-8")
                        .header(
                            "subscription-userinfo",
                            "upload=100; download=200; total=10000; expire=1893456000",
                        )
                        .body(Body::from("proxies:\n  - name: mock-node\n"))
                        .unwrap()
                },
            ),
        )
        .route(
            "/readconf",
            axum_get(|axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                if q.get("token").map(String::as_str) == Some("up-secret") {
                    (StatusCode::OK, "done")
                } else {
                    (StatusCode::FORBIDDEN, "Unauthorized")
                }
            }),
        );

    let up_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up_addr = up_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(up_listener, upstream_router).await.unwrap();
    });

    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_password = Some("test-admin-secret".into());
    // This fixture asserts the ordinary converter's forwarded query and headers.
    cfg.default_settings.node_mask_enabled = false;
    cfg.default_settings.version_provider = "mus".into();
    cfg.db_path = ":memory:".into();
    cfg.dev_frontend_url = None;
    cfg.default_settings.rate_limit_enabled = false;

    let state = AppState::new(cfg).unwrap();
    seed_test_backend(&state, "测试后端", &format!("http://{up_addr}"), "up-secret");
    let (public_base, admin_base) = spawn_dual(state).await;
    let client = Client::new();
    let no_redirect = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    // 1. Embedded Vue UI served under /admin/ on the admin listener.
    let ui_res = client.get(format!("{admin_base}/admin/")).send().await.unwrap();
    assert_eq!(ui_res.status(), 200);
    let ui_html = ui_res.text().await.unwrap();
    assert!(ui_html.contains("<title>Subgate · 订阅转换防护后台</title>"));
    assert!(ui_html.contains("name=\"copyright\" content=\"Copyright (c)"));
    assert!(ui_html.contains("name=\"source\" content=\"https://github.com/geekMus/subgate\""));
    assert!(ui_html.contains("application/ld+json"));
    assert!(ui_html.contains("data-copyright=\"Copyright (c)"));
    assert!(ui_html.contains("data-app=\"subgate\""));

    // 2. The public listener hides the entire admin surface.
    let raw_admin = client.get(format!("{public_base}/readconf")).send().await.unwrap();
    assert_eq!(raw_admin.status(), 403);
    for hidden in ["/admin", "/admin/", "/api/admin/stats", "/metrics", "/favicon.ico"] {
        let res = client
            .get(format!("{public_base}{hidden}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 404, "public path {hidden} must be hidden");
    }
    let info_page = client.get(format!("{public_base}/")).send().await.unwrap();
    assert_eq!(info_page.status(), 200);
    assert_eq!(
        info_page.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/html; charset=utf-8"
    );
    assert_eq!(
        info_page.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).unwrap(),
        "*"
    );
    assert!(info_page.headers().get("x-subgate-version").is_none());
    assert!(info_page.headers().get("x-subgate-commit").is_none());
    assert!(info_page.headers().get("x-subgate-source").is_none());
    assert!(info_page.headers().get(header::ACCESS_CONTROL_EXPOSE_HEADERS).is_none());
    assert_eq!(info_page.headers().get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(info_page.headers().get("x-frame-options").unwrap(), "DENY");
    assert!(info_page.headers().get("content-security-policy").is_some());
    let info_html = info_page.text().await.unwrap();
    assert!(info_html.contains("<title>Subgate · Subscription Converter</title>"));
    assert!(info_html.contains("<div id=\"app\">"));
    assert!(info_html.contains("/ui/assets/"));
    assert!(info_html.contains("name=\"copyright\" content=\"Copyright (c)"));
    assert!(info_html.contains("name=\"source\" content=\"https://github.com/geekMus/subgate\""));
    assert!(info_html.contains("application/ld+json"));
    assert!(info_html.contains("id=\"project-jsonld\""));
    assert!(info_html.contains("data-copyright=\"Copyright (c)"));
    assert!(info_html.contains("data-app=\"subgate\""));
    assert!(info_html.contains("data-source=\"https://github.com/geekMus/subgate\""));
    assert!(!info_html.contains("id=\"entry-url\""));
    assert!(!info_html.contains("app-version-info"));
    assert!(!info_html.contains("build-commit"));
    assert!(!info_html.contains("build-time"));
    assert!(!info_html.contains("build-branch"));
    assert!(!info_html.contains(env!("SUBGATE_VERSION")));
    assert!(!info_html.contains(env!("SUBGATE_BUILD_COMMIT")));
    assert!(!info_html.contains("humans.txt"));
    assert!(!info_html.contains("version.json"));
    assert!(!info_html.contains("__VERSION__"));
    assert!(!info_html.contains("__PAGE_BODY__"));
    assert!(!info_html.contains("/api/admin"));
    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(public_config["brandName"], "Subgate");
    assert_eq!(public_config["shortLink"]["enabled"], true);
    assert_eq!(public_config["shortLink"]["defaultTtlDays"], 90);
    assert_eq!(public_config["shortLink"]["slidingRenewal"], true);
    assert!(public_config.get("shortLinkPublicBaseUrl").is_none());
    if let Some(rest) = info_html.split("/ui/assets/").nth(1) {
        let file = rest.split('"').next().unwrap_or("");
        if !file.is_empty() {
            let asset_res = client
                .get(format!("{public_base}/ui/assets/{file}"))
                .send()
                .await
                .unwrap();
            assert_eq!(asset_res.status(), StatusCode::OK);
            assert_eq!(
                asset_res.headers().get(header::CACHE_CONTROL).unwrap(),
                "public, max-age=31536000, immutable"
            );
        }
    }
    let browser_404 = client
        .get(format!("{public_base}/admin"))
        .header(header::ACCEPT, "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(browser_404.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        browser_404.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/html; charset=utf-8"
    );
    let not_found_html = browser_404.text().await.unwrap();
    assert!(not_found_html.contains("404 · Subgate"));
    assert!(not_found_html.contains("Page Not Found"));
    assert!(not_found_html.contains("noindex,nofollow"));
    assert!(not_found_html.contains("name=\"copyright\" content=\"Copyright (c)"));
    assert!(not_found_html.contains("name=\"source\" content=\"https://github.com/geekMus/subgate\""));
    assert!(not_found_html.contains("id=\"project-jsonld\""));
    assert!(not_found_html.contains("id=\"app-version-info\""));
    assert!(not_found_html.contains("__SUBGATE_ATTRIBUTION__"));
    assert!(not_found_html.contains("__SUBCONVERTER_GUARD_ATTRIBUTION__"));
    assert!(not_found_html.contains("data-copyright=\"Copyright (c)"));
    assert!(not_found_html.contains("data-app=\"subgate\""));
    assert!(!not_found_html.contains("内部管理端口"));
    assert!(!not_found_html.contains("/api/admin"));
    assert!(!not_found_html.contains(env!("SUBGATE_BUILD_COMMIT")));
    let browser_403 = client
        .get(format!("{public_base}/readconf"))
        .header(header::ACCEPT, "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(browser_403.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        browser_403.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/html; charset=utf-8"
    );
    let forbidden_html = browser_403.text().await.unwrap();
    assert!(forbidden_html.contains("403 · Subgate"));
    assert!(forbidden_html.contains("Forbidden"));
    assert!(forbidden_html.contains("name=\"copyright\" content=\"Copyright (c)"));
    assert!(forbidden_html.contains("id=\"project-jsonld\""));
    assert!(forbidden_html.contains("data-copyright=\"Copyright (c)"));
    assert!(forbidden_html.contains("__SUBGATE_ATTRIBUTION__"));
    let plain_404 = client
        .get(format!("{public_base}/missing-page"))
        .send()
        .await
        .unwrap();
    assert_eq!(plain_404.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        plain_404.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/json; charset=utf-8"
    );
    let plain_404_json: serde_json::Value = plain_404.json().await.unwrap();
    assert_eq!(plain_404_json["code"], "not_found");
    assert_eq!(plain_404_json["error"], "Resource not found.");
    assert_eq!(plain_404_json["status"], 404);
    let zh_html_404 = client
        .get(format!("{public_base}/missing-page"))
        .header(header::ACCEPT, "text/html")
        .header(header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(zh_html_404.contains("页面不存在"));
    let head_page = client
        .head(format!("{public_base}/"))
        .header(header::ACCEPT, "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(head_page.status(), StatusCode::OK);
    assert_eq!(
        head_page.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/html; charset=utf-8"
    );
    assert_eq!(head_page.text().await.unwrap(), "");
    for removed in ["/version.json", "/humans.txt"] {
        let res = client
            .get(format!("{public_base}{removed}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{removed} must not be exposed");
    }
    let method_not_allowed = client
        .post(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com"))
        .send()
        .await
        .unwrap();
    assert_eq!(method_not_allowed.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(method_not_allowed.headers().get(header::ALLOW).unwrap(), "GET,HEAD");

    // 2b. Public listener mirrors vanilla subconverter endpoints such as /version and CORS preflight.
    let version = client.get(format!("{public_base}/version")).send().await.unwrap();
    assert_eq!(version.status(), 200);
    assert_eq!(
        version.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).unwrap(),
        "*"
    );
    assert_eq!(version.headers().get(header::CONTENT_TYPE).unwrap(), "text/plain; charset=utf-8");
    let version_text = version.text().await.unwrap();
    assert_eq!(
        version_text,
        format!(
            "subgate v{} provided by mus\n",
            env!("SUBGATE_VERSION")
        )
    );
    assert!(!version_text.contains("mock"), "/version must not be proxied upstream");
    let head_version = client.head(format!("{public_base}/version")).send().await.unwrap();
    assert_eq!(head_version.status(), 200);
    let preflight = client
        .request(reqwest::Method::OPTIONS, format!("{public_base}/sub"))
        .header("access-control-request-headers", "Content-Type,Authorization")
        .send()
        .await
        .unwrap();
    assert_eq!(preflight.status(), 200);
    assert_eq!(
        preflight.headers().get(header::ACCESS_CONTROL_ALLOW_METHODS).unwrap(),
        "GET,HEAD"
    );
    assert_eq!(
        preflight.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).unwrap(),
        "*"
    );
    let convert_preflight = client
        .request(reqwest::Method::OPTIONS, format!("{public_base}/convert"))
        .send()
        .await
        .unwrap();
    assert_eq!(convert_preflight.status(), 200);
    assert_eq!(
        convert_preflight.headers().get(header::ACCESS_CONTROL_ALLOW_METHODS).unwrap(),
        "GET"
    );
    let options_hidden = client
        .request(reqwest::Method::OPTIONS, format!("{public_base}/admin/"))
        .send()
        .await
        .unwrap();
    assert_eq!(options_hidden.status(), 404);

    // 3. Admin API requires password login; the console shell and /me stay reachable.
    let unauth_stats = client
        .get(format!("{admin_base}/api/admin/stats"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_stats.status(), 401);
    let unauth_metrics = client
        .get(format!("{admin_base}/metrics"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_metrics.status(), 401);
    let me: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/me"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["authenticated"], false);
    assert_eq!(me["authRequired"], true);
    assert!(me["expiresAt"].is_null());

    let wrong_login = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "wrong" }))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_login.status(), 401);

    let login = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "test-admin-secret" }))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), 200);
    let set_cookie = login
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("sg_session="));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

    let me_authed: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/me"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me_authed["authenticated"], true);
    assert_eq!(me_authed["authRequired"], true);
    assert!(me_authed["expiresAt"].is_i64());
    assert_eq!(me_authed["version"], env!("SUBGATE_VERSION"));
    assert!(me_authed.get("buildCommit").is_none());
    assert!(me_authed.get("buildBranch").is_none());
    assert!(me_authed.get("buildTime").is_none());
    assert!(me_authed.get("release").is_none());
    assert!(me_authed.get("version").is_some());
    // Admin API responses must not be cached by browsers/proxies.
    let me_headers = client
        .get(format!("{admin_base}/api/admin/me"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(me_headers.headers().get(header::CACHE_CONTROL).unwrap(), "no-store");
    assert_eq!(me_headers.headers().get("x-content-type-options").unwrap(), "nosniff");

    // Runtime settings can change /version branding without restart.
    let mut settings_json: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/settings"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    settings_json["trustProxy"] = json!(true);
    settings_json["trustedProxies"] = json!("not-an-ip");
    let bad_trusted = client
        .put(format!("{admin_base}/api/admin/settings"))
        .header(header::COOKIE, &cookie_pair)
        .json(&settings_json)
        .send()
        .await
        .unwrap();
    assert_eq!(bad_trusted.status(), StatusCode::BAD_REQUEST);
    settings_json["trustedProxies"] = json!("127.0.0.1, 10.0.0.0/8,127.0.0.1");
    let normalized_trusted = client
        .put(format!("{admin_base}/api/admin/settings"))
        .header(header::COOKIE, &cookie_pair)
        .json(&settings_json)
        .send()
        .await
        .unwrap();
    assert_eq!(normalized_trusted.status(), StatusCode::OK);
    let normalized_trusted_json: serde_json::Value = normalized_trusted.json().await.unwrap();
    assert_eq!(normalized_trusted_json["trustProxy"], json!(true));
    assert_eq!(
        normalized_trusted_json["trustedProxies"],
        json!("127.0.0.1,10.0.0.0/8")
    );
    settings_json["trustProxy"] = json!(false);
    settings_json["trustedProxies"] = json!("127.0.0.1,::1,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16");
    settings_json["versionProvider"] = json!("integration-provider");
    let saved_settings = client
        .put(format!("{admin_base}/api/admin/settings"))
        .header(header::COOKIE, &cookie_pair)
        .json(&settings_json)
        .send()
        .await
        .unwrap();
    assert_eq!(saved_settings.status(), 200);
    let branded_version = client
        .get(format!("{public_base}/version"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(
        branded_version,
        format!(
            "subgate v{} provided by integration-provider\n",
            env!("SUBGATE_VERSION")
        )
    );
    settings_json["versionProvider"] = json!("");
    let saved_default = client
        .put(format!("{admin_base}/api/admin/settings"))
        .header(header::COOKIE, &cookie_pair)
        .json(&settings_json)
        .send()
        .await
        .unwrap();
    assert_eq!(saved_default.status(), 200);
    let default_version = client
        .get(format!("{public_base}/version"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(
        default_version,
        format!("subgate v{}\n", env!("SUBGATE_VERSION"))
    );

    let root = no_redirect
        .get(format!("{admin_base}/"))
        .send()
        .await
        .unwrap();
    assert_eq!(root.status(), 307);
    assert_eq!(root.headers().get(header::LOCATION).unwrap(), "/admin/");

    // 4. Allowed /sub request proxies cleanly on the public listener.
    let encoded_sub =
        "https%3A%2F%2Fairport.example.com%2Fapi%2Fv1%2Fsubscribe%3Ftoken%3Duser_token_99";
    let sub_res = client
        .get(format!("{public_base}/sub?target=clash&url={encoded_sub}"))
        .header("user-agent", "ClashVerge/2.0")
        .send()
        .await
        .unwrap();
    assert_eq!(sub_res.status(), 200);
    assert!(sub_res.text().await.unwrap().contains("mock-node"));

    // 5. Logs contain subscription identity, parsed node count and traffic metadata
    let logs_text = client
        .get(format!("{admin_base}/api/admin/logs?subId=user_token_99"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let logs: PaginatedResponse<RequestLogRecord> = serde_json::from_str(&logs_text).unwrap();
    assert_eq!(logs.total, 1);
    assert!(logs.items[0].sub_ids.contains(&"user_token_99".into()));
    assert!(logs.items[0].sub_domains.contains(&"airport.example.com".into()));
    assert_eq!(logs.items[0].response_kind.as_deref(), Some("subscription"));
    assert_eq!(logs.items[0].node_count, Some(1));
    let userinfo = logs.items[0]
        .userinfo
        .as_ref()
        .expect("subscription userinfo should be recorded");
    assert_eq!(userinfo.upload, Some(100));
    assert_eq!(userinfo.download, Some(200));
    assert_eq!(userinfo.total, Some(10000));
    assert_eq!(userinfo.expire, Some(1893456000));
    let log_detail_text = client
        .get(format!("{admin_base}/api/admin/logs/{}", logs.items[0].id))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let log_detail: RequestLogRecord = serde_json::from_str(&log_detail_text).unwrap();
    assert_eq!(log_detail.id, logs.items[0].id);
    assert_eq!(log_detail.node_count, Some(1));
    assert_eq!(
        log_detail.userinfo.as_ref().and_then(|info| info.total),
        Some(10000)
    );
    assert!(log_detail_text.contains("nodeCount"));
    assert!(log_detail_text.contains("userinfo"));

    // 5b. Non-subscription responses never record subscription identity or analytics.
    let encoded_non_sub =
        "https%3A%2F%2Fairport.example.com%2Fsub%3Ftoken%3Dnot_a_subscription_token";
    let non_sub_res = client
        .get(format!(
            "{public_base}/sub?target=clash&simulate=other&url={encoded_non_sub}"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(non_sub_res.status(), 200);
    // 请求地址与查询串已加密，无法按 URL 片段检索；改为取最近日志后按响应类型定位。
    let non_sub_logs_text = client
        .get(format!("{admin_base}/api/admin/logs?page_size=200"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let non_sub_logs: PaginatedResponse<RequestLogRecord> =
        serde_json::from_str(&non_sub_logs_text).unwrap();
    assert!(non_sub_logs.total >= 1);
    let non_sub_row = non_sub_logs
        .items
        .iter()
        .find(|item| item.response_kind.as_deref() == Some("other"))
        .expect("non-subscription log should be recorded");
    assert_eq!(non_sub_row.node_count, None);
    assert!(non_sub_row.userinfo.is_none());
    // 命中记录读回时仍是解密后的明文。
    assert!(non_sub_row.query_raw.contains("not_a_subscription_token"));
    assert!(non_sub_row.sub_urls.is_empty());
    assert!(non_sub_row.sub_domains.is_empty());
    assert!(non_sub_row.sub_ids.is_empty());

    let subs_text = client
        .get(format!("{admin_base}/api/admin/subscriptions?hours=24"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let subs: Vec<serde_json::Value> = serde_json::from_str(&subs_text).unwrap();
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0]["subId"], "user_token_99");
    assert_eq!(subs[0]["latestLogId"], logs.items[0].id);
    assert_eq!(subs[0]["nodeCount"], 1);
    assert_eq!(subs[0]["upload"], 100);
    assert_eq!(subs[0]["download"], 200);
    assert_eq!(subs[0]["total"], 10000);
    assert_eq!(subs[0]["expire"], 1893456000);

    // 6. Add blacklist rule by sub_id
    let ban_res = client
        .post(format!("{admin_base}/api/admin/blacklist"))
        .header(header::COOKIE, &cookie_pair)
        .header("content-type", "application/json")
        .body(
            serde_json::to_vec(&json!({
                "type": "sub_id",
                "pattern": "user_token_99",
                "reason": "abuse test"
            }))
            .unwrap(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(ban_res.status(), 201);
    let rule: BlacklistEntry = serde_json::from_str(&ban_res.text().await.unwrap()).unwrap();
    assert_eq!(rule.pattern, "user_token_99");

    // 7. Repeat /sub is immediately blocked
    let blocked = client
        .get(format!("{public_base}/sub?target=clash&url={encoded_sub}"))
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), 403);

    // 8. Stats reflect both requests
    let stats_text = client
        .get(format!("{admin_base}/api/admin/stats?hours=24"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let stats: DashboardStats = serde_json::from_str(&stats_text).unwrap();
    assert_eq!(stats.total_requests, 3);
    assert_eq!(stats.blocked_requests, 1);
    assert_eq!(stats.top_sub_ids.len(), 1);
    assert_eq!(stats.top_sub_ids[0].value, "user_token_99");

    let storage: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/logs/storage"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(storage["totalLogs"].as_i64().unwrap() >= 2);
    assert!(storage["oldestTs"].is_i64());
    assert!(storage["newestTs"].is_i64());
    assert!(storage["retentionDays"].as_i64().unwrap() >= 1);
    assert!(storage["maxRows"].as_i64().unwrap() >= 1_000);
    assert!(storage["cleanupIntervalSec"].as_u64().unwrap() >= 10);

    // 9. Storage overview and cleanup endpoints
    let unauth_storage = client
        .get(format!("{admin_base}/api/admin/storage"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_storage.status(), 401);

    let before_logs = storage["totalLogs"].as_i64().unwrap();
    let storage_overview: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/storage"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(storage_overview["logStorage"]["totalLogs"], before_logs);
    assert!(storage_overview["logicalBytes"].as_i64().unwrap() > 0);
    assert!(storage_overview["diskBytes"].as_i64().unwrap() >= 0);
    assert!(storage_overview["cacheEntries"].is_i64());
    let tables = storage_overview["tables"].as_array().unwrap();
    let table_rows = |key: &str| {
        tables
            .iter()
            .find(|item| item["key"] == key)
            .and_then(|item| item["rows"].as_i64())
            .unwrap()
    };
    assert_eq!(table_rows("request_logs"), before_logs);
    assert!(table_rows("admin_audit") >= 1);
    assert!(table_rows("blacklist") >= 1);
    assert!(table_rows("backends") >= 1);
    let request_log_bytes = tables
        .iter()
        .find(|item| item["key"] == "request_logs")
        .and_then(|item| item["bytes"].as_i64())
        .unwrap();
    assert!(request_log_bytes > 0);

    let bad_cleanup = client
        .post(format!("{admin_base}/api/admin/storage/cleanup"))
        .header(header::COOKIE, &cookie_pair)
        .json(&json!({ "targets": ["unknownTarget"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_cleanup.status(), 400);
    let empty_cleanup = client
        .post(format!("{admin_base}/api/admin/storage/cleanup"))
        .header(header::COOKIE, &cookie_pair)
        .json(&json!({ "targets": [] }))
        .send()
        .await
        .unwrap();
    assert_eq!(empty_cleanup.status(), 400);

    let cleanup_res = client
        .post(format!("{admin_base}/api/admin/storage/cleanup"))
        .header(header::COOKIE, &cookie_pair)
        .json(&json!({ "targets": ["requestLogs", "ipGeoCache", "responseCache"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(cleanup_res.status(), 200);
    let cleanup_json: serde_json::Value = cleanup_res.json().await.unwrap();
    assert_eq!(cleanup_json["clearedRequestLogs"], before_logs);
    assert!(cleanup_json["clearedIpGeo"].as_i64().unwrap() >= 0);
    assert!(cleanup_json["purgedCacheEntries"].as_i64().unwrap() >= 0);
    assert_eq!(cleanup_json["vacuumed"], true);
    assert_eq!(cleanup_json["storage"]["logStorage"]["totalLogs"], 0);
    let cleanup_tables = cleanup_json["storage"]["tables"].as_array().unwrap();
    let cleanup_rows = |key: &str| {
        cleanup_tables
            .iter()
            .find(|item| item["key"] == key)
            .and_then(|item| item["rows"].as_i64())
            .unwrap()
    };
    assert_eq!(cleanup_rows("request_logs"), 0);
    assert!(cleanup_rows("blacklist") >= 1);
    assert!(cleanup_rows("backends") >= 1);

    let audit_res = client
        .post(format!("{admin_base}/api/admin/storage/cleanup"))
        .header(header::COOKIE, &cookie_pair)
        .json(&json!({ "targets": ["auditLogs"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(audit_res.status(), 200);
    let audit_json: serde_json::Value = audit_res.json().await.unwrap();
    assert!(audit_json["clearedAuditLogs"].as_i64().unwrap() >= 2);
    let audit_tables = audit_json["storage"]["tables"].as_array().unwrap();
    let audit_rows = audit_tables
        .iter()
        .find(|item| item["key"] == "admin_audit")
        .and_then(|item| item["rows"].as_i64())
        .unwrap();
    assert_eq!(audit_rows, 1);
}
