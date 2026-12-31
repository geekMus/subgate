use super::*;

#[tokio::test]
async fn public_port_hides_admin_surface_and_admin_requires_login() {
    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_host = "127.0.0.1".into();
    cfg.admin_port = 0;
    cfg.db_path = ":memory:".into();
    cfg.admin_password = Some("test-admin-secret".into());
    cfg.dev_frontend_url = None;
    cfg.default_settings = RuntimeSettings {
        rate_limit_enabled: false,
        ..RuntimeSettings::default()
    };
    let state = AppState::new(cfg).unwrap();
    let (public_base, admin_base) = spawn_dual(state.clone()).await;
    let client = Client::new();
    let no_redirect = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    // Public listener: conversion entry points, project info page and /healthz only.
    let health_res = client
        .get(format!("{public_base}/healthz"))
        .send()
        .await
        .unwrap();
    assert_eq!(health_res.status(), StatusCode::OK);
    let health_json: serde_json::Value = health_res.json().await.unwrap();
    assert_eq!(health_json, json!({ "ok": true }));
    let public_info = client
        .get(format!("{public_base}/"))
        .send()
        .await
        .unwrap();
    assert_eq!(public_info.status(), StatusCode::OK);
    let public_html = public_info.text().await.unwrap();
    assert!(public_html.contains("<title>Subgate · Subscription Converter</title>"));
    assert!(public_html.contains("/ui/assets/"));
    assert!(public_html.contains("name=\"copyright\" content=\"Copyright (c)"));
    assert!(public_html.contains("name=\"source\" content=\"https://github.com/geekMus/subgate\""));
    assert!(public_html.contains("id=\"project-jsonld\""));
    assert!(public_html.contains("data-copyright=\"Copyright (c)"));
    assert!(public_html.contains("data-app=\"subgate\""));
    assert!(!public_html.contains(env!("SUBGATE_VERSION")));
    for path in [
        "/admin",
        "/admin/",
        "/admin/assets/app.js",
        "/api/admin/me",
        "/api/admin/backends",
        "/api/admin/login",
        "/metrics",
        "/favicon.ico",
    ] {
        let res = client
            .get(format!("{public_base}{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::NOT_FOUND,
            "public listener must not expose {path}"
        );
    }
    let local_version = client
        .get(format!("{public_base}/version"))
        .send()
        .await
        .unwrap();
    assert_eq!(local_version.status(), StatusCode::OK);
    assert_eq!(
        local_version.text().await.unwrap(),
        format!("subgate v{}\n", env!("SUBGATE_VERSION"))
    );
    for path in ["/readconf", "/updateconf", "/refreshrules", "/flushcache"] {
        let res = client
            .get(format!("{public_base}{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "blocked path {path}");
    }
    // A fresh instance must refuse protected requests without a usable executor.
    assert!(state.get_settings().node_mask_enabled);
    let protected = client
        .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub"))
        .send().await.unwrap();
    assert_eq!(protected.status(), StatusCode::SERVICE_UNAVAILABLE);
    let failure: serde_json::Value = protected.json().await.unwrap();
    assert_eq!(failure["reason"], "backend_unavailable");
    assert_eq!(failure["retryable"], true);

    // Explicit opt-out retains the ordinary gateway's 502 error contract.
    let mut settings = (*state.get_settings()).clone();
    settings.node_mask_enabled = false;
    state.set_settings(settings);
    let sub = client
        .get(format!(
            "{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dabc"
        ))
        .send()
        .await
        .unwrap();
    assert!(
        !matches!(sub.status(), StatusCode::NOT_FOUND | StatusCode::FORBIDDEN),
        "/sub must be routed on the public listener, got {}",
        sub.status()
    );
    assert_eq!(sub.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(
        sub.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/json; charset=utf-8"
    );
    let sub_body = sub.text().await.unwrap();
    let sub_json: serde_json::Value = serde_json::from_str(&sub_body).unwrap();
    assert_eq!(sub_json["code"], "bad_gateway");
    assert_eq!(sub_json["error"], "Upstream conversion service is unavailable.");
    assert_eq!(sub_json["status"], 502);
    assert!(!sub_body.contains("127.0.0.1"));
    assert!(!sub_body.contains("25500"));

    // Admin listener: console shell + login endpoints are public, API and metrics require login.
    assert_eq!(
        client
            .get(format!("{admin_base}/healthz"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let root = no_redirect
        .get(format!("{admin_base}/"))
        .send()
        .await
        .unwrap();
    assert_eq!(root.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(root.headers().get(header::LOCATION).unwrap(), "/admin/");
    let admin = no_redirect
        .get(format!("{admin_base}/admin"))
        .send()
        .await
        .unwrap();
    assert_eq!(admin.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(admin.headers().get(header::LOCATION).unwrap(), "/admin/");
    let ui = client.get(format!("{admin_base}/admin/")).send().await.unwrap();
    assert_eq!(ui.status(), StatusCode::OK);
    let admin_csp = ui
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(admin_csp.contains("frame-src 'none'"));
    assert!(admin_csp.contains("connect-src 'self'"));
    assert!(ui.text().await.unwrap().contains("<title>Subgate · 订阅转换防护后台</title>"));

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
    for path in ["/api/admin/backends", "/api/admin/stats", "/metrics"] {
        let res = client
            .get(format!("{admin_base}{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "auth required for {path}");
    }
    // Auth must run before body extractors: incomplete bodies from
    // unauthenticated callers get 401 rather than 422 validation errors.
    for (method, path) in [
        (reqwest::Method::PUT, "/api/admin/password"),
        (reqwest::Method::POST, "/api/admin/config/import"),
        (reqwest::Method::POST, "/api/admin/backends"),
    ] {
        let res = client
            .request(method, format!("{admin_base}{path}"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::UNAUTHORIZED,
            "auth must run before body validation for {path}"
        );
    }
    let wrong_login = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "wrong" }))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_login.status(), StatusCode::UNAUTHORIZED);

    let login = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "test-admin-secret" }))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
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
    assert_eq!(
        client
            .get(format!("{admin_base}/api/admin/backends"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        client
            .get(format!("{admin_base}/api/admin/stats"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let metrics = client
        .get(format!("{admin_base}/metrics"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(metrics.status(), StatusCode::OK);
    let metrics_text = metrics.text().await.unwrap();
    assert!(metrics_text.contains("subgate_backends_total"));
    assert!(metrics_text.contains("subgate_logs_total"));
    assert!(metrics_text.contains("subgate_logs_retention_days"));
    let metrics_bearer = client
        .get(format!("{admin_base}/metrics"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(metrics_bearer.status(), StatusCode::OK);

    // Logout invalidates the server-side session and clears the cookie.
    let logout = client
        .post(format!("{admin_base}/api/admin/logout"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::OK);
    let cleared_cookie = logout
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(cleared_cookie.contains("Max-Age=0"));
    let me_after_logout: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/me"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me_after_logout["authenticated"], false);
    assert_eq!(
        client
            .get(format!("{admin_base}/api/admin/backends"))
            .header(header::COOKIE, &cookie_pair)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    // Conversion and metadata endpoints are not served on the admin listener.
    let admin_sub = client
        .get(format!(
            "{admin_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dabc"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(admin_sub.status(), StatusCode::NOT_FOUND);
    let admin_version = client
        .get(format!("{admin_base}/version"))
        .send()
        .await
        .unwrap();
    assert_eq!(admin_version.status(), StatusCode::NOT_FOUND);
}

#[test]
fn version_branding_is_configurable() {
    let v = env!("SUBGATE_VERSION");
    assert_eq!(render_public_version(""), format!("subgate v{v}\n"));
    assert_eq!(
        render_public_version("mus"),
        format!("subgate v{v} provided by mus\n")
    );
    let not_found_page = render_public_error_page(StatusCode::NOT_FOUND);
    assert!(not_found_page.contains("404 · Subgate"));
    assert!(not_found_page.contains("Page Not Found"));
    assert!(not_found_page.contains("noindex,nofollow"));
    assert!(not_found_page.contains("error-hero"));
    assert!(not_found_page.contains("id=\"error-back\""));
    assert!(not_found_page.contains("Back to Home"));
    assert!(not_found_page.contains("Go Back"));
    assert!(!not_found_page.contains("内部管理端口"));
    let forbidden_page = render_public_error_page(StatusCode::FORBIDDEN);
    assert!(forbidden_page.contains("Forbidden"));
    let zh_page = render_public_error_page_with_brand(
        StatusCode::NOT_FOUND,
        "Subgate",
        "",
        crate::i18n::Locale::Zh,
    );
    assert!(zh_page.contains("页面不存在"));
    assert!(zh_page.contains("返回首页"));
    assert!(zh_page.contains("返回上一页"));
    // Version follows <YYYY.MM.DD>[.N][+dev].
    assert!(!v.contains('-'), "version must be date-only");
    let date = v.trim_end_matches("+dev");
    let segs: Vec<&str> = date.split('.').collect();
    assert!(segs.len() == 3 || segs.len() == 4);
    assert_eq!(segs[0].len(), 4);
    assert_eq!(segs[1].len(), 2);
    assert_eq!(segs[2].len(), 2);
}
