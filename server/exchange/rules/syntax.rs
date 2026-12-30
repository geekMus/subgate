//! 不将任意 INI 字符串、脚本选择器或自定义测速地址交给转换器。
use serde::{Deserialize, Serialize};

use super::{Failure, rule_center, unsupported};

fn literal(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, ' ' | '.' | '_' | '-' | '+')
        || (!c.is_ascii() && !c.is_control() && !c.is_whitespace())
}

pub(super) fn valid_label(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && s.chars().count() <= 80
        && s.chars().all(|c| literal(c) || matches!(c, '(' | ')'))
}

// 与输出核对共用同一个受限语法，避免两套选择器接受不同的表达式。
fn valid_member(member: &str) -> bool {
    if let Some(name) = member.strip_prefix("[]") {
        return valid_label(name);
    }
    member == ".*" || Pattern::parse(member).is_some()
}

pub(super) struct Pattern<'a> {
    alternatives: &'a str,
    start: bool,
    end: bool,
    insensitive: bool,
}

impl<'a> Pattern<'a> {
    pub(super) fn parse(raw: &'a str) -> Option<Self> {
        let insensitive = raw.starts_with("(?i)");
        let raw = raw.strip_prefix("(?i)").unwrap_or(raw);
        let start = raw.starts_with('^');
        let end = raw.ends_with('$');
        let raw = raw.strip_prefix('^').unwrap_or(raw);
        let raw = raw.strip_suffix('$').unwrap_or(raw);
        let start = start && !raw.starts_with(".*");
        let end = end && !raw.ends_with(".*");
        let raw = raw.strip_prefix(".*").unwrap_or(raw);
        let raw = raw.strip_suffix(".*").unwrap_or(raw);
        let alternatives = if let Some(group) = raw.strip_prefix('(') {
            group.strip_suffix(')')?
        } else {
            // ^A|B$ 与 ^(A|B)$ 语义不同，前者不在子集中。
            if (start || end) && raw.contains('|') {
                return None;
            }
            raw
        };
        alternatives
            .split('|')
            .all(|s| !s.is_empty() && s.chars().all(|c| literal(c) && c != '+'))
            .then_some(Self {
                alternatives,
                start,
                end,
                insensitive,
            })
    }

    // 原生交换的假节点名只含 ASCII；点号按一个字符匹配，不调用任意正则引擎。
    pub(super) fn matches(&self, name: &str, budget: &mut usize) -> Result<bool, Failure> {
        *budget = budget
            .checked_sub(self.alternatives.len() * name.len())
            .ok_or(Failure::LARGE)?;
        Ok(self.alternatives.split('|').any(|word| {
            if !word.is_ascii() || word.len() > name.len() {
                return false;
            }
            name.as_bytes()
                .windows(word.len())
                .enumerate()
                .any(|(i, part)| {
                    (!self.start || i == 0)
                        && (!self.end || i + word.len() == name.len())
                        && word.as_bytes().iter().zip(part).all(|(&a, &b)| {
                            a == b'.' || a == b || (self.insensitive && a.eq_ignore_ascii_case(&b))
                        })
                })
        }))
    }
}

pub(super) fn valid_rule(line: &str) -> bool {
    if line.len() > rule_center::MAX_INLINE_RULE_CHARS * 4 || line.chars().any(char::is_control) {
        return false;
    }
    if matches!(line, "FINAL" | "MATCH") {
        return true;
    }
    let mut parts = line.split(',');
    let Some(kind) = parts.next() else {
        return false;
    };
    let Some(payload) = parts.next() else {
        return false;
    };
    if payload.is_empty()
        || payload != payload.trim()
        || !matches!(parts.next(), None | Some("no-resolve"))
        || parts.next().is_some()
    {
        return false;
    }
    match kind {
        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" | "PROCESS-NAME"
        | "USER-AGENT" => payload.split("%20").all(|part| {
            part.chars()
                .all(|c| literal(c) || matches!(c, '*' | '?' | '(' | ')' | '&' | '@'))
        }),
        "IP-CIDR" | "IP-CIDR6" | "IP6-CIDR" | "SRC-IP-CIDR" => {
            payload.parse::<ipnet::IpNet>().is_ok()
        }
        "SRC-IP" => payload.parse::<std::net::IpAddr>().is_ok(),
        "GEOIP" | "GEOSITE" | "SRC-GEOIP" => {
            payload.len() <= 64
                && payload
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        }
        "DST-PORT" | "SRC-PORT" | "IN-PORT" => payload.split('/').all(|s| {
            let port = |s: &str| s.parse::<u16>().is_ok_and(|p| p > 0);
            s.split_once('-')
                .map_or_else(|| port(s), |(a, b)| port(a) && port(b))
        }),
        "IP-ASN" => payload
            .strip_prefix("AS")
            .unwrap_or(payload)
            .parse::<u32>()
            .is_ok(),
        "NETWORK" => matches!(payload, "tcp" | "udp" | "TCP" | "UDP"),
        _ => false,
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    pub(super) name: String,
    pub(super) members: Vec<String>,
    pub(super) test: Option<Test>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Test {
    pub(super) kind: String,
    pub(super) probe: usize,
    pub(super) timing: String,
}

// 仅为客户端测速生成的公开常量，不允许快照提供 URL。
pub(super) const PROBES: [&str; 5] = [
    "http://www.gstatic.com/generate_204",
    "https://www.gstatic.com/generate_204",
    "http://www.google.com/generate_204",
    "https://www.google.com/generate_204",
    "https://cp.cloudflare.com/generate_204",
];

impl Group {
    pub(super) fn parse(value: &str) -> Result<Self, Failure> {
        if value.len() > rule_center::MAX_RULE_GROUP_RAW_CHARS * 4 {
            return Err(Failure::LARGE);
        }
        let mut parts = value.split('`');
        let name = parts.next().ok_or_else(unsupported)?.to_owned();
        let kind = parts.next().ok_or_else(unsupported)?;
        let test = if kind == "select" {
            None
        } else {
            let timing = parts.next_back().ok_or_else(unsupported)?.to_owned();
            let probe_url = parts.next_back().ok_or_else(unsupported)?;
            let probe = PROBES
                .iter()
                .position(|url| *url == probe_url)
                .ok_or_else(unsupported)?;
            Some(Test {
                kind: kind.to_owned(),
                probe,
                timing,
            })
        };
        Ok(Self {
            name,
            members: parts.map(str::to_owned).collect(),
            test,
        })
    }

    pub(super) fn validate(&self) -> Result<(), Failure> {
        if !valid_label(&self.name)
            || self.members.is_empty()
            || self.members.len() > rule_center::MAX_RULE_GROUPS
            || self
                .members
                .iter()
                .any(|m| m.len() > 1024 || !valid_member(m))
        {
            return Err(unsupported());
        }
        if let Some(test) = &self.test {
            if !matches!(test.kind.as_str(), "url-test" | "fallback" | "load-balance")
                || test.probe >= PROBES.len()
                || test.timing.len() > 32
            {
                return Err(unsupported());
            }
            let mut fields = test.timing.split(',');
            if !fields
                .next()
                .and_then(|v| v.parse::<i32>().ok())
                .is_some_and(|v| v > 0)
                || fields.enumerate().any(|(i, v)| {
                    i > 1 || (!v.is_empty() && !v.parse::<i32>().is_ok_and(|n| n >= 0))
                })
            {
                return Err(unsupported());
            }
        }
        if self.render().chars().count() > rule_center::MAX_RULE_GROUP_RAW_CHARS {
            return Err(Failure::LARGE);
        }
        Ok(())
    }

    pub(super) fn render(&self) -> String {
        let name = &self.name;
        let members = self.members.join("`");
        match &self.test {
            Some(test) => format!(
                "{name}`{}`{members}`{}`{}",
                test.kind, PROBES[test.probe], test.timing
            ),
            None => format!("{name}`select`{members}"),
        }
    }
}
