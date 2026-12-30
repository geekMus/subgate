use super::*;
use std::collections::HashMap;

pub(super) fn settings(
    client: Client,
    dns: Option<&Value>,
    doh: bool,
    groups: &[Value],
) -> Result<String> {
    let mut general = Vec::new();
    // Surge 的组内 timeout 是延迟门限；规则中心按秒传入的探测超时只能写到
    // test-timeout。Surge 和 Quantumult X 的探测地址也不能按组分别覆盖。
    if matches!(client, QuanX | Surge(_)) {
        let mut probe = None;
        for group in groups.iter().filter(|g| g.get("url").is_some()) {
            let url = http_url(group["url"].as_str().ok_or(UNSUPPORTED)?, false)?;
            let timeout = group.get("timeout").and_then(Value::as_u64).unwrap_or(0);
            require(probe.is_none_or(|prev| prev == (url, timeout)))?;
            probe = Some((url, timeout));
        }
        if let Some((url, timeout)) = probe {
            if client == QuanX {
                general.push(format!("server_check_url = {url}"));
            } else {
                general.push(format!("proxy-test-url = {url}"));
                general.push(format!("internet-test-url = {url}"));
                if timeout != 0 {
                    general.push(format!("test-timeout = {timeout}"));
                }
            }
        }
    }
    let mut servers = Vec::new();
    let mut encrypted = Vec::new();
    if let Some(dns) = dns {
        let mut fields = Fields::new(dns)?;
        require(fields.boolean("enable")? != Some(false))?;
        fields.take("nameserver").ok_or(UNSUPPORTED)?;
        fields.end()?;
        for value in items(dns, "nameserver")? {
            let s = value.as_str().ok_or(UNSUPPORTED)?;
            if s.parse::<IpAddr>().is_ok() {
                servers.push(s);
            } else {
                encrypted.push(http_url(s, true)?);
            }
        }
        require(servers.is_empty() != encrypted.is_empty())?;
    }
    if doh && encrypted.is_empty() {
        require(servers.is_empty())?;
        encrypted.push("https://dns.alidns.com/dns-query");
        if client != Surge(4) {
            encrypted.push("https://doh.pub/dns-query");
        }
    }
    let mut out = String::new();
    if client == QuanX {
        if !general.is_empty() {
            out.push_str(&format!("[general]\n{}\n\n", general.join("\n")));
        }
        if !servers.is_empty() || !encrypted.is_empty() {
            out.push_str("[dns]\nno-system\n");
            for server in servers {
                out.push_str(&format!("server = {server}\n"));
            }
            if !encrypted.is_empty() {
                out.push_str(&format!("doh-server = {}\n", encrypted.join(", ")));
            }
            out.push('\n');
        }
        return Ok(out);
    }
    if !servers.is_empty() {
        require(matches!(client, Surge(_) | Surfboard | Loon))?;
        general.push(format!("dns-server = {}", servers.join(", ")));
    }
    if !encrypted.is_empty() {
        let option = match client {
            Surge(4) if encrypted.len() == 1 => "doh-server",
            Surge(5..) => "encrypted-dns-server",
            Loon => "doh-server",
            _ => return Err(UNSUPPORTED),
        };
        general.push(format!("{option} = {}", encrypted.join(", ")));
    }
    if !general.is_empty() {
        out.push_str(&format!("[General]\n{}\n\n", general.join("\n")));
    }
    Ok(out)
}

fn reference<'a>(client: Client, target: &'a str, names: &HashSet<&str>) -> Result<&'a str> {
    match target {
        "DIRECT" if matches!(client, Quan | QuanX) => Ok("direct"),
        "REJECT" if matches!(client, Quan | QuanX) => Ok("reject"),
        "DIRECT" | "REJECT" => Ok(target),
        "REJECT-DROP" if matches!(client, Surge(4..)) => Ok(target),
        _ if names.contains(target) => Ok(target),
        _ => Err(UNSUPPORTED),
    }
}

pub(super) fn groups(
    client: Client,
    groups: &[Value],
    names: &HashSet<&str>,
    out: &mut String,
) -> Result<()> {
    // 允许前向引用，按输入顺序输出；拓扑检查避免客户端循环引用后回退到直连。
    let mut ids = HashMap::new();
    for (i, group) in groups.iter().enumerate() {
        ids.insert(name(group)?, i);
    }
    let mut edges = vec![Vec::new(); groups.len()];
    let mut incoming = vec![0usize; groups.len()];
    for (i, group) in groups.iter().enumerate() {
        let mut fields = Fields::new(group)?;
        let label = fields.text("name")?;
        let kind = fields.text("type")?;
        let list = fields.take("proxies").ok_or(UNSUPPORTED)?;
        let mut members = Vec::new();
        for value in list.as_sequence().ok_or(UNSUPPORTED)? {
            let member = value.as_str().ok_or(UNSUPPORTED)?;
            if let Some(&j) = ids.get(member) {
                require(client != QuanX || kind == "select")?;
                incoming[j] += 1;
                edges[i].push(j);
            }
            members.push(reference(client, member, names)?);
        }
        require(!members.is_empty())?;
        let mut line = match (client, kind.as_str()) {
            (Quan, "select") => {
                let policy = format!("{label} : static, {}\n{}\n", members[0], members.join("\n"));
                encode_base64_standard(policy.as_bytes())
            }
            (Quan | Mellow, _) => return Err(UNSUPPORTED),
            (QuanX, "select") => format!("static={label}, {}", members.join(", ")),
            (_, "select") => format!("{label} = select, {}", members.join(", ")),
            (_, "url-test" | "fallback" | "load-balance") => {
                let url = fields.take("url").ok_or(UNSUPPORTED)?;
                let url = http_url(url.as_str().ok_or(UNSUPPORTED)?, false)?;
                let interval = fields
                    .number("interval")?
                    .filter(|n| *n > 0)
                    .ok_or(UNSUPPORTED)?;
                let strategy = if kind == "load-balance" {
                    fields.optional("strategy")?
                } else {
                    None
                };
                match client {
                    QuanX if kind == "url-test" => format!(
                        "url-latency-benchmark={label}, {}, check-interval={interval}",
                        members.join(", ")
                    ),
                    QuanX => return Err(UNSUPPORTED),
                    _ => {
                        let mut line = format!("{label} = {kind}, {}", members.join(", "));
                        if !matches!(client, Surge(_)) {
                            line.push_str(&format!(", url={url}"));
                        }
                        line.push_str(&format!(", interval={interval}"));
                        if kind == "load-balance" {
                            // Clash 默认 consistent-hashing；不能偷偷换成轮询或随机。
                            match (client, strategy.as_deref()) {
                                (Surge(4..), None | Some("consistent-hashing")) => {
                                    line.push_str(", persistent=true")
                                }
                                (Loon, Some("round-robin")) => {
                                    line.push_str(", algorithm=round-robin")
                                }
                                (Loon, None | Some("consistent-hashing")) => {
                                    line.push_str(", algorithm=pcc")
                                }
                                _ => return Err(UNSUPPORTED),
                            }
                        }
                        line
                    }
                }
            }
            _ => return Err(UNSUPPORTED),
        };
        if kind == "url-test"
            && let Some(ms) = fields.number("tolerance")?
        {
            line.push_str(&format!(", tolerance={ms}"));
        }
        if kind != "select"
            && let Some(seconds) = fields.number("timeout")?.filter(|n| *n != 0)
        {
            match client {
                Surge(_) => (), // 已由 settings 统一写入
                Surfboard => line.push_str(&format!(", timeout={seconds}")),
                _ => return Err(UNSUPPORTED),
            }
        }
        fields.end()?;
        out.push_str(&line);
        out.push('\n');
    }
    let mut ready: Vec<_> = (0..groups.len()).filter(|&i| incoming[i] == 0).collect();
    while let Some(i) = ready.pop() {
        for &j in &edges[i] {
            incoming[j] -= 1;
            if incoming[j] == 0 {
                ready.push(j);
            }
        }
    }
    require(incoming.iter().all(|&n| n == 0))
}

pub(super) fn rule(client: Client, line: &str, names: &HashSet<&str>) -> Result<String> {
    let quan = matches!(client, Quan | QuanX);
    let parts: Vec<_> = line.splitn(5, ',').collect();
    let (kind, value, target, suffix) = match parts.as_slice() {
        ["MATCH" | "FINAL", target] => {
            let target = reference(client, target, names)?;
            return Ok(format!("FINAL,{target}"));
        }
        [kind, value, target] => (*kind, *value, *target, ""),
        [
            kind @ ("IP-CIDR" | "IP-CIDR6" | "IP6-CIDR" | "GEOIP"),
            value,
            target,
            "no-resolve",
        ] if !quan && client != Mellow => (*kind, *value, *target, ",no-resolve"),
        _ => return Err(UNSUPPORTED),
    };
    atom(value)?;
    require(!value.contains('='))?;
    let target = reference(client, target, names)?;
    let kind = match kind {
        "DOMAIN" if quan => "HOST",
        "DOMAIN-SUFFIX" if quan => "HOST-SUFFIX",
        "DOMAIN-KEYWORD" if quan => "HOST-KEYWORD",
        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" => kind,
        "GEOIP" if value.len() == 2 && value.bytes().all(|b| b.is_ascii_alphabetic()) => kind,
        "IP-CIDR" if value.parse::<ipnet::Ipv4Net>().is_ok() => kind,
        "IP-CIDR6" | "IP6-CIDR" if value.parse::<ipnet::Ipv6Net>().is_ok() => {
            if quan {
                "IP6-CIDR"
            } else if client == Mellow {
                "IP-CIDR"
            } else {
                "IP-CIDR6"
            }
        }
        "PROCESS-NAME" if matches!(client, Surge(_) | Surfboard | Mellow) => kind,
        "USER-AGENT" if matches!(client, Surge(_) | Loon | Quan | QuanX) => kind,
        "DST-PORT"
            if matches!(client, Surge(_) | Surfboard)
                && value.parse::<u16>().is_ok_and(|p| p > 0) =>
        {
            "DEST-PORT"
        }
        "SRC-IP" if matches!(client, Surge(_) | Surfboard) && value.parse::<IpAddr>().is_ok() => {
            kind
        }
        "DOMAIN-WILDCARD" if matches!(client, Surge(5..)) => kind,
        _ => return Err(UNSUPPORTED),
    };
    Ok(format!("{kind},{value},{target}{suffix}"))
}
