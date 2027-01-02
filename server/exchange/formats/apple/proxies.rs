use super::*;
use std::fmt::Write;

fn base64url(s: &str) -> String {
    encode_base64_standard(s.as_bytes())
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

fn authority(server: &str, port: u16) -> String {
    if server.contains(':') {
        format!("[{server}]:{port}")
    } else {
        format!("{server}:{port}")
    }
}

fn uuid(fields: &mut Fields) -> Result<String> {
    let id = fields.text("uuid")?;
    require(
        id.len() == 36
            && id.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            }),
    )?;
    Ok(id)
}

fn shadowsocks(
    client: Client,
    f: &mut Fields,
    address: &str,
    label: &str,
    list: bool,
) -> Result<String> {
    // Surge 2 的 custom 方案需要客户端加载外部可执行模块，本地不生成。
    require(client != Surge(2))?;
    let cipher = f.text("cipher")?;
    let pass = f.text("password")?;
    match cipher.as_str() {
        "aes-128-gcm"
        | "aes-256-gcm"
        | "chacha20-ietf-poly1305"
        | "aes-128-cfb"
        | "aes-256-cfb"
        | "chacha20-ietf" => (),
        "aes-192-gcm" | "aes-192-cfb" | "xchacha20-ietf-poly1305" if matches!(client, Surge(_)) => {
        }
        "2022-blake3-aes-128-gcm" | "2022-blake3-aes-256-gcm"
            if matches!(client, Surge(5..) | Surfboard | QuanX) =>
        {
            let size: usize = if cipher.contains("128") { 16 } else { 32 };
            require(
                pass.len() == size.div_ceil(3) * 4
                    && pass.ends_with(if size == 16 { "==" } else { "=" })
                    && pass[..pass.len() - (3 - size % 3)]
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/')),
            )?;
        }
        _ => return Err(UNSUPPORTED),
    }
    if client == Mellow || (client == Quan && list) {
        require(!pass.contains(':'))?;
        let url = format!("ss://{}@{address}", base64url(&format!("{cipher}:{pass}")));
        return Ok(if client == Mellow {
            format!("ss, {url}")
        } else {
            format!(
                "{url}#{}",
                percent_encoding::utf8_percent_encode(label, percent_encoding::NON_ALPHANUMERIC)
            )
        });
    }
    let mut line = match client {
        Loon => format!("Shadowsocks, {address}, {cipher}, \"{pass}\""),
        QuanX => format!("shadowsocks={address}, method={cipher}, password={pass}"),
        Quan => format!("shadowsocks, {address}, {cipher}, \"{pass}\", group=Subgate"),
        _ => format!("ss, {address}, encrypt-method={cipher}, password={pass}"),
    };
    if let Some(plugin) = f.optional("plugin")? {
        require(matches!(
            plugin.as_str(),
            "obfs" | "obfs-local" | "simple-obfs"
        ))?;
        let mut opts = Fields::new(&f.take("plugin-opts").ok_or(UNSUPPORTED)?)?;
        let mode = opts.text("mode")?;
        require(matches!(mode.as_str(), "http" | "tls"))?;
        let domain = opts.text("host")?;
        host(&domain)?;
        opts.end()?;
        if client == Loon {
            write!(line, ", {mode}, {domain}").unwrap();
        } else {
            write!(line, ", obfs={mode}, obfs-host={domain}").unwrap();
        }
    }
    if client == QuanX
        && let Some(uot) = f.boolean("udp-over-tcp")?
    {
        write!(line, ", udp-over-tcp={uot}").unwrap();
    }
    Ok(line)
}

fn standard(
    client: Client,
    kind: &str,
    f: &mut Fields,
    server: &str,
    port: u16,
    tls: bool,
) -> Result<String> {
    let user = f.optional("username")?;
    let pass = f.optional("password")?;
    require(user.is_some() == pass.is_some())?;
    let mut line = match client {
        Mellow => {
            require(!tls)?;
            let proto = if kind == "socks5" { "socks" } else { kind };
            format!("builtin, {proto}, address={server}, port={port}")
        }
        Quan => {
            let proto = if kind == "socks5" { "socks" } else { kind };
            format!(
                "{proto}, upstream-proxy-address={server}, upstream-proxy-port={port}, group=Subgate, upstream-proxy-auth={}",
                user.is_some()
            )
        }
        QuanX => format!("{kind}={}", authority(server, port)),
        _ => {
            let proto = match (kind, tls) {
                ("http", true) => "https",
                ("socks5", true) if client == Surge(2) => {
                    return Err(UNSUPPORTED);
                }
                ("socks5", true) if client != Loon => "socks5-tls",
                _ => kind,
            };
            format!("{proto}, {server}, {port}")
        }
    };
    if let (Some(user), Some(pass)) = (user, pass) {
        match client {
            Mellow => {
                require(!user.contains('=') && !pass.contains('='))?;
                write!(line, ", user={user}, pass={pass}")
            }
            Quan => write!(
                line,
                ", upstream-proxy-username={user}, upstream-proxy-password={pass}"
            ),
            Loon => {
                require(!user.contains('='))?;
                write!(line, ", {user}, \"{pass}\"")
            }
            Surfboard | Surge(2) => {
                require(!user.contains('=') && !pass.contains('='))?;
                write!(line, ", {user}, {pass}")
            }
            _ => write!(line, ", username={user}, password={pass}"),
        }
        .unwrap();
    }
    if tls && (matches!(client, Quan | QuanX) || (client == Loon && kind == "socks5")) {
        line.push_str(", over-tls=true");
    }
    Ok(line)
}

struct WebSocket {
    path: String,
    host: String,
}

fn websocket(f: &mut Fields, server: &str) -> Result<Option<WebSocket>> {
    match f.optional("network")?.as_deref() {
        None | Some("tcp") => Ok(None),
        Some("ws") => {
            let mut opts = Fields::new(
                &f.take("ws-opts")
                    .unwrap_or_else(|| Value::Mapping(Mapping::new())),
            )?;
            let path = opts.optional("path")?.unwrap_or_else(|| "/".into());
            require(
                path.starts_with('/')
                    && !path.chars().any(char::is_whitespace)
                    && !path.contains('|'),
            )?;
            let domain = if let Some(headers) = opts.take("headers") {
                let mut headers = Fields::new(&headers)?;
                let value = match headers.optional("Host")? {
                    Some(v) => v,
                    None => headers.text("host")?,
                };
                headers.end()?;
                host(&value)?;
                value
            } else {
                server.to_owned()
            };
            opts.end()?;
            Ok(Some(WebSocket { path, host: domain }))
        }
        _ => Err(UNSUPPORTED),
    }
}

fn transport(
    client: Client,
    kind: &str,
    f: &mut Fields,
    address: &str,
    server: &str,
    tls: bool,
    sni: Option<&str>,
) -> Result<String> {
    let ws = websocket(f, server)?;
    let mut line = match kind {
        "trojan" => {
            let pass = f.text("password")?;
            match client {
                Surge(4..) | Surfboard => format!("trojan, {address}, password={pass}"),
                Loon => format!("trojan, {address}, \"{pass}\""),
                QuanX => format!("trojan={address}, password={pass}"),
                _ => return Err(UNSUPPORTED),
            }
        }
        "vless" => {
            let id = uuid(f)?;
            match client {
                Surfboard => format!("vless, {address}, username={id}, tls={tls}"),
                QuanX => format!("vless={address}, method=none, password={id}"),
                Loon => format!("VLESS, {address}, \"{id}\", over-tls={tls}"),
                _ => return Err(UNSUPPORTED),
            }
        }
        "vmess" => {
            let id = uuid(f)?;
            require(f.number("alterId")?.unwrap_or_default() == 0)?;
            let cipher = f.optional("cipher")?;
            if matches!(client, Mellow | Surfboard) {
                require(matches!(cipher.as_deref(), None | Some("auto")))?;
            }
            if client == Mellow {
                let mut uri = format!("vmess1, vmess1://{id}@{address}");
                if let Some(ws) = ws {
                    require(
                        !ws.path.contains(['?', '%'])
                            && !ws.path.split('/').any(|s| matches!(s, "." | "..")),
                    )?;
                    write!(uri, "{}?network=ws&ws.host={}", ws.path, ws.host).unwrap();
                } else {
                    uri.push_str("?network=tcp");
                }
                write!(uri, "&tls={tls}").unwrap();
                return Ok(uri);
            }
            let cipher = match cipher.as_deref() {
                None | Some("auto" | "aes-128-gcm") => "aes-128-gcm",
                Some("chacha20-poly1305" | "chacha20-ietf-poly1305") if client == QuanX => {
                    "chacha20-poly1305"
                }
                Some("chacha20-poly1305" | "chacha20-ietf-poly1305") => "chacha20-ietf-poly1305",
                Some("none") if client == QuanX => "none",
                _ => return Err(UNSUPPORTED),
            };
            match client {
                Surfboard => format!("vmess, {address}, username={id}, tls={tls}, vmess-aead=true"),
                Surge(4..) => format!(
                    "vmess, {address}, username={id}, tls={tls}, vmess-aead=true, encrypt-method={cipher}"
                ),
                Loon => format!("vmess, {address}, {cipher}, \"{id}\", over-tls={tls}"),
                QuanX => format!("vmess={address}, method={cipher}, password={id}"),
                Quan => {
                    format!("vmess, {address}, {cipher}, \"{id}\", group=Subgate, over-tls={tls}")
                }
                _ => return Err(UNSUPPORTED),
            }
        }
        _ => return Err(UNSUPPORTED),
    };
    if let Some(WebSocket { path, host }) = ws {
        match client {
            Surge(_) | Surfboard => {
                write!(line, ", ws=true, ws-path={path}, ws-headers=Host:{host}")
            }
            Loon => write!(line, ", transport=ws, path={path}, host={host}"),
            Quan => write!(
                line,
                ", obfs=ws, obfs-path=\"{path}\", obfs-header=\"Host: {host}\""
            ),
            QuanX => {
                // QX 只有一个 obfs-host，同时用作 WS Host 和 SNI。
                require(!tls || sni.unwrap_or(server).eq_ignore_ascii_case(&host))?;
                let mode = if tls { "wss" } else { "ws" };
                write!(line, ", obfs={mode}, obfs-host={host}, obfs-uri={path}")
            }
            Mellow => return Err(UNSUPPORTED),
        }
        .unwrap();
    } else if client == Loon {
        line.push_str(", transport=tcp");
    } else if client == QuanX && tls {
        if kind == "trojan" {
            line.push_str(", over-tls=true");
            if let Some(sni) = sni {
                write!(line, ", tls-host={sni}").unwrap();
            }
        } else {
            write!(line, ", obfs=over-tls, obfs-host={}", sni.unwrap_or(server)).unwrap();
        }
    }
    Ok(line)
}

fn modern(client: Client, kind: &str, f: &mut Fields, address: &str) -> Result<String> {
    require(matches!(client, Surge(5..) | Surfboard))?;
    let mut line = match kind {
        "tuic" if f.0.contains_key("token") && client != Surfboard => {
            format!("tuic, {address}, token={}", f.text("token")?)
        }
        "tuic" => format!(
            "tuic-v5, {address}, uuid={}, password={}",
            uuid(f)?,
            f.text("password")?
        ),
        "anytls" if client == Surfboard => {
            let pass = f.text("password")?;
            require(!pass.contains('='))?;
            format!("anytls, {address}, {pass}")
        }
        "hysteria2" | "anytls" => format!("{kind}, {address}, password={}", f.text("password")?),
        _ => return Err(UNSUPPORTED),
    };
    if kind == "hysteria2" {
        if let Some(down) = f.take("down") {
            let mbps = match down {
                Value::String(value) => value
                    .strip_suffix(" Mbps")
                    .unwrap_or(&value)
                    .parse::<u32>()
                    .map_err(|_| UNSUPPORTED)?,
                _ => down
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(UNSUPPORTED)?,
            };
            require(mbps > 0)?;
            write!(line, ", download-bandwidth={mbps}").unwrap();
        }
        if let Some(obfs) = f.optional("obfs")? {
            require(client == Surge(6) && obfs == "salamander")?;
            write!(line, ", salamander-password={}", f.text("obfs-password")?).unwrap();
        }
    }
    if kind != "anytls"
        && let Some(alpn) = f.take("alpn")
    {
        let [value] = alpn.as_sequence().ok_or(UNSUPPORTED)?.as_slice() else {
            return Err(UNSUPPORTED);
        };
        write!(line, ", alpn={}", atom(value.as_str().ok_or(UNSUPPORTED)?)?).unwrap();
    }
    Ok(line)
}

pub(super) fn render(client: Client, node: &Value, list: bool) -> Result<String> {
    let mut f = Fields::new(node)?;
    f.take("sgRegion");
    let label = f.text("name")?;
    let kind = f.text("type")?;
    let kind = kind.as_str();
    let server = f.text("server")?;
    host(&server)?;
    let port = f
        .number("port")?
        .and_then(|n| u16::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or(UNSUPPORTED)?;
    let address = if matches!(client, QuanX | Mellow) || (client == Quan && list && kind == "ss") {
        authority(&server, port)
    } else {
        format!("{server}, {port}")
    };
    let implicit = matches!(kind, "trojan" | "tuic" | "hysteria2" | "anytls");
    let tls = f.boolean("tls")?.unwrap_or(implicit);
    require(!implicit || tls)?;
    let sni = if tls {
        let sni = match f.optional("sni")? {
            Some(v) => Some(v),
            None => f.optional("servername")?,
        };
        if let Some(v) = &sni {
            host(v)?;
        }
        sni
    } else {
        None
    };
    let mut line = match kind {
        "ss" if !tls => shadowsocks(client, &mut f, &address, &label, list)?,
        "http" | "socks5" => standard(client, kind, &mut f, &server, port, tls)?,
        "vmess" | "vless" | "trojan" => {
            transport(client, kind, &mut f, &address, &server, tls, sni.as_deref())?
        }
        "tuic" | "hysteria2" | "anytls" => modern(client, kind, &mut f, &address)?,
        _ => return Err(UNSUPPORTED),
    };
    if let Some(sni) = sni {
        let key = match client {
            Mellow => {
                write!(line, "&tls.servername={sni}").unwrap();
                None
            }
            Loon => Some("tls-name"),
            QuanX if matches!(kind, "vmess" | "vless" | "trojan") => None,
            Quan | QuanX => Some("tls-host"),
            _ => Some("sni"),
        };
        if let Some(key) = key {
            write!(line, ", {key}={sni}").unwrap();
        }
    }
    if let Some(skip) = f.boolean("skip-cert-verify")? {
        if !tls {
            require(!skip)?;
        } else {
            match client {
                Mellow => write!(line, "&tls.allowinsecure={skip}"),
                QuanX => write!(line, ", tls-verification={}", !skip),
                Quan => write!(line, ", certificate={}", u8::from(!skip)),
                _ => write!(line, ", skip-cert-verify={skip}"),
            }
            .unwrap();
        }
    }
    if let Some(tls13) = f.boolean("tls13")? {
        require(tls && matches!(client, Surge(4..) | QuanX))?;
        write!(line, ", tls13={tls13}").unwrap();
    }
    let tfo = match f.boolean("tfo")? {
        Some(v) => Some(v),
        None => f.boolean("fast-open")?,
    };
    if let Some(tfo) = tfo {
        match client {
            Mellow if kind == "vmess" => write!(line, "&sockopt.tcpfastopen={tfo}").unwrap(),
            Quan | Mellow | Surfboard => require(!tfo)?,
            _ if matches!(kind, "tuic" | "hysteria2") => require(!tfo)?,
            QuanX => write!(line, ", fast-open={tfo}").unwrap(),
            _ => write!(line, ", tfo={tfo}").unwrap(),
        }
    }
    if let Some(udp) = f.boolean("udp")? {
        match client {
            Quan | Mellow => require(!udp)?,
            _ if kind == "http" => require(!udp)?,
            Loon => write!(line, ", udp={udp}").unwrap(),
            Surfboard if matches!(kind, "hysteria2" | "tuic") => require(udp)?,
            Surge(_) if matches!(kind, "trojan" | "vmess" | "hysteria2" | "tuic" | "anytls") => {
                require(udp)?
            }
            _ => write!(line, ", udp-relay={udp}").unwrap(),
        }
    }
    f.end()?;
    Ok(match client {
        QuanX => format!("{line}, tag={label}"),
        Mellow => format!("{label}, {line}"),
        Quan if list && kind == "ss" => line,
        Quan if list => {
            let scheme = if kind == "socks5" { "socks" } else { kind };
            format!("{scheme}://{}", base64url(&format!("{label} = {line}")))
        }
        _ => format!("{label} = {line}"),
    })
}
