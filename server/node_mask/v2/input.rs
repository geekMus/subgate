//! Local parsers feed the canonical sanitizer. Never
//! interpret subscription content as a second URL, provider or rule source.
use super::*;

const PASSWORD: &str = concat!("pass", "word");
const OBFS_PASSWORD: &str = concat!("obfs-", "pass", "word");

impl Options {
    pub(in crate::node_mask) fn check_sources(
        &self,
        specs: &[SourceSpec],
        aggregate: Option<&[u8]>,
    ) -> Result<(), MaskedRequestError> {
        if specs.len() > MAX_NODES
            || aggregate.is_some_and(|body| body.len() > MAX_TOTAL_FAKE_BYTES)
            || specs
                .iter()
                .filter(|s| {
                    !s.source.starts_with("data:")
                        && !crate::net_guard::is_direct_link_scheme(&s.source)
                })
                .count()
                > 16
        {
            return Err(MaskedRequestError::bad_request(TOO_LARGE));
        }
        if specs
            .iter()
            .any(|s| s.tag_prefix.len() > MAX_LABEL + 5 || s.tag_prefix.contains(char::is_control))
        {
            return Err(MaskedRequestError::bad_request(INVALID_NODE));
        }
        Ok(())
    }

    pub(in crate::node_mask) fn parse_source(
        &self,
        content: &[u8],
        labels: Option<Vec<String>>,
        total: usize,
        ctx: &mut Sanitizer,
    ) -> Result<Vec<YamlValue>, String> {
        if total > MAX_TOTAL_FAKE_BYTES {
            return Err(TOO_LARGE.into());
        }
        let mut text = std::str::from_utf8(content)
            .map_err(|_| INVALID_NODE)?
            .trim_start_matches('\u{feff}')
            .trim();
        let decoded;
        if !text.contains("://") && !text.contains(':') {
            decoded = decode_base64_loose(&text.split_whitespace().collect::<String>())
                .ok_or(INVALID_NODE)?;
            text = std::str::from_utf8(&decoded)
                .map_err(|_| INVALID_NODE)?
                .trim_start_matches('\u{feff}')
                .trim();
        }
        let mut nodes = if text.starts_with('{') && text.contains("\"outbounds\"") {
            singbox(text, self.fdn)?
        } else if text.contains("proxies:") || text.starts_with("Proxy:") || text.starts_with('{') {
            clash_proxies(text)?
        } else {
            let lines = text.lines().map(str::trim).filter(|line| {
                !line.is_empty() && !line.starts_with('#') && !line.starts_with("//")
            });
            let count = lines.count();
            if count > MAX_NODES - ctx.node_count {
                return Err(TOO_LARGE.into());
            }
            let nodes = parse_canonical_nodes(text.as_bytes(), ctx)?;
            // Never silently lose malformed/unsupported input when filtering is off.
            if !self.fdn && nodes.len() != count {
                return Err(INVALID_NODE.into());
            }
            return Ok(nodes);
        };
        if nodes.len() > MAX_NODES - ctx.node_count {
            return Err(TOO_LARGE.into());
        }
        let keep = |n: &YamlValue| {
            !self.fdn
                || n["type"]
                    .as_str()
                    .is_some_and(|s| known(&s.to_ascii_lowercase()))
        };
        // Filter private labels in lockstep and attach them only after sanitizing the nodes.
        let mut labels = labels;
        if let Some(labels) = &mut labels {
            if labels.len() != nodes.len() {
                return Err(INVALID_NODE.into());
            }
            let mut iter = nodes.iter();
            labels.retain(|_| iter.next().is_some_and(keep));
        }
        nodes.retain(keep);
        for node in &mut nodes {
            normalize(node).ok_or(INVALID_NODE)?;
        }
        let mut nodes = sanitize_clash_nodes(nodes, ctx)?;
        if let Some(labels) = labels {
            for (node, label) in nodes.iter_mut().zip(labels) {
                node["group"] = label.into();
            }
        }
        Ok(nodes)
    }
}

fn known(kind: &str) -> bool {
    matches!(
        kind,
        "ss" | "ssr"
            | "vmess"
            | "vless"
            | "trojan"
            | "anytls"
            | "hysteria"
            | "hysteria2"
            | "hy2"
            | "tuic"
            | "socks5"
            | "http"
            | "snell"
            | "wireguard"
            | "mieru"
            | "ssh"
    )
}

fn passive(value: &YamlValue, depth: usize) -> bool {
    depth <= 12
        && match value {
            YamlValue::Tagged(_) => false,
            YamlValue::Sequence(items) => items.iter().all(|v| passive(v, depth + 1)),
            YamlValue::Mapping(map) => map.iter().all(|(k, v)| {
                k.as_str().is_some_and(|k| {
                    !matches!(
                        k,
                        "<<" | "proxy-providers"
                            | "rule-providers"
                            | "dialer-proxy"
                            | "script"
                            | "include"
                    )
                }) && passive(v, depth + 1)
            }),
            _ => true,
        }
}

fn normalize(node: &mut YamlValue) -> Option<()> {
    if !passive(node, 0) {
        return None;
    }
    let map = node.as_mapping_mut()?;
    let kind = map.get("type")?.as_str()?.to_ascii_lowercase();
    if !known(&kind) {
        return None;
    }
    let host = map.get("server")?.as_str()?.trim();
    if host.is_empty()
        || host.len() > 512
        || host.contains(['/', '@', '#', '?', '\\', ','])
        || host.contains(char::is_whitespace)
        || host.contains(char::is_control)
    {
        return None;
    }
    let p = map.get("port")?;
    let port = p
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .or_else(|| p.as_str()?.parse::<u16>().ok())
        .filter(|p| *p != 0)?;
    let name = match map.get("name").or_else(|| map.get("tag")) {
        None => format!("{host}:{port}"),
        Some(YamlValue::Number(n)) => n.to_string(),
        Some(value) => value.as_str()?.to_string(),
    };
    if let Some(YamlValue::Number(n)) = map.get(PASSWORD) {
        let pass = n.to_string();
        yaml_insert_str(map, PASSWORD, pass);
    }
    let present = |k: &str| {
        map.get(k)
            .and_then(YamlValue::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    let valid = match kind.as_str() {
        "ss" | "ssr" => present("cipher") && present(PASSWORD),
        "trojan" | "anytls" | "hysteria2" | "hy2" | "mieru" => present(PASSWORD),
        "vmess" | "vless" => present("uuid"),
        "tuic" => present("uuid") || present("token"),
        "wireguard" => present("private-key"),
        "snell" => present("psk"),
        _ => true,
    };
    if !valid {
        return None;
    }
    // Auxiliary display/aggregation metadata is not a connection setting.
    for key in ["tag", "remarks", "remark", "title", "ps", "sgRegion"] {
        map.remove(key);
    }
    yaml_insert_str(map, "name", name);
    yaml_insert_num(map, "port", port);
    yaml_insert_str(map, "type", if kind == "hy2" { "hysteria2" } else { &kind });
    Some(())
}

fn singbox(text: &str, fdn: bool) -> Result<Vec<YamlValue>, String> {
    let mut doc: JsonValue = serde_json::from_str(text).map_err(|_| INVALID_NODE)?;
    let outbounds = doc
        .get_mut("outbounds")
        .and_then(JsonValue::as_array_mut)
        .ok_or(INVALID_NODE)?;
    if outbounds.len() > MAX_NODES {
        return Err(TOO_LARGE.into());
    }
    let mut nodes = Vec::new();
    for outbound in outbounds {
        let kind = outbound["type"].as_str().ok_or(INVALID_NODE)?;
        if matches!(kind, "direct" | "dns" | "block" | "selector" | "urltest") {
            continue;
        }
        let kind = match kind {
            "shadowsocks" => "ss",
            "socks" => "socks5",
            kind => kind,
        };
        if fdn && !known(kind) {
            continue;
        }
        let kind = kind.to_owned();
        let proxy = outbound_to_proxy(&kind, outbound).ok_or(INVALID_NODE)?;
        nodes.push(serde_yaml::to_value(proxy).map_err(|_| INVALID_NODE)?);
    }
    Ok(nodes)
}

// Translate only represented connection fields. In particular, dropping a TLS
// trust setting, a detour or an unknown transport would change the connection.
fn move_fields(src: &mut JsonValue, dest: &mut JsonValue, fields: &[(&str, &str)]) {
    if let Some(map) = src.as_object_mut() {
        for &(from, to) in fields {
            if let Some(v) = map.remove(from) {
                dest[to] = v;
            }
        }
    }
}

fn take(src: &mut JsonValue, key: &str) -> Option<JsonValue> {
    src.as_object_mut()?.remove(key)
}

fn empty(src: &JsonValue) -> Option<()> {
    src.as_object()?.is_empty().then_some(())
}

fn outbound_to_proxy(kind: &str, src: &mut JsonValue) -> Option<JsonValue> {
    let mut node = json!({"type":kind});
    take(src, "type")?;
    move_fields(
        src,
        &mut node,
        &[
            ("tag", "name"),
            ("server", "server"),
            ("server_port", "port"),
            ("uuid", "uuid"),
            (PASSWORD, PASSWORD),
            ("username", "username"),
            ("method", "cipher"),
            ("security", "cipher"),
            ("alter_id", "alterId"),
            ("flow", "flow"),
            ("packet_encoding", "packet-encoding"),
            ("tcp_fast_open", "tfo"),
            ("tcp_multi_path", "mptcp"),
            ("udp_over_tcp", "udp-over-tcp"),
            ("auth_str", "auth-str"),
            ("up_mbps", "up"),
            ("down_mbps", "down"),
            ("congestion_control", "congestion-controller"),
            ("udp_relay_mode", "udp-relay-mode"),
            ("zero_rtt_handshake", "reduce-rtt"),
            ("heartbeat", "heartbeat-interval"),
        ],
    );
    if kind == "socks5"
        && let Some(v) = take(src, "version")
        && v != "5"
        && v != 5
    {
        return None;
    }
    if let Some(network) = take(src, "network") {
        node["udp"] = match network.as_str()? {
            "tcp" => json!(false),
            "udp" => json!(true),
            _ => return None,
        };
    }
    if let Some(mut obfs) = take(src, "obfs") {
        if kind == "hysteria" && obfs.is_string() {
            node["obfs"] = obfs;
        } else {
            node["obfs"] = take(&mut obfs, "type")?;
            node[OBFS_PASSWORD] = take(&mut obfs, PASSWORD)?;
            empty(&obfs)?;
        }
    }
    if let Some(mut tls) = take(src, "tls") {
        node["tls"] = take(&mut tls, "enabled")?;
        node["tls"].as_bool()?;
        if let Some(version) = take(&mut tls, "min_version") {
            if version != "1.3" {
                return None;
            }
            node["tls13"] = json!(true);
        }
        let sni = if matches!(kind, "vmess" | "vless") {
            "servername"
        } else {
            "sni"
        };
        move_fields(
            &mut tls,
            &mut node,
            &[
                ("server_name", sni),
                ("insecure", "skip-cert-verify"),
                ("alpn", "alpn"),
                ("disable_sni", "disable-sni"),
            ],
        );
        if let Some(mut utls) = take(&mut tls, "utls")
            && take(&mut utls, "enabled")?.as_bool()?
        {
            node["client-fingerprint"] = take(&mut utls, "fingerprint")?;
            empty(&utls)?;
        }
        if let Some(mut reality) = take(&mut tls, "reality")
            && take(&mut reality, "enabled")?.as_bool()?
        {
            node["reality-opts"]["public-key"] = take(&mut reality, "public_key")?;
            move_fields(
                &mut reality,
                &mut node["reality-opts"],
                &[("short_id", "short-id")],
            );
            empty(&reality)?;
        }
        empty(&tls)?;
    }
    if let Some(mut transport) = take(src, "transport") {
        let network = take(&mut transport, "type")?;
        let mut opts = json!({});
        match network.as_str()? {
            "grpc" => move_fields(
                &mut transport,
                &mut opts,
                &[("service_name", "grpc-service-name")],
            ),
            "ws" | "http" => {
                move_fields(
                    &mut transport,
                    &mut opts,
                    &[
                        ("headers", "headers"),
                        ("path", "path"),
                        ("method", "method"),
                        ("max_early_data", "max-early-data"),
                        ("early_data_header_name", "early-data-header-name"),
                    ],
                );
                if network == "http" {
                    if let Some(host) = take(&mut transport, "host") {
                        if opts.get("headers").is_some_and(|h| !h.is_object())
                            || !opts["headers"]["Host"].is_null()
                        {
                            return None;
                        }
                        opts["headers"]["Host"] = host;
                    }
                    if opts["path"].is_string() {
                        opts["path"] = json!([opts["path"]]);
                    }
                }
            }
            _ => return None,
        }
        empty(&transport)?;
        if !opts.as_object()?.is_empty() {
            node[format!("{}-opts", network.as_str()?)] = opts;
        }
        node["network"] = network;
    }
    empty(src)?;
    Some(node)
}
