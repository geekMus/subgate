use super::*;

#[tokio::test]
async fn login_rate_limit_blocks_after_five_failures() {
    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_host = "127.0.0.1".into();
    cfg.admin_port = 0;
    cfg.admin_password = Some("right-secret".into());
    cfg.db_path = ":memory:".into();
    cfg.dev_frontend_url = None;
    cfg.default_settings = RuntimeSettings {
        rate_limit_enabled: false,
        ..RuntimeSettings::default()
    };
    let state = AppState::new(cfg).unwrap();
    let (_public_base, admin_base) = spawn_dual(state).await;
    let client = Client::new();
    for _ in 0..5 {
        let res = client
            .post(format!("{admin_base}/api/admin/login"))
            .json(&json!({ "password": "wrong" }))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let blocked = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "right-secret" }))
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry_after: u64 = blocked
        .headers()
        .get(header::RETRY_AFTER)
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        (1..=60).contains(&retry_after),
        "retry_after should be within one minute, got {retry_after}"
    );
}

#[tokio::test]
async fn admin_password_uses_fixed_default_when_not_configured_and_can_be_changed() {
    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_host = "127.0.0.1".into();
    cfg.admin_port = 0;
    cfg.admin_password = None;
    cfg.db_path = ":memory:".into();
    cfg.dev_frontend_url = None;
    cfg.default_settings = RuntimeSettings {
        rate_limit_enabled: false,
        ..RuntimeSettings::default()
    };
    let state = AppState::new(cfg).unwrap();
    let initial_password = DEFAULT_ADMIN_PASSWORD;
    assert_eq!(initial_password, "password");
    assert!(state.using_default_admin_password());
    assert!(state.verify_admin_password(initial_password));
    assert!(!state.verify_admin_password("anything"));

    let (_public_base, admin_base) = spawn_dual(state).await;
    let client = Client::new();
    let unauth_me: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/me"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(unauth_me["usingDefaultPassword"], false);
    let denied = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "anything" }))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

    let login = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": initial_password }))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let old_cookie = login
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let login_json: serde_json::Value = login.json().await.unwrap();
    assert_eq!(login_json["usingDefaultPassword"], true);

    let weak = client
        .put(format!("{admin_base}/api/admin/password"))
        .header(header::COOKIE, &old_cookie)
        .json(&json!({ "currentPassword": initial_password, "newPassword": "short" }))
        .send()
        .await
        .unwrap();
    assert_eq!(weak.status(), StatusCode::BAD_REQUEST);

    let wrong_change = client
        .put(format!("{admin_base}/api/admin/password"))
        .header(header::COOKIE, &old_cookie)
        .json(&json!({ "currentPassword": "wrong", "newPassword": "new-admin-secret-123" }))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_change.status(), StatusCode::UNAUTHORIZED);

    let changed = client
        .put(format!("{admin_base}/api/admin/password"))
        .header(header::COOKIE, &old_cookie)
        .json(&json!({ "currentPassword": initial_password, "newPassword": "  new-admin-secret-123  " }))
        .send()
        .await
        .unwrap();
    assert_eq!(changed.status(), StatusCode::OK);
    let new_cookie = changed
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    assert_ne!(old_cookie, new_cookie);
    assert_eq!(
        client
            .get(format!("{admin_base}/api/admin/stats"))
            .header(header::COOKIE, &old_cookie)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .get(format!("{admin_base}/api/admin/stats"))
            .header(header::COOKIE, &new_cookie)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let logout = client
        .post(format!("{admin_base}/api/admin/logout"))
        .header(header::COOKIE, &new_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::OK);
    let old_login = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": initial_password }))
        .send()
        .await
        .unwrap();
    assert_eq!(old_login.status(), StatusCode::UNAUTHORIZED);
    let new_login = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "  new-admin-secret-123  " }))
        .send()
        .await
        .unwrap();
    assert_eq!(new_login.status(), StatusCode::OK);
    let new_login_json: serde_json::Value = new_login.json().await.unwrap();
    assert_eq!(new_login_json["usingDefaultPassword"], false);
}

#[test]
fn persisted_admin_password_hash_overrides_env_after_restart() {
    let db_path = std::env::temp_dir().join(format!("subgate-admin-pw-{}.db", crate::db::now_ms()));
    let db_path_str = db_path.to_string_lossy().to_string();

    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_host = "127.0.0.1".into();
    cfg.admin_port = 0;
    cfg.db_path = db_path_str.clone();
    cfg.admin_password = None;
    cfg.default_settings = RuntimeSettings {
        rate_limit_enabled: false,
        ..RuntimeSettings::default()
    };
    let state = AppState::new(cfg).unwrap();
    assert!(state.using_default_admin_password());
    assert!(state.verify_admin_password(DEFAULT_ADMIN_PASSWORD));
    state.update_admin_password("persisted-secret-123").unwrap();
    drop(state);

    let mut cfg2 = ServerConfig::from_env();
    cfg2.host = "127.0.0.1".into();
    cfg2.port = 0;
    cfg2.admin_host = "127.0.0.1".into();
    cfg2.admin_port = 0;
    cfg2.db_path = db_path_str;
    cfg2.admin_password = Some("env-password-123".into());
    cfg2.default_settings = RuntimeSettings {
        rate_limit_enabled: false,
        ..RuntimeSettings::default()
    };
    let state2 = AppState::new(cfg2).unwrap();
    assert!(!state2.using_default_admin_password());
    assert!(state2.verify_admin_password("persisted-secret-123"));
    assert!(!state2.verify_admin_password("env-password-123"));
    assert!(!state2.verify_admin_password(DEFAULT_ADMIN_PASSWORD));
    drop(state2);
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn remember_login_persists_renews_and_revokes() {
    let db_path = std::env::temp_dir().join(format!("subgate-remember-{}.db", crate::db::now_ms()));
    let db_path_str = db_path.to_string_lossy().to_string();
    let make_cfg = |path: String| {
        let mut cfg = ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.admin_password = Some("remember-secret".into());
        cfg.session_ttl_hours = 1;
        cfg.db_path = path;
        cfg.dev_frontend_url = None;
        cfg.default_settings = RuntimeSettings {
            rate_limit_enabled: false,
            ..RuntimeSettings::default()
        };
        cfg
    };

    let state = AppState::new(make_cfg(db_path_str.clone())).unwrap();
    let (_public_base, admin_base) = spawn_dual(state).await;
    let client = Client::new();

    let login = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "remember-secret", "remember": true }))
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
    assert!(
        set_cookie.contains("Max-Age=2592000"),
        "remember cookie should live 30 days: {set_cookie}"
    );
    let cookie_pair = set_cookie.split(';').next().unwrap().to_string();
    let token = cookie_pair
        .strip_prefix("sg_session=")
        .unwrap()
        .to_string();
    let first_json: serde_json::Value = login.json().await.unwrap();
    let first_expires = first_json["expiresAt"].as_i64().unwrap();
    assert!(first_expires > crate::db::now_ms() + 29 * 86_400_000);

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let me = client
        .get(format!("{admin_base}/api/admin/me"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::OK);
    let renewed_cookie = me
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert!(
        renewed_cookie.contains("Max-Age=2592000"),
        "sliding renewal should reissue a 30-day cookie: {renewed_cookie}"
    );
    let me_json: serde_json::Value = me.json().await.unwrap();
    assert_eq!(me_json["authenticated"], true);
    let renewed_expires = me_json["expiresAt"].as_i64().unwrap();
    assert!(
        renewed_expires > first_expires,
        "visit should extend expiry: {first_expires} -> {renewed_expires}"
    );

    // Simulate a process restart with the same database: memory sessions are gone,
    // so authentication must fall back to the persisted remember token.
    let state2 = AppState::new(make_cfg(db_path_str.clone())).unwrap();
    let (_public_base2, admin_base2) = spawn_dual(state2).await;
    let me_after_restart = client
        .get(format!("{admin_base2}/api/admin/me"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(me_after_restart.status(), StatusCode::OK);
    let restarted_json: serde_json::Value = me_after_restart.json().await.unwrap();
    assert_eq!(restarted_json["authenticated"], true);
    let stats = client
        .get(format!("{admin_base2}/api/admin/stats"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(stats.status(), StatusCode::OK);

    // Logout removes the remember token from memory and SQLite.
    let logout = client
        .post(format!("{admin_base2}/api/admin/logout"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::OK);
    let db = crate::db::GuardDatabase::open(&db_path_str).unwrap();
    assert!(
        db.validate_remember_token(&crate::auth::sha256_hex(&token))
            .is_none()
    );
    let after_logout: serde_json::Value = client
        .get(format!("{admin_base2}/api/admin/me"))
        .header(header::COOKIE, &cookie_pair)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(after_logout["authenticated"], false);

    // Without remember, the cookie keeps the configured short session TTL.
    let short_login = client
        .post(format!("{admin_base2}/api/admin/login"))
        .json(&json!({ "password": "remember-secret" }))
        .send()
        .await
        .unwrap();
    assert_eq!(short_login.status(), StatusCode::OK);
    let short_cookie = short_login
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(short_cookie.contains("Max-Age=3600"), "{short_cookie}");

    // Changing the admin password revokes every persisted remember token,
    // while a freshly issued cookie keeps the remembered 30-day behavior.
    let remember_login2 = client
        .post(format!("{admin_base2}/api/admin/login"))
        .json(&json!({ "password": "remember-secret", "remember": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(remember_login2.status(), StatusCode::OK);
    let cookie2 = remember_login2
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let token2 = cookie2
        .strip_prefix("sg_session=")
        .unwrap()
        .to_string();
    let changed = client
        .put(format!("{admin_base2}/api/admin/password"))
        .header(header::COOKIE, &cookie2)
        .json(&json!({
            "currentPassword": "remember-secret",
            "newPassword": "remember-new-secret-123"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(changed.status(), StatusCode::OK);
    let changed_cookie_header = changed
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        changed_cookie_header.contains("Max-Age=2592000"),
        "password change should preserve remember mode: {changed_cookie_header}"
    );
    let rotated_cookie = changed_cookie_header.split(';').next().unwrap().to_string();
    assert_ne!(cookie2, rotated_cookie);
    assert!(
        db.validate_remember_token(&crate::auth::sha256_hex(&token2))
            .is_none()
    );
    assert_eq!(
        client
            .get(format!("{admin_base2}/api/admin/stats"))
            .header(header::COOKIE, &cookie2)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .get(format!("{admin_base2}/api/admin/stats"))
            .header(header::COOKIE, &rotated_cookie)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    let _ = std::fs::remove_file(&db_path);
}
#[tokio::test]
async fn bearer_auth_rate_limit_and_legacy_password_hash_upgrade() {
    let db_path =
        std::env::temp_dir().join(format!("subgate-legacy-hash-{}.db", crate::db::now_ms()));
    let db_path_str = db_path.to_string_lossy().into_owned();
    {
        let db = GuardDatabase::open(&db_path_str).unwrap();
        let salt = "00112233445566778899aabbccddeeff";
        let legacy = format!(
            "{salt}:{}",
            crate::auth::sha256_hex(&format!("{salt}test-admin-secret"))
        );
        db.save_admin_password_hash(&legacy).unwrap();
    }
    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_host = "127.0.0.1".into();
    cfg.admin_port = 0;
    cfg.admin_password = Some("ignored-env-password".into());
    cfg.db_path = db_path_str.clone();
    cfg.default_settings.rate_limit_enabled = false;
    let state = AppState::new(cfg).unwrap();
    let (_public_base, admin_base) = spawn_dual(state.clone()).await;
    let client = Client::new();

    let valid = client
        .get(format!("{admin_base}/api/admin/stats"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(valid.status(), StatusCode::OK);

    for _ in 0..5 {
        let res = client
            .get(format!("{admin_base}/api/admin/stats"))
            .bearer_auth("wrong-token")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let locked = client
        .get(format!("{admin_base}/api/admin/stats"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(locked.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(locked.headers().contains_key(header::RETRY_AFTER));

    state.sessions.clear_all_login_failures();
    for _ in 0..5 {
        let res = client
            .get(format!("{admin_base}/api/admin/me"))
            .bearer_auth("wrong-token")
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
    let me_locked = client
        .get(format!("{admin_base}/api/admin/me"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(me_locked.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(me_locked.headers().contains_key(header::RETRY_AFTER));
    let stats_locked = client
        .get(format!("{admin_base}/api/admin/stats"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(stats_locked.status(), StatusCode::TOO_MANY_REQUESTS);

    state.sessions.clear_all_login_failures();
    let login = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "test-admin-secret" }))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let stored = state.db.load_admin_password_hash().unwrap();
    assert!(stored.starts_with("argon2id$"));
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn totp_is_required_for_login_and_can_be_disabled() {
    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.admin_host = "127.0.0.1".into();
    cfg.admin_port = 0;
    cfg.db_path = ":memory:".into();
    cfg.admin_password = Some("test-admin-secret".into());
    cfg.default_settings.rate_limit_enabled = false;
    let state = AppState::new(cfg).unwrap();
    let (_public_base, admin_base) = spawn_dual(state.clone()).await;
    let client = Client::new();

    let status: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/security/totp"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status["enabled"], false);

    let setup: serde_json::Value = client
        .post(format!("{admin_base}/api/admin/security/totp/setup"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(setup["otpauthUri"].as_str().unwrap().starts_with("otpauth://totp/"));
    assert!(!setup["secret"].as_str().unwrap().is_empty());
    let secret_hex = state.pending_totp_secret().expect("pending TOTP secret");
    let base_secs = (crate::db::now_ms() / 1000) as u64;
    let enable_code =
        crate::auth::totp_code(&secret_hex, base_secs.saturating_sub(30)).expect("TOTP code");
    let enabled = client
        .post(format!("{admin_base}/api/admin/security/totp/enable"))
        .bearer_auth("test-admin-secret")
        .json(&json!({ "code": enable_code }))
        .send()
        .await
        .unwrap();
    assert_eq!(enabled.status(), StatusCode::OK);

    // Password-as-Bearer must be rejected while TOTP is enabled.
    let bearer_blocked = client
        .get(format!("{admin_base}/api/admin/security/totp"))
        .bearer_auth("test-admin-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(bearer_blocked.status(), StatusCode::UNAUTHORIZED);

    // Replaying the enable TOTP step must be rejected.
    let replay = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "test-admin-secret", "totp": enable_code }))
        .send()
        .await
        .unwrap();
    assert_eq!(replay.status(), StatusCode::UNAUTHORIZED);

    let missing = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "test-admin-secret" }))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
    let missing_json: serde_json::Value = missing.json().await.unwrap();
    assert_eq!(missing_json["totpRequired"], true);

    let current_code = crate::auth::totp_code(&secret_hex, base_secs).unwrap();
    let login_ok = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "test-admin-secret", "totp": current_code }))
        .send()
        .await
        .unwrap();
    assert_eq!(login_ok.status(), StatusCode::OK);
    let session_cookie = login_ok
        .headers()
        .get(reqwest::header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .expect("session cookie")
        .to_string();

    let disable_code = crate::auth::totp_code(&secret_hex, base_secs + 30).unwrap();
    let disabled = client
        .post(format!("{admin_base}/api/admin/security/totp/disable"))
        .header(reqwest::header::COOKIE, &session_cookie)
        .json(&json!({ "currentPassword": "test-admin-secret", "code": disable_code }))
        .send()
        .await
        .unwrap();
    assert_eq!(disabled.status(), StatusCode::OK);
    let status_after: serde_json::Value = client
        .get(format!("{admin_base}/api/admin/security/totp"))
        .header(reqwest::header::COOKIE, &session_cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status_after["enabled"], false);
    let login_without_totp = client
        .post(format!("{admin_base}/api/admin/login"))
        .json(&json!({ "password": "test-admin-secret" }))
        .send()
        .await
        .unwrap();
    assert_eq!(login_without_totp.status(), StatusCode::OK);
}
