use super::*;
use crate::config::ServerConfig;

const JP: &str = "trojan://fixture-a@one.example.test:443?type=ws&host=cdn.example.test&path=%2Fsocket#Tokyo%2002";
const HK: &str = "vless://11111111-2222-3333-4444-555555555555@two.example.test:8443?security=reality&pbk=fixture-b&sid=abcd#HK%2001";

fn state() -> AppState {
    let mut cfg = ServerConfig::from_env();
    cfg.db_path = ":memory:".into();
    cfg.port = 0;
    cfg.default_settings = RuntimeSettings::default();
    AppState::new(cfg).unwrap()
}

fn query(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

#[test]
fn preflight_bounds_regexes_and_expansion() {
    for (key, value) in [
        ("include", "["),
        ("exclude", "(?=lookahead)"),
        ("include", "a{1000000}"),
        ("rename", "invalid"),
        ("rename", "@missing"),
        ("rename", "foo@bar`bad"),
        ("rename", "(foo)@$2"),
        ("rename", "(foo)@${unknown}"),
        ("rename", "foo@\r"),
        ("rename", &"a@b`".repeat(17)),
        ("include", &"x".repeat(513)),
        ("rename", &format!("foo@{}", "x".repeat(257))),
    ] {
        assert_eq!(
            validate_v2_options(&query(&[(key, value)])),
            Err(Failure::new(400, "invalid_filter", false))
        );
    }
    let opts = Options::parse(&query(&[("rename", "(.*)@$1$1")])).unwrap();
    assert_eq!(opts.decorate(&"a".repeat(600), "ss"), Err(INVALID_FILTER));
    assert_eq!(
        rename(&"x".repeat(200), &compile("x").unwrap(), "y"),
        Err(INVALID_FILTER)
    );
    assert!(validate_v2_options("include=&rename=&exclude=").is_ok());
    let opts = Options::parse(&query(&[("rename", r"(?P<area>HK) (.*)@\2-${area}-$$")])).unwrap();
    assert_eq!(opts.decorate("HK 01", "ss").unwrap(), "01-HK-$");
    assert!(!supported("surge", 3, "trojan"));
    assert!(supported("surge", 4, "trojan"));
    assert!(supported("surge", 5, "tuic"));
    assert!(!supported("surge", 5, "vless"));
}

#[tokio::test]
async fn tagged_sources_are_filtered_sorted_and_restored_in_wire_order() {
    let state = state();
    let sources = format!("tag:select-a,{JP}|tag:select-b,{HK}|tag:select-c,{HK}|tag:block-d,{JP}");
    let query = query(&[
        ("target", "clash"),
        ("url", &sources),
        ("include", "^select-|Tokyo"),
        ("exclude", "^block-d$"),
        ("rename", "^Tokyo (.*)$@Japan $1`^Japan@JP"),
        ("emoji", "true"),
        ("append_type", "true"),
        ("sort", "true"),
        ("udp", "1"),
        ("tfo", "true"),
        ("xudp", "true"),
        ("scv", "false"),
    ]);
    let mut req = prepare_v2_snapshot(&state, &query, &HeaderMap::new(), None, None)
        .await
        .unwrap();
    assert!(req.forward_query_raw().is_empty());
    assert_eq!(req.source_labels(), ["select-b", "select-c", "select-a"]);
    let wire = req.sources();
    assert_eq!(wire.len(), 1);
    let (prefix, body) = &wire[0];
    assert!(prefix.is_empty());
    assert!(validate_snapshot_body(body));
    assert!(req.validate_remote_output(body));
    let fake = std::str::from_utf8(body).unwrap();
    for text in [
        ".example.test",
        "fixture-",
        "abcd#",
        "11111111",
        "Tokyo",
        "HK 01",
        "JP 02",
        "select-",
        "block-",
        "Japan",
        "socket",
    ] {
        assert!(!fake.contains(text));
    }
    let anon: YamlValue = serde_yaml::from_slice(body).unwrap();
    let ids: HashSet<_> = anon["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 3);
    let real = req.restored_nodes().unwrap();
    let nodes = real["proxies"].as_sequence().unwrap();
    assert_eq!(nodes.len(), 3);
    assert_eq!(nodes[0]["name"], "🇭🇰 HK 01 [VLESS]");
    assert_eq!(nodes[1]["name"], "🇭🇰 HK 01 [VLESS] 2");
    assert_eq!(nodes[2]["name"], "🇯🇵 JP 02 [TROJAN]");
    for (i, proxy) in nodes.iter().enumerate() {
        assert_eq!(proxy["type"], anon["proxies"][i]["type"]);
        assert_eq!(proxy["udp"], true);
        assert_eq!(proxy["tfo"], true);
        assert_eq!(proxy["skip-cert-verify"], false);
    }
    assert_eq!(nodes[0]["server"], "two.example.test");
    assert_eq!(nodes[0]["port"], 8443);
    assert_eq!(nodes[0]["packet-encoding"], "xudp");
    assert_eq!(nodes[0]["reality-opts"]["public-key"], "fixture-b");
    assert_eq!(nodes[0]["reality-opts"]["short-id"], "abcd");
    assert_eq!(nodes[2]["ws-opts"]["path"], "/socket");
    assert_eq!(nodes[2]["ws-opts"]["headers"]["Host"], "cdn.example.test");
    assert!(nodes[2].get("packet-encoding").is_none());
    assert_eq!(
        state.node_mask.status_json(&state.get_settings())["stats"]["tokensCreated"],
        0
    );
    req.finish_success();
}

#[tokio::test]
async fn singbox_json_and_base64_preserve_tls_and_skip_non_nodes() {
    let state = state();
    let raw = json!({"outbounds":[
        {"type":"selector", "tag":"route", "outbounds":["Hong Kong"]},
        {"type":"direct", "tag":"direct"},
        {"type":"vless", "tag":"Hong Kong", "server":"one.example.test", "server_port":443,
            "uuid":"fixture-id", "flow":"xtls-rprx-vision", "packet_encoding":"xudp",
            "tls":{"enabled":true, "server_name":"edge.example.test", "insecure":false, "alpn":["h2"],
                "reality":{"enabled":true,"public_key":"fixture-key","short_id":"01ab"},
                "utls":{"enabled":true,"fingerprint":"chrome"}},
            "transport":{"type":"grpc","service_name":"secret-service"}}
    ], "route":{"final":"route"}}).to_string();
    for input in [raw.clone(), base64_encode_standard(raw.as_bytes())] {
        let mut req = prepare_v2_snapshot(
            &state,
            "target=singbox&group=local&xudp=false",
            &HeaderMap::new(),
            None,
            Some(input.as_bytes()),
        )
        .await
        .unwrap();
        assert_eq!(req.source_labels(), ["local"]);
        let wire = req.sources();
        assert!(validate_snapshot_body(&wire[0].1));
        let doc = req.restored_nodes().unwrap();
        assert_eq!(doc.as_mapping().unwrap().len(), 1);
        let nodes = doc["proxies"].as_sequence().unwrap();
        assert_eq!(nodes.len(), 1);
        let node = &nodes[0];
        assert_eq!(node["name"], "Hong Kong");
        assert_eq!(node["uuid"], "fixture-id");
        assert_eq!(node["servername"], "edge.example.test");
        assert_eq!(node["reality-opts"]["public-key"], "fixture-key");
        assert_eq!(node["client-fingerprint"], "chrome");
        assert_eq!(node["grpc-opts"]["grpc-service-name"], "secret-service");
        assert!(node.get("packet-encoding").is_none());
        req.finish_success();
    }
}

#[tokio::test]
async fn local_extensions_and_metadata_do_not_relax_wire_validation() {
    let state = state();
    let raw = "proxies:\n- name: HK\n  group: local-team\n  type: vless\n  uuid: fixture-id\n  server: one.example.test\n  port: '443'\n  network: ws\n  tls: true\n  ws-opts:\n    path: /socket\n    headers: {Host: edge.example.test, X-Test: [one, two]}\n  smux: {enabled: true, protocol: h2mux}\nrules: [ignored]\n";
    let mut req = prepare_v2_snapshot(
        &state,
        "target=clash&tls13=true&include=local-team",
        &HeaderMap::new(),
        None,
        Some(raw.as_bytes()),
    )
    .await
    .unwrap();
    let wire = req.sources();
    assert!(!validate_snapshot_body(&wire[0].1));
    assert!(
        !std::str::from_utf8(&wire[0].1)
            .unwrap()
            .contains("local-team")
    );
    assert_eq!(req.source_labels(), ["local-team"]);
    let doc = req.restored_nodes().unwrap();
    let n = &doc["proxies"][0];
    assert_eq!(n["tls13"], true);
    assert_eq!(n["smux"]["protocol"], "h2mux");
    assert_eq!(n["ws-opts"]["headers"]["X-Test"][1], "two");
    assert!(doc.get("rules").is_none());
    req.restorer.as_mut().unwrap().userinfo = Some("total=100".to_string());
    let mut response = CachedResponse {
        status: 200,
        body: Bytes::new(),
        headers: vec![
            ("Subscription-Userinfo".into(), "total=999".into()),
            (
                "profile-web-page-url".into(),
                "http://127.0.0.1/__sg/f/fixture".into(),
            ),
        ],
    };
    req.apply_local_headers(&mut response);
    req.apply_local_headers(&mut response);
    assert_eq!(
        response.headers,
        [
            ("subscription-userinfo".to_string(), "total=100".to_string()),
            ("x-subgate-node-mask".to_string(), "applied".to_string())
        ]
    );
    req.finish_success();
}

#[tokio::test]
async fn aggregate_metadata_never_becomes_a_wire_field() {
    let state = state();
    let raw = "proxies: [{type: vless, tag: label-a, sgRegion: HK, remarks: alternate, server: one.example.test, port: 443, uuid: fixture-id}]";
    let mut req = prepare_v2_snapshot(
        &state,
        "target=clash",
        &HeaderMap::new(),
        None,
        Some(raw.as_bytes()),
    )
    .await
    .unwrap();
    let sources = req.sources();
    assert!(validate_snapshot_body(&sources[0].1));
    let wire = std::str::from_utf8(&sources[0].1).unwrap();
    for private in [
        "label-a",
        "alternate",
        "sgRegion",
        "one.example.test",
        "fixture-id",
    ] {
        assert!(!wire.contains(private));
    }
    assert_eq!(
        req.restored_nodes().unwrap()["proxies"][0]["name"],
        "label-a"
    );
    req.finish_success();
}

#[tokio::test]
async fn unsupported_data_and_empty_selection_fail_closed() {
    let state = state();
    for (query, raw) in [
        (
            "target=clash",
            "proxies: [{name: name, type: vless, server: test, port: 443}]",
        ),
        (
            "target=clash",
            "proxies: [{type: socks5, server: test, port: 443, dialer-proxy: other}]",
        ),
        (
            "target=clash",
            r#"{"outbounds":[{"type":"socks","server":"test","server_port":443,"detour":"unknown"}]}"#,
        ),
        ("target=clash&exclude=Tokyo", JP),
        ("target=clash&rename=invalid", HK),
        ("target=clash", &format!("{JP}\nbad://malformed")),
    ] {
        let result =
            prepare_v2_snapshot(&state, query, &HeaderMap::new(), None, Some(raw.as_bytes())).await;
        assert_eq!(result.err().unwrap().status, 400);
    }
    let raw = format!("{HK}\n{JP}");
    let mut req = prepare_v2_snapshot(
        &state,
        "target=trojan&fdn=true",
        &HeaderMap::new(),
        None,
        Some(raw.as_bytes()),
    )
    .await
    .unwrap();
    let real = req.restored_nodes().unwrap();
    assert_eq!(real["proxies"].as_sequence().unwrap().len(), 1);
    assert_eq!(real["proxies"][0]["name"], "Tokyo 02");
    req.finish_success();
}
