//! A dashboard reads named providers separately from the top-level proxy list.
use serde::Serialize;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, HashSet};

use super::MAX_OUTPUT_BYTES;

pub(crate) fn supports_inline_provider(target: &str, user_agent: &str) -> bool {
    if target != "clash" {
        return target == "mihomo";
    }
    let ua = user_agent.to_ascii_lowercase();
    [
        "mihomo",
        "openclash",
        "clash.meta",
        "clash-meta",
        "clashmeta",
        "clash-verge",
        "clashverge",
        "flclash",
        "clash-party",
        "clashparty",
        "mihomo-party",
        "clash-nyanpasu",
        "clashnyanpasu",
        "clashx meta",
        "clashx.meta",
        "sparkle",
    ]
    .iter()
    .any(|marker| ua.contains(marker))
}

pub(crate) fn supports_rule_providers(target: &str, user_agent: &str, query: &str) -> bool {
    supports_inline_provider(target, user_agent)
        && !super::flag(query, "list")
        && !matches!(super::param(query, "new_name").as_deref(), Some("0" | "false"))
        && !super::flag(query, "expand")
}

#[derive(Serialize)]
struct Inline<'a> {
    r#type: &'static str,
    payload: &'a [Value],
}

/// Mirror only the final client-visible nodes. Do not copy source providers,
/// their download URLs, credentials or private aggregation labels. Keep groups
/// bound to their explicit members, not `use`, which would undo group filters.
pub(crate) fn render_clash(
    root: &mut Mapping,
    provider: Option<&str>,
) -> Result<String, serde_yaml::Error> {
    let Some(label) = provider.filter(|_| !root.contains_key("proxy-providers")) else {
        return serde_yaml::to_string(root);
    };
    // Mihomo rejects null fields (e.g. flow: null) in inline payload entries.
    // Omit unset options before serializing either copy of the node.
    if let Some(nodes) = root.get_mut("proxies").and_then(Value::as_sequence_mut) {
        for node in nodes.iter_mut().filter_map(Value::as_mapping_mut) {
            node.retain(|_, value| !value.is_null());
        }
    }
    let mut yaml = serde_yaml::to_string(root)?;
    let Some(nodes) = root.get("proxies").and_then(Value::as_sequence) else {
        return Ok(yaml);
    };
    if nodes.is_empty() || yaml.len() >= MAX_OUTPUT_BYTES {
        return Ok(yaml);
    }
    let groups = root.get("proxy-groups").and_then(Value::as_sequence);
    let names: HashSet<_> = nodes
        .iter()
        .chain(groups.into_iter().flatten())
        .filter_map(|entry| entry.get("name").and_then(Value::as_str))
        .collect();
    let mut name = crate::naming::subscription_name(label, "Subgate");
    if name.eq_ignore_ascii_case("default") || name.len() > 256 {
        name = "Subgate".into();
    }
    while names.contains(name.as_str()) {
        name.push('_');
    }
    let item = Inline {
        r#type: "inline",
        payload: nodes,
    };
    let section = BTreeMap::from([("proxy-providers", BTreeMap::from([(name, item)]))]);
    // Large subscriptions must remain usable even if the extra view cannot fit.
    let extra = serde_yaml::to_string(&section)?;
    if yaml.len() + extra.len() <= MAX_OUTPUT_BYTES {
        yaml.push_str(&extra);
    }
    Ok(yaml)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::CachedResponse;

    #[test]
    fn mihomo_provider_avoids_group_collisions_and_preserves_existing_providers() {
        let mut root: Mapping = serde_yaml::from_str(
            "proxies: [{name: A}]\nproxy-groups: [{name: Subgate, type: select, proxies: [A]}]\n",
        )
        .unwrap();
        let yaml = render_clash(&mut root, Some("default")).unwrap();
        let mut doc: Mapping = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(
            doc["proxy-providers"]["Subgate_"]["payload"],
            root["proxies"]
        );
        assert_eq!(render_clash(&mut doc, Some("Other")).unwrap(), yaml);
    }

    #[test]
    fn mihomo_inline_payload_omits_only_unset_node_options() {
        let mut root: Mapping = serde_yaml::from_str(
            "proxies:
  - {name: A, type: vless, flow: xtls-rprx-vision}
  - {name: B, type: vless, flow: ''}
  - {name: C, udp: false}
  - {name: D, alterId: 0}
  - {name: E, ws-opts: {path: /ws}}
  - {name: F, type: vless, flow: null, servername: null}
",
        )
        .unwrap();
        let mut expected = root["proxies"].clone();
        let last = expected[5].as_mapping_mut().unwrap();
        last.remove("flow");
        last.remove("servername");
        let yaml = render_clash(&mut root, Some("Test")).unwrap();
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(doc["proxies"], expected);
        assert_eq!(doc["proxy-providers"]["Test"]["payload"], expected);
    }

    #[test]
    fn mihomo_provider_is_excluded_from_node_lists_and_classic_keys() {
        for (target, query, key) in [
            ("clash", "list=true", "proxies"),
            ("mihomo", "new_name=false", "Proxy"),
            ("clashr", "", "proxies"),
        ] {
            let mut response = CachedResponse {
                status: 200,
                headers: vec![],
                body: "proxies: [{name: A}]".into(),
            };
            super::super::finish(&mut response, target, query, Some("Public")).unwrap();
            let doc: Value = serde_yaml::from_slice(&response.body).unwrap();
            assert!(doc.get("proxy-providers").is_none());
            assert_eq!(doc[key][0]["name"], "A");
        }
    }

    #[test]
    fn supports_rule_providers_respects_client_and_expand_flags() {
        assert!(supports_rule_providers("mihomo", "", ""));
        assert!(supports_rule_providers("mihomo", "", "expand=false"));
        assert!(supports_rule_providers("mihomo", "", "expand=0"));
        assert!(!supports_rule_providers("mihomo", "", "expand=true"));
        assert!(!supports_rule_providers("mihomo", "", "expand=1"));
        assert!(!supports_rule_providers("mihomo", "", "list=true"));
        assert!(!supports_rule_providers("mihomo", "", "new_name=false"));
        assert!(!supports_rule_providers("mihomo", "", "new_name=0"));

        for ua in [
            "OpenClash",
            "mihomo/1.19.0",
            "Clash.Meta/1.16",
            "clash-verge/v2.6.0",
            "FlClash/0.8",
            "clash-party/1.0",
            "mihomo-party/1.0",
            "clash-nyanpasu/2.0",
            "ClashX Meta/1.4",
            "sparkle/1.0",
        ] {
            assert!(supports_rule_providers("clash", ua, ""), "{ua}");
            assert!(supports_rule_providers("clash", ua, "expand=false"), "{ua}");
            assert!(!supports_rule_providers("clash", ua, "expand=true"), "{ua}");
        }

        for (target, ua, query) in [
            ("clash", "Clash/1.18.0", ""),
            ("clash", "Mozilla/5.0", ""),
            ("clash", "", ""),
            ("clashr", "OpenClash", ""),
            ("singbox", "mihomo/1.19.0", ""),
            ("surge", "OpenClash", ""),
        ] {
            assert!(!supports_rule_providers(target, ua, query), "{target}/{ua}/{query}");
        }
    }
}
