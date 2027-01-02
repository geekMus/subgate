use super::*;

#[test]
fn public_service_disabled_maps_each_public_surface() {
    let mut settings = RuntimeSettings::default();
    assert!(settings.public_page_enabled);
    assert!(settings.public_convert_enabled);
    assert!(settings.public_aggregation_enabled);
    assert!(settings.short_link_enabled);

    for path in [
        "/",
        "/ui/assets/app.js",
        "/api/public/config",
        "/api/public/project-rules",
        "/api/public/rules/inspect/sources",
        "/api/public/rules/inspect",
    ] {
        assert!(!public_service_disabled(path, &settings), "{path}");
    }
    for path in ["/sub", "/convert", "/getprofile", "/getruleset", "/render", "/qx-rewrite", "/qx-script", "/sub2clashr", "/surge2clash"] {
        assert!(!public_service_disabled(path, &settings), "{path}");
    }
    for path in ["/d/abc", "/api/public/short-links", "/agg/token"] {
        assert!(!public_service_disabled(path, &settings), "{path}");
    }
    for path in ["/healthz", "/version", "/unknown"] {
        assert!(!public_service_disabled(path, &settings), "{path}");
    }

    settings.public_page_enabled = false;
    for path in [
        "/",
        "/ui/assets/app.js",
        "/api/public/config",
        "/api/public/project-rules",
        "/api/public/short-links",
        "/api/public/rules/inspect/sources",
        "/api/public/rules/inspect",
    ] {
        assert!(public_service_disabled(path, &settings), "{path}");
    }
    for path in ["/sub", "/d/abc", "/agg/token", "/version", "/healthz"] {
        assert!(!public_service_disabled(path, &settings), "{path}");
    }
    settings.public_page_enabled = true;

    settings.public_convert_enabled = false;
    for path in ["/sub", "/convert", "/getprofile", "/getruleset", "/render", "/qx-rewrite", "/qx-script", "/sub2clashr", "/surge2clash", "/d/abc", "/api/public/short-links"] {
        assert!(public_service_disabled(path, &settings), "{path}");
    }
    for path in [
        "/",
        "/api/public/config",
        "/api/public/rules/inspect/sources",
        "/api/public/rules/inspect",
        "/agg/token",
        "/version",
        "/healthz",
    ] {
        assert!(!public_service_disabled(path, &settings), "{path}");
    }
    settings.public_convert_enabled = true;

    settings.short_link_enabled = false;
    assert!(public_service_disabled("/d/abc", &settings));
    assert!(public_service_disabled("/api/public/short-links", &settings));
    assert!(!public_service_disabled("/sub", &settings));
    assert!(!public_service_disabled("/", &settings));
    settings.short_link_enabled = true;

    settings.public_aggregation_enabled = false;
    assert!(public_service_disabled("/agg/token", &settings));
    assert!(!public_service_disabled("/sub", &settings));
    assert!(!public_service_disabled("/", &settings));
    assert!(!public_service_disabled("/version", &settings));
    settings.public_aggregation_enabled = true;
}

#[tokio::test]
async fn public_listener_never_serves_private_snapshots() {
    let (state, public_base, _, client) = test_admin_state().await;
    let mut settings = (*state.get_settings()).clone();
    settings.node_mask_enabled = true;
    settings.public_base_url = public_base.clone();
    for enabled in [true, false] {
        settings.public_convert_enabled = enabled;
        state.set_settings(settings.clone());
        for method in [Method::GET, Method::HEAD, Method::POST] {
            let response = client.request(method, format!("{public_base}/__sg/f/token"))
                .send().await.unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
        }
    }
}

#[tokio::test]
async fn public_rule_inspection_exposes_only_public_config_and_reports() {
    fn local_entry(report: &serde_json::Value) -> &serde_json::Value {
        report["entries"]
            .as_array().unwrap().iter()
            .find(|entry| entry["payload"] == "cn-game-cdn-direct")
            .expect("local ruleset reference")
    }

    let fixture = r#"[custom]
ruleset=Proxy,[]DOMAIN-SUFFIX,example.org
ruleset=Proxy,[]FINAL
custom_proxy_group=Proxy`select`.*
"#;
    let (state, public_base, admin_base, client) = test_admin_state().await;
    let mut settings = (*state.get_settings()).clone();
    settings.public_base_url.clear();
    assert!(!settings.remote_configs.is_empty());
    settings.remote_configs[0].label = "公开展示规则".into();
    settings.remote_configs.push(crate::models::RemoteConfigItem {
        group: "静态".into(),
        label: "静态 ACL".into(),
        url: "https://example.com/ACL4SSR_Online.ini".into(),
        tags: vec![],
        is_default: false,
        builtin_id: None,
        dynamic_rule_id: None,
    });
    let default_rule = settings
        .dynamic_rules
        .iter()
        .find(|rule| rule.id == "cm-online-full-cf")
        .cloned()
        .expect("default rule");
    let mut private_rule = default_rule.clone();
    private_rule.id = "dyn-private".into();
    private_rule.name = "仅内部规则".into();
    private_rule.status = "published".into();
    private_rule.published_at = Some(default_rule.published_at.unwrap_or(1));
    let mut draft_rule = default_rule.clone();
    draft_rule.id = "dyn-draft".into();
    draft_rule.name = "草稿规则".into();
    draft_rule.status = "draft".into();
    draft_rule.published_at = None;
    settings.dynamic_rules.push(private_rule);
    settings.dynamic_rules.push(draft_rule);
    state.set_settings(settings);

    let sources_res = client
        .get(format!("{public_base}/api/public/rules/inspect/sources"))
        .send()
        .await
        .unwrap();
    assert_eq!(sources_res.status(), StatusCode::OK);
    let sources: serde_json::Value = sources_res.json().await.unwrap();
    let targets = sources["targets"].as_array().unwrap();
    assert!(targets.iter().any(|target| {
        target["kind"] == "rule"
            && target["ruleId"] == "cm-online-full-cf"
            && target["label"] == "公开展示规则"
    }));
    assert!(targets.iter().any(|target| {
        target["kind"] == "public"
            && target["url"]
                .as_str()
                .unwrap_or("")
                .contains("ACL4SSR_Online.ini")
    }));
    assert!(
        !targets
            .iter()
            .any(|target| target["label"] == "仅内部规则" || target["label"] == "草稿规则")
    );

    let report_res = client
        .post(format!("{public_base}/api/public/rules/inspect"))
        .json(&json!({ "ruleId": "cm-online-full-cf" }))
        .send()
        .await
        .unwrap();
    assert_eq!(report_res.status(), StatusCode::OK);
    let report: serde_json::Value = report_res.json().await.unwrap();
    assert_eq!(report["targetKind"], "internal");
    assert_eq!(report["name"], "公开展示规则");
    assert_eq!(report["status"], "published");
    let policies = report["summary"]["dynamicPolicy"]["items"]
        .as_array()
        .unwrap();
    assert!(policies.iter().any(|item| item["id"] == "regionGroups"));
    assert!(policies.iter().any(|item| item["id"] == "preventDnsLeak"));
    let set_url = format!("{public_base}/rulesets/cn-game-cdn-direct.list");
    assert_eq!(local_entry(&report)["value"], set_url);
    assert_eq!(local_entry(&report)["sourceLabel"], set_url);
    assert!(!report.to_string().contains("ruleset:cn-game-cdn-direct"));
    assert!(report["capabilities"].as_array().unwrap().len() > 3);

    for hidden_id in ["dyn-private", "dyn-draft"] {
        let hidden = client
            .post(format!("{public_base}/api/public/rules/inspect"))
            .json(&json!({ "ruleId": hidden_id }))
            .send()
            .await
            .unwrap();
        assert_eq!(hidden.status(), StatusCode::NOT_FOUND, "{hidden_id}");
    }

    let mut settings = (*state.get_settings()).clone();
    // The host and prefix must not introduce streaming or region tags into the report.
    settings.public_base_url = "https://netflix.example.test/japan/".into();
    state.set_settings(settings);
    let local_url_res = client
        .post(format!("{public_base}/api/public/rules/inspect"))
        .json(&json!({ "url": "https://rules.subgate.invalid/__sg/rules/cm-online-full-cf.ini" }))
        .send()
        .await
        .unwrap();
    assert_eq!(local_url_res.status(), StatusCode::OK);
    let local_url_report: serde_json::Value = local_url_res.json().await.unwrap();
    assert_eq!(local_url_report["targetKind"], "internal");
    assert_eq!(local_url_report["name"], "公开展示规则");
    assert_eq!(local_url_report["status"], "published");
    assert_eq!(
        local_url_report["summary"]["dynamicPolicy"],
        report["summary"]["dynamicPolicy"]
    );
    assert_eq!(
        local_entry(&local_url_report)["value"],
        "https://netflix.example.test/japan/rulesets/cn-game-cdn-direct.list"
    );
    assert_eq!(local_entry(&local_url_report)["tags"], local_entry(&report)["tags"]);

    let mut set = state.db.get_rule_set("cn-game-cdn-direct").unwrap().unwrap();
    set.behavior = "domain".into();
    set.content = "example.test".into();
    state.db.upsert_rule_set(&set).unwrap();
    let draft = "[custom]
ruleset=DIRECT,ruleset:cn-game-cdn-direct
ruleset=DIRECT,https://example.test/other.list
ruleset=DIRECT,[]FINAL
";
    let inspect_draft = || client
        .post(format!("{public_base}/api/public/rules/inspect"))
        .json(&json!({"content": draft}));
    let classical_url = "https://netflix.example.test/japan/rulesets/cn-game-cdn-direct.classical.list";
    let shared: serde_json::Value = inspect_draft().send().await.unwrap().json().await.unwrap();
    assert_eq!(local_entry(&shared)["value"], classical_url);
    assert_eq!(shared["entries"][1]["value"], "https://example.test/other.list");
    assert_eq!(shared["entries"][2]["value"], "FINAL");

    state.db.set_rule_set_sharing(&set.id, false).unwrap();
    let admin_report: serde_json::Value = client
        .post(format!("{admin_base}/api/admin/rules/inspect"))
        .bearer_auth("test-admin-secret")
        .json(&json!({"content": draft}))
        .send()
        .await.unwrap()
        .json()
        .await.unwrap();
    assert_eq!(local_entry(&admin_report)["value"], classical_url);
    let public_report: serde_json::Value = inspect_draft().send().await.unwrap().json().await.unwrap();
    assert_eq!(local_entry(&public_report)["value"], "cn-game-cdn-direct");
    assert!(!public_report.to_string().contains(classical_url));

    for hidden_url in [
        "https://rules.subgate.invalid/__sg/rules/dyn-private.ini",
        "https://rules.subgate.invalid/__sg/rules/dyn-draft.ini",
    ] {
        let hidden = client
            .post(format!("{public_base}/api/public/rules/inspect"))
            .json(&json!({ "url": hidden_url }))
            .send()
            .await
            .unwrap();
        assert_eq!(hidden.status(), StatusCode::NOT_FOUND, "{hidden_url}");
    }

    let external_res = client
        .post(format!("{public_base}/api/public/rules/inspect"))
        .json(&json!({ "content": fixture, "name": "外部测试" }))
        .send()
        .await
        .unwrap();
    assert_eq!(external_res.status(), StatusCode::OK);
    let external: serde_json::Value = external_res.json().await.unwrap();
    assert_eq!(external["targetKind"], "external");
    assert_eq!(external["name"], "外部测试");
    assert_eq!(external["summary"]["format"], "ini");
    assert!(external["summary"].get("dynamicPolicy").is_none());
    assert_eq!(external["summary"]["dynamicFeatures"], json!([]));

    let invalid = client
        .post(format!("{public_base}/api/public/rules/inspect"))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);

    let mut disabled = (*state.get_settings()).clone();
    disabled.public_page_enabled = false;
    state.set_settings(disabled);
    assert_eq!(
        client
            .get(format!("{public_base}/api/public/rules/inspect/sources"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client
            .post(format!("{public_base}/api/public/rules/inspect"))
            .json(&json!({ "ruleId": "cm-online-full-cf" }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn inspect_unsaved_policy_is_admin_only_and_does_not_change_published_rules() {
    let (state, public_base, admin_base, client) = test_admin_state().await;
    let saved = state.get_settings();
    let mut draft = saved.dynamic_rules[0].clone();
    draft.profile.region_groups_enabled = false;
    draft.profile.auto_rename_nodes = true;
    draft.profile.node_rename_style = crate::region_policy::NodeRenameStyle::EntryPrefix;
    draft.profile.prevent_dns_leak = false;
    draft.profile.drop_direct_only_groups = false;
    let input = json!({"draft": {"name": "Unsaved", "spec": draft.spec, "profile": draft.profile}});
    let report = client
        .post(format!("{admin_base}/api/admin/rules/inspect"))
        .bearer_auth("test-admin-secret")
        .json(&input)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(report["name"], "Unsaved");
    assert_eq!(report["status"], "draft");
    assert_eq!(
        report["summary"]["dynamicFeatures"],
        json!(["nodeEntryPrefix"])
    );
    assert_eq!(
        report["summary"]["dynamicPolicy"]["items"][0]["id"],
        "nodeEntryPrefix"
    );
    assert_eq!(state.get_settings().dynamic_rules, saved.dynamic_rules);

    let denied = client
        .post(format!("{public_base}/api/public/rules/inspect"))
        .json(&input)
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::BAD_REQUEST);

    let mut settings = (*saved).clone();
    settings.builtin_rules_enabled = true;
    settings.rule_postprocess = draft.profile;
    settings.rule_postprocess.extra_rules = vec!["DOMAIN,private.example.test,DIRECT".into()];
    state.set_settings(settings);
    let legacy = client
        .post(format!("{public_base}/api/public/rules/inspect"))
        .json(&json!({"url": "/__sg/rules/subgate-online-full-cf.ini"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(
        legacy["summary"]["dynamicFeatures"],
        json!(["nodeEntryPrefix", "extraRules"])
    );
    assert!(!legacy.to_string().contains("private.example.test"));
}

#[tokio::test]
async fn public_service_switches_return_404_for_disabled_entrypoints() {
    use axum::routing::get as axum_get;
    let upstream_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v0.9.0" }))
        .route("/sub", axum_get(|| async { "proxies:\n  - name: ok\n" }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, upstream_router).await.unwrap();
    });

    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.db_path = ":memory:".into();
    cfg.admin_password = Some("test-admin-secret".into());
    cfg.dev_public_url = None;
    cfg.dev_frontend_url = None;
    cfg.default_settings = RuntimeSettings {
        node_mask_enabled: false, // This mock only implements ordinary /sub forwarding.
        rate_limit_enabled: false,
        geo_mode: "off".into(),
        ..RuntimeSettings::default()
    };
    let state = AppState::new(cfg).unwrap();
    state
        .db
        .insert_backend("mock", &format!("http://{upstream_addr}"), "", 1, true, false, None, "", "")
        .unwrap();
    crate::admin::reload_pool_from_db(&state).unwrap();
    let (public_base, admin_base) = spawn_dual(state).await;
    let client = Client::new();
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let sub_url = format!(
        "{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub"
    );
    let short_target = "/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub";

    // Defaults: all public services are reachable and exposed in admin settings.
    let mut settings: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/settings")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(settings["publicPageEnabled"], true);
    assert_eq!(settings["publicConvertEnabled"], true);
    assert_eq!(settings["publicAggregationEnabled"], true);
    assert_eq!(settings["shortLinkEnabled"], true);
    assert_eq!(
        client.get(format!("{public_base}/")).send().await.unwrap().status(),
        StatusCode::OK
    );
    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(public_config["convertEnabled"], true);
    assert_eq!(public_config["shortLink"]["enabled"], true);
    assert_eq!(public_config["shortLink"]["serviceEnabled"], true);
    assert_eq!(public_config["shortLink"]["disabledReason"], "");
    assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::OK);
    let created: serde_json::Value = client
        .post(format!("{public_base}/api/public/short-links"))
        .json(&json!({ "targetPath": short_target }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let code = created["code"].as_str().unwrap().to_string();
    assert_eq!(
        client.get(format!("{public_base}/d/{code}")).send().await.unwrap().status(),
        StatusCode::OK
    );

    // Closing only the public page hides /, /ui/*, /api/public/config and the public
    // short-link creation API while conversion and existing short links keep working.
    settings["publicPageEnabled"] = json!(false);
    let saved = auth(client.put(format!("{admin_base}/api/admin/settings")))
        .json(&settings)
        .send()
        .await
        .unwrap();
    assert_eq!(saved.status(), StatusCode::OK);
    let page = client
        .get(format!("{public_base}/"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(page.status(), StatusCode::NOT_FOUND);
    assert!(page.headers().get("content-type").unwrap().to_str().unwrap().contains("text/html"));
    assert_eq!(page.headers().get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(page.headers().get("access-control-allow-origin").unwrap(), "*");
    assert!(page.text().await.unwrap().contains("404"));
    assert_eq!(
        client.get(format!("{public_base}/ui/missing.js")).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.get(format!("{public_base}/api/public/config")).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": short_target }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.get(format!("{public_base}/d/{code}")).send().await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::OK);
    assert_eq!(
        client.get(format!("{public_base}/version")).send().await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        client.get(format!("{public_base}/healthz")).send().await.unwrap().status(),
        StatusCode::OK
    );

    // Closing conversion APIs also hides short links and short-link creation.
    settings["publicPageEnabled"] = json!(true);
    settings["publicConvertEnabled"] = json!(false);
    auth(client.put(format!("{admin_base}/api/admin/settings")))
        .json(&settings)
        .send()
        .await
        .unwrap();
    assert_eq!(
        client.get(format!("{public_base}/")).send().await.unwrap().status(),
        StatusCode::OK
    );
    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(public_config["convertEnabled"], false);
    assert_eq!(public_config["shortLink"]["enabled"], false);
    assert_eq!(public_config["shortLink"]["serviceEnabled"], true);
    assert_eq!(public_config["shortLink"]["disabledReason"], "convert_disabled");
    assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    assert_eq!(
        client.get(format!("{public_base}/convert?target=clash&url=https%3A%2F%2Fexample.com%2Fsub")).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.request(reqwest::Method::OPTIONS, format!("{public_base}/sub")).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.get(format!("{public_base}/d/{code}")).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": short_target }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.get(format!("{public_base}/version")).send().await.unwrap().status(),
        StatusCode::OK
    );

    // Closing only the short link service hides /d and public creation while /sub remains available.
    settings["publicConvertEnabled"] = json!(true);
    settings["shortLinkEnabled"] = json!(false);
    auth(client.put(format!("{admin_base}/api/admin/settings")))
        .json(&settings)
        .send()
        .await
        .unwrap();
    assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::OK);
    assert_eq!(
        client.get(format!("{public_base}/d/{code}")).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.post(format!("{public_base}/api/public/short-links"))
            .json(&json!({ "targetPath": short_target }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        client.get(format!("{public_base}/")).send().await.unwrap().status(),
        StatusCode::OK
    );
    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(public_config["convertEnabled"], true);
    assert_eq!(public_config["shortLink"]["enabled"], false);
    assert_eq!(public_config["shortLink"]["serviceEnabled"], false);
    assert_eq!(public_config["shortLink"]["disabledReason"], "short_link_disabled");

    // 聚合订阅独立受对应开关控制，关闭后仅隐藏自身入口。
    settings["shortLinkEnabled"] = json!(true);
    settings["publicAggregationEnabled"] = json!(false);
    auth(client.put(format!("{admin_base}/api/admin/settings")))
        .json(&settings)
        .send()
        .await
        .unwrap();
    assert_eq!(
        client.get(format!("{public_base}/agg/token")).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(client.get(&sub_url).send().await.unwrap().status(), StatusCode::OK);
}

#[tokio::test]
async fn public_proxy_blocks_private_and_metadata_targets_by_default() {
    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_host = "127.0.0.1".into();
    cfg.admin_port = 0;
    cfg.db_path = ":memory:".into();
    cfg.dev_frontend_url = None;
    cfg.dev_public_url = None;
    cfg.allow_private_outbound = false;
    cfg.default_settings.rate_limit_enabled = false;
    cfg.default_settings.geo_mode = "off".into();
    let state = AppState::new(cfg).unwrap();
    let (public_base, _admin_base) = spawn_dual(state).await;
    let client = Client::new();
    let encode = |url: &str| {
        url::form_urlencoded::byte_serialize(url.as_bytes()).collect::<String>()
    };
    for (target, expected_code, expected_msg) in [
        (
            "http://127.0.0.1:9/sub",
            "ssrf_private_blocked",
            "Target URL points to a local, private, or protected network.",
        ),
        (
            "http://169.254.169.254/latest/meta-data",
            "ssrf_metadata_blocked",
            "Target URL points to a protected metadata service.",
        ),
        (
            "http://localhost/sub",
            "ssrf_private_blocked",
            "Target URL points to a local, private, or protected network.",
        ),
    ] {
        let res = client
            .get(format!("{public_base}/sub?target=clash&url={}", encode(target)))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{target}");
        let body: serde_json::Value = res.json().await.unwrap();
        assert_eq!(body["code"], expected_code, "{target}: {body}");
        assert_eq!(body["error"], expected_msg, "{target}: {body}");
        assert_eq!(body["status"], 400, "{target}: {body}");
    }
}

#[tokio::test]
async fn public_endpoints_return_json_bad_request_and_gate_project_rules() {
    let (state, public_base, _admin_base, client) = test_admin_state().await;
    for path in [
        "/api/public/short-links",
        "/api/public/preview",
        "/api/public/rules/inspect",
    ] {
        let res = client
            .post(format!("{public_base}{path}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body("{bad json")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{path}");
        let body: serde_json::Value = res.json().await.unwrap();
        assert_eq!(body["code"], "bad_request", "{path}: {body}");
        assert_eq!(body["status"], 400, "{path}: {body}");
    }

    let mut disabled = (*state.get_settings()).clone();
    disabled.public_page_enabled = false;
    state.set_settings(disabled);
    let gated = client
        .get(format!("{public_base}/api/public/project-rules"))
        .send()
        .await
        .unwrap();
    assert_eq!(gated.status(), StatusCode::NOT_FOUND);
}
