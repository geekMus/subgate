//! V2 only sends anonymous, ordered node identities. Source labels, filters and
//! final display names never leave A. The transport must validate the wire body
//! before sending it; richer local snapshots need not fit the wire schema.
use super::*;
use crate::exchange::Failure;
use regex::{Regex, RegexBuilder};

mod input;
#[cfg(test)]
mod tests;

const MAX_NAME: usize = 1024;
const MAX_LABEL: usize = 256;
const INVALID_FILTER: &str = "节点筛选或重命名规则无效";
const INVALID_NODE: &str = "订阅包含不支持的节点格式";
const TOO_LARGE: &str = "订阅节点过多或体积过大";

pub fn validate_v2_options(query_raw: &str) -> Result<(), Failure> {
    Options::parse(query_raw)
        .map(|_| ())
        .map_err(|_| Failure::new(400, "invalid_filter", false))
}

#[cfg(test)]
pub async fn prepare_v2_snapshot(
    state: &AppState,
    query_raw: &str,
    headers: &HeaderMap,
    short_code: Option<&str>,
    aggregate: Option<&[u8]>,
) -> Result<MaskedRequest, MaskedRequestError> {
    prepare_snapshot_with_sources(state, query_raw, headers, short_code, aggregate, None).await
}

pub(crate) async fn prepare_snapshot_with_sources(
    state: &AppState,
    query_raw: &str,
    headers: &HeaderMap,
    short_code: Option<&str>,
    aggregate: Option<&[u8]>,
    sources: Option<&Sources>,
) -> Result<MaskedRequest, MaskedRequestError> {
    let options = Options::parse(query_raw).map_err(MaskedRequestError::bad_request)?;
    prepare_sources(
        state, query_raw, headers, short_code, aggregate, options, sources,
    )
    .await
}

impl MaskedRequest {
    /// Restore only A's own canonical snapshots, never bytes chosen by a peer.
    pub fn restored_nodes(&mut self) -> Result<YamlValue, String> {
        self.service.tracker.stage(
            self.task_id,
            "restore",
            "还原真实节点",
            90,
            Some("正在按目标格式还原响应".into()),
        );
        let restorer = &self.restorer;
        let mut nodes = Vec::new();
        let mut total = 0usize;
        for (_, source) in &self.sources {
            let restored = restorer.restore_text_body(source)?;
            total = total.saturating_add(restored.len());
            if total > MAX_TOTAL_FAKE_BYTES {
                return Err(TOO_LARGE.into());
            }
            let mut doc: YamlValue = serde_yaml::from_slice(&restored).map_err(|_| INVALID_NODE)?;
            nodes.append(doc["proxies"].as_sequence_mut().ok_or(INVALID_NODE)?);
        }
        if nodes.is_empty() || nodes.len() != self.source_labels.len() {
            return Err(INVALID_NODE.into());
        }
        self.service
            .tracker
            .apply_restore_report(self.task_id, &restorer.report());
        let mut doc = YamlMapping::new();
        doc.insert("proxies".into(), YamlValue::Sequence(nodes));
        Ok(YamlValue::Mapping(doc))
    }

    /// One local source label per v2 proxy, in final snapshot order.
    pub fn source_labels(&self) -> Vec<String> {
        self.source_labels.clone()
    }
}

#[derive(Default)]
pub(super) struct Options {
    include: Option<Regex>,
    exclude: Option<Regex>,
    rename: Vec<(Regex, String)>,
    group: String,
    target: String,
    version: Option<u8>,
    sort: bool,
    emoji: bool,
    append_type: bool,
    fdn: bool,
    udp: Option<bool>,
    xudp: Option<bool>,
    tfo: Option<bool>,
    scv: Option<bool>,
    tls13: Option<bool>,
}

fn compile(pattern: &str) -> Result<Regex, &'static str> {
    if pattern.is_empty() || pattern.len() > 512 {
        return Err(INVALID_FILTER);
    }
    RegexBuilder::new(pattern)
        .size_limit(256 * 1024)
        .dfa_size_limit(256 * 1024)
        .nest_limit(32)
        .build()
        .map_err(|_| INVALID_FILTER)
}

// Rust regex otherwise silently replaces a missing capture with an empty
// string. Accept both $1 / ${name} and the common \\1 spelling.
fn replacement(pattern: &Regex, raw: &str) -> Result<String, &'static str> {
    static REFERENCE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"\\([0-9]+)|\$(\$|\{[^}]*\}|\{|[0-9]+|[A-Za-z_][A-Za-z_0-9]*)").unwrap()
    });
    let mut out = String::new();
    let mut last = 0;
    for caps in REFERENCE.captures_iter(raw) {
        let m = caps.get(0).ok_or(INVALID_FILTER)?;
        out.push_str(&raw[last..m.start()]);
        let field = caps
            .get(1)
            .or_else(|| caps.get(2))
            .ok_or(INVALID_FILTER)?
            .as_str();
        if field == "$" {
            out.push_str("$$");
        } else {
            let key = field
                .strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
                .unwrap_or(field);
            if !key
                .parse::<usize>()
                .is_ok_and(|i| i < pattern.captures_len())
                && !pattern.capture_names().flatten().any(|name| name == key)
            {
                return Err(INVALID_FILTER);
            }
            out.push_str(&format!("${{{key}}}"));
        }
        last = m.end();
    }
    out.push_str(&raw[last..]);
    Ok(out)
}

// Expand one match at a time: replace_all could allocate the entire expanded
// output before a size check, especially for repeated zero-width matches.
fn rename(name: &str, pattern: &Regex, replacement: &str) -> Result<String, &'static str> {
    let mut output = String::new();
    let mut last = 0;
    for (i, captures) in pattern.captures_iter(name).enumerate() {
        if i >= 128 {
            return Err(INVALID_FILTER);
        }
        let m = captures.get(0).ok_or(INVALID_FILTER)?;
        output.push_str(&name[last..m.start()]);
        captures.expand(replacement, &mut output);
        if output.len() > MAX_NAME {
            return Err(INVALID_FILTER);
        }
        last = m.end();
    }
    output.push_str(&name[last..]);
    if output.len() > MAX_NAME {
        return Err(INVALID_FILTER);
    }
    Ok(output)
}

impl Options {
    fn parse(query: &str) -> Result<Self, &'static str> {
        let mut opts = Self::default();
        let mut seen = HashSet::new();
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            let key = key.to_ascii_lowercase();
            if matches!(key.as_str(), "include" | "exclude" | "rename" | "group") {
                if !seen.insert(key.clone())
                    || value.len() > 4096
                    || value.contains(char::is_control)
                {
                    return Err(INVALID_FILTER);
                }
                if value.is_empty() {
                    continue;
                }
            }
            let flag = || parse_flag(&value).ok_or(INVALID_FILTER);
            match key.as_str() {
                "include" => opts.include = Some(compile(&value)?),
                "exclude" => opts.exclude = Some(compile(&value)?),
                "rename" => {
                    for rule in value.split('`') {
                        let (pattern, raw) = rule.split_once('@').ok_or(INVALID_FILTER)?;
                        if opts.rename.len() >= 16 || raw.len() > 256 {
                            return Err(INVALID_FILTER);
                        }
                        let re = compile(pattern)?;
                        let template = replacement(&re, raw)?;
                        opts.rename.push((re, template));
                    }
                }
                "group" if value.len() > MAX_LABEL => return Err(INVALID_FILTER),
                "group" => opts.group = value.trim().to_string(),
                "target" => opts.target = value.trim().to_ascii_lowercase(),
                "ver" => opts.version = value.parse().ok(),
                "sort" => opts.sort = flag()?,
                "emoji" => opts.emoji = flag()?,
                "append_type" => opts.append_type = flag()?,
                "fdn" => opts.fdn = flag()?,
                "udp" => opts.udp = Some(flag()?),
                "xudp" => opts.xudp = Some(flag()?),
                "tfo" => opts.tfo = Some(flag()?),
                "scv" => opts.scv = Some(flag()?),
                "tls13" => opts.tls13 = Some(flag()?),
                _ => {}
            }
        }
        Ok(opts)
    }

    fn accepts(&self, name: &str, label: &str) -> bool {
        let matches = |re: &Regex| re.is_match(name) || (!label.is_empty() && re.is_match(label));
        self.include.as_ref().is_none_or(matches) && !self.exclude.as_ref().is_some_and(matches)
    }

    fn decorate(&self, name: &str, kind: &str) -> Result<String, &'static str> {
        let mut name = name.to_owned();
        for (pattern, replacement) in &self.rename {
            name = rename(&name, pattern, replacement)?;
        }
        if name.trim().is_empty() || name.contains(char::is_control) {
            return Err(INVALID_FILTER);
        }
        if self.emoji
            && crate::regions::leading_flag(&name).is_none()
            && let Some(found) = crate::regions::classify_name(&name)
        {
            name = format!("{} {name}", found.region.flag);
        }
        if self.append_type {
            name.push_str(&format!(" [{}]", kind.to_ascii_uppercase()));
        }
        Ok(name)
    }

    fn flags(&self, node: &mut YamlMapping, kind: &str) {
        for (field, flag) in [("udp", self.udp), ("tfo", self.tfo)] {
            if let Some(flag) = flag {
                yaml_insert_bool(node, field, flag);
            }
        }
        if self.tfo.is_some() {
            node.remove("fast-open");
        }
        if matches!(kind, "vmess" | "vless") {
            match self.xudp {
                Some(true) => yaml_insert_str(node, "packet-encoding", "xudp"),
                Some(false)
                    if node.get("packet-encoding").and_then(YamlValue::as_str) == Some("xudp") =>
                {
                    node.remove("packet-encoding");
                }
                _ => {}
            }
        }
        if matches!(
            kind,
            "trojan" | "anytls" | "hysteria" | "hysteria2" | "tuic"
        ) || node.get("tls").and_then(YamlValue::as_bool) == Some(true)
        {
            for (field, flag) in [("skip-cert-verify", self.scv), ("tls13", self.tls13)] {
                if let Some(flag) = flag {
                    yaml_insert_bool(node, field, flag);
                }
            }
        }
    }

    pub(super) fn process(
        &self,
        specs: &[SourceSpec],
        sources: Vec<Vec<YamlValue>>,
        ctx: &mut Sanitizer,
        headers: &HeaderMap,
    ) -> Result<(Vec<YamlValue>, Vec<String>), &'static str> {
        let target = if self.target == "auto" {
            let ua = headers
                .get("user-agent")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            crate::parser::resolve_auto_target(ua).target
        } else {
            &self.target
        };
        let mut selected = Vec::new();
        for (spec, nodes) in specs.iter().zip(sources) {
            let tag = spec
                .tag_prefix
                .strip_prefix("tag:")
                .and_then(|s| s.strip_suffix(','))
                .map(str::trim)
                .filter(|s| !s.is_empty());
            for mut node in nodes {
                let fields = node.as_mapping_mut().ok_or(INVALID_NODE)?;
                let group = fields.remove("group");
                let label = tag
                    .or_else(|| group.as_ref().and_then(YamlValue::as_str))
                    .unwrap_or(&self.group);
                if label.len() > MAX_LABEL || label.contains(char::is_control) {
                    return Err(INVALID_NODE);
                }
                let alias = fields
                    .get("name")
                    .and_then(YamlValue::as_str)
                    .ok_or(INVALID_NODE)?;
                let name = ctx.map.strings.get(alias).ok_or(INVALID_NODE)?;
                if name.len() > MAX_NAME || name.contains(char::is_control) {
                    return Err(INVALID_NODE);
                }
                if !self.accepts(name, label) {
                    continue;
                }
                let kind = fields
                    .get("type")
                    .and_then(YamlValue::as_str)
                    .ok_or(INVALID_NODE)?
                    .to_ascii_lowercase();
                if self.fdn && !supported(target, self.version.unwrap_or(3), &kind) {
                    continue;
                }
                let name = self.decorate(name, &kind)?;
                self.flags(fields, &kind);
                selected.push((name, node, label.to_owned()));
            }
        }
        if selected.is_empty() {
            return Err("未解析到可脱敏的节点");
        }
        if self.sort {
            selected.sort_by(|a, b| a.0.cmp(&b.0));
        }
        let mut used = HashSet::from([
            "direct".to_string(),
            "reject".into(),
            "reject-drop".into(),
            "global".into(),
            "pass".into(),
        ]);
        let mut next = HashMap::new();
        let mut nodes = Vec::with_capacity(selected.len());
        let mut labels = Vec::with_capacity(selected.len());
        for (base, node, label) in selected {
            let mut name = base.clone();
            let index = next.entry(base.to_lowercase()).or_insert(2usize);
            while !used.insert(name.to_lowercase()) {
                name = format!("{base} {index}");
                *index += 1;
            }
            let alias = node["name"].as_str().ok_or(INVALID_NODE)?;
            *ctx.map.strings.get_mut(alias).ok_or(INVALID_NODE)? = name;
            labels.push(label);
            nodes.push(node);
        }
        Ok((nodes, labels))
    }
}

// Protocol-level filtering only. Renderers still reject unrepresentable
// per-node options rather than silently dropping a connection setting.
fn supported(target: &str, version: u8, kind: &str) -> bool {
    let standard = matches!(kind, "http" | "socks5");
    let common = standard || matches!(kind, "ss" | "vmess" | "trojan");
    match target {
        "ss" | "sssub" | "ssd" => kind == "ss",
        "v2ray" => kind == "vmess",
        "ssr" | "trojan" => kind == target,
        "surge" => {
            standard
                || (version >= 3 && kind == "ss")
                || (version >= 4 && common)
                || (version >= 5 && matches!(kind, "hysteria2" | "tuic" | "anytls"))
        }
        "surfboard" => common,
        "quan" => standard || matches!(kind, "ss" | "vmess"),
        "mellow" => standard || kind == "ss",
        "quanx" | "loon" => common || kind == "vless",
        "singbox" | "mixed" | "uri" => {
            common
                || matches!(kind, "vless" | "hysteria" | "hysteria2" | "tuic" | "anytls")
                || (kind == "ssr" && target != "singbox")
        }
        "clash" | "mihomo" | "clashr" => matches!(
            kind,
            "ss" | "ssr"
                | "vmess"
                | "vless"
                | "trojan"
                | "hysteria"
                | "hysteria2"
                | "tuic"
                | "anytls"
                | "socks5"
                | "http"
        ),
        _ => true,
    }
}
