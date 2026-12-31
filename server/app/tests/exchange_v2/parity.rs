//! Compare two independent public entry points backed by the same private executor.
//! The remote origin has no local converter. The terminal's private router is the
//! only one allowed to receive callbacks in either deployment.
use super::*;

async fn private_frontend(app: &Gateways) -> String {
    let mut settings = (*app.a.get_settings()).clone();
    settings.node_mask_enabled = true;
    app.b.set_settings(settings);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = build_public_router(app.b.clone());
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
