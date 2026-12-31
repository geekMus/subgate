//! Real Subgate public routers share a fixture CA and are addressed by different
//! HTTPS prefixes. Every hop has a separate DB, pool, guard and private listener.
use super::*;
use axum::{
    body::{Body, to_bytes},
    extract::Request,
    middleware::{self, Next},
};

const CAP: &str = "/api/exchange/v2/capabilities";
const SUBMIT: &str = "/api/exchange/v2/convert";
#[derive(Clone, Copy, Default, PartialEq)]
enum ModeOverride {
    #[default]
    Normal,
    NoTrace,
    MethodNotAllowed,
    Small,
    BadReceipt,
    Slow,
    Html,
    Missing,
    SelfReference,
    UnknownReason,
}
#[derive(Default)]
struct Audit {
    mode: ModeOverride,
    probes: usize,
    posts: Vec<Value>,
    unexpected: usize,
}
struct Site {
    state: AppState,
    public: String,
    admin: String,
    https: String,
    audit: Share<Audit>,
}
struct Chain {
    sites: Vec<Site>,
    http: Client,
    seen: Share<Vec<String>>,
}

async fn inspect(audit: Share<Audit>, req: Request, next: Next) -> Response {
    let (parts, body) = req.into_parts();
    assert!(parts.uri.query().is_none());
    for key in [
        "cookie",
        "x-forwarded-for",
        "x-subgate-executor",
        "x-real-ip",
    ] {
        assert!(!parts.headers.contains_key(key));
    }
    let bytes = to_bytes(body, 1024 * 1024).await.unwrap();
    assert_anonymous(std::str::from_utf8(&bytes).unwrap());
    {
        let mut log = audit.lock().unwrap();
        match (parts.method.clone(), parts.uri.path()) {
            (Method::GET, CAP) => {
                log.probes += 1;
                assert!(!parts.headers.contains_key("authorization"));
            }
            (Method::POST, SUBMIT) => log.posts.push(serde_json::from_slice(&bytes).unwrap()),
            _ => log.unexpected += 1,
        }
    }
    let mode = audit.lock().unwrap().mode;
    let cap = parts.uri.path() == CAP;
    if mode == ModeOverride::Missing {
        return StatusCode::NOT_FOUND.into_response();
    }
    if cap {
        match mode {
            ModeOverride::MethodNotAllowed => {
                return StatusCode::METHOD_NOT_ALLOWED.into_response();
            }
            ModeOverride::Html => {
                return axum::response::Html("<html>private fixture detail</html>").into_response();
            }
            ModeOverride::SelfReference => {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({"reason":"backend_self_reference","status":422})),
                )
                    .into_response();
            }
            ModeOverride::UnknownReason => {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({"reason":"private fixture detail","status":422})),
                )
                    .into_response();
            }
            _ => {}
        }
    }
    if mode == ModeOverride::Slow && !cap {
        tokio::time::sleep(Duration::from_secs(3)).await;
        return StatusCode::GATEWAY_TIMEOUT.into_response();
    }
    let res = next
        .run(Request::from_parts(parts, Body::from(bytes)))
        .await;
    if !res.status().is_success()
        || !(cap && matches!(mode, ModeOverride::NoTrace | ModeOverride::Small)
            || !cap && mode == ModeOverride::BadReceipt)
    {
        return res;
    }
    let mut doc: Value =
        serde_json::from_slice(&to_bytes(res.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    match mode {
        ModeOverride::NoTrace => doc["features"]
            .as_array_mut()
            .unwrap()
            .retain(|f| f != "cascade-v2"),
        ModeOverride::Small => {
            doc["maxNodes"] = json!(1);
            doc["maxBytes"] = json!(32768);
            doc["targets"] = json!(["clash"]);
            doc["protocols"] = json!(["vless"]);
        }
        ModeOverride::BadReceipt => doc["order"][1] = doc["order"][0].clone(),
        _ => unreachable!(),
    }
    Json(doc).into_response()
}

impl Chain {
    async fn new(count: usize) -> Self {
        let (base, http, listener) = https::bind().await;
        let mut routes = Router::new();
        let mut sites = vec![];
        for index in 0..count {
            let mut cfg = ServerConfig::from_env();
            cfg.host = "127.0.0.1".into();
            cfg.port = 0;
            cfg.db_path = ":memory:".into();
            cfg.allow_private_outbound = true;
            cfg.dev_frontend_url = None;
            cfg.dev_public_url = None;
            cfg.default_settings = RuntimeSettings {
                rate_limit_enabled: false,
                region_policy_geo_fallback: false,
                node_mask_enabled: false,
                ..Default::default()
            };
            let mut state = AppState::new(cfg).unwrap();
            Arc::get_mut(&mut state.exchange)
                .unwrap()
                .set_test_http(http.clone());
            let (public, admin) = spawn_dual(state.clone()).await;
            let audit = share(Audit::default());
            let log = audit.clone();
            let prefix = format!("/g{index}");
            let router = build_public_router(state.clone()).layer(middleware::from_fn(
                move |req: Request, next: Next| inspect(log.clone(), req, next),
            ));
            routes = routes.nest(&prefix, router);
            sites.push(Site {
                state,
                public,
                admin,
                https: format!("{base}{prefix}"),
                audit,
            });
        }
        tokio::spawn(async move {
            axum::serve(
                listener,
                routes.layer(axum::Extension(ConnectInfo(SocketAddr::from((
                    [127, 0, 0, 1],
                    12345,
                ))))),
            )
            .await
            .unwrap()
        });
        Self {
            sites,
            http,
            seen: share(Vec::new()),
        }
    }
    async fn connect(&self, from: usize, to: usize, credential: bool) {
        let src = &self.sites[from];
        let dst = &self.sites[to];
        let id = seed_test_backend(&src.state, "next", &dst.https, "");
        if !credential {
            return;
        }
        let root = format!("{}/api/admin/exchange", dst.admin);
        ok_json(admin(&dst.state, self.http.put(&root)).json(&json!({"mode":"credential"}))).await;
        let key = ok_json(
            admin(&dst.state, self.http.post(format!("{root}/credentials")))
                .json(&json!({"name":"test-hop","rpm":30})),
        )
        .await;
        ok_json(
            admin(
                &src.state,
                self.http
                    .put(format!("{}/api/admin/exchange/backends/{id}", src.admin)),
            )
            .json(&json!({"credential":key["token"]})),
        )
        .await;
    }
    async fn terminal(&self, index: usize) {
        let site = &self.sites[index];
        let private = format!(
            "http://{}/__sg/f/",
            site.state.exchange.listen.get().unwrap()
        );
        let converter = serve(Router::new().route("/sub", axum_get(convert)).with_state(
            Converter {
                private,
                seen: self.seen.clone(),
                http: self.http.clone(),
            },
        ))
        .await;
        seed_test_backend(&site.state, "terminal", &converter, "");
    }
    async fn query(&self) -> String {
        let source =
            serve(Router::new().route("/private-feed", axum_get(|| async { SOURCE }))).await;
        url::form_urlencoded::Serializer::new(String::new())
            .append_pair("target", "clash")
            .append_pair("url", &format!("tag:PrivateTag,{source}/private-feed"))
            .append_pair("rename", "^Vault-@Shown-")
            .finish()
    }
    async fn caps(&self, index: usize) -> Value {
        ok_json(self.http.get(format!("{}{CAP}", self.sites[index].public))).await
    }
    fn assert_hits(&self, index: usize, hits: usize) {
        let state = &self.sites[index].state;
        let status = state
            .node_mask
            .status_json_for_state(state, &state.get_settings());
        assert_eq!(status["stats"]["callbackHits"], hits);
        assert_eq!(status["stats"]["tokensCreated"], hits);
        assert_eq!(status["stats"]["tokensActive"], 0);
    }
}

#[tokio::test]
async fn three_gateways_use_distinct_credentials_and_only_c_reads_back() {
    let c = Chain::new(3).await;
    c.terminal(2).await;
    c.connect(1, 2, true).await;
    c.connect(0, 1, true).await;
    let a = &c.sites[0];
    let b = &c.sites[1];
    configure_rule(a);
    let query = format!("{}&include=^Vault-A$&config={CONFIG}", c.query().await);
    let info = ok_json(
        c.http
            .post(format!("{}/api/public/preflight", a.public))
            .json(&json!({"path":"/sub","query":query})),
    )
    .await;
    assert!(info.get("version").is_none());
    assert_eq!(info["transport"], "native_push");
    let caps = c.caps(1).await;
    assert_eq!(caps["version"], 2);
    assert_eq!(caps["ready"], true);
    assert_eq!(caps["access"], "credential");
    assert!(!caps.to_string().contains("exchange.test"));
    for (site, executors, relays) in [(b, 0, 1), (&c.sites[2], 1, 0)] {
        let listing = ok_json(admin(
            &site.state,
            c.http.get(format!("{}/api/admin/exchange", site.admin)),
        ))
        .await;
        let runtime = &listing["runtime"];
        assert_eq!(runtime["privateExecutors"], executors);
        assert_eq!(runtime["relaysReady"], relays);
        assert_eq!(runtime["relayCandidates"], relays);
        assert_eq!(runtime["ready"], true);
    }
    assert_eq!(
        send(
            c.http
                .post(format!("{}{SUBMIT}", b.public))
                .json(&json!({}))
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    let preview = ok_json(
        c.http
            .post(format!("{}/api/public/preview", a.public))
            .json(&json!({"path":"/sub","query":query})),
    )
    .await;
    assert_eq!(preview["sample"][0]["name"], "Shown-A");
    let link = ok_json(
        c.http
            .post(format!("{}/api/public/short-links", a.public))
            .json(&json!({"targetPath":format!("/sub?{query}")})),
    )
    .await;
    let res = send(
        c.http
            .get(format!("{}{}", a.public, link["path"].as_str().unwrap())),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let doc: Value = serde_yaml::from_slice(&res.bytes().await.unwrap()).unwrap();
    assert_rule(&doc, "Shown-A");
    assert_eq!(doc["proxies"][0]["server"], "alpha.example.test");
    c.assert_hits(0, 0);
    c.assert_hits(1, 0);
    c.assert_hits(2, 2);
    let first = b.audit.lock().unwrap();
    let last = c.sites[2].audit.lock().unwrap();
    assert_eq!((first.probes, last.probes), (1, 1));
    assert_eq!((first.posts.len(), last.posts.len()), (2, 2));
    assert_eq!(first.unexpected + last.unexpected, 0);
    for (left, right) in first.posts.iter().zip(&last.posts) {
        assert_eq!(left["sources"], right["sources"]);
        assert_eq!(left["requestId"], right["requestId"]);
        let x = &left["cascade"];
        let y = &right["cascade"];
        assert_eq!(x["via"].as_array().unwrap().len(), 1);
        assert_eq!(y["via"].as_array().unwrap().len(), 2);
        assert!(x["budgetMs"].as_u64() > y["budgetMs"].as_u64());
        assert!(x["work"].as_u64() > y["work"].as_u64());
    }
}

#[tokio::test]
async fn closed_loop_does_not_recurse_or_fall_back_to_plaintext() {
    let c = Chain::new(3).await;
    c.connect(0, 1, false).await;
    c.connect(1, 2, false).await;
    c.connect(2, 0, false).await;
    let res = tokio::time::timeout(
        Duration::from_secs(3),
        send(
            c.http
                .get(format!("{}/sub?{}", c.sites[0].public, c.query().await)),
        ),
    )
    .await
    .unwrap();
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(res.json::<Value>().await.unwrap()["reason"], "cascade_loop");
    let item = c
        .diagnostic(0, c.sites[0].state.pool.backends()[0].id, false)
        .await;
    assert_eq!(item["reason"], "cascade_loop");
    assert_eq!(item["canAllowLegacy"], false);
    for site in &c.sites {
        let log = site.audit.lock().unwrap();
        assert_eq!(log.probes, 1);
        assert!(log.posts.is_empty());
        assert_eq!(log.unexpected, 0);
    }
}

#[tokio::test]
async fn four_hops_succeed_and_a_fifth_is_refused_before_submission() {
    for n in [5, 6] {
        let c = Chain::new(n).await;
        c.terminal(n - 1).await;
        for i in 0..n - 1 {
            c.connect(i, i + 1, false).await;
        }
        let res = send(
            c.http
                .get(format!("{}/sub?{}", c.sites[0].public, c.query().await)),
        )
        .await;
        if n == 5 {
            assert_eq!(res.status(), StatusCode::OK);
            let doc: Value = serde_yaml::from_slice(&res.bytes().await.unwrap()).unwrap();
            assert_eq!(doc["proxies"][0]["name"], "Shown-B");
            c.assert_hits(4, 1);
        } else {
            assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(
                res.json::<Value>().await.unwrap()["reason"],
                "cascade_depth_exceeded"
            );
            assert!(
                c.sites
                    .iter()
                    .all(|g| g.audit.lock().unwrap().posts.is_empty())
            );
            c.assert_hits(5, 0);
        }
    }
}

#[tokio::test]
async fn private_failure_can_switch_to_native_without_replaying_source() {
    let c = Chain::new(3).await;
    c.terminal(2).await;
    let failed = Arc::new(AtomicU64::new(0));
    let calls = failed.clone();
    let down = serve(Router::new().route(
        "/sub",
        axum_get(move || {
            calls.fetch_add(1, Ordering::Relaxed);
            async { StatusCode::SERVICE_UNAVAILABLE }
        }),
    ))
    .await;
    seed_test_backend(&c.sites[1].state, "offline", &down, "");
    c.connect(1, 2, false).await;
    c.connect(0, 1, false).await;
    let res = send(
        c.http
            .get(format!("{}/sub?{}", c.sites[0].public, c.query().await)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(failed.load(Ordering::Relaxed), 1);
    assert_eq!(c.sites[1].audit.lock().unwrap().posts.len(), 1);
    c.assert_hits(2, 1);
}

async fn example_job(site: &Site) -> Value {
    let mask = crate::node_mask::prepare_v2_snapshot(
        &site.state,
        "target=clash",
        &HeaderMap::new(),
        None,
        Some(SOURCE.as_bytes()),
    )
    .await
    .unwrap();
    let source = String::from_utf8(mask.sources()[0].1.to_vec()).unwrap();
    mask.finish_success();
    json!({"version":2,"requestId":"1234567890abcdef1234567890abcdef","target":"clash","sources":[source],"cascade":{"nonce":"1234567890abcdef1234567890abcdef","via":["1234567890abcdef1234567890abcdef"],"work":16,"budgetMs":5000}})
}

#[tokio::test]
async fn missing_trace_or_peer_support_cannot_reset_the_cascade_budget() {
    let c = Chain::new(2).await;
    c.terminal(1).await;
    c.connect(0, 1, false).await;
    let mut job = example_job(&c.sites[0]).await;
    job.as_object_mut().unwrap().remove("cascade");
    let res = send(
        c.http
            .post(format!("{}{SUBMIT}", c.sites[0].public))
            .json(&job),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    c.sites[1].audit.lock().unwrap().mode = ModeOverride::NoTrace;
    assert_eq!(c.caps(0).await["ready"], false);
    let log = c.sites[1].audit.lock().unwrap();
    assert!(log.posts.is_empty());
    assert_eq!(log.unexpected, 0);
}

#[tokio::test]
async fn relay_never_downgrades_or_calls_an_ordinary_endpoint() {
    let c = Chain::new(2).await;
    c.terminal(1).await;
    c.connect(0, 1, false).await;
    c.sites[1].audit.lock().unwrap().mode = ModeOverride::Missing;
    assert_eq!(c.caps(0).await["ready"], false);
    let log = c.sites[1].audit.lock().unwrap();
    assert_eq!(log.probes, 1);
    assert_eq!(log.unexpected, 0);
    assert!(log.posts.is_empty());
}

#[tokio::test]
async fn intermediate_gateway_advertises_lower_limits_and_rechecks_before_post() {
    let c = Chain::new(2).await;
    c.terminal(1).await;
    c.connect(0, 1, false).await;
    c.sites[1].audit.lock().unwrap().mode = ModeOverride::Small;
    let caps = c.caps(0).await;
    assert_eq!(caps["ready"], true);
    assert_eq!(caps["maxNodes"], 1);
    assert_eq!(caps["maxBytes"], 32768);
    assert_eq!(caps["targets"], json!(["clash"]));
    assert_eq!(caps["protocols"], json!(["vless"]));
    let job = example_job(&c.sites[0]).await;
    let res = send(
        c.http
            .post(format!("{}{SUBMIT}", c.sites[0].public))
            .json(&job),
    )
    .await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert!(c.sites[1].audit.lock().unwrap().posts.is_empty());
    c.assert_hits(1, 0);
}

#[tokio::test]
async fn intermediate_gateway_rejects_bad_receipt_and_reentry_even_with_cached_discovery() {
    let c = Chain::new(3).await;
    c.terminal(2).await;
    c.connect(1, 2, false).await;
    c.connect(0, 1, false).await;
    c.sites[2].audit.lock().unwrap().mode = ModeOverride::BadReceipt;
    let res = send(
        c.http
            .get(format!("{}/sub?{}", c.sites[0].public, c.query().await)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(
        res.json::<Value>().await.unwrap()["reason"],
        "conversion_result_invalid"
    );
    let previous = c.sites[2].audit.lock().unwrap().posts[0].clone();
    // Replay the in-flight C-bound snapshot at B, which already appears in via.
    let reject = send(
        c.http
            .post(format!("{}{SUBMIT}", c.sites[1].public))
            .json(&previous),
    )
    .await;
    assert_eq!(reject.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        reject.json::<Value>().await.unwrap()["reason"],
        "cascade_loop"
    );
    assert_eq!(c.sites[2].audit.lock().unwrap().posts.len(), 1);
    c.assert_hits(2, 1);
}

#[tokio::test]
async fn deadline_stops_slow_downstream_and_invalid_metadata_cannot_choose_a_route() {
    let c = Chain::new(2).await;
    c.terminal(1).await;
    c.connect(0, 1, false).await;
    c.sites[1].audit.lock().unwrap().mode = ModeOverride::Slow;
    assert_eq!(c.caps(0).await["ready"], true);
    let mut job = example_job(&c.sites[0]).await;
    let url = format!("{}{SUBMIT}", c.sites[0].public);
    job["cascade"] = json!({"nonce":"1234567890abcdef1234567890abcdef","via":["1234567890abcdef1234567890abcdef"],"work":16,"budgetMs":300});
    for (key, value) in [
        ("work", json!(17)),
        ("via", json!([])),
        ("budgetMs", json!(30001)),
        ("next", json!("not-a-destination")),
    ] {
        let mut bad = job.clone();
        bad["cascade"][key] = value;
        assert_eq!(
            send(c.http.post(&url).json(&bad)).await.status(),
            StatusCode::BAD_REQUEST
        );
    }
    assert!(c.sites[1].audit.lock().unwrap().posts.is_empty());
    let res = tokio::time::timeout(Duration::from_secs(2), send(c.http.post(&url).json(&job)))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(c.sites[1].audit.lock().unwrap().posts.len(), 1);
    c.assert_hits(1, 0);
}

fn configure_rule(a: &Site) {
    let mut settings = (*a.state.get_settings()).clone();
    settings
        .dynamic_rules
        .push(crate::rule_center::DynamicRule {
            id: "dyn-offline".into(),
            name: "Local rule".into(),
            status: "published".into(),
            spec: crate::rule_center::parse_ini_content(RULE).unwrap(),
            profile: crate::region_policy::RulePostprocessProfile {
                prevent_dns_leak: false,
                ..Default::default()
            },
            ..Default::default()
        });
    a.state.set_settings(settings);
}

#[tokio::test]
async fn three_gateway_aggregate_keeps_source_labels_and_singbox_policy_at_a() {
    let c = Chain::new(3).await;
    c.terminal(2).await;
    c.connect(1, 2, false).await;
    c.connect(0, 1, false).await;
    let a = &c.sites[0];
    configure_rule(a);
    let origin = serve(Router::new().route("/private-feed", axum_get(|| async { SOURCE }))).await;
    let create = |path: &str| {
        admin(
            &a.state,
            c.http
                .post(format!("{}/api/admin/aggregation/{path}", a.admin)),
        )
    };
    let source = ok_json(
        create("sources")
            .json(&json!({"name":"PrivateTag","url":format!("{origin}/private-feed")})),
    )
    .await;
    let profile = ok_json(
        create("profiles")
            .json(&json!({"name":"Offline","sourceIds":[source["id"]],"ruleConfigUrl":CONFIG})),
    )
    .await;
    let token = profile["token"].as_str().unwrap();
    let doc = ok_json(
        c.http
            .get(format!("{}/agg/{token}?target=singbox", a.public)),
    )
    .await;
    let out = doc["outbounds"].as_array().unwrap();
    let group = out.iter().find(|n| n["tag"] == "LocalChoice").unwrap();
    assert_eq!(group["outbounds"], json!(["Vault-B", "DIRECT"]));
    assert!(out.iter().any(|n| n["server"] == "beta.example.test"));
    assert_eq!(doc["route"]["final"], "DIRECT");
    c.assert_hits(0, 0);
    c.assert_hits(1, 0);
    c.assert_hits(2, 1);
    for site in &c.sites[1..] {
        let log = site.audit.lock().unwrap();
        assert_eq!(log.posts.len(), 1);
        assert!(!log.posts[0].to_string().contains(token));
    }
}

#[tokio::test]
async fn revoked_downstream_credential_never_falls_back_to_anonymous_or_other_endpoints() {
    let c = Chain::new(3).await;
    c.terminal(2).await;
    c.connect(1, 2, true).await;
    c.connect(0, 1, true).await;
    let dest = &c.sites[2];
    let query = c.query().await;
    let preview = || {
        c.http
            .post(format!("{}/api/public/preview", c.sites[0].public))
            .json(&json!({"path":"/sub","query":query}))
    };
    assert_eq!(ok_json(preview()).await["ok"], true);
    let root = format!("{}/api/admin/exchange", dest.admin);
    let keys = ok_json(admin(&dest.state, c.http.get(&root))).await;
    let id = keys["credentials"][0]["id"].as_i64().unwrap();
    ok_json(admin(
        &dest.state,
        c.http.delete(format!("{root}/credentials/{id}")),
    ))
    .await;
    let res = send(preview()).await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    c.assert_hits(0, 0);
    c.assert_hits(1, 0);
    c.assert_hits(2, 1);
    let log = dest.audit.lock().unwrap();
    assert_eq!(log.posts.len(), 2);
    assert_eq!(log.unexpected, 0);
}

impl Chain {
    async fn diagnostic(&self, from: usize, id: i64, refresh: bool) -> Value {
        let site = &self.sites[from];
        let root = format!("{}/api/admin/exchange/backends", site.admin);
        if refresh {
            let result = ok_json(admin(
                &site.state,
                self.http.post(format!("{root}/{id}/probe")),
            ))
            .await;
            assert_eq!(result["ok"], true);
        }
        let listing = ok_json(admin(&site.state, self.http.get(root))).await;
        listing["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == id)
            .unwrap()
            .clone()
    }
}

#[tokio::test]
async fn admin_probe_detects_own_https_alias_even_with_healthy_private_executor() {
    let c = Chain::new(1).await;
    c.terminal(0).await;
    let site = &c.sites[0];
    let id = seed_test_backend(&site.state, "public alias", &site.https, "");
    assert_eq!(c.caps(0).await["ready"], true);
    let item = c.diagnostic(0, id, true).await;
    assert_eq!(item["reason"], "backend_self_reference");
    assert_eq!(item["transport"], "native_push");
    assert_eq!(item["canAllowLegacy"], false);
    assert_eq!(item["mask"], false);
    let res = send(
        admin(
            &site.state,
            c.http
                .put(format!("{}/api/admin/exchange/backends/{id}", site.admin)),
        )
        .json(&json!({"allowLegacy":true})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let log = site.audit.lock().unwrap();
    assert_eq!(log.probes, 1);
    assert_eq!(log.unexpected, 0);
    assert!(log.posts.is_empty());
}

#[tokio::test]
async fn admin_probe_distinguishes_no_executor_invalid_response_missing_routes_and_self_reference()
{
    let c = Chain::new(2).await;
    let leaf = &c.sites[1];
    let id = seed_test_backend(&c.sites[0].state, "gateway", &leaf.https, "");
    for (mode, reason) in [
        (ModeOverride::Normal, "backend_no_executor"),
        (ModeOverride::Html, "backend_capability_invalid"),
        (ModeOverride::Missing, "native_protocol_missing"),
        (ModeOverride::MethodNotAllowed, "native_protocol_missing"),
        (ModeOverride::SelfReference, "backend_self_reference"),
        (ModeOverride::UnknownReason, "backend_capability_invalid"),
    ] {
        leaf.audit.lock().unwrap().mode = mode;
        let item = c.diagnostic(0, id, true).await;
        assert_eq!(item["reason"], reason);
        assert!(!item.to_string().contains("private fixture detail"));
        assert_eq!(item["transport"], "native_push");
        assert_eq!(leaf.audit.lock().unwrap().unexpected, 0);
    }
    leaf.audit.lock().unwrap().mode = ModeOverride::Normal;
    c.terminal(1).await;
    let mut settings = (*leaf.state.get_settings()).clone();
    settings.public_convert_enabled = false;
    leaf.state.set_settings(settings.clone());
    let disabled = c.diagnostic(0, id, true).await;
    assert_eq!(disabled["reason"], "service_disabled");
    assert_eq!(disabled["canAllowLegacy"], false);
    settings.public_convert_enabled = true;
    leaf.state.set_settings(settings);
    let ok = c.diagnostic(0, id, true).await;
    assert!(ok.get("version").is_none());
    assert_eq!(ok["reason"], "");
    assert_eq!(ok["mask"], true);
}

#[tokio::test]
async fn admin_probe_uses_healthy_peer_even_if_another_route_loops() {
    let c = Chain::new(3).await;
    c.connect(0, 1, false).await;
    c.connect(1, 0, false).await;
    c.connect(1, 2, false).await;
    c.terminal(2).await;
    let item = c
        .diagnostic(0, c.sites[0].state.pool.backends()[0].id, true)
        .await;
    assert_eq!(item["reason"], "");
    assert!(item.get("version").is_none());
    assert_eq!(item["canAllowLegacy"], false);
    assert_eq!(c.sites[0].audit.lock().unwrap().probes, 1);
    assert_eq!(c.sites[2].audit.lock().unwrap().probes, 1);
}
