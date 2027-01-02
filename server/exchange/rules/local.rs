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
                // Keep local selectors separate from dependency validation.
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
        let apple_target = matches!(
            target,
            "quan" | "quanx" | "mellow" | "surge" | "loon" | "surfboard"
        );
        let test_timeout = |timing: &str| -> u32 {
            timing
                .split(',')
                .nth(1)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0)
        };
        let is_non_iso2_geoip = |rule: &str| -> bool {
            let mut parts = rule.split(',');
            if !parts.next().is_some_and(|k| k.eq_ignore_ascii_case("GEOIP")) {
                return false;
            }
            match parts.next() {
                Some(val) => val.len() != 2 || !val.bytes().all(|b| b.is_ascii_alphabetic()),
                None => true,
            }
        };
        let mut mismatched_probe = false;
        if matches!(target, "quanx" | "surge") {
            let mut probe = None;
            for g in &plan.rules.groups {
                if let Some(t) = &g.test {
                    let current = (t.probe, test_timeout(&t.timing));
                    if probe.is_some_and(|prev| prev != current) {
                        mismatched_probe = true;
                        break;
                    }
                    probe = Some(current);
                }
            }
        }
        let incompatible = (apple_target && plan.base.is_some())
            || mismatched_probe
            || plan.rules.groups.iter().any(|g| match target {
                "mellow" => true,
                "quan" => g.test.is_some(),
                "singbox" | "quanx" => g.test.as_ref().is_some_and(|t| {
                    t.kind != "url-test" || test_timeout(&t.timing) != 0
                }),
                "loon" => g
                    .test
                    .as_ref()
                    .is_some_and(|t| test_timeout(&t.timing) != 0),
                _ => false,
            })
            || plan.rules.entries.iter().any(|e| {
                let super::Entry::Inline { rule, .. } = e else {
                    return false;
                };
                match target {
                    "singbox" => rule.starts_with("GEOIP,") || rule.starts_with("GEOSITE,"),
                    _ if apple_target => rule.starts_with("GEOSITE,") || is_non_iso2_geoip(rule),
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

enum CompiledRules {
    Expanded(RuleSnapshot),
    Providers(super::ProviderPlan),
}

pub(crate) struct LocalRule {
    compiled: CompiledRules,
    pub(crate) skipped_url_regex: usize,
    members: Vec<Vec<Member>>,
}

fn provider_names(urls: &[url::Url]) -> Vec<String> {
    let mut used_lower = HashSet::from(["geosite-cn".to_owned()]);
    let mut names = Vec::with_capacity(urls.len());
    for url in urls {
        let leaf = url.path().rsplit('/').next().unwrap_or("");
        let stem = if leaf.len() >= 5 && leaf[leaf.len() - 5..].eq_ignore_ascii_case(".list") {
            &leaf[..leaf.len() - 5]
        } else if leaf.len() >= 4 && leaf[leaf.len() - 4..].eq_ignore_ascii_case(".txt") {
            &leaf[..leaf.len() - 4]
        } else {
            leaf
        };
        let sanitized: String = stem
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .collect();
        let trimmed = sanitized.trim_matches(['.', '-']);
        let truncated = if trimmed.len() > 64 {
            &trimmed[..64]
        } else {
            trimmed
        };
        let base = if truncated.is_empty() {
            "ruleset"
        } else {
            truncated
        };
        let mut candidate = base.to_owned();
        let mut suffix = 2usize;
        while !used_lower.insert(candidate.to_ascii_lowercase()) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        names.push(candidate);
    }
    names
}

fn format_inline_rule(target: &str, rule: &str) -> String {
    if matches!(rule, "FINAL" | "MATCH") {
        format!("MATCH,{target}")
    } else if let Some(prefix) = rule
        .strip_suffix(",no-resolve")
        .filter(|prefix| prefix.contains(','))
    {
        format!("{prefix},{target},no-resolve")
    } else {
        format!("{rule},{target}")
    }
}

impl LocalRule {
    #[cfg(test)]
    pub async fn compile(state: &AppState, ini: &str, target: &str) -> Result<Self, Failure> {
        Self::compile_with_providers(state, ini, target, false).await
    }

    pub async fn compile_with_providers(
        state: &AppState,
        ini: &str,
        target: &str,
        use_providers: bool,
    ) -> Result<Self, Failure> {
        let template = LocalTemplate::parse(ini, target)?;
        if use_providers && matches!(target, "clash" | "mihomo") {
            let plan = super::prepare_providers(state, &template.ini).await?;
            return Ok(Self {
                compiled: CompiledRules::Providers(plan),
                skipped_url_regex: 0,
                members: template.members,
            });
        }
        let clash = matches!(target, "clash" | "clashr" | "mihomo");
        let (snapshot, skipped_url_regex) = prepare_for(state, &template.ini, clash).await?;
        Ok(Self {
            compiled: CompiledRules::Expanded(snapshot),
            skipped_url_regex,
            members: template.members,
        })
    }

    fn build(&self, proxies: &[Value], labels: &[String]) -> Result<Mapping, Failure> {
        let rules = match &self.compiled {
            CompiledRules::Expanded(snapshot) => &snapshot.rules,
            CompiledRules::Providers(plan) => &plan.rules,
        };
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
        match &self.compiled {
            CompiledRules::Expanded(snapshot) => {
                doc.insert(
                    "rules".into(),
                    Value::Sequence(output::render_rules(&snapshot.rules, None, &targets)?),
                );
            }
            CompiledRules::Providers(plan) => {
                if plan.rules.generate == Some(false) && !plan.rules.entries.is_empty() {
                    return Err(unsupported());
                }
                let names = provider_names(&plan.list_urls);
                let mut used_lower: HashSet<String> = HashSet::from(["geosite-cn".to_owned()]);
                for n in &names {
                    used_lower.insert(n.to_ascii_lowercase());
                }
                let local_names: Vec<String> = plan
                    .local_sets
                    .iter()
                    .map(|rs| {
                        let base = rs.id.as_str();
                        let mut candidate = base.to_owned();
                        let mut suffix = 2usize;
                        while !used_lower.insert(candidate.to_ascii_lowercase()) {
                            candidate = format!("{base}_{suffix}");
                            suffix += 1;
                        }
                        candidate
                    })
                    .collect();
                let public_base = {
                    let trimmed = plan.public_base_url.trim().trim_end_matches('/');
                    (!trimmed.is_empty()
                        && url::Url::parse(trimmed).is_ok_and(|u| {
                            matches!(u.scheme(), "http" | "https") && u.host_str().is_some()
                        }))
                    .then_some(trimmed)
                };
                let mut rule_providers = Mapping::new();
                let mut rendered_rules = Vec::with_capacity(plan.rules.entries.len());
                for entry in &plan.rules.entries {
                    match entry {
                        super::Entry::Inline { target, rule } => {
                            if !targets.contains(target.as_str()) {
                                return Err(unsupported());
                            }
                            rendered_rules.push(Value::String(format_inline_rule(target, rule)));
                        }
                        super::Entry::List { target, index } => {
                            if !targets.contains(target.as_str()) {
                                return Err(unsupported());
                            }
                            let url = plan.list_urls.get(*index).ok_or(Failure::INVALID)?;
                            let name = names.get(*index).ok_or(Failure::INVALID)?;
                            let key = Value::String(name.clone());
                            if !rule_providers.contains_key(&key) {
                                let mut spec = Mapping::new();
                                spec.insert("type".into(), "http".into());
                                spec.insert("behavior".into(), "classical".into());
                                spec.insert("format".into(), "text".into());
                                spec.insert("url".into(), Value::String(url.as_str().to_owned()));
                                spec.insert("interval".into(), 86_400u32.into());
                                rule_providers.insert(key, Value::Mapping(spec));
                            }
                            rendered_rules.push(Value::String(format!("RULE-SET,{name},{target}")));
                        }
                        super::Entry::LocalSet { target, index } => {
                            if !targets.contains(target.as_str()) {
                                return Err(unsupported());
                            }
                            let rs = plan.local_sets.get(*index).ok_or(Failure::INVALID)?;
                            let name = local_names.get(*index).ok_or(Failure::INVALID)?;
                            let key = Value::String(name.clone());
                            if !rule_providers.contains_key(&key) {
                                let mut spec = Mapping::new();
                                if rs.public_enabled
                                    && let Some(base) = public_base
                                {
                                    spec.insert("type".into(), "http".into());
                                    spec.insert("behavior".into(), Value::String(rs.behavior.clone()));
                                    spec.insert("format".into(), "text".into());
                                    spec.insert(
                                        "url".into(),
                                        Value::String(format!("{base}/rulesets/{}.list", rs.id)),
                                    );
                                    spec.insert("interval".into(), 86_400u32.into());
                                } else {
                                    let payload: Vec<Value> =
                                        crate::rule_sets::clean_entries(&rs.content)
                                            .into_iter()
                                            .map(Value::String)
                                            .collect();
                                    spec.insert("type".into(), "inline".into());
                                    spec.insert("behavior".into(), Value::String(rs.behavior.clone()));
                                    spec.insert("payload".into(), Value::Sequence(payload));
                                }
                                rule_providers.insert(key, Value::Mapping(spec));
                            }
                            rendered_rules.push(Value::String(format!("RULE-SET,{name},{target}")));
                        }
                    }
                }
                if !rule_providers.is_empty() {
                    doc.insert("rule-providers".into(), Value::Mapping(rule_providers));
                }
                doc.insert("rules".into(), Value::Sequence(rendered_rules));
            }
        }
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
        let mut plan = Plan::parse(&template.ini).unwrap();
        let mut docs = vec!["DOMAIN,example.org\n".to_owned(); plan.lists.len()];
        docs[0] =
            "DOMAIN,first.test\nURL-REGEX,^https?://example.org/\nDOMAIN-SUFFIX,last.test\n".into();
        docs[1].push_str("URL-REGEX,(Subject|HELO)\n");
        plan.resolve_local_sets_with(&mut docs, |id| {
            crate::rule_sets::preset_rule_set_by_id(id).ok_or(Failure::RULE)
        })
        .unwrap();
        let mut strict_plan = Plan::parse(&template.ini).unwrap();
        let mut strict_docs = docs.clone();
        strict_docs.truncate(strict_plan.lists.len());
        strict_plan
            .resolve_local_sets_with(&mut strict_docs, |id| {
                crate::rule_sets::preset_rule_set_by_id(id).ok_or(Failure::RULE)
            })
            .unwrap();
        assert_eq!(strict_plan.finish(strict_docs).err(), Some(unsupported()));
        let (snapshot, skipped_url_regex) = plan.finish_for(docs, true).unwrap();
        assert_eq!(skipped_url_regex, 2);
        let rule = LocalRule {
            compiled: CompiledRules::Expanded(snapshot),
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

        let cf_geoip = "[custom]\nruleset=DIRECT,[]GEOIP,cloudflare\nruleset=DIRECT,[]FINAL\n";
        assert!(precheck(cf_geoip, "clash").is_ok());
        for target in ["surge", "loon", "quanx", "quan", "surfboard", "mellow", "singbox"] {
            assert_eq!(
                precheck(cf_geoip, target),
                Err(crate::exchange::formats::UNREPRESENTABLE)
            );
        }

        let timeout_ini = "[custom]\nruleset=DIRECT,[]FINAL\ncustom_proxy_group=Auto`url-test`.*`http://www.gstatic.com/generate_204`300,5,50\n";
        assert!(precheck(timeout_ini, "clash").is_ok());
        assert!(precheck(timeout_ini, "surge").is_ok());
        for target in ["singbox", "quanx", "loon"] {
            assert_eq!(
                precheck(timeout_ini, target),
                Err(crate::exchange::formats::UNREPRESENTABLE)
            );
        }

        let mismatch_ini = "[custom]\nruleset=DIRECT,[]FINAL\ncustom_proxy_group=A`url-test`.*`http://www.gstatic.com/generate_204`300,,50\ncustom_proxy_group=B`url-test`.*`https://cp.cloudflare.com/generate_204`300,,50\n";
        assert!(precheck(mismatch_ini, "clash").is_ok());
        for target in ["surge", "quanx"] {
            assert_eq!(
                precheck(mismatch_ini, target),
                Err(crate::exchange::formats::UNREPRESENTABLE)
            );
        }

        let base_ini = "[custom]\nclash_rule_base=https://raw.githubusercontent.com/example/repo/main/base.yaml\nruleset=DIRECT,[]FINAL\n";
        assert!(precheck(base_ini, "clash").is_ok());
        for target in ["surge", "loon", "quanx", "quan", "surfboard", "mellow"] {
            assert_eq!(
                precheck(base_ini, target),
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

    #[tokio::test]
    async fn provider_mode_emits_http_classical_providers_and_preserves_inline_game_rules() {
        let mut cfg = crate::config::ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        let s = AppState::new(cfg).unwrap();
        let ini = crate::builtin_rules::all()[0].static_config;
        let rule = LocalRule::compile_with_providers(&s, ini, "mihomo", true)
            .await
            .unwrap();
        let doc = serde_yaml::from_str("proxies: [{name: JP-1}]").unwrap();
        let raw = assemble(doc, &["Group".into()], Some(&rule), false).unwrap();
        let doc: Value = serde_yaml::from_slice(&raw).unwrap();
        let providers = doc["rule-providers"].as_mapping().unwrap();
        for name in ["PlayStore", "OpenAi", "ChinaDomain", "China", "GameDownloadCN", "ChinaCompanyIp"] {
            let item = providers.get(name).unwrap_or_else(|| panic!("missing provider {name}"));
            assert_eq!(item["type"], "http");
            assert_eq!(item["behavior"], "classical");
            assert_eq!(item["format"], "text");
            assert_eq!(item["interval"], 86_400);
            assert!(item.get("path").is_none());
        }
        assert!(providers.len() >= 40);
        let direct_provider = providers
            .get("cn-game-cdn-direct")
            .expect("missing cn-game-cdn-direct provider");
        assert_eq!(direct_provider["behavior"], "classical");
        let direct_payload: Vec<&str> = direct_provider["payload"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(direct_payload.contains(&"DOMAIN-SUFFIX,aki-game.com"));
        assert!(direct_payload.contains(&"DOMAIN-SUFFIX,kurogame.com"));
        assert!(!direct_payload.contains(&"DOMAIN-SUFFIX,weixinbridge.com"));
        let rules: Vec<&str> = doc["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(rules.contains(&"RULE-SET,cn-game-cdn-direct,🎯 全球直连"));
        assert!(rules.contains(&"RULE-SET,China,🎯 全球直连"));
        assert!(rules.contains(&"RULE-SET,GameDownloadCN,🎯 全球直连"));
        assert!(rules.contains(&"GEOIP,CN,🎯 全球直连"));
        assert!(rules.last().unwrap().starts_with("MATCH,"));
    }

    #[test]
    fn provider_names_deduplicate_and_avoid_geosite_cn() {
        let urls = [
            url::Url::parse("https://raw.githubusercontent.com/a/b/main/geosite-cn.list").unwrap(),
            url::Url::parse("https://raw.githubusercontent.com/a/b/main/Game.list").unwrap(),
            url::Url::parse("https://raw.githubusercontent.com/c/d/main/game.txt").unwrap(),
        ];
        assert_eq!(
            provider_names(&urls),
            vec!["geosite-cn_2", "Game", "game_2"]
        );
    }

    #[tokio::test]
    async fn local_ruleset_renders_http_or_inline_provider_and_expands_to_classical() {
        let mut cfg = crate::config::ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        let s = AppState::new(cfg).unwrap();
        let rec = crate::rule_sets::RuleSetRecord {
            id: "cn-games".into(),
            name: "CN Games".into(),
            description: String::new(),
            behavior: "domain".into(),
            content: "+.aki-game.com\nexact.game.cn\n".into(),
            public_enabled: true,
            created_at: 1,
            updated_at: 1,
        };
        s.db.upsert_rule_set(&rec).unwrap();
        let ini = "[custom]\nruleset=DIRECT,ruleset:cn-games\nruleset=DIRECT,[]FINAL\n";

        // Without public_base_url -> inline provider
        let rule_inline = LocalRule::compile_with_providers(&s, ini, "mihomo", true)
            .await
            .unwrap();
        let doc = serde_yaml::from_str("proxies: [{name: JP-1}]").unwrap();
        let raw = assemble(doc, &["Group".into()], Some(&rule_inline), false).unwrap();
        let parsed: Value = serde_yaml::from_slice(&raw).unwrap();
        assert_eq!(parsed["rule-providers"]["cn-games"]["type"], "inline");
        assert_eq!(parsed["rule-providers"]["cn-games"]["behavior"], "domain");
        assert_eq!(parsed["rules"][0], "RULE-SET,cn-games,DIRECT");

        // With public_base_url -> http provider
        let mut settings = s.get_settings().as_ref().clone();
        settings.public_base_url = "https://sub.example.com".into();
        s.set_settings(settings);
        let rule_http = LocalRule::compile_with_providers(&s, ini, "mihomo", true)
            .await
            .unwrap();
        let doc2 = serde_yaml::from_str("proxies: [{name: JP-1}]").unwrap();
        let raw2 = assemble(doc2, &["Group".into()], Some(&rule_http), false).unwrap();
        let parsed2: Value = serde_yaml::from_slice(&raw2).unwrap();
        assert_eq!(parsed2["rule-providers"]["cn-games"]["type"], "http");
        assert_eq!(
            parsed2["rule-providers"]["cn-games"]["url"],
            "https://sub.example.com/rulesets/cn-games.list"
        );

        // Expanded mode converts domain rule set to classical lines
        let rule_exp = LocalRule::compile_with_providers(&s, ini, "clash", false)
            .await
            .unwrap();
        let doc3 = serde_yaml::from_str("proxies: [{name: JP-1}]").unwrap();
        let raw3 = assemble(doc3, &["Group".into()], Some(&rule_exp), false).unwrap();
        let parsed3: Value = serde_yaml::from_slice(&raw3).unwrap();
        assert!(parsed3.get("rule-providers").is_none());
        let r3: Vec<&str> = parsed3["rules"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            r3,
            vec![
                "DOMAIN-SUFFIX,aki-game.com,DIRECT",
                "DOMAIN,exact.game.cn,DIRECT",
                "MATCH,DIRECT",
            ]
        );
    }
}
