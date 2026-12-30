use super::*;

#[tokio::test]
async fn dev_frontend_url_redirects_admin_to_vite() {
    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.db_path = ":memory:".into();
    cfg.dev_frontend_url = Some("http://127.0.0.1:27102".into());
    cfg.default_settings.rate_limit_enabled = false;

    let state = AppState::new(cfg).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            build_admin_router(state).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });

    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let base = format!("http://{addr}");

    let res = client.get(format!("{base}/admin")).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(
        res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
        "http://127.0.0.1:27102/admin/"
    );

    let res = client
        .get(format!("{base}/admin/logs?tab=2&q=abc"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(
        res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
        "http://127.0.0.1:27102/admin/logs?tab=2&q=abc"
    );

    let res = client.get(format!("{base}/")).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(
        res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
        "http://127.0.0.1:27102/admin/"
    );

    // LAN clients are sent to the Vite dev port on the host they used,
    // not to their own loopback interface.
    let res = client
        .get(format!("{base}/admin/logs?tab=2&q=abc"))
        .header(header::HOST, "192.168.31.133:27101")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(
        res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
        "http://192.168.31.133:27102/admin/logs?tab=2&q=abc"
    );

    let res = client
        .get(format!("{base}/admin"))
        .header(header::HOST, "subgate.lan:27101")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(
        res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
        "http://subgate.lan:27102/admin/"
    );

    let res = client
        .get(format!("{base}/"))
        .header(header::HOST, "192.168.31.133:27101")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(
        res.headers().get(header::LOCATION).unwrap().to_str().unwrap(),
        "http://192.168.31.133:27102/admin/"
    );

    // API endpoints are unaffected by the dev redirect.
    let res = client.get(format!("{base}/healthz")).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[test]
fn dev_redirect_origin_rewrites_loopback_host_only() {
    assert_eq!(
        dev_redirect_origin("http://127.0.0.1:27102", Some("192.168.1.20:27101")),
        "http://192.168.1.20:27102"
    );
    assert_eq!(
        dev_redirect_origin("http://localhost:27102/", Some("subgate.lan:27101")),
        "http://subgate.lan:27102"
    );
    assert_eq!(
        dev_redirect_origin("http://127.0.0.1:27102", Some("[::1]:27101")),
        "http://[::1]:27102"
    );
    assert_eq!(
        dev_redirect_origin("http://127.0.0.1:27102", None),
        "http://127.0.0.1:27102"
    );
    // Explicit non-loopback dev origins are respected verbatim.
    assert_eq!(
        dev_redirect_origin("https://dev.example.com:27102", Some("192.168.1.20:27101")),
        "https://dev.example.com:27102"
    );
    // Malformed Host headers fall back to the configured origin.
    assert_eq!(
        dev_redirect_origin("http://127.0.0.1:27102", Some("bad host")),
        "http://127.0.0.1:27102"
    );
}

#[tokio::test]
async fn dev_public_url_proxies_public_page_to_vite() {
    let vite_router = Router::new()
        .route(
            "/ui/",
            axum_get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                    "<div id=\"app\"></div><script type=\"module\" src=\"/ui/@vite/client\"></script>",
                )
            }),
        )
        .route(
            "/ui/main.ts",
            axum_get(|uri: axum::http::Uri| async move {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    format!("// {}", uri.path_and_query().map(|v| v.as_str()).unwrap_or("")),
                )
            }),
        );
    let vite_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let vite_addr = vite_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(vite_listener, vite_router).await.unwrap();
    });

    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.db_path = ":memory:".into();
    cfg.dev_frontend_url = None;
    cfg.dev_public_url = Some(format!("http://{vite_addr}"));
    cfg.default_settings.rate_limit_enabled = false;

    let state = AppState::new(cfg).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            build_public_router(state).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });

    let client = Client::new();
    let base = format!("http://{addr}");

    let page = client.get(format!("{base}/")).send().await.unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(
        page.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/html; charset=utf-8"
    );
    assert_eq!(page.headers().get(header::CACHE_CONTROL).unwrap(), "no-store");
    let csp = page
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("connect-src 'self' ws:"));
    assert!(page.text().await.unwrap().contains("/ui/@vite/client"));

    let module = client
        .get(format!("{base}/ui/main.ts?import&t=123"))
        .send()
        .await
        .unwrap();
    assert_eq!(module.status(), StatusCode::OK);
    assert_eq!(
        module.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/javascript"
    );
    assert_eq!(
        module.text().await.unwrap(),
        "// /ui/main.ts?import&t=123"
    );

    // Other public endpoints never go through the Vite proxy.
    let version = client.get(format!("{base}/version")).send().await.unwrap();
    assert_eq!(version.status(), StatusCode::OK);
    assert!(version.text().await.unwrap().starts_with("subgate v"));
}

#[test]
fn dev_public_target_url_maps_index_to_vite_base() {
    assert_eq!(
        dev_public_target_url("http://127.0.0.1:27103", "/", ""),
        "http://127.0.0.1:27103/ui/"
    );
    assert_eq!(
        dev_public_target_url("http://127.0.0.1:27103/", "/ui/main.ts", "import&t=1"),
        "http://127.0.0.1:27103/ui/main.ts?import&t=1"
    );
}
