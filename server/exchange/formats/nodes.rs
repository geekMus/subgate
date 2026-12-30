//! Serialize only the locally restored, post-policy document. No remote templates,
//! rule-set URLs or implicit fallback from an unrepresentable rule to DIRECT.
use super::{UNREPRESENTABLE, flag, param};
use crate::{aggregation::render as codec, exchange::Failure};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

mod dns;
#[cfg(test)]
mod tests;

const NODE: Failure = Failure::new(422, "node_not_representable", false);

pub(super) fn render(
    target: &str,
    doc: &serde_yaml::Value,
    query: &str,
) -> Result<String, Failure> {
    let doc = serde_json::to_value(doc).map_err(|_| Failure::OUTPUT)?;
    let proxies = doc["proxies"]
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or(Failure::OUTPUT)?;
    let list = flag(query, "list");
    if target != "singbox" {
        return codec::subscription(
            target,
            proxies,
            list,
            &param(query, "group").unwrap_or_default(),
        )
        .map(|(body, _)| body)
        .ok_or(NODE);
    }
    let outbounds = proxies
        .iter()
        .map(codec::outbound)
        .collect::<Option<Vec<_>>>()
        .ok_or(NODE)?;
    let mut tags = HashSet::from(["DIRECT"]);
    for proxy in proxies {
        register(&mut tags, proxy)?;
    }
    if list {
        return Ok(json!({"outbounds":outbounds}).to_string());
    }
    let ipv6 = match param(query, "singbox.ipv6").as_deref() {
        Some("1" | "true") => Some(true),
        Some("0" | "false") => Some(false),
        None => None,
        _ => return Err(super::OPTIONS),
    };
    full(&doc, outbounds, tags, ipv6)
        .map(|v| v.to_string())
        .ok_or(UNREPRESENTABLE)
}

fn register<'a>(tags: &mut HashSet<&'a str>, item: &'a Value) -> Result<(), Failure> {
    let name = item["name"].as_str().ok_or(Failure::OUTPUT)?;
    if name.trim().is_empty()
        || name.contains(char::is_control)
        || matches!(name, "REJECT" | "REJECT-DROP" | "PASS" | "GLOBAL")
        || !tags.insert(name)
    {
        return Err(UNREPRESENTABLE);
    }
    Ok(())
}

fn keys(item: &Value, allowed: &[&str]) -> Option<()> {
    item.as_object()?
        .keys()
        .all(|k| allowed.contains(&k.as_str()))
        .then_some(())
}

fn array<'a>(item: &'a Value, key: &str) -> Option<&'a [Value]> {
    match item.get(key) {
        None => Some(&[]),
        Some(v) => Some(v.as_array()?.as_slice()),
    }
}

fn full<'a>(
    doc: &'a Value,
    mut nodes: Vec<Value>,
    mut tags: HashSet<&'a str>,
    ipv6: Option<bool>,
) -> Option<Value> {
    keys(
        doc,
        &[
            "proxies",
            "proxy-groups",
            "rules",
            "dns",
            "ipv6",
            "mixed-port",
            "allow-lan",
            "mode",
            "log-level",
        ],
    )?;
    if doc.get("mode").is_some_and(|v| v != "rule")
        || doc.get("allow-lan").is_some_and(|v| v != false)
    {
        return None;
    }
    let groups = array(doc, "proxy-groups")?;
    for group in groups {
        register(&mut tags, group).ok()?;
    }
    let mut outbounds = translate_groups(groups, &tags)?;
    let rules = array(doc, "rules")?;
    // Documents with no explicit policy still need a usable outbound selector.
    if groups.is_empty() && nodes.len() > 1 && rules.is_empty() {
        let mut tag = "Proxy".to_owned();
        while tags.contains(tag.as_str()) {
            tag.push('_');
        }
        let members: Vec<_> = nodes.iter().map(|n| &n["tag"]).collect();
        outbounds.push(json!({"type":"selector","tag":tag,"outbounds":members}));
    }
    outbounds.append(&mut nodes);
    outbounds.push(json!({"type":"direct","tag":"DIRECT"}));
    let default_tag = if rules.is_empty() {
        outbounds[0]["tag"].as_str()?
    } else {
        "DIRECT"
    };
    let mut route = json!({"auto_detect_interface":true,"final":default_tag});
    let mut entries = Vec::new();
    let mut config = json!({"outbounds":outbounds});
    if let Some(port) = doc.get("mixed-port") {
        let port = u16::try_from(port.as_u64()?).ok()?;
        if port == 0 {
            return None;
        }
        config["inbounds"] =
            json!([{"type":"mixed","tag":"mixed-in","listen":"127.0.0.1","listen_port":port}]);
    }
    if let Some(level) = doc.get("log-level") {
        config["log"] = match level.as_str()? {
            "silent" => json!({"disabled":true}),
            "warning" => json!({"level":"warn"}),
            "info" | "debug" | "error" => json!({"level":level}),
            _ => return None,
        };
    }
    let v6 = match (ipv6, doc.get("ipv6")) {
        (None, Some(v)) => Some(v.as_bool()?),
        _ => ipv6,
    };
    if let Some(d) = dns::translate(doc.get("dns"), v6, &tags, &mut route, &mut entries)? {
        config["dns"] = d;
    }
    let mut resolved = false;
    for (i, item) in rules.iter().enumerate() {
        let mut parts: Vec<_> = item.as_str()?.split(',').map(str::trim).collect();
        let no_resolve = parts
            .last()
            .is_some_and(|x| x.eq_ignore_ascii_case("no-resolve"));
        if no_resolve {
            parts.pop();
        }
        let target = parts.pop()?;
        let mut rule = match parts.as_slice() {
            ["MATCH" | "FINAL"] if i + 1 == rules.len() && !no_resolve => {
                if tags.contains(target) {
                    route["final"] = json!(target);
                    continue;
                }
                json!({})
            }
            [kind, value] if !value.is_empty() => {
                let dest_ip = matches!(*kind, "IP-CIDR" | "IP-CIDR6" | "IP6-CIDR");
                if !dest_ip && no_resolve {
                    return None;
                }
                if dest_ip && !no_resolve && !resolved {
                    // Sing-box does not implicitly resolve a domain for IP matchers.
                    let mut action = json!({"action":"resolve","route_only":true});
                    if let Some(real) = config["dns"].get("final") {
                        action["server"] = real.clone();
                    }
                    entries.push(action);
                    resolved = true;
                }
                matcher(kind, value)?
            }
            _ => return None,
        };
        match target {
            "REJECT" => {
                rule["action"] = json!("reject");
                rule["no_drop"] = json!(true);
            }
            "REJECT-DROP" => {
                rule["action"] = json!("reject");
                rule["method"] = json!("drop");
            }
            _ if tags.contains(target) => {
                rule["action"] = json!("route");
                rule["outbound"] = json!(target);
            }
            _ => return None,
        }
        entries.push(rule);
    }
    route["rules"] = json!(entries);
    config["route"] = route;
    Some(config)
}

fn translate_groups(groups: &[Value], tags: &HashSet<&str>) -> Option<Vec<Value>> {
    let mut results = Vec::new();
    let mut edges = HashMap::<&str, Vec<&str>>::new();
    let mut degree: HashMap<_, _> = groups
        .iter()
        .map(|g| Some((g["name"].as_str()?, 0usize)))
        .collect::<Option<_>>()?;
    for group in groups {
        let name = group["name"].as_str()?;
        let members = group["proxies"].as_array().filter(|v| !v.is_empty())?;
        for member in members {
            let member = member.as_str()?;
            if !tags.contains(member) {
                return None;
            }
            if degree.contains_key(member) {
                *degree.get_mut(name)? += 1;
                edges.entry(member).or_default().push(name);
            }
        }
        let mut out = json!({"tag":name,"outbounds":members});
        match group["type"].as_str()? {
            "select" => {
                keys(group, &["type", "name", "proxies"])?;
                out["type"] = json!("selector");
            }
            "url-test" => {
                keys(
                    group,
                    &["type", "name", "proxies", "interval", "url", "tolerance"],
                )?;
                out["type"] = json!("urltest");
                let probe = group["url"].as_str()?;
                if !matches!(url::Url::parse(probe).ok()?.scheme(), "http" | "https") {
                    return None;
                }
                out["url"] = json!(probe);
                let n = group["interval"].as_u64()?;
                if n == 0 || n > u32::MAX as u64 {
                    return None;
                }
                out["interval"] = json!(format!("{n}s"));
                if n > 1800 {
                    out["idle_timeout"] = json!(format!("{}s", n * 2));
                }
                if let Some(v) = group.get("tolerance") {
                    out["tolerance"] = json!(u16::try_from(v.as_u64()?).ok()?);
                }
            }
            _ => return None,
        }
        results.push(out);
    }
    // Kahn's algorithm avoids unbounded recursion on deeply nested selectors.
    let mut ready: Vec<_> = degree
        .iter()
        .filter_map(|(name, n)| (*n == 0).then_some(*name))
        .collect();
    while let Some(name) = ready.pop() {
        for parent in edges.remove(name).unwrap_or_default() {
            let n = degree.get_mut(parent)?;
            *n -= 1;
            if *n == 0 {
                ready.push(parent);
            }
        }
    }
    edges.is_empty().then_some(results)
}

fn matcher(kind: &str, value: &str) -> Option<Value> {
    Some(match kind {
        "DOMAIN" => json!({"domain":[value]}),
        "DOMAIN-SUFFIX" => json!({"domain_suffix":[value]}),
        "DOMAIN-KEYWORD" => json!({"domain_keyword":[value]}),
        "DOMAIN-WILDCARD" => {
            let mut regex = String::from("(?i)^");
            for c in value.chars() {
                match c {
                    '*' => regex.push_str(".*"),
                    '?' => regex.push('.'),
                    _ => {
                        if ".+[]{}()^$|\\".contains(c) {
                            regex.push('\\');
                        }
                        regex.push(c);
                    }
                }
            }
            regex.push('$');
            json!({"domain_regex":[regex]})
        }
        "IP-CIDR" | "IP-CIDR6" | "IP6-CIDR" | "SRC-IP-CIDR" => {
            let net = value.parse::<ipnet::IpNet>().ok()?;
            if matches!(kind, "IP-CIDR6" | "IP6-CIDR") && !net.addr().is_ipv6() {
                return None;
            }
            if kind == "SRC-IP-CIDR" {
                json!({"source_ip_cidr":[net.trunc().to_string()]})
            } else {
                json!({"ip_cidr":[net.trunc().to_string()]})
            }
        }
        "SRC-IP" => json!({"source_ip_cidr":[value.parse::<std::net::IpAddr>().ok()?]}),
        "PROCESS-NAME" => json!({"process_name":[value]}),
        "PROCESS-PATH" => json!({"process_path":[value]}),
        "NETWORK" if matches!(value, "TCP" | "UDP" | "tcp" | "udp") => {
            json!({"network":value.to_ascii_lowercase()})
        }
        "DST-PORT" | "SRC-PORT" => {
            let key = if kind == "DST-PORT" {
                "port"
            } else {
                "source_port"
            };
            let mut ports = Vec::new();
            let mut ranges = Vec::new();
            let port = |s: &str| s.parse::<u16>().ok().filter(|n| *n > 0);
            for item in value.split('/') {
                if let Some((a, b)) = item.split_once('-') {
                    let (a, b) = (port(a)?, port(b)?);
                    if a > b {
                        return None;
                    }
                    ranges.push(format!("{a}:{b}"));
                } else {
                    ports.push(port(item)?);
                }
            }
            let mut rule = json!({});
            if !ports.is_empty() {
                rule[key] = json!(ports);
            }
            if !ranges.is_empty() {
                rule[format!("{key}_range")] = json!(ranges);
            }
            rule
        }
        // GEOIP / GEOSITE were removed in 1.12. Guessing a remote rule-set
        // provider would both change policy and add an untrusted dependency.
        _ => return None,
    })
}
