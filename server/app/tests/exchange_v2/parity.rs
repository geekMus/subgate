//! Compare two independent public entry points backed by the same private executor.
//! The remote origin has no local converter. The terminal's private router is the
//! only one allowed to receive callbacks in either deployment.
use super::*;

async fn private_frontend(app: &Gateways) -> String {
    let mut settings = (*app.a.get_settings()).clone();
    settings.node_mask_enabled = true;
    app.b.set_settings(settings);
    public_frontend(app.b.clone()).await
}

async fn public_frontend(state: AppState) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = build_public_router(state);
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    format!("http://{addr}")
}

async fn compare(target: &'static str, rules: bool) {
    let app = Gateways::new(Mode::V2(target), false).await;
    let direct = private_frontend(&app).await;
    let query = app.query(rules);
    let local = crate::exchange::formats::node_only(target) || (target == "singbox" && !rules);
    for (base, transport) in [(&app.public, "native_push"), (&direct, "private_pull")] {
        let info = ok_json(
            app.http
                .post(format!("{base}/api/public/preflight"))
                .json(&json!({"path":"/sub","query":query})),
        )
        .await;
        assert_eq!(
            info["transport"],
            if local { "local" } else { transport },
            "{target}"
        );
        assert!(info.get("version").is_none());
    }
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    let remote = send(app.http.get(format!("{}/sub?{query}", app.public))).await;
    assert_eq!(remote.status(), StatusCode::OK, "remote: {target}");
    app.assert_callbacks(usize::from(!local));
    let private = send(app.http.get(format!("{direct}/sub?{query}"))).await;
    assert_eq!(private.status(), StatusCode::OK, "private: {target}");
    assert_eq!(
        remote.headers()[header::CONTENT_TYPE],
        private.headers()[header::CONTENT_TYPE]
    );
    let output = remote.bytes().await.unwrap();
    assert!(!output.is_empty());
    assert!(
        output == private.bytes().await.unwrap(),
        "unequal output: {target}, rules={rules}"
    );
    assert_eq!(app.reads.load(Ordering::Relaxed), 2);
    app.assert_callbacks(if local { 0 } else { 2 });
    if rules {
        let text = std::str::from_utf8(&output).unwrap();
        assert!(
            text.contains("LocalChoice")
                && text.contains("Shown-A")
                && text.contains("route.example.test"),
            "{target}"
        );
        assert!(!text.contains("Vault-B") && !text.contains("sgmask-"));
    }
}

#[tokio::test]
async fn converter_only_routes_do_not_forward_to_a_native_peer() {
    let app = Gateways::new(Mode::Missing, false).await;
    for route in [
        "convert",
        "getprofile",
        "render",
        "sub2clashr",
        "surge2clash",
    ] {
        let response = send(
            app.http
                .get(format!("{}/{route}?{}", app.public, app.query(false))),
        )
        .await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{route}"
        );
        assert_eq!(
            response.json::<Value>().await.unwrap()["reason"],
            "backend_capability_missing"
        );
    }
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    app.assert_callbacks(0);
}

#[tokio::test]
async fn protected_outputs_match_for_every_target() {
    for &target in crate::exchange::formats::TARGETS {
        compare(target, false).await;
    }
}

#[tokio::test]
async fn tagged_filters_and_portable_dynamic_rules_match() {
    for target in ["clash", "mihomo", "clashr", "surge", "singbox"] {
        compare(target, true).await;
    }
}

const BROWSER: &str = "Mozilla/5.0 (X11; Linux x86_64) Chrome/130.0";

async fn aggregate(app: &Gateways) -> crate::aggregation::AggProfileRow {
    let create = |path: &str| {
        admin(
            &app.a,
            app.http
                .post(format!("{}/api/admin/aggregation/{path}", app.admin)),
        )
    };
    let source = ok_json(create("sources").json(&json!({"name":"Source","url":app.source}))).await;
    // Admin creation populates the snapshot. No conversion should refresh this feed.
    assert_eq!(app.reads.load(Ordering::Relaxed), 1);
    let profile = ok_json(create("profiles").json(&json!({
        "name":"Offline", "sourceIds":[source["id"]], "ruleConfigUrl":CONFIG, "blockBrowser":false
    })))
    .await;
    profile_row(&app.a, profile["id"].as_i64().unwrap())
}

fn profile_row(state: &AppState, id: i64) -> crate::aggregation::AggProfileRow {
    crate::aggregation::get_profile(&state.db, id)
        .unwrap()
        .unwrap()
}

async fn profile_logs(app: &Gateways, id: i64) -> Value {
    ok_json(admin(
        &app.a,
        app.http.get(format!(
            "{}/api/admin/aggregation/profiles/{id}/logs",
            app.admin
        )),
    ))
    .await
}

fn aggregate_query(sources: &str, config: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("target", "clash")
        .append_pair("url", sources)
        .append_pair("config", config)
        .append_pair("insert", "false")
        .append_pair("emoji", "false")
        .append_pair("list", "false")
        .append_pair("expand", "false")
        .append_pair("fdn", "false")
        .append_pair("new_name", "true")
        .finish()
}

fn browser_request(app: &Gateways, base: &str, action: &str, query: &str) -> RequestBuilder {
    match action {
        "get" => app.http.get(format!("{base}/sub?{query}")),
        "preview" | "preflight" => app
            .http
            .post(format!("{base}/api/public/{action}"))
            .json(&json!({"path":"/sub","query":query})),
        _ => unreachable!(),
    }
    .header(header::USER_AGENT, BROWSER)
}

async fn assert_rejected(app: &Gateways, base: &str, query: &str, status: StatusCode) {
    for action in ["preflight", "preview", "get"] {
        let res = send(browser_request(app, base, action, query)).await;
        assert_eq!(res.status(), status, "{action}");
    }
}

#[tokio::test]
async fn local_aggregation_source_public_domain_preview_does_not_consume_a_download() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let profile = aggregate(&app).await;
    let mut settings = (*app.a.get_settings()).clone();
    settings.public_base_url = "https://gateway.example.test:8443".into();
    let url = format!(
        "{}/agg/{}?target=clash",
        settings.public_base_url, profile.token
    );
    app.a.set_settings(settings);
    let query = aggregate_query(&format!("tag:PrivateTag,{url}"), CONFIG);
    let request = |action| browser_request(&app, &app.public, action, &query);
    let count = || profile_row(&app.a, profile.id).access_count;
    assert_eq!(
        ok_json(request("preflight")).await["transport"],
        "native_push"
    );
    assert_eq!(count(), 0);
    app.assert_callbacks(0);
    let preview = ok_json(request("preview")).await;
    assert_eq!(preview["nodeCount"], 2);
    assert_eq!(count(), 0);
    app.assert_callbacks(1);
    let response = send(request("get")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let doc: Value = serde_yaml::from_slice(&response.bytes().await.unwrap()).unwrap();
    assert_eq!(doc["proxies"].as_array().unwrap().len(), 2);
    assert_rule(&doc, "Vault-B");
    assert_eq!(count(), 1);
    assert_eq!(app.reads.load(Ordering::Relaxed), 1);
    app.assert_callbacks(2);
    let logs = profile_logs(&app, profile.id).await;
    assert_eq!(logs["total"], 1);
    assert_eq!(logs["items"][0]["via"], "convert");
    assert_eq!(logs["items"][0]["nodeCount"], 2);
}

#[tokio::test]
async fn local_aggregation_source_mixes_tagged_snapshot_and_external_feed_in_short_link() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let profile = aggregate(&app).await;
    let hits = Arc::new(AtomicU64::new(0));
    let reads = hits.clone();
    let external = serve(Router::new().route(
        "/feed",
        axum_get(move || {
            reads.fetch_add(1, Ordering::Relaxed);
            async { SOCKS.replace("Vault-A", "Other") }
        }),
    ))
    .await;
    let sources = format!(
        "tag:PrivateTag,{}/agg/{}|{external}/feed",
        app.public, profile.token
    );
    let query = aggregate_query(&sources, CONFIG);
    let info = ok_json(browser_request(&app, &app.public, "preflight", &query)).await;
    assert_eq!(info["transport"], "native_push");
    let link = ok_json(
        app.http
            .post(format!("{}/api/public/short-links", app.public))
            .json(&json!({"targetPath":format!("/sub?{query}")})),
    )
    .await;
    let path = link["path"].as_str().unwrap();
    assert!(path.starts_with("/d/"));
    assert_eq!(profile_row(&app.a, profile.id).access_count, 0);
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    app.assert_callbacks(0);
    let doc = app.get(path).await;
    let nodes = doc["proxies"].as_array().unwrap();
    assert_eq!(nodes.len(), 3);
    assert!(nodes.iter().any(|node| node["name"] == "Other"));
    assert_rule(&doc, "Vault-B");
    assert_eq!(profile_row(&app.a, profile.id).access_count, 1);
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    assert_eq!(app.reads.load(Ordering::Relaxed), 1);
    app.assert_callbacks(1);
}

#[tokio::test]
async fn local_aggregation_source_short_alias_charges_both_quotas_only_on_download() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let profile = aggregate(&app).await;
    let create = admin(
        &app.a,
        app.http
            .post(format!("{}/api/admin/short-links", app.admin)),
    );
    let link = ok_json(create.json(&json!({
        "targetPath":format!("/agg/{}?target=clash", profile.token),
        "maxAccessCount":1
    })))
    .await;
    let code = link["code"].as_str().unwrap();
    let query = aggregate_query(&format!("{}/d/{code}", app.public), CONFIG);
    let request = |action| browser_request(&app, &app.public, action, &query);
    let counts = || {
        (
            profile_row(&app.a, profile.id).access_count,
            app.a
                .db
                .get_short_link_by_code(code)
                .unwrap()
                .unwrap()
                .access_count,
        )
    };
    assert_eq!(
        ok_json(request("preflight")).await["transport"],
        "native_push"
    );
    assert_eq!(counts(), (0, 0));
    app.assert_callbacks(0);
    assert_eq!(ok_json(request("preview")).await["nodeCount"], 2);
    assert_eq!(counts(), (0, 0));
    app.assert_callbacks(1);
    assert_eq!(send(request("get")).await.status(), StatusCode::OK);
    assert_eq!(counts(), (1, 1));
    assert_rejected(&app, &app.public, &query, StatusCode::GONE).await;
    assert_eq!(counts(), (1, 1));
    let logs = profile_logs(&app, profile.id).await;
    assert_eq!(logs["total"], 1);
    assert_eq!(logs["items"][0]["via"], "short_link");
    assert!(logs["items"][0]["shortCode"] == code);
    app.assert_callbacks(2);
}

#[tokio::test]
async fn foreign_aggregation_source_uses_b_rules_and_never_charges_b_same_token() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    // Only these independent loopback fixtures allow private outbound requests.
    assert!(app.a.config.allow_private_outbound && app.b.config.allow_private_outbound);
    assert_ne!(app.public, app.public_b);
    let profile = aggregate(&app).await;
    let mut settings = (*app.a.get_settings()).clone();
    settings.node_mask_enabled = true;
    let rule = settings
        .dynamic_rules
        .iter_mut()
        .find(|r| r.id == "dyn-offline")
        .unwrap();
    rule.id = "dyn-receiver".into();
    rule.spec = crate::rule_center::parse_ini_content(
        &RULE
            .replace("route.example.test", "receiver.example.test")
            .replace("!!GROUP=^PrivateTag$!!", ""),
    )
    .unwrap();
    app.b.set_settings(settings);
    let other = ok_json(
        admin(
            &app.b,
            app.http
                .post(format!("{}/api/admin/aggregation/profiles", app.admin_b)),
        )
        .json(&json!({"name":"Collision", "token":profile.token, "blockBrowser":false})),
    )
    .await;
    let other_id = other["id"].as_i64().unwrap();
    let sources = format!("{}/agg/{}?target=singbox", app.public, profile.token);
    let query = aggregate_query(&sources, "/__sg/rules/dyn-receiver.ini");
    let mut restricted = app.b.clone();
    restricted.outbound =
        crate::net_guard::OutboundClient::new(crate::net_guard::OutboundPolicy::PublicOnly, None)
            .unwrap();
    let cfg = Arc::make_mut(&mut restricted.config);
    cfg.allow_private_outbound = false;
    cfg.agg_source_origins = vec![url::Url::parse(&app.public).unwrap().origin()];
    let base = public_frontend(restricted).await;
    for invalid in [
        format!("{}/private-feed", app.public),
        format!("{}/d/alias", app.public),
        format!("{}/agg/abcd?redirect=1", app.public),
        format!("{}/agg/abcd", app.public_b),
    ] {
        assert_rejected(
            &app,
            &base,
            &aggregate_query(&invalid, "/__sg/rules/dyn-receiver.ini"),
            StatusCode::BAD_REQUEST,
        )
        .await;
    }
    let request = |action| browser_request(&app, &base, action, &query);
    let check = |hits: i64| {
        assert_eq!(profile_row(&app.a, profile.id).access_count, hits);
        assert_eq!(profile_row(&app.b, other_id).access_count, 0);
        assert_eq!(app.reads.load(Ordering::Relaxed), 1);
        app.assert_callbacks(hits as usize);
    };
    assert_eq!(
        ok_json(request("preflight")).await["transport"],
        "private_pull"
    );
    check(0);
    // Preview is not exempt from A's quota. Repeated GETs must not reuse a cached download.
    assert_eq!(ok_json(request("preview")).await["nodeCount"], 2);
    check(1);
    for (hits, endpoint) in [(2, &base), (3, &app.public_b)] {
        let response = send(browser_request(&app, endpoint, "get", &query)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()["subscription-userinfo"],
            "upload=10; download=20; total=100; expire=1893456000"
        );
        let doc: Value = serde_yaml::from_slice(&response.bytes().await.unwrap()).unwrap();
        assert_eq!(doc["proxies"].as_array().unwrap().len(), 2);
        assert!(
            doc["rules"]
                .as_array()
                .unwrap()
                .contains(&json!("DOMAIN-SUFFIX,receiver.example.test,LocalChoice"))
        );
        assert!(
            !doc["rules"]
                .as_array()
                .unwrap()
                .contains(&json!("DOMAIN-SUFFIX,route.example.test,LocalChoice"))
        );
        check(hits);
    }
    let patch = |body: Value| {
        admin(
            &app.a,
            app.http.patch(format!(
                "{}/api/admin/aggregation/profiles/{}",
                app.admin, profile.id
            )),
        )
        .json(&body)
    };
    ok_json(patch(json!({"blockBrowser":true}))).await;
    assert_eq!(
        send(request("preview")).await.status(),
        StatusCode::NOT_FOUND
    );
    ok_json(patch(json!({"blockBrowser":false,"maxAccessCount":3}))).await;
    assert_eq!(send(request("get")).await.status(), StatusCode::GONE);
    check(3);
    let logs = profile_logs(&app, profile.id).await;
    assert_eq!(logs["total"], 3);
    for entry in logs["items"].as_array().unwrap() {
        assert_eq!(entry["via"], "direct");
        assert_eq!(entry["format"], "clash");
    }
}

#[tokio::test]
async fn foreign_aggregation_source_pinned_origin_never_follows_redirects() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let location = app.source.clone();
    let hits = Arc::new(AtomicU64::new(0));
    let requests = hits.clone();
    let origin = serve(Router::new().route(
        "/agg/demo",
        axum_get(move |headers: HeaderMap, uri: axum::http::Uri| {
            assert_eq!(uri.query(), Some("target=clash&raw=1"));
            assert!(!headers.contains_key("cookie") && !headers.contains_key("authorization"));
            requests.fetch_add(1, Ordering::Relaxed);
            let target = location.clone();
            async move { axum::response::Redirect::temporary(&target) }
        }),
    ))
    .await;
    let mut restricted = app.a.clone();
    restricted.outbound =
        crate::net_guard::OutboundClient::new(crate::net_guard::OutboundPolicy::PublicOnly, None)
            .unwrap();
    Arc::make_mut(&mut restricted.config).agg_source_origins =
        vec![url::Url::parse(&origin).unwrap().origin()];
    let base = public_frontend(restricted).await;
    let query = aggregate_query(&format!("{origin}/agg/demo"), CONFIG);
    let res = send(
        browser_request(&app, &base, "get", &query)
            .header("cookie", "fixture=only")
            .header("authorization", "fixture-only"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    app.assert_callbacks(0);
}

#[tokio::test]
async fn local_aggregation_source_public_only_exempts_own_authority_not_other_ports() {
    use crate::net_guard::{OutboundClient, OutboundPolicy};
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let profile = aggregate(&app).await;
    let mut restricted = app.a.clone();
    restricted.outbound = OutboundClient::new(OutboundPolicy::PublicOnly, None).unwrap();
    let base = public_frontend(restricted).await;
    let local = format!("{base}/agg/{}", profile.token);
    let other = format!("{}/agg/{}", app.public_b, profile.token);
    for sources in [&other, &format!("{local}|{}", app.source)] {
        assert_rejected(
            &app,
            &base,
            &aggregate_query(sources, CONFIG),
            StatusCode::BAD_REQUEST,
        )
        .await;
    }
    assert_eq!(profile_row(&app.a, profile.id).access_count, 0);
    app.assert_callbacks(0);
    let spoofed = browser_request(&app, &base, "preflight", &aggregate_query(&other, CONFIG))
        .header(
            "x-forwarded-host",
            app.public_b.strip_prefix("http://").unwrap(),
        );
    assert_eq!(send(spoofed).await.status(), StatusCode::BAD_REQUEST);
    let bad_rule = aggregate_query(&local, &app.source);
    assert_rejected(&app, &base, &bad_rule, StatusCode::BAD_REQUEST).await;
    let query = aggregate_query(&local, CONFIG);
    let request = |action| browser_request(&app, &base, action, &query);
    assert_eq!(
        ok_json(request("preflight")).await["transport"],
        "native_push"
    );
    assert_eq!(ok_json(request("preview")).await["nodeCount"], 2);
    assert_eq!(profile_row(&app.a, profile.id).access_count, 0);
    assert_eq!(send(request("get")).await.status(), StatusCode::OK);
    assert_eq!(profile_row(&app.a, profile.id).access_count, 1);
    assert_eq!(app.reads.load(Ordering::Relaxed), 1);
    app.assert_callbacks(2);
}

#[tokio::test]
async fn local_aggregation_source_failed_conversion_is_not_charged() {
    let app = Gateways::new(Mode::BadReceipt, false).await;
    let profile = aggregate(&app).await;
    let query = aggregate_query(&format!("{}/agg/{}", app.public, profile.token), CONFIG);
    let response = send(browser_request(&app, &app.public, "get", &query)).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(
        response.json::<Value>().await.unwrap()["reason"],
        "conversion_result_invalid"
    );
    assert_eq!(profile_row(&app.a, profile.id).access_count, 0);
    assert_eq!(profile_logs(&app, profile.id).await["total"], 0);
    app.assert_callbacks(1);
}

#[tokio::test]
async fn local_aggregation_source_lan_host_obeys_traffic_and_expiry_visibility() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let profile = aggregate(&app).await;
    let mut restricted = app.a.clone();
    restricted.outbound =
        crate::net_guard::OutboundClient::new(crate::net_guard::OutboundPolicy::PublicOnly, None)
            .unwrap();
    let base = public_frontend(restricted).await;
    let host = "192.168.1.10:27100";
    let link = format!(
        "http://{host}/agg/{}?target=clash&config=%2F__sg%2Frules%2Funused.ini",
        profile.token
    );
    let query = aggregate_query(&link, CONFIG);
    let request = |action| browser_request(&app, &base, action, &query).header(header::HOST, host);
    assert_eq!(
        ok_json(request("preflight")).await["transport"],
        "native_push"
    );
    assert_eq!(profile_row(&app.a, profile.id).access_count, 0);
    for (traffic, expire, expected) in [
        (
            false,
            false,
            Some("upload=10; download=20; total=100; expire=1893456000"),
        ),
        (true, false, Some("expire=1893456000")),
        (false, true, Some("upload=10; download=20; total=100")),
        (true, true, None),
    ] {
        ok_json(
            admin(
                &app.a,
                app.http.patch(format!(
                    "{}/api/admin/aggregation/profiles/{}",
                    app.admin, profile.id
                )),
            )
            .json(&json!({"hideTraffic":traffic,"hideExpire":expire})),
        )
        .await;
        let response = send(request("get")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get("subscription-userinfo")
                .map(|v| v.to_str().unwrap()),
            expected
        );
    }
    assert_eq!(profile_row(&app.a, profile.id).access_count, 4);
    assert_eq!(app.reads.load(Ordering::Relaxed), 1);
    app.assert_callbacks(4);
}

#[tokio::test]
async fn local_aggregation_source_enforces_browser_limit_and_disabled_flags() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let profile = aggregate(&app).await;
    let patch = |body: Value| {
        admin(
            &app.a,
            app.http.patch(format!(
                "{}/api/admin/aggregation/profiles/{}",
                app.admin, profile.id
            )),
        )
        .json(&body)
    };
    let query = aggregate_query(&format!("{}/agg/{}", app.public, profile.token), CONFIG);
    let request = |action| browser_request(&app, &app.public, action, &query);
    ok_json(patch(json!({"blockBrowser":true,"maxAccessCount":1}))).await;
    assert_eq!(
        ok_json(request("preflight")).await["transport"],
        "native_push"
    );
    for action in ["preview", "get"] {
        assert_eq!(send(request(action)).await.status(), StatusCode::NOT_FOUND);
    }
    assert_eq!(profile_row(&app.a, profile.id).access_count, 0);
    app.assert_callbacks(0);
    let download = app
        .http
        .get(format!("{}/sub?{query}", app.public))
        .header(header::USER_AGENT, "Clash.Meta/1.19");
    assert_eq!(send(download).await.status(), StatusCode::OK);
    ok_json(patch(json!({"blockBrowser":false}))).await;
    assert_rejected(&app, &app.public, &query, StatusCode::GONE).await;
    ok_json(patch(
        json!({"enabled":false, "maxAccessCount":null, "blockBrowser":false}),
    ))
    .await;
    assert_rejected(&app, &app.public, &query, StatusCode::NOT_FOUND).await;
    ok_json(patch(json!({"enabled":true}))).await;
    let mut settings = (*app.a.get_settings()).clone();
    settings.public_aggregation_enabled = false;
    app.a.set_settings(settings);
    assert_rejected(&app, &app.public, &query, StatusCode::NOT_FOUND).await;
    assert_eq!(profile_row(&app.a, profile.id).access_count, 1);
    assert_eq!(app.reads.load(Ordering::Relaxed), 1);
    app.assert_callbacks(1);
}
