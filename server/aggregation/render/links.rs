use super::{
    OBFS_PASSWORD_KEY, PASSWORD_KEY, Value, encode_base64_standard as base64, format_host_port,
    json, normalize, percent_encode_component as escape,
};
use sha2::{Digest, Sha256};

fn b64url(s: &str) -> String {
    base64(s.as_bytes())
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

fn ssr(node: &Value, group: &str) -> Option<String> {
    if node["server"].as_str()?.contains(':')
        || node["tcp_fast_open"] == true
        || node["udp"] == false
    {
        return None;
    }
    for key in ["protocol", "cipher", "obfs"] {
        if !node[key]
            .as_str()?
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        {
            return None;
        }
    }
    let mut line = format!(
        "{}:{}:{}:{}:{}:{}/?remarks={}",
        node["server"].as_str()?,
        node["server_port"],
        node["protocol"].as_str()?,
        node["cipher"].as_str()?,
        node["obfs"].as_str()?,
        b64url(node[PASSWORD_KEY].as_str()?),
        b64url(node["tag"].as_str()?)
    );
    for (key, value) in [
        ("group", Some(group)),
        ("obfsparam", node["obfsparam"].as_str()),
        ("protoparam", node["protoparam"].as_str()),
    ] {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            line.push_str(&format!("&{key}={}", b64url(v)));
        }
    }
    Some(format!("ssr://{}", b64url(&line)))
}

fn sharing_fields(node: &Value) -> Option<Vec<(&'static str, String)>> {
    let tls = &node["tls"];
    let tr = &node["transport"];
    let mut fields = Vec::new();
    for (key, value) in [
        ("sni", &tls["server_name"]),
        ("fp", &tls["utls"]["fingerprint"]),
        ("pbk", &tls["reality"]["public_key"]),
        ("sid", &tls["reality"]["short_id"]),
        ("path", &tr["path"]),
        ("serviceName", &tr["service_name"]),
        ("flow", &node["flow"]),
        ("packetEncoding", &node["packet_encoding"]),
    ] {
        if let Some(v) = value.as_str() {
            fields.push((key, v.to_owned()));
        }
    }
    for (key, value) in [("alpn", &tls["alpn"]), ("host", &tr["host"])] {
        if let Some(values) = value.as_array() {
            fields.push((
                key,
                values
                    .iter()
                    .map(Value::as_str)
                    .collect::<Option<Vec<_>>>()?
                    .join(","),
            ));
        }
    }
    if let Some(headers) = tr["headers"].as_object() {
        fields.push(("host", headers.values().next()?.as_str()?.to_owned()));
    }
    if tls["min_version"] == "1.3" {
        fields.push(("tls13", "true".into()));
    }
    if tls["insecure"] == true {
        let key = match node["type"].as_str()? {
            "tuic" => "allow_insecure",
            "hysteria" | "hysteria2" | "anytls" => "insecure",
            _ => "allowInsecure",
        };
        fields.push((key, "1".into()));
    }
    for (key, v) in [
        ("udp", &node["udp"]),
        ("tfo", &node["tcp_fast_open"]),
        ("uot", &node["udp_over_tcp"]),
        ("disable_sni", &tls["disable_sni"]),
        ("reduce_rtt", &node["zero_rtt_handshake"]),
    ] {
        if let Some(flag) = v.as_bool() {
            fields.push((key, flag.to_string()));
        }
    }
    Some(fields)
}

pub(crate) fn uri(proxy: &Value, group: &str) -> Option<String> {
    let node = normalize(proxy, true)?;
    let mut kind = node["type"].as_str()?;
    if kind == "ssr" {
        return ssr(&node, group);
    }
    let name = node["tag"].as_str()?;
    let port = node["server_port"].as_u64()? as u16;
    let server = node["server"].as_str()?;
    let host_port = format_host_port(server, port);
    let network = node["transport"]["type"].as_str().unwrap_or("tcp");
    let mut params = sharing_fields(&node)?;
    let auth = match kind {
        "shadowsocks" => {
            kind = "ss";
            let cipher = node["method"].as_str()?;
            let secret = node[PASSWORD_KEY].as_str()?;
            if let Some(plugin) = node["plugin"].as_str() {
                let options = node["plugin_opts"].as_str()?;
                params.insert(
                    0,
                    (
                        "plugin",
                        format!("{plugin};{options}").trim_end_matches(';').into(),
                    ),
                );
            }
            if cipher.starts_with("2022-") {
                format!("{}:{}@", escape(cipher), escape(secret))
            } else {
                format!("{}@", b64url(&format!("{cipher}:{secret}")))
            }
        }
        "vmess" => {
            let mut doc = json!({"v":"2","ps":name,"add":server,"port":port.to_string(),"id":node["uuid"],"aid":node["alter_id"].to_string(),"scy":node["security"],"net":network,"type":"none"});
            if node["tls"]["enabled"] == true {
                doc["tls"] = json!("tls");
            }
            for (key, value) in params {
                doc[if key == "serviceName" { "path" } else { key }] = json!(value);
            }
            return Some(format!(
                "vmess://{}",
                base64(&serde_json::to_vec(&doc).ok()?)
            ));
        }
        "vless" | "trojan" => {
            params.push(("type", network.into()));
            if kind == "vless" {
                let security = if node["tls"]["reality"].is_object() {
                    "reality"
                } else if node["tls"]["enabled"] == true {
                    "tls"
                } else {
                    "none"
                };
                params.push(("security", security.into()));
                params.push(("encryption", "none".into()));
                format!("{}@", escape(node["uuid"].as_str()?))
            } else {
                format!("{}@", escape(node[PASSWORD_KEY].as_str()?))
            }
        }
        "hysteria" | "hysteria2" => {
            for (k, v) in [
                ("auth", &node["auth_str"]),
                ("obfs", &node["obfs"]["type"]),
                (OBFS_PASSWORD_KEY, &node["obfs"][PASSWORD_KEY]),
                ("obfs", &node["obfs"]),
            ] {
                if let Some(s) = v.as_str() {
                    params.push((k, s.into()));
                }
            }
            for (k, v) in [("up", &node["up_mbps"]), ("down", &node["down_mbps"])] {
                if v.is_number() {
                    params.push((k, v.to_string()));
                }
            }
            if let Some(ports) = node["server_ports"].as_array() {
                params.push((
                    "ports",
                    ports
                        .iter()
                        .map(|p| p.as_str().map(|s| s.replace(':', "-")))
                        .collect::<Option<Vec<_>>>()?
                        .join(","),
                ));
                if let Some(interval) = node["hop_interval"].as_str() {
                    params.push(("hopInterval", interval.trim_end_matches('s').into()));
                }
            }
            if kind == "hysteria2" {
                format!("{}@", escape(node[PASSWORD_KEY].as_str()?))
            } else {
                String::new()
            }
        }
        "tuic" => {
            for (k, v) in [
                ("congestion_controller", &node["congestion_control"]),
                ("udp_relay_mode", &node["udp_relay_mode"]),
                ("heartbeat_interval", &node["heartbeat"]),
            ] {
                if let Some(s) = v.as_str() {
                    params.push((k, s.trim_end_matches("ms").into()));
                }
            }
            format!(
                "{}:{}@",
                escape(node["uuid"].as_str()?),
                escape(node[PASSWORD_KEY].as_str()?)
            )
        }
        "anytls" => format!("{}@", escape(node[PASSWORD_KEY].as_str()?)),
        "socks" | "http" => {
            if kind == "socks" {
                kind = "socks5";
            } else if node["tls"]["enabled"] == true {
                kind = "https";
            }
            match (node["username"].as_str(), node[PASSWORD_KEY].as_str()) {
                (Some(user), Some(secret)) => format!("{}:{}@", escape(user), escape(secret)),
                (Some(user), None) => format!("{}@", escape(user)),
                _ => String::new(),
            }
        }
        _ => return None,
    };
    let mut line = format!("{kind}://{auth}{host_port}");
    if !params.is_empty() {
        line.push_str(if kind == "ss" { "/?" } else { "?" });
        line.push_str(
            &params
                .into_iter()
                .map(|(k, v)| format!("{k}={}", escape(&v)))
                .collect::<Vec<_>>()
                .join("&"),
        );
    }
    Some(format!("{line}#{}", escape(name)))
}

// A stable UUID per endpoint/name lets SIP008 clients update, even if credentials rotate.
fn sip_id(node: &Value) -> String {
    let mut digest = Sha256::new();
    for key in ["server", "server_port", "tag"] {
        digest.update(node[key].to_string());
        digest.update([0]);
    }
    let mut id = digest.finalize();
    id[6] = id[6] & 15 | 0x80;
    id[8] = id[8] & 63 | 0x80;
    let s = hex::encode(&id[..16]);
    format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    )
}

fn server_record(proxy: &Value, index: usize, ssd: bool) -> Option<Value> {
    let node = normalize(proxy, true)?;
    if node["udp_over_tcp"] == true || node["tcp_fast_open"] == true || node["udp"] == false {
        return None;
    }
    let mut server = json!({"server":node["server"],"remarks":node["tag"],PASSWORD_KEY:node[PASSWORD_KEY],"plugin":node["plugin"].as_str().unwrap_or("")});
    if ssd && server["plugin"] == "obfs-local" {
        server["plugin"] = json!("simple-obfs");
    }
    server["id"] = if ssd {
        json!(index)
    } else {
        json!(sip_id(&node))
    };
    server[if ssd { "port" } else { "server_port" }] = node["server_port"].clone();
    server[if ssd { "encryption" } else { "method" }] = node["method"].clone();
    server[if ssd { "plugin_options" } else { "plugin_opts" }] =
        json!(node["plugin_opts"].as_str().unwrap_or(""));
    Some(server)
}

pub(crate) fn matches_target(target: &str, kind: &str) -> bool {
    match target {
        "ss" | "sssub" | "ssd" => {
            kind.eq_ignore_ascii_case("ss") || kind.eq_ignore_ascii_case("shadowsocks")
        }
        "v2ray" | "vmess" => kind.eq_ignore_ascii_case("vmess"),
        "ssr" | "trojan" | "vless" => kind.eq_ignore_ascii_case(target),
        "mixed" | "base64" | "uri" => true,
        _ => false,
    }
}

pub(crate) fn subscription<'a>(
    target: &str,
    proxies: impl IntoIterator<Item = &'a Value>,
    list: bool,
    group: &str,
) -> Option<(String, usize)> {
    let mut lines = Vec::new();
    let mut servers = Vec::new();
    for proxy in proxies {
        let kind = proxy["type"].as_str()?;
        if !matches_target(target, kind) {
            continue;
        }
        if matches!(target, "sssub" | "ssd") {
            servers.push(server_record(proxy, servers.len(), target == "ssd")?);
        } else {
            lines.push(uri(proxy, group)?);
        }
    }
    if target == "ssd" {
        let first = servers.first()?;
        let doc = json!({"airport":if group.is_empty(){"SSD"}else{group},"port":first["port"],"encryption":first["encryption"],PASSWORD_KEY:first[PASSWORD_KEY],"servers":servers});
        return Some((
            format!("ssd://{}", base64(&serde_json::to_vec(&doc).ok()?)),
            servers.len(),
        ));
    }
    if target == "sssub" && !servers.is_empty() {
        return Some((
            json!({"version":1,"servers":servers}).to_string(),
            servers.len(),
        ));
    }
    if lines.is_empty() {
        return None;
    }
    let text = lines.join("\n");
    let body = if list || target == "uri" {
        text
    } else {
        base64(text.as_bytes())
    };
    Some((body, lines.len()))
}
