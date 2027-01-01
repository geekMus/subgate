use super::*;

#[tokio::test]
async fn dynamic_rule_authoring_publish_public_route_and_conversion_flow() {
    use std::sync::Mutex;

    let fixture = r#"proxies:
  - name: "🇩🇪 德国 01"
    type: socks5
    server: 81.2.69.142
    port: 443
  - name: "TR Istanbul"
    type: socks5
    server: 81.2.69.141
    port: 443
  - name: "node-in-01"
    type: socks5
    server: 127.0.0.1
    port: 443
"#;
    // No external lists: the origin owns all policy and final node names.
    let ini = r#"[custom]
ruleset=REJECT,[]DOMAIN-SUFFIX,doubleclick.net
ruleset=DIRECT,[]GEOIP,CN
ruleset=🐟 漏网之鱼,[]FINAL
custom_proxy_group=🚀 节点选择`select`[]🇭🇰 香港节点`[]DIRECT
custom_proxy_group=🇭🇰 香港节点`url-test`.*`http://www.gstatic.com/generate_204`300,,50
custom_proxy_group=🐟 漏网之鱼`select`[]🚀 节点选择`[]DIRECT
"#;
    let seen_urls = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_clone = Arc::clone(&seen_urls);
    let upstream_router = Router::new()
        .route("/version", axum_get(|| async { "subconverter v0.9.0 mock" }))
        .route(
            "/sub",
            axum_get(
                move |axum::extract::Query(q): axum::extract::Query<
                    std::collections::HashMap<String, String>,
                >| {
                    let seen = Arc::clone(&seen_clone);
                    async move {
                        assert_eq!(q["target"], "clash");
                        assert_eq!(q["list"], "true");
                        assert!(!q.contains_key("config"));
                        let url = &q["url"];
                        assert!(!url.contains('|'));
                        let body = reqwest::get(url).await.unwrap()
                            .error_for_status().unwrap().text().await.unwrap();
                        assert!(crate::node_mask::validate_v2_body(body.as_bytes()));
                        assert!(!body.contains("81.2.69.") && !body.contains("Istanbul"));
                        seen.lock().unwrap().push(url.clone());
                        Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", "text/yaml; charset=utf-8")
                            .body(Body::from(body))
                            .unwrap()
                    }
                },
            ),
        );
    let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(upstream_listener, upstream_router).await.unwrap();
    });

    let (state, public_base, admin_base, client) = test_admin_state().await;
    let mut seeded = (*state.get_settings()).clone();
    seeded.geo_mode = "local".into();
    seeded.geo_local_db_path = concat!(env!("CARGO_MANIFEST_DIR"), "/server/tests/fixtures/GeoIP2-City-Test.mmdb").into();
    seeded.region_policy_geo_fallback = true;
    let cached = crate::models::IpGeoInfo {
        ip: "81.2.69.141".into(),
        country_code: Some("DE".into()),
        source: Some("consensus:test".into()),
        ..Default::default()
    };
    state.db.save_ip_geo(&cached.ip, &cached, crate::db::now_ms()).unwrap();
    seeded.remote_configs.push(crate::models::RemoteConfigItem {
        group: "静态".into(),
        label: "静态 ACL".into(),
        url: "https://example.com/ACL4SSR_Online.ini".into(),
        tags: vec![],
        is_default: false,
        builtin_id: None,
        dynamic_rule_id: None,
    });
    state.set_settings(seeded);
    seed_test_backend(&state, "mock", &format!("http://{upstream_addr}"), "");
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    let sources: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/rules/sources")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert!(sources["sources"]
        .as_array()
        .unwrap()
        .iter()
        .all(|source| source["kind"] == "remote" && source["builtinId"].is_null()));
    assert_eq!(sources["defaultGroup"], "内置规则");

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
    assert!(targets.iter().any(|target| target["kind"] == "public"
        && target["url"].as_str().unwrap_or("").contains("ACL4SSR_Online.ini")));

    let parsed: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/parse"))
            .json(&json!({
                "kind": "content",
                "label": crate::rule_center::default_rule_name(),
                "group": "内置规则",
                "content": ini
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(parsed["validation"]["ok"], true, "{parsed}");
    assert_eq!(parsed["source"]["kind"], "manual");
    let mut spec = parsed["spec"].clone();
    let mut profile = parsed["profile"].clone();
    let entries = spec["entries"].as_array_mut().unwrap();
    let final_index = entries
        .iter()
        .position(|entry| entry["kind"] == "inline" && entry["value"] == "FINAL")
        .expect("final entry");
    entries.insert(
        final_index,
        json!({
            "id": "custom1",
            "target": "🚀 节点选择",
            "value": "DOMAIN-SUFFIX,dyn-test.example",
            "kind": "inline",
            "enabled": true
        }),
    );
    profile["extraRules"] = json!(["DOMAIN-SUFFIX,extra-test.example,DIRECT"]);

    let validation: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/validate"))
            .json(&json!({
                "name": "My Rule",
                "spec": spec.clone(),
                "profile": profile.clone()
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(validation["ok"], true, "{validation}");

    let mut too_long = spec.clone();
    too_long["entries"][0]["value"] = json!("x".repeat(crate::rule_center::MAX_RULE_VALUE_CHARS + 1));
    let invalid = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/preview"))
            .json(&json!({ "spec": too_long, "profile": profile.clone() })),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);

    let preview: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/preview"))
            .json(&json!({
                "name": "My Rule",
                "spec": spec.clone(),
                "profile": profile.clone(),
                "routeTest": "www.google.com"
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(preview["validation"]["ok"], true, "{preview}");
    assert!(preview["renderedIni"]
        .as_str()
        .unwrap()
        .contains("ruleset=🚀 节点选择,[]DOMAIN-SUFFIX,dyn-test.example"));
    assert_eq!(preview["routeTest"]["kind"], "final");
    assert_eq!(preview["routeTest"]["target"], "🐟 漏网之鱼");

    // Clearing both naming fields must not reset the selected grouping mode.
    let static_preview: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/preview"))
            .json(&json!({
                "spec": spec,
                "profile": {
                    "regionNamingFormat": "",
                    "regionFallbackName": "",
                    "regionGroupsEnabled": false
                }
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(static_preview["dynamicGroupsHint"], json!([]));

    let created: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules"))
            .json(&json!({
                "name": "我的规则",
                "description": "integration",
                "source": parsed["source"].clone(),
                "spec": spec.clone(),
                "profile": profile.clone()
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let rule_id = created["id"].as_str().unwrap().to_string();
    assert!(rule_id.starts_with("dyn-"), "{rule_id}");
    assert_eq!(created["status"], "draft");
    assert_eq!(created["publicGroups"], json!([]));
    assert_eq!(created["publicEnabled"], false);
    let share_path = format!("{admin_base}/api/admin/rules/{rule_id}/sharing");
    let raw_path = format!("{public_base}/rules/{rule_id}.ini");
    let share = |enabled: bool| {
        auth(client.put(&share_path).json(&json!({ "publicEnabled": enabled }))).send()
    };
    assert_eq!(share(true).await.unwrap().status(), StatusCode::BAD_REQUEST);
    assert!(created["publicUrl"]
        .as_str()
        .unwrap()
        .ends_with(&format!("/__sg/rules/{rule_id}.ini")));

    let list: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/rules")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert!(list["rules"]
        .as_array()
        .unwrap()
        .iter()
        .any(|rule| rule["id"] == rule_id && rule["status"] == "draft"));

    let published: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/{rule_id}/publish"))
            .json(&json!({
                "name": "我的发布规则",
                "group": "我的分组",
                "addToPublicConfig": true
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(published["status"], "published");
    assert_eq!(published["name"], "我的发布规则");
    assert_eq!(published["publicGroups"], json!(["我的分组"]));

    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let groups = public_config["remoteConfigs"].as_array().unwrap();
    let custom_group = groups
        .iter()
        .find(|group| group["label"] == "我的分组")
        .expect("custom public group");
    assert_eq!(custom_group["options"][0]["label"], "我的发布规则");
    assert_eq!(custom_group["options"][0]["dynamic"], true);
    assert_eq!(
        custom_group["options"][0]["value"],
        format!("/__sg/rules/{rule_id}.ini")
    );

    let route = format!("/__sg/rules/{rule_id}.ini");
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
    let body = res.text().await.unwrap();
    assert!(body.contains("ruleset=🚀 节点选择,[]DOMAIN-SUFFIX,dyn-test.example"));
    assert!(body.contains("custom_proxy_group=🚀 节点选择"));
    let cached = client
        .get(format!("{public_base}{route}"))
        .header("if-none-match", etag)
        .send()
        .await
        .unwrap();
    assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);

    assert_eq!(client.get(&raw_path).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    assert_eq!(share(true).await.unwrap().status(), StatusCode::OK);
    let raw = client.get(&raw_path).send().await.unwrap();
    let raw_tag = raw.headers()["etag"].clone();
    assert_eq!(raw.text().await.unwrap(), body);
    assert!(!body.contains("extra-test.example"));
    assert!(!body.contains("profile"));

    let config = format!("https://rules.subgate.invalid{route}");
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    serializer.append_pair("target", "clash");
    let source = format!("data:text/plain;base64,{}", crate::aggregation::encode_base64_standard(fixture.as_bytes()));
    serializer.append_pair("url", &source);
    serializer.append_pair("config", &config);
    let query = serializer.finish();
    let res = client
        .get(format!("{public_base}/sub?{query}"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.text().await.unwrap();
    assert!(body.contains("🇩🇪 德国节点"), "{body}");
    let doc: serde_yaml::Value = serde_yaml::from_str(&body).unwrap();
    let groups = doc["proxy-groups"].as_sequence().unwrap();
    for (name, node) in [
        ("🇬🇧 英国节点", "🇩🇪 德国 01"),
        ("🇩🇪 德国节点", "TR Istanbul"),
        ("🌐 其他节点", "node-in-01"),
    ] {
        let group = groups.iter().find(|group| group["name"] == name).unwrap();
        assert_eq!(group["proxies"].as_sequence().unwrap().len(), 1);
        assert_eq!(group["proxies"][0], node);
    }
    assert!(body.contains("DOMAIN-SUFFIX,extra-test.example,DIRECT"), "{body}");
    let seen = seen_urls.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].starts_with("http://127.0.0.1:"), "{}", seen[0]);
    assert!(seen[0].starts_with(&format!("http://{}/__sg/f/", state.exchange.listen.get().unwrap())));
    assert_eq!(client.get(&seen[0]).send().await.unwrap().status(), StatusCode::NOT_FOUND);

    let mut updated_profile = profile.clone();
    updated_profile["extraRules"] = json!(["DOMAIN-SUFFIX,new-test.example,DIRECT"]);
    let updated: serde_json::Value = auth(
        client
            .put(format!("{admin_base}/api/admin/rules/{rule_id}"))
            .json(&json!({
                "name": "我的发布规则",
                "description": "updated",
                "source": published["source"].clone(),
                "spec": spec.clone(),
                "profile": updated_profile.clone()
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(updated["status"], "published");
    assert_eq!(updated["publicGroups"], json!(["我的分组"]));
    assert_eq!(updated["publicEnabled"], true);
    let revalidate = || client.get(&raw_path).header("if-none-match", &raw_tag).send();
    assert_eq!(revalidate().await.unwrap().status(), StatusCode::NOT_MODIFIED);

    let res = client
        .get(format!("{public_base}/sub?{query}"))
        .send()
        .await
        .unwrap();
    let body = res.text().await.unwrap();
    assert!(body.contains("DOMAIN-SUFFIX,new-test.example,DIRECT"), "{body}");
    assert!(
        !body.contains("DOMAIN-SUFFIX,extra-test.example,DIRECT"),
        "updated rule should not reuse stale cached response: {body}"
    );

    let inspection: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/inspect"))
            .json(&json!({ "ruleId": rule_id })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(inspection["targetKind"], "internal");
    assert_eq!(inspection["ruleId"], rule_id);
    assert_eq!(inspection["routing"]["finalRole"], "proxy");
    let caps: Vec<&str> = inspection["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert!(caps.contains(&"adblock"), "{caps:?}");
    assert!(caps.contains(&"china"), "{caps:?}");
    assert!(caps.contains(&"extraRules"), "{caps:?}");

    let external: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/inspect"))
            .json(&json!({
                "name": "外部规则",
                "content": "DOMAIN-SUFFIX,doubleclick.net,REJECT\nDOMAIN-SUFFIX,openai.com,AI\nGEOIP,CN,DIRECT\nMATCH,Proxy\n"
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(external["targetKind"], "external");
    assert_eq!(external["routing"]["chinaMode"], "china_direct_proxy_split");
    assert!(external["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["id"] == "adblock"));

    let mut settings: serde_json::Value = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let mut dangling = settings.clone();
    dangling["remoteConfigs"] = json!([{
        "group": "test",
        "label": "bad",
        "url": "https://rules.subgate.invalid/__sg/rules/dyn-missing.ini",
        "dynamicRuleId": "dyn-missing"
    }]);
    let rejected = auth(
        client
            .put(format!("{admin_base}/api/admin/settings"))
            .json(&dangling),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);

    let removed: serde_json::Value = auth(
        client.delete(format!("{admin_base}/api/admin/rules/{rule_id}/public-config")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(removed["removed"], 1);
    assert_eq!(client.head(&raw_path).send().await.unwrap().status(), StatusCode::OK);
    assert_eq!(share(false).await.unwrap().status(), StatusCode::OK);
    assert_eq!(revalidate().await.unwrap().status(), StatusCode::NOT_FOUND);
    let readded: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/{rule_id}/public-config"))
            .json(&json!({ "group": "内置规则" })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(readded["publicGroups"], json!(["内置规则"]));

    let deleted: serde_json::Value = auth(
        client.delete(format!("{admin_base}/api/admin/rules/{rule_id}")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(deleted["ok"], true);
    assert_eq!(deleted["removedPublicEntries"], 1);
    let missing = auth(
        client.get(format!("{admin_base}/api/admin/rules/{rule_id}")),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let gone = client
        .get(format!("{public_base}{route}"))
        .send()
        .await
        .unwrap();
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);

    settings = auth(
        client.get(format!("{admin_base}/api/admin/settings")),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let remaining_rules = settings["dynamicRules"].as_array().unwrap();
    assert_eq!(remaining_rules.len(), 1);
    assert_eq!(remaining_rules[0]["id"], "cm-online-full-cf");
    // With no configured public base, the file uses the public listener's origin.
    let preset = "cm-online-full-cf";
    let enabled = auth(client.put(format!("{admin_base}/api/admin/rules/{preset}/sharing")))
        .json(&json!({ "publicEnabled": true })).send().await.unwrap();
    assert_eq!(enabled.status(), StatusCode::OK);
    let ini = client.get(format!("{public_base}/rules/{preset}.ini"))
        .send().await.unwrap().text().await.unwrap();
    let set_url = format!("{public_base}/rulesets/cn-game-cdn-direct.list");
    assert!(ini.lines().any(|line| line.starts_with("ruleset=") && line.ends_with(&set_url)));
    let mut set = state.db.get_rule_set("cn-game-cdn-direct").unwrap().unwrap();
    set.content = "# edited\nDOMAIN-SUFFIX,live.test\n".into();
    state.db.upsert_rule_set(&set).unwrap();
    assert_eq!(client.get(&set_url).send().await.unwrap().text().await.unwrap(), set.content);
    assert_eq!(client.get(format!("{public_base}/rules/{preset}.ini"))
        .send().await.unwrap().text().await.unwrap(), ini);
    assert!(!settings["remoteConfigs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["dynamicRuleId"] == rule_id));
}

#[tokio::test]
async fn rule_revisions_publish_list_get_restore_and_isolation() {
    let (_state, _public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let spec = crate::rule_center::parse_ini_content(
        "[custom]
ruleset=Proxy,[]FINAL
custom_proxy_group=Proxy`select`.*
",
    )
    .unwrap();

    let created_a: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules"))
            .json(&serde_json::json!({
                "name": "规则A-草稿",
                "description": "v0",
                "source": { "kind": "custom", "label": "", "group": "", "url": "" },
                "spec": spec,
                "profile": crate::region_policy::RulePostprocessProfile::default()
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let rule_a = created_a["id"].as_str().unwrap().to_string();

    let created_b: serde_json::Value = auth(
        client
            .post(format!("{admin_base}/api/admin/rules"))
            .json(&serde_json::json!({
                "name": "规则B-草稿",
                "description": "other",
                "source": { "kind": "custom", "label": "", "group": "", "url": "" },
                "spec": spec,
                "profile": crate::region_policy::RulePostprocessProfile::default()
            })),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let rule_b = created_b["id"].as_str().unwrap().to_string();

    // First publish (draft -> published) + add to public config
    let pub1 = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/{rule_a}/publish"))
            .json(&serde_json::json!({
                "name": "规则A-v1",
                "description": "v1",
                "group": "测试分组",
                "addToPublicConfig": true
            })),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(pub1.status(), StatusCode::OK);

    // Second publish (v1 -> v2)
    let pub2 = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/{rule_a}/publish"))
            .json(&serde_json::json!({
                "name": "规则A-v2",
                "description": "v2",
                "addToPublicConfig": false
            })),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(pub2.status(), StatusCode::OK);

    // Publish rule B once to create a revision belonging to another rule
    let pub_b = auth(
        client
            .post(format!("{admin_base}/api/admin/rules/{rule_b}/publish"))
            .json(&serde_json::json!({
                "name": "规则B-v1",
                "addToPublicConfig": false
            })),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(pub_b.status(), StatusCode::OK);

    // List revisions for rule A: 2 items in reverse order
    let list_a: serde_json::Value = auth(client.get(format!(
        "{admin_base}/api/admin/rules/{rule_a}/revisions?limit=20"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let items_a = list_a["items"].as_array().unwrap();
    assert_eq!(items_a.len(), 2);
    let rev_latest = items_a[0]["id"].as_i64().unwrap();
    let rev_first = items_a[1]["id"].as_i64().unwrap();
    assert!(rev_latest > rev_first);
    assert_eq!(items_a[0]["source"], "publish");
    assert_eq!(items_a[1]["source"], "publish");
    assert_eq!(items_a[0]["ruleId"], rule_a);

    // First snapshot recorded the pre-publish draft
    let detail_first: serde_json::Value = auth(client.get(format!(
        "{admin_base}/api/admin/rules/{rule_a}/revisions/{rev_first}"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(detail_first["snapshot"]["status"], "draft");
    assert_eq!(detail_first["snapshot"]["name"], "规则A-草稿");

    // Second snapshot recorded v1 before v2 publish
    let detail_latest: serde_json::Value = auth(client.get(format!(
        "{admin_base}/api/admin/rules/{rule_a}/revisions/{rev_latest}"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(detail_latest["snapshot"]["status"], "published");
    assert_eq!(detail_latest["snapshot"]["name"], "规则A-v1");

    // Cross-rule revision access & restore must return 404
    let list_b: serde_json::Value = auth(client.get(format!(
        "{admin_base}/api/admin/rules/{rule_b}/revisions?limit=20"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let rev_b = list_b["items"][0]["id"].as_i64().unwrap();

    let cross_get = auth(client.get(format!(
        "{admin_base}/api/admin/rules/{rule_a}/revisions/{rev_b}"
    )))
    .send()
    .await
    .unwrap();
    assert_eq!(cross_get.status(), StatusCode::NOT_FOUND);

    let cross_restore = auth(client.post(format!(
        "{admin_base}/api/admin/rules/{rule_a}/revisions/{rev_b}/restore"
    )))
    .send()
    .await
    .unwrap();
    assert_eq!(cross_restore.status(), StatusCode::NOT_FOUND);

    // Restore rule A to rev_latest (v1): becomes draft, publishedAt=null, and appends a restore snapshot
    let restore_res = auth(client.post(format!(
        "{admin_base}/api/admin/rules/{rule_a}/revisions/{rev_latest}/restore"
    )))
    .send()
    .await
    .unwrap();
    assert_eq!(restore_res.status(), StatusCode::OK);
    let restored: serde_json::Value = restore_res.json().await.unwrap();
    assert_eq!(restored["id"], rule_a);
    assert_eq!(restored["name"], "规则A-v1");
    assert_eq!(restored["status"], "draft");
    assert!(restored["publishedAt"].is_null());
    assert_eq!(restored["publicGroups"], serde_json::json!([]));

    let list_after: serde_json::Value = auth(client.get(format!(
        "{admin_base}/api/admin/rules/{rule_a}/revisions?limit=20"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let items_after = list_after["items"].as_array().unwrap();
    assert_eq!(items_after.len(), 3);
    assert_eq!(items_after[0]["source"], "restore");
    let restore_rev_id = items_after[0]["id"].as_i64().unwrap();
    let restore_snap: serde_json::Value = auth(client.get(format!(
        "{admin_base}/api/admin/rules/{rule_a}/revisions/{restore_rev_id}"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(restore_snap["snapshot"]["name"], "规则A-v2");
    assert_eq!(restore_snap["snapshot"]["status"], "published");
}
