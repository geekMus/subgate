//! 原生后端不是规则信任源。只用其节点和输出作为核对依据，路由从本地快照重建。
use std::collections::HashSet;

use serde_yaml::{Mapping, Value};

use super::{
    Entry, Failure, Group, RuleSnapshot, Rules,
    syntax::{PROBES, Pattern},
    unsupported,
};

const LIMIT: usize = 16 * 1024 * 1024;

/// 节点字段及其与本地脱敏源的一致性由调用方另行交给 node_mask 检查。
/// 此处不使用对方的端口、DNS、提供者、脚本、扩展字段或配置地址。
pub fn check_output(body: &[u8], rule: Option<&RuleSnapshot>) -> Result<Vec<u8>, Failure> {
    if body.len() > LIMIT {
        return Err(Failure::LARGE);
    }
    let text = std::str::from_utf8(body).map_err(|_| Failure::OUTPUT)?;
    // 不展开不可信 YAML 锚点/别名，不允许自定义标签。
    if text.contains(['&', '!']) {
        return Err(Failure::OUTPUT);
    }
    let Value::Mapping(mut doc) = serde_yaml::from_str(text).map_err(|_| Failure::OUTPUT)? else {
        return Err(Failure::OUTPUT);
    };
    let proxies = doc.remove("proxies").ok_or(Failure::OUTPUT)?;
    let nodes = proxies.as_sequence().ok_or(Failure::OUTPUT)?;
    if !(1..=3000).contains(&nodes.len())
        || !nodes.iter().all(Value::is_mapping)
        || doc.contains_key("Proxy")
    {
        return Err(Failure::OUTPUT);
    }
    let mut safe = Mapping::new();
    if let Some(snapshot) = rule {
        snapshot.validate()?;
        let rules = &snapshot.rules;
        if doc.contains_key("Rule") || doc.contains_key("Proxy Group") {
            return Err(Failure::OUTPUT);
        }
        let groups = sequence(&doc, "proxy-groups")?;
        if groups.len() != rules.groups.len() {
            return Err(Failure::OUTPUT);
        }
        let mut targets = HashSet::from(["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"]);
        for group in &rules.groups {
            if !targets.insert(group.name.as_str()) {
                return Err(unsupported());
            }
        }
        let mut names = Vec::with_capacity(nodes.len());
        for node in nodes {
            let name = node
                .get("name")
                .and_then(Value::as_str)
                .ok_or(Failure::OUTPUT)?;
            if name.is_empty()
                || name.len() > 96
                || !name.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_' | b'.' | b':')
                })
                || !targets.insert(name)
            {
                return Err(Failure::OUTPUT);
            }
            names.push(name);
        }
        if let Some(base) = &rules.base {
            safe = serde_yaml::from_str(&base.render()?).map_err(|_| unsupported())?;
            for key in [
                "Proxy",
                "Proxy Group",
                "Rule",
                "proxies",
                "proxy-groups",
                "rules",
            ] {
                safe.remove(key);
            }
        }
        let mut budget = 64 * 1024 * 1024;
        let mut rebuilt = Vec::new();
        for (group, actual) in rules.groups.iter().zip(groups) {
            rebuilt.push(check_group(
                group,
                Some(actual),
                &names,
                &targets,
                &mut budget,
            )?);
        }
        let entries = render_rules(rules, Some(sequence(&doc, "rules")?), &targets)?;
        safe.insert("proxy-groups".into(), Value::Sequence(rebuilt));
        safe.insert("rules".into(), Value::Sequence(entries));
    }
    safe.insert("proxies".into(), proxies);
    let result = serde_yaml::to_string(&safe)
        .map_err(|_| Failure::OUTPUT)?
        .into_bytes();
    if result.len() > LIMIT {
        return Err(Failure::LARGE);
    }
    Ok(result)
}

fn sequence<'a>(doc: &'a Mapping, key: &str) -> Result<&'a [Value], Failure> {
    match doc.get(key) {
        None => Ok(&[]),
        Some(Value::Sequence(items)) => Ok(items),
        _ => Err(Failure::OUTPUT),
    }
}

pub(super) fn check_group(
    group: &Group,
    actual: Option<&Value>,
    names: &[&str],
    targets: &HashSet<&str>,
    budget: &mut usize,
) -> Result<Value, Failure> {
    let mut expected = Mapping::new();
    expected.insert("name".into(), group.name.as_str().into());
    let kind = group
        .test
        .as_ref()
        .map_or("select", |test| test.kind.as_str());
    expected.insert("type".into(), kind.into());
    if let Some(test) = &group.test {
        expected.insert("url".into(), PROBES[test.probe].into());
        for (key, field) in ["interval", "timeout", "tolerance"]
            .into_iter()
            .zip(test.timing.split(','))
        {
            if field.is_empty() {
                continue;
            }
            let value = field.parse::<u32>().map_err(|_| unsupported())?;
            expected.insert(key.into(), value.into());
        }
    }
    let mut seen = HashSet::new();
    let mut members = Vec::new();
    for selector in &group.members {
        if let Some(reference) = selector.strip_prefix("[]") {
            if reference == group.name || !targets.contains(reference) {
                return Err(unsupported());
            }
            if seen.insert(reference) {
                members.push(Value::from(reference));
            }
        } else {
            let pattern = if selector == ".*" {
                None
            } else {
                Some(Pattern::parse(selector).ok_or_else(unsupported)?)
            };
            *budget = budget.checked_sub(names.len()).ok_or(Failure::LARGE)?;
            for &name in names {
                if let Some(pattern) = &pattern
                    && !pattern.matches(name, budget)?
                {
                    continue;
                }
                if seen.insert(name) {
                    members.push(Value::from(name));
                }
            }
        }
    }
    expected.insert("proxies".into(), Value::Sequence(members));
    // 不接受 use、filter、icon、include-all、脚本等额外属性。部分转换器会省略
    // timeout/tolerance；缺值只从快照补齐，已有值必须相同。
    let Some(actual) = actual else {
        return Ok(Value::Mapping(expected));
    };
    let actual = actual.as_mapping().ok_or(Failure::OUTPUT)?;
    if actual
        .iter()
        .any(|(key, value)| expected.get(key) != Some(value))
        || expected.keys().any(|key| {
            !actual.contains_key(key) && !matches!(key.as_str(), Some("timeout" | "tolerance"))
        })
    {
        return Err(Failure::OUTPUT);
    }
    Ok(Value::Mapping(expected))
}

pub(super) fn render_rules(
    rules: &Rules,
    actual: Option<&[Value]>,
    targets: &HashSet<&str>,
) -> Result<Vec<Value>, Failure> {
    if rules.generate == Some(false) && !rules.entries.is_empty() {
        return Err(unsupported());
    }
    let mut result = Vec::new();
    for entry in &rules.entries {
        let (target, text) = match entry {
            Entry::Inline { target, rule } => (target, rule),
            Entry::List { target, index } => (target, &rules.lists[*index]),
        };
        if !targets.contains(target.as_str()) {
            return Err(unsupported());
        }
        for line in text.split_terminator('\n') {
            let expected = if matches!(line, "FINAL" | "MATCH") {
                format!("MATCH,{target}")
            } else if let Some(prefix) = line
                .strip_suffix(",no-resolve")
                .filter(|prefix| prefix.contains(','))
            {
                format!("{prefix},{target},no-resolve")
            } else {
                format!("{line},{target}")
            };
            if let Some(actual) = actual {
                let returned = actual
                    .get(result.len())
                    .and_then(Value::as_str)
                    .ok_or(Failure::OUTPUT)?;
                if returned != expected
                    && !matches!(returned.strip_prefix("FINAL,"), Some(t) if t == target && matches!(line, "FINAL" | "MATCH"))
                {
                    return Err(Failure::OUTPUT);
                }
            }
            result.push(Value::String(expected));
        }
    }
    if actual.is_some_and(|a| result.len() != a.len()) {
        return Err(Failure::OUTPUT);
    }
    Ok(result)
}

/// A converter sees aliases, never the original names used by local name filters.
/// Send a neutral wildcard instead, then replay the approved selectors on restored names.
impl RuleSnapshot {
    pub fn for_masked_names(&self) -> Result<Self, Failure> {
        let mut wire = self.clone();
        for group in &mut wire.rules.groups {
            let mut wildcard = false;
            group.members.retain_mut(|selector| {
                if selector.starts_with("[]") {
                    return true;
                }
                if wildcard {
                    return false;
                }
                wildcard = true;
                *selector = ".*".to_owned();
                true
            });
        }
        wire.sha256 = wire.rules.digest()?;
        wire.validate()?;
        Ok(wire)
    }
}

pub fn restore_groups(
    body: &[u8],
    snapshot: Option<&RuleSnapshot>,
    emoji: bool,
) -> Result<Vec<u8>, Failure> {
    let mut doc: Value = serde_yaml::from_slice(body).map_err(|_| Failure::OUTPUT)?;
    let nodes = doc
        .get_mut("proxies")
        .and_then(Value::as_sequence_mut)
        .ok_or(Failure::OUTPUT)?;
    let mut names = Vec::with_capacity(nodes.len());
    for node in nodes {
        let mut name = node
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
            .ok_or(Failure::OUTPUT)?
            .to_owned();
        if emoji
            && crate::regions::leading_flag(&name).is_none()
            && let Some(found) = crate::regions::classify_name(&name)
        {
            name = format!("{} {name}", found.region.flag);
            node["name"] = name.clone().into();
        }
        names.push(name);
    }
    let names = names.iter().map(String::as_str).collect::<Vec<_>>();
    let mut targets = HashSet::from(["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"]);
    if names.iter().any(|name| !targets.insert(*name)) {
        return Err(Failure::OUTPUT);
    }
    if let Some(snapshot) = snapshot {
        for group in &snapshot.rules.groups {
            if !targets.insert(&group.name) {
                return Err(Failure::OUTPUT);
            }
        }
        let mut budget = 64 * 1024 * 1024;
        let groups = snapshot
            .rules
            .groups
            .iter()
            .map(|g| check_group(g, None, &names, &targets, &mut budget))
            .collect::<Result<Vec<_>, _>>()?;
        doc["proxy-groups"] = Value::Sequence(groups);
    }
    serde_yaml::to_string(&doc)
        .map(String::into_bytes)
        .map_err(|_| Failure::OUTPUT)
}
