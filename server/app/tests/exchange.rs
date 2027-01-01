use super::*;
use axum::extract::Query;
use reqwest::RequestBuilder;
use serde_json::Value;

const CAP: &str = "/api/exchange/v2/capabilities";
const CONVERT: &str = "/api/exchange/v2/convert";
const ADMIN: &str = "/api/admin/exchange";

// Never follow redirects or pass a loopback callback through an environment proxy.
fn local_client() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

async fn send(req: RequestBuilder) -> reqwest::Response {
    req.send()
        .await
        .map_err(reqwest::Error::without_url)
        .unwrap()
}

async fn ok_json(req: RequestBuilder) -> Value {
    let res = send(req).await;
    assert_eq!(res.status(), StatusCode::OK);
    res.json().await.unwrap()
}

async fn rejected(req: RequestBuilder, status: u16, reason: &str) {
    let res = send(req).await;
    assert_eq!(res.status().as_u16(), status);
    if status == 401 {
        assert_eq!(res.headers()[header::WWW_AUTHENTICATE], "Bearer");
    }
    let data: Value = res.json().await.unwrap();
    assert_eq!(data["reason"], reason);
    assert_eq!(data["status"], status);
}

async fn submission(state: &AppState) -> Value {
    let masked = crate::node_mask::prepare_v2_snapshot(
        state,
        "target=clash",
        &HeaderMap::new(),
        None,
        Some(b"proxies:\n- {name: local-fixture, type: socks5, server: fixture.invalid, port: 443}\n"),
    ).await.unwrap();
    let source = String::from_utf8(masked.sources()[0].1.to_vec()).unwrap();
    masked.finish_success();
    assert!(crate::node_mask::validate_v2_body(source.as_bytes()));
    json!({"version":2,"requestId":"1234567890abcdef1234567890abcdef","target":"clash","sources":[source],"cascade":{"nonce":"1234567890abcdef1234567890abcdef","via":["1234567890abcdef1234567890abcdef"],"work":16,"budgetMs":5000}})
}

fn admin_cookie(state: &AppState) -> String {
    let (session, _) = state.sessions.create_session(1);
    format!("{}={session}", crate::auth::SESSION_COOKIE)
}

async fn issue(client: &Client, admin: &str, cookie: &str) -> String {
    let res = send(
        client
            .post(format!("{admin}{ADMIN}/credentials"))
            .header(header::COOKIE, cookie)
            .json(&json!({"name":"local fixture", "expiresAt":null, "rpm":30})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    let data: Value = res.json().await.unwrap();
    data["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn capabilities_admin_auth_credential_lifecycle_and_master_switch() {
    let (state, public, admin, _) = test_admin_state().await;
    let client = local_client();
    let root = format!("{admin}{ADMIN}");
    let caps = || client.get(format!("{public}{CAP}"));
    let input = submission(&state).await;
    let convert = || client.post(format!("{public}{CONVERT}")).json(&input);
    let initial = ok_json(caps()).await;
    assert_eq!(initial["protocol"], "subgate");
    assert_eq!(initial["version"], 2);
    assert_eq!(initial["access"], "public");
    assert_eq!(initial["ready"], false);
    assert_eq!(initial["ruleSnapshot"], true);
    assert!(
        initial["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "clash")
    );
    rejected(convert(), 503, "backend_no_executor").await;
    for request in [
        client.get(format!("{public}/api/exchange/v1/capabilities")),
        client
            .post(format!("{public}/api/exchange/v1/convert"))
            .json(&input),
    ] {
        assert_eq!(send(request).await.status(), StatusCode::NOT_FOUND);
    }

    // The protected router must authenticate before body extraction or mutation.
    for req in [
        client.get(&root),
        client.put(&root),
        client.post(format!("{root}/credentials")),
        client.put(format!("{root}/credentials/1")),
        client.delete(format!("{root}/credentials/1")),
    ] {
        assert_eq!(send(req).await.status(), StatusCode::UNAUTHORIZED);
    }
    let cookie = admin_cookie(&state);
    let auth = |req: RequestBuilder| req.header(header::COOKIE, &cookie);
    let set_mode = |mode: &str| auth(client.put(&root)).json(&json!({"mode": mode}));
    ok_json(set_mode("credential")).await;
    assert_eq!(ok_json(caps()).await["access"], "credential");
    rejected(convert(), 401, "credential_required").await;
    let token = issue(&client, &admin, &cookie).await;
    let valid = || convert().bearer_auth(&token);
    rejected(valid(), 503, "backend_no_executor").await;
    let listing = ok_json(auth(client.get(&root))).await;
    assert!(!listing.to_string().contains(&token));
    let record = &listing["credentials"][0];
    assert!(record["lastUsedAt"].is_i64());
    assert!(record.get("digest").is_none());
    let item = format!("{root}/credentials/{}", record["id"].as_i64().unwrap());
    for enabled in [false, true] {
        ok_json(auth(client.put(&item)).json(&json!({"enabled":enabled}))).await;
        if enabled {
            rejected(valid(), 503, "backend_no_executor").await;
        } else {
            rejected(valid(), 403, "access_denied").await;
        }
    }
    ok_json(auth(client.delete(&item))).await;
    rejected(valid(), 403, "access_denied").await;
    assert_eq!(
        ok_json(auth(client.get(&root))).await["credentials"],
        json!([])
    );
    ok_json(set_mode("disabled")).await;
    rejected(caps(), 404, "service_disabled").await;
    rejected(convert(), 404, "service_disabled").await;
    ok_json(set_mode("public")).await;
    let mut settings = (*state.get_settings()).clone();
    settings.public_convert_enabled = false;
    state.set_settings(settings);
    rejected(caps(), 404, "service_disabled").await;
    rejected(convert(), 404, "service_disabled").await;
}

#[tokio::test]
async fn rejects_invalid_snapshots_options_and_capacity_before_dispatch() {
    let (state, public, _, _) = test_admin_state().await;
    let client = local_client();
    let endpoint = format!("{public}{CONVERT}");
    let input = submission(&state).await;
    let post = |value: &Value| client.post(&endpoint).json(value);
    let mut invalid = input.clone();
    invalid["sources"][0] = json!(format!(
        "{}rules: [MATCH,DIRECT]\n",
        input["sources"][0].as_str().unwrap()
    ));
    rejected(post(&invalid), 400, "invalid_payload").await;
    for (key, value) in [
        ("version", json!(1)),
        ("requestId", json!("not-a-request-id")),
        ("rule", Value::Null),
        ("sources", json!([LOCAL_NODE])),
        ("sources", json!([input["sources"][0], input["sources"][0]])),
    ] {
        let mut invalid = input.clone();
        invalid[key] = value;
        rejected(post(&invalid), 400, "invalid_payload").await;
    }
    for options in [
        json!({"config":"true"}),
        json!({"udp":"maybe"}),
        json!({"url":"true"}),
    ] {
        let mut invalid = input.clone();
        invalid["options"] = options;
        rejected(post(&invalid), 400, "invalid_payload").await;
    }
    rejected(
        post(&input).query(&[("target", "clash")]),
        400,
        "invalid_payload",
    )
    .await;
    let mut large = input.clone();
    large["sources"] = Value::Array(vec![input["sources"][0].clone(); 17]);
    rejected(post(&large), 413, "payload_too_large").await;
    // Hold the anonymous lane deterministically without depending on network timing.
    let permits: Vec<_> = (0..8)
        .map(|_| {
            state
                .exchange
                .access
                .authorize(&state, &HeaderMap::new(), "127.0.0.1")
                .unwrap()
        })
        .collect();
    rejected(post(&input), 503, "capacity_exhausted").await;
    drop(permits);
    rejected(post(&input), 503, "backend_no_executor").await;
}

#[derive(Clone)]
struct Converter {
    client: Client,
    private: String,
    public: String,
    source: String,
    callback: Share<Option<String>>,
}

// The executor may return extra policy. Only the verified node order may leave the gateway.
const GROUPS: &str = "proxy-groups:\n- {name: '🇭🇰 香港节点', type: url-test, proxies: [DIRECT]}\n";

async fn mock_convert(
    State(mock): State<Converter>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> String {
    assert!(!headers.contains_key(header::AUTHORIZATION));
    assert!(!query.contains_key("token"));
    assert_eq!(query["target"], "clash");
    assert_eq!(query["list"], "true");
    assert_eq!(query["emoji"], "false");
    assert!(!query.contains_key("config"));
    let callback = &query["url"];
    let path = callback
        .strip_prefix(&mock.private)
        .expect("private origin required");
    assert!(path.starts_with("/__sg/f/"));
    let public = send(mock.client.get(format!("{}{path}", mock.public))).await;
    assert_eq!(public.status(), StatusCode::NOT_FOUND);
    let res = send(mock.client.get(callback)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    let body = res
        .text()
        .await
        .map_err(reqwest::Error::without_url)
        .unwrap();
    assert!(body == mock.source);
    *mock.callback.lock().unwrap() = Some(callback.clone());
    format!("{body}{GROUPS}")
}

#[tokio::test]
async fn bearer_conversion_pulls_private_snapshot_once_and_returns_only_verified_order() {
    let (state, public, admin, _) = test_admin_state().await;
    let client = local_client();
    let cookie = admin_cookie(&state);
    let token = issue(&client, &admin, &cookie).await;
    let input = submission(&state).await;
    let source = input["sources"][0].as_str().unwrap().to_owned();
    let nodes: Value = serde_yaml::from_str(&source).unwrap();
    let expected = json!({
        "version": 2, "target": "clash", "requestId": input["requestId"],
        "order": [nodes["proxies"][0]["name"]]
    });
    let private = format!("http://{}", state.exchange.listen.get().unwrap());
    let callback = share(None);
    let mock = Converter {
        client: client.clone(),
        private: private.clone(),
        public: public.clone(),
        source,
        callback: callback.clone(),
    };
    let router = Router::new()
        .route("/sub", axum_get(mock_convert))
        .with_state(mock);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let id = seed_test_backend(&state, "local exchange", &origin, "");
    // Override any machine-specific NODE_MASK_INTERNAL_BASE_URL with this test's actual listener.
    ok_json(
        client
            .put(format!("{admin}{ADMIN}/backends/{id}"))
            .header(header::COOKIE, &cookie)
            .json(&json!({"callbackBase":private})),
    )
    .await;
    assert_eq!(
        ok_json(client.get(format!("{public}{CAP}"))).await["ready"],
        true
    );
    let res = send(
        client
            .post(format!("{public}{CONVERT}"))
            .bearer_auth(&token)
            .json(&input),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(res.json::<Value>().await.unwrap(), expected);
    assert!(state.region_diagnostics().is_empty());
    let url = callback
        .lock()
        .unwrap()
        .take()
        .expect("backend did not read snapshot");
    assert_eq!(send(client.get(url)).await.status(), StatusCode::NOT_FOUND);
}

const LOCAL_NODE: &str =
    "proxies:\n- {name: local-fixture, type: socks5, server: local-node.invalid, port: 443}\n";

// Count actual requests, not just recorded conversion attempts. In particular a
// skipped backend must not receive even a probe containing the original URL.
async fn counted_server(router: Router) -> (String, Arc<AtomicU64>) {
    let hits = Arc::new(AtomicU64::new(0));
    let counter = hits.clone();
    let router = router.layer(axum::middleware::map_request(move |req: Request<Body>| {
        counter.fetch_add(1, Ordering::Relaxed);
        async move { req }
    }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, hits)
}

struct SubRoute {
    state: AppState,
    client: Client,
    public: String,
    admin: String,
    source: String,
    reads: Arc<AtomicU64>,
}

impl SubRoute {
    async fn new() -> Self {
        let (state, public, admin, _) = test_admin_state().await;
        let mut settings = (*state.get_settings()).clone();
        settings.node_mask_enabled = true;
        settings.public_base_url.clear();
        settings.region_policy_geo_fallback = false;
        state.set_settings(settings);
        let (origin, reads) =
            counted_server(Router::new().route("/fixture", axum_get(|| async { LOCAL_NODE })))
                .await;
        Self {
            state,
            public,
            admin,
            client: local_client(),
            source: format!("{origin}/fixture"),
            reads,
        }
    }

    fn request(&self, method: Method, target: &str) -> RequestBuilder {
        self.client
            .request(method, format!("{}/sub", self.public))
            .query(&[("target", target), ("url", self.source.as_str())])
    }

    async fn backend(&self, mode: &str, router: Router) -> (i64, Arc<AtomicU64>) {
        let (origin, hits) = counted_server(router).await;
        let id = seed_test_backend(&self.state, mode, &origin, "");
        if mode == "legacy" {
            crate::exchange::opt_in_legacy(&self.state, id).await;
            return (id, hits);
        }
        let mut config = json!({});
        if mode == "private_pull" {
            config["callbackBase"] = json!(format!(
                "http://{}",
                self.state.exchange.listen.get().unwrap()
            ));
        }
        ok_json(
            self.client
                .put(format!("{}{ADMIN}/backends/{id}", self.admin))
                .header(header::COOKIE, admin_cookie(&self.state))
                .json(&config),
        )
        .await;
        (id, hits)
    }

    async fn legacy(&self) -> (i64, Arc<AtomicU64>) {
        self.backend(
            "legacy",
            Router::new().route("/sub", axum_get(|| async { LOCAL_NODE })),
        )
        .await
    }

    fn last_attempts(&self) -> Vec<i64> {
        let logs = self
            .state
            .db
            .query_logs(&crate::db::LogQueryFilter {
                page: 1,
                page_size: 1,
                ..Default::default()
            })
            .unwrap();
        let row = &logs.items[0];
        assert_eq!(row.attempt_count as usize, row.attempts.len());
        if row.attempts.is_empty() {
            assert!(row.backend_id.is_none());
            assert!(row.upstream_status.is_none());
        }
        row.attempts.iter().map(|a| a.backend_id).collect()
    }
}

#[tokio::test]
async fn masked_sub_rejects_legacy_but_plain_sub_still_works() {
    let app = SubRoute::new().await;
    let (id, legacy) = app.legacy().await;
    rejected(
        app.request(Method::GET, "clash"),
        422,
        "backend_capability_missing",
    )
    .await;
    assert!(app.last_attempts().is_empty());
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    assert_eq!(legacy.load(Ordering::Relaxed), 0);

    let mut settings = (*app.state.get_settings()).clone();
    settings.node_mask_enabled = false;
    app.state.set_settings(settings);
    let plain = send(app.request(Method::GET, "clash")).await;
    assert_eq!(plain.status(), StatusCode::OK);
    assert!(plain.text().await.unwrap().contains("local-node.invalid"));
    assert_eq!(app.last_attempts(), [id]);
    assert_eq!(legacy.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn private_probe_reads_only_one_anonymous_list_and_no_config() {
    let app = SubRoute::new().await;
    let router = Router::new().route(
        "/sub",
        axum_get(|Query(q): Query<HashMap<String, String>>| async move {
            assert_eq!(q["target"], "clash");
            assert_eq!(q["list"], "true");
            assert!(!q.contains_key("config"));
            assert!(!q["url"].contains('|'));
            let response = send(local_client().get(&q["url"])).await;
            assert_eq!(response.status(), StatusCode::OK);
            let text = response.text().await.unwrap();
            let doc: Value = serde_yaml::from_str(&text).unwrap();
            assert_eq!(doc["proxies"].as_array().unwrap().len(), 1);
            assert_eq!(doc["proxies"][0]["name"], "SG-CHECK");
            text
        }),
    );
    let (id, hits) = app.backend("private_pull", router).await;
    let url = format!("{}{ADMIN}/backends", app.admin);
    let cookie = admin_cookie(&app.state);
    ok_json(
        app.client
            .post(format!("{url}/{id}/probe"))
            .header(header::COOKIE, &cookie),
    )
    .await;
    let listing = ok_json(app.client.get(url).header(header::COOKIE, &cookie)).await;
    let item = &listing["items"][0];
    assert_eq!(item["mask"], true);
    assert!(item.get("version").is_none());
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn masked_sub_skips_incompatible_canary_before_single_attempt_and_serves_head() {
    let app = SubRoute::new().await;
    let (legacy_id, legacy) = app.legacy().await;
    let private = format!(
        "http://{}/__sg/f/",
        app.state.exchange.listen.get().unwrap()
    );
    let router = Router::new().route(
        "/sub",
        axum_get(move |Query(q): Query<HashMap<String, String>>| async move {
            assert_eq!(q["list"], "true");
            assert!(!q.contains_key("config"));
            let url = &q["url"];
            assert!(url.starts_with(&private));
            assert!(!url.contains("/fixture"));
            let res = send(local_client().get(url)).await;
            assert_eq!(res.status(), StatusCode::OK);
            let body = res
                .text()
                .await
                .map_err(reqwest::Error::without_url)
                .unwrap();
            assert!(!body.contains("local-node.invalid"));
            assert!(!body.contains("local-fixture"));
            assert!(crate::node_mask::validate_v2_body(body.as_bytes()));
            assert!(body.contains("sgmask-"));
            body
        }),
    );
    let (private_id, hits) = app.backend("private_pull", router).await;
    app.state.pool.set_routing(RoutingSettings {
        max_attempts: 1,
        canary_backend_id: Some(legacy_id),
        canary_percent: 100,
        ..Default::default()
    });
    for method in [Method::GET, Method::HEAD] {
        let res = send(app.request(method.clone(), "clash")).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()["x-subgate-attempts"], "1");
        let body = res.text().await.unwrap();
        if method == Method::HEAD {
            assert!(body.is_empty());
        } else {
            assert!(body.contains("local-node.invalid"));
            assert!(!body.contains("sgmask-"));
        }
        assert_eq!(app.last_attempts(), [private_id]);
    }
    assert_eq!(hits.load(Ordering::Relaxed), 2);
    assert_eq!(legacy.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn dynamic_rule_for_unsupported_target_fails_before_source_or_backend_io() {
    let app = SubRoute::new().await;
    let (_, hits) = app
        .backend(
            "private_pull",
            Router::new().route("/sub", axum_get(|| async { LOCAL_NODE })),
        )
        .await;
    let config = crate::rule_center::dynamic_rule_route_path(crate::rule_center::default_rule_id());
    for (target, reason) in [
        ("unknown", "target_unsupported"),
        ("ss", "rule_not_representable"),
    ] {
        let req = app
            .request(Method::GET, target)
            .query(&[("config", &config)]);
        rejected(req, 422, reason).await;
    }
    assert!(app.last_attempts().is_empty());
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    assert_eq!(hits.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn masked_sub_empty_pool_and_transient_failure_never_fall_back_to_plaintext() {
    let app = SubRoute::new().await;
    rejected(
        app.request(Method::GET, "clash"),
        503,
        "backend_unavailable",
    )
    .await;
    assert!(app.last_attempts().is_empty());
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    let (_, legacy) = app.legacy().await;
    let router = Router::new().route(
        "/sub",
        axum_get(|| async { StatusCode::SERVICE_UNAVAILABLE }),
    );
    let (private_id, hits) = app.backend("private_pull", router).await;
    let res = send(app.request(Method::GET, "clash")).await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(res.headers().contains_key(header::RETRY_AFTER));
    let data: Value = res.json().await.unwrap();
    assert_eq!(data["reason"], "backend_unavailable");
    assert_eq!(data["retryable"], true);
    assert_eq!(app.last_attempts(), [private_id]);
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    assert_eq!(legacy.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn masked_sub_rejects_success_without_private_callback_read() {
    let app = SubRoute::new().await;
    let (id, hits) = app
        .backend(
            "private_pull",
            Router::new().route("/sub", axum_get(|| async { LOCAL_NODE })),
        )
        .await;
    rejected(
        app.request(Method::GET, "clash"),
        503,
        "callback_unreachable",
    )
    .await;
    assert_eq!(app.last_attempts(), [id]);
    assert_eq!(app.reads.load(Ordering::Relaxed), 1);
    assert_eq!(hits.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn private_normalization_rejects_changed_node_identity_without_legacy_fallback() {
    let app = SubRoute::new().await;
    let (_, legacy) = app.legacy().await;
    let router = Router::new().route(
        "/sub",
        axum_get(|Query(q): Query<HashMap<String, String>>| async move {
            let res = send(local_client().get(&q["url"])).await;
            let body = res.text().await.unwrap();
            assert!(crate::node_mask::validate_v2_body(body.as_bytes()));
            body.replace(".invalid", ".example")
        }),
    );
    let (id, hits) = app.backend("private_pull", router).await;
    rejected(
        app.request(Method::GET, "clash"),
        502,
        "conversion_result_invalid",
    )
    .await;
    assert_eq!(app.last_attempts(), [id]);
    assert_eq!(app.reads.load(Ordering::Relaxed), 1);
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    assert_eq!(legacy.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn preview_preserves_non_retryable_failure_and_never_reads_original() {
    let app = SubRoute::new().await;
    let (_, hits) = app.legacy().await;
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("target", "clash")
        .append_pair("url", &app.source)
        .finish();
    let res = send(
        app.client
            .post(format!("{}/api/public/preview", app.public))
            .json(&json!({"path":"/sub","query":query})),
    )
    .await;
    assert_eq!(res.status().as_u16(), 422);
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["retryable"], false);
    assert_eq!(body["reason"], "backend_capability_missing");
    assert_eq!(body["requestId"].as_str().unwrap().len(), 32);
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn private_retry_replaces_lease_and_reuses_same_masked_snapshot() {
    let app = SubRoute::new().await;
    let prior = Arc::new(Mutex::new(None::<(String, String)>));
    let mut matched = Vec::new();
    for _ in 0..2 {
        let first = prior.clone();
        let router = Router::new().route(
            "/sub",
            axum_get(move |Query(q): Query<HashMap<String, String>>| async move {
                let request = local_client();
                let url = &q["url"];
                let data = send(request.get(url)).await.text().await.unwrap();
                assert!(data.contains("sgmask-"));
                let last = first.lock().unwrap().replace((url.clone(), data.clone()));
                if let Some((last_url, last_data)) = last {
                    assert!(last_url != url.as_str());
                    assert!(data == last_data);
                    assert_eq!(
                        send(request.get(last_url)).await.status(),
                        StatusCode::NOT_FOUND
                    );
                    (StatusCode::OK, data)
                } else {
                    (StatusCode::SERVICE_UNAVAILABLE, String::new())
                }
            }),
        );
        let (id, _) = app.backend("private_pull", router).await;
        matched.push(id);
    }
    // Two compatible backends and one incompatible endpoint must not share a lease.
    let (_, legacy) = app.legacy().await;
    app.state.pool.set_routing(RoutingSettings {
        max_attempts: 2,
        ..Default::default()
    });
    let res = send(app.request(Method::GET, "clash")).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.text().await.unwrap().contains("local-node.invalid"));
    assert_eq!(app.reads.load(Ordering::Relaxed), 1);
    assert_eq!(legacy.load(Ordering::Relaxed), 0);
    let mut actual = app.last_attempts();
    actual.sort();
    assert_eq!(actual, matched);
    let stats = app
        .state
        .node_mask
        .status_json_for_state(&app.state, &app.state.get_settings());
    assert_eq!(stats["stats"]["tokensActive"], 0);
    assert_eq!(stats["stats"]["callbackHits"], 2);
}

#[tokio::test]
async fn exchange_backend_policy_enforces_auto_transport_and_legacy_guard() {
    let app = SubRoute::new().await;
    let cookie = admin_cookie(&app.state);
    let private_id = seed_test_backend(&app.state, "lan", "http://127.0.0.1:25501", "");
    let http_id = seed_test_backend(&app.state, "pub-http", "http://converter.example.com", "");
    let https_id = seed_test_backend(
        &app.state,
        "pub-https",
        "https://third-party.example.com",
        "",
    );

    let get_items = || async {
        ok_json(
            app.client
                .get(format!("{}{ADMIN}/backends", app.admin))
                .header(header::COOKIE, &cookie),
        )
        .await["items"]
            .as_array()
            .unwrap()
            .clone()
    };
    let put_backend = |id: i64, body: Value| {
        app.client
            .put(format!("{}{ADMIN}/backends/{id}", app.admin))
            .header(header::COOKIE, &cookie)
            .json(&body)
    };

    let items = get_items().await;
    assert!(items.iter().all(|entry| entry.get("version").is_none()));
    let item = |list: &[Value], id: i64| list.iter().find(|v| v["id"] == id).unwrap().clone();
    assert_eq!(item(&items, private_id)["autoTransport"], "private_pull");
    assert_eq!(item(&items, private_id)["canAllowLegacy"], false);
    assert_eq!(item(&items, http_id)["autoTransport"], "legacy");
    assert_eq!(item(&items, http_id)["canAllowLegacy"], false);
    assert_eq!(item(&items, https_id)["autoTransport"], "native_push");
    assert_eq!(item(&items, https_id)["canAllowLegacy"], true);
    assert_eq!(item(&items, https_id)["allowLegacy"], false);
    assert!(crate::exchange::requires_native(&app.state));

    // Private backend forbids manual overrides and legacy downgrade.
    for body in [
        json!({"allowLegacy": true}),
        json!({"mode": "private_pull"}),
        json!({"mode": "native_push"}),
        json!({"mode": "legacy"}),
    ] {
        assert_eq!(
            send(put_backend(private_id, body)).await.status(),
            StatusCode::BAD_REQUEST
        );
    }
    let private_cb = format!("http://{}", app.state.exchange.listen.get().unwrap());
    assert_eq!(
        send(put_backend(private_id, json!({"callbackBase": private_cb})))
            .await
            .status(),
        StatusCode::OK
    );

    // Public HTTP backend forbids allowLegacy and callbackBase.
    assert_eq!(
        send(put_backend(http_id, json!({"allowLegacy": true})))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(put_backend(http_id, json!({"callbackBase": private_cb})))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );

    // Public HTTPS backend rejects contradictory legacy+credential, allows explicit legacy toggle.
    assert_eq!(
        send(put_backend(
            https_id,
            json!({"allowLegacy": true, "credential": "secret"})
        ))
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(put_backend(
            https_id,
            json!({"allowLegacy": true, "mode": "auto"})
        ))
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(put_backend(https_id, json!({"allowLegacy": true})))
            .await
            .status(),
        StatusCode::OK
    );
    let items = get_items().await;
    assert_eq!(item(&items, https_id)["allowLegacy"], true);
    assert_eq!(item(&items, https_id)["mode"], "legacy");
    assert!(!crate::exchange::requires_native(&app.state));

    assert_eq!(
        send(put_backend(https_id, json!({"allowLegacy": false})))
            .await
            .status(),
        StatusCode::OK
    );
    let items = get_items().await;
    assert_eq!(item(&items, https_id)["allowLegacy"], false);
    assert_eq!(item(&items, https_id)["mode"], "auto");
    assert!(crate::exchange::requires_native(&app.state));
}
