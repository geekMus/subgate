use super::*;

#[tokio::test]
async fn builtin_rule_ini_route_and_public_config_value() {
    let (state, public_base, _admin_base, client) = test_admin_state().await;
    let route = "/__sg/rules/subgate-online-full-cf.ini";
    let res = client
        .get(format!("{public_base}{route}"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let etag = res
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .unwrap()
        .to_string();
    assert_eq!(
        res.headers().get("content-type").and_then(|value| value.to_str().ok()),
        Some("text/plain; charset=utf-8")
    );
    let body = res.text().await.unwrap();
    assert!(body.contains("custom_proxy_group=🚀 节点选择"));
    assert!(body.contains("ruleset=🎯 全球直连"));
    let cached = client
        .get(format!("{public_base}{route}"))
        .header("if-none-match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);

    let mut settings = (*state.get_settings()).clone();
    settings.public_base_url = "https://sub.example.com".into();
    state.set_settings(settings);
    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        public_config["remoteConfigs"][0]["options"][0]["value"],
        "https://sub.example.com/__sg/rules/cm-online-full-cf.ini"
    );
    assert_eq!(public_config["remoteConfigs"][0]["options"][0]["dynamic"], true);

    let mut settings = (*state.get_settings()).clone();
    settings.builtin_rules_enabled = false;
    state.set_settings(settings);
    let disabled = client
        .get(format!("{public_base}{route}"))
        .send()
        .await
        .unwrap();
    assert_eq!(disabled.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn default_rule_library_inspection_sources_and_deletion_flow() {
    let fixture = r#"[custom]
ruleset=Proxy,[]DOMAIN-SUFFIX,example.org
ruleset=Proxy,[]FINAL
custom_proxy_group=Proxy`select`.*
"#;
    let rule_router = Router::new().route(
        "/rules.ini",
        axum_get(move || async move {
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/plain; charset=utf-8")
                .body(Body::from(fixture))
                .unwrap()
        }),
    );
    let rule_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rule_addr = rule_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(rule_listener, rule_router).await.unwrap();
    });

    let (_state, public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    let rules: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/rules")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let default_rule = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|rule| rule["id"] == "cm-online-full-cf")
        .expect("default rule seeded in library");
    assert_eq!(default_rule["status"], "published");
    assert_eq!(default_rule["publicGroups"], json!(["内置规则"]));

    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let default_option = &public_config["remoteConfigs"][0]["options"][0];
    assert_eq!(
        default_option["label"],
        crate::rule_center::default_rule_name()
    );
    assert_eq!(default_option["dynamic"], true);
    assert!(default_option["value"]
        .as_str()
        .unwrap()
        .ends_with("/__sg/rules/cm-online-full-cf.ini"));

    let local_url = format!("http://{rule_addr}/rules.ini");
    let mut settings: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    settings["remoteConfigs"].as_array_mut().unwrap().push(json!({
        "group": "自建规则",
        "label": "本地测试规则",
        "url": local_url,
        "tags": []
    }));
    let saved = auth(client.put(format!("{admin_base}/api/admin/settings")))
        .json(&settings)
        .send()
        .await
        .unwrap();
    assert_eq!(saved.status(), StatusCode::OK);

    let inspect_sources: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/rules/inspect/sources")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let targets = inspect_sources["targets"].as_array().unwrap();
    assert!(targets
        .iter()
        .any(|target| target["kind"] == "rule" && target["ruleId"] == "cm-online-full-cf"));
    assert!(targets.iter().any(|target| {
        target["kind"] == "public"
            && target["label"] == "本地测试规则"
            && target["url"] == local_url
    }));

    let inspected_default: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/inspect"))
            .json(&json!({ "ruleId": "cm-online-full-cf" })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(inspected_default["targetKind"], "internal");
    assert_eq!(
        inspected_default["name"],
        crate::rule_center::default_rule_name()
    );

    let inspected_public: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/inspect"))
            .json(&json!({ "url": local_url, "name": "本地测试规则" })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(inspected_public["name"], "本地测试规则");
    assert_eq!(inspected_public["summary"]["format"], "ini");
    assert_eq!(inspected_public["routing"]["finalTarget"], "Proxy");
    assert!(inspected_public["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["value"] == "DOMAIN-SUFFIX,example.org"));

    let deleted: serde_json::Value = auth(
        client.delete(format!("{admin_base}/api/admin/rules/cm-online-full-cf")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(deleted["ok"], true);
    assert_eq!(deleted["removedPublicEntries"], 1);
    let settings_after: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert!(settings_after["dynamicRules"]
        .as_array()
        .unwrap()
        .iter()
        .all(|rule| rule["id"] != "cm-online-full-cf"));
    assert!(settings_after["remoteConfigs"]
        .as_array()
        .unwrap()
        .iter()
        .all(|item| item["dynamicRuleId"] != "cm-online-full-cf"));

    let restored: serde_json::Value = auth(
        client.post(format!("{admin_base}/api/admin/rules/restore-preset")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(restored["id"], "cm-online-full-cf");
    assert_eq!(restored["name"], crate::rule_center::default_rule_name());
    assert_eq!(restored["status"], "published");
    assert_eq!(restored["publicGroups"], json!(["内置规则"]));

    let public_after_restore: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let restored_option = &public_after_restore["remoteConfigs"][0]["options"][0];
    assert_eq!(
        restored_option["label"],
        crate::rule_center::default_rule_name()
    );
    assert_eq!(restored_option["dynamic"], true);

    let settings_restored: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert!(settings_restored["dynamicRules"]
        .as_array()
        .unwrap()
        .iter()
        .any(|rule| rule["id"] == "cm-online-full-cf"));
}

#[tokio::test]
async fn builtin_rule_request_rewrites_config_and_applies_policy() {
    let fixture = r#"proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: 81.2.69.141
    port: 443
  - name: "TR Istanbul"
    type: vless
    server: 81.2.69.142
    port: 443
  - name: "node-in-01"
    type: vless
    server: 81.2.69.143
    port: 443
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "DIRECT"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#;
    let seen_config = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_clone = Arc::clone(&seen_config);
    let upstream_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
        .route(
            "/sub",
            axum_get(move |axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| {
                let seen = Arc::clone(&seen_clone);
                async move {
                    if let Some(config) = q.get("config") {
                        seen.lock().unwrap().push(config.clone());
                    }
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "text/yaml; charset=utf-8")
                        .body(Body::from(fixture))
                        .unwrap()
                }
            }),
        );
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(upstream_listener, upstream_router).await.unwrap();
    });

    let (state, public_base, admin_base, client) = test_admin_state().await;
    {
        // Use the same GeoIP cache path as real conversions, without DNS or external services.
        for (ip, iso2) in [("81.2.69.141", "DE"), ("81.2.69.142", "TR"), ("81.2.69.143", "IN")] {
            let info = crate::models::IpGeoInfo {
                ip: ip.into(), country_code: Some(iso2.into()),
                source: Some("consensus:test".into()), ..Default::default()
            };
            state.db.save_ip_geo(ip, &info, crate::db::now_ms()).unwrap();
        }
        let mut settings = (*state.get_settings()).clone();
        settings.node_mask_enabled = false; // Verify the forwarded mirror config URL.
        settings.geo_mode = "local".into();
        settings.region_policy_geo_fallback = true;
        state.set_settings(settings);
    }
    seed_test_backend(&state, "mock", &format!("http://{upstream_addr}"), "");

    let config = "https://rules.subgate.invalid/__sg/rules/subgate-online-full-cf.ini";
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    serializer.append_pair("target", "clash");
    serializer.append_pair("url", "https://sub.example.com/sub");
    serializer.append_pair("config", config);
    let query = serializer.finish();
    let res = client
        .get(format!("{public_base}/sub?{query}"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.text().await.unwrap();
    assert!(body.contains("🇩🇪 德国节点"), "{body}");
    assert!(body.contains("🇹🇷 土耳其节点"), "{body}");
    assert!(body.contains("🇮🇳 印度节点"), "{body}");
    let doc: serde_yaml::Value = serde_yaml::from_str(&body).unwrap();
    let groups = doc.get("proxy-groups").and_then(serde_yaml::Value::as_sequence).unwrap();
    let main = groups
        .iter()
        .find(|group| group.get("name").and_then(serde_yaml::Value::as_str) == Some("🚀 节点选择"))
        .and_then(|group| group.get("proxies"))
        .and_then(serde_yaml::Value::as_sequence)
        .unwrap();
    let main_names: Vec<&str> = main.iter().filter_map(serde_yaml::Value::as_str).collect();
    for expected in ["🇩🇪 德国节点", "🇹🇷 土耳其节点", "🇮🇳 印度节点"] {
        assert!(main_names.contains(&expected), "{main_names:?}");
    }
    let configs = seen_config.lock().unwrap().clone();
    assert_eq!(configs.len(), 1);
    assert_eq!(configs[0], crate::builtin_rules::ACL4SSR_ONLINE_FULL_CF_SOURCE);

    assert_eq!(state.metrics.region_policy_applied_total.load(Ordering::Relaxed), 1);
    assert_eq!(state.metrics.region_policy_groups_created_total.load(Ordering::Relaxed), 3);

    let diagnostics: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/region-diagnostics"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let entries = diagnostics["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    let report = &entries[0]["report"];
    assert_eq!(report["ruleId"], "subgate-online-full-cf");
    assert_eq!(report["countryCounts"]["DE"], 1);
    assert_eq!(report["countryCounts"]["TR"], 1);
    assert_eq!(report["countryCounts"]["IN"], 1);
    assert_eq!(report["groupsCreated"].as_array().unwrap().len(), 3);
    assert_eq!(report["sourceCounts"]["fallback"], 0);
    assert_eq!(report["sourceCounts"]["serverGeo"], 3);
    let raw = diagnostics.to_string();
    assert!(!raw.contains("🇩🇪 德国 01"));
    assert!(!raw.contains("81.2.69.141"));
}

#[tokio::test]
async fn builtin_rule_region_policy_trusts_mmdb_not_the_flag_or_alias() {
    let fixture = r#"proxies:
  - name: "🇯🇵 日本 Tokyo 01"
    type: vless
    server: 81.2.69.142
    port: 443
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇭🇰 香港节点", "DIRECT"]
  - name: "🇭🇰 香港节点"
    type: url-test
    proxies: []
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - MATCH,🚀 节点选择
"#;
    let upstream_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
        .route(
            "/sub",
            axum_get(move || async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/yaml; charset=utf-8")
                    .body(Body::from(fixture))
                    .unwrap()
            }),
        );
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(upstream_listener, upstream_router).await.unwrap();
    });
    let (state, public_base, _admin_base, client) = test_admin_state().await;
    seed_test_backend(&state, "mock", &format!("http://{upstream_addr}"), "");
    let db_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("server/tests/fixtures/GeoIP2-City-Test.mmdb")
        .to_string_lossy()
        .into_owned();
    let mut settings = (*state.get_settings()).clone();
    settings.geo_mode = "local".into();
    settings.node_mask_enabled = false; // Apply GeoIP policy to the mock converter's document.
    settings.geo_local_db_path = db_path;
    settings.region_policy_geo_fallback = true;
    settings.rule_postprocess.region_aliases = vec![crate::region_policy::RegionAliasRule {
        token: "Tokyo".into(), iso2: "JP".into(),
    }];
    state.set_settings(settings);

    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    serializer.append_pair("target", "clash");
    serializer.append_pair("url", "https://sub.example.com/sub");
    serializer.append_pair(
        "config",
        "https://rules.subgate.invalid/__sg/rules/subgate-online-full-cf.ini",
    );
    let query = serializer.finish();
    let res = client
        .get(format!("{public_base}/sub?{query}"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.text().await.unwrap();
    assert!(body.contains("🇬🇧 英国节点"), "{body}");
    assert!(body.contains("🇯🇵 日本 Tokyo 01"), "{body}");
    assert!(!body.contains("🇯🇵 日本节点"), "{body}");
    let doc: serde_yaml::Value = serde_yaml::from_str(&body).unwrap();
    let uk = doc["proxy-groups"].as_sequence().unwrap().iter()
        .find(|group| group["name"] == "🇬🇧 英国节点").unwrap();
    assert_eq!(uk["proxies"][0], "🇯🇵 日本 Tokyo 01");
    assert_eq!(state.metrics.region_geo_lookups_total.load(Ordering::Relaxed), 1);
    assert_eq!(
        state.metrics.region_geo_cache_hits_total.load(Ordering::Relaxed),
        0
    );

    let cached = client
        .get(format!("{public_base}/sub?{query}"))
        .send()
        .await
        .unwrap();
    assert!(cached.text().await.unwrap().contains("🇬🇧 英国节点"));
    assert_eq!(state.metrics.region_geo_lookups_total.load(Ordering::Relaxed), 1);
    assert_eq!(
        state.metrics.region_geo_cache_hits_total.load(Ordering::Relaxed),
        1
    );

    let mut settings = (*state.get_settings()).clone();
    settings.region_policy_geo_fallback = false;
    state.set_settings(settings);
    let disabled = client
        .get(format!("{public_base}/sub?{query}"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(disabled.contains("🌐 其他节点"), "{disabled}");
    assert!(!disabled.contains("🇬🇧 英国节点"), "{disabled}");
    assert!(!disabled.contains("🇯🇵 日本节点"), "{disabled}");
}

#[tokio::test]
async fn degraded_geo_enrichment_skips_response_cache() {
    let fixture = r#"proxies:
  - name: "Unresolved Node"
    type: vless
    server: unresolvable-node.invalid
    port: 443
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["DIRECT"]
rules:
  - MATCH,🚀 节点选择
"#;
    let upstream_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
        .route(
            "/sub",
            axum_get(move || async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/yaml; charset=utf-8")
                    .body(Body::from(fixture))
                    .unwrap()
            }),
        );
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(upstream_listener, upstream_router).await.unwrap();
    });
    let (state, public_base, _admin_base, client) = test_admin_state().await;
    seed_test_backend(&state, "mock", &format!("http://{upstream_addr}"), "");
    let mut settings = (*state.get_settings()).clone();
    settings.geo_mode = "online".into();
    settings.node_mask_enabled = false;
    settings.region_policy_geo_fallback = true;
    state.set_settings(settings);

    let mut routing = (*state.pool.routing()).clone();
    routing.cache_enabled = true;
    routing.cache_ttl_sec = 300;
    state.pool.set_routing(routing);

    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    serializer.append_pair("target", "clash");
    serializer.append_pair("url", "https://sub.example.com/sub");
    serializer.append_pair(
        "config",
        "https://rules.subgate.invalid/__sg/rules/subgate-online-full-cf.ini",
    );
    let query = serializer.finish();

    let first = client
        .get(format!("{public_base}/sub?{query}"))
        .send()
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let body = first.text().await.unwrap();
    assert!(body.contains("🌐 其他节点"), "{body}");
    assert_eq!(state.metrics.cache_misses.load(Ordering::Relaxed), 1);
    assert_eq!(state.metrics.cache_hits.load(Ordering::Relaxed), 0);

    let second = client
        .get(format!("{public_base}/sub?{query}"))
        .send()
        .await
        .unwrap();
    assert_eq!(second.status(), StatusCode::OK);
    assert_eq!(state.metrics.cache_misses.load(Ordering::Relaxed), 2);
    assert_eq!(state.metrics.cache_hits.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn region_policy_settings_validate_and_persist() {
    let (state, public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let mut settings: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    settings["publicBaseUrl"] = json!("https://sub.example.com");
    settings["builtinFetchMode"] = json!("mirror");
    settings["regionPolicyGeoFallback"] = json!(false);
    settings["regionPolicyConflict"] = json!("geo_first");
    settings["regionPriority"] = json!(["tr", " IN ", "TR"]);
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
    assert_eq!(saved["builtinFetchMode"], "mirror");
    assert_eq!(saved["regionPolicyGeoFallback"], false);
    assert!(saved.get("regionPolicyConflict").is_none());
    assert_eq!(saved["regionPriority"], json!(["TR", "IN"]));

    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        public_config["remoteConfigs"][0]["options"][0]["value"],
        "https://sub.example.com/__sg/rules/cm-online-full-cf.ini"
    );

    for (key, value) in [
        ("regionPriority", json!(["ZZ"])),
        ("builtinFetchMode", json!("invalid")),
        ("publicBaseUrl", json!("https://sub.example.com/path")),
    ] {
        let mut bad = saved.clone();
        bad[key] = value;
        let rejected = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&bad)
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST, "{key}");
    }
    assert_eq!(
        state.get_settings().region_priority,
        vec!["TR".to_string(), "IN".to_string()]
    );
}

#[tokio::test]
async fn rule_postprocess_defaults_and_settings_validation_persist() {
    let (state, _public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    let unauthorized = client
        .get(format!("{admin_base}/api/admin/rule-postprocess/defaults"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let defaults: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/rule-postprocess/defaults")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let profile = &defaults["defaults"];
    assert_eq!(profile["baseSource"], "builtin");
    assert_eq!(profile["regionGroupsEnabled"], true);
    assert_eq!(profile["autoRenameNodes"], false);
    assert_eq!(profile["nodeRenameStyle"], "numbered");
    assert!(profile["regionNamingFormat"]
        .as_str()
        .unwrap()
        .contains("{flag}"));
    assert_eq!(profile["regionFallbackEnabled"], true);
    assert_eq!(profile["regionPruneUnused"], true);
    assert_eq!(profile["regionGroupTemplate"]["type"], "url-test");
    assert!(!profile["regionSelectors"]["all"].as_array().unwrap().is_empty());
    assert_eq!(
        profile["regionSelectors"]["preferred"]["📺 巴哈姆特"],
        json!(["TW"])
    );

    let mut settings: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    settings["rulePostprocess"]["baseSource"] = json!("upstream");
    settings["rulePostprocess"]["regionGroupsEnabled"] = json!(false);
    settings["rulePostprocess"]["autoRenameNodes"] = json!(true);
    settings["rulePostprocess"]["nodeRenameStyle"] = json!("entryPrefix");
    settings["rulePostprocess"]["upstreamUrl"] =
        json!(" https://rules.example.com/custom.ini ");
    settings["rulePostprocess"]["regionNamingFormat"] = json!(" [{iso}] {name_en} ");
    settings["rulePostprocess"]["regionFallbackName"] = json!(" Other ");
    settings["rulePostprocess"]["regionFallbackEnabled"] = json!(false);
    settings["rulePostprocess"]["regionPruneUnused"] = json!(false);
    settings["rulePostprocess"]["regionGroupTemplate"] = json!({
        "type": "fallback",
        "url": "https://example.com/204",
        "interval": 120,
        "timeout": 10,
        "tolerance": 100
    });
    settings["rulePostprocess"]["regionSelectors"]["preferred"] =
        json!({"🚀 节点选择": ["hk", " jp "]});
    settings["rulePostprocess"]["regionAliases"] =
        json!([{"token": " Hinet ", "iso2": "tw"}]);
    settings["rulePostprocess"]["extraRules"] = json!([
        " DOMAIN-SUFFIX,example.com,🚀 节点选择 ",
        "DOMAIN-SUFFIX,example.com,🚀 节点选择",
        ""
    ]);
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
    assert_eq!(saved["rulePostprocess"]["baseSource"], "upstream");
    assert_eq!(saved["rulePostprocess"]["regionGroupsEnabled"], false);
    assert_eq!(saved["rulePostprocess"]["autoRenameNodes"], true);
    assert_eq!(saved["rulePostprocess"]["nodeRenameStyle"], "entryPrefix");
    assert_eq!(
        saved["rulePostprocess"]["upstreamUrl"],
        "https://rules.example.com/custom.ini"
    );
    assert_eq!(
        saved["rulePostprocess"]["regionNamingFormat"],
        "[{iso}] {name_en}"
    );
    assert_eq!(saved["rulePostprocess"]["regionFallbackName"], "Other");
    assert_eq!(saved["rulePostprocess"]["regionFallbackEnabled"], false);
    assert_eq!(saved["rulePostprocess"]["regionPruneUnused"], false);
    assert_eq!(
        saved["rulePostprocess"]["regionGroupTemplate"]["type"],
        "fallback"
    );
    assert_eq!(
        saved["rulePostprocess"]["regionSelectors"]["preferred"]["🚀 节点选择"],
        json!(["HK", "JP"])
    );
    assert_eq!(
        saved["rulePostprocess"]["regionAliases"],
        json!([{"token": "Hinet", "iso2": "TW"}])
    );
    assert_eq!(
        saved["rulePostprocess"]["extraRules"],
        json!(["DOMAIN-SUFFIX,example.com,🚀 节点选择"])
    );

    let live = state.get_settings();
    assert_eq!(live.rule_postprocess.base_source, "upstream");
    assert_eq!(
        live.rule_postprocess.region_selectors.preferred["🚀 节点选择"],
        vec!["HK".to_string(), "JP".to_string()]
    );
    let reloaded = state
        .db
        .load_settings(&crate::models::RuntimeSettings::default());
    assert_eq!(reloaded.rule_postprocess, live.rule_postprocess);

    for (key, value) in [
        ("baseSource", json!("invalid")),
        ("upstreamUrl", json!("ftp://rules.example.com/custom.ini")),
        ("regionNamingFormat", json!("no-placeholder")),
        ("regionNamingFormat", json!("{unknown}")),
        (
            "regionGroupTemplate",
            json!({"type":"invalid","url":"https://example.com/204","interval":300,"tolerance":50}),
        ),
        (
            "regionGroupTemplate",
            json!({"type":"url-test","url":"not-a-url","interval":300,"tolerance":50}),
        ),
        (
            "regionSelectors",
            json!({"all":[],"regions":[],"append":[],"keep":[],"none":[],"preferred":{"🚀 节点选择":["ZZ"]}}),
        ),
        ("regionAliases", json!([{"token":"Hinet","iso2":"ZZ"}])),
        ("extraRules", json!(["BADRULE"])),
    ] {
        let mut bad = saved.clone();
        bad["rulePostprocess"][key] = value;
        let rejected = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&bad)
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST, "{key}");
    }
    let mut missing_upstream = saved.clone();
    missing_upstream["rulePostprocess"]["upstreamUrl"] = json!(" ");
    let rejected = auth(client.put(format!("{admin_base}/api/admin/settings")))
        .json(&missing_upstream)
        .send()
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        state.get_settings().rule_postprocess.upstream_url,
        "https://rules.example.com/custom.ini"
    );
}

#[tokio::test]
async fn admin_builtin_inspect_includes_extra_rules_and_dev_channel_links_canonical_set() {
    let (state, public_base, admin_base, client) = test_admin_state().await;
    let mut settings = (*state.get_settings()).clone();
    settings.public_base_url = public_base.clone();
    settings.rule_postprocess.extra_rules = vec!["DOMAIN-SUFFIX,extra.example.test,DIRECT".into()];
    settings.remote_configs.push(crate::models::RemoteConfigItem {
        group: "测试".into(),
        label: "Dev Preset".into(),
        url: "/__sg/rules/cm-online-full-cf--dev.ini".into(),
        is_default: false,
        tags: Vec::new(),
        builtin_id: None,
        dynamic_rule_id: None,
    });
    state.set_settings(settings);

    let admin_report: serde_json::Value = client
        .post(format!("{admin_base}/api/admin/rules/inspect"))
        .bearer_auth("test-admin-secret")
        .json(&json!({ "url": "/__sg/rules/subgate-online-full-cf.ini" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        admin_report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "extra" && e["value"] == "DOMAIN-SUFFIX,extra.example.test,DIRECT"),
        "admin builtin inspect should include extra_rules: {admin_report}"
    );

    let public_report: serde_json::Value = client
        .post(format!("{public_base}/api/public/rules/inspect"))
        .json(&json!({ "url": "/__sg/rules/subgate-online-full-cf.ini" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        public_report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["kind"] != "extra"),
        "public builtin inspect must not expose extra_rules: {public_report}"
    );

    // Ensure the canonical rule set is public and the --dev route links it cleanly.
    let dev_ini = client
        .get(format!("{public_base}/__sg/rules/cm-online-full-cf--dev.ini"))
        .send()
        .await
        .unwrap();
    assert_eq!(dev_ini.status(), StatusCode::OK);
    let dev_text = dev_ini.text().await.unwrap();
    assert!(
        dev_text.contains("/rulesets/cn-game-cdn-direct--dev."),
        "expected --dev ini to link canonical rule set: {dev_text}"
    );
}
