use super::*;

#[tokio::test]
async fn admin_remote_config_crud_and_public_config_exposure() {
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
    assert_eq!(settings["remoteConfigs"].as_array().unwrap().len(), 1);
    assert_eq!(settings["remoteConfigs"][0]["tags"][0]["text"], "推荐");
    assert_eq!(settings["remoteConfigs"][0]["builtinId"], serde_json::Value::Null);
    assert_eq!(settings["remoteConfigs"][0]["dynamicRuleId"], "cm-online-full-cf");
    assert_eq!(settings["remoteConfigTagPalette"].as_array().unwrap().len(), 8);

    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let groups = public_config["remoteConfigs"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["label"], "内置规则");
    assert!(
        groups[0]["options"][0]["value"]
            .as_str()
            .unwrap()
            .contains("/__sg/rules/cm-online-full-cf.ini")
    );
    assert_eq!(groups[0]["options"][0]["builtin"], false);
    assert_eq!(groups[0]["options"][0]["dynamic"], true);
    assert_eq!(groups[0]["options"][0]["tags"][0]["text"], "推荐");
    assert_eq!(groups[0]["options"][0]["tags"][0]["color"], "#2563eb");
    assert!(
        public_config["defaultRemoteConfig"]
            .as_str()
            .unwrap()
            .contains("/__sg/rules/cm-online-full-cf.ini")
    );

    settings["remoteConfigs"] = json!([
        {
            "group": " 自定义 ",
            "label": " 我的配置 ",
            "url": " https://example.com/custom.ini ",
            "tags": [{"text": " 推荐 ", "color": " #2F6BFF "}, {"text": "稳定", "color": "#16a34a"}]
        },
        {"group": "自定义", "label": "第二个", "url": "https://example.com/second.ini"}
    ]);
    settings["remoteConfigTagPalette"] = json!([" #2563eb ", "#ABC", "#2563eb"]);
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
    assert_eq!(saved["remoteConfigs"][0]["group"], "自定义");
    assert_eq!(saved["remoteConfigs"][0]["label"], "我的配置");
    assert_eq!(saved["remoteConfigs"][0]["url"], "https://example.com/custom.ini");
    assert_eq!(saved["remoteConfigs"][0]["tags"].as_array().unwrap().len(), 2);
    assert_eq!(saved["remoteConfigs"][0]["tags"][0]["text"], "推荐");
    assert_eq!(saved["remoteConfigs"][0]["tags"][0]["color"], "#2f6bff");
    assert_eq!(
        saved["remoteConfigTagPalette"],
        json!(["#2563eb", "#aabbcc"])
    );
    assert_eq!(state.get_settings().remote_configs.len(), 2);

    let public_after: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let groups_after = public_after["remoteConfigs"].as_array().unwrap();
    assert_eq!(groups_after.len(), 1);
    assert_eq!(groups_after[0]["label"], "自定义");
    assert_eq!(groups_after[0]["options"].as_array().unwrap().len(), 2);
    assert_eq!(groups_after[0]["options"][0]["tags"][0]["text"], "推荐");
    assert_eq!(groups_after[0]["options"][0]["tags"][1]["color"], "#16a34a");
    assert_eq!(
        public_after["defaultRemoteConfig"],
        "https://example.com/custom.ini"
    );

    for bad in [
        json!([{"group": "x", "label": "y", "url": "ftp://example.com/a.ini"}]),
        json!([{"group": "", "label": "y", "url": "https://example.com/a.ini"}]),
        json!([{"group": "x", "label": "", "url": "https://example.com/a.ini"}]),
        json!([{"group": "x", "label": "y", "url": "https://example.com/a b.ini"}]),
    ] {
        let mut invalid = saved.clone();
        invalid["remoteConfigs"] = bad;
        let res = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&invalid)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert_eq!(state.get_settings().remote_configs.len(), 2);
    }

    for bad_tag in [
        json!([{"group": "x", "label": "y", "url": "https://example.com/a.ini", "tags": [{"text": "推荐", "color": "red"}]}]),
        json!([{"group": "x", "label": "y", "url": "https://example.com/a.ini", "tags": [{"text": "", "color": "#2563eb"}]}]),
    ] {
        let mut invalid = saved.clone();
        invalid["remoteConfigs"] = bad_tag;
        let res = auth(client.put(format!("{admin_base}/api/admin/settings")))
            .json(&invalid)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert_eq!(state.get_settings().remote_configs.len(), 2);
    }
    let mut bad_palette = saved.clone();
    bad_palette["remoteConfigTagPalette"] = json!(["not-a-color"]);
    let res = auth(client.put(format!("{admin_base}/api/admin/settings")))
        .json(&bad_palette)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(state.get_settings().remote_config_tag_palette.len(), 2);

    settings["remoteConfigs"] = json!([]);
    let cleared: serde_json::Value = auth(
        client.put(format!("{admin_base}/api/admin/settings")),
    )
    .json(&settings)
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert!(cleared["remoteConfigs"].as_array().unwrap().is_empty());
    let public_empty: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(public_empty["remoteConfigs"].as_array().unwrap().is_empty());
    assert_eq!(public_empty["defaultRemoteConfig"], "");
}

#[tokio::test]
async fn admin_remote_config_default_flag_preserves_order_and_updates_public_default() {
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
    settings["remoteConfigs"] = json!([
        {"group": "分组 A", "label": "A1", "url": "https://example.com/a1.ini"},
        {"group": "分组 B", "label": "B1", "url": "https://example.com/b1.ini"},
        {"group": "分组 C", "label": "C1", "url": "https://example.com/c1.ini"},
        {"group": "分组 B", "label": "B2", "url": "https://example.com/b2.ini", "isDefault": true}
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
    assert_eq!(saved["remoteConfigs"][0]["isDefault"], false);
    assert_eq!(saved["remoteConfigs"][3]["isDefault"], true);
    assert_eq!(saved["remoteConfigs"][1]["group"], "分组 B");
    assert_eq!(saved["remoteConfigs"][3]["group"], "分组 B");

    let public_config: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let groups = public_config["remoteConfigs"].as_array().unwrap();
    let labels: Vec<&str> = groups
        .iter()
        .map(|group| group["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, vec!["分组 A", "分组 B", "分组 C"]);
    assert_eq!(
        groups[1]["options"][0]["value"],
        "https://example.com/b1.ini"
    );
    assert_eq!(
        groups[1]["options"][1]["value"],
        "https://example.com/b2.ini"
    );
    assert_eq!(
        public_config["defaultRemoteConfig"],
        "https://example.com/b2.ini"
    );

    settings["remoteConfigs"] = json!([
        {"group": "分组 A", "label": "A1", "url": "https://example.com/a1.ini"},
        {"group": "分组 B", "label": "B1", "url": "https://example.com/b1.ini"}
    ]);
    auth(client.put(format!("{admin_base}/api/admin/settings")))
        .json(&settings)
        .send()
        .await
        .unwrap();
    let public_fallback: serde_json::Value = client
        .get(format!("{public_base}/api/public/config"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        public_fallback["defaultRemoteConfig"],
        "https://example.com/a1.ini"
    );
    assert_eq!(state.get_settings().remote_configs.len(), 2);
}

#[tokio::test]
async fn admin_remote_config_presets_list_fetch_and_import_flow() {
    let (_state, _public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    // Unauthenticated request must be rejected.
    let unauth = client
        .get(format!("{admin_base}/api/admin/remote-config-presets"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Authenticated list returns the embedded CM / ACL preset pack.
    let list_res = auth(client.get(format!("{admin_base}/api/admin/remote-config-presets")))
        .send()
        .await
        .unwrap();
    assert_eq!(list_res.status(), StatusCode::OK);
    let list_json: serde_json::Value = list_res.json().await.unwrap();
    let items = list_json["items"].as_array().expect("items array");
    assert!(!items.is_empty());
    let first = &items[0];
    assert_eq!(first["id"], "cm-acl-rule-configs");
    assert_eq!(first["format"], "subgate.remote-configs");
    assert_eq!(first["kind"], "repo");
    let preset_url = first["url"].as_str().expect("preset url");
    assert_eq!(
        preset_url,
        "https://raw.githubusercontent.com/geekMus/subgate/main/rules/cm-acl-rule-configs.json"
    );
    assert_eq!(
        admin::remote_config_preset_raw_url("https://mirror.example.com/fork/subgate/", "rules/cm-acl-rule-configs.json"),
        "https://mirror.example.com/fork/subgate/main/rules/cm-acl-rule-configs.json"
    );

    // Internal authenticated endpoint returns valid subgate.remote-configs JSON for offline fallback.
    let internal_url = "/api/admin/remote-config-presets/cm-acl-rule-configs";
    let content_res = auth(client.get(format!("{admin_base}{internal_url}")))
        .send()
        .await
        .unwrap();
    assert_eq!(content_res.status(), StatusCode::OK);
    let content_json: serde_json::Value = content_res.json().await.unwrap();
    assert_eq!(content_json["format"], "subgate.remote-configs");
    assert!(!content_json["groups"].as_array().unwrap().is_empty());

    // Traversal and unknown IDs must be rejected with 404.
    for bad in ["unknown-preset", "..%2Fcatalog.json", "presets%2Fsubgate"] {
        let bad_res = auth(client.get(format!("{admin_base}/api/admin/remote-config-presets/{bad}")))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_res.status(), StatusCode::NOT_FOUND, "bad id={bad}");
    }

    // Importing via /api/admin/settings/remote-config-import still supports the internal fallback URL.
    let import_res = auth(client.post(format!("{admin_base}/api/admin/settings/remote-config-import")))
        .json(&json!({ "url": internal_url }))
        .send()
        .await
        .unwrap();
    assert_eq!(import_res.status(), StatusCode::OK);
    let import_json: serde_json::Value = import_res.json().await.unwrap();
    let text = import_json["text"].as_str().expect("import text");
    let parsed: serde_json::Value = serde_json::from_str(text).expect("valid preset json");
    assert_eq!(parsed["format"], "subgate.remote-configs");

    // Unknown preset URL through import endpoint returns 404.
    let bad_import = auth(client.post(format!("{admin_base}/api/admin/settings/remote-config-import")))
        .json(&json!({ "url": "/api/admin/remote-config-presets/../catalog.json" }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_import.status(), StatusCode::NOT_FOUND);
}
