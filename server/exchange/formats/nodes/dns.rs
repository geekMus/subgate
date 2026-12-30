//! Modern typed DNS servers (1.12+). Multiple upstreams use named evaluate/race
//! actions: never silently replace a Clash resolver pool with just its first IP.
use super::{HashSet, Value, array, json, keys};
use std::net::IpAddr;

fn server(raw: &str, tag: &str, tags: &HashSet<&str>, bootstrap: Option<&str>) -> Option<Value> {
    let (addr, detour) = match raw.split_once('#') {
        Some((base, group)) if tags.contains(group) => (base, Some(group)),
        Some(_) => return None,
        None => (raw, None),
    };
    let mut out = if let Ok(ip) = addr.parse::<IpAddr>() {
        json!({"type":"udp","server":ip})
    } else {
        let url = url::Url::parse(addr).ok()?;
        if !matches!(
            url.scheme(),
            "https" | "tls" | "quic" | "udp" | "tcp" | "h3"
        ) || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.port() == Some(0)
        {
            return None;
        }
        let host = url.host_str()?.trim_matches(['[', ']']);
        let mut out = json!({"type":url.scheme(),"server":host});
        if host.parse::<IpAddr>().is_err() {
            out["domain_resolver"] = json!(bootstrap?);
        }
        if let Some(port) = url.port() {
            out["server_port"] = json!(port);
        }
        if matches!(url.scheme(), "https" | "h3") {
            out["path"] = json!(url.path());
        } else if !matches!(url.path(), "" | "/") {
            return None;
        }
        out
    };
    out["tag"] = json!(tag);
    if let Some(group) = detour.filter(|s| *s != "DIRECT") {
        out["detour"] = json!(group);
    }
    Some(out)
}

fn filter(items: &[Value]) -> Option<Value> {
    let mut exact = Vec::new();
    let mut suffix = Vec::new();
    let mut regex = Vec::new();
    for item in items {
        let text = item.as_str()?;
        let (sub, domain) = match text.strip_prefix("+.") {
            Some(s) => (true, s),
            None => (false, text),
        };
        let mut parts = Vec::new();
        for label in domain.split('.') {
            if label == "*" {
                parts.push("[^.]+");
            } else if !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                parts.push(label);
            } else {
                return None;
            }
        }
        if domain.contains('*') {
            regex.push(format!(
                "(?i)^{}{}$",
                if sub { "(?:[^.]+\\.)*" } else { "" },
                parts.join("\\.")
            ));
        } else if sub {
            suffix.push(domain);
        } else {
            exact.push(domain);
        }
    }
    let mut result = json!({});
    if !exact.is_empty() {
        result["domain"] = json!(exact);
    }
    if !suffix.is_empty() {
        result["domain_suffix"] = json!(suffix);
    }
    if !regex.is_empty() {
        result["domain_regex"] = json!(regex);
    }
    Some(result)
}

fn fakeip(d: &Value, ipv6: bool, servers: &mut Vec<Value>, rules: &mut Vec<Value>) -> Option<()> {
    let net = d
        .get("fake-ip-range")
        .unwrap_or(&json!("198.18.0.0/16"))
        .as_str()?
        .parse::<ipnet::Ipv4Net>()
        .ok()?;
    if net.prefix_len() > 30 {
        return None;
    }
    let mut fake = json!({"type":"fakeip","tag":"fakeip","inet4_range":net.trunc().to_string()});
    if ipv6 {
        fake["inet6_range"] = json!("2001:2::/48");
    }
    servers.push(fake);
    let whitelist = match d.get("fake-ip-filter-mode") {
        None => false,
        Some(v) => match v.as_str()? {
            "blacklist" => false,
            "whitelist" => true,
            _ => return None,
        },
    };
    let items = array(d, "fake-ip-filter")?;
    if items.is_empty() && whitelist {
        return None;
    }
    let q = if ipv6 {
        json!(["A", "AAAA"])
    } else {
        json!(["A"])
    };
    let mut rule = json!({"query_type":q});
    if !items.is_empty() {
        let mut exceptions = filter(items)?;
        exceptions["invert"] = json!(!whitelist);
        rule = json!({"type":"logical","mode":"and","rules":[rule,exceptions]});
    }
    rule["action"] = json!("route");
    rule["server"] = json!("fakeip");
    rules.push(rule);
    Some(())
}

pub(super) fn translate(
    dns: Option<&Value>,
    ipv6: Option<bool>,
    tags: &HashSet<&str>,
    route: &mut Value,
    entries: &mut Vec<Value>,
) -> Option<Option<Value>> {
    let mut rules = Vec::new();
    let mut config = json!({});
    let mut enabled = false;
    let mut v6 = ipv6;
    if let Some(d) = dns {
        keys(
            d,
            &[
                "enable",
                "ipv6",
                "enhanced-mode",
                "fake-ip-range",
                "fake-ip-filter",
                "fake-ip-filter-mode",
                "respect-rules",
                "nameserver",
                "default-nameserver",
                "proxy-server-nameserver",
                "direct-nameserver",
            ],
        )?;
        enabled = match d.get("enable") {
            None => true,
            Some(v) => v.as_bool()?,
        };
        if let Some(value) = d.get("ipv6") {
            v6 = ipv6.or(Some(value.as_bool()?));
        }
        if enabled {
            if d.get("respect-rules").is_some_and(|v| v != false) {
                return None;
            }
            let mut servers = Vec::new();
            let mut bootstrap = None;
            for item in array(d, "default-nameserver")? {
                let tag = format!("bootstrap-{}", servers.len());
                servers.push(server(item.as_str()?, &tag, tags, None)?);
                bootstrap.get_or_insert(tag);
            }
            let upstreams = array(d, "nameserver")?;
            if upstreams.is_empty() {
                return None;
            }
            let mut dns_tags = Vec::new();
            for (i, item) in upstreams.iter().enumerate() {
                let tag = format!("dns-{i}");
                servers.push(server(item.as_str()?, &tag, tags, bootstrap.as_deref())?);
                dns_tags.push(tag);
            }
            if d.get("direct-nameserver").is_some() && array(d, "direct-nameserver")? != upstreams {
                return None;
            }
            let proxy = array(d, "proxy-server-nameserver")?;
            let resolver = if proxy.is_empty() || proxy == upstreams {
                "dns-0"
            } else {
                if proxy.len() != 1 {
                    return None;
                }
                servers.push(server(
                    proxy[0].as_str()?,
                    "proxy-dns",
                    tags,
                    bootstrap.as_deref(),
                )?);
                "proxy-dns"
            };
            if servers
                .iter()
                .any(|s| s["tag"] == resolver && s.get("detour").is_some())
            {
                return None;
            }
            route["default_domain_resolver"] = json!(resolver);
            config["final"] = json!("dns-0");
            match d.get("enhanced-mode").map(Value::as_str) {
                Some(Some("fake-ip")) => fakeip(d, v6.unwrap_or(false), &mut servers, &mut rules)?,
                Some(Some("redir-host")) => config["reverse_mapping"] = json!(true),
                None => {}
                _ => return None,
            }
            if dns_tags.len() > 1 {
                for tag in dns_tags {
                    rules.push(json!({"action":"evaluate","server":tag,"tag":tag}));
                    rules.push(json!({"match_response":tag,"action":"respond","race":true}));
                }
            }
            config["servers"] = json!(servers);
            entries.push(json!({"port":53,"action":"hijack-dns"}));
        }
    }
    if let Some(v6) = v6 {
        config["strategy"] = json!(if v6 { "prefer_ipv6" } else { "ipv4_only" });
        if !v6 {
            rules.insert(
                0,
                json!({"query_type":["AAAA"],"action":"predefined","rcode":"NOERROR"}),
            );
        }
    }
    if !enabled && v6.is_none() {
        return Some(None);
    }
    config["rules"] = json!(rules);
    Some(Some(config))
}
