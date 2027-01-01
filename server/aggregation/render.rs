//! Shared, loss-checked Clash node encoder. Consume fields as they are translated:
//! an unknown option must never silently turn a node into a different connection.
use super::{
    OBFS_PASSWORD_KEY, PASSWORD_KEY, encode_base64_standard, format_host_port,
    percent_encode_component,
};
use serde_json::{Map, Value, json};

mod links;
pub(crate) use links::{matches_target, subscription, uri};

struct Fields(Map<String, Value>);

impl Fields {
    fn take(&mut self, key: &str) -> Option<Value> {
        self.0.remove(key)
    }

    fn text(&mut self, key: &str) -> Option<String> {
        match self.take(key)? {
            Value::String(s) if !s.trim().is_empty() && !s.contains(['\r', '\n', '\0']) => Some(s),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }

    fn optional(&mut self, key: &str) -> Option<Option<String>> {
        if self.0.contains_key(key) {
            self.text(key).map(Some)
        } else {
            Some(None)
        }
    }

    fn flag(&mut self, key: &str) -> Option<Option<bool>> {
        match self.take(key) {
            None => Some(None),
            Some(Value::Bool(b)) => Some(Some(b)),
            Some(Value::Number(n)) => n.as_u64().filter(|v| *v <= 1).map(|v| Some(v == 1)),
            Some(Value::String(s)) => match s.to_ascii_lowercase().as_str() {
                "true" | "1" => Some(Some(true)),
                "false" | "0" => Some(Some(false)),
                _ => None,
            },
            _ => None,
        }
    }

    fn sub(&mut self, key: &str) -> Option<Self> {
        match self.take(key) {
            None => Some(Self(Map::new())),
            Some(Value::Object(map)) => Some(Self(map)),
            _ => None,
        }
    }

    fn remap(&mut self, out: &mut Value, keys: &[(&str, &str)]) -> Option<()> {
        for &(key, dest) in keys {
            if let Some(value) = self.optional(key)? {
                out[dest] = Value::String(value);
            }
        }
        Some(())
    }

    fn done(self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}

fn strings(value: Value) -> Option<Vec<String>> {
    let seq = match value {
        Value::Array(a) => a,
        v => vec![v],
    };
    if seq.is_empty() {
        return None;
    }
    seq.into_iter()
        .map(|v| match v {
            Value::String(s) if !s.is_empty() && !s.contains(['\r', '\n', '\0']) => Some(s),
            _ => None,
        })
        .collect()
}

fn tls(f: &mut Fields, out: &mut Value, required: bool, share: bool) -> Option<()> {
    let enabled = f.flag("tls")?.unwrap_or(required);
    let insecure = f.flag("skip-cert-verify")?.unwrap_or(false);
    if !enabled {
        return (!required && !insecure).then_some(());
    }
    let mut t = json!({"enabled":true});
    if f.flag("tls13")?.unwrap_or(false) {
        t["min_version"] = json!("1.3");
    }
    if insecure {
        t["insecure"] = json!(true);
    }
    if let Some(sni) = f.optional("servername")? {
        if let Some(second) = f.optional("sni")?
            && second != sni
        {
            return None;
        }
        t["server_name"] = json!(sni);
    } else {
        f.remap(&mut t, &[("sni", "server_name")])?;
    }
    if let Some(alpn) = f.take("alpn") {
        let alpn = strings(alpn)?;
        if alpn.iter().any(|s| s.contains(',')) {
            return None;
        }
        t["alpn"] = json!(alpn);
    }
    if let Some(disable) = f.flag("disable-sni")? {
        t["disable_sni"] = json!(disable);
    }
    if let Some(fp) = f.optional("client-fingerprint")? {
        if !share
            && !matches!(
                fp.as_str(),
                "chrome"
                    | "firefox"
                    | "edge"
                    | "safari"
                    | "360"
                    | "qq"
                    | "ios"
                    | "android"
                    | "random"
                    | "randomized"
            )
        {
            return None;
        }
        t["utls"] = json!({"enabled":true,"fingerprint":fp});
    }
    if f.0.contains_key("reality-opts") {
        if out["type"] != "vless" {
            return None;
        }
        let mut opts = f.sub("reality-opts")?;
        let key = opts.text("public-key")?;
        let sid = opts.take("short-id").unwrap_or(json!(""));
        let sid = sid.as_str()?;
        if sid.len() > 16 || sid.len() % 2 != 0 || !sid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        t["reality"] = json!({"enabled":true,"public_key":key,"short_id":sid});
        if !share && t.get("utls").is_none() {
            t["utls"] = json!({"enabled":true,"fingerprint":"chrome"});
        }
        opts.done()?;
    }
    out["tls"] = t;
    Some(())
}

fn transport(f: &mut Fields, out: &mut Value, share: bool) -> Option<()> {
    let net = f.optional("network")?.unwrap_or_else(|| "tcp".into());
    if net == "tcp" {
        return Some(());
    }
    let mut tr = json!({"type":net});
    let mut opts = f.sub(&format!("{net}-opts"))?;
    match net.as_str() {
        "grpc" => opts.remap(&mut tr, &[("grpc-service-name", "service_name")])?,
        "ws" | "http" | "h2" => {
            if let Some(paths) = opts.take("path") {
                let mut paths = strings(paths)?;
                if paths.len() != 1 {
                    return None;
                }
                tr["path"] = json!(paths.pop()?);
            }
            if net == "ws" && !share {
                if let Some(n) = opts.optional("max-early-data")? {
                    tr["max_early_data"] = json!(n.parse::<u32>().ok()?);
                }
                opts.remap(
                    &mut tr,
                    &[("early-data-header-name", "early_data_header_name")],
                )?;
            }
            if net == "h2" {
                if let Some(hosts) = opts.take("host") {
                    tr["host"] = json!(strings(hosts)?);
                }
                if !share {
                    tr["type"] = json!("http");
                }
            } else {
                if net == "http" && !share {
                    opts.remap(&mut tr, &[("method", "method")])?;
                }
                for (key, value) in opts.sub("headers")?.0 {
                    let values = strings(value)?;
                    if key.eq_ignore_ascii_case("host") && net == "http" {
                        if tr.get("host").is_some() {
                            return None;
                        }
                        tr["host"] = json!(values);
                    } else {
                        if share
                            && (!key.eq_ignore_ascii_case("host")
                                || values.len() != 1
                                || tr.get("headers").is_some())
                        {
                            return None;
                        }
                        tr["headers"][key] = if values.len() == 1 {
                            json!(values[0])
                        } else {
                            json!(values)
                        };
                    }
                }
            }
        }
        _ => return None,
    }
    opts.done()?;
    out["transport"] = tr;
    Some(())
}

fn shadowsocks(f: &mut Fields, out: &mut Value, share: bool) -> Option<()> {
    let cipher = f.text("cipher")?;
    if !share
        && !matches!(
            cipher.as_str(),
            "2022-blake3-aes-128-gcm"
                | "2022-blake3-aes-256-gcm"
                | "2022-blake3-chacha20-poly1305"
                | "none"
                | "aes-128-gcm"
                | "aes-192-gcm"
                | "aes-256-gcm"
                | "chacha20-ietf-poly1305"
                | "xchacha20-ietf-poly1305"
                | "aes-128-ctr"
                | "aes-192-ctr"
                | "aes-256-ctr"
                | "aes-128-cfb"
                | "aes-192-cfb"
                | "aes-256-cfb"
                | "rc4-md5"
                | "chacha20-ietf"
                | "xchacha20"
        )
    {
        return None;
    }
    out["method"] = json!(cipher);
    out[PASSWORD_KEY] = json!(f.text(PASSWORD_KEY)?);
    if let Some(uot) = f.flag("udp-over-tcp")? {
        out["udp_over_tcp"] = json!(uot);
    }
    let Some(plugin) = f.optional("plugin")? else {
        return Some(());
    };
    let mut opts = f.sub("plugin-opts")?;
    let mut parts = Vec::new();
    match plugin.as_str() {
        "obfs" | "obfs-local" | "simple-obfs" => {
            out["plugin"] = json!("obfs-local");
            let mode = opts.text("mode")?;
            if !matches!(mode.as_str(), "http" | "tls") {
                return None;
            }
            parts.push(format!("obfs={mode}"));
            if let Some(host) = opts.optional("host")? {
                parts.push(format!("obfs-host={host}"));
            }
        }
        "v2ray-plugin" => {
            out["plugin"] = json!(plugin);
            for key in ["mode", "host", "path"] {
                if let Some(v) = opts.optional(key)? {
                    if key == "mode" && v != "websocket" {
                        return None;
                    }
                    parts.push(format!("{key}={v}"));
                }
            }
            if opts.flag("tls")?.unwrap_or(false) {
                parts.push("tls".into());
            }
            if let Some(mux) = opts.flag("mux")? {
                parts.push(format!("mux={}", u8::from(mux)));
            }
        }
        _ => return None,
    }
    opts.done()?;
    if parts.iter().any(|v| v.contains([';', '\\'])) {
        return None;
    }
    out["plugin_opts"] = json!(parts.join(";"));
    Some(())
}

fn hysteria(f: &mut Fields, out: &mut Value, share: bool) -> Option<()> {
    if out["type"] == "hysteria2" {
        out[PASSWORD_KEY] = json!(f.text(PASSWORD_KEY)?);
        if let Some(mode) = f.optional("obfs")? {
            if mode != "salamander" {
                return None;
            }
            out["obfs"] = json!({"type":mode,PASSWORD_KEY:f.text(OBFS_PASSWORD_KEY)?});
        }
    } else {
        if !matches!(f.optional("protocol")?.as_deref(), None | Some("udp")) {
            return None;
        }
        f.remap(out, &[("auth-str", "auth_str"), ("obfs", "obfs")])?;
    }
    for key in ["up", "down"] {
        if let Some(rate) = f.optional(key)? {
            let n = rate
                .strip_suffix("Mbps")
                .unwrap_or(&rate)
                .trim()
                .parse::<u32>()
                .ok()?;
            out[format!("{key}_mbps")] = json!(n);
        } else if !share && out["type"] == "hysteria" {
            return None;
        }
    }
    if let Some(ports) = f.optional("ports")? {
        let mut ranges = Vec::new();
        for pair in ports.split(',') {
            let (lo, hi) = pair.split_once('-').unwrap_or((pair, pair));
            let (lo, hi) = (lo.parse::<u16>().ok()?, hi.parse::<u16>().ok()?);
            if lo == 0 || hi < lo {
                return None;
            }
            ranges.push(format!("{lo}:{hi}"));
        }
        out["server_ports"] = json!(ranges);
        if !share {
            out.as_object_mut()?.remove("server_port");
        }
        if let Some(hop) = f.optional("hop-interval")? {
            let n = hop.trim_end_matches('s').parse::<u32>().ok()?;
            if n == 0 {
                return None;
            }
            out["hop_interval"] = json!(format!("{n}s"));
        }
    }
    tls(f, out, true, share)
}

pub(crate) fn outbound(proxy: &Value) -> Option<Value> {
    normalize(proxy, false)
}

// Share links use the same validated fields as outbounds, plus URI-only extensions.
fn normalize(proxy: &Value, share: bool) -> Option<Value> {
    let mut f = Fields(proxy.as_object()?.clone());
    // Some Clash feeds emit unset flow and SNI hints on every node, even without TLS.
    for key in ["flow", "servername", "sni"] {
        if f.0.get(key).is_some_and(|v| v.is_null() || v == "") {
            f.take(key);
        }
    }
    let name = f.text("name")?;
    let kind = f.text("type")?.to_ascii_lowercase();
    let kind = match kind.as_str() {
        "ss" => "shadowsocks",
        "hy2" => "hysteria2",
        "socks5" => "socks",
        k => k,
    };
    let server = f.text("server")?;
    let server = server
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&server);
    if server.parse::<std::net::IpAddr>().is_err()
        && (server.contains([':', '/', '#', '?', '@', '%', '[', ']', '\\'])
            || server.chars().any(char::is_whitespace)
            || url::Host::parse(server).is_err())
    {
        return None;
    }
    let port = f.text("port")?.parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }
    let mut out = json!({"type":kind,"tag":name,"server":server,"server_port":port});
    f.take("sgRegion"); // aggregation-only geolocation metadata
    if let Some(udp) = f.flag("udp")? {
        if share {
            out["udp"] = json!(udp);
        } else if !udp && kind == "anytls" {
            return None;
        } else if !udp && kind != "http" {
            out["network"] = json!("tcp");
        } else if udp && kind == "http" {
            return None;
        }
    }
    if !share && let Some(v) = f.flag("mptcp")? {
        out["tcp_multi_path"] = json!(v);
    }
    let tfo = f.flag("tfo")?;
    let fast = f.flag("fast-open")?;
    if tfo.is_some() && fast.is_some() && tfo != fast {
        return None;
    }
    if let Some(enabled) = tfo.or(fast) {
        out["tcp_fast_open"] = json!(enabled);
    }
    match kind {
        "shadowsocks" => shadowsocks(&mut f, &mut out, share)?,
        "ssr" if share => {
            for key in ["cipher", "protocol", "obfs", PASSWORD_KEY] {
                out[key] = json!(f.text(key)?);
            }
            f.remap(
                &mut out,
                &[
                    ("obfs-param", "obfsparam"),
                    ("protocol-param", "protoparam"),
                ],
            )?;
        }
        "vmess" | "vless" | "trojan" => {
            if kind == "trojan" {
                out[PASSWORD_KEY] = json!(f.text(PASSWORD_KEY)?);
            } else {
                out["uuid"] = json!(f.text("uuid")?);
                if kind == "vmess" {
                    let cipher = f.optional("cipher")?.unwrap_or_else(|| "auto".into());
                    if !matches!(
                        cipher.as_str(),
                        "auto"
                            | "none"
                            | "zero"
                            | "aes-128-gcm"
                            | "chacha20-poly1305"
                            | "aes-128-ctr"
                    ) {
                        return None;
                    }
                    out["security"] = json!(cipher);
                    out["alter_id"] = json!(
                        f.optional("alterId")?
                            .as_deref()
                            .unwrap_or("0")
                            .parse::<u16>()
                            .ok()?
                    );
                } else {
                    if !matches!(f.optional("encryption")?.as_deref(), None | Some("none")) {
                        return None;
                    }
                    if let Some(flow) = f.optional("flow")? {
                        if !share && flow != "xtls-rprx-vision" {
                            return None;
                        }
                        out["flow"] = json!(flow);
                    }
                }
                if let Some(enc) = f.optional("packet-encoding")? {
                    if !matches!(enc.as_str(), "xudp" | "packetaddr") {
                        return None;
                    }
                    out["packet_encoding"] = json!(enc);
                }
            }
            tls(&mut f, &mut out, kind == "trojan", share)?;
            transport(&mut f, &mut out, share)?;
        }
        "hysteria" | "hysteria2" => hysteria(&mut f, &mut out, share)?,
        "tuic" | "anytls" => {
            out[PASSWORD_KEY] = json!(f.text(PASSWORD_KEY)?);
            if kind == "tuic" {
                out["uuid"] = json!(f.text("uuid")?);
                f.remap(
                    &mut out,
                    &[
                        ("congestion-controller", "congestion_control"),
                        ("udp-relay-mode", "udp_relay_mode"),
                    ],
                )?;
                if !matches!(
                    out["udp_relay_mode"].as_str(),
                    None | Some("native" | "quic")
                ) || !matches!(
                    out["congestion_control"].as_str(),
                    None | Some("bbr" | "cubic" | "new_reno")
                ) {
                    return None;
                }
                if let Some(v) = f.flag("reduce-rtt")? {
                    out["zero_rtt_handshake"] = json!(v);
                }
                if let Some(v) = f.optional("heartbeat-interval")? {
                    let millis = if let Some(s) = v.strip_suffix("ms") {
                        s.parse::<u32>().ok()?
                    } else if let Some(s) = v.strip_suffix('s') {
                        s.parse::<u32>().ok()?.checked_mul(1000)?
                    } else {
                        v.parse::<u32>().ok()?
                    };
                    out["heartbeat"] = json!(format!("{millis}ms"));
                }
            }
            tls(&mut f, &mut out, true, share)?;
        }
        "http" | "socks" => {
            f.remap(
                &mut out,
                &[("username", "username"), (PASSWORD_KEY, PASSWORD_KEY)],
            )?;
            if out.get(PASSWORD_KEY).is_some() && out.get("username").is_none() {
                return None;
            }
            if kind == "http" {
                tls(&mut f, &mut out, false, share)?;
            } else if f.flag("tls")?.unwrap_or(false) {
                return None;
            }
        }
        _ => return None,
    }
    f.done()?;
    Some(out)
}
