//! Final serialization runs on the origin, after restoration and policy evaluation.
mod apple;
mod clash;
mod nodes;

pub(crate) use clash::{render_clash, supports_inline_provider, supports_rule_providers};

use super::Failure;
use crate::cache::CachedResponse;
use serde_yaml::Value;
use url::form_urlencoded;

const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const SKIPPED_URL_REGEX: &str = "x-subgate-skipped-url-regex";
pub(crate) const TARGETS: &[&str] = &[
    "clash",
    "mihomo",
    "clashr",
    "singbox",
    "mixed",
    "v2ray",
    "uri",
    "ss",
    "sssub",
    "ssr",
    "ssd",
    "trojan",
    "surge",
    "loon",
    "quan",
    "quanx",
    "surfboard",
    "mellow",
];
pub(crate) const FEATURES: &[&str] = &[
    "canonical-nodes",
    super::cascade::FEATURE,
    "local-rules",
    "local-filters",
    "source-tags",
    "local-names",
    "strict-identity",
    "surge:2,3,4,5,6",
];
pub(crate) const UNREPRESENTABLE: Failure = Failure::new(422, "rule_not_representable", false);
pub(crate) const NO_INSERT: Failure = Failure::new(422, "insert_unavailable", false);
pub(crate) const OPTIONS: Failure = Failure::new(422, "unsupported_options", false);

pub(crate) fn node_only(target: &str) -> bool {
    matches!(
        target,
        "mixed" | "v2ray" | "uri" | "ss" | "sssub" | "ssr" | "ssd" | "trojan"
    )
}

pub(crate) fn param(query: &str, key: &str) -> Option<String> {
    form_urlencoded::parse(query.as_bytes())
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.into_owned())
}
pub(crate) fn flag(query: &str, key: &str) -> bool {
    param(query, key).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub(crate) fn validate(target: &str, query: &str, has_rule: bool) -> Result<(), Failure> {
    if !TARGETS.contains(&target) {
        return Err(Failure::TARGET);
    }
    if has_rule && (node_only(target) || flag(query, "list")) {
        return Err(UNREPRESENTABLE);
    }
    if let Some(ver) = param(query, "ver")
        && (target != "surge" || !matches!(ver.as_str(), "2" | "3" | "4" | "5" | "6"))
    {
        return Err(Failure::TARGET);
    }
    if param(query, "dev_id").is_some_and(|v| !v.is_empty())
        || (flag(query, "surge.doh")
            && (target != "surge"
                || flag(query, "list")
                || !matches!(param(query, "ver").as_deref(), Some("4" | "5" | "6"))))
        || (flag(query, "clash.doh")
            && (!matches!(target, "clash" | "clashr" | "mihomo") || flag(query, "list")))
        || (flag(query, "singbox.ipv6") && (target != "singbox" || flag(query, "list")))
        || (flag(query, "list") && target == "mellow")
    {
        return Err(OPTIONS);
    }
    let mut seen = std::collections::HashSet::new();
    for (k, v) in form_urlencoded::parse(query.as_bytes()) {
        let name = k.to_ascii_lowercase();
        if name != "url" && !seen.insert(name.clone()) {
            return Err(Failure::INVALID);
        }
        match name.as_str() {
            "url" | "config" | "group" | "target" | "ver" | "filename" | "include" | "exclude"
            | "rename" | "token" => {}
            "interval" if v.parse::<u32>().is_ok_and(|n| n > 0) => {}
            "dev_id"
                if v.len() <= 128
                    && v.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => {}
            "emoji" | "insert" | "udp" | "xudp" | "tfo" | "scv" | "fdn" | "append_type"
            | "tls13" | "sort" | "new_name" | "clash.doh" | "surge.doh" | "singbox.ipv6"
            | "expand" | "list"
                if matches!(v.as_ref(), "0" | "1" | "true" | "false") => {}
            _ => return Err(OPTIONS),
        }
    }
    crate::node_mask::validate_v2_options(query)
}

pub(crate) fn finish(
    response: &mut CachedResponse,
    target: &str,
    query: &str,
    provider_name: Option<&str>,
) -> Result<(), Failure> {
    let mut doc: Value = serde_yaml::from_slice(&response.body).map_err(|_| Failure::OUTPUT)?;
    let version = param(query, "ver");
    let (body, mime) = match target {
        "clash" | "clashr" | "mihomo" => {
            if flag(query, "clash.doh") {
                let dns = &mut doc["dns"];
                dns["enable"] = true.into();
                dns["nameserver"] = serde_yaml::to_value([
                    "https://dns.alidns.com/dns-query",
                    "https://doh.pub/dns-query",
                ])
                .map_err(|_| Failure::OUTPUT)?;
            }
            if matches!(param(query, "new_name").as_deref(), Some("0" | "false")) {
                let root = doc.as_mapping_mut().ok_or(Failure::OUTPUT)?;
                for (old, new) in [
                    ("proxies", "Proxy"),
                    ("proxy-groups", "Proxy Group"),
                    ("rules", "Rule"),
                ] {
                    if let Some(v) = root.remove(old) {
                        root.insert(new.into(), v);
                    }
                }
            }
            let root = doc.as_mapping_mut().ok_or(Failure::OUTPUT)?;
            let provider = provider_name.filter(|_| !flag(query, "list") && target != "clashr");
            (
                render_clash(root, provider).map_err(|_| Failure::OUTPUT)?,
                "text/yaml",
            )
        }
        "singbox" | "sssub" | "ss" | "ssr" | "ssd" | "mixed" | "v2ray" | "trojan" | "uri" => (
            nodes::render(target, &doc, query)?,
            if matches!(target, "singbox" | "sssub") {
                "application/json"
            } else {
                "text/plain"
            },
        ),
        "surge" | "loon" | "quanx" | "quan" | "surfboard" | "mellow" => (
            apple::render(target, version.as_deref(), &doc, query)?,
            "text/plain",
        ),
        _ => return Err(Failure::TARGET),
    };
    if body.trim().is_empty() {
        return Err(Failure::OUTPUT);
    }
    if body.len() > MAX_OUTPUT_BYTES {
        return Err(Failure::LARGE);
    }
    response.body = body.into();
    response
        .headers
        .retain(|(k, _)| k.eq_ignore_ascii_case("subscription-userinfo") || k == SKIPPED_URL_REGEX);
    response
        .headers
        .push(("content-type".into(), format!("{mime}; charset=utf-8")));
    if target == "clash" {
        response.headers.push(("vary".into(), "User-Agent".into()));
    }
    if let Some(sec) = param(query, "interval").and_then(|v| v.parse::<u32>().ok()) {
        response.headers.push((
            "profile-update-interval".into(),
            sec.div_ceil(3600).to_string(),
        ));
    }
    Ok(())
}
