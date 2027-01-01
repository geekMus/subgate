//! Real public, admin and private routers on both ends; no public callback or Docker.
use super::*;
use axum::extract::Query;
use https::Mode;
use reqwest::RequestBuilder;
use serde_json::Value;

mod cascade;
mod https;
mod parity;

const SOURCE: &str = "proxies:
- {name: Vault-A, type: vless, server: alpha.example.test, port: 443, uuid: 11111111-2222-4333-8444-555555555555}
- {name: Vault-B, type: vless, server: beta.example.test, port: 8443, uuid: 66666666-7777-4888-8999-aaaaaaaaaaaa}
";
const SOCKS: &str =
    "proxies:\n- {name: Vault-A, type: socks5, server: alpha.example.test, port: 1080}\n";
const RULE: &str = "[custom]
custom_proxy_group=LocalChoice`select`!!GROUP=^PrivateTag$!!^Shown-A$`!!GROUP=^PrivateTag$!!^Vault-B$`[]DIRECT
ruleset=LocalChoice,[]DOMAIN-SUFFIX,route.example.test
ruleset=DIRECT,[]FINAL
";
const CONFIG: &str = "/__sg/rules/dyn-offline.ini";

fn client() -> reqwest::ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
}

async fn send(req: RequestBuilder) -> reqwest::Response {
    req.send()
        .await
        .map_err(reqwest::Error::without_url)
        .unwrap()
}

async fn ok_json(req: RequestBuilder) -> Value {
    let res = send(req).await;
    assert!(res.status().is_success(), "HTTP {}", res.status());
    res.json()
        .await
        .map_err(reqwest::Error::without_url)
        .unwrap()
}

fn admin(state: &AppState, req: RequestBuilder) -> RequestBuilder {
    let (session, _) = state.sessions.create_session(1);
    req.header(
        header::COOKIE,
        format!("{}={session}", crate::auth::SESSION_COOKIE),
    )
}

fn assert_anonymous(text: &str) {
    for marker in [
        "fixture-only",
        "Vault-",
        "Shown-",
        "PrivateTag",
        "LocalChoice",
        "GROUP=",
        "example.test",
        "11111111-2222",
        "66666666-7777",
        "private-feed",
        "dyn-offline",
        "http://",
        "https://",
    ] {
        assert!(
            !text.contains(marker),
            "local data crossed the exchange boundary"
        );
    }
}

#[derive(Clone)]
struct Converter {
    private: String,
    seen: Share<Vec<String>>,
    http: Client,
}

async fn convert(
    State(mock): State<Converter>,
    Query(mut params): Query<HashMap<String, String>>,
) -> String {
    let url = params.remove("url").unwrap();
    assert!(url.starts_with(&mock.private));
    assert_eq!(params["target"], "clash");
    assert_eq!(params["list"], "true");
    assert_eq!(params["emoji"], "false");
    assert!(!params.contains_key("config"));
    assert_anonymous(&serde_json::to_string(&params).unwrap());
    let res = send(mock.http.get(url)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    let body = res
        .text()
        .await
        .map_err(reqwest::Error::without_url)
        .unwrap();
    assert_anonymous(&body);
    let mut doc: Value = serde_yaml::from_str(&body).unwrap();
    let nodes = doc["proxies"].as_array_mut().unwrap();
    for node in nodes.iter() {
        assert!(node["name"].as_str().unwrap().starts_with("sgmask-"));
        assert!(node["server"].as_str().unwrap().ends_with(".invalid"));
    }
    // A must follow B's order, but restore names and credentials from its own map.
    nodes.reverse();
    mock.seen.lock().unwrap().push(body);
    serde_yaml::to_string(&doc).unwrap()
}

async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

struct Gateways {
    a: AppState,
    b: AppState,
    mode: Mode,
    public: String,
    public_b: String,
    admin_b: String,
    admin: String,
    http: Client,
    source: String,
    reads: Arc<AtomicU64>,
    seen: Share<Vec<String>>,
}

impl Gateways {
    async fn new(mode: Mode, mask: bool) -> Self {
        let http = client().build().unwrap();
        let (b, public_b, admin_b, _) = test_admin_state().await;
        let private = format!("http://{}", b.exchange.listen.get().unwrap());
        let seen = share(Vec::new());
        let converter = serve(Router::new().route("/sub", axum_get(convert)).with_state(
            Converter {
                private: format!("{private}/__sg/f/"),
                seen: seen.clone(),
                http: http.clone(),
            },
        ))
        .await;
        let id = seed_test_backend(&b, "converter", &converter, "");
        ok_json(
            admin(
                &b,
                http.put(format!("{admin_b}/api/admin/exchange/backends/{id}")),
            )
            .json(&json!({"callbackBase":private})),
        )
        .await;
        let (remote, tls) = https::start(public_b.clone(), mode, seen.clone()).await;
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
            node_mask_enabled: mask,
            ..Default::default()
        };
        let mut a = AppState::new(cfg).unwrap();
        Arc::get_mut(&mut a.exchange).unwrap().set_test_http(tls);
        let mut settings = (*a.get_settings()).clone();
        settings
            .dynamic_rules
            .push(crate::rule_center::DynamicRule {
                id: "dyn-offline".into(),
                name: "Local rule".into(),
                status: "published".into(),
                spec: crate::rule_center::parse_ini_content(RULE).unwrap(),
                // Exercise portable rules, without injecting Clash-specific fake-IP DNS.
                profile: crate::region_policy::RulePostprocessProfile {
                    prevent_dns_leak: false,
                    ..Default::default()
                },
                ..Default::default()
            });
        a.set_settings(settings);
        let (public, admin) = spawn_dual(a.clone()).await;
        seed_test_backend(&a, "gateway B", &remote, "");
        let reads = Arc::new(AtomicU64::new(0));
        let counter = reads.clone();
        let target = mode.target();
        let body = match target {
            "surge" | "surfboard" | "quan" | "quanx" | "loon" | "mellow" => SOCKS.to_owned(),
            "ss" | "ssr" | "sssub" | "ssd" | "trojan" | "v2ray" => {
                let kind = match target {
                    "ssr" => "ssr",
                    "trojan" => "trojan",
                    "v2ray" => "vmess",
                    _ => "ss",
                };
                let mut node =
                    json!({"type":kind,"name":"Vault-A","server":"alpha.example.test","port":443});
                if kind == "vmess" {
                    node["uuid"] = json!("11111111-2222-4333-8444-555555555555");
                    node["cipher"] = json!("auto");
                    node["alterId"] = json!(0);
                } else {
                    node[concat!("pass", "word")] = json!("fixture-only");
                    if kind == "ss" {
                        node["cipher"] = json!("aes-128-gcm");
                    }
                    if kind == "ssr" {
                        node["cipher"] = json!("aes-128-cfb");
                        node["protocol"] = json!("origin");
                        node["obfs"] = json!("plain");
                    }
                }
                let other = json!({"name":"Vault-B","type":"socks5","server":"beta.example.test","port":1080});
                serde_yaml::to_string(&json!({"proxies":[other,node]})).unwrap()
            }
            _ => SOURCE.to_owned(),
        };
        let feed = serve(Router::new().route(
            "/private-feed",
            axum_get(move || {
                counter.fetch_add(1, Ordering::Relaxed);
                let data = body.clone();
                async move {
                    (
                        [(
                            "subscription-userinfo",
                            "upload=10; download=20; total=100; expire=1893456000",
                        )],
                        data,
                    )
                }
            }),
        ))
        .await;
        Self {
            a,
            b,
            mode,
            public,
            public_b,
            admin_b,
            admin,
            http,
            source: format!("{feed}/private-feed"),
            reads,
            seen,
        }
    }

    fn query(&self, advanced: bool) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("target", self.mode.target());
        if let Some(ver) = self.mode.version() {
            query.append_pair("ver", ver);
        }
        if advanced {
            query
                .append_pair("url", &format!("tag:PrivateTag,{}", self.source))
                .append_pair("include", "^Vault-A$")
                .append_pair("rename", "^Vault-@Shown-")
                .append_pair("config", CONFIG);
        } else {
            query.append_pair("url", &self.source);
        }
        query.finish()
    }

    async fn preflight(&self, query: &str) {
        let info = ok_json(
            self.http
                .post(format!("{}/api/public/preflight", self.public))
                .json(&json!({"path":"/sub","query":query})),
        )
        .await;
        assert_eq!(
            info,
            json!({"ok":true,"target":self.mode.target(),"transport":"native_push"})
        );
        assert_eq!(self.reads.load(Ordering::Relaxed), 0);
        self.assert_callbacks(0);
    }

    async fn text(&self, path: &str) -> String {
        let res = send(self.http.get(format!("{}{path}", self.public))).await;
        assert_eq!(res.status(), StatusCode::OK);
        let text = res
            .text()
            .await
            .map_err(reqwest::Error::without_url)
            .unwrap();
        assert!(!text.contains("sgmask-") && !text.contains("/__sg/"));
        text
    }

    async fn get(&self, path: &str) -> Value {
        serde_yaml::from_str(&self.text(path).await).unwrap()
    }

    fn assert_callbacks(&self, count: usize) {
        assert_eq!(self.seen.lock().unwrap().len(), count);
        for (state, hits) in [(&self.a, 0), (&self.b, count)] {
            let info = state
                .node_mask
                .status_json_for_state(state, &state.get_settings());
            assert_eq!(info["stats"]["tokensCreated"], hits);
            assert_eq!(info["stats"]["callbackHits"], hits);
            assert_eq!(info["stats"]["tokensActive"], 0);
        }
    }
}

fn assert_rule(doc: &Value, name: &str) {
    let groups = doc["proxy-groups"].as_array().unwrap();
    let group = groups.iter().find(|g| g["name"] == "LocalChoice").unwrap();
    assert_eq!(group["proxies"], json!([name, "DIRECT"]));
    assert!(
        doc["rules"]
            .as_array()
            .unwrap()
            .contains(&json!("DOMAIN-SUFFIX,route.example.test,LocalChoice"))
    );
}

#[tokio::test]
async fn ordinary_sub_uses_native_exchange_without_a_public_callback() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let query = app.query(false);
    app.preflight(&query).await;
    let doc = app.get(&format!("/sub?{query}")).await;
    let nodes = doc["proxies"].as_array().unwrap();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0]["name"], "Vault-B");
    assert_eq!(nodes[0]["server"], "beta.example.test");
    assert_eq!(nodes[0]["port"], 8443);
    assert_eq!(nodes[0]["uuid"], "66666666-7777-4888-8999-aaaaaaaaaaaa");
    assert_eq!(nodes[1]["name"], "Vault-A");
    assert_eq!(nodes[1]["server"], "alpha.example.test");
    app.assert_callbacks(1);
}

#[tokio::test]
async fn preview_and_short_link_apply_filters_tags_and_rules_only_at_origin() {
    let app = Gateways::new(Mode::V2("clash"), true).await;
    let query = app.query(true);
    app.preflight(&query).await;
    let preview = ok_json(
        app.http
            .post(format!("{}/api/public/preview", app.public))
            .json(&json!({"path":"/sub","query":query})),
    )
    .await;
    assert_eq!(preview["ok"], true);
    assert_eq!(preview["nodeCount"], 1);
    assert_eq!(preview["sample"][0]["name"], "Shown-A");
    app.assert_callbacks(1);
    let link = ok_json(
        app.http
            .post(format!("{}/api/public/short-links", app.public))
            .json(&json!({"targetPath":format!("/sub?{query}")})),
    )
    .await;
    let doc = app.get(link["path"].as_str().unwrap()).await;
    assert_rule(&doc, "Shown-A");
    assert_eq!(doc["proxies"].as_array().unwrap().len(), 1);
    let node = &doc["proxies"][0];
    assert_eq!(node["name"], "Shown-A");
    assert_eq!(node["uuid"], "11111111-2222-4333-8444-555555555555");
    app.assert_callbacks(2);
    let seen = app.seen.lock().unwrap();
    assert!(seen[0] != seen[1], "snapshots must use fresh aliases");
}

#[tokio::test]
async fn aggregation_uses_local_dynamic_rule_over_restored_nodes() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let feed = serve(Router::new().route(
        "/feed",
        axum_get(|| async {
            concat!(
                "proxies:\n",
                "- {name: Vault-A, type: hysteria2, server: alpha.example.test, port: 443, ",
                "pass", "word: fixture-only, sni: '', obfs: ''}\n",
                "- {name: Vault-B, type: vless, server: beta.example.test, port: 8443, ",
                "uuid: fixture-only, flow: '', encryption: '', servername: '', tls: true}\n"
            )
        }),
    ))
    .await;
    let create = |path: &str| {
        admin(
            &app.a,
            app.http
                .post(format!("{}/api/admin/aggregation/{path}", app.admin)),
        )
    };
    let source = ok_json(
        create("sources").json(&json!({"name":"PrivateTag", "url":format!("{feed}/feed")})),
    )
    .await;
    let profile = ok_json(
        create("profiles")
            .json(&json!({"name":"Offline", "sourceIds":[source["id"]], "ruleConfigUrl":CONFIG})),
    )
    .await;
    let token = profile["token"].as_str().unwrap();
    let response = send(
        app.http
            .get(format!("{}/agg/{token}?target=clash", app.public))
            .header("user-agent", "OpenClash"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let text = response.text().await.unwrap();
    let doc: Value = serde_yaml::from_str(&text).unwrap();
    assert_eq!(doc["proxy-providers"]["Offline"]["payload"], doc["proxies"]);
    assert!(!text.contains("PrivateTag") && !text.contains("private-feed"));
    assert!(!text.contains("sgmask-") && !text.contains("/__sg/"));
    assert_rule(&doc, "Vault-B");
    let nodes = doc["proxies"].as_array().unwrap();
    assert_eq!(nodes.len(), 2);
    let vless = nodes.iter().find(|p| p["name"] == "Vault-B").unwrap();
    assert_eq!(vless["server"], "beta.example.test");
    assert_eq!(vless["flow"], "");
    assert_eq!(vless["encryption"], "");
    assert_eq!(vless["servername"], "");
    assert_eq!(vless["tls"], true);
    let hy2 = nodes.iter().find(|p| p["name"] == "Vault-A").unwrap();
    assert_eq!(hy2[concat!("pass", "word")], "fixture-only");
    assert_eq!(hy2["sni"], "");
    assert_eq!(hy2["obfs"], "");
    app.assert_callbacks(1);
    let seen = app.seen.lock().unwrap();
    assert!(crate::node_mask::validate_v2_body(seen[0].as_bytes()));
    for field in ["flow:", "encryption:", "servername:", "sni:", "obfs:"] {
        assert!(!seen[0].contains(field));
    }
}

#[tokio::test]
async fn singbox_restores_vless_selector_and_domain_route_at_origin() {
    let app = Gateways::new(Mode::V2("singbox"), true).await;
    let query = app.query(true);
    app.preflight(&query).await;
    let text = app.text(&format!("/sub?{query}")).await;
    let doc: Value = serde_json::from_str(&text).unwrap();
    let out = doc["outbounds"].as_array().unwrap();
    let group = out.iter().find(|o| o["tag"] == "LocalChoice").unwrap();
    assert_eq!(group["type"], "selector");
    assert_eq!(group["outbounds"], json!(["Shown-A", "DIRECT"]));
    let node = out.iter().find(|o| o["tag"] == "Shown-A").unwrap();
    assert_eq!(node["type"], "vless");
    assert_eq!(node["server"], "alpha.example.test");
    assert_eq!(node["uuid"], "11111111-2222-4333-8444-555555555555");
    let route = &doc["route"];
    assert_eq!(route["final"], "DIRECT");
    assert!(
        route["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["domain_suffix"] == json!(["route.example.test"])
                && r["outbound"] == "LocalChoice")
    );
    app.assert_callbacks(1);
}

#[tokio::test]
async fn surge_5_restores_socks_proxy_and_translates_rules_at_origin() {
    let app = Gateways::new(Mode::V2("surge"), true).await;
    let query = app.query(true);
    app.preflight(&query).await;
    let text = app.text(&format!("/sub?{query}")).await;
    assert!(text.contains("[Proxy]\nShown-A = socks5, alpha.example.test, 1080\n"));
    assert!(text.contains("LocalChoice = select, Shown-A, DIRECT\n"));
    assert!(text.ends_with("[Rule]\nDOMAIN-SUFFIX,route.example.test,LocalChoice\nFINAL,DIRECT\n"));
    app.assert_callbacks(1);
}

#[tokio::test]
async fn origin_rejects_duplicate_alias_in_receipt() {
    let app = Gateways::new(Mode::BadReceipt, true).await;
    let res = send(
        app.http
            .get(format!("{}/sub?{}", app.public, app.query(false))),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    let err: Value = res.json().await.unwrap();
    assert_eq!(err["reason"], "conversion_result_invalid");
    assert_eq!(err["retryable"], false);
    app.assert_callbacks(1);
}

#[tokio::test]
async fn wrong_wire_version_is_rejected_before_source_read_or_submission() {
    let app = Gateways::new(Mode::WrongVersion, true).await;
    let query = app.query(false);
    for req in [
        app.http
            .post(format!("{}/api/public/preflight", app.public))
            .json(&json!({"path":"/sub","query":query})),
        app.http.get(format!("{}/sub?{query}", app.public)),
    ] {
        let res = send(req).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            res.json::<Value>().await.unwrap()["reason"],
            "backend_capability_invalid"
        );
    }
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    app.assert_callbacks(0);
}

#[tokio::test]
async fn auto_https_missing_capabilities_never_forwards_the_source() {
    let app = Gateways::new(Mode::Missing, false).await;
    let res = send(
        app.http
            .get(format!("{}/sub?{}", app.public, app.query(false))),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        res.json::<Value>().await.unwrap()["reason"],
        "native_protocol_missing"
    );
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    app.assert_callbacks(0);
}

#[tokio::test]
async fn aggregate_extended_target_without_rule_does_not_fall_back_to_yaml() {
    let app = Gateways::new(Mode::V2("surge"), false).await;
    let create = |path: &str| {
        admin(
            &app.a,
            app.http
                .post(format!("{}/api/admin/aggregation/{path}", app.admin)),
        )
    };
    let source =
        ok_json(create("sources").json(&json!({"name":"PrivateTag","url":app.source}))).await;
    let profile = ok_json(
        create("profiles")
            .json(&json!({"name":"Offline","sourceIds":[source["id"]],"ruleConfigUrl":CONFIG})),
    )
    .await;
    let token = profile["token"].as_str().unwrap();
    let body = app
        .text(&format!("/agg/{token}?target=surge&ver=5&raw=1"))
        .await;
    assert!(
        body.contains("[Proxy]")
            && body.contains("alpha.example.test")
            && !body.contains("LocalChoice")
    );
    for q in ["target=unknown", "target=surge&ver=7"] {
        let res = send(
            app.http
                .get(format!("{}/agg/{token}?{q}&raw=1", app.public)),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
    app.assert_callbacks(1);
}

#[tokio::test]
async fn preview_counts_only_the_selected_protocol() {
    let app = Gateways::new(Mode::V2("ss"), false).await;
    let res = ok_json(
        app.http
            .post(format!("{}/api/public/preview", app.public))
            .json(&json!({"path":"/sub","query":app.query(false)})),
    )
    .await;
    assert_eq!(res["nodeCount"], 1);
    assert_eq!(res["sample"][0]["name"], "Vault-A");
    app.assert_callbacks(0);
}

#[tokio::test]
async fn preflight_rejects_policy_conflicts_and_has_an_independent_budget() {
    let app = Gateways::new(Mode::V2("surge"), false).await;
    let mut settings = (*app.a.get_settings()).clone();
    settings
        .dynamic_rules
        .iter_mut()
        .find(|r| r.id == "dyn-offline")
        .unwrap()
        .profile
        .prevent_dns_leak = true;
    app.a.set_settings(settings);
    let check = |query: String| {
        app.http
            .post(format!("{}/api/public/preflight", app.public))
            .json(&json!({"path":"/sub","query":query}))
    };
    let err = send(check(app.query(true))).await;
    assert_eq!(err.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        err.json::<Value>().await.unwrap()["reason"],
        "rule_not_representable"
    );
    for _ in 1..30 {
        assert_eq!(send(check(app.query(false))).await.status(), StatusCode::OK);
    }
    assert_eq!(
        send(check(app.query(false))).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    assert!(
        app.text(&format!("/sub?{}", app.query(false)))
            .await
            .contains("[Proxy]")
    );
    app.assert_callbacks(1);
}

#[tokio::test]
async fn auto_node_clients_skip_rules_without_changing_the_shared_link() {
    for (target, ua, scheme) in [
        ("mixed", "Shadowrocket/2.2", "vless://"),
        ("v2ray", "v2rayNG/1.9", "vmess://"),
    ] {
        // Only the Clash client of the shared link should submit a conversion.
        let mode = Mode::V2(if target == "mixed" { "clash" } else { target });
        let app = Gateways::new(mode, true).await;
        let mut query =
            app.query(true)
                .replacen(&format!("target={}", mode.target()), "target=auto", 1);
        // The portal includes the Clash field preference even before it knows the client.
        query.push_str("&new_name=true");
        let post = |endpoint: &str, query: &str| {
            app.http
                .post(format!("{}/api/public/{endpoint}", app.public))
                .header(header::USER_AGENT, ua)
                .json(&json!({"path":"/sub","query":query}))
        };
        let info = ok_json(post("preflight", &query)).await;
        assert_eq!(info, json!({"ok":true,"target":target,"transport":"local"}));
        assert_eq!(app.reads.load(Ordering::Relaxed), 0);
        let preview = ok_json(post("preview", &query)).await;
        assert_eq!(preview["ok"], true);
        assert_eq!(preview["format"], "base64");
        assert_eq!(preview["nodeCount"], 1);
        assert_eq!(preview["sample"][0]["name"], "Shown-A");
        assert!(preview["ruleCount"].is_null() && preview["groupCount"].is_null());
        let path = format!("/sub?{query}");
        let short = ok_json(
            app.http
                .post(format!("{}/api/public/short-links", app.public))
                .json(&json!({"targetPath":path})),
        )
        .await;
        let short = short["path"].as_str().unwrap();
        // The external config cannot be downloaded; node-only requests must never try.
        let external = format!(
            "/sub?target=auto&url={}&config=https://cfg.example.test/offline.ini",
            app.source
        );
        let builtin = format!(
            "/sub?target=auto&url={}&config={}",
            app.source,
            crate::builtin_rules::all()[0].route_path()
        );
        for link in [path.as_str(), short, &external, &builtin] {
            let res = send(
                app.http
                    .get(format!("{}{link}", app.public))
                    .header(header::USER_AGENT, ua),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK, "{target}");
            let body = crate::parser::decode_base64_loose(&res.text().await.unwrap()).unwrap();
            assert!(body.starts_with(scheme.as_bytes()));
        }
        app.assert_callbacks(0);
        if target == "mixed" {
            assert_rule(&app.get(short).await, "Shown-A");
            app.assert_callbacks(1);
        }
    }
}

#[tokio::test]
async fn auto_node_clients_keep_config_guards_and_explicit_conflicts() {
    let app = Gateways::new(Mode::V2("mixed"), true).await;
    for (params, reason) in [
        (
            "target=auto&config=http://169.254.169.254/latest",
            "ssrf_metadata_blocked",
        ),
        (
            "target=auto&config=https://a.example.test&CONFIG=https://b.example.test",
            "multiple_config_params",
        ),
        (
            "target=auto&list=true&config=/__sg/rules/dyn-offline.ini",
            "rule_not_representable",
        ),
        (
            "target=mixed&config=/__sg/rules/dyn-offline.ini",
            "rule_not_representable",
        ),
        (
            "target=v2ray&config=https://cfg.example.test/offline.ini",
            "rule_not_representable",
        ),
        (
            "target=clash&list=true&config=/__sg/rules/dyn-offline.ini",
            "rule_not_representable",
        ),
    ] {
        let query = format!("{params}&url={}", app.source);
        let res = send(
            app.http
                .post(format!("{}/api/public/preflight", app.public))
                .header(header::USER_AGENT, "Shadowrocket/2.2")
                .json(&json!({"path":"/sub","query":query})),
        )
        .await;
        assert!(res.status().is_client_error());
        assert_eq!(res.json::<Value>().await.unwrap()["reason"], reason);
    }
    assert_eq!(app.reads.load(Ordering::Relaxed), 0);
    app.assert_callbacks(0);
}

#[tokio::test]
async fn every_rule_target_renders_the_requested_domain_policy() {
    use crate::exchange::formats;
    for &target in formats::TARGETS {
        if formats::node_only(target) {
            continue;
        }
        let modes = if target == "surge" {
            ["2", "3", "4", "5", "6"].map(Mode::Surge).to_vec()
        } else {
            vec![Mode::V2(target)]
        };
        for mode in modes {
            let app = Gateways::new(mode, false).await;
            if matches!(target, "quan" | "mellow") {
                let mut settings = (*app.a.get_settings()).clone();
                let rule = settings
                    .dynamic_rules
                    .iter_mut()
                    .find(|r| r.id == "dyn-offline")
                    .unwrap();
                // Neither client can express the automatic latency-based fallback group.
                rule.profile.region_fallback_enabled = false;
                if target == "mellow" {
                    // Mellow has no manual selector. Use a genuine group-free policy.
                    rule.spec = crate::rule_center::parse_ini_content(
                        "[custom]\nruleset=REJECT,[]DOMAIN-SUFFIX,route.example.test\nruleset=DIRECT,[]FINAL\n",
                    ).unwrap();
                }
                app.a.set_settings(settings);
            }
            let query = app.query(true);
            app.preflight(&query).await;
            let text = app.text(&format!("/sub?{query}")).await;
            match target {
                "clash" | "clashr" | "mihomo" => {
                    assert_rule(&serde_yaml::from_str(&text).unwrap(), "Shown-A")
                }
                "singbox" => {
                    let doc: Value = serde_json::from_str(&text).unwrap();
                    assert!(doc["route"]["rules"].as_array().unwrap().iter().any(|r| {
                        r["domain_suffix"] == json!(["route.example.test"])
                            && r["outbound"] == "LocalChoice"
                    }));
                }
                "quan" | "quanx" => assert!(
                    text.ends_with("HOST-SUFFIX,route.example.test,LocalChoice\nFINAL,direct\n"),
                    "{target}"
                ),
                "mellow" => assert!(text.ends_with(
                    "[RoutingRule]\nDOMAIN-SUFFIX,route.example.test,REJECT\nFINAL,DIRECT\n"
                )),
                "surge" | "loon" | "surfboard" => assert!(
                    text.ends_with(
                        "[Rule]\nDOMAIN-SUFFIX,route.example.test,LocalChoice\nFINAL,DIRECT\n"
                    ),
                    "{target}"
                ),
                _ => panic!("missing rule assertion for {target}"),
            }
            app.assert_callbacks(1);
        }
    }
}

#[tokio::test]
async fn list_mode_exports_only_nodes_or_rejects_unsupported_mellow() {
    use crate::exchange::formats;
    for &target in formats::TARGETS {
        let app = Gateways::new(Mode::V2(target), false).await;
        let query = format!("{}&list=true", app.query(false));
        let check = send(
            app.http
                .post(format!("{}/api/public/preflight", app.public))
                .json(&json!({"path":"/sub", "query":query})),
        )
        .await;
        assert_eq!(app.reads.load(Ordering::Relaxed), 0);
        let res = send(app.http.get(format!("{}/sub?{query}", app.public))).await;
        if target == "mellow" {
            for response in [check, res] {
                assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
                assert_eq!(
                    response.json::<Value>().await.unwrap()["reason"],
                    "unsupported_options"
                );
            }
            assert_eq!(app.reads.load(Ordering::Relaxed), 0);
            app.assert_callbacks(0);
            continue;
        }
        assert_eq!(check.status(), StatusCode::OK, "{target}");
        assert_eq!(res.status(), StatusCode::OK, "{target}");
        let text = res.text().await.unwrap();
        let valid = match target {
            "clash" | "clashr" | "mihomo" | "singbox" | "sssub" => {
                let doc: Value = serde_yaml::from_str(&text).unwrap();
                let key = match target {
                    "singbox" => "outbounds",
                    "sssub" => "servers",
                    _ => "proxies",
                };
                doc[key][0].get("server").is_some()
                    && doc.get("rules").is_none()
                    && doc.get("route").is_none()
                    && doc.get("proxy-groups").is_none()
            }
            "ssd" => text.starts_with("ssd://"),
            "uri" | "mixed" => text.starts_with("vless://"),
            "v2ray" => text.starts_with("vmess://"),
            "ss" | "ssr" | "trojan" => text.starts_with(&format!("{target}://")),
            "quan" => crate::parser::decode_base64_loose(&text)
                .unwrap()
                .starts_with(b"socks://"),
            "surge" | "loon" | "surfboard" | "quanx" => {
                text.lines().count() == 1 && text.contains("alpha.example.test")
            }
            _ => false,
        };
        assert!(valid, "{target}");
        if matches!(target, "mixed" | "v2ray") {
            let preview = ok_json(
                app.http
                    .post(format!("{}/api/public/preview", app.public))
                    .json(&json!({"path":"/sub","query":query})),
            )
            .await;
            assert_eq!(preview["format"], "uri_list");
            assert_eq!(preview["nodeCount"], text.lines().count());
        }
        app.assert_callbacks(usize::from(
            !formats::node_only(target) && target != "singbox",
        ));
    }
}

#[tokio::test]
async fn every_advertised_target_renders_a_matching_subscription() {
    use crate::exchange::formats;
    for &target in formats::TARGETS {
        let app = Gateways::new(Mode::V2(target), false).await;
        let query = format!(
            "{}&insert=false&emoji=false&list=false&expand=false&fdn=false",
            app.query(false)
        );
        let local = formats::node_only(target) || target == "singbox";
        let info = ok_json(
            app.http
                .post(format!("{}/api/public/preflight", app.public))
                .json(&json!({"path":"/sub","query":query})),
        )
        .await;
        assert!(info.get("version").is_none());
        assert_eq!(
            info["transport"],
            if local { "local" } else { "native_push" },
            "{target}"
        );
        assert_eq!(app.reads.load(Ordering::Relaxed), 0);
        let res = send(app.http.get(format!("{}/sub?{query}", app.public))).await;
        assert_eq!(res.status(), StatusCode::OK, "{target}");
        let text = res.text().await.unwrap();
        let decoded =
            |s: &str| String::from_utf8(crate::parser::decode_base64_loose(s).unwrap()).unwrap();
        let valid = match target {
            "clash" | "clashr" | "mihomo" => {
                serde_yaml::from_str::<Value>(&text).unwrap()["proxies"][0]["name"] == "Vault-B"
            }
            "singbox" => serde_json::from_str::<Value>(&text).unwrap()["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["tag"] == "Vault-A"),
            "sssub" => {
                serde_json::from_str::<Value>(&text).unwrap()["servers"][0]["server"]
                    == "alpha.example.test"
            }
            "ssd" => decoded(text.strip_prefix("ssd://").unwrap()).contains("alpha.example.test"),
            "uri" => text.starts_with("vless://"),
            "mixed" => decoded(&text).starts_with("vless://"),
            "v2ray" => decoded(&text).starts_with("vmess://"),
            "ss" | "ssr" | "trojan" => decoded(&text).starts_with(&format!("{target}://")),
            "surge" | "loon" | "surfboard" => {
                text.contains("[Proxy]") && text.contains("alpha.example.test")
            }
            "quan" => text.contains("[SERVER]") && text.contains("[TCP]"),
            "quanx" => text.contains("[server_local]") && text.contains("[filter_local]"),
            "mellow" => text.contains("[Endpoint]") && text.contains("alpha.example.test"),
            _ => false,
        };
        assert!(valid && !text.contains("sgmask-"), "{target}");
        app.assert_callbacks(usize::from(!local));
    }
}

#[tokio::test]
async fn verified_native_https_backend_cannot_be_downgraded_to_legacy() {
    let app = Gateways::new(Mode::V2("clash"), false).await;
    let query = app.query(false);
    app.preflight(&query).await;

    let remote_id = app.a.pool.backends()[0].id;
    let items = ok_json(admin(
        &app.a,
        app.http
            .get(format!("{}/api/admin/exchange/backends", app.admin)),
    ))
    .await["items"]
        .as_array()
        .unwrap()
        .clone();
    let entry = items.iter().find(|v| v["id"] == remote_id).unwrap();
    assert_eq!(entry["transport"], "native_push");
    assert!(entry.get("version").is_none());
    assert_eq!(entry["autoTransport"], "native_push");
    assert_eq!(entry["canAllowLegacy"], false);
    assert_eq!(entry["allowLegacy"], false);

    let downgrade = send(
        admin(
            &app.a,
            app.http.put(format!(
                "{}/api/admin/exchange/backends/{remote_id}",
                app.admin
            )),
        )
        .json(&json!({"allowLegacy": true})),
    )
    .await;
    assert_eq!(downgrade.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn dynamic_rule_uses_restored_server_geo_not_name_flag_or_legacy_alias() {
    let app = Gateways::new(Mode::V2("clash"), true).await;
    let mut settings = (*app.a.get_settings()).clone();
    settings.geo_mode = "local".into();
    settings.geo_local_db_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/server/tests/fixtures/GeoIP2-City-Test.mmdb"
    )
    .into();
    settings.region_policy_geo_fallback = true;
    let rule = settings
        .dynamic_rules
        .iter_mut()
        .find(|rule| rule.id == "dyn-offline")
        .unwrap();
    rule.profile.region_aliases = vec![crate::region_policy::RegionAliasRule {
        token: "Vault".into(),
        iso2: "US".into(),
    }];
    app.a.set_settings(settings);
    let feed = serve(Router::new().route("/private-feed", axum_get(|| async {
        "proxies:\n- {name: '🇯🇵 日本', type: socks5, server: 81.2.69.142, port: 1080}\n- {name: Vault-B, type: socks5, server: 81.2.69.142, port: 1081}\n- {name: '🇩🇪 德国', type: socks5, server: 127.0.0.1, port: 1080}\n"
    }))).await;
    let path = format!("/sub?target=clash&url={feed}/private-feed&config={CONFIG}");
    let doc = app.get(&path).await;
    let groups = doc["proxy-groups"].as_array().unwrap();
    let members = |name: &str| {
        groups
            .iter()
            .find(|g| g["name"] == name)
            .map(|g| &g["proxies"])
    };
    assert_eq!(members("🇬🇧 英国节点"), Some(&json!(["Vault-B", "🇯🇵 日本"])));
    assert_eq!(members("🌐 其他节点"), Some(&json!(["🇩🇪 德国"])));
    assert!(members("🇯🇵 日本节点").is_none() && members("🇩🇪 德国节点").is_none());
    assert_eq!(
        app.a
            .metrics
            .region_geo_lookups_total
            .load(Ordering::Relaxed),
        2
    );
    app.assert_callbacks(1);
    assert!(!app.seen.lock().unwrap()[0].contains("81.2.69.142"));

    // A policy change must take effect on the same subscription URL.
    let mut settings = (*app.a.get_settings()).clone();
    let rule = settings
        .dynamic_rules
        .iter_mut()
        .find(|rule| rule.id == "dyn-offline")
        .unwrap();
    rule.profile.region_groups_enabled = false;
    rule.profile.auto_rename_nodes = true;
    rule.profile.node_rename_style = crate::region_policy::NodeRenameStyle::EntryPrefix;
    app.a.set_settings(settings);
    let updated = app.get(&path).await;
    let names: Vec<_> = updated["proxies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|proxy| proxy["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"🇬🇧 英国入口 · 🇯🇵 日本"));
    assert!(names.contains(&"🇬🇧 英国入口 · Vault-B"));
    assert!(names.contains(&"🇩🇪 德国"));
    assert!(
        updated["proxy-groups"]
            .as_array()
            .unwrap()
            .iter()
            .all(|group| {
                group["name"] != "🇬🇧 英国节点" && group["name"] != "🌐 其他节点"
            })
    );
}

#[tokio::test]
async fn mihomo_provider_follows_final_nodes_without_exporting_source_config() {
    let app = Gateways::new(Mode::V2("clash"), true).await;
    let traffic = "upload=10; download=20; total=100; expire=1893456000";
    let feed = serve(Router::new().route(
        "/feed",
        axum_get(move || async move {
            let source = format!("{SOURCE}proxy-providers:\n  PrivateTag:\n    type: http\n    url: https://private.example.test/fixture-only\n    header: {{X-Private: [fixture-only]}}\n");
            ([("subscription-userinfo", traffic)], source)
        }),
    )).await;
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("target", "auto")
        .append_pair("url", &format!("tag:PrivateTag,{feed}/feed"))
        .append_pair("config", CONFIG)
        .append_pair("include", "^Vault-A$")
        .append_pair("rename", "^Vault-@Shown-")
        .append_pair("filename", "Public")
        .finish();
    let path = format!("/sub?{query}");
    let response = send(
        app.http
            .get(format!("{}{path}", app.public))
            .header("user-agent", "clash-verge/v2.4.5"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["subscription-userinfo"], traffic);
    assert_eq!(response.headers()[header::VARY], "User-Agent");
    let text = response.text().await.unwrap();
    let doc: Value = serde_yaml::from_str(&text).unwrap();
    assert_rule(&doc, "Shown-A");
    assert_eq!(doc["proxies"].as_array().unwrap().len(), 1);
    assert_eq!(doc["proxy-providers"]["Public"]["type"], "inline");
    assert_eq!(doc["proxy-providers"]["Public"]["payload"], doc["proxies"]);
    assert_eq!(
        crate::parser::extract_node_count(&[], text.as_bytes()),
        Some(1)
    );
    for marker in [
        "PrivateTag",
        "fixture-only",
        "Vault-B",
        "sgmask-",
        "/__sg/",
        "127.0.0.1",
    ] {
        assert!(!text.contains(marker));
    }
    let short = ok_json(
        app.http
            .post(format!("{}/api/public/short-links", app.public))
            .json(&json!({"targetPath": path})),
    )
    .await;
    let short = send(
        app.http
            .get(format!("{}{}", app.public, short["path"].as_str().unwrap()))
            .header("user-agent", "OpenClash"),
    )
    .await;
    assert_eq!(short.status(), StatusCode::OK);
    let short_doc: Value = serde_yaml::from_slice(&short.bytes().await.unwrap()).unwrap();
    assert_eq!(short_doc["proxy-providers"], doc["proxy-providers"]);
    let plain = app.get(&path).await;
    assert!(plain.get("proxy-providers").is_none());
    assert_eq!(plain["proxies"], doc["proxies"]);
    assert_eq!(plain["proxy-groups"], doc["proxy-groups"]);
    assert_eq!(plain["rules"], doc["rules"]);
    app.assert_callbacks(3);
}
