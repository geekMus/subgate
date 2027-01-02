use super::*;
use crate::parser::decode_base64_loose;

const PW: &str = concat!("pass", "word");
const ID: &str = "11111111-2222-4333-8444-555555555555";
fn sample() -> Value {
    json!({"proxies":[
        {"name":"HK 1","type":"ss","server":"2001:db8::1","port":443,"cipher":"aes-128-gcm",PW:"a:b", "plugin":"obfs","plugin-opts":{"mode":"tls","host":"edge.example"}},
        {"name":"JP","type":"trojan","server":"jp.example","port":8443,PW:"a+b:c@#", "sni":"edge.example","skip-cert-verify":true,"alpn":["h2","http/1.1"],"network":"ws","ws-opts":{"path":"/ws?x=1","headers":{"Host":"test.example"}}},
        {"name":"DE","type":"vmess","server":"de.example","port":1234,"uuid":ID,"tls":true,"servername":"de.example","alterId":"1","cipher":"auto","client-fingerprint":"chrome","network":"grpc","grpc-opts":{"grpc-service-name":"rpc"}}
    ]})
}
fn run(target: &str, doc: &Value, q: &str) -> Result<String, Failure> {
    render(target, &serde_yaml::to_value(doc).unwrap(), q)
}
fn sb(doc: &Value, q: &str) -> Value {
    serde_json::from_str(&run("singbox", doc, q).unwrap()).unwrap()
}
fn decoded(b64: &str) -> String {
    String::from_utf8(decode_base64_loose(b64).unwrap()).unwrap()
}

#[test]
fn share_links_single_protocol_and_binary_envelopes() {
    let doc = sample();
    let links = run("uri", &doc, "").unwrap();
    assert_eq!(links.lines().count(), 3);
    assert_eq!(decoded(&run("mixed", &doc, "").unwrap()), links);
    assert_eq!(run("mixed", &doc, "list=true").unwrap(), links);
    let ss = decoded(&run("ss", &doc, "").unwrap());
    assert!(ss.contains(
        "@[2001:db8::1]:443/?plugin=obfs-local%3Bobfs%3Dtls%3Bobfs-host%3Dedge.example#HK%201"
    ));
    let trojan = run("trojan", &doc, "list=1").unwrap();
    assert!(trojan.starts_with("trojan://a%2Bb%3Ac%40%23@jp.example:8443?"));
    for query in [
        "type=ws",
        "host=test.example",
        "path=%2Fws%3Fx%3D1",
        "alpn=h2%2Chttp%2F1.1",
        "allowInsecure=1",
    ] {
        assert!(trojan.contains(query));
    }
    let vm = decoded(&run("v2ray", &doc, "").unwrap());
    let payload: Value =
        serde_json::from_str(&decoded(vm.strip_prefix("vmess://").unwrap())).unwrap();
    assert_eq!(payload["aid"], "1");
    assert_eq!(payload["path"], "rpc");
    assert_eq!(payload["fp"], "chrome");
    assert!(run("ssr", &doc, "").is_err());
    let sip: Value = serde_json::from_str(&run("sssub", &doc, "").unwrap()).unwrap();
    assert_eq!(sip["version"], 1);
    assert_eq!(sip["servers"].as_array().unwrap().len(), 1);
    assert_eq!(sip["servers"][0]["server_port"], 443);
    assert_eq!(sip["servers"][0]["id"].as_str().unwrap().len(), 36);
    let ssd = run("ssd", &doc, "group=Demo").unwrap();
    let data: Value = serde_json::from_str(&decoded(ssd.strip_prefix("ssd://").unwrap())).unwrap();
    assert_eq!(data["airport"], "Demo");
    assert_eq!(data["servers"][0]["encryption"], "aes-128-gcm");
    assert_eq!(
        data["servers"][0]["plugin_options"],
        sip["servers"][0]["plugin_opts"]
    );
}

#[test]
fn ssr_carries_params_and_sip002_2022_uses_plain_escaped_credentials() {
    let doc = json!({"proxies":[{"name":"SSR","type":"ssr","server":"edge.example","port":443,"protocol":"auth_sha1_v4","obfs":"tls1.2_ticket_auth","protocol-param":"key","obfs-param":"host","cipher":"aes-128-cfb",PW:"a:b"},{"name":"ss","type":"ss","port":443,"server":"ss.example","cipher":"2022-blake3-aes-128-gcm",PW:"a+/="}]});
    let line = run("ssr", &doc, "list=1").unwrap();
    let data = decoded(line.strip_prefix("ssr://").unwrap());
    assert!(data.starts_with(
        "edge.example:443:auth_sha1_v4:aes-128-cfb:tls1.2_ticket_auth:YTpi/?remarks=U1NS"
    ));
    assert!(data.contains("obfsparam=aG9zdA&protoparam=a2V5"));
    assert!(
        run("ss", &doc, "list=1")
            .unwrap()
            .starts_with("ss://2022-blake3-aes-128-gcm:a%2B%2F%3D@")
    );
    assert_eq!(run("singbox", &doc, ""), Err(NODE));
}

#[test]
fn singbox_preserves_region_groups_order_routing_and_dns_guard() {
    let mut doc = sample();
    doc["proxy-groups"] = json!([{"name":"策略","type":"select","proxies":["地区","DIRECT","DE"]},{"name":"地区","type":"url-test","url":"https://example.org/test","interval":300,"tolerance":75,"proxies":["HK 1","JP"]}]);
    doc["rules"] = json!([
        "DOMAIN-SUFFIX,example.net,策略",
        "IP-CIDR,192.0.2.0/24,DIRECT,no-resolve",
        "DST-PORT,80/443/8000-8100,REJECT",
        "IP-CIDR6,2001:db8::/32,地区",
        "MATCH,策略"
    ]);
    doc["dns"] = json!({"enable":true,"enhanced-mode":"fake-ip","ipv6":false,"fake-ip-range":"198.18.0.1/16","fake-ip-filter":["*.lan","+.arpa","time.*.com","localhost"],"default-nameserver":["192.0.2.1"],"proxy-server-nameserver":["https://192.0.2.2/dns-query"],"nameserver":["https://dns.example/dns-query#策略","tls://192.0.2.3"]});
    let config = sb(&doc, "singbox.ipv6=1");
    assert_eq!(
        config["outbounds"][0]["outbounds"],
        doc["proxy-groups"][0]["proxies"]
    );
    assert_eq!(config["outbounds"][1]["interval"], "300s");
    assert_eq!(config["outbounds"][1]["tolerance"], 75);
    assert_eq!(
        config["outbounds"][2]["plugin_opts"],
        "obfs=tls;obfs-host=edge.example"
    );
    assert_eq!(
        config["outbounds"][3]["transport"]["headers"]["Host"],
        "test.example"
    );
    assert_eq!(config["outbounds"][4]["transport"]["service_name"], "rpc");
    let route = &config["route"];
    assert_eq!(route["final"], "策略");
    assert_eq!(route["default_domain_resolver"], "proxy-dns");
    let rules = &route["rules"];
    assert_eq!(rules[0]["action"], "hijack-dns");
    assert_eq!(rules[1]["domain_suffix"][0], "example.net");
    assert_eq!(rules[2]["ip_cidr"][0], "192.0.2.0/24");
    assert_eq!(rules[3]["port_range"][0], "8000:8100");
    assert_eq!(rules[3]["action"], "reject");
    assert_eq!(rules[4]["action"], "resolve");
    assert_eq!(rules[4]["server"], "dns-0");
    assert_eq!(rules[5]["outbound"], "地区");
    let dns = &config["dns"];
    assert_eq!(dns["strategy"], "prefer_ipv6");
    assert_eq!(dns["servers"][1]["detour"], "策略");
    assert_eq!(dns["servers"][4]["inet4_range"], "198.18.0.0/16");
    assert_eq!(dns["rules"][0]["rules"][1]["invert"], true);
    assert_eq!(dns["rules"][0]["rules"][1]["domain_suffix"][0], "arpa");
    assert_eq!(dns["rules"][2]["race"], true);
    assert_eq!(sb(&doc, "")["dns"]["strategy"], "ipv4_only");
    let list = sb(&doc, "list=1");
    assert_eq!(list.as_object().unwrap().len(), 1);
    assert_eq!(list["outbounds"].as_array().unwrap().len(), 3);
}

#[test]
fn local_region_policy_default_dns_survives_conversion() {
    use crate::region_policy::{RegionPolicyConfig, process_clash_document};
    let mut doc = sample();
    doc["proxy-groups"] =
        json!([{"name":"Proxy","type":"select","proxies":["HK 1","JP","DE","DIRECT"]}]);
    doc["rules"] = json!(["IP-CIDR,192.0.2.0/24,DIRECT", "MATCH,Proxy"]);
    let cfg = RegionPolicyConfig {
        prevent_dns_leak: true,
        ..RegionPolicyConfig::default()
    };
    let processed =
        process_clash_document(serde_yaml::to_value(doc).unwrap(), &HashMap::new(), &cfg);
    let doc: Value = serde_yaml::from_slice(&processed.body.unwrap()).unwrap();
    let config = sb(&doc, "");
    let dns = &config["dns"];
    assert_eq!(dns["strategy"], "ipv4_only");
    assert_eq!(
        dns["servers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["type"] == "https")
            .count(),
        2
    );
    assert!(dns["rules"].to_string().contains("localhost.weixin.qq.com"));
    assert!(
        !config["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["action"] == "resolve")
    );
    for group in doc["proxy-groups"].as_array().unwrap() {
        assert!(
            config["outbounds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|out| out["tag"] == group["name"] && out["outbounds"] == group["proxies"])
        );
    }
}

#[test]
fn modern_node_fields_reach_both_targets() {
    let obfs = concat!("obfs-", "pass", "word");
    let doc = json!({"proxies":[
        {"type":"vless","name":"R","uuid":ID,"port":443,"server":"r.example","tls":true,"flow":"xtls-rprx-vision","packet-encoding":"xudp","client-fingerprint":"chrome","reality-opts":{"public-key":"example","short-id":"aabb"}},
        {"type":"hysteria2","name":"H","server":"h.example","port":443,"obfs":"salamander",obfs:"demo","up":"20 Mbps","down":40,"ports":"5000-5100,6000",PW:"sample"},
        {"type":"tuic","name":"T","server":"t.example","port":443,"uuid":ID,PW:"demo","alpn":["h3"],"congestion-controller":"bbr","udp-relay-mode":"native","reduce-rtt":true},
        {"type":"anytls","name":"A","server":"a.example","port":443,PW:"demo","sni":"s.example","tfo":true},
        {"type":"http","name":"HTTP","server":"http.example","port":443,"tls":true,"username":"test",PW:"example"},
        {"type":"socks5","name":"SOCKS","server":"socks.example","port":1080,"udp":false}
    ]});
    let config = sb(&doc, "list=1");
    let out = &config["outbounds"];
    assert_eq!(out[0]["tls"]["reality"]["short_id"], "aabb");
    assert_eq!(out[0]["packet_encoding"], "xudp");
    assert_eq!(out[1]["server_ports"], json!(["5000:5100", "6000:6000"]));
    assert!(out[1].get("server_port").is_none());
    assert_eq!(out[1]["up_mbps"], 20);
    assert_eq!(out[2]["zero_rtt_handshake"], true);
    assert_eq!(out[3]["tcp_fast_open"], true);
    assert_eq!(out[4]["tls"]["enabled"], true);
    assert_eq!(out[5]["network"], "tcp");
    let links = run("uri", &doc, "").unwrap();
    assert_eq!(links.lines().count(), 6);
    for field in [
        "security=reality",
        "sid=aabb",
        "packetEncoding=xudp",
        "obfs=salamander",
        "congestion_controller=bbr",
        "udp_relay_mode=native",
        "anytls://",
        "https://",
        "socks5://",
    ] {
        assert!(links.contains(field), "{field}");
    }
}

#[test]
fn empty_flow_and_server_names_are_absent_in_links_and_outbounds() {
    let doc = json!({"proxies": [
        {"name":"V", "type":"vless", "uuid":ID, "server":"v.example", "port":443, "tls":true, "sni":"alt.example"},
        {"name":"S", "type":"socks5", "server":"s.example", "port":1080}
    ]});
    for blank in [Value::Null, json!("")] {
        let mut input = doc.clone();
        input["proxies"][0]["flow"] = blank.clone();
        input["proxies"][0]["servername"] = blank.clone();
        input["proxies"][1]["sni"] = blank;
        for target in ["mixed", "uri", "singbox"] {
            let expected = run(target, &doc, "list=true").unwrap();
            assert_eq!(run(target, &input, "list=true").unwrap(), expected);
            assert!(expected.contains("alt.example"));
        }
    }
    let mut invalid = doc;
    invalid["proxies"][0]["uuid"] = Value::Null;
    assert_eq!(run("mixed", &invalid, ""), Err(NODE));
}

#[test]
fn invalid_or_unsupported_fields_abort_the_entire_result() {
    for (key, value) in [
        ("type", json!("unknown")),
        ("port", json!(65536)),
        ("server", json!("x@host")),
        ("network", json!("xhttp")),
        ("fingerprint", json!("untranslatable")),
        ("tls", json!("invalid")),
        ("ws-opts", json!({"unknown":true})),
    ] {
        let mut doc = sample();
        doc["proxies"][1][key] = value;
        for target in ["singbox", "mixed", "uri"] {
            assert_eq!(run(target, &doc, ""), Err(NODE), "{target} {key}");
        }
    }
    for rules in [
        json!(["DOMAIN,b.test,Missing"]),
        json!(["GEOIP,CN,DIRECT"]),
        json!(["RULE-SET,remote,JP"]),
        json!(["MATCH,DIRECT", "DOMAIN,x.test,JP"]),
        json!(["IP-CIDR,invalid,JP"]),
    ] {
        let mut doc = sample();
        doc["rules"] = rules;
        assert_eq!(run("singbox", &doc, ""), Err(UNREPRESENTABLE));
    }
    let mut doc = sample();
    doc["proxy-groups"] = json!([{"name":"a","type":"select","proxies":["b"]},{"name":"b","type":"select","proxies":["a"]}]);
    assert_eq!(run("singbox", &doc, ""), Err(UNREPRESENTABLE));
    doc["proxy-groups"] = json!([{"name":"a","type":"fallback","proxies":["JP"]}]);
    assert_eq!(run("singbox", &doc, ""), Err(UNREPRESENTABLE));
    doc["proxy-groups"] = json!([]);
    doc["dns"] = json!({"nameserver":["192.0.2.1"],"fallback":["192.0.2.2"]});
    assert_eq!(run("singbox", &doc, ""), Err(UNREPRESENTABLE));
}
