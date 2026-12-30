//! 本地 INI 系列输出。节点、组和规则都可能包含来自订阅的文本；不拼接原始
//! 配置行，不使用外部模块/脚本。任一字段无法表达时放弃整个结果。
mod policy;
mod proxies;
#[cfg(test)]
mod tests;

use crate::{aggregation::encode_base64_standard, exchange::Failure};
use serde_yaml::{Mapping, Value};
use std::{collections::HashSet, net::IpAddr};

const UNSUPPORTED: Failure = Failure::UNSUPPORTED;
type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Client {
    Surge(u8),
    Surfboard,
    Loon,
    QuanX,
    Quan,
    Mellow,
}
use Client::*;

fn require(ok: bool) -> Result<()> {
    ok.then_some(()).ok_or(UNSUPPORTED)
}

// 这些客户端的转义规则并不通用，尤其是逗号、行注释、引号与续行。
fn atom(s: &str) -> Result<&str> {
    require(
        !s.is_empty()
            && s.trim() == s
            && !s.contains([
                ',', ';', '#', '"', '\\', '\'', '\u{2028}', '\u{2029}', '\u{feff}',
            ])
            && !s.contains("//")
            && !s.chars().any(char::is_control),
    )?;
    Ok(s)
}

fn host(s: &str) -> Result<&str> {
    require(
        s.parse::<IpAddr>().is_ok()
            || (s.len() <= 253
                && s.split('.').all(|part| {
                    (1..=63).contains(&part.len())
                        && !part.starts_with('-')
                        && !part.ends_with('-')
                        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })),
    )?;
    Ok(s)
}

fn http_url(value: &str, https_only: bool) -> Result<&str> {
    let url = url::Url::parse(value).map_err(|_| UNSUPPORTED)?;
    require(
        (url.scheme() == "https" || (!https_only && url.scheme() == "http"))
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && !value.chars().any(char::is_whitespace),
    )?;
    atom(value.split_once("://").ok_or(UNSUPPORTED)?.1)?;
    require(value.starts_with("https://") || value.starts_with("http://"))?;
    Ok(value)
}

// 只消费已映射的属性，结束时检查剩余字段。未知协议扩展不能静默降级。
struct Fields(Mapping);
impl Fields {
    fn new(value: &Value) -> Result<Self> {
        Ok(Self(value.as_mapping().ok_or(UNSUPPORTED)?.clone()))
    }
    fn take(&mut self, key: &str) -> Option<Value> {
        self.0.remove(key)
    }
    fn optional(&mut self, key: &str) -> Result<Option<String>> {
        self.take(key)
            .map(|v| match v {
                Value::String(s) => {
                    atom(&s)?;
                    Ok(s)
                }
                _ => Err(UNSUPPORTED),
            })
            .transpose()
    }
    fn text(&mut self, key: &str) -> Result<String> {
        self.optional(key)?.ok_or(UNSUPPORTED)
    }
    fn boolean(&mut self, key: &str) -> Result<Option<bool>> {
        self.take(key)
            .map(|v| v.as_bool().ok_or(UNSUPPORTED))
            .transpose()
    }
    fn number(&mut self, key: &str) -> Result<Option<u32>> {
        self.take(key)
            .map(|v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(UNSUPPORTED)
            })
            .transpose()
    }
    fn end(self) -> Result<()> {
        require(self.0.is_empty())
    }
}

fn items<'a>(doc: &'a Value, key: &str) -> Result<&'a [Value]> {
    match doc.get(key) {
        None => Ok(&[]),
        Some(Value::Sequence(list)) => Ok(list),
        _ => Err(UNSUPPORTED),
    }
}

fn name(entry: &Value) -> Result<&str> {
    let s = atom(
        entry
            .get("name")
            .and_then(Value::as_str)
            .ok_or(UNSUPPORTED)?,
    )?;
    require(
        !s.contains('=')
            && !s.starts_with('[')
            && !matches!(
                s.to_ascii_uppercase().as_str(),
                "DIRECT"
                    | "REJECT"
                    | "REJECT-DROP"
                    | "REJECT-TINYGIF"
                    | "REJECT-NO-DROP"
                    | "PASS"
                    | "COMPATIBLE"
            ),
    )?;
    Ok(s)
}

pub(super) fn render(
    target: &str,
    version: Option<&str>,
    doc: &Value,
    query: &str,
) -> Result<String> {
    let client = match (target, version) {
        ("surge", None) => Surge(3), // 与托管转换器的默认 ver 一致
        ("surge", Some(v @ ("2" | "3" | "4" | "5" | "6"))) => Surge(v.as_bytes()[0] - b'0'),
        ("surfboard", None) => Surfboard,
        ("loon", None) => Loon,
        ("quanx", None) => QuanX,
        ("quan", None) => Quan,
        ("mellow", None) => Mellow,
        _ => return Err(Failure::TARGET),
    };
    // dev_id 用于远程脚本改写，并不是 [general] 的可输出字段。
    require(!super::param(query, "dev_id").is_some_and(|v| !v.is_empty()))?;
    let list = super::flag(query, "list");
    let doh = super::flag(query, "surge.doh");
    require(!doh || matches!(client, Surge(4..)))?;
    require(doc.as_mapping().ok_or(UNSUPPORTED)?.keys().all(|k| {
        matches!(
            k.as_str(),
            Some("proxies" | "proxy-groups" | "rules" | "dns")
        )
    }))?;
    let nodes = items(doc, "proxies")?;
    let groups = items(doc, "proxy-groups")?;
    let rules = items(doc, "rules")?;
    require(!nodes.is_empty())?;
    if list {
        require(
            !doh && groups.is_empty()
                && rules.is_empty()
                && doc.get("dns").is_none()
                && client != Mellow,
        )?;
    }
    let mut seen = HashSet::new();
    let mut names = HashSet::new();
    for entry in nodes.iter().chain(groups) {
        let label = name(entry)?;
        require(seen.insert(label.to_lowercase()))?;
        require(!matches!(client, Quan | Mellow) || !label.contains(':'))?;
        names.insert(label);
    }
    let mut lines = Vec::with_capacity(nodes.len());
    for node in nodes {
        lines.push(proxies::render(client, node, list)?);
    }
    if list {
        let text = lines.join("\n");
        return Ok(if client == Quan {
            encode_base64_standard(text.as_bytes())
        } else {
            text
        });
    }
    let (node_section, group_section, rule_section) = match client {
        QuanX => ("server_local", "policy", "filter_local"),
        Quan => ("SERVER", "POLICY", "TCP"),
        Mellow => ("Endpoint", "EndpointGroup", "RoutingRule"),
        _ => ("Proxy", "Proxy Group", "Rule"),
    };
    let mut out = policy::settings(client, doc.get("dns"), doh, groups)?;
    out.push_str(&format!("[{node_section}]\n{}\n", lines.join("\n")));
    if client == Mellow && (!rules.is_empty() || !groups.is_empty()) {
        out.push_str(
            "DIRECT, builtin, freedom, domainStrategy=UseIP\nREJECT, builtin, blackhole\n",
        );
    }
    if !groups.is_empty() {
        out.push_str(&format!("\n[{group_section}]\n"));
        policy::groups(client, groups, &names, &mut out)?;
    }
    if !rules.is_empty() {
        out.push_str(&format!("\n[{rule_section}]\n"));
        for rule in rules {
            out.push_str(&policy::rule(
                client,
                rule.as_str().ok_or(UNSUPPORTED)?,
                &names,
            )?);
            out.push('\n');
        }
    }
    Ok(out)
}
