use super::*;

#[tokio::test]
async fn alert_settings_api_persists_and_test_alert_uses_saved_config() {
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
    let sink = std::sync::Arc::clone(&captured);
    let hook_router = Router::new().route(
        "/hook",
        axum_post(move |Json(body): Json<serde_json::Value>| {
            let sink = std::sync::Arc::clone(&sink);
            async move {
                sink.lock().unwrap().push(body);
                "ok"
            }
        }),
    );
    let hook_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hook_addr = hook_listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(hook_listener, hook_router).await.unwrap();
    });
    let hook_url = format!("http://{hook_addr}/hook");

    let db_path = std::env::temp_dir().join(format!(
        "subgate-alert-settings-{}.db",
        crate::db::now_ms()
    ));
    let db_path_str = db_path.to_string_lossy().to_string();
    let build_cfg = |db_path: &str| {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.admin_password = Some("test-admin-secret".into());
        cfg.db_path = db_path.into();
        cfg.dev_frontend_url = None;
        cfg.alert_webhook_url = None;
        cfg.alert_cooldown_sec = 300;
        cfg.allow_private_outbound = true;
        cfg.default_settings.rate_limit_enabled = false;
        cfg
    };
    let state = AppState::new(build_cfg(&db_path_str)).unwrap();
    let (_public_base, admin_base) = spawn_dual(state.clone()).await;
    let client = Client::new();
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    let unauth = client
        .get(format!("{admin_base}/api/admin/alerts/settings"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let initial: serde_json::Value = auth(client.get(format!(
        "{admin_base}/api/admin/alerts/settings"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(initial["configured"], false, "{initial}");
    assert_eq!(initial["webhookUrl"], "");
    assert_eq!(initial["cooldownSec"], 300);
    assert!(initial.get("webhookType").is_none());
    assert!(initial.get("telegramChatId").is_none());

    let unconfigured_test = auth(client.post(format!("{admin_base}/api/admin/alerts/test")))
        .send()
        .await
        .unwrap();
    assert_eq!(unconfigured_test.status(), StatusCode::BAD_REQUEST);

    for (body, expected) in [
        (json!({"webhookUrl": "not-a-url"}), "Webhook 地址"),
        (json!({"webhookUrl": "ftp://example.com/hook"}), "Webhook 地址"),
    ] {
        let bad = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST, "{body}");
        let text = bad.text().await.unwrap();
        assert!(text.contains(expected), "{text}");
    }

    let saved: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
        .json(&json!({
            "webhookUrl": hook_url,
            "cooldownSec": 45
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(saved["configured"], true, "{saved}");
    assert_eq!(saved["webhookUrl"], hook_url);
    assert_eq!(saved["cooldownSec"], 45);
    assert!(saved.get("webhookType").is_none());
    assert!(saved.get("telegramChatId").is_none());

    let test_res: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/alerts/test")))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(test_res["ok"], true, "{test_res}");
    let mut received = captured.lock().unwrap().clone();
    for _ in 0..40 {
        if !received.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        received = captured.lock().unwrap().clone();
    }
    assert_eq!(received.len(), 1, "测试告警应发送到已保存的 Webhook");
    assert_eq!(received[0]["event"], "manual-test");

    // 重启后从数据库恢复已保存的告警配置，环境变量保持为空也不影响。
    let restarted = AppState::new(build_cfg(&db_path_str)).unwrap();
    assert!(restarted.alerts.is_configured());
    let restored = restarted.alerts.current_settings();
    assert_eq!(restored.webhook_url, hook_url);
    assert_eq!(restored.cooldown_sec, 45);

    // 旧版本数据库里的 webhookType / telegramChatId 字段在新版本中可安全忽略。
    let legacy_raw = json!({
        "webhookUrl": hook_url,
        "webhookType": "feishu",
        "telegramChatId": "chat-legacy",
        "cooldownSec": 120
    })
    .to_string();
    restarted
        .db
        .set_app_setting(crate::alert::ALERT_SETTINGS_KEY, &legacy_raw)
        .unwrap();
    let legacy_state = AppState::new(build_cfg(&db_path_str)).unwrap();
    let legacy = legacy_state.alerts.current_settings();
    assert_eq!(legacy.webhook_url, hook_url);
    assert_eq!(legacy.cooldown_sec, 120);

    let _ = std::fs::remove_file(&db_path);
    for suffix in ["-wal", "-shm"] {
        let mut raw = db_path.as_os_str().to_os_string();
        raw.push(suffix);
        let _ = std::fs::remove_file(std::path::PathBuf::from(raw));
    }
}

#[tokio::test]
async fn config_export_and_import_roundtrip_alert_settings() {
    let (state, _public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let hook = "https://example.com/hook?token=abc";

    let saved: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
        .json(&json!({
            "webhookUrl": hook,
            "cooldownSec": 60
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(saved["configured"], true, "{saved}");

    let public_export: serde_json::Value = auth(client.get(format!(
        "{admin_base}/api/admin/config/export"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert!(public_export.get("alerts").is_none(), "默认导出不应包含告警配置");

    let secret_export: serde_json::Value = auth(client.get(format!(
        "{admin_base}/api/admin/config/export?includeSecrets=true"
    )))
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(secret_export["alerts"]["webhookUrl"], hook, "{secret_export}");
    assert_eq!(secret_export["alerts"]["cooldownSec"], 60);
    assert!(secret_export["alerts"].get("webhookType").is_none());
    assert!(secret_export["alerts"].get("telegramChatId").is_none());

    let disabled: serde_json::Value = auth(client.put(format!("{admin_base}/api/admin/alerts/settings")))
        .json(&json!({
            "webhookUrl": "",
            "cooldownSec": 300
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(disabled["configured"], false);
    assert!(!state.alerts.is_configured());

    let imported: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/config/import")))
        .json(&json!({ "alerts": secret_export["alerts"] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(imported["ok"], true, "{imported}");
    assert_eq!(imported["alertsImported"], true);
    let restored = state.alerts.current_settings();
    assert_eq!(restored.webhook_url, hook);
    assert_eq!(restored.cooldown_sec, 60);

    let bad_url = auth(client.post(format!("{admin_base}/api/admin/config/import")))
        .json(&json!({ "alerts": { "webhookUrl": "ftp://example.com/hook" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_url.status(), StatusCode::BAD_REQUEST);
    assert_eq!(state.alerts.current_settings().webhook_url, hook, "非法导入不应改变当前告警配置");

    // 旧版导出文件里的 webhookType / telegramChatId 应被忽略，仅按通用 Webhook 导入。
    let legacy_import: serde_json::Value = auth(client.post(format!("{admin_base}/api/admin/config/import")))
        .json(&json!({
            "alerts": {
                "webhookUrl": hook,
                "webhookType": "wecom",
                "telegramChatId": "chat-123",
                "cooldownSec": 90
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(legacy_import["ok"], true, "{legacy_import}");
    assert_eq!(legacy_import["alertsImported"], true);
    let restored = state.alerts.current_settings();
    assert_eq!(restored.webhook_url, hook);
    assert_eq!(restored.cooldown_sec, 90);
}
