use super::*;

fn doc(extra: &str) -> Value {
    serde_yaml::from_str(&format!("proxies:\n- {{name: A, type: socks5, server: a.invalid, port: 1}}\n- {{name: B, type: http, server: b.invalid, port: 65535}}\n{extra}")).unwrap()
}

fn one(fields: &str) -> Value {
    serde_yaml::from_str(&format!(
        "proxies: [{{name: A, server: a.invalid, port: 443, {fields}}}]"
    ))
    .unwrap()
}

const SS: &str = "type: ss, cipher: aes-128-gcm, password: fixture";
const VMESS: &str = "type: vmess, uuid: '00000000-0000-4000-8000-000000000001', alterId: 0, cipher: auto, tls: true, servername: ws.invalid, network: ws, ws-opts: {path: /socket, headers: {Host: ws.invalid}}, skip-cert-verify: false";
const GROUPS: &str = "proxy-groups:\n- {name: 主组, type: select, proxies: [香港, DIRECT]}\n- {name: 香港, type: url-test, proxies: [B, A], url: 'http://probe.invalid/check', interval: 300, tolerance: 50}\nrules: ['DOMAIN-SUFFIX,example.invalid,主组', 'IP-CIDR6,::1/128,DIRECT', 'MATCH,香港']";

#[test]
fn surge_version_boundaries_and_default() {
    for ver in ["2", "3", "4", "5", "6"] {
        assert_eq!(
            render("surge", Some(ver), &doc(""), "").unwrap(),
            "[Proxy]\nA = socks5, a.invalid, 1\nB = http, b.invalid, 65535\n"
        );
        assert_eq!(render("surge", Some(ver), &one(SS), "").is_ok(), ver != "2");
        assert_eq!(
            render("surge", Some(ver), &one(VMESS), "").is_ok(),
            ver >= "4"
        );
        assert_eq!(
            render(
                "surge",
                Some(ver),
                &one("type: hysteria2, password: fixture, down: 10 Mbps"),
                ""
            )
            .is_ok(),
            ver >= "5"
        );
    }
    assert_eq!(render("surge", None, &one(VMESS), ""), Err(UNSUPPORTED));
    assert_eq!(
        render("surge", Some("7"), &doc(""), ""),
        Err(Failure::TARGET)
    );
    assert_eq!(
        render("loon", Some("5"), &doc(""), ""),
        Err(Failure::TARGET)
    );
}

#[test]
fn list_uses_each_clients_encoding_and_never_echoes_query() {
    let d = one(SS);
    let query = "list=%31&url=not-output&config=not-output&filename=not-output";
    for (target, prefix) in [
        ("surge", "A = ss, "),
        ("surfboard", "A = ss, "),
        ("loon", "A = Shadowsocks, "),
        ("quanx", "shadowsocks=a.invalid:443, "),
    ] {
        let text = render(target, None, &d, query).unwrap();
        assert!(text.starts_with(prefix) && !text.contains("not-output") && !text.contains('['));
    }
    let uri = format!(
        "ss://{}@a.invalid:443#A",
        encode_base64_standard(b"aes-128-gcm:fixture").trim_end_matches('=')
    );
    assert_eq!(
        render("quan", None, &d, query).unwrap(),
        encode_base64_standard(uri.as_bytes())
    );
    assert_eq!(render("mellow", None, &d, query), Err(UNSUPPORTED));
    assert_eq!(
        render("quanx", None, &d, "dev_id=fixture"),
        Err(UNSUPPORTED)
    );
    assert_eq!(render("loon", None, &doc(GROUPS), query), Err(UNSUPPORTED));
}

#[test]
fn tls_and_websocket_are_not_interchangeable() {
    let mut d = one(VMESS);
    let q = render("quanx", None, &d, "").unwrap();
    assert!(q.contains(
        "obfs=wss, obfs-host=ws.invalid, obfs-uri=/socket, tls-verification=true, tag=A"
    ));
    let mellow = render("mellow", None, &d, "").unwrap();
    assert!(mellow.contains("/socket?network=ws&ws.host=ws.invalid&tls=true&tls.servername=ws.invalid&tls.allowinsecure=false"));
    d["proxies"][0]["servername"] = "alt.invalid".into();
    assert_eq!(render("quanx", None, &d, ""), Err(UNSUPPORTED));
    let s = render("surge", Some("5"), &d, "").unwrap();
    assert!(s.contains("ws-headers=Host:ws.invalid, sni=alt.invalid"));
    let loon = render("loon", None, &d, "").unwrap();
    assert!(loon.contains("transport=ws, path=/socket, host=ws.invalid, tls-name=alt.invalid"));
    d["proxies"][0]["ws-opts"]["headers"]["Other"] = "x".into();
    assert_eq!(render("surge", Some("5"), &d, ""), Err(UNSUPPORTED));
}

#[test]
fn protocol_capabilities_are_explicit() {
    let ss = one(&format!(
        "{SS}, plugin: obfs, plugin-opts: {{mode: tls, host: edge.invalid}}, udp: true, fast-open: true"
    ));
    assert!(
        render("quanx", None, &ss, "")
            .unwrap()
            .contains("obfs=tls, obfs-host=edge.invalid, fast-open=true, udp-relay=true")
    );
    assert_eq!(render("mellow", None, &ss, ""), Err(UNSUPPORTED));
    let vless = one("type: vless, uuid: '00000000-0000-4000-8000-000000000001', tls: true");
    for client in ["surfboard", "loon", "quanx"] {
        assert!(render(client, None, &vless, "").is_ok());
    }
    assert_eq!(render("surge", Some("6"), &vless, ""), Err(UNSUPPORTED));
    let hy = one(
        "type: hysteria2, password: fixture, obfs: salamander, obfs-password: fixture, alpn: [h3]",
    );
    assert!(
        render("surge", Some("6"), &hy, "")
            .unwrap()
            .contains("salamander-password=")
    );
    assert_eq!(render("surge", Some("5"), &hy, ""), Err(UNSUPPORTED));
}

#[test]
fn groups_keep_order_timing_and_references() {
    for target in ["surfboard", "loon"] {
        let text = render(target, None, &doc(GROUPS), "").unwrap();
        assert!(text.contains("[Proxy Group]\n主组 = select, 香港, DIRECT\n香港 = url-test, B, A, url=http://probe.invalid/check, interval=300, tolerance=50"));
        assert!(text.ends_with(
            "[Rule]\nDOMAIN-SUFFIX,example.invalid,主组\nIP-CIDR6,::1/128,DIRECT\nFINAL,香港\n"
        ));
    }
    let q = render("quanx", None, &doc(GROUPS), "").unwrap();
    assert!(q.contains("server_check_url = http://probe.invalid/check"));
    assert!(q.contains("[policy]\nstatic=主组, 香港, direct\nurl-latency-benchmark=香港, B, A, check-interval=300, tolerance=50"));
    assert!(q.ends_with(
        "[filter_local]\nHOST-SUFFIX,example.invalid,主组\nIP6-CIDR,::1/128,direct\nFINAL,香港\n"
    ));
    let timed = doc(&GROUPS.replace("interval: 300", "interval: 300, timeout: 5"));
    let surge = render("surge", None, &timed, "").unwrap();
    assert!(surge.contains("proxy-test-url = http://probe.invalid/check\ninternet-test-url = http://probe.invalid/check\ntest-timeout = 5\n"));
    assert!(surge.contains("香港 = url-test, B, A, interval=300, tolerance=50\n"));
    let mut mixed = doc(GROUPS);
    let mut other = mixed["proxy-groups"][1].clone();
    other["name"] = "Other".into();
    other["url"] = "https://probe.invalid/other".into();
    mixed["proxy-groups"].as_sequence_mut().unwrap().push(other);
    for target in ["quanx", "surge"] {
        assert_eq!(render(target, None, &mixed, ""), Err(UNSUPPORTED));
    }
    assert_eq!(render("quanx", None, &timed, ""), Err(UNSUPPORTED));
}

#[test]
fn legacy_formats_do_not_substitute_latency_for_manual_selection() {
    let d = doc(
        "proxy-groups: [{name: Pick, type: select, proxies: [A, DIRECT]}]\nrules: ['MATCH,Pick']",
    );
    let q = render("quan", None, &d, "").unwrap();
    assert!(q.contains(&format!(
        "[POLICY]\n{}\n\n[TCP]\nFINAL,Pick",
        encode_base64_standard(b"Pick : static, A\nA\ndirect\n")
    )));
    assert_eq!(render("mellow", None, &d, ""), Err(UNSUPPORTED));
    let out = render(
        "mellow",
        None,
        &doc("rules: ['DOMAIN,test.invalid,DIRECT', 'MATCH,A']"),
        "",
    )
    .unwrap();
    assert!(out.starts_with("[Endpoint]\nA, builtin, socks, address=a.invalid, port=1"));
    assert!(out.ends_with("[RoutingRule]\nDOMAIN,test.invalid,DIRECT\nFINAL,A\n"));
}

#[test]
fn never_fall_back_to_insecure_dns_or_drop_no_resolve() {
    let d = doc(
        "dns: {enable: true, nameserver: ['https://resolver.invalid/dns-query']}\nrules: ['IP-CIDR,10.0.0.0/8,DIRECT,no-resolve', 'MATCH,B']",
    );
    let text = render("surge", Some("5"), &d, "surge.doh=true").unwrap();
    assert!(text.contains("encrypted-dns-server = https://resolver.invalid/dns-query"));
    assert!(text.contains("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve\nFINAL,B"));
    assert_eq!(render("quanx", None, &d, ""), Err(UNSUPPORTED));
    assert_eq!(
        render("surge", Some("3"), &doc(""), "surge.doh=true"),
        Err(UNSUPPORTED)
    );
    assert!(
        render("surge", Some("4"), &doc(""), "surge.doh=1")
            .unwrap()
            .contains("doh-server = https://")
    );
    let d = doc("dns: {enable: true, nameserver: [192.0.2.1]}");
    assert!(
        render("quanx", None, &d, "")
            .unwrap()
            .starts_with("[dns]\nno-system\nserver = 192.0.2.1")
    );
    assert_eq!(
        render("surge", Some("5"), &d, "surge.doh=true"),
        Err(UNSUPPORTED)
    );
}

#[test]
fn reject_injection_unknown_fields_and_partial_results() {
    for (key, value) in [
        ("name", "[Rule]"),
        ("name", "A\n[General]"),
        ("name", "A=B"),
        ("name", "direct"),
        ("name", "A\u{2028}B"),
        ("name", "x;comment"),
        ("password", "x, udp=true"),
        ("password", "x\""),
        ("server", "x/y"),
        ("plugin", "unsupported"),
    ] {
        let mut d = one(SS);
        d["proxies"][0][key] = value.into();
        assert_eq!(render("surge", None, &d, ""), Err(UNSUPPORTED));
    }
    for extra in [
        "- {name: C, type: unknown, server: c.invalid, port: 1}",
        "- {name: a, type: socks5, server: c.invalid, port: 1}",
        "- {name: C, type: socks5, server: c.invalid, port: 65536}",
        "- {name: C, type: socks5, server: c.invalid, port: 0}",
        "rules: ['MATCH,Missing']",
        "rules: ['DOMAIN,x,REJECT,invalid']",
        "proxy-groups: [{name: X, type: select, proxies: [Y]}, {name: Y, type: select, proxies: [X]}]",
        "proxy-groups: [{name: X, type: url-test, proxies: [A], interval: 30, url: 'http://probe.invalid/,policy-path=x'}]",
        "dns: {nameserver: ['https://x.invalid/dns-query'], fallback: [192.0.2.1]}",
        "script: {}",
    ] {
        assert_eq!(
            render("surge", Some("6"), &doc(extra), ""),
            Err(UNSUPPORTED)
        );
    }
}
