//! Origin-only compilation. Never put labels, matching expressions or upstream URLs on the wire.
use super::{
    AppState, Failure, Group, Plan, RuleSnapshot, dependency, output, prepare_for, unsupported,
};
use regex::{Regex, RegexBuilder};
use serde_yaml::{Mapping, Value};
use std::collections::HashSet;

enum Member {
    Reference(String),
    Match { source: Option<Regex>, name: Regex },
}
fn bounded(raw: &str) -> Result<Regex, Failure> {
    if raw.len() > 1024 || raw.is_empty() {
        return Err(unsupported());
    }
    RegexBuilder::new(raw)
        .size_limit(128 * 1024)
        .dfa_size_limit(256 * 1024)
        .nest_limit(30)
        .build()
        .map_err(|_| unsupported())
}
fn parse_member(raw: &str) -> Result<Member, Failure> {
    if let Some(label) = raw.strip_prefix("[]") {
        if label.is_empty() || label.contains([',', '\r', '\n']) {
            return Err(unsupported());
        }
        return Ok(Member::Reference(label.into()));
    }
    let (source, name) = if let Some(rest) = raw.strip_prefix("!!GROUP=") {
        let (label, name) = rest.split_once("!!").unwrap_or((rest, ".*"));
        (
            Some(bounded(label)?),
            if name.is_empty() { ".*" } else { name },
        )
    } else if raw.starts_with("!!") {
        return Err(unsupported());
    } else {
        (None, raw)
    };
    Ok(Member::Match {
        source,
        name: bounded(name)?,
    })
}

struct LocalTemplate {
    ini: String,
    members: Vec<Vec<Member>>,
}
impl LocalTemplate {
    fn parse(input: &str, target: &str) -> Result<Self, Failure> {
        if input.len() > crate::rule_center::MAX_EXTERNAL_CONTENT_BYTES {
            return Err(Failure::LARGE);
        }
        let mut ini = String::new();
        let mut members = Vec::new();
        let mut count = 0;
        for raw in input.lines() {
            let line = raw.trim();
            if let Some(value) = line.strip_prefix("custom_proxy_group=") {
                let mut group = Group::parse(value)?;
                count += group.members.len();
                if group.members.is_empty()
                    || count > 1024
                    || members.len() >= crate::rule_center::MAX_RULE_GROUPS
                {
                    return Err(Failure::LARGE);
                }
                members.push(
                    group
                        .members
                        .iter()
                        .map(|m| parse_member(m))
                        .collect::<Result<_, _>>()?,
                );
                // The restricted v1 dependency parser is reused, not extended to accept regex over HTTP.
                group.members = vec![".*".into()];
                ini.push_str("custom_proxy_group=");
                ini.push_str(&group.render());
            } else {
                ini.push_str(line)
            }
            ini.push('\n');
        }
        let plan = Plan::parse(&ini)?;
        if plan.rules.groups.len() != members.len()
            || plan.rules.generate == Some(false) && !plan.rules.entries.is_empty()
        {
            return Err(unsupported());
        }
        // Reject known conflicts at preflight, without reading a subscription or
        // downloading any rule dependencies. Recheck fetched data in the renderer.
        let incompatible = plan.rules.groups.iter().any(|g| match target {
            "mellow" => true,
            "quan" => g.test.is_some(),
            "singbox" | "quanx" => g.test.as_ref().is_some_and(|t| t.kind != "url-test"),
            _ => false,
        }) || plan.rules.entries.iter().any(|e| {
            let super::Entry::Inline { rule, .. } = e else {
                return false;
            };
            match target {
                "singbox" => rule.starts_with("GEOIP,") || rule.starts_with("GEOSITE,"),
                "quan" | "quanx" | "mellow" | "surge" | "loon" | "surfboard" => {
                    rule.starts_with("GEOSITE,") || rule.split(',').take(2).eq(["GEOIP", "LAN"])
                }
                _ => false,
            }
        });
        if incompatible {
            return Err(crate::exchange::formats::UNREPRESENTABLE);
        }
        Ok(Self { ini, members })
    }
}

pub(crate) fn precheck(ini: &str, target: &str) -> Result<(), Failure> {
    LocalTemplate::parse(ini, target).map(|_| ())
}

pub(crate) struct LocalRule {
    snapshot: RuleSnapshot,
    pub(crate) skipped_url_regex: usize,
    members: Vec<Vec<Member>>,
}
impl LocalRule {
    pub async fn compile(state: &AppState, ini: &str, target: &str) -> Result<Self, Failure> {
        let template = LocalTemplate::parse(ini, target)?;
        let clash = matches!(target, "clash" | "clashr" | "mihomo");
        let (snapshot, skipped_url_regex) = prepare_for(state, &template.ini, clash).await?;
        Ok(Self {
            snapshot,
            skipped_url_regex,
            members: template.members,
        })
    }

    fn build(&self, proxies: &[Value], labels: &[String]) -> Result<Mapping, Failure> {
        let rules = &self.snapshot.rules;
        if proxies.len() != labels.len() {
            return Err(Failure::OUTPUT);
        }
        let mut targets = HashSet::from(["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"]);
        let mut names = Vec::new();
        for node in proxies {
            let n = node["name"].as_str().ok_or(Failure::OUTPUT)?;
            if n.is_empty() || !targets.insert(n) {
                return Err(Failure::OUTPUT);
            }
            names.push(n);
        }
        for group in &rules.groups {
            if !targets.insert(&group.name) {
                return Err(unsupported());
            }
        }
        let mut groups = Vec::new();
        let mut budget = 64usize * 1024 * 1024;
        for (group, members) in rules.groups.iter().zip(&self.members) {
            let mut built = output::check_group(group, None, &[], &targets, &mut budget)?;
            let mut selected = Vec::new();
            let mut seen = HashSet::new();
            for member in members {
                match member {
                    Member::Reference(label) => {
                        if label == &group.name || !targets.contains(label.as_str()) {
                            return Err(unsupported());
                        }
                        if seen.insert(label.as_str()) {
                            selected.push(Value::from(label.as_str()));
                        }
                    }
                    Member::Match { source, name } => {
                        for (&n, label) in names.iter().zip(labels) {
                            budget = budget
                                .checked_sub(n.len() + label.len() + 1)
                                .ok_or(Failure::LARGE)?;
                            if source.as_ref().is_none_or(|r| r.is_match(label))
                                && name.is_match(n)
                                && seen.insert(n)
                            {
                                selected.push(Value::from(n))
                            }
                        }
                    }
                }
            }
            if selected.is_empty() {
                selected.push(Value::from("DIRECT"));
            }
            built["proxies"] = Value::Sequence(selected);
            groups.push(built);
        }
        let mut doc: Mapping = if let Some(base) = &rules.base {
            serde_yaml::from_str(&base.render()?).map_err(|_| unsupported())?
        } else {
            Mapping::new()
        };
        for key in ["Proxy", "Proxy Group", "Rule"] {
            doc.remove(key);
        }
        doc.insert("proxy-groups".into(), Value::Sequence(groups));
        doc.insert(
            "rules".into(),
            Value::Sequence(output::render_rules(rules, None, &targets)?),
        );
        Ok(doc)
    }
}

/// Treat external INI as data only. Use the existing guarded, bounded public download path.
pub(crate) async fn external(state: &AppState, raw: &str) -> Result<String, Failure> {
    let url = check_url(raw)?;
    let client = dependency::public_client(state)?;
    tokio::time::timeout(
        std::time::Duration::from_secs(8),
        dependency::download(client, url, crate::rule_center::MAX_EXTERNAL_CONTENT_BYTES),
    )
    .await
    .map_err(|_| Failure::TIMEOUT)?
}

pub(crate) fn assemble(
    nodes: Value,
    labels: &[String],
    rule: Option<&LocalRule>,
    list: bool,
) -> Result<Vec<u8>, Failure> {
    let mut nodes = nodes;
    let proxies = nodes
        .as_mapping_mut()
        .and_then(|m| m.remove("proxies"))
        .ok_or(Failure::OUTPUT)?;
    let sequence = proxies
        .as_sequence()
        .filter(|s| !s.is_empty())
        .ok_or(Failure::OUTPUT)?;
    let mut root = if let Some(rule) = rule {
        rule.build(sequence, labels)?
    } else {
        Mapping::new()
    };
    if rule.is_none() && !list {
        let names: Vec<_> = sequence.iter().map(|n| n["name"].clone()).collect();
        let mut group = String::from("Proxy");
        while names.iter().any(|v| v.as_str() == Some(&group)) {
            group.push('_')
        }
        let default = serde_json::json!({"name":group,"type":"select","proxies":names});
        root.insert(
            "proxy-groups".into(),
            serde_yaml::to_value([default]).map_err(|_| Failure::OUTPUT)?,
        );
        root.insert(
            "rules".into(),
            Value::Sequence(vec![format!("MATCH,{group}").into()]),
        );
    }
    root.insert("proxies".into(), proxies);
    let data = serde_yaml::to_string(&root).map_err(|_| Failure::OUTPUT)?;
    if data.len() > 16 * 1024 * 1024 {
        return Err(Failure::LARGE);
    }
    Ok(data.into_bytes())
}

pub(crate) fn check_url(raw: &str) -> Result<url::Url, Failure> {
    let url =
        crate::net_guard::parse_and_validate_url(raw, crate::net_guard::OutboundPolicy::PublicOnly)
            .map_err(|_| unsupported())?;
    if url.scheme() != "https"
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(unsupported());
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_dynamic_clash_keeps_supported_rules_in_mixed_lists() {
        let ini = crate::rule_center::render_ini(&crate::rule_center::default_dynamic_rule());
        let template = LocalTemplate::parse(&ini, "clash").unwrap();
        let plan = Plan::parse(&template.ini).unwrap();
        let mut docs = vec!["DOMAIN,example.org\n".to_owned(); plan.lists.len()];
        docs[0] =
            "DOMAIN,first.test\nURL-REGEX,^https?://example.org/\nDOMAIN-SUFFIX,last.test\n".into();
        docs[1].push_str("URL-REGEX,(Subject|HELO)\n");
        assert_eq!(
            Plan::parse(&template.ini)
                .unwrap()
                .finish(docs.clone())
                .err(),
            Some(unsupported())
        );
        let (snapshot, skipped_url_regex) = plan.finish_for(docs, true).unwrap();
        assert_eq!(skipped_url_regex, 2);
        let rule = LocalRule {
            snapshot,
            skipped_url_regex,
            members: template.members,
        };
        let doc = serde_yaml::from_str("proxies: [{name: Demo}]").unwrap();
        let raw = assemble(doc, &["Group".into()], Some(&rule), false).unwrap();
        let doc: Value = serde_yaml::from_slice(&raw).unwrap();
        let rules = doc["rules"].as_sequence().unwrap();
        assert!(!doc["proxy-groups"].as_sequence().unwrap().is_empty());
        assert!(rules.windows(2).any(|pair| {
            pair[0].as_str().unwrap().starts_with("DOMAIN,first.test,")
                && pair[1]
                    .as_str()
                    .unwrap()
                    .starts_with("DOMAIN-SUFFIX,last.test,")
        }));
        assert!(
            rules
                .last()
                .unwrap()
                .as_str()
                .unwrap()
                .starts_with("MATCH,")
        );
        assert!(
            !rules
                .iter()
                .any(|r| r.as_str().unwrap().contains("URL-REGEX"))
        );
    }

    #[test]
    fn clash_mixed_lists_still_reject_empty_or_unsafe_dependencies() {
        let ini = "[custom]\nruleset=DIRECT,https://raw.githubusercontent.com/example/rules/main/public.list\n";
        for list in [
            "URL-REGEX,^https?://example.org/",
            "DOMAIN,ok.test\nURL-REGEX,",
            "DOMAIN,ok.test\nURL-REGEX,foo,REJECT",
            "DOMAIN,ok.test\nURL-REGEX,foo\tbar",
            "DOMAIN,ok.test\nURL-REGEX,foo\nSCRIPT,run",
            "DOMAIN,ok.test\nRULE-SET,unknown",
            "DOMAIN,ok.test\nUNKNOWN,test",
        ] {
            let result = Plan::parse(ini)
                .unwrap()
                .finish_for(vec![list.into()], true);
            assert_eq!(result.err(), Some(unsupported()), "{list}");
        }
    }

    #[test]
    fn preflight_rejects_known_nonportable_inline_rules() {
        let ini = "[custom]\nruleset=DIRECT,[]GEOIP,LAN\nruleset=DIRECT,[]FINAL\n";
        assert!(precheck(ini, "clash").is_ok());
        for target in ["singbox", "surge", "quanx", "mellow"] {
            assert_eq!(
                precheck(ini, target),
                Err(crate::exchange::formats::UNREPRESENTABLE)
            );
        }
    }
    #[tokio::test]
    async fn local_roles_filter_by_source_then_name() {
        let mut cfg = crate::config::ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        let s = AppState::new(cfg).unwrap();
        let rule=LocalRule::compile(&s,"[custom]\ncustom_proxy_group=Route`select`!!GROUP=^Home$!!^JP`[]DIRECT\nruleset=Route,[]FINAL\n", "clash").await.unwrap();
        let doc =
            serde_yaml::from_str("proxies:\n- {name: JP-1}\n- {name: JP-2}\n- {name: HK-1}\n")
                .unwrap();
        let doc: Value = serde_yaml::from_slice(
            &assemble(
                doc,
                &["Home".into(), "Other".into(), "Home".into()],
                Some(&rule),
                false,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            doc["proxy-groups"][0]["proxies"],
            serde_yaml::to_value(["JP-1", "DIRECT"]).unwrap()
        );
        assert_eq!(doc["rules"][0], "MATCH,Route");
        assert!(precheck("[custom]\ncustom_proxy_group=Bad`select`(invalid", "clash").is_err());
        assert!(precheck(crate::builtin_rules::all()[0].static_config, "clash").is_ok());
    }
}
