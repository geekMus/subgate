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
    ]
    .iter()
    .any(|marker| ua.contains(marker))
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
    root: &Mapping,
    provider: Option<&str>,
) -> Result<String, serde_yaml::Error> {
    let mut yaml = serde_yaml::to_string(root)?;
    let Some(label) = provider else {
        return Ok(yaml);
    };
    let Some(nodes) = root.get("proxies").and_then(Value::as_sequence) else {
        return Ok(yaml);
    };
    if nodes.is_empty() || root.contains_key("proxy-providers") || yaml.len() >= MAX_OUTPUT_BYTES {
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
        let root: Mapping = serde_yaml::from_str(
            "proxies: [{name: A}]\nproxy-groups: [{name: Subgate, type: select, proxies: [A]}]\n",
        )
        .unwrap();
        let yaml = render_clash(&root, Some("default")).unwrap();
        let doc: Mapping = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(
            doc["proxy-providers"]["Subgate_"]["payload"],
            root["proxies"]
        );
        assert_eq!(render_clash(&doc, Some("Other")).unwrap(), yaml);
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
}
