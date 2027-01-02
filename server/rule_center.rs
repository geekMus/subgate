use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::region_policy::{
    NodeRenameStyle, PolicyInspection, RegionPolicyConfig, RulePostprocessProfile,
};
use crate::regions;

pub const RULE_ROUTE_PREFIX: &str = "/__sg/rules/";
pub const RAW_RULE_ROUTE_PREFIX: &str = "/rules/";
#[cfg(test)]
pub const RULE_CANONICAL_ORIGIN: &str = "https://rules.subgate.invalid";
pub const DEFAULT_RULE_GROUP: &str = "内置规则";
pub fn default_rule_id() -> &'static str {
    &crate::project_rules::default_item().id
}

pub fn default_rule_name() -> &'static str {
    &crate::project_rules::default_item().label
}

pub fn default_rule_description() -> &'static str {
    &crate::project_rules::default_item().description
}

/// 历史预设名称与描述，仅用于一次性数据迁移，避免覆盖用户自定义名称。
pub const LEGACY_DEFAULT_RULE_NAMES: &[&str] = &[
    "CM 动态增强规则",
    "Subgate 通用规则",
    "CM_Online_Full_CF",
    "基于 CM_Online_Full_CF 动态增强规则",
];
pub const LEGACY_DEFAULT_RULE_DESCRIPTIONS: &[&str] = &[
    "基于 CM 规则（ACL4SSR Online Full CF）做动态调整的预设规则，可自由修改、删除或随时恢复",
    "项目自带的默认规则，可自由修改或删除",
    "基于 ACL4SSR Online Full CF，覆盖常用服务、国内直连和海外代理分流。",
    "CM_Online_Full_CF（ACL4SSR Online Full CF）静态基座加网关动态调整的预设规则，可自由修改、删除或随时恢复",
];
pub const MAX_DYNAMIC_RULES: usize = 100;
pub const MAX_RULE_NAME_CHARS: usize = 200;
pub const MAX_RULE_DESCRIPTION_CHARS: usize = 240;
// The editor combines up to 500 existing entries and 200 legacy profile lines.
pub const MAX_RULE_ENTRIES: usize = 500 + MAX_EXTRA_RULES;
pub const MAX_RULE_GROUPS: usize = 200;
pub const MAX_RULE_VALUE_CHARS: usize = 2048;
pub const MAX_INLINE_RULE_CHARS: usize = 512;
pub const MAX_RULE_GROUP_RAW_CHARS: usize = 2048;
pub const MAX_RULE_OPTIONS_EXTRA_LINES: usize = 100;
pub const MAX_EXTRA_RULES: usize = 200;
pub const MAX_EXTERNAL_CONTENT_BYTES: usize = 1_048_576;
pub const MAX_SOURCE_BYTES: usize = 2_000_000;
pub const MAX_INSPECTION_ENTRIES: usize = 400;
pub const MAX_EVIDENCE_ITEMS: usize = 12;
pub const MAX_REGION_SPLITS: usize = 40;
pub const MAX_RULE_REVISIONS_PER_RULE: usize = 20;
pub const MAX_RULE_REVISION_BYTES: usize = 512 * 1024;
pub const RULE_EXPORT_FORMAT: &str = "subgate.rule";
pub const RULE_EXPORT_VERSION: u32 = 1;
pub const MAX_RULE_IMPORT_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_RULE_IMPORT_TAGS: usize = 16;
pub const MAX_RULE_IMPORT_TAG_CHARS: usize = 40;

fn default_true() -> bool {
    true
}

fn now_ms_u64() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleSourceInfo {
    pub kind: String,
    pub label: String,
    pub group: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleEntrySpec {
    pub id: String,
    pub target: String,
    pub value: String,
    pub kind: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for RuleEntrySpec {
    fn default() -> Self {
        Self {
            id: String::new(),
            target: String::new(),
            value: String::new(),
            kind: "url".into(),
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleGroupSpec {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub members: Vec<String>,
    #[serde(default)]
    pub test_url: String,
    #[serde(default)]
    pub interval: Option<u32>,
    #[serde(default)]
    pub timeout: Option<u32>,
    #[serde(default)]
    pub tolerance: Option<u32>,
    #[serde(default)]
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleOptionsSpec {
    pub enable_rule_generator: bool,
    pub overwrite_original_rules: bool,
    pub clash_rule_base: String,
    pub extra_lines: Vec<String>,
}

impl Default for RuleOptionsSpec {
    fn default() -> Self {
        Self {
            enable_rule_generator: true,
            overwrite_original_rules: true,
            clash_rule_base: String::new(),
            extra_lines: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleSpec {
    pub entries: Vec<RuleEntrySpec>,
    pub groups: Vec<RuleGroupSpec>,
    pub options: RuleOptionsSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DynamicRule {
    pub id: String,
    pub name: String,
    pub description: String,
    pub status: String,
    pub public_enabled: bool,
    pub source: RuleSourceInfo,
    pub spec: RuleSpec,
    pub profile: RulePostprocessProfile,
    pub created_at: u64,
    pub updated_at: u64,
    pub published_at: Option<u64>,
}

impl Default for DynamicRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            status: "draft".into(),
            public_enabled: false,
            source: RuleSourceInfo::default(),
            spec: RuleSpec::default(),
            profile: RulePostprocessProfile::default(),
            created_at: 0,
            updated_at: 0,
            published_at: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleStats {
    pub entry_count: usize,
    pub enabled_entries: usize,
    pub url_entries: usize,
    pub inline_entries: usize,
    pub group_count: usize,
    pub extra_rules: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleIssue {
    pub severity: String,
    pub code: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleValidation {
    pub ok: bool,
    pub issues: Vec<RuleIssue>,
    pub stats: RuleStats,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewEntry {
    pub id: String,
    pub order: usize,
    pub target: String,
    pub value: String,
    pub kind: String,
    pub enabled: bool,
    #[serde(default)]
    pub rule_type: String,
    pub is_final: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RouteTestResult {
    pub input: String,
    pub matched: bool,
    pub target: Option<String>,
    pub rule: Option<String>,
    pub kind: Option<String>,
    pub entry_id: Option<String>,
    pub skipped_rulesets: usize,
    pub valid_input: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RulePreview {
    pub rendered_ini: String,
    pub entries: Vec<PreviewEntry>,
    pub groups: Vec<RuleGroupSpec>,
    pub extra_rules: Vec<String>,
    pub final_entry: Option<PreviewEntry>,
    pub totals: RuleStats,
    pub dynamic_groups_hint: Vec<String>,
    pub route_test: Option<RouteTestResult>,
    pub validation: RuleValidation,
}

pub fn is_valid_rule_id(raw: &str) -> bool {
    let id = raw.trim();
    !id.is_empty()
        && id.len() <= 48
        && id
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

pub fn dynamic_rule_route_path(id: &str) -> String {
    format!("{RULE_ROUTE_PREFIX}{}.ini", id.trim())
}

#[cfg(test)]
pub fn dynamic_rule_canonical_url(id: &str) -> String {
    format!("{RULE_CANONICAL_ORIGIN}{}", dynamic_rule_route_path(id))
}

pub fn dynamic_rule_public_url(id: &str, settings: &crate::models::RuntimeSettings) -> String {
    let base = settings.public_base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        dynamic_rule_route_path(id)
    } else {
        format!("{base}{}", dynamic_rule_route_path(id))
    }
}

/// Resolve a fetchable dynamic-rule INI URL for the upstream subconverter.
/// Prefer the live request origin over the display-only public URL.
pub fn dynamic_rule_fetch_url(
    id: &str,
    settings: &crate::models::RuntimeSettings,
    request_url: Option<&str>,
) -> String {
    let route = dynamic_rule_route_path(id);
    if let Some(url) = request_url
        && let Some(origin) = crate::proxy::extract_url_origin(url)
    {
        return format!("{origin}{route}");
    }
    let public_base = settings.public_base_url.trim().trim_end_matches('/');
    if !public_base.is_empty() {
        return format!("{public_base}{route}");
    }
    dynamic_rule_route_path(id)
}

fn route_path_of_config_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with('/') {
        return Some(raw.split(['?', '#']).next().unwrap_or(raw).to_string());
    }
    url::Url::parse(raw).ok().map(|parsed| parsed.path().to_string())
}

pub fn dynamic_rule_id_from_route_path(path: &str) -> Option<String> {
    let rest = path.trim().strip_prefix(RULE_ROUTE_PREFIX)?;
    let id = rest.strip_suffix(".ini")?;
    if !is_valid_rule_id(id) || crate::builtin_rules::rule_by_id(id).is_some() {
        return None;
    }
    Some(id.to_string())
}

pub fn dynamic_rule_id_from_config_url(config_url: &str) -> Option<String> {
    let path = route_path_of_config_url(config_url)?;
    dynamic_rule_id_from_route_path(&path)
}

/// Exact IDs take precedence when an installation already used a new package ID.
pub fn library_rule<'a>(settings: &'a RuntimeSettings, id: &str) -> Option<&'a DynamicRule> {
    settings.dynamic_rules.iter().find(|rule| rule.id == id).or_else(|| {
        let canonical = crate::project_rules::canonical_rule_id(id);
        settings.dynamic_rules.iter().find(|rule| rule.id == canonical)
    })
}

static RULE_ID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 项目自带的预设规则（基于 CM 规则静态基座生成），预置到规则库并默认加入规则配置。
/// 它与其他规则完全一致：可编辑、重新发布或删除；删除后不会自动重建，但可手动恢复。
pub fn default_dynamic_rule() -> DynamicRule {
    static TEMPLATE: OnceLock<DynamicRule> = OnceLock::new();
    let template = TEMPLATE.get_or_init(|| {
        let primary = crate::project_rules::default_item();
        let static_ini = crate::project_rules::embedded_content(&primary.file)
            .expect("missing primary routing preset");
        let spec = parse_ini_content(static_ini)
            .and_then(normalize_rule_spec)
            .expect("invalid primary routing preset");
        let profile = crate::region_policy::normalize_rule_postprocess(
            RulePostprocessProfile::default(),
        )
        .unwrap_or_default();
        let default_url = crate::project_rules::default_public_rule_url(&primary.file);
        DynamicRule {
            id: default_rule_id().into(),
            name: default_rule_name().into(),
            description: default_rule_description().into(),
            status: "published".into(),
            public_enabled: false,
            source: RuleSourceInfo {
                kind: "default".into(),
                label: default_rule_name().into(),
                group: DEFAULT_RULE_GROUP.into(),
                url: default_url,
                builtin_id: None,
            },
            spec,
            profile,
            created_at: 0,
            updated_at: 0,
            published_at: None,
        }
    });
    let now = now_ms_u64();
    let mut rule = template.clone();
    rule.created_at = now;
    rule.updated_at = now;
    rule.published_at = Some(now);
    rule
}

pub fn default_dynamic_rules() -> Vec<DynamicRule> {
    vec![default_dynamic_rule()]
}

/// 恢复预设规则：缺失时按内置模板重建，存在时重置为预设内容；
/// 无论哪种情况都确保它重新加入公开规则配置，避免删除后无法找回。
pub fn restore_preset_rule(settings: &mut RuntimeSettings) -> Result<DynamicRule, String> {
    let preset = default_dynamic_rule();
    let rule = match settings
        .dynamic_rules
        .iter()
        .position(|rule| rule.id == default_rule_id())
    {
        Some(index) => {
            let created_at = settings.dynamic_rules[index].created_at;
            let restored = DynamicRule {
                public_enabled: settings.dynamic_rules[index].public_enabled,
                created_at: if created_at == 0 {
                    preset.created_at
                } else {
                    created_at
                },
                ..preset
            };
            settings.dynamic_rules[index] = restored.clone();
            restored
        }
        None => {
            if settings.dynamic_rules.len() >= MAX_DYNAMIC_RULES {
                return Err(format!("规则数量不能超过 {MAX_DYNAMIC_RULES} 条"));
            }
            settings.dynamic_rules.insert(0, preset.clone());
            preset
        }
    };

    let has_public_entry = settings
        .remote_configs
        .iter()
        .any(|item| item.dynamic_rule_id.as_deref() == Some(default_rule_id()));
    if has_public_entry {
        sync_public_entry(settings, &rule, None)?;
    } else {
        settings.remote_configs.insert(
            0,
            crate::models::RemoteConfigItem {
                group: DEFAULT_RULE_GROUP.to_string(),
                label: rule.name.clone(),
                url: dynamic_rule_route_path(default_rule_id()),
                tags: Vec::new(),
                is_default: false,
                builtin_id: None,
                dynamic_rule_id: Some(default_rule_id().to_string()),
            },
        );
    }
    finalize_remote_configs(settings)?;
    Ok(rule)
}

pub fn generate_rule_id(name: &str, existing: &HashSet<String>) -> String {
    for _ in 0..64 {
        let counter = RULE_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut hasher = Sha256::new();
        hasher.update(name.as_bytes());
        hasher.update(nanos.to_le_bytes());
        hasher.update(counter.to_le_bytes());
        let digest = hex::encode(hasher.finalize());
        let id = format!("dyn-{}", &digest[..10]);
        if !existing.contains(&id)
            && id != default_rule_id()
            && crate::builtin_rules::rule_by_id(&id).is_none()
        {
            return id;
        }
    }
    format!("dyn-{:010x}", now_ms_u64())
}

fn parse_bool_value(raw: &str, fallback: bool) -> bool {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => true,
        "false" | "0" | "no" | "off" => false,
        _ => fallback,
    }
}

fn parse_group_line(raw: &str) -> RuleGroupSpec {
    let parts: Vec<&str> = raw.split('`').map(str::trim).collect();
    let name = parts.first().copied().unwrap_or("").trim().to_string();
    let kind = parts
        .get(1)
        .copied()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mut members = Vec::new();
    let mut test_url = String::new();
    let mut interval = None;
    let mut timeout = None;
    let mut tolerance = None;
    if kind == "select" {
        for token in parts.iter().skip(2) {
            let token = token.trim();
            if !token.is_empty() {
                members.push(token.to_string());
            }
        }
    } else {
        if let Some(pattern) = parts.get(2) {
            let pattern = pattern.trim();
            if !pattern.is_empty() {
                members.push(pattern.to_string());
            }
        }
        if let Some(value) = parts.get(3) {
            test_url = value.trim().to_string();
        }
        if let Some(params) = parts.get(4) {
            let values: Vec<&str> = params.split(',').map(str::trim).collect();
            interval = values.first().and_then(|value| value.parse::<u32>().ok());
            timeout = values
                .get(1)
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|value| *value > 0);
            tolerance = values.get(2).and_then(|value| value.parse::<u32>().ok());
        }
    }
    RuleGroupSpec {
        name,
        kind,
        members,
        test_url,
        interval,
        timeout,
        tolerance,
        raw: raw.trim().to_string(),
    }
}

/// Parse a subconverter / ACL4SSR style INI rule configuration into a
/// structured, editable rule specification.
pub fn parse_ini_content(content: &str) -> Result<RuleSpec, String> {
    let content = content.trim_start_matches('﻿');
    if content.trim().is_empty() {
        return Err("规则内容为空".into());
    }
    let mut spec = RuleSpec {
        options: RuleOptionsSpec::default(),
        ..Default::default()
    };
    let mut entry_counter = 0usize;
    let mut section = String::new();
    let mut recognized = false;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let name = line
                .trim_matches(|ch| ch == '[' || ch == ']')
                .trim()
                .to_ascii_lowercase();
            if name != "custom" && !name.is_empty() {
                spec.options.extra_lines.push(line.to_string());
            }
            section = name;
            continue;
        }
        if !section.is_empty() && section != "custom" {
            spec.options.extra_lines.push(line.to_string());
            continue;
        }
        if let Some(rest) = line.strip_prefix("ruleset=") {
            recognized = true;
            let rest = rest.trim();
            let (target, tail) = match rest.split_once(',') {
                Some((left, right)) => (left.trim(), right.trim()),
                None => (rest, ""),
            };
            entry_counter += 1;
            let (kind, value) = if tail.starts_with("http://") || tail.starts_with("https://") {
                ("url", tail.to_string())
            } else if let Some(rs_id) = tail.strip_prefix("ruleset:") {
                ("ruleset", rs_id.trim().to_ascii_lowercase())
            } else {
                (
                    "inline",
                    tail.strip_prefix("[]").unwrap_or(tail).trim().to_string(),
                )
            };
            spec.entries.push(RuleEntrySpec {
                id: format!("e{entry_counter}"),
                target: target.to_string(),
                value,
                kind: kind.to_string(),
                enabled: true,
            });
            continue;
        }
        if let Some(rest) = line.strip_prefix("custom_proxy_group=") {
            recognized = true;
            let group = parse_group_line(rest);
            spec.groups.push(group);
            continue;
        }
        if let Some(rest) = line.strip_prefix("enable_rule_generator=") {
            spec.options.enable_rule_generator = parse_bool_value(rest, true);
            continue;
        }
        if let Some(rest) = line.strip_prefix("overwrite_original_rules=") {
            spec.options.overwrite_original_rules = parse_bool_value(rest, true);
            continue;
        }
        if let Some(rest) = line.strip_prefix("clash_rule_base=") {
            spec.options.clash_rule_base = rest.trim().to_string();
            continue;
        }
        spec.options.extra_lines.push(line.to_string());
    }
    if !recognized {
        return Err("来源内容不是有效的规则配置（未找到 ruleset 或 custom_proxy_group）".into());
    }
    Ok(spec)
}

fn serialize_group_raw(group: &RuleGroupSpec) -> String {
    let name = group.name.trim();
    let kind = group.kind.trim();
    if name.is_empty() || kind.is_empty() {
        return String::new();
    }
    if kind.eq_ignore_ascii_case("select") {
        let mut parts = Vec::with_capacity(2 + group.members.len());
        parts.push(name.to_string());
        parts.push("select".to_string());
        for member in &group.members {
            let m = member.trim();
            if !m.is_empty() {
                parts.push(m.to_string());
            }
        }
        return parts.join("`");
    }
    let pattern = group
        .members
        .first()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(".*");
    let test_url = if group.test_url.trim().is_empty() {
        "http://www.gstatic.com/generate_204"
    } else {
        group.test_url.trim()
    };
    let interval = group.interval.unwrap_or(300);
    let timeout = group
        .timeout
        .filter(|v| *v > 0)
        .map(|v| v.to_string())
        .unwrap_or_default();
    let tolerance = group.tolerance.map(|v| v.to_string()).unwrap_or_default();
    let timing = if !tolerance.is_empty() {
        format!("{interval},{timeout},{tolerance}")
    } else if !timeout.is_empty() {
        format!("{interval},{timeout}")
    } else {
        interval.to_string()
    };
    format!("{name}`{kind}`{pattern}`{test_url}`{timing}")
}

pub fn render_ini_from_spec(spec: &RuleSpec) -> String {
    let mut out = String::new();
    out.push_str("[custom]\n");
    for extra in &spec.options.extra_lines {
        let line = extra.trim();
        if !line.is_empty() {
            out.push_str(line);
            out.push('\n');
        }
    }
    for entry in &spec.entries {
        if !entry.enabled {
            continue;
        }
        let target = entry.target.trim();
        let value = entry.value.trim();
        let rendered_value = match entry.kind.as_str() {
            "inline" => format!("[]{}", value.strip_prefix("[]").unwrap_or(value).trim()),
            "ruleset" => format!("ruleset:{}", value.trim().to_ascii_lowercase()),
            _ => value.to_string(),
        };
        out.push_str(&format!("ruleset={target},{rendered_value}\n"));
    }
    out.push_str(&format!(
        "enable_rule_generator={}\n",
        spec.options.enable_rule_generator
    ));
    out.push_str(&format!(
        "overwrite_original_rules={}\n",
        spec.options.overwrite_original_rules
    ));
    let base = spec.options.clash_rule_base.trim();
    if !base.is_empty() {
        out.push_str(&format!("clash_rule_base={base}\n"));
    }
    for group in &spec.groups {
        let raw = if group.raw.trim().is_empty() {
            serialize_group_raw(group)
        } else {
            group.raw.trim().to_string()
        };
        if !raw.is_empty() {
            out.push_str(&format!("custom_proxy_group={raw}\n"));
        }
    }
    out
}

pub fn render_ini(rule: &DynamicRule) -> String {
    render_ini_from_spec(&rule.spec)
}

pub fn rule_content_hash(rule: &DynamicRule) -> String {
    let content = render_ini(rule);
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    hex::encode(hasher.finalize())
}

#[cfg(test)]
pub fn rule_ini_etag(rule: &DynamicRule) -> String {
    format!("\"{}\"", rule_content_hash(rule))
}

pub fn normalize_rule_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("请填写规则名称".into());
    }
    if name.chars().count() > MAX_RULE_NAME_CHARS {
        return Err(format!("规则名称不能超过 {MAX_RULE_NAME_CHARS} 个字符"));
    }
    if name.chars().any(char::is_control) {
        return Err("规则名称不能包含控制字符".into());
    }
    Ok(name.to_string())
}

pub fn normalize_rule_description(raw: &str) -> Result<String, String> {
    let description = raw.trim();
    if description.chars().count() > MAX_RULE_DESCRIPTION_CHARS {
        return Err(format!(
            "规则说明不能超过 {MAX_RULE_DESCRIPTION_CHARS} 个字符"
        ));
    }
    if description.chars().any(|ch| ch.is_control() && ch != '\n') {
        return Err("规则说明不能包含控制字符".into());
    }
    Ok(description.to_string())
}

fn normalize_entry_id(
    raw: &str,
    index: usize,
    used: &mut HashSet<String>,
) -> String {
    let trimmed = raw.trim();
    if !trimmed.is_empty()
        && trimmed.len() <= 48
        && trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        && used.insert(trimmed.to_string())
    {
        return trimmed.to_string();
    }
    let mut seq = index + 1;
    loop {
        let candidate = format!("e{seq}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        seq += 1;
    }
}

pub fn normalize_rule_spec(mut spec: RuleSpec) -> Result<RuleSpec, String> {
    if spec.entries.len() > MAX_RULE_ENTRIES {
        return Err(format!("规则条目不能超过 {MAX_RULE_ENTRIES} 条"));
    }
    if spec.groups.len() > MAX_RULE_GROUPS {
        return Err(format!("规则策略组不能超过 {MAX_RULE_GROUPS} 个"));
    }
    let mut used_ids = HashSet::new();
    let mut entries = Vec::with_capacity(spec.entries.len());
    for (index, entry) in spec.entries.into_iter().enumerate() {
        let id = normalize_entry_id(&entry.id, index, &mut used_ids);
        let kind = {
            let raw_kind = entry.kind.trim().to_ascii_lowercase();
            if raw_kind == "inline" {
                "inline".to_string()
            } else if raw_kind == "ruleset" {
                "ruleset".to_string()
            } else {
                "url".to_string()
            }
        };
        let target = entry.target.trim().to_string();
        if target.chars().count() > 80 {
            return Err("规则目标分组不能超过 80 个字符".into());
        }
        if target.chars().any(char::is_control) {
            return Err("规则目标分组不能包含控制字符".into());
        }
        let mut value = entry.value.trim().to_string();
        if kind == "inline" {
            value = value.strip_prefix("[]").unwrap_or(&value).trim().to_string();
        } else if kind == "ruleset" {
            value = value.strip_prefix("ruleset:").unwrap_or(&value).trim().to_ascii_lowercase();
        }
        if value.chars().count() > MAX_RULE_VALUE_CHARS {
            return Err("规则内容不能超过 2048 个字符".into());
        }
        if value.chars().any(char::is_control) {
            return Err("规则内容不能包含控制字符".into());
        }
        entries.push(RuleEntrySpec {
            id,
            target,
            value,
            kind,
            enabled: entry.enabled,
        });
    }
    let mut groups = Vec::with_capacity(spec.groups.len());
    for mut group in spec.groups {
        group.name = group.name.trim().to_string();
        group.kind = group.kind.trim().to_ascii_lowercase();
        group.test_url = group.test_url.trim().to_string();
        group.raw = group.raw.trim().to_string();
        group.members = group
            .members
            .into_iter()
            .map(|member| member.trim().to_string())
            .filter(|member| !member.is_empty())
            .collect();
        if group.raw.is_empty() {
            group.raw = serialize_group_raw(&group);
        }
        let raw = group.raw.clone();
        if raw.chars().count() > MAX_RULE_GROUP_RAW_CHARS {
            return Err("策略组定义不能超过 2048 个字符".into());
        }
        if raw.chars().any(|ch| ch.is_control() && ch != '\t') {
            return Err("策略组定义不能包含控制字符".into());
        }
        if group.name.chars().count() > 80 {
            return Err("策略组名称不能超过 80 个字符".into());
        }
        if group.name.chars().any(char::is_control) {
            return Err("策略组名称不能包含控制字符".into());
        }
        groups.push(group);
    }
    spec.options.clash_rule_base = spec.options.clash_rule_base.trim().to_string();
    if spec.options.clash_rule_base.chars().count() > 1024 {
        return Err("clash_rule_base 不能超过 1024 个字符".into());
    }
    if spec.options.clash_rule_base.chars().any(char::is_control) {
        return Err("clash_rule_base 不能包含控制字符".into());
    }
    let mut extra_lines = Vec::new();
    for line in spec.options.extra_lines {
        let trimmed = line.trim().to_string();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > 512 {
            return Err("附加配置行不能超过 512 个字符".into());
        }
        if trimmed.chars().any(char::is_control) {
            return Err("附加配置行不能包含控制字符".into());
        }
        if extra_lines.len() >= MAX_RULE_OPTIONS_EXTRA_LINES {
            return Err(format!(
                "附加配置行不能超过 {MAX_RULE_OPTIONS_EXTRA_LINES} 条"
            ));
        }
        extra_lines.push(trimmed);
    }
    spec.options.extra_lines = extra_lines;
    spec.entries = entries;
    spec.groups = groups;
    Ok(spec)
}

pub fn normalize_dynamic_rule(
    mut rule: DynamicRule,
    validate_published: bool,
) -> Result<DynamicRule, String> {
    rule.id = rule.id.trim().to_ascii_lowercase();
    if !is_valid_rule_id(&rule.id) {
        return Err("规则标识无效".into());
    }
    rule.name = normalize_rule_name(&rule.name)?;
    rule.description = normalize_rule_description(&rule.description)?;
    rule.status = rule.status.trim().to_ascii_lowercase();
    if !matches!(rule.status.as_str(), "draft" | "published") {
        return Err("规则状态无效".into());
    }
    rule.source.kind = rule.source.kind.trim().to_ascii_lowercase();
    rule.source.label = rule.source.label.trim().chars().take(120).collect();
    rule.source.group = rule.source.group.trim().chars().take(60).collect();
    rule.source.url = rule.source.url.trim().to_string();
    rule.source.builtin_id = rule
        .source
        .builtin_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    rule.spec = normalize_rule_spec(std::mem::take(&mut rule.spec))?;
    rule.profile = crate::region_policy::normalize_rule_postprocess(std::mem::take(
        &mut rule.profile,
    ))?;
    if rule.spec.entries.len() + rule.profile.extra_rules.len() > MAX_RULE_ENTRIES {
        return Err(format!("规则条目不能超过 {MAX_RULE_ENTRIES} 条"));
    }
    let now = now_ms_u64();
    if rule.created_at == 0 {
        rule.created_at = now;
    }
    rule.updated_at = if rule.updated_at == 0 { now } else { rule.updated_at };
    if rule.status == "published" {
        if validate_published {
            let validation = validate_spec(&rule.spec, &rule.profile);
            if !validation.ok {
                return Err(format!("规则「{}」校验未通过", rule.name));
            }
        }
        if rule.published_at.is_none() {
            rule.published_at = Some(now);
        }
    } else {
        rule.published_at = None;
        rule.public_enabled = false;
    }
    Ok(rule)
}

pub fn normalize_dynamic_rules(rules: Vec<DynamicRule>) -> Result<Vec<DynamicRule>, String> {
    if rules.len() > MAX_DYNAMIC_RULES {
        return Err(format!("规则数量不能超过 {MAX_DYNAMIC_RULES} 条"));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(rules.len());
    for rule in rules {
        let normalized = normalize_dynamic_rule(rule, true)?;
        if !seen.insert(normalized.id.clone()) {
            return Err(format!("规则标识「{}」重复", normalized.id));
        }
        out.push(normalized);
    }
    Ok(out)
}

fn issue(
    severity: &str,
    code: &str,
    params: &[(&str, String)],
) -> RuleIssue {
    let mut map = BTreeMap::new();
    for (key, value) in params {
        map.insert((*key).to_string(), value.clone());
    }
    RuleIssue {
        severity: severity.to_string(),
        code: code.to_string(),
        params: map,
        entry_id: None,
        field: None,
    }
}

fn entry_issue(
    severity: &str,
    code: &str,
    entry_id: &str,
    field: &str,
    params: &[(&str, String)],
) -> RuleIssue {
    let mut out = issue(severity, code, params);
    out.entry_id = Some(entry_id.to_string());
    out.field = Some(field.to_string());
    out
}

fn is_valid_ascii_label(label: &str) -> bool {
    let chars: Vec<char> = label.chars().collect();
    if chars.is_empty() || chars.len() > 63 {
        return false;
    }
    if chars.first() == Some(&'-') || chars.last() == Some(&'-') {
        return false;
    }
    chars
        .iter()
        .all(|ch| ch.is_alphanumeric() || *ch == '-' || *ch == '_')
}

pub fn is_valid_domain(raw: &str) -> bool {
    let domain = raw.trim();
    if domain.is_empty() || domain.chars().count() > 253 {
        return false;
    }
    if domain.contains("://")
        || domain.chars().any(|ch| {
            ch.is_whitespace()
                || ch.is_control()
                || matches!(ch, '/' | '\\' | ':' | '?' | '#' | '@' | '*' | '%' | '[' | ']')
        })
    {
        return false;
    }
    if domain.starts_with('.') || domain.ends_with('.') || domain.contains("..") {
        return false;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    if !labels.iter().all(|label| is_valid_ascii_label(label)) {
        return false;
    }
    let tld = labels.last().copied().unwrap_or("");
    !(tld.is_empty() || tld.chars().all(|ch| ch.is_ascii_digit()))
}

fn is_valid_keyword(raw: &str) -> bool {
    let value = raw.trim();
    !value.is_empty()
        && value.chars().count() <= 128
        && !value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == ',')
}

fn balanced_regex_like(raw: &str) -> bool {
    let value = raw.trim();
    if value.is_empty() || value.chars().count() > 256 || value.chars().any(char::is_control) {
        return false;
    }
    let mut round = 0i32;
    let mut square = 0i32;
    let mut escaped = false;
    for ch in value.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '(' => round += 1,
            ')' => {
                round -= 1;
                if round < 0 {
                    return false;
                }
            }
            '[' => square += 1,
            ']' => {
                square -= 1;
                if square < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    round == 0 && square == 0 && !escaped
}

fn is_valid_port_spec(raw: &str) -> bool {
    let value = raw.trim();
    if value.is_empty() {
        return false;
    }
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return false;
        }
        if let Some((start, end)) = part.split_once('-') {
            let Ok(start_num) = start.trim().parse::<u16>() else {
                return false;
            };
            let Ok(end_num) = end.trim().parse::<u16>() else {
                return false;
            };
            if start_num > end_num {
                return false;
            }
        } else if part.parse::<u16>().is_err() {
            return false;
        }
    }
    true
}

fn validate_cidr_syntax(raw: &str, want_v6: Option<bool>) -> bool {
    let Some((addr, prefix)) = raw.trim().split_once('/') else {
        return false;
    };
    let Ok(ip) = addr.trim().parse::<IpAddr>() else {
        return false;
    };
    if let Some(v6) = want_v6
        && ip.is_ipv6() != v6
    {
        return false;
    }
    let Ok(prefix_num) = prefix.trim().parse::<u8>() else {
        return false;
    };
    let max_prefix = if ip.is_ipv4() { 32 } else { 128 };
    prefix_num <= max_prefix
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RuleSyntaxProblem {
    UnknownType(String),
    MissingPayload(String),
    InvalidDomain { rule_type: String, domain: String },
    InvalidKeyword { rule_type: String, value: String },
    InvalidCidr(String),
    InvalidIp(String),
    InvalidGeo { rule_type: String, value: String },
    InvalidPort(String),
    InvalidRegex(String),
    InvalidPayload { rule_type: String, value: String },
    InvalidFinal(String),
}

fn validate_rule_expression(
    rule_type_raw: &str,
    payload_raw: &str,
    options: &[&str],
) -> Result<(), RuleSyntaxProblem> {
    let rule_type = rule_type_raw.trim().to_ascii_uppercase();
    let payload = payload_raw.trim();
    if matches!(rule_type.as_str(), "MATCH" | "FINAL") {
        if !payload.is_empty() || options.iter().any(|opt| !opt.trim().is_empty()) {
            return Err(RuleSyntaxProblem::InvalidFinal(payload.to_string()));
        }
        return Ok(());
    }
    if matches!(rule_type.as_str(), "AND" | "OR" | "NOT") {
        if payload.is_empty() {
            return Err(RuleSyntaxProblem::MissingPayload(rule_type));
        }
        return Ok(());
    }
    if payload.is_empty() {
        return Err(RuleSyntaxProblem::MissingPayload(rule_type));
    }
    match rule_type.as_str() {
        "DOMAIN" | "DOMAIN-SUFFIX" => {
            if !is_valid_domain(payload) {
                return Err(RuleSyntaxProblem::InvalidDomain {
                    rule_type,
                    domain: payload.to_string(),
                });
            }
        }
        "DOMAIN-KEYWORD" => {
            if !is_valid_keyword(payload) {
                return Err(RuleSyntaxProblem::InvalidKeyword {
                    rule_type,
                    value: payload.to_string(),
                });
            }
        }
        "DOMAIN-REGEX" | "PROCESS-NAME-REGEX" | "PROCESS-PATH-REGEX" => {
            if !balanced_regex_like(payload) {
                return Err(RuleSyntaxProblem::InvalidRegex(payload.to_string()));
            }
        }
        "IP-CIDR" | "SRC-IP-CIDR" => {
            if !validate_cidr_syntax(payload, None) {
                return Err(RuleSyntaxProblem::InvalidCidr(payload.to_string()));
            }
        }
        "IP-CIDR6" | "IP6-CIDR" => {
            if !validate_cidr_syntax(payload, Some(true)) {
                return Err(RuleSyntaxProblem::InvalidCidr(payload.to_string()));
            }
        }
        "GEOIP" | "SRC-GEOIP" | "GEOSITE" => {
            let value = payload.trim();
            let valid = !value.is_empty()
                && value.chars().count() <= 64
                && value.chars().all(|ch| {
                    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | ' ')
                });
            if !valid {
                return Err(RuleSyntaxProblem::InvalidGeo {
                    rule_type,
                    value: payload.to_string(),
                });
            }
        }
        "DST-PORT" | "SRC-PORT" | "IN-PORT" => {
            if !is_valid_port_spec(payload) {
                return Err(RuleSyntaxProblem::InvalidPort(payload.to_string()));
            }
        }
        "IP-ASN" => {
            let digits = payload.trim_start_matches("AS").trim_start_matches("as");
            if digits.is_empty() || !digits.chars().all(|ch| ch.is_ascii_digit()) {
                return Err(RuleSyntaxProblem::InvalidPayload {
                    rule_type,
                    value: payload.to_string(),
                });
            }
        }
        "PROCESS-NAME" | "PROCESS-PATH" => {
            if payload.chars().count() > 256 {
                return Err(RuleSyntaxProblem::InvalidPayload {
                    rule_type,
                    value: payload.to_string(),
                });
            }
        }
        "NETWORK" => {
            if !matches!(payload.to_ascii_lowercase().as_str(), "tcp" | "udp") {
                return Err(RuleSyntaxProblem::InvalidPayload {
                    rule_type,
                    value: payload.to_string(),
                });
            }
        }
        "RULE-SET" => {
            if payload.chars().count() > 256
                || payload.chars().any(|ch| ch.is_whitespace() || ch.is_control())
            {
                return Err(RuleSyntaxProblem::InvalidPayload {
                    rule_type,
                    value: payload.to_string(),
                });
            }
        }
        "SRC-IP" => {
            if payload.parse::<IpAddr>().is_err() {
                return Err(RuleSyntaxProblem::InvalidIp(payload.to_string()));
            }
        }
        "IN-TYPE" | "IN-USER" | "IN-NAME" | "PROTOCOL" | "DSCP" | "SCRIPT" | "UID"
        | "SUB-RULE" => {
            if payload.chars().count() > 256 {
                return Err(RuleSyntaxProblem::InvalidPayload {
                    rule_type,
                    value: payload.to_string(),
                });
            }
        }
        _ => return Err(RuleSyntaxProblem::UnknownType(rule_type)),
    }
    Ok(())
}

fn push_syntax_issue(
    issues: &mut Vec<RuleIssue>,
    problem: RuleSyntaxProblem,
    params_base: &[(&str, String)],
    field: &str,
    entry_id: Option<&str>,
) {
    let (code, params) = match problem {
        RuleSyntaxProblem::UnknownType(rule_type) => (
            "rule.unknownType",
            vec![("type".to_string(), rule_type)],
        ),
        RuleSyntaxProblem::MissingPayload(rule_type) => (
            "rule.missingPayload",
            vec![("type".to_string(), rule_type)],
        ),
        RuleSyntaxProblem::InvalidDomain { rule_type, domain } => (
            "rule.invalidDomain",
            vec![
                ("type".to_string(), rule_type),
                ("domain".to_string(), domain),
            ],
        ),
        RuleSyntaxProblem::InvalidKeyword { rule_type, value } => (
            "rule.invalidKeyword",
            vec![
                ("type".to_string(), rule_type),
                ("value".to_string(), value),
            ],
        ),
        RuleSyntaxProblem::InvalidCidr(value) => {
            ("rule.invalidCidr", vec![("value".to_string(), value)])
        }
        RuleSyntaxProblem::InvalidIp(value) => ("rule.invalidIp", vec![("value".to_string(), value)]),
        RuleSyntaxProblem::InvalidGeo { rule_type, value } => (
            "rule.invalidGeo",
            vec![
                ("type".to_string(), rule_type),
                ("value".to_string(), value),
            ],
        ),
        RuleSyntaxProblem::InvalidPort(value) => {
            ("rule.invalidPort", vec![("value".to_string(), value)])
        }
        RuleSyntaxProblem::InvalidRegex(value) => {
            ("rule.invalidRegex", vec![("value".to_string(), value)])
        }
        RuleSyntaxProblem::InvalidPayload { rule_type, value } => (
            "rule.invalidPayload",
            vec![
                ("type".to_string(), rule_type),
                ("value".to_string(), value),
            ],
        ),
        RuleSyntaxProblem::InvalidFinal(value) => {
            ("rule.invalidFinal", vec![("value".to_string(), value)])
        }
    };
    let mut map = BTreeMap::new();
    for (key, value) in params_base {
        map.insert((*key).to_string(), value.clone());
    }
    for (key, value) in params {
        map.insert(key, value);
    }
    issues.push(RuleIssue {
        severity: "error".to_string(),
        code: code.to_string(),
        params: map,
        entry_id: entry_id.map(str::to_string),
        field: Some(field.to_string()),
    });
}

fn effective_naming_format(profile: &RulePostprocessProfile) -> String {
    let format = profile.region_naming_format.trim();
    if format.is_empty() {
        RulePostprocessProfile::default().region_naming_format
    } else {
        format.to_string()
    }
}

fn possible_dynamic_region_names(profile: &RulePostprocessProfile) -> HashSet<String> {
    let mut names = HashSet::new();
    if !profile.region_groups_enabled {
        return names;
    }
    let format = effective_naming_format(profile);
    for region in regions::all_regions() {
        names.insert(
            format
                .replace("{flag}", &region.flag)
                .replace("{name_en}", &region.name_en)
                .replace("{name}", &region.name_zh)
                .replace("{iso}", &region.iso2),
        );
    }
    if profile.region_fallback_enabled {
        let fallback = profile.region_fallback_name.trim();
        names.insert(if fallback.is_empty() {
            RulePostprocessProfile::default().region_fallback_name
        } else {
            fallback.to_string()
        });
    }
    names
}

fn known_targets(spec: &RuleSpec, profile: &RulePostprocessProfile) -> HashSet<String> {
    let mut targets = possible_dynamic_region_names(profile);
    for target in ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE", "RETURN"] {
        targets.insert(target.to_string());
    }
    for group in &spec.groups {
        let name = group.name.trim();
        if !name.is_empty() {
            targets.insert(name.to_string());
        }
    }
    if profile.region_groups_enabled {
        targets.extend(regions::all_regions().iter().map(regions::group_name));
    }
    targets
}

fn spec_stats(spec: &RuleSpec, profile: &RulePostprocessProfile) -> RuleStats {
    let enabled_entries = spec.entries.iter().filter(|entry| entry.enabled).count();
    let url_entries = spec
        .entries
        .iter()
        .filter(|entry| entry.enabled && entry.kind.trim().eq_ignore_ascii_case("url"))
        .count();
    let inline_entries = spec
        .entries
        .iter()
        .filter(|entry| entry.enabled && entry.kind.trim().eq_ignore_ascii_case("inline"))
        .count();
    let extra_rules = profile
        .extra_rules
        .iter()
        .map(|rule| rule.trim())
        .filter(|rule| !rule.is_empty())
        .count();
    RuleStats {
        entry_count: spec.entries.len(),
        enabled_entries,
        url_entries,
        inline_entries,
        group_count: spec.groups.len(),
        extra_rules,
    }
}

fn parse_inline_parts(value: &str) -> (String, String, Vec<String>) {
    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
    if parts.is_empty() {
        return (String::new(), String::new(), Vec::new());
    }
    let rule_type = parts[0].to_ascii_uppercase();
    let payload = parts.get(1).copied().unwrap_or("").to_string();
    let options = parts
        .iter()
        .skip(2)
        .map(|part| (*part).to_string())
        .collect();
    (rule_type, payload, options)
}

fn parse_extra_rule_parts(raw: &str) -> (String, String, String, Vec<String>, bool) {
    let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
    if parts.is_empty() {
        return (String::new(), String::new(), String::new(), Vec::new(), false);
    }
    let rule_type = parts[0].to_ascii_uppercase();
    if matches!(rule_type.as_str(), "MATCH" | "FINAL") {
        let target = parts.get(1).copied().unwrap_or("").to_string();
        return (rule_type, String::new(), target, Vec::new(), true);
    }
    if parts.len() >= 3 {
        let payload = parts[1].to_string();
        let target = parts[2].to_string();
        let options = parts
            .iter()
            .skip(3)
            .map(|part| (*part).to_string())
            .collect();
        (rule_type, payload, target, options, true)
    } else if parts.len() == 2 {
        (
            rule_type,
            parts[1].to_string(),
            String::new(),
            Vec::new(),
            true,
        )
    } else {
        (rule_type, String::new(), String::new(), Vec::new(), false)
    }
}

pub fn validate_spec(spec: &RuleSpec, profile: &RulePostprocessProfile) -> RuleValidation {
    validate_spec_with_rule_sets(spec, profile, None)
}

pub fn validate_spec_with_rule_sets(
    spec: &RuleSpec,
    profile: &RulePostprocessProfile,
    known_rule_sets: Option<&HashSet<String>>,
) -> RuleValidation {
    let mut issues: Vec<RuleIssue> = Vec::new();
    let stats = spec_stats(spec, profile);
    if spec.entries.len() + profile.extra_rules.len() > MAX_RULE_ENTRIES {
        issues.push(issue(
            "error",
            "spec.tooManyEntries",
            &[("max", MAX_RULE_ENTRIES.to_string())],
        ));
    }
    if spec.groups.len() > MAX_RULE_GROUPS {
        issues.push(issue(
            "error",
            "spec.tooManyGroups",
            &[("max", MAX_RULE_GROUPS.to_string())],
        ));
    }
    let targets = known_targets(spec, profile);

    let mut group_names = HashSet::new();
    for (index, group) in spec.groups.iter().enumerate() {
        let position = index + 1;
        let name = group.name.trim();
        if name.is_empty() {
            let mut item = issue("error", "group.emptyName", &[("index", position.to_string())]);
            item.field = Some("groups".into());
            issues.push(item);
            continue;
        }
        if !group_names.insert(name.to_string()) {
            let mut item = issue(
                "error",
                "group.duplicate",
                &[
                    ("index", position.to_string()),
                    ("name", name.to_string()),
                ],
            );
            item.field = Some("groups".into());
            issues.push(item);
        }
        let kind = group.kind.trim().to_ascii_lowercase();
        let valid_kind = matches!(
            kind.as_str(),
            "select" | "url-test" | "fallback" | "load-balance" | "relay"
        );
        if !valid_kind {
            let mut item = issue(
                "warning",
                "group.invalidKind",
                &[
                    ("index", position.to_string()),
                    ("name", name.to_string()),
                    ("kind", group.kind.clone()),
                ],
            );
            item.field = Some("groups".into());
            issues.push(item);
        }
        let raw = group.raw.trim();
        if !raw.is_empty() && raw.split('`').count() < 2 {
            let mut item = issue(
                "error",
                "group.invalidDefinition",
                &[
                    ("index", position.to_string()),
                    ("name", name.to_string()),
                ],
            );
            item.field = Some("groups".into());
            issues.push(item);
        }
        for member in &group.members {
            let token = member.trim();
            if token.is_empty() {
                continue;
            }
            if kind == "select" {
                if let Some(reference) = token.strip_prefix("[]") {
                    let reference = reference.trim();
                    if !reference.is_empty()
                        && !targets.contains(reference)
                        && !group_names.contains(reference)
                    {
                        let mut item = issue(
                            "warning",
                            "group.unknownMember",
                            &[
                                ("index", position.to_string()),
                                ("group", name.to_string()),
                                ("member", reference.to_string()),
                            ],
                        );
                        item.field = Some("groups".into());
                        issues.push(item);
                    }
                } else if !balanced_regex_like(token) {
                    let mut item = issue(
                        "warning",
                        "group.invalidRegex",
                        &[
                            ("index", position.to_string()),
                            ("group", name.to_string()),
                            ("pattern", token.to_string()),
                        ],
                    );
                    item.field = Some("groups".into());
                    issues.push(item);
                }
            } else if !token.starts_with("[]") && !balanced_regex_like(token) {
                let mut item = issue(
                    "warning",
                    "group.invalidRegex",
                    &[
                        ("index", position.to_string()),
                        ("group", name.to_string()),
                        ("pattern", token.to_string()),
                    ],
                );
                item.field = Some("groups".into());
                issues.push(item);
            }
        }
    }

    let mut seen_rules: HashSet<(String, String)> = HashSet::new();
    let mut final_seen = false;
    let mut final_count = 0usize;
    for (index, entry) in spec.entries.iter().enumerate() {
        if !entry.enabled {
            continue;
        }
        let position = index + 1;
        let entry_id = if entry.id.trim().is_empty() {
            format!("e{position}")
        } else {
            entry.id.trim().to_string()
        };
        let target = entry.target.trim();
        if target.is_empty() {
            issues.push(entry_issue(
                "error",
                "entry.missingTarget",
                &entry_id,
                "entries",
                &[("index", position.to_string())],
            ));
        } else if !targets.contains(target) {
            issues.push(entry_issue(
                "error",
                "entry.unknownTarget",
                &entry_id,
                "entries",
                &[
                    ("index", position.to_string()),
                    ("target", target.to_string()),
                ],
            ));
        }
        let value = entry.value.trim();
        if value.is_empty() {
            issues.push(entry_issue(
                "error",
                "entry.missingValue",
                &entry_id,
                "entries",
                &[
                    ("index", position.to_string()),
                    ("target", target.to_string()),
                ],
            ));
            continue;
        }
        if final_seen {
            issues.push(entry_issue(
                "warning",
                "entry.afterFinal",
                &entry_id,
                "entries",
                &[
                    ("index", position.to_string()),
                    ("value", value.chars().take(120).collect::<String>()),
                ],
            ));
        }
        let kind = {
            let raw_kind = entry.kind.trim().to_ascii_lowercase();
            if raw_kind == "inline" {
                "inline"
            } else if raw_kind == "ruleset" {
                "ruleset"
            } else {
                "url"
            }
        };
        let value = if kind == "inline" {
            value.strip_prefix("[]").unwrap_or(value).trim()
        } else if kind == "ruleset" {
            value.strip_prefix("ruleset:").unwrap_or(value).trim()
        } else {
            value
        };
        let unique_key = (target.to_string(), format!("{kind}:{value}").to_ascii_lowercase());
        if !seen_rules.insert(unique_key) {
            issues.push(entry_issue(
                "warning",
                "entry.duplicate",
                &entry_id,
                "entries",
                &[
                    ("index", position.to_string()),
                    ("target", target.to_string()),
                    ("value", value.chars().take(120).collect::<String>()),
                ],
            ));
        }
        if kind == "ruleset" {
            let normalized_id = value.to_ascii_lowercase();
            if !crate::rule_sets::is_valid_rule_set_id(&normalized_id)
                || known_rule_sets.is_some_and(|known| !known.contains(&normalized_id))
            {
                issues.push(entry_issue(
                    "error",
                    "entry.unknownRuleSet",
                    &entry_id,
                    "entries",
                    &[
                        ("index", position.to_string()),
                        ("value", value.chars().take(120).collect::<String>()),
                    ],
                ));
            }
            continue;
        }
        if kind == "url" {
            let valid_url = value.chars().count() <= MAX_RULE_VALUE_CHARS
                && !value.chars().any(|ch| ch.is_control() || ch.is_whitespace())
                && url::Url::parse(value).is_ok_and(|parsed| {
                    matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
                });
            if !valid_url {
                issues.push(entry_issue(
                    "error",
                    "entry.invalidUrl",
                    &entry_id,
                    "entries",
                    &[
                        ("index", position.to_string()),
                        ("value", value.chars().take(160).collect::<String>()),
                    ],
                ));
            }
            continue;
        }
        if value.chars().count() > MAX_INLINE_RULE_CHARS {
            issues.push(entry_issue(
                "error",
                "rule.tooLong",
                &entry_id,
                "entries",
                &[
                    ("index", position.to_string()),
                    ("max", MAX_INLINE_RULE_CHARS.to_string()),
                ],
            ));
            continue;
        }
        let (rule_type, payload, options) = parse_inline_parts(value);
        if rule_type.is_empty() {
            issues.push(entry_issue(
                "error",
                "rule.missingPayload",
                &entry_id,
                "entries",
                &[
                    ("index", position.to_string()),
                    ("type", "".to_string()),
                ],
            ));
            continue;
        }
        if matches!(rule_type.as_str(), "MATCH" | "FINAL") {
            if !payload.is_empty() || options.iter().any(|opt| !opt.trim().is_empty()) {
                push_syntax_issue(
                    &mut issues,
                    RuleSyntaxProblem::InvalidFinal(payload.clone()),
                    &[("index", position.to_string())],
                    "entries",
                    Some(&entry_id),
                );
            } else {
                final_count += 1;
                final_seen = true;
                if final_count > 1 {
                    issues.push(entry_issue(
                        "warning",
                        "entry.multipleFinal",
                        &entry_id,
                        "entries",
                        &[("index", position.to_string())],
                    ));
                }
            }
            continue;
        }
        let option_refs: Vec<&str> = options.iter().map(String::as_str).collect();
        if let Err(problem) = validate_rule_expression(&rule_type, &payload, &option_refs) {
            push_syntax_issue(
                &mut issues,
                problem,
                &[("index", position.to_string())],
                "entries",
                Some(&entry_id),
            );
        }
    }

    if stats.enabled_entries == 0 && spec.entries.is_empty() {
        let mut item = issue("warning", "spec.noEntries", &[]);
        item.field = Some("entries".into());
        issues.push(item);
    } else if stats.enabled_entries == 0 {
        let mut item = issue("warning", "spec.noEnabledEntries", &[]);
        item.field = Some("entries".into());
        issues.push(item);
    }
    if final_count == 0 {
        let mut item = issue("warning", "spec.noFinal", &[]);
        item.field = Some("entries".into());
        issues.push(item);
    }

    let base = spec.options.clash_rule_base.trim();
    if !base.is_empty() {
        let valid = base.chars().count() <= 1024
            && url::Url::parse(base)
                .is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some());
        if !valid {
            let mut item = issue(
                "error",
                "options.invalidClashRuleBase",
                &[("value", base.chars().take(160).collect::<String>())],
            );
            item.field = Some("options".into());
            issues.push(item);
        }
    }

    let extra_rules: Vec<&str> = profile
        .extra_rules
        .iter()
        .map(|rule| rule.trim())
        .filter(|rule| !rule.is_empty())
        .collect();
    if extra_rules.len() > MAX_EXTRA_RULES {
        let mut item = issue(
            "error",
            "extra.tooMany",
            &[("max", MAX_EXTRA_RULES.to_string())],
        );
        item.field = Some("extraRules".into());
        issues.push(item);
    }
    for (index, rule) in extra_rules.iter().enumerate() {
        let position = index + 1;
        if rule.chars().count() > MAX_INLINE_RULE_CHARS + 128 {
            let mut item = issue(
                "error",
                "extra.tooLong",
                &[("index", position.to_string())],
            );
            item.field = Some("extraRules".into());
            issues.push(item);
            continue;
        }
        let (rule_type, payload, target, options, ok) = parse_extra_rule_parts(rule);
        if !ok {
            let mut item = issue(
                "error",
                "extra.invalidFormat",
                &[
                    ("index", position.to_string()),
                    ("rule", rule.to_string()),
                ],
            );
            item.field = Some("extraRules".into());
            issues.push(item);
            continue;
        }
        if matches!(rule_type.as_str(), "MATCH" | "FINAL") {
            let mut item = issue(
                "error",
                "extra.invalidFinal",
                &[
                    ("index", position.to_string()),
                    ("rule", rule.to_string()),
                ],
            );
            item.field = Some("extraRules".into());
            issues.push(item);
            continue;
        }
        if target.is_empty() {
            let mut item = issue(
                "error",
                "extra.missingTarget",
                &[
                    ("index", position.to_string()),
                    ("rule", rule.to_string()),
                ],
            );
            item.field = Some("extraRules".into());
            issues.push(item);
        } else if !targets.contains(&target) {
            let mut item = issue(
                "error",
                "entry.unknownTarget",
                &[
                    ("index", position.to_string()),
                    ("target", target.to_string()),
                    ("rule", rule.to_string()),
                ],
            );
            item.field = Some("extraRules".into());
            issues.push(item);
        }
        let option_refs: Vec<&str> = options.iter().map(String::as_str).collect();
        if let Err(problem) = validate_rule_expression(&rule_type, &payload, &option_refs) {
            push_syntax_issue(
                &mut issues,
                problem,
                &[("index", position.to_string())],
                "extraRules",
                None,
            );
        }
    }

    if let Err(reason) = crate::region_policy::normalize_rule_postprocess(profile.clone()) {
        let mut item = issue("error", "profile.invalid", &[("reason", reason)]);
        item.field = Some("profile".into());
        issues.push(item);
    }

    let ok = !issues.iter().any(|item| item.severity == "error");
    RuleValidation {
        ok,
        issues,
        stats,
    }
}

fn parse_route_probe(raw: &str) -> Option<(String, Option<String>, Option<IpAddr>, bool)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let host_raw = if trimmed.contains("://") {
        url::Url::parse(trimmed)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_string))?
    } else {
        let head = trimmed
            .split(['/', '?', '#'])
            .next()
            .unwrap_or(trimmed)
            .trim();
        if head.starts_with('[') {
            let end = head.find(']')?;
            head[1..end].to_string()
        } else if let Some((before, after)) = head.rsplit_once(':') {
            if !before.is_empty() && after.chars().all(|ch| ch.is_ascii_digit()) {
                before.to_string()
            } else {
                head.to_string()
            }
        } else {
            head.to_string()
        }
    };
    let host = host_raw
        .trim()
        .trim_matches(|ch| ch == '[' || ch == ']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some((trimmed.to_string(), None, Some(ip), true));
    }
    let valid = is_valid_domain(&host);
    Some((trimmed.to_string(), Some(host), None, valid))
}

fn cidr_contains(cidr: &str, ip: IpAddr) -> bool {
    let Some((addr, prefix)) = cidr.trim().split_once('/') else {
        return false;
    };
    let Ok(net) = addr.trim().parse::<IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix.trim().parse::<u32>() else {
        return false;
    };
    match (net, ip) {
        (IpAddr::V4(net), IpAddr::V4(ip)) => {
            if prefix > 32 {
                return false;
            }
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            (u32::from(net) & mask) == (u32::from(ip) & mask)
        }
        (IpAddr::V6(net), IpAddr::V6(ip)) => {
            if prefix > 128 {
                return false;
            }
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            (u128::from(net) & mask) == (u128::from(ip) & mask)
        }
        _ => false,
    }
}

fn ip_is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

fn inline_rule_matches(
    rule_type: &str,
    payload: &str,
    domain: Option<&str>,
    ip: Option<IpAddr>,
) -> bool {
    let rule_type = rule_type.trim().to_ascii_uppercase();
    let payload = payload.trim();
    let payload_lower = payload.to_ascii_lowercase();
    match rule_type.as_str() {
        "DOMAIN" => domain.is_some_and(|value| value == payload_lower),
        "DOMAIN-SUFFIX" => domain.is_some_and(|value| {
            value == payload_lower || value.ends_with(&format!(".{payload_lower}"))
        }),
        "DOMAIN-KEYWORD" => domain.is_some_and(|value| value.contains(&payload_lower)),
        "IP-CIDR" | "IP-CIDR6" | "IP6-CIDR" | "SRC-IP-CIDR" => {
            ip.is_some_and(|value| cidr_contains(payload, value))
        }
        "GEOIP" | "SRC-GEOIP" => {
            let upper = payload.trim().to_ascii_uppercase();
            if matches!(upper.as_str(), "LAN" | "PRIVATE") {
                ip.is_some_and(ip_is_local)
            } else {
                false
            }
        }
        _ => false,
    }
}

fn route_test(spec: &RuleSpec, profile: &RulePostprocessProfile, input: &str) -> Option<RouteTestResult> {
    let (raw, domain, ip, valid_input) = parse_route_probe(input)?;
    if !valid_input {
        return Some(RouteTestResult {
            input: raw,
            matched: false,
            target: None,
            rule: None,
            kind: Some("none".into()),
            entry_id: None,
            skipped_rulesets: 0,
            valid_input: false,
        });
    }
    let domain_ref = domain.as_deref();
    let mut skipped_rulesets = 0usize;
    let extra_rules: Vec<&str> = profile
        .extra_rules
        .iter()
        .map(|rule| rule.trim())
        .filter(|rule| !rule.is_empty())
        .collect();
    let mut extra_evaluated = false;
    let evaluate_extras = |extra_evaluated: &mut bool, skipped: &mut usize| -> Option<RouteTestResult> {
        if *extra_evaluated {
            return None;
        }
        *extra_evaluated = true;
        for rule in &extra_rules {
            let (rule_type, payload, target, options, ok) = parse_extra_rule_parts(rule);
            if !ok || matches!(rule_type.as_str(), "MATCH" | "FINAL") {
                continue;
            }
            let option_refs: Vec<&str> = options.iter().map(String::as_str).collect();
            if validate_rule_expression(&rule_type, &payload, &option_refs).is_err() {
                continue;
            }
            if inline_rule_matches(&rule_type, &payload, domain_ref, ip) {
                return Some(RouteTestResult {
                    input: raw.clone(),
                    matched: true,
                    target: Some(target),
                    rule: Some((*rule).to_string()),
                    kind: Some("extra".into()),
                    entry_id: None,
                    skipped_rulesets: *skipped,
                    valid_input,
                });
            }
        }
        None
    };
    for entry in &spec.entries {
        if !entry.enabled {
            continue;
        }
        if !entry.kind.trim().eq_ignore_ascii_case("inline") {
            skipped_rulesets += 1;
            continue;
        }
        let value = entry.value.trim();
        let (rule_type, payload, options) = parse_inline_parts(value);
        if matches!(rule_type.as_str(), "MATCH" | "FINAL") {
            if let Some(result) = evaluate_extras(&mut extra_evaluated, &mut skipped_rulesets) {
                return Some(result);
            }
            return Some(RouteTestResult {
                input: raw.clone(),
                matched: true,
                target: Some(entry.target.trim().to_string()),
                rule: Some(value.to_string()),
                kind: Some("final".into()),
                entry_id: Some(entry.id.clone()),
                skipped_rulesets,
                valid_input,
            });
        }
        let option_refs: Vec<&str> = options.iter().map(String::as_str).collect();
        if validate_rule_expression(&rule_type, &payload, &option_refs).is_ok()
            && inline_rule_matches(&rule_type, &payload, domain_ref, ip)
        {
            return Some(RouteTestResult {
                input: raw.clone(),
                matched: true,
                target: Some(entry.target.trim().to_string()),
                rule: Some(value.to_string()),
                kind: Some("inline".into()),
                entry_id: Some(entry.id.clone()),
                skipped_rulesets,
                valid_input,
            });
        }
    }
    if let Some(result) = evaluate_extras(&mut extra_evaluated, &mut skipped_rulesets) {
        return Some(result);
    }
    Some(RouteTestResult {
        input: raw,
        matched: false,
        target: None,
        rule: None,
        kind: Some("none".into()),
        entry_id: None,
        skipped_rulesets,
        valid_input,
    })
}

pub fn build_preview(
    spec: &RuleSpec,
    profile: &RulePostprocessProfile,
    route_input: Option<&str>,
) -> RulePreview {
    let validation = validate_spec(spec, profile);
    let totals = validation.stats.clone();
    let entries: Vec<PreviewEntry> = spec
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let raw_kind = entry.kind.trim().to_ascii_lowercase();
            let entry_kind = if raw_kind == "inline" {
                "inline"
            } else if raw_kind == "ruleset" {
                "ruleset"
            } else {
                "url"
            };
            let is_inline = entry_kind == "inline";
            let mut rule_type = String::new();
            let mut is_final = false;
            if is_inline {
                let (parsed_type, payload, options) = parse_inline_parts(entry.value.trim());
                is_final = matches!(parsed_type.as_str(), "MATCH" | "FINAL")
                    && payload.is_empty()
                    && options.iter().all(|opt| opt.trim().is_empty());
                rule_type = parsed_type;
            }
            PreviewEntry {
                id: entry.id.clone(),
                order: index + 1,
                target: entry.target.trim().to_string(),
                value: entry.value.trim().to_string(),
                kind: entry_kind.to_string(),
                enabled: entry.enabled,
                rule_type,
                is_final,
            }
        })
        .collect();
    let final_entry = entries
        .iter()
        .find(|entry| entry.enabled && entry.kind == "inline" && entry.is_final)
        .cloned();
    let extra_rules: Vec<String> = profile
        .extra_rules
        .iter()
        .map(|rule| rule.trim().to_string())
        .filter(|rule| !rule.is_empty())
        .collect();
    let format = effective_naming_format(profile);
    let mut dynamic_groups_hint: Vec<String> = regions::all_regions()
        .iter()
        .filter(|region| profile.region_groups_enabled && region.priority <= 3)
        .take(12)
        .map(|region| {
            format
                .replace("{flag}", &region.flag)
                .replace("{name_en}", &region.name_en)
                .replace("{name}", &region.name_zh)
                .replace("{iso}", &region.iso2)
        })
        .collect();
    if profile.region_groups_enabled && profile.region_fallback_enabled {
        let fallback = profile.region_fallback_name.trim();
        if !fallback.is_empty() {
            dynamic_groups_hint.push(fallback.to_string());
        }
    }
    RulePreview {
        rendered_ini: render_ini_from_spec(spec),
        entries,
        groups: spec.groups.clone(),
        extra_rules,
        final_entry,
        totals,
        dynamic_groups_hint,
        route_test: route_input.and_then(|input| route_test(spec, profile, input)),
        validation,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceItem {
    pub kind: String,
    pub label: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityFinding {
    pub id: String,
    pub count: usize,
    pub evidence: Vec<EvidenceItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegionSplit {
    pub iso2: String,
    pub name_zh: String,
    pub name_en: String,
    pub flag: String,
    pub kind: String,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub selectors: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<EvidenceItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TargetRole {
    pub target: String,
    pub role: String,
    pub count: usize,
    pub group_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrafficSummary {
    pub total: usize,
    pub proxy: usize,
    pub direct: usize,
    pub reject: usize,
    pub unknown: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RoutingAnalysis {
    pub final_target: String,
    pub final_role: String,
    pub china_mode: String,
    #[serde(default)]
    pub china_direct: Vec<EvidenceItem>,
    #[serde(default)]
    pub china_proxy: Vec<EvidenceItem>,
    #[serde(default)]
    pub region_splits: Vec<RegionSplit>,
    #[serde(default)]
    pub targets: Vec<TargetRole>,
    pub traffic: TrafficSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InspectedEntry {
    pub id: String,
    pub kind: String,
    pub target: String,
    pub value: String,
    pub rule_type: String,
    pub payload: String,
    pub source_label: String,
    pub enabled: bool,
    pub role: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InspectedGroup {
    pub name: String,
    pub kind: String,
    pub role: String,
    #[serde(default)]
    pub members: Vec<String>,
    #[serde(default)]
    pub test_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InspectionSummary {
    pub format: String,
    pub total_entries: usize,
    pub enabled_entries: usize,
    pub ruleset_count: usize,
    pub inline_count: usize,
    pub extra_count: usize,
    pub group_count: usize,
    pub final_target: String,
    pub final_role: String,
    #[serde(default)]
    pub dynamic_features: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic_policy: Option<PolicyInspection>,
    pub entries_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleInspection {
    pub target_kind: String,
    pub name: String,
    pub status: String,
    pub rule_id: String,
    pub summary: InspectionSummary,
    #[serde(default)]
    pub capabilities: Vec<CapabilityFinding>,
    pub routing: RoutingAnalysis,
    #[serde(default)]
    pub groups: Vec<InspectedGroup>,
    #[serde(default)]
    pub entries: Vec<InspectedEntry>,
}

#[derive(Debug, Clone)]
struct AnalysisItem {
    id: String,
    kind: String,
    target: String,
    value: String,
    rule_type: String,
    payload: String,
    source_label: String,
    enabled: bool,
    is_final: bool,
}

#[derive(Debug, Default)]
struct AnalysisData {
    format: String,
    items: Vec<AnalysisItem>,
    groups: Vec<RuleGroupSpec>,
    dynamic_names: HashSet<String>,
    policy: Option<RegionPolicyConfig>,
}

impl AnalysisData {
    fn managed(
        spec: &RuleSpec,
        profile: &RulePostprocessProfile,
        settings: &RuntimeSettings,
        items: Vec<AnalysisItem>,
    ) -> Self {
        Self {
            format: "ini".into(),
            items,
            groups: spec.groups.clone(),
            dynamic_names: possible_dynamic_region_names(profile),
            policy: Some(RegionPolicyConfig::from_profile(profile, settings)),
        }
    }
}

fn source_label_for_url(raw: &str) -> String {
    if let Ok(parsed) = url::Url::parse(raw) {
        if let Some(last) = parsed.path().split('/').rfind(|part| !part.is_empty()) {
            return last.to_string();
        }
        if let Some(host) = parsed.host_str() {
            return host.to_string();
        }
    }
    raw.to_string()
}

struct InspectionLinks<'a> {
    db: &'a crate::db::GuardDatabase,
    base: String,
    public_only: bool,
}

impl InspectionLinks<'_> {
    fn rule_set_urls(&self, spec: &RuleSpec) -> HashMap<String, String> {
        // Disabled entries are visible in the report too. Only read their formats, never the lists.
        let mut ids: Vec<_> = spec.entries.iter()
            .filter(|entry| entry.kind.trim().eq_ignore_ascii_case("ruleset"))
            .map(|entry| entry.value.trim().to_ascii_lowercase())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        // Pasted INIs can exceed the editor's entry limit. Bound SQL parameters per query.
        let mut urls = HashMap::new();
        for batch in ids.chunks(MAX_RULE_ENTRIES) {
            let behaviors = self.db.rule_set_behaviors(batch, self.public_only).unwrap_or_default();
            for (id, behavior) in behaviors {
                let url = crate::rule_sets::ini_rule_set_url(&self.base, &id, &behavior);
                urls.insert(id, url);
            }
        }
        urls
    }
}

fn build_spec_items(
    spec: &RuleSpec,
    profile: Option<&RulePostprocessProfile>,
    links: Option<&InspectionLinks<'_>>,
) -> Vec<AnalysisItem> {
    let urls = links.map(|links| links.rule_set_urls(spec)).unwrap_or_default();
    let mut items = Vec::new();
    for (index, entry) in spec.entries.iter().enumerate() {
        let id = if entry.id.trim().is_empty() {
            format!("e{}", index + 1)
        } else {
            entry.id.trim().to_string()
        };
        let raw_kind = entry.kind.trim().to_ascii_lowercase();
        let is_inline = raw_kind == "inline";
        let is_ruleset = raw_kind == "ruleset";
        let mut item = AnalysisItem {
            id,
            kind: if is_inline { "inline" } else { "ruleset" }.to_string(),
            target: entry.target.trim().to_string(),
            value: entry.value.trim().to_string(),
            rule_type: String::new(),
            payload: String::new(),
            source_label: String::new(),
            enabled: entry.enabled,
            is_final: false,
        };
        if is_inline {
            let (rule_type, payload, options) = parse_inline_parts(&item.value);
            item.is_final = matches!(rule_type.as_str(), "MATCH" | "FINAL")
                && payload.is_empty()
                && options.iter().all(|opt| opt.trim().is_empty());
            item.rule_type = rule_type;
            item.payload = payload;
            item.source_label = item.value.clone();
        } else if is_ruleset {
            item.rule_type = "RULE-SET".into();
            item.payload = item.value.clone();
            if let Some(url) = urls.get(&item.value.to_ascii_lowercase()) {
                item.value.clone_from(url);
                item.source_label.clone_from(url);
            } else {
                item.source_label = format!("ruleset:{}", item.value);
            }
        } else {
            item.source_label = source_label_for_url(&item.value);
        }
        items.push(item);
    }
    if let Some(profile) = profile {
        for (index, raw) in profile.extra_rules.iter().enumerate() {
            let rule = raw.trim();
            if rule.is_empty() {
                continue;
            }
            let (rule_type, payload, target, _options, _ok) = parse_extra_rule_parts(rule);
            items.push(AnalysisItem {
                id: format!("extra-{}", index + 1),
                kind: "extra".into(),
                target,
                value: rule.to_string(),
                rule_type,
                payload,
                source_label: rule.to_string(),
                enabled: true,
                is_final: false,
            });
        }
    }
    items
}

fn parse_external_rule_line(line: &str, id: String) -> Option<AnalysisItem> {
    let trimmed = line.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with(';')
        || trimmed.starts_with("//")
    {
        return None;
    }
    let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
    if parts.len() < 2 {
        return None;
    }
    let rule_type = parts[0].to_ascii_uppercase();
    if rule_type.is_empty()
        || !rule_type
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return None;
    }
    let (payload, target, is_final) = if matches!(rule_type.as_str(), "MATCH" | "FINAL") {
        (String::new(), parts.get(1).copied().unwrap_or("").to_string(), true)
    } else if matches!(rule_type.as_str(), "AND" | "OR" | "NOT") {
        let target = parts.last().copied().unwrap_or("").to_string();
        let payload = if parts.len() > 2 {
            parts[1..parts.len() - 1].join(",")
        } else {
            String::new()
        };
        (payload, target, false)
    } else if parts.len() >= 3 {
        (parts[1].to_string(), parts[2].to_string(), false)
    } else {
        (parts[1].to_string(), String::new(), false)
    };
    Some(AnalysisItem {
        id,
        kind: "rule".into(),
        target,
        value: trimmed.to_string(),
        rule_type,
        payload,
        source_label: trimmed.to_string(),
        enabled: true,
        is_final,
    })
}

fn yaml_get<'a>(map: &'a serde_yaml::Mapping, key: &str) -> Option<&'a serde_yaml::Value> {
    map.get(serde_yaml::Value::String(key.to_string()))
}

fn parse_clash_yaml_content(content: &str) -> Option<(Vec<AnalysisItem>, Vec<RuleGroupSpec>)> {
    let value: serde_yaml::Value = serde_yaml::from_str(content).ok()?;
    let root = value.as_mapping()?;
    let rules = yaml_get(root, "rules").and_then(serde_yaml::Value::as_sequence)?;
    let mut items = Vec::new();
    for (index, rule_value) in rules.iter().enumerate() {
        let Some(line) = rule_value.as_str() else {
            continue;
        };
        if let Some(item) = parse_external_rule_line(line, format!("r{}", index + 1)) {
            items.push(item);
        }
    }
    let mut groups = Vec::new();
    if let Some(seq) = yaml_get(root, "proxy-groups").and_then(serde_yaml::Value::as_sequence) {
        for group_value in seq {
            let Some(map) = group_value.as_mapping() else {
                continue;
            };
            let name = yaml_get(map, "name")
                .and_then(serde_yaml::Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let kind = yaml_get(map, "type")
                .and_then(serde_yaml::Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if name.is_empty() {
                continue;
            }
            let members = yaml_get(map, "proxies")
                .and_then(serde_yaml::Value::as_sequence)
                .map(|seq| {
                    seq.iter()
                        .filter_map(serde_yaml::Value::as_str)
                        .map(|member| format!("[]{}", member.trim()))
                        .collect()
                })
                .unwrap_or_default();
            let test_url = yaml_get(map, "url")
                .and_then(serde_yaml::Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let interval = yaml_get(map, "interval")
                .and_then(serde_yaml::Value::as_u64)
                .map(|value| value as u32);
            let timeout = yaml_get(map, "timeout")
                .and_then(serde_yaml::Value::as_u64)
                .map(|value| value as u32);
            let tolerance = yaml_get(map, "tolerance")
                .and_then(serde_yaml::Value::as_u64)
                .map(|value| value as u32);
            groups.push(RuleGroupSpec {
                name,
                kind,
                members,
                test_url,
                interval,
                timeout,
                tolerance,
                raw: String::new(),
            });
        }
    }
    if items.is_empty() && groups.is_empty() {
        return None;
    }
    Some((items, groups))
}

fn resolve_target_role(
    name: &str,
    groups: &HashMap<&str, &RuleGroupSpec>,
    dynamic_names: &HashSet<String>,
    visited: &mut HashSet<String>,
) -> &'static str {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "unknown";
    }
    match trimmed.to_ascii_uppercase().as_str() {
        "DIRECT" | "PASS" | "COMPATIBLE" | "RETURN" => return "direct",
        "REJECT" | "REJECT-DROP" => return "reject",
        _ => {}
    }
    if !visited.insert(trimmed.to_string()) {
        return "unknown";
    }
    if let Some(group) = groups.get(trimmed) {
        for token in &group.members {
            let token = token.trim();
            if token.is_empty() {
                continue;
            }
            if let Some(reference) = token.strip_prefix("[]") {
                let reference = reference.trim();
                if reference.is_empty() {
                    continue;
                }
                let role = resolve_target_role(reference, groups, dynamic_names, visited);
                if role != "unknown" {
                    return role;
                }
                return "proxy";
            }
            return "proxy";
        }
        return "unknown";
    }
    if crate::region_groups::region_for_group_name(trimmed).is_some() {
        return "proxy";
    }
    if dynamic_names.contains(trimmed) {
        return "proxy";
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.contains("直连") || trimmed.contains("国内") || lower.contains("direct") {
        return "direct";
    }
    if trimmed.contains("拦截")
        || trimmed.contains("广告")
        || trimmed.contains("净化")
        || lower.contains("reject")
        || lower.contains("adblock")
    {
        return "reject";
    }
    "proxy"
}

fn ascii_tokens(text: &str) -> HashSet<String> {
    let mut tokens = HashSet::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            tokens.insert(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.insert(current);
    }
    tokens
}

fn has_keyword(haystack: &str, tokens: &HashSet<String>, keyword: &str) -> bool {
    if keyword.is_ascii() && keyword.chars().count() <= 3 {
        tokens.contains(keyword)
    } else {
        haystack.contains(keyword)
    }
}

#[derive(Debug, Default, Deserialize)]
struct RuleCenterKeywords {
    #[serde(default)]
    capabilities: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    china_signals: Vec<String>,
}

fn keyword_data() -> &'static RuleCenterKeywords {
    static DATA: OnceLock<RuleCenterKeywords> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("rule_center_keywords.json")).unwrap_or_default()
    })
}

fn capability_keywords(id: &str) -> &'static [String] {
    keyword_data()
        .capabilities
        .get(id)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn matches_capability_keywords(haystack: &str, tokens: &HashSet<String>, id: &str) -> bool {
    capability_keywords(id)
        .iter()
        .any(|keyword| has_keyword(haystack, tokens, keyword))
}

fn is_china_signal(haystack: &str, tokens: &HashSet<String>) -> bool {
    if keyword_data()
        .china_signals
        .iter()
        .any(|keyword| haystack.contains(keyword.as_str()))
    {
        return true;
    }
    tokens.contains("cn")
        || tokens
            .iter()
            .any(|token| token.len() > 2 && token.ends_with("cn"))
}

impl AnalysisItem {
    // A deployment's public hostname must not influence capability or region detection.
    fn match_value(&self) -> &str {
        if self.kind == "ruleset" && self.rule_type == "RULE-SET" {
            &self.payload
        } else {
            &self.value
        }
    }
}

fn item_is_china(item: &AnalysisItem) -> bool {
    let rule_type = item.rule_type.to_ascii_uppercase();
    if matches!(rule_type.as_str(), "GEOIP" | "SRC-GEOIP" | "GEOSITE") {
        let payload = item.payload.trim().to_ascii_uppercase();
        if payload == "CN" || payload == "GEOLOCATION-CN" || payload.starts_with("CN,") {
            return true;
        }
    }
    let haystack = format!("{} {}", item.target, item.match_value()).to_ascii_lowercase();
    let tokens = ascii_tokens(&haystack);
    is_china_signal(&haystack, &tokens)
}

const CAPABILITY_ORDER: &[&str] = &[
    "adblock",
    "streaming",
    "ai",
    "telegram",
    "microsoft",
    "apple",
    "google",
    "gaming",
    "music",
    "download",
    "lan",
    "cloudflare",
    "china",
    "globalProxy",
    "extraRules",
];

fn add_capability_tag(tags: &mut Vec<&'static str>, tag: &'static str) {
    if !tags.contains(&tag) {
        tags.push(tag);
    }
}

fn detect_capability_tags(item: &AnalysisItem, role: &str) -> Vec<&'static str> {
    let haystack = format!("{} {}", item.target, item.match_value()).to_ascii_lowercase();
    let tokens = ascii_tokens(&haystack);
    let mut tags: Vec<&'static str> = Vec::new();
    if role == "reject" || matches_capability_keywords(&haystack, &tokens, "adblock") {
        add_capability_tag(&mut tags, "adblock");
    }
    if matches_capability_keywords(&haystack, &tokens, "streaming") {
        add_capability_tag(&mut tags, "streaming");
    }
    if matches_capability_keywords(&haystack, &tokens, "ai") {
        add_capability_tag(&mut tags, "ai");
    }
    if matches_capability_keywords(&haystack, &tokens, "telegram") {
        add_capability_tag(&mut tags, "telegram");
    }
    if matches_capability_keywords(&haystack, &tokens, "microsoft") {
        add_capability_tag(&mut tags, "microsoft");
    }
    if matches_capability_keywords(&haystack, &tokens, "apple") {
        add_capability_tag(&mut tags, "apple");
    }
    if matches_capability_keywords(&haystack, &tokens, "google") {
        add_capability_tag(&mut tags, "google");
    }
    if matches_capability_keywords(&haystack, &tokens, "gaming") {
        add_capability_tag(&mut tags, "gaming");
    }
    if matches_capability_keywords(&haystack, &tokens, "music") {
        add_capability_tag(&mut tags, "music");
    }
    if matches_capability_keywords(&haystack, &tokens, "download") {
        add_capability_tag(&mut tags, "download");
    }
    if matches_capability_keywords(&haystack, &tokens, "lan") {
        add_capability_tag(&mut tags, "lan");
    }
    if matches_capability_keywords(&haystack, &tokens, "cloudflare") {
        add_capability_tag(&mut tags, "cloudflare");
    }
    if item_is_china(item) {
        add_capability_tag(&mut tags, "china");
    }
    if (item.is_final && role == "proxy")
        || matches_capability_keywords(&haystack, &tokens, "globalProxy")
    {
        add_capability_tag(&mut tags, "globalProxy");
    }
    if item.kind == "extra" {
        add_capability_tag(&mut tags, "extraRules");
    }
    tags
}

fn evidence_for_item(item: &AnalysisItem) -> EvidenceItem {
    EvidenceItem {
        kind: item.kind.clone(),
        label: item.source_label.clone(),
        target: item.target.clone(),
        detail: String::new(),
    }
}

fn region_from_source(source_raw: &str) -> Option<&'static regions::RegionDef> {
    let path = if source_raw.contains("://") {
        url::Url::parse(source_raw)
            .ok()
            .map(|parsed| parsed.path().to_string())
            .unwrap_or_else(|| source_raw.to_string())
    } else {
        source_raw.to_string()
    };
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    for segment in segments.iter().rev() {
        let stem = segment
            .rsplit_once('.')
            .map(|(base, _)| base)
            .unwrap_or(segment);
        let lower = stem.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "list" | "ruleset" | "clash" | "rules" | "proxy" | "direct" | "final" | "master"
                | "main" | "config" | "online" | "full" | "cf"
        ) {
            continue;
        }
        let cleaned = stem.replace(['_', '-'], " ");
        if crate::regions::is_non_region_group_hint(&cleaned) {
            continue;
        }
        if let Some(matched) = regions::classify_name(&cleaned) {
            return Some(matched.region);
        }
    }
    None
}

struct RegionAcc {
    region: &'static regions::RegionDef,
    targets: Vec<String>,
    selectors: Vec<String>,
    evidence: Vec<EvidenceItem>,
    routed: bool,
}

fn add_region_evidence(
    map: &mut BTreeMap<String, RegionAcc>,
    region: &'static regions::RegionDef,
    evidence: EvidenceItem,
    target: Option<String>,
    selector: Option<String>,
    routed: bool,
) {
    if region.iso2.eq_ignore_ascii_case("CN") {
        return;
    }
    let entry = map
        .entry(region.iso2.clone())
        .or_insert_with(|| RegionAcc {
            region,
            targets: Vec::new(),
            selectors: Vec::new(),
            evidence: Vec::new(),
            routed: false,
        });
    if routed {
        entry.routed = true;
    }
    if let Some(target) = target {
        let target = target.trim();
        if !target.is_empty() && !entry.targets.contains(&target.to_string()) {
            entry.targets.push(target.to_string());
        }
    }
    if let Some(selector) = selector {
        let selector = selector.trim();
        if !selector.is_empty() && !entry.selectors.contains(&selector.to_string()) {
            entry.selectors.push(selector.to_string());
        }
    }
    if entry.evidence.len() < MAX_EVIDENCE_ITEMS {
        entry.evidence.push(evidence);
    }
}

fn record_capability(
    map: &mut BTreeMap<&'static str, (usize, Vec<EvidenceItem>)>,
    tag: &'static str,
    evidence: &EvidenceItem,
) {
    let entry = map.entry(tag).or_insert_with(|| (0, Vec::new()));
    entry.0 += 1;
    if entry.1.len() < MAX_EVIDENCE_ITEMS {
        entry.1.push(evidence.clone());
    }
}

fn analyze_data(
    data: AnalysisData,
    target_kind: &str,
    name: String,
    status: String,
    rule_id: String,
) -> RuleInspection {
    let AnalysisData {
        format,
        items,
        groups,
        dynamic_names,
        policy,
    } = data;
    let group_map: HashMap<&str, &RuleGroupSpec> = groups
        .iter()
        .filter(|group| !group.name.trim().is_empty())
        .map(|group| (group.name.trim(), group))
        .collect();
    let mut role_cache: HashMap<String, &'static str> = HashMap::new();
    let mut resolve_role = |target: &str| -> &'static str {
        let key = target.trim().to_string();
        if let Some(role) = role_cache.get(&key) {
            return role;
        }
        let mut visited = HashSet::new();
        let role = resolve_target_role(&key, &group_map, &dynamic_names, &mut visited);
        role_cache.insert(key, role);
        role
    };

    let mut capabilities_map: BTreeMap<&'static str, (usize, Vec<EvidenceItem>)> = BTreeMap::new();
    let mut tags_by_item: Vec<Vec<String>> = vec![Vec::new(); items.len()];
    let mut china_direct: Vec<EvidenceItem> = Vec::new();
    let mut china_proxy: Vec<EvidenceItem> = Vec::new();
    let mut region_map: BTreeMap<String, RegionAcc> = BTreeMap::new();

    for group in &groups {
        if let Some(region) = crate::region_groups::region_for_group_name(&group.name) {
            add_region_evidence(
                &mut region_map,
                region,
                EvidenceItem {
                    kind: "group".into(),
                    label: group.name.trim().to_string(),
                    target: String::new(),
                    detail: String::new(),
                },
                Some(group.name.trim().to_string()),
                None,
                false,
            );
        }
        for token in &group.members {
            if let Some(reference) = token.trim().strip_prefix("[]") {
                let reference = reference.trim();
                if reference.is_empty() {
                    continue;
                }
                if let Some(region) = crate::region_groups::region_for_group_name(reference) {
                    add_region_evidence(
                        &mut region_map,
                        region,
                        EvidenceItem {
                            kind: "selector".into(),
                            label: group.name.trim().to_string(),
                            target: reference.to_string(),
                            detail: String::new(),
                        },
                        None,
                        Some(group.name.trim().to_string()),
                        false,
                    );
                }
            }
        }
    }
    let dynamic_policy = policy.map(|policy| {
        let selectors = policy.configured_selectors(
            groups
                .iter()
                .map(|group| (group.name.as_str(), group.kind.as_str())),
        );
        for (selector, codes) in &selectors {
            for code in codes {
                if let Some(region) = regions::region_by_iso2(code) {
                    add_region_evidence(
                        &mut region_map,
                        region,
                        EvidenceItem {
                            kind: "selector".into(),
                            label: selector.to_string(),
                            target: region.name_zh.clone(),
                            detail: String::new(),
                        },
                        None,
                        Some(selector.to_string()),
                        false,
                    );
                }
            }
        }
        policy.inspect(selectors.len())
    });

    for (index, item) in items.iter().enumerate() {
        if !item.enabled {
            continue;
        }
        let role = resolve_role(&item.target);
        let tags = detect_capability_tags(item, role);
        let evidence = evidence_for_item(item);
        for tag in &tags {
            record_capability(&mut capabilities_map, tag, &evidence);
            tags_by_item[index].push((*tag).to_string());
        }
        if item_is_china(item) {
            if role == "direct" && china_direct.len() < MAX_EVIDENCE_ITEMS {
                china_direct.push(evidence.clone());
            } else if role == "proxy" && china_proxy.len() < MAX_EVIDENCE_ITEMS {
                china_proxy.push(evidence.clone());
            }
        }
        let target_region = group_map
            .get(item.target.trim())
            .and_then(|group| crate::region_groups::region_for_group_name(&group.name))
            .or_else(|| {
                if regions::leading_flag(&item.target).is_some() {
                    crate::region_groups::region_for_group_name(&item.target)
                } else {
                    None
                }
            });
        if let Some(region) = target_region {
            add_region_evidence(
                &mut region_map,
                region,
                evidence.clone(),
                Some(item.target.clone()),
                None,
                true,
            );
        }
        let rule_type = item.rule_type.to_ascii_uppercase();
        let payload_trimmed = item.payload.trim();
        if matches!(rule_type.as_str(), "GEOIP" | "SRC-GEOIP" | "GEOSITE") && !payload_trimmed.is_empty() {
            let code = payload_trimmed
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches(|ch| ch == '-' || ch == '_')
                .to_ascii_uppercase();
            if let Some(region) = regions::region_by_iso2(&code) {
                add_region_evidence(
                    &mut region_map,
                    region,
                    evidence.clone(),
                    Some(item.target.clone()),
                    None,
                    true,
                );
            }
        }
        if rule_type == "RULE-SET"
            && !payload_trimmed.is_empty()
            && !item.target.is_empty()
            && let Some(cleaned_region) = crate::region_groups::region_for_group_name(payload_trimmed)
        {
            add_region_evidence(
                &mut region_map,
                cleaned_region,
                evidence.clone(),
                Some(item.target.clone()),
                None,
                true,
            );
        }
        if item.kind == "ruleset"
            && let Some(region) = region_from_source(item.match_value())
        {
            add_region_evidence(
                &mut region_map,
                region,
                evidence.clone(),
                Some(item.target.clone()),
                None,
                true,
            );
        }
    }

    let capabilities: Vec<CapabilityFinding> = CAPABILITY_ORDER
        .iter()
        .filter_map(|id| {
            capabilities_map
                .remove(id)
                .map(|(count, evidence)| CapabilityFinding {
                    id: (*id).to_string(),
                    count,
                    evidence,
                })
        })
        .collect();

    let final_item = items
        .iter()
        .find(|item| item.enabled && item.is_final)
        .cloned();
    let final_target = final_item
        .as_ref()
        .map(|item| item.target.clone())
        .unwrap_or_default();
    let final_role = if final_target.is_empty() {
        "none".to_string()
    } else {
        resolve_role(&final_target).to_string()
    };

    let mut target_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut traffic = TrafficSummary::default();
    let mut enabled_items = 0usize;
    let mut ruleset_count = 0usize;
    let mut inline_count = 0usize;
    let mut extra_count = 0usize;
    for item in &items {
        if !item.enabled {
            continue;
        }
        enabled_items += 1;
        match item.kind.as_str() {
            "ruleset" => ruleset_count += 1,
            "inline" => inline_count += 1,
            "extra" => extra_count += 1,
            _ => {}
        }
        let role = resolve_role(&item.target);
        match role {
            "proxy" => traffic.proxy += 1,
            "direct" => traffic.direct += 1,
            "reject" => traffic.reject += 1,
            _ => traffic.unknown += 1,
        }
        traffic.total += 1;
        let target = item.target.trim();
        if !target.is_empty() {
            *target_counts.entry(target.to_string()).or_insert(0) += 1;
        }
    }
    let mut targets: Vec<TargetRole> = target_counts
        .into_iter()
        .map(|(target, count)| {
            let role = resolve_role(&target).to_string();
            let group_kind = group_map
                .get(target.as_str())
                .map(|group| group.kind.clone())
                .unwrap_or_default();
            TargetRole {
                target,
                role,
                count,
                group_kind,
            }
        })
        .collect();
    targets.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.target.cmp(&right.target))
    });
    targets.truncate(40);

    let china_mode = if !china_direct.is_empty() && final_role == "proxy" {
        "china_direct_proxy_split"
    } else if !china_direct.is_empty() && final_role == "direct" {
        "china_direct_default"
    } else if china_direct.is_empty() && !china_proxy.is_empty() {
        "china_proxy"
    } else if china_direct.is_empty() && china_proxy.is_empty() && final_role == "proxy" {
        "global_proxy"
    } else if china_direct.is_empty() && china_proxy.is_empty() && final_role == "direct" {
        "global_direct"
    } else {
        "unknown"
    }
    .to_string();

    let mut region_splits: Vec<RegionSplit> = region_map
        .into_values()
        .map(|acc| {
            let kind = if acc.routed {
                "routed"
            } else if !acc.selectors.is_empty() {
                "selectable"
            } else {
                "group_only"
            };
            let mut targets = acc.targets;
            targets.truncate(12);
            let mut selectors = acc.selectors;
            selectors.truncate(12);
            RegionSplit {
                iso2: acc.region.iso2.clone(),
                name_zh: acc.region.name_zh.clone(),
                name_en: acc.region.name_en.clone(),
                flag: acc.region.flag.clone(),
                kind: kind.to_string(),
                targets,
                selectors,
                evidence: acc.evidence,
            }
        })
        .collect();
    region_splits.sort_by(|left, right| {
        let rank = |kind: &str| match kind {
            "routed" => 0,
            "selectable" => 1,
            _ => 2,
        };
        rank(&left.kind)
            .cmp(&rank(&right.kind))
            .then_with(|| left.iso2.cmp(&right.iso2))
    });
    region_splits.truncate(MAX_REGION_SPLITS);

    // Keep legacy clients in sync without a second list of feature conditions.
    let dynamic_features = dynamic_policy
        .iter()
        .flat_map(|policy| &policy.items)
        .map(|item| item.id.clone())
        .collect();

    let entries_truncated = items.len() > MAX_INSPECTION_ENTRIES;
    let entries: Vec<InspectedEntry> = items
        .iter()
        .enumerate()
        .take(MAX_INSPECTION_ENTRIES)
        .map(|(index, item)| InspectedEntry {
            id: item.id.clone(),
            kind: item.kind.clone(),
            target: item.target.clone(),
            value: item.value.clone(),
            rule_type: item.rule_type.clone(),
            payload: item.payload.clone(),
            source_label: item.source_label.clone(),
            enabled: item.enabled,
            role: resolve_role(&item.target).to_string(),
            tags: if item.enabled {
                tags_by_item.get(index).cloned().unwrap_or_default()
            } else {
                Vec::new()
            },
        })
        .collect();

    let inspected_groups: Vec<InspectedGroup> = groups
        .iter()
        .map(|group| InspectedGroup {
            name: group.name.clone(),
            kind: group.kind.clone(),
            role: resolve_role(&group.name).to_string(),
            members: group.members.clone(),
            test_url: group.test_url.clone(),
        })
        .collect();

    let summary = InspectionSummary {
        format,
        total_entries: items.len(),
        enabled_entries: enabled_items,
        ruleset_count,
        inline_count,
        extra_count,
        group_count: groups.len(),
        final_target: final_target.clone(),
        final_role: final_role.clone(),
        dynamic_features,
        dynamic_policy,
        entries_truncated,
    };

    RuleInspection {
        target_kind: target_kind.to_string(),
        name,
        status,
        rule_id,
        summary,
        capabilities,
        routing: RoutingAnalysis {
            final_target,
            final_role,
            china_mode,
            china_direct,
            china_proxy,
            region_splits,
            targets,
            traffic,
        },
        groups: inspected_groups,
        entries,
    }
}

fn inspect_dynamic_rule(
    rule: &DynamicRule,
    settings: &RuntimeSettings,
    links: Option<&InspectionLinks<'_>>,
) -> RuleInspection {
    let data = AnalysisData::managed(
        &rule.spec,
        &rule.profile,
        settings,
        build_spec_items(&rule.spec, Some(&rule.profile), links),
    );
    analyze_data(
        data,
        "internal",
        rule.name.clone(),
        rule.status.clone(),
        rule.id.clone(),
    )
}

fn inspect_external_content(
    content: &str,
    name: Option<&str>,
    links: Option<&InspectionLinks<'_>>,
) -> Result<RuleInspection, String> {
    let content = content.trim_start_matches('﻿');
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err("规则内容为空".into());
    }
    if trimmed.len() > MAX_EXTERNAL_CONTENT_BYTES {
        return Err("外部规则内容不能超过 1 MB".into());
    }
    let display_name = name.map(str::trim).unwrap_or("").to_string();
    if (trimmed.contains("rules:")
        || trimmed.contains("proxy-groups:")
        || trimmed.contains("proxies:"))
        && let Some((items, groups)) = parse_clash_yaml_content(trimmed)
        && !items.is_empty()
    {
        return Ok(analyze_data(
            AnalysisData {
                format: "clashYaml".into(),
                items,
                groups,
                ..Default::default()
            },
            "external",
            display_name,
            "external".into(),
            String::new(),
        ));
    }
    let looks_like_ini = trimmed.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("ruleset=")
            || line.starts_with("custom_proxy_group=")
            || line.starts_with("[custom]")
    });
    if looks_like_ini {
        let spec = parse_ini_content(trimmed)?;
        let groups = spec.groups.clone();
        let data = AnalysisData {
            format: "ini".into(),
            items: build_spec_items(&spec, None, links),
            groups,
            ..Default::default()
        };
        return Ok(analyze_data(
            data,
            "external",
            display_name,
            "external".into(),
            String::new(),
        ));
    }
    let mut items = Vec::new();
    for (index, line) in trimmed.lines().enumerate() {
        if let Some(item) = parse_external_rule_line(line, format!("r{}", index + 1)) {
            items.push(item);
        }
    }
    if items.is_empty() {
        return Err("无法识别规则内容（支持 INI、Clash YAML 与逐行规则）".into());
    }
    Ok(analyze_data(
        AnalysisData {
            format: "ruleList".into(),
            items,
            ..Default::default()
        },
        "external",
        display_name,
        "external".into(),
        String::new(),
    ))
}

// ---------------------------------------------------------------------------
// Admin API handlers
// ---------------------------------------------------------------------------

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::app::AppState;
use crate::models::{normalize_remote_configs_with_rules, RemoteConfigItem, RuntimeSettings};

fn err_response(status: StatusCode, msg: &str) -> Response {
    let msg = crate::i18n::localize(msg);
    (
        status,
        Json(serde_json::json!({ "error": msg })),
    )
        .into_response()
}

pub(crate) fn persist_rule_settings(state: &AppState, next: RuntimeSettings) -> Result<(), String> {
    state
        .db
        .save_settings(&next)
        .map_err(|error| error.to_string())?;
    state.set_settings(next);
    Ok(())
}

fn save_rule_revision(state: &AppState, rule: &DynamicRule, source: &str) -> Result<i64, String> {
    let snapshot_json = serde_json::to_string(rule)
        .map_err(|error| format!("序列化规则快照失败: {error}"))?;
    if snapshot_json.len() > MAX_RULE_REVISION_BYTES {
        return Err("规则快照过大，无法保存历史版本".to_string());
    }
    let rev_id = state
        .db
        .insert_rule_revision(&rule.id, &snapshot_json, source, crate::db::now_ms())
        .map_err(|error| format!("保存规则快照失败: {error}"))?;
    state
        .db
        .prune_rule_revisions(&rule.id, MAX_RULE_REVISIONS_PER_RULE)
        .map_err(|error| format!("清理历史规则快照失败: {error}"))?;
    Ok(rev_id)
}

fn rule_public_groups(settings: &RuntimeSettings, id: &str) -> Vec<String> {
    let mut groups = Vec::new();
    for item in &settings.remote_configs {
        if item.dynamic_rule_id.as_deref() == Some(id) && !groups.contains(&item.group) {
            groups.push(item.group.clone());
        }
    }
    groups
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleDetail {
    #[serde(flatten)]
    pub rule: DynamicRule,
    pub public_groups: Vec<String>,
    pub public_url: String,
    pub raw_url: String,
    pub rule_set_ids: Vec<String>,
    #[serde(default)]
    pub is_preset: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_channel: Option<crate::project_rules::Channel>,
    #[serde(default)]
    pub preset_modified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub status: String,
    pub public_enabled: bool,
    pub source: RuleSourceInfo,
    pub stats: RuleStats,
    pub updated_at: u64,
    pub published_at: Option<u64>,
    pub public_groups: Vec<String>,
    pub public_url: String,
    pub raw_url: String,
    pub rule_set_ids: Vec<String>,
    #[serde(default)]
    pub is_preset: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_channel: Option<crate::project_rules::Channel>,
    #[serde(default)]
    pub preset_modified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSourceOption {
    pub kind: String,
    pub label: String,
    pub group: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin_id: Option<String>,
}

/// 判断一条规则是否对应仓库 `rules/catalog.json` 中的预设规则，并返回 `(preset_id, channel)`。
fn resolve_rule_preset_target(
    settings: &RuntimeSettings,
    rule: &DynamicRule,
) -> Option<(String, crate::project_rules::Channel)> {
    if rule.id == default_rule_id() {
        return Some((
            default_rule_id().to_string(),
            crate::project_rules::Channel::Stable,
        ));
    }
    if let Some((preset_id, channel)) = crate::project_rules::split_route_id(&rule.id)
        && crate::project_rules::is_known_route(&preset_id)
    {
        return Some((preset_id, channel));
    }
    let url = rule.source.url.trim();
    if url.is_empty() {
        return None;
    }
    if let Some((item, channel, _)) = crate::project_rules::match_public_url(settings, url) {
        return Some((item.id, channel));
    }
    if let Some((preset_id, channel)) = crate::project_rules::parse_route_url(url)
        && crate::project_rules::is_known_route(&preset_id)
    {
        return Some((preset_id, channel));
    }
    None
}

fn raw_rule_url(settings: &RuntimeSettings, id: &str) -> String {
    let base = valid_public_base(settings).unwrap_or_default();
    format!("{base}{RAW_RULE_ROUTE_PREFIX}{id}.ini")
}

fn enabled_rule_set_ids(spec: &RuleSpec) -> Vec<String> {
    let mut seen = HashSet::new();
    spec.entries.iter()
        .filter(|entry| entry.enabled && entry.kind == "ruleset" && seen.insert(&entry.value))
        .map(|entry| entry.value.clone())
        .collect()
}

fn rule_detail(settings: &RuntimeSettings, rule: &DynamicRule) -> RuleDetail {
    let (preset_channel, preset_modified) = rule_preset_status(settings, rule);
    RuleDetail {
        rule: rule.clone(),
        public_groups: rule_public_groups(settings, &rule.id),
        public_url: dynamic_rule_public_url(&rule.id, settings),
        raw_url: raw_rule_url(settings, &rule.id),
        rule_set_ids: enabled_rule_set_ids(&rule.spec),
        is_preset: preset_channel.is_some(),
        preset_channel,
        preset_modified,
    }
}

fn specs_semantically_equal(a: &RuleSpec, b: &RuleSpec) -> bool {
    if a.options != b.options || a.groups != b.groups || a.entries.len() != b.entries.len() {
        return false;
    }
    a.entries.iter().zip(b.entries.iter()).all(|(left, right)| {
        left.target == right.target
            && left.value == right.value
            && left.kind == right.kind
            && left.enabled == right.enabled
    })
}

fn rule_preset_status(
    settings: &RuntimeSettings,
    rule: &DynamicRule,
) -> (Option<crate::project_rules::Channel>, bool) {
    let Some((preset_id, channel)) = resolve_rule_preset_target(settings, rule) else {
        return (None, false);
    };
    let Some((item, content)) = crate::project_rules::preset_source(settings, &preset_id, channel) else {
        return (Some(channel), false);
    };
    let Ok(spec) = preset_spec(&content, channel) else {
        return (Some(channel), true);
    };
    let baseline = crate::region_policy::normalize_rule_postprocess(RulePostprocessProfile::default())
        .unwrap_or_default();
    let legacy_description = preset_id == crate::project_rules::legacy::RULE
        && LEGACY_DEFAULT_RULE_DESCRIPTIONS.contains(&rule.description.as_str());
    let modified = rule.name != channel.display_name(&item.label)
        || (rule.description != item.description && !legacy_description)
        || !specs_semantically_equal(&rule.spec, &spec)
        || rule.profile != baseline;
    (Some(channel), modified)
}

fn rule_summary(settings: &RuntimeSettings, rule: &DynamicRule) -> RuleSummary {
    let (preset_channel, preset_modified) = rule_preset_status(settings, rule);
    RuleSummary {
        id: rule.id.clone(),
        name: rule.name.clone(),
        description: rule.description.clone(),
        status: rule.status.clone(),
        public_enabled: rule.public_enabled,
        source: rule.source.clone(),
        stats: spec_stats(&rule.spec, &rule.profile),
        updated_at: rule.updated_at,
        published_at: rule.published_at,
        public_groups: rule_public_groups(settings, &rule.id),
        public_url: dynamic_rule_public_url(&rule.id, settings),
        raw_url: raw_rule_url(settings, &rule.id),
        rule_set_ids: enabled_rule_set_ids(&rule.spec),
        is_preset: preset_channel.is_some(),
        preset_channel,
        preset_modified,
    }
}

fn normalize_source(mut source: RuleSourceInfo) -> RuleSourceInfo {
    source.kind = source.kind.trim().to_ascii_lowercase();
    if !matches!(source.kind.as_str(), "builtin" | "remote" | "manual" | "default") {
        source.kind = "manual".into();
    }
    source.label = source.label.trim().chars().take(120).collect();
    source.group = source.group.trim().chars().take(60).collect();
    source.url = source.url.trim().to_string();
    source.builtin_id = source
        .builtin_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    source
}

fn initial_dynamic_profile(settings: &RuntimeSettings) -> RulePostprocessProfile {
    let mut profile = settings.rule_postprocess.clone();
    profile.base_source = "builtin".into();
    profile.upstream_url.clear();
    crate::region_policy::normalize_rule_postprocess(profile).unwrap_or_default()
}

fn load_rule_set_ids(db: &crate::db::GuardDatabase) -> HashSet<String> {
    db.rule_set_ids().unwrap_or_default()
}

#[cfg(test)]
fn validation_with_name(
    spec: &RuleSpec,
    profile: &RulePostprocessProfile,
    name: Option<&str>,
) -> RuleValidation {
    validation_with_name_and_sets(spec, profile, name, None)
}

fn validation_with_name_and_sets(
    spec: &RuleSpec,
    profile: &RulePostprocessProfile,
    name: Option<&str>,
    known_rule_sets: Option<&HashSet<String>>,
) -> RuleValidation {
    let mut validation = validate_spec_with_rule_sets(spec, profile, known_rule_sets);
    if let Some(name) = name {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            validation.issues.insert(
                0,
                RuleIssue {
                    severity: "error".into(),
                    code: "name.required".into(),
                    params: BTreeMap::new(),
                    entry_id: None,
                    field: Some("name".into()),
                },
            );
        } else if trimmed.chars().count() > MAX_RULE_NAME_CHARS {
            let mut params = BTreeMap::new();
            params.insert("max".into(), MAX_RULE_NAME_CHARS.to_string());
            validation.issues.insert(
                0,
                RuleIssue {
                    severity: "error".into(),
                    code: "name.tooLong".into(),
                    params,
                    entry_id: None,
                    field: Some("name".into()),
                },
            );
        } else if trimmed.chars().any(char::is_control) {
            validation.issues.insert(
                0,
                RuleIssue {
                    severity: "error".into(),
                    code: "name.invalidChars".into(),
                    params: BTreeMap::new(),
                    entry_id: None,
                    field: Some("name".into()),
                },
            );
        }
        validation.ok = !validation.issues.iter().any(|item| item.severity == "error");
    }
    validation
}

fn normalize_public_group(raw: Option<&str>, fallback: &str) -> Result<String, String> {
    let group = raw.unwrap_or("").trim();
    let group = if group.is_empty() { fallback } else { group };
    if group.is_empty() {
        return Err("请填写规则配置分组".into());
    }
    if group.chars().count() > crate::models::MAX_REMOTE_CONFIG_GROUP_CHARS {
        return Err(format!(
            "规则配置分组不能超过 {} 个字符",
            crate::models::MAX_REMOTE_CONFIG_GROUP_CHARS
        ));
    }
    if group.chars().any(char::is_control) {
        return Err("规则配置分组不能包含控制字符".into());
    }
    Ok(group.to_string())
}

fn sync_public_entry(
    settings: &mut RuntimeSettings,
    rule: &DynamicRule,
    group: Option<&str>,
) -> Result<bool, String> {
    let canonical_url = dynamic_rule_route_path(&rule.id);
    let mut found = false;
    for item in settings.remote_configs.iter_mut() {
        if item.dynamic_rule_id.as_deref() == Some(rule.id.as_str()) {
            item.label = rule.name.clone();
            item.url = canonical_url.clone();
            if let Some(group) = group.map(str::trim).filter(|group| !group.is_empty()) {
                item.group = group.to_string();
            }
            found = true;
        }
    }
    if found {
        return Ok(true);
    }
    let group = normalize_public_group(group, DEFAULT_RULE_GROUP)?;
    settings.remote_configs.push(RemoteConfigItem {
        group,
        label: rule.name.clone(),
        url: canonical_url,
        tags: Vec::new(),
        is_default: false,
        builtin_id: None,
        dynamic_rule_id: Some(rule.id.clone()),
    });
    Ok(true)
}

fn finalize_remote_configs(settings: &mut RuntimeSettings) -> Result<(), String> {
    let items = std::mem::take(&mut settings.remote_configs);
    settings.remote_configs = normalize_remote_configs_with_rules(items, &settings.dynamic_rules)?;
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ParseRuleRequest {
    pub kind: String,
    pub label: String,
    pub group: String,
    pub url: String,
    pub builtin_id: Option<String>,
    pub content: Option<String>,
}

pub async fn list_rule_sources_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let mut sources: Vec<RuleSourceOption> = Vec::new();
    let mut seen_urls = HashSet::new();
    for item in &settings.remote_configs {
        if item.dynamic_rule_id.is_some() || item.builtin_id.is_some() {
            continue;
        }
        let url = item.url.trim().to_string();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        if !seen_urls.insert(url.clone()) {
            continue;
        }
        sources.push(RuleSourceOption {
            kind: "remote".into(),
            label: item.label.clone(),
            group: item.group.clone(),
            url,
            builtin_id: None,
        });
    }
    Json(serde_json::json!({
        "sources": sources,
        "defaultGroup": DEFAULT_RULE_GROUP,
    }))
    .into_response()
}

fn source_fetch_error_message(err: &reqwest::Error, fake_ip_hint: bool) -> String {
    if err.is_timeout() {
        if fake_ip_hint {
            "来源规则请求超时，容器 DNS 返回了本地代理 fake-IP；请为容器指定真实 DNS，或在网络设置中配置 http / socks5h 代理后重试".to_string()
        } else {
            "来源规则请求超时，请稍后重试".to_string()
        }
    } else if err.is_connect() {
        if fake_ip_hint {
            "无法连接来源规则服务器，容器 DNS 返回了本地代理 fake-IP，容器流量未接入该代理网络；请为容器指定真实 DNS，或在网络设置中配置 http / socks5h 代理".to_string()
        } else {
            "无法连接来源规则服务器，请检查网络后重试".to_string()
        }
    } else if fake_ip_hint {
        "来源规则请求失败，容器 DNS 返回了本地代理 fake-IP；请为容器指定真实 DNS，或在网络设置中配置 http / socks5h 代理".to_string()
    } else {
        "来源规则请求失败，请稍后重试".to_string()
    }
}

async fn fetch_source_rule_text(
    state: &AppState,
    raw_url: &str,
) -> Result<String, String> {
    let url = state
        .outbound
        .validate_target(raw_url)
        .map_err(|err| err.message().to_string())?;
    let resolved = state
        .outbound
        .check_resolved(&url)
        .await
        .map_err(|err| err.message().to_string())?;
    let fake_ip_hint = !state.outbound.proxy_active()
        && !resolved.is_empty()
        && resolved
            .iter()
            .all(|ip| crate::net_guard::is_fake_ip(*ip));
    let mut attempts = 0;
    let response = loop {
        attempts += 1;
        match state
            .outbound
            .get(&url)
            .map_err(|err| err.message().to_string())?
            .timeout(Duration::from_secs(8))
            .send()
            .await
        {
            Ok(response) => break response,
            // 外部规则源偶发连接复位或超时时自动重试一次。
            Err(_) if attempts < 2 => continue,
            Err(err) => return Err(source_fetch_error_message(&err, fake_ip_hint)),
        }
    };
    if !response.status().is_success() {
        return Err(format!(
            "来源规则服务器返回 HTTP {}",
            response.status().as_u16()
        ));
    }
    if let Some(length) = response.content_length()
        && length as usize > MAX_SOURCE_BYTES
    {
        return Err("来源规则内容超过 2 MB 限制".into());
    }
    let bytes = crate::net_guard::read_response_bytes_limited(response, MAX_SOURCE_BYTES)
        .await
        .map_err(|err| match err {
            crate::net_guard::ReadLimitedError::TooLarge => {
                "来源规则内容超过 2 MB 限制".to_string()
            }
            crate::net_guard::ReadLimitedError::Transport(e) => {
                source_fetch_error_message(&e, fake_ip_hint)
            }
        })?;
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

pub async fn parse_rule_source_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ParseRuleRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let kind = body.kind.trim().to_ascii_lowercase();
    let (source, text) = match kind.as_str() {
        "builtin" => {
            let id = body.builtin_id.as_deref().unwrap_or("").trim();
            let Some(rule) = crate::builtin_rules::rule_by_id(id) else {
                return err_response(StatusCode::BAD_REQUEST, "内置规则不存在");
            };
            let source = RuleSourceInfo {
                kind: "builtin".into(),
                label: if body.label.trim().is_empty() {
                    rule.label.to_string()
                } else {
                    body.label.trim().to_string()
                },
                group: if body.group.trim().is_empty() {
                    rule.group.to_string()
                } else {
                    body.group.trim().to_string()
                },
                url: crate::builtin_rules::public_config_url(rule, &settings),
                builtin_id: Some(rule.id.to_string()),
            };
            (source, rule.static_config.to_string())
        }
        "remote" => {
            let url = body.url.trim();
            if url.is_empty() {
                return err_response(StatusCode::BAD_REQUEST, "请填写来源规则地址");
            }
            match fetch_source_rule_text(&state, url).await {
                Ok(text) => {
                    let source = RuleSourceInfo {
                        kind: "remote".into(),
                        label: if body.label.trim().is_empty() {
                            source_label_for_url(url)
                        } else {
                            body.label.trim().to_string()
                        },
                        group: body.group.trim().to_string(),
                        url: url.to_string(),
                        builtin_id: None,
                    };
                    (source, text)
                }
                Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
            }
        }
        "content" | "manual" => {
            let content = body.content.unwrap_or_default();
            if content.len() > MAX_EXTERNAL_CONTENT_BYTES {
                return err_response(StatusCode::BAD_REQUEST, "外部规则内容不能超过 1 MB");
            }
            let source = RuleSourceInfo {
                kind: "manual".into(),
                label: body.label.trim().to_string(),
                group: body.group.trim().to_string(),
                url: String::new(),
                builtin_id: None,
            };
            (source, content)
        }
        _ => return err_response(StatusCode::BAD_REQUEST, "来源类型无效"),
    };
    let spec = match parse_ini_content(&text) {
        Ok(spec) => spec,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let spec = match normalize_rule_spec(spec) {
        Ok(spec) => spec,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let profile = initial_dynamic_profile(&settings);
    let validation = validate_spec(&spec, &profile);
    Json(serde_json::json!({
        "source": source,
        "spec": spec,
        "profile": profile,
        "validation": validation,
    }))
    .into_response()
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleCheckRequest {
    pub name: Option<String>,
    pub spec: RuleSpec,
    pub profile: Option<RulePostprocessProfile>,
    pub route_test: Option<String>,
}

pub async fn validate_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RuleCheckRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let profile = body
        .profile
        .unwrap_or_else(|| initial_dynamic_profile(&state.get_settings()));
    let validation = match normalize_rule_spec(body.spec) {
        Ok(spec) => {
            let normalized_profile =
                crate::region_policy::normalize_rule_postprocess(profile.clone())
                    .unwrap_or(profile);
            validation_with_name_and_sets(
                &spec,
                &normalized_profile,
                body.name.as_deref(),
                Some(&load_rule_set_ids(&state.db)),
            )
        }
        Err(reason) => {
            let mut params = BTreeMap::new();
            params.insert("reason".into(), reason);
            RuleValidation {
                ok: false,
                issues: vec![RuleIssue {
                    severity: "error".into(),
                    code: "spec.invalid".into(),
                    params,
                    entry_id: None,
                    field: None,
                }],
                stats: RuleStats {
                    entry_count: 0,
                    enabled_entries: 0,
                    url_entries: 0,
                    inline_entries: 0,
                    group_count: 0,
                    extra_rules: 0,
                },
            }
        }
    };
    Json(validation).into_response()
}

pub async fn preview_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RuleCheckRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let profile = body
        .profile
        .unwrap_or_else(|| initial_dynamic_profile(&state.get_settings()));
    let spec = match normalize_rule_spec(body.spec) {
        Ok(spec) => spec,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    // The INI only needs the static spec. Keep invalid policies available for diagnostics.
    let profile = crate::region_policy::normalize_rule_postprocess(profile.clone()).unwrap_or(profile);
    let mut preview = build_preview(&spec, &profile, body.route_test.as_deref());
    preview.validation = validation_with_name_and_sets(
        &spec,
        &profile,
        body.name.as_deref(),
        Some(&load_rule_set_ids(&state.db)),
    );
    Json(preview).into_response()
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleDraftRequest {
    pub name: String,
    pub description: String,
    pub source: RuleSourceInfo,
    pub spec: RuleSpec,
    pub profile: RulePostprocessProfile,
}

pub async fn list_rules_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let mut rules: Vec<RuleSummary> = settings
        .dynamic_rules
        .iter()
        .map(|rule| rule_summary(&settings, rule))
        .collect();
    rules.sort_by_key(|rule| std::cmp::Reverse(rule.updated_at));
    Json(serde_json::json!({ "rules": rules })).into_response()
}

pub async fn get_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let Some(rule) = settings.dynamic_rules.iter().find(|rule| rule.id == id) else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    Json(rule_detail(&settings, rule)).into_response()
}

pub async fn create_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RuleDraftRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    if settings.dynamic_rules.len() >= MAX_DYNAMIC_RULES {
        return err_response(StatusCode::BAD_REQUEST, "规则数量已达上限");
    }
    let name = match normalize_rule_name(&body.name) {
        Ok(name) => name,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let description = match normalize_rule_description(&body.description) {
        Ok(description) => description,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let spec = match normalize_rule_spec(body.spec) {
        Ok(spec) => spec,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let profile = match crate::region_policy::normalize_rule_postprocess(body.profile) {
        Ok(profile) => profile,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let existing: HashSet<String> = settings
        .dynamic_rules
        .iter()
        .map(|rule| rule.id.clone())
        .collect();
    let id = generate_rule_id(&name, &existing);
    let now = now_ms_u64();
    let rule = DynamicRule {
        id,
        name,
        description,
        status: "draft".into(),
        public_enabled: false,
        source: normalize_source(body.source),
        spec,
        profile,
        created_at: now,
        updated_at: now,
        published_at: None,
    };
    let rule = match normalize_dynamic_rule(rule, false) {
        Ok(rule) => rule,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    settings.dynamic_rules.push(rule.clone());
    if let Err(error) = persist_rule_settings(&state, settings.clone()) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule.create",
        &rule.id,
        &format!("entries={} groups={}", rule.spec.entries.len(), rule.spec.groups.len()),
    );
    Json(rule_detail(&settings, &rule)).into_response()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleExportPayload {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub exported_at: u64,
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub source: RuleSourceInfo,
    pub spec: RuleSpec,
    #[serde(default)]
    pub profile: RulePostprocessProfile,
}

pub fn build_rule_export_payload(rule: &DynamicRule) -> RuleExportPayload {
    RuleExportPayload {
        format: RULE_EXPORT_FORMAT.into(),
        version: RULE_EXPORT_VERSION,
        exported_at: now_ms_u64(),
        id: rule.id.clone(),
        name: rule.name.clone(),
        description: rule.description.clone(),
        tags: Vec::new(),
        source: rule.source.clone(),
        spec: rule.spec.clone(),
        profile: rule.profile.clone(),
    }
}

pub fn parse_rule_import_payload(
    bytes: &[u8],
) -> Result<RuleExportPayload, (StatusCode, String)> {
    if bytes.len() > MAX_RULE_IMPORT_BYTES {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "导入规则文件不能超过 2 MB".into(),
        ));
    }
    let mut payload: RuleExportPayload = serde_json::from_slice(bytes).map_err(|err| {
        (
            StatusCode::BAD_REQUEST,
            format!("规则导入格式无效：{err}"),
        )
    })?;
    if payload.format != RULE_EXPORT_FORMAT {
        return Err((
            StatusCode::BAD_REQUEST,
            "不支持的规则导出格式，仅支持 subgate.rule".into(),
        ));
    }
    if payload.version != RULE_EXPORT_VERSION {
        return Err((
            StatusCode::BAD_REQUEST,
            "不支持的规则导出版本".into(),
        ));
    }
    if payload.tags.len() > MAX_RULE_IMPORT_TAGS {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("规则标签不能超过 {MAX_RULE_IMPORT_TAGS} 个"),
        ));
    }
    let mut clean_tags = Vec::with_capacity(payload.tags.len());
    for raw_tag in &payload.tags {
        let tag = raw_tag.trim();
        if tag.is_empty() {
            return Err((StatusCode::BAD_REQUEST, "规则标签不能为空".into()));
        }
        if tag.chars().count() > MAX_RULE_IMPORT_TAG_CHARS {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("规则标签不能超过 {MAX_RULE_IMPORT_TAG_CHARS} 个字符"),
            ));
        }
        if tag.chars().any(char::is_control) {
            return Err((StatusCode::BAD_REQUEST, "规则标签不能包含控制字符".into()));
        }
        clean_tags.push(tag.to_string());
    }
    payload.tags = clean_tags;
    payload.name = normalize_rule_name(&payload.name).map_err(|m| (StatusCode::BAD_REQUEST, m))?;
    payload.description = normalize_rule_description(&payload.description)
        .map_err(|m| (StatusCode::BAD_REQUEST, m))?;
    payload.spec = normalize_rule_spec(payload.spec).map_err(|m| (StatusCode::BAD_REQUEST, m))?;
    payload.profile = crate::region_policy::normalize_rule_postprocess(payload.profile)
        .map_err(|m| (StatusCode::BAD_REQUEST, m))?;
    payload.source = normalize_source(payload.source);
    Ok(payload)
}

fn create_draft_from_import(
    settings: &mut crate::models::RuntimeSettings,
    payload: RuleExportPayload,
    preferred_id: Option<&str>,
) -> Result<DynamicRule, (StatusCode, String)> {
    if settings.dynamic_rules.len() >= MAX_DYNAMIC_RULES {
        return Err((StatusCode::BAD_REQUEST, "规则数量已达上限".into()));
    }
    let existing: HashSet<String> = settings
        .dynamic_rules
        .iter()
        .map(|rule| rule.id.clone())
        .collect();
    let id = match preferred_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(desired) if is_valid_rule_id(desired) => {
            if existing.contains(desired) {
                return Err((StatusCode::CONFLICT, "规则库中已存在该预设规则".into()));
            }
            desired.to_string()
        }
        _ => generate_rule_id(&payload.name, &existing),
    };
    let now = now_ms_u64();
    let rule = DynamicRule {
        id,
        name: payload.name,
        description: payload.description,
        status: "draft".into(),
        public_enabled: false,
        source: payload.source,
        spec: payload.spec,
        profile: payload.profile,
        created_at: now,
        updated_at: now,
        published_at: None,
    };
    let rule = normalize_dynamic_rule(rule, false).map_err(|m| (StatusCode::BAD_REQUEST, m))?;
    settings.dynamic_rules.push(rule.clone());
    Ok(rule)
}

#[derive(Debug, Default, Deserialize)]
pub struct ExportRuleQuery {
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub ruleset_mode: Option<String>,
    #[serde(default)]
    pub bake_static: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleExportPreviewRequest {
    pub id: Option<String>,
    pub name: String,
    pub description: String,
    pub spec: RuleSpec,
    pub profile: RulePostprocessProfile,
    pub format: String,
    pub ruleset_mode: String,
    pub bake_static: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleExportPreviewResponse {
    pub format: String,
    pub filename: String,
    pub content: String,
    pub content_type: String,
    pub inlined_rule_sets: usize,
    pub baked_notes: Vec<String>,
    pub omitted_dynamic_policies: Vec<String>,
}

fn export_safe_slug(id: &str) -> String {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if safe.is_empty() { "rule".into() } else { safe }
}

fn removed_group_matches(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|pattern| {
        let pat = pattern.trim();
        if pat.is_empty() {
            return false;
        }
        let pat_chars: Vec<char> = pat.chars().collect();
        let val_chars: Vec<char> = name.chars().collect();
        let (mut pi, mut vi) = (0usize, 0usize);
        let mut star: Option<usize> = None;
        let mut star_match = 0usize;
        while vi < val_chars.len() {
            if pi < pat_chars.len() && pat_chars[pi] == val_chars[vi] {
                pi += 1;
                vi += 1;
            } else if pi < pat_chars.len() && pat_chars[pi] == '*' {
                star = Some(pi);
                pi += 1;
                star_match = vi;
            } else if let Some(idx) = star {
                pi = idx + 1;
                star_match += 1;
                vi = star_match;
            } else {
                return false;
            }
        }
        while pi < pat_chars.len() && pat_chars[pi] == '*' {
            pi += 1;
        }
        pi == pat_chars.len()
    })
}

fn build_removed_group_map(groups: &[RuleGroupSpec], patterns: &[String]) -> HashMap<String, String> {
    let mut removed: HashMap<String, String> = HashMap::new();
    if patterns.is_empty() {
        return removed;
    }
    for group in groups {
        let name = group.name.trim();
        if name.is_empty() || !removed_group_matches(patterns, name) {
            continue;
        }
        let fallback = group
            .members
            .iter()
            .filter_map(|m| m.trim().strip_prefix("[]"))
            .find(|m| !removed_group_matches(patterns, m))
            .unwrap_or("DIRECT")
            .to_string();
        removed.insert(name.to_string(), fallback);
    }
    let keys: Vec<String> = removed.keys().cloned().collect();
    for key in keys {
        let mut fallback = removed.get(&key).cloned().unwrap_or_else(|| "DIRECT".into());
        let mut visited = HashSet::new();
        while removed.contains_key(&fallback) && visited.insert(fallback.clone()) {
            fallback = removed.get(&fallback).cloned().unwrap_or_else(|| "DIRECT".into());
        }
        if !visited.insert(fallback.clone()) {
            fallback = "DIRECT".into();
        }
        removed.insert(key, fallback);
    }
    removed
}

pub(crate) fn valid_public_base(settings: &RuntimeSettings) -> Option<&str> {
    let base = settings.public_base_url.trim().trim_end_matches('/');
    (!base.is_empty()
        && url::Url::parse(base)
            .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some()))
    .then_some(base)
}

pub(crate) fn public_rule_base(
    state: &AppState,
    settings: &RuntimeSettings,
    headers: &HeaderMap,
    peer: IpAddr,
) -> Option<String> {
    valid_public_base(settings).map(str::to_owned).or_else(|| {
        let trusted = settings.trust_proxy && state.get_trusted_proxies().contains(peer);
        let origin = crate::proxy::request_origin(headers, trusted)?;
        crate::proxy::extract_url_origin(&origin)
    })
}

// The admin listener has a separate port. Match the base used by the rule editor and copy actions.
fn export_public_base(settings: &RuntimeSettings, headers: &HeaderMap, public_port: u16) -> Option<String> {
    if let Some(base) = valid_public_base(settings) {
        return Some(base.to_owned());
    }
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .and_then(crate::proxy::extract_url_origin)
        .or_else(|| crate::proxy::request_origin(headers, false))?;
    let mut url = url::Url::parse(&origin).ok()?;
    url.set_port(Some(public_port)).ok()?;
    Some(url.origin().ascii_serialization())
}

fn append_no_resolve_if_needed(rule: &str) -> String {
    let parts: Vec<&str> = rule.split(',').collect();
    if parts.len() < 2 {
        return rule.to_string();
    }
    let kind = parts[0].trim();
    if !(kind.eq_ignore_ascii_case("IP-CIDR")
        || kind.eq_ignore_ascii_case("IP-CIDR6")
        || kind.eq_ignore_ascii_case("IP6-CIDR")
        || kind.eq_ignore_ascii_case("GEOIP")
        || kind.eq_ignore_ascii_case("IP-ASN"))
    {
        return rule.to_string();
    }
    let has_nr = parts[2..]
        .iter()
        .any(|p| p.trim().eq_ignore_ascii_case("no-resolve"));
    if has_nr {
        rule.to_string()
    } else {
        format!("{},no-resolve", rule.trim_end())
    }
}

fn rewrite_rule_target(rule: &str, removed: &HashMap<String, String>) -> String {
    if removed.is_empty() {
        return rule.to_string();
    }
    let mut parts: Vec<&str> = rule.split(',').collect();
    if parts.len() < 2 {
        return rule.to_string();
    }
    let idx = crate::region_policy::rule_target_index(&parts);
    let target = parts[idx].trim();
    if let Some(replacement) = removed.get(target) {
        parts[idx] = replacement.as_str();
        parts.join(",")
    } else {
        rule.to_string()
    }
}

fn standalone_provider_name(raw_stem: &str, used_lower: &mut HashSet<String>) -> String {
    let sanitized: String = raw_stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    let trimmed = sanitized.trim_matches(['.', '-']);
    let base = if trimmed.is_empty() {
        "ruleset"
    } else if trimmed.len() > 64 {
        &trimmed[..64]
    } else {
        trimmed
    };
    let mut candidate = base.to_owned();
    let mut suffix = 2usize;
    while !used_lower.insert(candidate.to_ascii_lowercase()) {
        candidate = format!("{base}_{suffix}");
        suffix += 1;
    }
    candidate
}

pub(crate) fn rule_file_stem<'a>(name: &'a str, extensions: &[&str]) -> &'a str {
    match name.rsplit_once('.') {
        Some((stem, suffix)) if extensions.iter().any(|ext| suffix.eq_ignore_ascii_case(ext)) => stem,
        _ => name,
    }
}

fn url_provider_stem(raw_url: &str) -> &str {
    let without_query = raw_url.split(['?', '#']).next().unwrap_or(raw_url);
    let leaf = without_query.rsplit('/').next().unwrap_or("");
    rule_file_stem(leaf, &["list", "txt"])
}

fn collect_omitted_dynamic_policies(
    profile: &RulePostprocessProfile,
    format: &str,
) -> Vec<String> {
    if format == "json" {
        return Vec::new();
    }
    let mut omitted = Vec::new();
    if profile.region_groups_enabled {
        omitted.push("基于高可信服务器 IP 的动态地区分组（运行时自动生成）".into());
        if profile.region_prune_unused {
            omitted.push("自动裁剪无节点的空地区组".into());
        }
        if profile.region_fallback_enabled {
            omitted.push(format!(
                "兜底分组自动归集（{}）",
                profile.region_fallback_name.trim()
            ));
        }
    }
    if profile.auto_rename_nodes {
        let naming = match profile.node_rename_style {
            NodeRenameStyle::Numbered => "按真实服务器 IP 自动重命名节点",
            NodeRenameStyle::EntryPrefix => "在原节点名前标注服务器入口地区",
        };
        omitted.push(naming.into());
    }
    if profile.drop_direct_only_groups {
        omitted.push("运行时自动折叠仅含 DIRECT 的策略组".into());
    }
    if format == "ini" && profile.prevent_dns_leak {
        omitted.push("Clash fake-ip DNS 段注入与 RULE-SET no-resolve 运行时改写".into());
    }
    omitted
}

fn persist_imported_rule(
    state: &AppState,
    settings: &RuntimeSettings,
    rule: &DynamicRule,
) -> Result<(), (StatusCode, String)> {
    let mut presets = Vec::new();
    let mut seen = HashSet::new();
    for entry in &rule.spec.entries {
        if entry.kind != "ruleset" || !seen.insert(&entry.value) {
            continue;
        }
        if let Some((id, channel)) = crate::rule_sets::resolve_rule_set_preset_target(settings, &entry.value)
            && let Some(record) = crate::rule_sets::build_preset_baseline(settings, &id, channel)
        {
            presets.push(record);
        }
    }
    let inserted = state.db.save_settings_with_presets(settings, &presets)
        .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "规则集数量已达上限（最多 200 个）".to_string()))?;
    state.set_settings(settings.clone());
    if inserted > 0 { state.bump_rule_sets_revision(); }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn render_standalone_export(
    rule_id: &str,
    name: &str,
    description: &str,
    spec: &RuleSpec,
    profile: &RulePostprocessProfile,
    rule_sets: &HashMap<String, crate::rule_sets::RuleSetRecord>,
    base_url: Option<&str>,
    format: &str,
    ruleset_mode: &str,
    bake_static: bool,
) -> RuleExportPreviewResponse {
    let safe_id = export_safe_slug(rule_id);
    let fmt = match format.trim().to_ascii_lowercase().as_str() {
        "ini" => "ini",
        "clash" | "yaml" | "mihomo" => "clash",
        _ => "json",
    };
    let rs_mode = if ruleset_mode.trim().eq_ignore_ascii_case("url") {
        "url"
    } else {
        "inline"
    };
    if fmt == "json" {
        let now = now_ms_u64();
        let temp = DynamicRule {
            id: rule_id.to_string(),
            name: name.to_string(),
            description: description.to_string(),
            status: "draft".into(),
            public_enabled: false,
            source: RuleSourceInfo::default(),
            spec: spec.clone(),
            profile: profile.clone(),
            created_at: now,
            updated_at: now,
            published_at: None,
        };
        let payload = build_rule_export_payload(&temp);
        let content = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into());
        return RuleExportPreviewResponse {
            format: "json".into(),
            filename: format!("subgate-rule-{safe_id}.json"),
            content,
            content_type: "application/json; charset=utf-8".into(),
            inlined_rule_sets: 0,
            baked_notes: vec!["保留完整规则条目、策略组与 Subgate 动态策略配置".into()],
            omitted_dynamic_policies: Vec::new(),
        };
    }

    let mut baked_notes = Vec::new();
    let omitted = collect_omitted_dynamic_policies(profile, fmt);
    let removed_map = if bake_static {
        build_removed_group_map(&spec.groups, &profile.removed_groups)
    } else {
        HashMap::new()
    };
    if bake_static && !removed_map.is_empty() {
        baked_notes.push(format!("已静态剔除 {} 个指定隐藏策略组", removed_map.len()));
    }
    let extra_rules: Vec<String> = if bake_static {
        profile
            .extra_rules
            .iter()
            .map(|r| r.trim())
            .filter(|r| !r.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    if !extra_rules.is_empty() {
        baked_notes.push(format!("已写入 {} 条旧版内联规则", extra_rules.len()));
    }
    let mut inlined_sets = 0usize;
    let mut linked_sets = 0usize;

    if fmt == "ini" {
        let mut out = format!(
            "; Subgate standalone export: {}\n; Format: Subconverter INI\n[custom]\n",
            name.replace('\n', " ")
        );
        for extra in &spec.options.extra_lines {
            let line = extra.trim();
            if !line.is_empty() {
                out.push_str(line);
                out.push('\n');
            }
        }
        let mut extra_inserted = false;
        let emit_extras = |buf: &mut String| {
            for raw in &extra_rules {
                let rewritten = rewrite_rule_target(raw, &removed_map);
                let finalized = if bake_static && profile.prevent_dns_leak {
                    append_no_resolve_if_needed(&rewritten)
                } else {
                    rewritten
                };
                let (rt, payload, tgt, opts, ok) = parse_extra_rule_parts(&finalized);
                if ok && !tgt.is_empty() {
                    let mut expr = if matches!(rt.as_str(), "MATCH" | "FINAL") {
                        rt
                    } else if opts.is_empty() {
                        format!("{rt},{payload}")
                    } else {
                        format!("{rt},{payload},{}", opts.join(","))
                    };
                    if bake_static && profile.prevent_dns_leak {
                        expr = append_no_resolve_if_needed(&expr);
                    }
                    buf.push_str(&format!("ruleset={tgt},[]{expr}\n"));
                }
            }
        };
        for entry in &spec.entries {
            if !entry.enabled {
                continue;
            }
            let raw_target = entry.target.trim();
            let target = removed_map
                .get(raw_target)
                .map(String::as_str)
                .unwrap_or(raw_target);
            let value = entry.value.trim();
            match entry.kind.trim().to_ascii_lowercase().as_str() {
                "inline" => {
                    let clean = value.strip_prefix("[]").unwrap_or(value).trim();
                    let upper = clean.to_ascii_uppercase();
                    if !extra_inserted
                        && !extra_rules.is_empty()
                        && (matches!(upper.as_str(), "MATCH" | "FINAL")
                            || upper.starts_with("MATCH,")
                            || upper.starts_with("FINAL,"))
                    {
                        emit_extras(&mut out);
                        extra_inserted = true;
                    }
                    let line = if bake_static && profile.prevent_dns_leak {
                        append_no_resolve_if_needed(clean)
                    } else {
                        clean.to_string()
                    };
                    out.push_str(&format!("ruleset={target},[]{line}\n"));
                }
                "ruleset" => {
                    let id = value.to_ascii_lowercase();
                    if let Some(rs) = rule_sets.get(&id) {
                        if rs_mode == "url"
                            && rs.public_enabled
                            && let Some(base) = base_url
                        {
                            linked_sets += 1;
                            let url = crate::rule_sets::ini_rule_set_url(base, &rs.id, &rs.behavior);
                            out.push_str(&format!("ruleset={target},{url}\n"));
                        } else {
                            inlined_sets += 1;
                            for mut line in crate::rule_sets::to_classical_lines(rs) {
                                if bake_static && profile.prevent_dns_leak {
                                    line = append_no_resolve_if_needed(&line);
                                }
                                out.push_str(&format!("ruleset={target},[]{line}\n"));
                            }
                        }
                    }
                }
                _ => {
                    out.push_str(&format!("ruleset={target},{value}\n"));
                }
            }
        }
        if !extra_inserted && !extra_rules.is_empty() {
            emit_extras(&mut out);
        }
        out.push_str(&format!(
            "enable_rule_generator={}\noverwrite_original_rules={}\n",
            spec.options.enable_rule_generator, spec.options.overwrite_original_rules
        ));
        let clash_base = spec.options.clash_rule_base.trim();
        if !clash_base.is_empty() {
            out.push_str(&format!("clash_rule_base={clash_base}\n"));
        }
        for group in &spec.groups {
            let gname = group.name.trim();
            if removed_map.contains_key(gname) {
                continue;
            }
            let mut filtered = group.clone();
            filtered.members.retain(|m| {
                let target = m.trim().strip_prefix("[]").unwrap_or("");
                target.is_empty() || !removed_map.contains_key(target)
            });
            filtered.raw = serialize_group_raw(&filtered);
            if !filtered.raw.is_empty() {
                out.push_str(&format!("custom_proxy_group={}\n", filtered.raw));
            }
        }
        if inlined_sets > 0 {
            baked_notes.push(format!("已将 {} 个本地规则集全部内联展开", inlined_sets));
        }
        if linked_sets > 0 {
            baked_notes.push(format!("已引用 {} 个公开本地规则集地址", linked_sets));
        }
        if bake_static && profile.prevent_dns_leak {
            baked_notes.push("已为内联 IP/GEOIP/IP-ASN 规则补齐 no-resolve".into());
        }
        return RuleExportPreviewResponse {
            format: "ini".into(),
            filename: format!("subgate-rule-{safe_id}.ini"),
            content: out,
            content_type: "text/plain; charset=utf-8".into(),
            inlined_rule_sets: inlined_sets,
            baked_notes,
            omitted_dynamic_policies: omitted,
        };
    }

    // Clash / Mihomo standalone rule template YAML
    let mut root = serde_yaml::Mapping::new();
    if bake_static && profile.prevent_dns_leak {
        root.insert(
            serde_yaml::Value::String("dns".into()),
            crate::region_policy::build_default_fake_ip_dns(),
        );
        baked_notes.push("已内置默认 fake-ip DNS 段（含微信/QQ 回环例外）".into());
    }
    let mut groups_yaml = Vec::new();
    for group in &spec.groups {
        let gname = group.name.trim();
        if gname.is_empty() || removed_map.contains_key(gname) {
            continue;
        }
        let mut gm = serde_yaml::Mapping::new();
        gm.insert("name".into(), serde_yaml::Value::String(gname.to_string()));
        let kind = if group.kind.trim().is_empty() {
            "select"
        } else {
            group.kind.trim()
        };
        gm.insert("type".into(), serde_yaml::Value::String(kind.to_string()));
        let mut members = Vec::new();
        let mut regex_filters = Vec::new();
        for m in &group.members {
            let trimmed = m.trim();
            if let Some(ref_name) = trimmed.strip_prefix("[]") {
                if !removed_map.contains_key(ref_name) {
                    members.push(serde_yaml::Value::String(ref_name.to_string()));
                }
            } else if !trimmed.is_empty() {
                regex_filters.push(trimmed.to_string());
            }
        }
        if !members.is_empty() {
            gm.insert("proxies".into(), serde_yaml::Value::Sequence(members));
        }
        if !regex_filters.is_empty() {
            gm.insert("include-all".into(), serde_yaml::Value::Bool(true));
            gm.insert(
                "filter".into(),
                serde_yaml::Value::String(regex_filters.join("|")),
            );
        }
        if kind != "select" {
            let probe = if group.test_url.trim().is_empty() {
                "http://www.gstatic.com/generate_204"
            } else {
                group.test_url.trim()
            };
            gm.insert("url".into(), serde_yaml::Value::String(probe.to_string()));
            gm.insert(
                "interval".into(),
                serde_yaml::Value::Number(group.interval.unwrap_or(300).into()),
            );
            if let Some(timeout) = group.timeout.filter(|v| *v > 0) {
                gm.insert("timeout".into(), serde_yaml::Value::Number(timeout.into()));
            }
            if let Some(tol) = group.tolerance {
                gm.insert("tolerance".into(), serde_yaml::Value::Number(tol.into()));
            }
        }
        groups_yaml.push(serde_yaml::Value::Mapping(gm));
    }
    root.insert("proxy-groups".into(), serde_yaml::Value::Sequence(groups_yaml));

    let mut used_provider_names: HashSet<String> = HashSet::from(["geosite-cn".to_owned()]);
    let mut url_provider_map: HashMap<String, String> = HashMap::new();
    let mut local_provider_map: HashMap<String, String> = HashMap::new();
    let mut providers_yaml = serde_yaml::Mapping::new();
    let mut rules_yaml: Vec<serde_yaml::Value> = Vec::new();
    let mut extra_inserted = false;
    let mut geoip_cn_pos: Option<(usize, String)> = None;

    let push_extras = |list: &mut Vec<serde_yaml::Value>| {
        for raw in &extra_rules {
            let rewritten = rewrite_rule_target(raw, &removed_map);
            let finalized = if bake_static && profile.prevent_dns_leak {
                append_no_resolve_if_needed(&rewritten)
            } else {
                rewritten
            };
            list.push(serde_yaml::Value::String(finalized));
        }
    };

    for entry in &spec.entries {
        if !entry.enabled {
            continue;
        }
        let raw_target = entry.target.trim();
        let target = removed_map
            .get(raw_target)
            .map(String::as_str)
            .unwrap_or(raw_target);
        let value = entry.value.trim();
        match entry.kind.trim().to_ascii_lowercase().as_str() {
            "inline" => {
                let clean = value.strip_prefix("[]").unwrap_or(value).trim();
                let upper = clean.to_ascii_uppercase();
                if matches!(upper.as_str(), "MATCH" | "FINAL") {
                    if !extra_inserted && !extra_rules.is_empty() {
                        push_extras(&mut rules_yaml);
                        extra_inserted = true;
                    }
                    rules_yaml.push(serde_yaml::Value::String(format!("MATCH,{target}")));
                } else {
                    if geoip_cn_pos.is_none()
                        && let Some(rest) = upper.strip_prefix("GEOIP,")
                        && rest.split(',').next().is_some_and(|c| c.trim() == "CN")
                    {
                        geoip_cn_pos = Some((rules_yaml.len(), target.to_string()));
                    }
                    let base_line = if let Some(prefix) = clean
                        .strip_suffix(",no-resolve")
                        .filter(|p| p.contains(','))
                    {
                        format!("{prefix},{target},no-resolve")
                    } else {
                        format!("{clean},{target}")
                    };
                    let final_line = if bake_static && profile.prevent_dns_leak {
                        append_no_resolve_if_needed(&base_line)
                    } else {
                        base_line
                    };
                    rules_yaml.push(serde_yaml::Value::String(final_line));
                }
            }
            "ruleset" => {
                let id = value.to_ascii_lowercase();
                if let Some(rs) = rule_sets.get(&id) {
                    let pname = if let Some(existing) = local_provider_map.get(&id) {
                        existing.clone()
                    } else {
                        let name = standalone_provider_name(&rs.id, &mut used_provider_names);
                        let mut pm = serde_yaml::Mapping::new();
                        if rs_mode == "url"
                            && rs.public_enabled
                            && let Some(base) = base_url
                        {
                            linked_sets += 1;
                            pm.insert("type".into(), "http".into());
                            pm.insert("behavior".into(), serde_yaml::Value::String(rs.behavior.clone()));
                            pm.insert("format".into(), "text".into());
                            pm.insert(
                                "url".into(),
                                serde_yaml::Value::String(format!("{base}/rulesets/{}.list", rs.id)),
                            );
                            pm.insert("interval".into(), 86_400u32.into());
                        } else {
                            inlined_sets += 1;
                            let payload: Vec<serde_yaml::Value> =
                                crate::rule_sets::clean_entries(&rs.content)
                                    .into_iter()
                                    .map(serde_yaml::Value::String)
                                    .collect();
                            pm.insert("type".into(), "inline".into());
                            pm.insert("behavior".into(), serde_yaml::Value::String(rs.behavior.clone()));
                            pm.insert("payload".into(), serde_yaml::Value::Sequence(payload));
                        }
                        providers_yaml.insert(
                            serde_yaml::Value::String(name.clone()),
                            serde_yaml::Value::Mapping(pm),
                        );
                        local_provider_map.insert(id, name.clone());
                        name
                    };
                    let rule_line = if bake_static
                        && profile.prevent_dns_leak
                        && !rs.behavior.eq_ignore_ascii_case("domain")
                    {
                        format!("RULE-SET,{pname},{target},no-resolve")
                    } else {
                        format!("RULE-SET,{pname},{target}")
                    };
                    rules_yaml.push(serde_yaml::Value::String(rule_line));
                }
            }
            _ => {
                let pname = if let Some(existing) = url_provider_map.get(value) {
                    existing.clone()
                } else {
                    let name = standalone_provider_name(
                        url_provider_stem(value),
                        &mut used_provider_names,
                    );
                    let mut pm = serde_yaml::Mapping::new();
                    pm.insert("type".into(), "http".into());
                    pm.insert("behavior".into(), "classical".into());
                    pm.insert("format".into(), "text".into());
                    pm.insert("url".into(), serde_yaml::Value::String(value.to_string()));
                    pm.insert("interval".into(), 86_400u32.into());
                    providers_yaml.insert(
                        serde_yaml::Value::String(name.clone()),
                        serde_yaml::Value::Mapping(pm),
                    );
                    url_provider_map.insert(value.to_string(), name.clone());
                    name
                };
                let rule_line = if bake_static && profile.prevent_dns_leak {
                    format!("RULE-SET,{pname},{target},no-resolve")
                } else {
                    format!("RULE-SET,{pname},{target}")
                };
                rules_yaml.push(serde_yaml::Value::String(rule_line));
            }
        }
    }
    if !extra_inserted && !extra_rules.is_empty() {
        push_extras(&mut rules_yaml);
    }
    if bake_static
        && profile.prevent_dns_leak
        && let Some((pos, target)) = geoip_cn_pos
    {
        let mut gm = serde_yaml::Mapping::new();
        gm.insert("type".into(), "http".into());
        gm.insert("behavior".into(), "domain".into());
        gm.insert("format".into(), "mrs".into());
        gm.insert(
            "url".into(),
            "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/cn.mrs"
                .into(),
        );
        gm.insert("interval".into(), 86_400u32.into());
        providers_yaml.insert("geosite-cn".into(), serde_yaml::Value::Mapping(gm));
        rules_yaml.insert(
            pos,
            serde_yaml::Value::String(format!("RULE-SET,geosite-cn,{target}")),
        );
        baked_notes.push("已在 GEOIP,CN 前注入 MetaCubeX geosite-cn（.mrs）规则提供者".into());
    }
    if !providers_yaml.is_empty() {
        root.insert(
            "rule-providers".into(),
            serde_yaml::Value::Mapping(providers_yaml),
        );
    }
    root.insert("rules".into(), serde_yaml::Value::Sequence(rules_yaml));
    if inlined_sets > 0 {
        baked_notes.push(format!("已将 {} 个本地规则集内联写入 rule-providers", inlined_sets));
    }
    if linked_sets > 0 {
        baked_notes.push(format!("已引用 {} 个公开本地规则集链接", linked_sets));
    }
    let body = serde_yaml::to_string(&root).unwrap_or_default();
    let content = format!(
        "# Subgate standalone Clash/Mihomo template: {}\n{}",
        name.replace('\n', " "),
        body
    );
    RuleExportPreviewResponse {
        format: "clash".into(),
        filename: format!("subgate-rule-{safe_id}.yaml"),
        content,
        content_type: "text/yaml; charset=utf-8".into(),
        inlined_rule_sets: inlined_sets,
        baked_notes,
        omitted_dynamic_policies: omitted,
    }
}

// Backups retain local IDs. Static files must resolve every enabled dependency.
fn load_export_rule_sets(
    db: &crate::db::GuardDatabase,
    spec: &RuleSpec,
    format: &str,
) -> Result<HashMap<String, crate::rule_sets::RuleSetRecord>, (StatusCode, String)> {
    if format.trim().eq_ignore_ascii_case("json") {
        return Ok(HashMap::new());
    }
    let ids = enabled_rule_set_ids(spec);
    let sets = db.rule_sets_for_export(&ids)
        .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
    if let Some(id) = ids.iter().find(|id| !sets.contains_key(*id)) {
        return Err((StatusCode::CONFLICT, format!("请先替换或移除缺失的本地规则集：{}", id)));
    }
    Ok(sets)
}

pub async fn export_rule_preview_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RuleExportPreviewRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let spec = match normalize_rule_spec(body.spec) {
        Ok(spec) => spec,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let profile = match crate::region_policy::normalize_rule_postprocess(body.profile) {
        Ok(profile) => profile,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let rs_map = match load_export_rule_sets(&state.db, &spec, &body.format) {
        Ok(sets) => sets,
        Err((status, message)) => return err_response(status, &message),
    };
    let id = body
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("draft");
    let base = export_public_base(&settings, &headers, state.config.port);
    let mut preview = render_standalone_export(
        id,
        body.name.trim(),
        body.description.trim(),
        &spec,
        &profile,
        &rs_map,
        base.as_deref(),
        &body.format,
        &body.ruleset_mode,
        body.bake_static.unwrap_or(true),
    );
    for note in preview.baked_notes.iter_mut().chain(&mut preview.omitted_dynamic_policies) {
        *note = crate::i18n::localize(note);
    }
    Json(preview).into_response()
}

pub async fn export_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<ExportRuleQuery>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let Some(rule) = settings.dynamic_rules.iter().find(|rule| rule.id == id) else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    let format = query.format.as_deref().unwrap_or("json");
    if format.trim().is_empty() || format.eq_ignore_ascii_case("json") {
        let payload = build_rule_export_payload(rule);
        let safe_id = export_safe_slug(&rule.id);
        let filename = format!("subgate-rule-{safe_id}.json");
        let mut response = Json(payload).into_response();
        if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
            response
                .headers_mut()
                .insert(header::CONTENT_DISPOSITION, value);
        }
        return response;
    }
    let rs_map = match load_export_rule_sets(&state.db, &rule.spec, format) {
        Ok(sets) => sets,
        Err((status, message)) => return err_response(status, &message),
    };
    let bake_static = !matches!(query.bake_static.as_deref(), Some("0" | "false"));
    let base = export_public_base(&settings, &headers, state.config.port);
    let exported = render_standalone_export(
        &rule.id,
        &rule.name,
        &rule.description,
        &rule.spec,
        &rule.profile,
        &rs_map,
        base.as_deref(),
        format,
        query.ruleset_mode.as_deref().unwrap_or("inline"),
        bake_static,
    );
    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, exported.content_type)
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", exported.filename),
        )
        .body(axum::body::Body::from(exported.content))
        .unwrap();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn preset_spec(content: &str, channel: crate::project_rules::Channel) -> Result<RuleSpec, String> {
    let mut spec = parse_ini_content(content).and_then(normalize_rule_spec)?;
    for entry in &mut spec.entries {
        if entry.kind == "ruleset" {
            let id = crate::project_rules::canonical_set_id(&entry.value);
            entry.value = crate::project_rules::route_id(id, channel);
        }
    }
    Ok(spec)
}

fn preset_payload(
    item: crate::project_rules::CatalogItem,
    channel: crate::project_rules::Channel,
    content: &str,
) -> Result<RuleExportPayload, (StatusCode, String)> {
    let bad_request = |message| (StatusCode::BAD_REQUEST, message);
    let name = normalize_rule_name(&channel.display_name(&item.label)).map_err(bad_request)?;
    let description = normalize_rule_description(&item.description).map_err(bad_request)?;
    let spec = preset_spec(content, channel).map_err(bad_request)?;
    Ok(RuleExportPayload {
        format: RULE_EXPORT_FORMAT.into(),
        version: RULE_EXPORT_VERSION,
        exported_at: now_ms_u64(),
        id: crate::project_rules::route_id(&item.id, channel),
        name,
        description,
        tags: Vec::new(),
        source: normalize_source(RuleSourceInfo {
            kind: "remote".into(),
            label: item.id,
            group: "项目规则".into(),
            url: item.url,
            builtin_id: None,
        }),
        spec,
        profile: RulePostprocessProfile::default(),
    })
}

async fn load_preset(
    state: &AppState,
    settings: &RuntimeSettings,
    id: &str,
    channel: crate::project_rules::Channel,
    refresh: bool,
) -> Result<RuleExportPayload, (StatusCode, String)> {
    if channel == crate::project_rules::Channel::Test && !settings.project_rules_include_test {
        return Err((StatusCode::BAD_REQUEST, "当前未启用开发通道".into()));
    }
    if settings.project_rules_enabled {
        let _ = crate::project_rules::ensure_fresh_channel(
            &state.http.current(), settings, channel, refresh,
        ).await;
    }
    let Some((item, content)) = crate::project_rules::preset_source(settings, id, channel) else {
        return Err(if channel == crate::project_rules::Channel::Test {
            (StatusCode::BAD_GATEWAY, "无法拉取开发版规则，请检查网络或点击刷新重试".into())
        } else {
            (StatusCode::NOT_FOUND, "项目规则不存在".into())
        });
    };
    preset_payload(item, channel, &content)
}

fn derive_rule_name_from_url(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    let without_query = trimmed
        .split(['?', '#'])
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    let segment = without_query.rsplit('/').next().unwrap_or("").trim();
    let stem = rule_file_stem(segment, &["ini", "json"]).trim();
    if stem.is_empty() {
        "导入规则".into()
    } else {
        stem.chars().take(120).collect()
    }
}

fn parse_ini_import_payload(
    raw_url: &str,
    text: &str,
    settings: &RuntimeSettings,
) -> Result<RuleExportPayload, (StatusCode, String)> {
    if let Some((item, channel, _)) = crate::project_rules::match_public_url(settings, raw_url) {
        return preset_payload(item, channel, text);
    }
    imported_ini(text, raw_url, RuleSourceInfo {
        kind: "remote".into(),
        group: "远程规则".into(),
        url: raw_url.trim().to_string(),
        ..Default::default()
    })
}

fn imported_ini(
    text: &str,
    name_hint: &str,
    mut source: RuleSourceInfo,
) -> Result<RuleExportPayload, (StatusCode, String)> {
    let spec = parse_ini_content(text)
        .and_then(normalize_rule_spec)
        .map_err(|m| (StatusCode::BAD_REQUEST, m))?;
    let name = normalize_rule_name(&derive_rule_name_from_url(name_hint))
        .map_err(|m| (StatusCode::BAD_REQUEST, m))?;
    source.label.clone_from(&name);
    Ok(RuleExportPayload {
        format: RULE_EXPORT_FORMAT.into(),
        version: RULE_EXPORT_VERSION,
        exported_at: now_ms_u64(),
        id: String::new(),
        name,
        description: String::new(),
        tags: Vec::new(),
        source: normalize_source(source),
        spec,
        profile: RulePostprocessProfile::default(),
    })
}

#[derive(Deserialize)]
pub struct RuleImportQuery {
    filename: Option<String>,
}

pub async fn import_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RuleImportQuery>,
    body: Bytes,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    if body.len() > MAX_RULE_IMPORT_BYTES {
        return err_response(StatusCode::PAYLOAD_TOO_LARGE, "导入规则文件不能超过 2 MB");
    }
    // Local files use the original bytes so JSON escaping cannot push a valid
    // upload past the 2 MiB limit. A file is data, never an import command.
    if let Some(filename) = query.filename {
        let Ok(text) = std::str::from_utf8(&body) else {
            return err_response(StatusCode::BAD_REQUEST, "请选择 UTF-8 编码的规则文件");
        };
        let text = text.trim_start_matches('\u{feff}');
        let parsed = if text.trim_start().starts_with('{') || filename.to_ascii_lowercase().ends_with(".json") {
            parse_rule_import_payload(text.as_bytes())
        } else {
            imported_ini(text, &filename, RuleSourceInfo {
                kind: "manual".into(),
                ..Default::default()
            })
        };
        return match parsed {
            Ok(payload) => finish_import(&state, &headers, payload, None),
            Err((status, message)) => err_response(status, &message),
        };
    }
    let raw_value: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(err) => return err_response(StatusCode::BAD_REQUEST, &format!("规则导入格式无效：{err}")),
    };
    let Some(obj) = raw_value.as_object() else {
        return err_response(StatusCode::BAD_REQUEST, "导入规则必须是 JSON 对象");
    };
    let (payload, preferred_id) = if obj.contains_key("url") && obj.len() == 1 {
        let Some(url) = obj.get("url").and_then(serde_json::Value::as_str).map(str::trim) else {
            return err_response(StatusCode::BAD_REQUEST, "规则导入地址必须是字符串");
        };
        if url.is_empty() {
            return err_response(StatusCode::BAD_REQUEST, "请填写规则导入地址");
        }
        let settings_snap = state.get_settings();
        if let Some((item, channel, _)) = crate::project_rules::match_public_url(&settings_snap, url) {
            match load_preset(&state, &settings_snap, &item.id, channel, false).await {
                Ok(payload) => {
                    let route = payload.id.clone();
                    return finish_import(&state, &headers, payload, Some(&route));
                }
                Err((status, message)) => return err_response(status, &message),
            }
        }
        let fetched = match fetch_source_rule_text(&state, url).await {
            Ok(text) => text,
            Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
        };
        let fetched = fetched.trim_start_matches('\u{feff}');
        if fetched.trim_start().starts_with('{') {
            match parse_rule_import_payload(fetched.as_bytes()) {
                Ok(parsed) => (parsed, None),
                Err((status, message)) => return err_response(status, &message),
            }
        } else {
            match parse_ini_import_payload(url, fetched, &settings_snap) {
                Ok(parsed) => (parsed, None),
                Err((status, message)) => return err_response(status, &message),
            }
        }
    } else if obj.contains_key("presetId")
        && obj.keys().all(|k| k == "presetId" || k == "channel")
    {
        let Some(preset_id) = obj
            .get("presetId")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return err_response(StatusCode::BAD_REQUEST, "项目预设标识无效");
        };
        let channel_raw = obj
            .get("channel")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("stable");
        let Some(channel) = crate::project_rules::Channel::parse(channel_raw) else {
            return err_response(StatusCode::BAD_REQUEST, "项目规则通道无效");
        };
        let settings = state.get_settings();
        match load_preset(&state, &settings, preset_id, channel, false).await {
            Ok(payload) => {
                let route = payload.id.clone();
                (payload, Some(route))
            }
            Err((status, message)) => return err_response(status, &message),
        }
    } else {
        match parse_rule_import_payload(&body) {
            Ok(parsed) => (parsed, None),
            Err((status, message)) => return err_response(status, &message),
        }
    };

    finish_import(&state, &headers, payload, preferred_id.as_deref())
}

fn finish_import(
    state: &AppState,
    headers: &HeaderMap,
    mut payload: RuleExportPayload,
    preferred_id: Option<&str>,
) -> Response {
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    for entry in &mut payload.spec.entries {
        if entry.kind == "ruleset" {
            let id = crate::project_rules::canonical_set_id(&entry.value);
            if id != entry.value && matches!(state.db.get_rule_set(&entry.value), Ok(None)) {
                entry.value = id.to_string();
            }
        }
    }
    let rule = match create_draft_from_import(&mut settings, payload, preferred_id) {
        Ok(rule) => rule,
        Err((status, message)) => return err_response(status, &message),
    };
    if let Err((status, message)) = persist_imported_rule(state, &settings, &rule) {
        return err_response(status, &message);
    }
    crate::admin::audit(
        state,
        Some(headers),
        "",
        "rule.import",
        &rule.id,
        &format!("entries={} groups={}", rule.spec.entries.len(), rule.spec.groups.len()),
    );
    Json(rule_detail(&settings, &rule)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharingInput {
    pub public_enabled: bool,
}

pub async fn set_rule_sharing_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<SharingInput>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    let Some(rule) = settings.dynamic_rules.iter_mut().find(|rule| rule.id == id) else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    if input.public_enabled {
        if rule.status != "published" {
            return err_response(StatusCode::BAD_REQUEST, "请先发布分流规则再开启分享");
        }
        let ids = enabled_rule_set_ids(&rule.spec);
        let sets = match state.db.public_rule_set_behaviors(&ids) {
            Ok(sets) => sets,
            Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
        };
        if ids.iter().any(|id| !sets.contains_key(id)) {
            return err_response(StatusCode::CONFLICT, "请先公开分流规则引用的所有规则集");
        }
    }
    if rule.public_enabled != input.public_enabled {
        rule.public_enabled = input.public_enabled;
        if let Err(err) = persist_rule_settings(&state, settings) {
            return err_response(StatusCode::INTERNAL_SERVER_ERROR, &err);
        }
        crate::admin::audit(
            &state,
            Some(&headers),
            "",
            "rule.sharing",
            &id,
            &format!("publicEnabled={}", input.public_enabled),
        );
    }
    Json(serde_json::json!({ "publicEnabled": input.public_enabled })).into_response()
}

pub async fn update_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RuleDraftRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    let Some(index) = settings.dynamic_rules.iter().position(|rule| rule.id == id) else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    let existing = settings.dynamic_rules[index].clone();
    let name = match normalize_rule_name(&body.name) {
        Ok(name) => name,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let description = match normalize_rule_description(&body.description) {
        Ok(description) => description,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let spec = match normalize_rule_spec(body.spec) {
        Ok(spec) => spec,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let profile = match crate::region_policy::normalize_rule_postprocess(body.profile) {
        Ok(profile) => profile,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    if existing.status == "published" {
        let validation = validation_with_name_and_sets(
            &spec,
            &profile,
            Some(&name),
            Some(&load_rule_set_ids(&state.db)),
        );
        if !validation.ok {
            return err_response(StatusCode::BAD_REQUEST, "规则校验未通过，请先修复错误");
        }
    }
    let updated = DynamicRule {
        id: existing.id.clone(),
        name,
        description,
        status: existing.status.clone(),
        public_enabled: existing.public_enabled,
        source: normalize_source(body.source),
        spec,
        profile,
        created_at: existing.created_at,
        updated_at: now_ms_u64(),
        published_at: existing.published_at,
    };
    let updated = match normalize_dynamic_rule(updated, existing.status == "published") {
        Ok(rule) => rule,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    settings.dynamic_rules[index] = updated.clone();
    let has_public = settings
        .remote_configs
        .iter()
        .any(|item| item.dynamic_rule_id.as_deref() == Some(updated.id.as_str()));
    if has_public {
        if let Err(message) = sync_public_entry(&mut settings, &updated, None) {
            return err_response(StatusCode::BAD_REQUEST, &message);
        }
        if let Err(message) = finalize_remote_configs(&mut settings) {
            return err_response(StatusCode::BAD_REQUEST, &message);
        }
    }
    if let Err(error) = persist_rule_settings(&state, settings.clone()) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule.update",
        &updated.id,
        &format!("status={}", updated.status),
    );
    Json(rule_detail(&settings, &updated)).into_response()
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PublishRuleRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub group: Option<String>,
    pub add_to_public_config: bool,
}

pub async fn publish_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PublishRuleRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    let Some(index) = settings.dynamic_rules.iter().position(|rule| rule.id == id) else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    let existing = settings.dynamic_rules[index].clone();
    let name = match normalize_rule_name(
        body.name.as_deref().unwrap_or(existing.name.as_str()),
    ) {
        Ok(name) => name,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let description = match normalize_rule_description(
        body.description
            .as_deref()
            .unwrap_or(existing.description.as_str()),
    ) {
        Ok(description) => description,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    let mut updated = DynamicRule {
        name,
        description,
        status: "published".into(),
        published_at: existing.published_at.or(Some(now_ms_u64())),
        updated_at: now_ms_u64(),
        ..existing.clone()
    };
    if body.add_to_public_config {
        let desired = body.group.as_deref().map(str::trim).unwrap_or("");
        if !desired.is_empty()
            && let Err(message) = normalize_public_group(Some(desired), DEFAULT_RULE_GROUP)
        {
            return err_response(StatusCode::BAD_REQUEST, &message);
        }
    }
    updated = match normalize_dynamic_rule(updated, true) {
        Ok(rule) => rule,
        Err(message) => {
            if message.contains("校验未通过") {
                return err_response(StatusCode::BAD_REQUEST, "规则校验未通过，请先修复错误");
            }
            return err_response(StatusCode::BAD_REQUEST, &message);
        }
    };
    let pub_validation = validation_with_name_and_sets(
        &updated.spec,
        &updated.profile,
        Some(&updated.name),
        Some(&load_rule_set_ids(&state.db)),
    );
    if !pub_validation.ok {
        return err_response(StatusCode::BAD_REQUEST, "规则校验未通过，请先修复错误");
    }
    settings.dynamic_rules[index] = updated.clone();
    let has_public = settings
        .remote_configs
        .iter()
        .any(|item| item.dynamic_rule_id.as_deref() == Some(updated.id.as_str()));
    if (body.add_to_public_config || has_public)
        && let Err(message) = sync_public_entry(
            &mut settings,
            &updated,
            if body.add_to_public_config {
                body.group.as_deref()
            } else {
                None
            },
        )
    {
        return err_response(StatusCode::BAD_REQUEST, &message);
    }
    if let Err(message) = finalize_remote_configs(&mut settings) {
        return err_response(StatusCode::BAD_REQUEST, &message);
    }
    if let Err(error) = save_rule_revision(&state, &existing, "publish") {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    if let Err(error) = persist_rule_settings(&state, settings.clone()) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule.publish",
        &updated.id,
        &format!(
            "group={} public={}",
            rule_public_groups(&settings, &updated.id).join(","),
            body.add_to_public_config || has_public
        ),
    );
    Json(rule_detail(&settings, &updated)).into_response()
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ListRuleRevisionsQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleRevisionListResponse {
    pub items: Vec<crate::db::RuleRevisionMeta>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleRevisionDetailResponse {
    pub id: i64,
    pub rule_id: String,
    pub source: String,
    pub created_at: i64,
    pub snapshot: DynamicRule,
}

pub async fn list_rule_revisions_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<ListRuleRevisionsQuery>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    if !settings.dynamic_rules.iter().any(|rule| rule.id == id) {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    }
    let limit = query
        .limit
        .unwrap_or(MAX_RULE_REVISIONS_PER_RULE)
        .clamp(1, 100);
    let items = match state.db.list_rule_revisions(&id, limit) {
        Ok(items) => items,
        Err(error) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    Json(RuleRevisionListResponse { items }).into_response()
}

pub async fn get_rule_revision_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((id, rev_id)): AxumPath<(String, i64)>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    if !settings.dynamic_rules.iter().any(|rule| rule.id == id) {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    }
    let record = match state.db.get_rule_revision(rev_id) {
        Ok(Some(record)) if record.rule_id == id => record,
        Ok(_) => return err_response(StatusCode::NOT_FOUND, "规则快照不存在"),
        Err(error) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let snapshot: DynamicRule = match serde_json::from_str(&record.snapshot_json) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return err_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("解析规则快照失败: {error}"),
            );
        }
    };
    Json(RuleRevisionDetailResponse {
        id: record.id,
        rule_id: record.rule_id,
        source: record.source,
        created_at: record.created_at,
        snapshot,
    })
    .into_response()
}

pub async fn restore_rule_revision_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((id, rev_id)): AxumPath<(String, i64)>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    let Some(index) = settings.dynamic_rules.iter().position(|rule| rule.id == id) else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    let existing = settings.dynamic_rules[index].clone();
    let record = match state.db.get_rule_revision(rev_id) {
        Ok(Some(record)) if record.rule_id == id => record,
        Ok(_) => return err_response(StatusCode::NOT_FOUND, "规则快照不存在"),
        Err(error) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let snapshot: DynamicRule = match serde_json::from_str(&record.snapshot_json) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return err_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("解析规则快照失败: {error}"),
            );
        }
    };
    let restored = DynamicRule {
        id: existing.id.clone(),
        name: snapshot.name,
        description: snapshot.description,
        status: "draft".into(),
        public_enabled: false,
        source: snapshot.source,
        spec: snapshot.spec,
        profile: snapshot.profile,
        created_at: existing.created_at,
        updated_at: now_ms_u64(),
        published_at: None,
    };
    let restored = match normalize_dynamic_rule(restored, false) {
        Ok(rule) => rule,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    settings.dynamic_rules[index] = restored.clone();
    settings
        .remote_configs
        .retain(|item| item.dynamic_rule_id.as_deref() != Some(restored.id.as_str()));
    if let Err(message) = finalize_remote_configs(&mut settings) {
        return err_response(StatusCode::BAD_REQUEST, &message);
    }
    if let Err(error) = save_rule_revision(&state, &existing, "restore") {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    if let Err(error) = persist_rule_settings(&state, settings.clone()) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule.restore",
        &restored.id,
        &format!("fromRev={rev_id}"),
    );
    Json(rule_detail(&settings, &restored)).into_response()
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RulePublicConfigRequest {
    pub group: Option<String>,
    pub label: Option<String>,
}

pub async fn add_rule_public_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RulePublicConfigRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    let Some(index) = settings.dynamic_rules.iter().position(|rule| rule.id == id) else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    if settings.dynamic_rules[index].status != "published" {
        return err_response(StatusCode::BAD_REQUEST, "请先发布规则，再加入规则配置");
    }
    let mut rule = settings.dynamic_rules[index].clone();
    if let Some(label) = body.label.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        if label.chars().count() > crate::models::MAX_REMOTE_CONFIG_LABEL_CHARS {
            return err_response(StatusCode::BAD_REQUEST, "公开规则配置名称过长");
        }
        if label.chars().any(char::is_control) {
            return err_response(StatusCode::BAD_REQUEST, "公开规则配置名称不能包含控制字符");
        }
        rule.name = label.to_string();
        settings.dynamic_rules[index] = rule.clone();
    }
    if let Err(message) = sync_public_entry(&mut settings, &rule, body.group.as_deref()) {
        return err_response(StatusCode::BAD_REQUEST, &message);
    }
    if let Err(message) = finalize_remote_configs(&mut settings) {
        return err_response(StatusCode::BAD_REQUEST, &message);
    }
    if let Err(error) = persist_rule_settings(&state, settings.clone()) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule.public_add",
        &rule.id,
        &rule_public_groups(&settings, &rule.id).join(","),
    );
    Json(rule_detail(&settings, &rule)).into_response()
}

pub async fn remove_rule_public_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    let before = settings.remote_configs.len();
    settings
        .remote_configs
        .retain(|item| item.dynamic_rule_id.as_deref() != Some(id.as_str()));
    let removed = before.saturating_sub(settings.remote_configs.len());
    if removed == 0 {
        return Json(serde_json::json!({ "ok": true, "removed": 0 })).into_response();
    }
    if let Err(message) = finalize_remote_configs(&mut settings) {
        return err_response(StatusCode::BAD_REQUEST, &message);
    }
    if let Err(error) = persist_rule_settings(&state, settings) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule.public_remove",
        &id,
        &format!("removed={removed}"),
    );
    Json(serde_json::json!({ "ok": true, "removed": removed })).into_response()
}

pub async fn restore_preset_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    if let Some(existing) = settings
        .dynamic_rules
        .iter()
        .find(|rule| rule.id == default_rule_id())
        .cloned()
        && let Err(error) = save_rule_revision(&state, &existing, "restore")
    {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    let rule = match restore_preset_rule(&mut settings) {
        Ok(rule) => rule,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    if let Err((status, message)) = persist_imported_rule(&state, &settings, &rule) {
        return err_response(status, &message);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule.restore_preset",
        &rule.id,
        &format!(
            "publicGroups={}",
            rule_public_groups(&settings, &rule.id).join(",")
        ),
    );
    Json(rule_detail(&settings, &rule)).into_response()
}

pub async fn reset_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings_snap = state.get_settings();
    let Some(existing) = settings_snap
        .dynamic_rules
        .iter()
        .find(|rule| rule.id == id)
        .cloned()
    else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    let Some((preset_id, channel)) = resolve_rule_preset_target(&settings_snap, &existing) else {
        return err_response(StatusCode::BAD_REQUEST, "仅仓库预设规则支持重置预设");
    };
    let payload = match load_preset(&state, &settings_snap, &preset_id, channel, true).await {
        Ok(payload) => payload,
        Err((status, message)) => return err_response(status, &message),
    };
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    let Some(index) = settings.dynamic_rules.iter().position(|rule| rule.id == id) else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    let current = settings.dynamic_rules[index].clone();
    if current != existing {
        return err_response(StatusCode::CONFLICT, "规则已更新，请刷新后重试");
    }
    let mut source = payload.source;
    if current.id == default_rule_id() && current.source.kind == "default" {
        source.kind = "default".into();
        source.label.clone_from(&payload.name);
        source.group = DEFAULT_RULE_GROUP.into();
    }
    let candidate = DynamicRule {
        name: payload.name,
        description: payload.description,
        source,
        spec: payload.spec,
        profile: payload.profile,
        updated_at: now_ms_u64(),
        ..current.clone()
    };
    let updated = match normalize_dynamic_rule(candidate, false) {
        Ok(rule) => rule,
        Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
    };
    if let Err(error) = save_rule_revision(&state, &current, "restore") {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    settings.dynamic_rules[index] = updated.clone();
    if settings.remote_configs.iter().any(|item| item.dynamic_rule_id.as_deref() == Some(updated.id.as_str()))
        && let Err(message) = sync_public_entry(&mut settings, &updated, None)
            .and_then(|_| finalize_remote_configs(&mut settings))
    {
        return err_response(StatusCode::BAD_REQUEST, &message);
    }
    if let Err((status, message)) = persist_imported_rule(&state, &settings, &updated) {
        return err_response(status, &message);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule.reset",
        &updated.id,
        &format!("preset={preset_id} channel={}", channel.as_str()),
    );
    Json(rule_detail(&settings, &updated)).into_response()
}

pub async fn delete_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let _guard = crate::project_rules::lock_settings();
    let mut settings = state.get_settings().as_ref().clone();
    let Some(index) = settings.dynamic_rules.iter().position(|rule| rule.id == id) else {
        return err_response(StatusCode::NOT_FOUND, "规则不存在");
    };
    let removed_rule = settings.dynamic_rules.remove(index);
    let before = settings.remote_configs.len();
    settings
        .remote_configs
        .retain(|item| item.dynamic_rule_id.as_deref() != Some(removed_rule.id.as_str()));
    let removed_public = before.saturating_sub(settings.remote_configs.len());
    if removed_public > 0
        && let Err(message) = finalize_remote_configs(&mut settings)
    {
        return err_response(StatusCode::BAD_REQUEST, &message);
    }
    if let Err(error) = persist_rule_settings(&state, settings) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, &error);
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule.delete",
        &removed_rule.id,
        &format!("publicRemoved={removed_public}"),
    );
    Json(serde_json::json!({
        "ok": true,
        "removedPublicEntries": removed_public,
    }))
    .into_response()
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct InspectRuleRequest {
    pub rule_id: Option<String>,
    pub url: Option<String>,
    pub content: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AdminInspectRuleRequest {
    #[serde(flatten)]
    source: InspectRuleRequest,
    draft: Option<RuleDraftRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleInspectTarget {
    pub key: String,
    /// rule：规则库中的规则（含默认规则与草稿）；public：规则配置中的静态规则地址
    pub kind: String,
    pub label: String,
    pub group: String,
    pub detail: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<crate::models::RemoteConfigTag>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// 汇总规则检验可选的规则来源：规则库中的全部规则 + 规则配置中的静态规则地址。
pub fn collect_inspect_targets(settings: &RuntimeSettings) -> Vec<RuleInspectTarget> {
    let mut targets: Vec<RuleInspectTarget> = Vec::new();
    let mut rules: Vec<&DynamicRule> = settings.dynamic_rules.iter().collect();
    rules.sort_by_key(|rule| std::cmp::Reverse(rule.updated_at));
    for rule in rules {
        let public_groups = rule_public_groups(settings, &rule.id);
        let group = if !public_groups.is_empty() {
            public_groups.join(" / ")
        } else {
            rule.source.group.trim().to_string()
        };
        let detail = if !rule.description.trim().is_empty() {
            rule.description.trim().to_string()
        } else if !rule.source.label.trim().is_empty() && rule.source.label.trim() != rule.name.trim()
        {
            rule.source.label.trim().to_string()
        } else {
            String::new()
        };
        let tags = settings
            .remote_configs
            .iter()
            .find(|item| item.dynamic_rule_id.as_deref() == Some(rule.id.as_str()))
            .map(|item| item.tags.clone())
            .unwrap_or_default();
        targets.push(RuleInspectTarget {
            key: format!("rule:{}", rule.id),
            kind: "rule".into(),
            label: rule.name.clone(),
            group,
            detail,
            status: rule.status.clone(),
            tags,
            rule_id: Some(rule.id.clone()),
            url: None,
        });
    }
    let mut seen_urls = HashSet::new();
    for (index, item) in settings.remote_configs.iter().enumerate() {
        if item.builtin_id.is_some() || item.dynamic_rule_id.is_some() {
            continue;
        }
        let url = item.url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        if !seen_urls.insert(url.to_string()) {
            continue;
        }
        targets.push(RuleInspectTarget {
            key: format!("public:{}", index),
            kind: "public".into(),
            label: item.label.clone(),
            group: item.group.clone(),
            detail: url.to_string(),
            status: String::new(),
            tags: item.tags.clone(),
            rule_id: None,
            url: Some(url.to_string()),
        });
    }
    targets
}

/// 公开页可检验的规则来源：仅列出公开服务配置中已发布的规则与静态规则地址，
/// 不暴露草稿或未公开到公开页的规则。
pub fn collect_public_inspect_targets(settings: &RuntimeSettings) -> Vec<RuleInspectTarget> {
    let mut targets: Vec<RuleInspectTarget> = Vec::new();
    let mut seen_rules: HashSet<String> = HashSet::new();
    let mut seen_urls: HashSet<String> = HashSet::new();
    for (index, item) in settings.remote_configs.iter().enumerate() {
        if let Some(id) = item
            .dynamic_rule_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            let Some(rule) = settings
                .dynamic_rules
                .iter()
                .find(|rule| rule.id == id && rule.status == "published")
            else {
                continue;
            };
            if !seen_rules.insert(id.to_string()) {
                continue;
            }
            let label = if item.label.trim().is_empty() {
                rule.name.clone()
            } else {
                item.label.trim().to_string()
            };
            let detail = if rule.description.trim().is_empty() {
                rule.source.label.trim().to_string()
            } else {
                rule.description.trim().to_string()
            };
            targets.push(RuleInspectTarget {
                key: format!("rule:{id}"),
                kind: "rule".into(),
                label,
                group: item.group.clone(),
                detail,
                status: String::new(),
                tags: item.tags.clone(),
                rule_id: Some(id.to_string()),
                url: None,
            });
            continue;
        }
        if item.builtin_id.is_some() {
            continue;
        }
        let url = item.url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://"))
            || !seen_urls.insert(url.to_string())
        {
            continue;
        }
        let label = if item.label.trim().is_empty() {
            url.to_string()
        } else {
            item.label.trim().to_string()
        };
        targets.push(RuleInspectTarget {
            key: format!("public:{index}"),
            kind: "public".into(),
            label,
            group: item.group.clone(),
            detail: url.to_string(),
            status: String::new(),
            tags: item.tags.clone(),
            rule_id: None,
            url: Some(url.to_string()),
        });
    }
    targets
}

async fn inspect_external_request(
    state: &AppState,
    body: InspectRuleRequest,
    links: &InspectionLinks<'_>,
) -> Response {
    if let Some(url) = body
        .url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let name = body
            .name
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| source_label_for_url(url));
        return match fetch_source_rule_text(state, url).await {
            Ok(text) => match inspect_external_content(&text, Some(&name), Some(links)) {
                Ok(report) => Json(report).into_response(),
                Err(message) => err_response(StatusCode::BAD_REQUEST, &message),
            },
            Err(message) => err_response(StatusCode::BAD_REQUEST, &message),
        };
    }
    if let Some(content) = body.content.as_deref().filter(|value| !value.trim().is_empty()) {
        return match inspect_external_content(content, body.name.as_deref(), Some(links)) {
            Ok(report) => Json(report).into_response(),
            Err(message) => err_response(StatusCode::BAD_REQUEST, &message),
        };
    }
    err_response(
        StatusCode::BAD_REQUEST,
        "请选择要检验的规则或提供规则地址、规则内容",
    )
}

pub async fn list_inspect_sources_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    Json(serde_json::json!({ "targets": collect_inspect_targets(&settings) })).into_response()
}

fn inspect_local_rule_url(
    settings: &RuntimeSettings,
    raw_url: &str,
    name_hint: Option<&str>,
    links: &InspectionLinks<'_>,
) -> Option<Response> {
    let raw_url = raw_url.trim();
    if raw_url.is_empty() {
        return None;
    }
    if let Some(builtin) = crate::builtin_rules::rule_from_config_url(raw_url) {
        if links.public_only && !settings.builtin_rules_enabled {
            return Some(err_response(StatusCode::NOT_FOUND, "规则不存在"));
        }
        let label = name_hint
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(builtin.label);
        if settings.builtin_rules_enabled && builtin.has_region_policy() {
            let spec = match parse_ini_content(builtin.static_config) {
                Ok(spec) => spec,
                Err(message) => return Some(err_response(StatusCode::BAD_REQUEST, &message)),
            };
            // The legacy route uses the site profile. Only the embedded INI is public;
            // describe the global policy without exposing its extra rule contents.
            let data = AnalysisData::managed(
                &spec,
                &settings.rule_postprocess,
                settings,
                build_spec_items(
                    &spec,
                    (!links.public_only).then_some(&settings.rule_postprocess),
                    Some(links),
                ),
            );
            let report = analyze_data(
                data,
                "builtin",
                label.into(),
                "published".into(),
                builtin.id.into(),
            );
            return Some(Json(report).into_response());
        }
        return Some(match inspect_external_content(builtin.static_config, Some(label), Some(links)) {
            Ok(report) => Json(report).into_response(),
            Err(message) => err_response(StatusCode::BAD_REQUEST, &message),
        });
    }
    let requested = dynamic_rule_id_from_config_url(raw_url)?;
    let rule_id = library_rule(settings, &requested).map(|rule| rule.id.clone()).unwrap_or(requested);
    if links.public_only {
        let Some(item) = settings
            .remote_configs
            .iter()
            .find(|item| item.dynamic_rule_id.as_deref() == Some(rule_id.as_str()))
        else {
            return Some(err_response(StatusCode::NOT_FOUND, "规则不存在"));
        };
        let Some(rule) = settings
            .dynamic_rules
            .iter()
            .find(|rule| rule.id == rule_id && rule.status == "published")
        else {
            return Some(err_response(StatusCode::NOT_FOUND, "规则不存在"));
        };
        let mut report = inspect_dynamic_rule(rule, settings, Some(links));
        if !item.label.trim().is_empty() {
            report.name = item.label.trim().to_string();
        }
        return Some(Json(report).into_response());
    }
    let Some(rule) = settings.dynamic_rules.iter().find(|rule| rule.id == rule_id) else {
        return Some(err_response(StatusCode::NOT_FOUND, "规则不存在"));
    };
    Some(Json(inspect_dynamic_rule(rule, settings, Some(links))).into_response())
}

pub async fn inspect_rule_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AdminInspectRuleRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let links = InspectionLinks {
        db: &state.db,
        base: export_public_base(&settings, &headers, state.config.port).unwrap_or_default(),
        public_only: false,
    };
    if let Some(draft) = input.draft {
        let spec = match normalize_rule_spec(draft.spec) {
            Ok(spec) => spec,
            Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
        };
        let profile = match crate::region_policy::normalize_rule_postprocess(draft.profile) {
            Ok(profile) => profile,
            Err(message) => return err_response(StatusCode::BAD_REQUEST, &message),
        };
        let rule = DynamicRule {
            name: draft.name.trim().to_string(),
            spec,
            profile,
            ..Default::default()
        };
        return Json(inspect_dynamic_rule(&rule, &settings, Some(&links))).into_response();
    }
    let body = input.source;
    if let Some(rule_id) = body
        .rule_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        let Some(rule) = settings.dynamic_rules.iter().find(|rule| rule.id == rule_id) else {
            return err_response(StatusCode::NOT_FOUND, "规则不存在");
        };
        return Json(inspect_dynamic_rule(rule, &settings, Some(&links))).into_response();
    }
    if let Some(url) = body.url.as_deref()
        && let Some(response) = inspect_local_rule_url(&settings, url, body.name.as_deref(), &links)
    {
        return response;
    }
    inspect_external_request(&state, body, &links).await
}

pub async fn list_public_inspect_sources_handler(State(state): State<AppState>) -> Response {
    let settings = state.get_settings();
    Json(serde_json::json!({ "targets": collect_public_inspect_targets(&settings) }))
        .into_response()
}

pub async fn inspect_public_rule_handler(
    State(state): State<AppState>,
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    body: Result<Json<InspectRuleRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let settings = state.get_settings();
    // Rate-limit unauthenticated public rule inspections per IP (max 20/min).
    {
        static INSPECT_LIMITER: OnceLock<std::sync::Mutex<HashMap<String, (u64, u32)>>> =
            OnceLock::new();
        let key = {
            let trusted = state.get_trusted_proxies();
            let resolved = crate::ip::resolve_client_ip_with_set(
                &headers,
                Some(addr.ip()),
                settings.trust_proxy,
                &trusted,
            );
            crate::ip::normalize_ip(&resolved)
        };
        let now_min = now_ms_u64() / 60_000;
        let map = INSPECT_LIMITER.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
        if let Ok(mut guard) = map.lock() {
            if guard.len() >= 2048 {
                guard.retain(|_, (min, _)| *min == now_min);
                if guard.len() >= 2048 && !guard.contains_key(&key) {
                    return crate::public_error::public_json_error(
                        StatusCode::TOO_MANY_REQUESTS,
                        crate::public_error::PublicErrorCode::RateLimited,
                        Some("Too many rule inspection requests. Please try again later."),
                    );
                }
            }
            let entry = guard.entry(key).or_insert((now_min, 0));
            if entry.0 != now_min {
                *entry = (now_min, 0);
            }
            entry.1 = entry.1.saturating_add(1);
            if entry.1 > 20 {
                return crate::public_error::public_json_error(
                    StatusCode::TOO_MANY_REQUESTS,
                    crate::public_error::PublicErrorCode::RateLimited,
                    Some("Too many rule inspection requests. Please try again later."),
                );
            }
        }
    }
    let Ok(Json(body)) = body else {
        return crate::public_error::public_json_error(
            StatusCode::BAD_REQUEST,
            crate::public_error::PublicErrorCode::BadRequest,
            None,
        );
    };
    let links = InspectionLinks {
        db: &state.db,
        base: public_rule_base(&state, &settings, &headers, addr.ip()).unwrap_or_default(),
        public_only: true,
    };
    if let Some(rule_id) = body
        .rule_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        let Some(item) = settings
            .remote_configs
            .iter()
            .find(|item| item.dynamic_rule_id.as_deref() == Some(rule_id))
        else {
            return crate::public_error::public_json_error(
                StatusCode::NOT_FOUND,
                crate::public_error::PublicErrorCode::RuleNotFound,
                None,
            );
        };
        let Some(rule) = settings
            .dynamic_rules
            .iter()
            .find(|rule| rule.id == rule_id && rule.status == "published")
        else {
            return crate::public_error::public_json_error(
                StatusCode::NOT_FOUND,
                crate::public_error::PublicErrorCode::RuleNotFound,
                None,
            );
        };
        let mut report = inspect_dynamic_rule(rule, &settings, Some(&links));
        if !item.label.trim().is_empty() {
            report.name = item.label.trim().to_string();
        }
        return Json(report).into_response();
    }
    let response = if let Some(url) = body.url.as_deref()
        && let Some(response) = inspect_local_rule_url(&settings, url, body.name.as_deref(), &links)
    {
        response
    } else {
        inspect_external_request(&state, body, &links).await
    };
    crate::public_error::normalize_public_json_error(
        response,
        crate::public_error::PublicErrorCode::RuleInspectFailed,
    )
    .await
}

/// Build a SHA-256 fingerprint for cache keys of conversions that use a
/// published rule, covering rule content, profile and global geo policy.
pub fn dynamic_rule_cache_fingerprint(rule: &DynamicRule, settings: &RuntimeSettings) -> String {
    let mut hasher = Sha256::new();
    hasher.update(dynamic_rule_route_path(&rule.id).as_bytes());
    hasher.update(rule_content_hash(rule).as_bytes());
    hasher.update(serde_json::to_string(&rule.profile).unwrap_or_default().as_bytes());
    hasher.update(
        format!(
            ":{}:{}:{}:{}",
            settings.region_policy_geo_fallback,
            settings.region_priority.join(","),
            settings.geo_mode,
            settings.geo_local_db_path
        )
        .as_bytes(),
    );
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builtin_spec() -> RuleSpec {
        parse_ini_content(crate::builtin_rules::all()[0].static_config)
            .expect("builtin ini should parse")
    }

    #[test]
    fn restore_preset_rule_rebuilds_and_resets_to_template() {
        let mut settings = crate::models::RuntimeSettings::default();
        settings.dynamic_rules.clear();
        settings.remote_configs.clear();

        let restored = restore_preset_rule(&mut settings).expect("restore missing preset");
        assert_eq!(restored.id, default_rule_id());
        assert_eq!(restored.name, default_rule_name());
        assert_eq!(restored.description, default_rule_description());
        assert!(settings
            .remote_configs
            .iter()
            .any(|item| item.dynamic_rule_id.as_deref() == Some(default_rule_id())));
        assert!(!rule_summary(&settings, &settings.dynamic_rules[0]).preset_modified);

        let created_at = settings.dynamic_rules[0].created_at;
        settings.dynamic_rules[0].name = "我的规则".into();
        settings.dynamic_rules[0].description = "自定义描述".into();
        settings.remote_configs.clear();
        assert!(rule_summary(&settings, &settings.dynamic_rules[0]).preset_modified);

        let restored = restore_preset_rule(&mut settings).expect("restore existing preset");
        assert_eq!(restored.name, default_rule_name());
        assert_eq!(restored.description, default_rule_description());
        assert_eq!(settings.dynamic_rules[0].created_at, created_at);
        assert!(settings
            .remote_configs
            .iter()
            .any(|item| item.dynamic_rule_id.as_deref() == Some(default_rule_id())));
        assert!(!rule_summary(&settings, &settings.dynamic_rules[0]).preset_modified);
    }

    #[test]
    fn default_dynamic_rule_is_seeded_and_valid() {
        let rule = default_dynamic_rule();
        assert_eq!(rule.id, default_rule_id());
        assert_eq!(rule.name, default_rule_name());
        assert_eq!(rule.status, "published");
        assert!(rule.published_at.is_some());
        assert_eq!(rule.source.kind, "default");
        assert_eq!(
            rule.source.url,
            "https://raw.githubusercontent.com/geekMus/subgate/main/rules/presets/cm-online-full-cf/routing.ini"
        );
        assert!(rule.spec.entries.len() > 10);
        assert!(rule.spec.groups.iter().any(|group| group.name == "🚀 节点选择"));
        let validation = validate_spec(&rule.spec, &rule.profile);
        assert!(validation.ok, "{:?}", validation.issues);
        let settings = crate::models::RuntimeSettings::default();
        assert!(settings
            .dynamic_rules
            .iter()
            .any(|item| item.id == default_rule_id()));
    }

    #[test]
    fn resolve_rule_preset_target_matches_only_repository_presets() {
        let settings = crate::models::RuntimeSettings::default();
        let default_rule = default_dynamic_rule();
        assert_eq!(
            resolve_rule_preset_target(&settings, &default_rule),
            Some((
                default_rule_id().to_string(),
                crate::project_rules::Channel::Stable
            ))
        );

        let mut test_preset = default_rule.clone();
        test_preset.id = "cm-online-full-cf--dev".into();
        test_preset.source.kind = "remote".into();
        test_preset.source.url = String::new();
        assert_eq!(
            resolve_rule_preset_target(&settings, &test_preset),
            Some((
                default_rule_id().to_string(),
                crate::project_rules::Channel::Test
            ))
        );

        let mut preset_public = default_rule.clone();
        preset_public.id = "dyn-legacycopy".into();
        preset_public.source.kind = "remote".into();
        assert_eq!(
            resolve_rule_preset_target(&settings, &preset_public),
            Some((
                default_rule_id().to_string(),
                crate::project_rules::Channel::Stable
            ))
        );

        let mut preset_legacy = default_rule.clone();
        preset_legacy.id = "dyn-legacyroute".into();
        preset_legacy.source.url = "/__sg/rules/subgate-default.ini".into();
        assert_eq!(
            resolve_rule_preset_target(&settings, &preset_legacy),
            Some((
                default_rule_id().to_string(),
                crate::project_rules::Channel::Stable
            ))
        );

        preset_legacy.source.url = "/__sg/rules/subgate-default--dev.ini".into();
        assert_eq!(
            rule_summary(&settings, &preset_legacy).preset_channel,
            Some(crate::project_rules::Channel::Test)
        );

        let mut remote_rule = default_rule.clone();
        remote_rule.id = "third-party".into();
        remote_rule.source.url = "https://example.com/rules/custom.ini".into();
        assert_eq!(resolve_rule_preset_target(&settings, &remote_rule), None);

        let mut manual_rule = default_rule.clone();
        manual_rule.id = "manual-only".into();
        manual_rule.source.kind = "manual".into();
        manual_rule.source.url = String::new();
        assert_eq!(resolve_rule_preset_target(&settings, &manual_rule), None);

        let summary = rule_summary(&settings, &remote_rule);
        assert!(!summary.is_preset);
        assert_eq!(summary.preset_channel, None);
        assert!(!summary.preset_modified);
        let detail = rule_detail(&settings, &manual_rule);
        assert!(!detail.is_preset);
        assert!(!detail.preset_modified);

        // 刚导入的草稿版 cm-online-full-cf 未修改时不应被误标为已修改
        let mut imported_draft = default_rule.clone();
        imported_draft.status = "draft".into();
        imported_draft.published_at = None;
        imported_draft.description =
            "CM_Online_Full_CF（ACL4SSR Online Full CF）静态基座加网关动态调整的预设规则".into();
        let draft_summary = rule_summary(&settings, &imported_draft);
        assert!(draft_summary.is_preset);
        assert!(!draft_summary.preset_modified);

        // 忽略迁移造成的 entry.id 差异：语义相同不应误报 preset_modified
        let mut migrated_ids = default_rule.clone();
        if let Some(first) = migrated_ids.spec.entries.first_mut() {
            first.id = "migrated-entry-id".into();
        }
        assert!(!rule_summary(&settings, &migrated_ids).preset_modified);

        // 关闭开发通道时，开发版预设不可重置
        let mut no_test = settings.clone();
        no_test.project_rules_include_test = false;
        let detail = rule_detail(&no_test, &test_preset);
        assert_eq!(detail.preset_channel, Some(crate::project_rules::Channel::Test));
        assert!(!detail.preset_modified);
    }

    #[test]
    fn create_draft_from_import_preserves_preset_id_and_rejects_duplicate() {
        let mut settings = crate::models::RuntimeSettings::default();
        settings.dynamic_rules.clear();
        let sample_ini = crate::builtin_rules::all()[0].static_config;
        let preset_url =
            "https://raw.githubusercontent.com/geekMus/subgate/main/rules/presets/cm-online-full-cf/routing.ini";
        let payload = parse_ini_import_payload(preset_url, sample_ini, &settings)
            .expect("preset ini should parse");

        let imported = create_draft_from_import(&mut settings, payload.clone(), Some("cm-online-full-cf"))
            .expect("should import with exact preset id");
        assert_eq!(imported.id, "cm-online-full-cf");
        assert_eq!(imported.status, "draft");

        let dup = create_draft_from_import(&mut settings, payload.clone(), Some("cm-online-full-cf"));
        assert_eq!(dup.unwrap_err().0, StatusCode::CONFLICT);

        let custom = create_draft_from_import(&mut settings, payload, None)
            .expect("non-preset import should generate random id");
        assert!(custom.id.starts_with("dyn-"));
    }

    #[test]
    fn parse_ini_import_payload_recognizes_public_preset_and_generic_remote_url() {
        let settings = crate::models::RuntimeSettings::default();
        let sample_ini = crate::builtin_rules::all()[0].static_config;
        let preset_url =
            "https://raw.githubusercontent.com/geekMus/subgate/main/rules/presets/cm-online-full-cf/routing.ini";
        let payload = parse_ini_import_payload(preset_url, sample_ini, &settings)
            .expect("preset ini should parse");
        assert_eq!(payload.source.kind, "remote");
        assert_eq!(payload.source.group, "项目规则");
        assert_eq!(payload.source.url, preset_url);
        assert_eq!(payload.id, "cm-online-full-cf");

        let custom_url = "https://example.com/lists/my-rules.ini?token=1";
        let custom_payload = parse_ini_import_payload(custom_url, sample_ini, &settings)
            .expect("custom ini should parse");
        assert_eq!(custom_payload.source.kind, "remote");
        assert_eq!(custom_payload.source.group, "远程规则");
        assert_eq!(custom_payload.source.url, custom_url);
        assert_eq!(custom_payload.name, "my-rules");
    }

    #[test]
    fn rule_name_allows_200_chars_and_validates_public_sync() {
        let name = "规".repeat(MAX_RULE_NAME_CHARS);
        assert_eq!(normalize_rule_name(&name).unwrap(), name);
        let too_long = "规".repeat(MAX_RULE_NAME_CHARS + 1);
        assert!(normalize_rule_name(&too_long)
            .unwrap_err()
            .contains(&MAX_RULE_NAME_CHARS.to_string()));
        let validation = validation_with_name(
            &default_dynamic_rule().spec,
            &default_dynamic_rule().profile,
            Some(&too_long),
        );
        assert!(validation.issues.iter().any(|issue| {
            issue.code == "name.tooLong"
                && issue.params.get("max").map(String::as_str) == Some("200")
        }));

        let mut settings = RuntimeSettings::default();
        let mut rule = settings
            .dynamic_rules
            .iter()
            .find(|rule| rule.id == default_rule_id())
            .cloned()
            .expect("default rule");
        rule.name = name.clone();
        let normalized = normalize_dynamic_rule(rule, true).unwrap();
        assert_eq!(normalized.name, name);
        sync_public_entry(&mut settings, &normalized, None).unwrap();
        let items = std::mem::take(&mut settings.remote_configs);
        let normalized_items =
            normalize_remote_configs_with_rules(items, &settings.dynamic_rules).unwrap();
        assert!(normalized_items.iter().any(|item| {
            item.dynamic_rule_id.as_deref() == Some(default_rule_id()) && item.label == name
        }));
    }

    #[test]
    fn inspect_targets_include_library_and_public_static_rules() {
        let mut settings = crate::models::RuntimeSettings::default();
        settings.remote_configs.push(crate::models::RemoteConfigItem {
            group: "静态".into(),
            label: "静态规则".into(),
            url: "https://example.com/ACL4SSR_Online.ini".into(),
            tags: vec![],
            is_default: false,
            builtin_id: None,
            dynamic_rule_id: None,
        });
        let targets = collect_inspect_targets(&settings);
        assert!(targets
            .iter()
            .any(|target| target.kind == "rule" && target.rule_id.as_deref() == Some(default_rule_id())));
        assert!(targets.iter().any(|target| {
            target.kind == "public"
                && target
                    .url
                    .as_deref()
                    .is_some_and(|url| url.contains("ACL4SSR_Online.ini"))
        }));
        // 规则已由规则库目标覆盖，不会在规则配置里重复列出。
        assert_eq!(
            targets.iter().filter(|target| target.kind == "rule").count(),
            settings.dynamic_rules.len()
        );
        let keys: HashSet<&str> = targets.iter().map(|target| target.key.as_str()).collect();
        assert_eq!(keys.len(), targets.len());
    }

    #[test]
    fn parses_roundtrips_and_validates_builtin_ini() {
        let spec = builtin_spec();
        assert!(spec
            .entries
            .iter()
            .any(|entry| entry.target == "🎯 全球直连" && entry.kind == "url"));
        assert!(spec
            .entries
            .iter()
            .any(|entry| entry.kind == "inline" && entry.value == "GEOIP,CN"));
        assert!(spec
            .entries
            .iter()
            .any(|entry| entry.kind == "inline" && entry.value == "FINAL"));
        assert!(spec
            .groups
            .iter()
            .any(|group| group.name == "🚀 节点选择" && group.kind == "select"));
        let rendered = render_ini_from_spec(&spec);
        assert!(rendered.contains("[custom]"));
        assert!(rendered.contains("ruleset=🎯 全球直连,"));
        assert!(rendered.contains("custom_proxy_group=🚀 节点选择"));
        let reparsed = parse_ini_content(&rendered).expect("reparse rendered ini");
        assert_eq!(reparsed.entries.len(), spec.entries.len());
        assert_eq!(reparsed.groups.len(), spec.groups.len());
        let validation = validate_spec(&spec, &RulePostprocessProfile::default());
        assert!(validation.ok, "{:?}", validation.issues);
        assert_eq!(validation.stats.extra_rules, 0);
    }

    #[test]
    fn disabled_region_groups_leave_only_static_targets_and_active_policy_hints() {
        let spec = parse_ini_content("[custom]\nruleset=DIRECT,[]FINAL\n").unwrap();
        let mut rule = DynamicRule {
            spec,
            ..Default::default()
        };
        let before = build_preview(&rule.spec, &rule.profile, None);
        assert!(!before.dynamic_groups_hint.is_empty());
        let settings = RuntimeSettings::default();
        let fingerprint = dynamic_rule_cache_fingerprint(&rule, &settings);

        rule.profile.region_groups_enabled = false;
        assert_ne!(
            fingerprint,
            dynamic_rule_cache_fingerprint(&rule, &settings)
        );
        rule.profile.auto_rename_nodes = true;
        let preview = build_preview(&rule.spec, &rule.profile, None);
        assert!(preview.dynamic_groups_hint.is_empty());
        let report = inspect_dynamic_rule(&rule, &settings, None);
        assert_eq!(
            report.summary.dynamic_features,
            ["autoRenameNodes", "dropDirectOnlyGroups", "preventDnsLeak"]
        );
        assert!(report.routing.region_splits.is_empty());
        let omitted = collect_omitted_dynamic_policies(&rule.profile, "ini");
        assert!(omitted.iter().any(|s| s.contains("重命名")));
        assert!(
            !omitted
                .iter()
                .any(|s| s.contains("地区") || s.contains("兜底"))
        );

        let name = &before.dynamic_groups_hint[0];
        rule.spec.entries[0].target = name.clone();
        let validation = validate_spec(&rule.spec, &rule.profile);
        assert!(
            validation
                .issues
                .iter()
                .any(|i| i.code == "entry.unknownTarget")
        );
        rule.spec.groups.push(RuleGroupSpec {
            name: name.clone(),
            kind: "select".into(),
            members: vec!["[]DIRECT".into()],
            ..Default::default()
        });
        assert!(validate_spec(&rule.spec, &rule.profile).ok);
    }

    #[test]
    fn inspection_uses_the_effective_policy_and_only_declared_selectors() {
        let mut rule = DynamicRule {
            spec: parse_ini_content(
                "[custom]\nruleset=☑ Main,[]FINAL\ncustom_proxy_group=☑ Main`select`.*\n",
            )
            .unwrap(),
            ..Default::default()
        };
        let mut settings = RuntimeSettings {
            region_policy_geo_fallback: true,
            geo_mode: "local".into(),
            ..Default::default()
        };
        rule.spec.groups.push(RuleGroupSpec {
            name: "Chain".into(),
            kind: "relay".into(),
            ..Default::default()
        });
        let profile = &mut rule.profile;
        profile.region_group_template.kind = "fallback".into();
        profile.region_group_template.url = "https://private.example.test/probe".into();
        profile.upstream_url = "https://private.example.test/source".into();
        profile.region_fallback_name = "🌐 节点".into();
        profile.region_selectors.all = vec!["☑ Main".into(), "Missing".into()];
        profile.region_selectors.preferred = BTreeMap::from([
            ("☑️ Main".into(), vec!["TW".into()]),
            ("Chain".into(), vec!["GB".into()]),
            ("Missing".into(), vec!["CA".into()]),
        ]);
        profile.removed_groups = vec!["private-pattern-*".into()];
        profile.extra_rules = vec!["DOMAIN,extra.test,DIRECT".into()];
        let report = inspect_dynamic_rule(&rule, &settings, None);
        assert_eq!(report.routing.region_splits.len(), 1);
        assert_eq!(report.routing.region_splits[0].iso2, "TW");
        assert_eq!(report.routing.region_splits[0].selectors, ["☑ Main"]);
        assert!(!serde_json::to_string(&report).unwrap().contains("private"));
        let policy = report.summary.dynamic_policy.unwrap();
        assert_eq!(
            report.summary.dynamic_features,
            [
                "regionGroups",
                "selectorPolicy",
                "regionFallback",
                "regionPruneUnused",
                "extraRules",
                "dropDirectOnlyGroups",
                "removedGroups",
                "preventDnsLeak",
            ]
        );
        assert_eq!(
            policy.items.iter().map(|item| &item.id).collect::<Vec<_>>(),
            report.summary.dynamic_features.iter().collect::<Vec<_>>()
        );
        assert!(policy.notices.is_empty());
        for item in &policy.items {
            assert_ne!(item.title.zh, item.title.en, "{}", item.id);
            assert_ne!(item.description.zh, item.description.en, "{}", item.id);
            assert!(!item.description.en.contains('{'), "{}", item.id);
        }
        assert!(policy.items[0].description.en.contains("failover"));
        assert!(policy.items[0].description.zh.contains("保留原名"));
        assert!(policy.items[1].description.en.contains('1'));
        assert!(policy.items[2].description.en.contains("🌐 节点"));

        settings.geo_mode = "off".into();
        rule.profile.region_groups_enabled = false;
        rule.profile.extra_rules.clear();
        rule.profile.removed_groups.clear();
        rule.profile.drop_direct_only_groups = false;
        rule.profile.prevent_dns_leak = false;
        rule.profile.auto_rename_nodes = true;
        rule.profile.node_rename_style = NodeRenameStyle::EntryPrefix;
        let report = inspect_dynamic_rule(&rule, &settings, None);
        assert!(report.routing.region_splits.is_empty());
        assert_eq!(report.summary.dynamic_features, ["nodeEntryPrefix"]);
        assert_eq!(report.summary.dynamic_policy.unwrap().notices.len(), 1);

        rule.profile.auto_rename_nodes = false;
        let summary = inspect_dynamic_rule(&rule, &settings, None).summary;
        assert!(summary.dynamic_features.is_empty());
        assert_eq!(summary.dynamic_policy, Some(PolicyInspection::default()));
    }

    #[test]
    fn edits_render_validation_and_route_preview() {
        let content = "[custom]
ruleset=Direct,[]GEOIP,CN
ruleset=Proxy,[]DOMAIN-SUFFIX,example.com
ruleset=Proxy,[]FINAL
custom_proxy_group=Proxy`select`.*
custom_proxy_group=Direct`select`[]DIRECT
";
        let mut spec = parse_ini_content(content).expect("parse");
        let validation = validate_spec(&spec, &RulePostprocessProfile::default());
        assert!(validation.ok, "{:?}", validation.issues);
        spec.entries[1].enabled = false;
        spec.entries.insert(
            1,
            RuleEntrySpec {
                id: "custom".into(),
                target: "Proxy".into(),
                value: "DOMAIN-SUFFIX,bad domain".into(),
                kind: "inline".into(),
                enabled: true,
            },
        );
        let invalid = validate_spec(&spec, &RulePostprocessProfile::default());
        assert!(!invalid.ok);
        assert!(invalid.issues.iter().any(|issue| issue.code == "rule.invalidDomain"));
        spec.entries[1].value = "DOMAIN-SUFFIX,example.org".into();
        let profile = RulePostprocessProfile {
            extra_rules: vec!["DOMAIN-SUFFIX,bar.org,DIRECT".into()],
            ..Default::default()
        };
        let validation = validate_spec(&spec, &profile);
        assert!(validation.ok, "{:?}", validation.issues);
        let rendered = render_ini_from_spec(&spec);
        assert!(!rendered.contains("example.com"));
        assert!(rendered.contains("ruleset=Proxy,[]DOMAIN-SUFFIX,example.org"));

        let preview = build_preview(&spec, &profile, Some("https://www.example.com/path"));
        let route = preview.route_test.expect("route test");
        assert_eq!(route.kind.as_deref(), Some("final"), "disabled rule should fall through to final: {route:?}");
        assert_eq!(route.target.as_deref(), Some("Proxy"));
        let preview = build_preview(&spec, &profile, Some("sub.example.org"));
        let route = preview.route_test.expect("route test");
        assert_eq!(route.kind.as_deref(), Some("inline"));
        assert_eq!(route.target.as_deref(), Some("Proxy"));
        let preview = build_preview(&spec, &profile, Some("foo.bar.org"));
        let route = preview.route_test.expect("route test");
        assert_eq!(route.kind.as_deref(), Some("extra"), "{route:?}");
        assert_eq!(route.target.as_deref(), Some("DIRECT"));
        let preview = build_preview(&spec, &profile, Some("unmatched.invalid"));
        let route = preview.route_test.expect("route test");
        assert_eq!(route.kind.as_deref(), Some("final"));
        assert_eq!(route.target.as_deref(), Some("Proxy"));
        let preview = build_preview(&spec, &profile, Some("!!!"));
        let route = preview.route_test.expect("route test");
        assert!(!route.valid_input);
        assert!(!route.matched);
        assert_eq!(route.target, None);
        assert_eq!(route.kind.as_deref(), Some("none"));
    }

    #[test]
    fn normalizes_specs_and_reports_syntax_problems() {
        let spec = RuleSpec {
            entries: vec![
                RuleEntrySpec {
                    id: "a".into(),
                    target: "Proxy".into(),
                    value: "[]DOMAIN-SUFFIX,bad domain".into(),
                    kind: "inline".into(),
                    enabled: true,
                },
                RuleEntrySpec {
                    id: "b".into(),
                    target: "Missing".into(),
                    value: "IP-CIDR,999.1.1.0/24".into(),
                    kind: "inline".into(),
                    enabled: true,
                },
                RuleEntrySpec {
                    id: "c".into(),
                    target: "Proxy".into(),
                    value: "https://example.com/x.list".into(),
                    kind: "url".into(),
                    enabled: true,
                },
            ],
            groups: vec![RuleGroupSpec {
                name: "Proxy".into(),
                kind: "select".into(),
                members: vec![".*".into()],
                raw: "Proxy`select`.*".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let normalized = normalize_rule_spec(spec.clone()).expect("normalize");
        assert_eq!(normalized.entries[0].value, "DOMAIN-SUFFIX,bad domain");
        assert!(normalized.entries[0].id == "a" && normalized.entries[1].id == "b");
        let validation = validate_spec(&spec, &RulePostprocessProfile::default());
        assert!(!validation.ok);
        let codes: Vec<&str> = validation.issues.iter().map(|issue| issue.code.as_str()).collect();
        assert!(codes.contains(&"rule.invalidDomain"), "{codes:?}");
        assert!(codes.contains(&"entry.unknownTarget"), "{codes:?}");
        assert!(codes.contains(&"rule.invalidCidr"), "{codes:?}");
        assert!(codes.contains(&"spec.noFinal"), "{codes:?}");

        let profile = RulePostprocessProfile {
            extra_rules: vec![
                "DOMAIN-SUFFIX,ok.example,DIRECT".into(),
                "DOMAIN-SUFFIX,bad domain,DIRECT".into(),
                "BADRULE".into(),
            ],
            ..Default::default()
        };
        let with_extra = validate_spec(&spec, &profile);
        assert!(with_extra
            .issues
            .iter()
            .any(|issue| issue.field.as_deref() == Some("extraRules") && issue.code == "rule.invalidDomain"));
        assert!(with_extra
            .issues
            .iter()
            .any(|issue| issue.field.as_deref() == Some("extraRules") && issue.code == "extra.invalidFormat"));
    }

    #[test]
    fn external_rule_list_analysis_is_data_driven() {
        let content = "DOMAIN-SUFFIX,doubleclick.net,REJECT
DOMAIN-SUFFIX,bilibili.com,国内媒体
DOMAIN-SUFFIX,openai.com,AI
DOMAIN-SUFFIX,netflix.com,Streaming
GEOIP,CN,DIRECT
MATCH,Proxy
";
        let report = inspect_external_content(content, Some("demo"), None).expect("inspect");
        assert_eq!(report.target_kind, "external");
        assert_eq!(report.summary.format, "ruleList");
        assert_eq!(report.summary.final_target, "Proxy");
        assert_eq!(report.summary.final_role, "proxy");
        let caps: Vec<&str> = report.capabilities.iter().map(|c| c.id.as_str()).collect();
        assert!(caps.contains(&"adblock"), "{caps:?}");
        assert!(caps.contains(&"streaming"), "{caps:?}");
        assert!(caps.contains(&"ai"), "{caps:?}");
        assert!(caps.contains(&"china"), "{caps:?}");
        assert!(caps.contains(&"globalProxy"), "{caps:?}");
        assert_eq!(report.routing.china_mode, "china_direct_proxy_split");
        assert!(!report.routing.china_direct.is_empty());
        assert!(report.routing.region_splits.is_empty());
        let adblock = report.capabilities.iter().find(|c| c.id == "adblock").unwrap();
        assert_eq!(adblock.count, 1);
    }

    #[test]
    fn external_ini_analysis_detects_china_and_japan_splits() {
        let content = "[custom]
ruleset=🇯🇵 日本节点,https://example.com/Japan.list
ruleset=🌏 国内直连,https://example.com/ChinaDomain.list
ruleset=🛑 广告拦截,https://example.com/BanAD.list
ruleset=🐟 漏网之鱼,[]FINAL
custom_proxy_group=🇯🇵 日本节点`select`.*
custom_proxy_group=🌏 国内直连`select`[]DIRECT
custom_proxy_group=🛑 广告拦截`select`[]REJECT
custom_proxy_group=🐟 漏网之鱼`select`[]🇯🇵 日本节点`[]DIRECT
";
        let report = inspect_external_content(content, Some("jp"), None).expect("inspect");
        assert_eq!(report.summary.format, "ini");
        assert_eq!(report.routing.final_target, "🐟 漏网之鱼");
        assert_eq!(report.routing.final_role, "proxy");
        assert_eq!(report.routing.china_mode, "china_direct_proxy_split");
        let caps: Vec<&str> = report.capabilities.iter().map(|c| c.id.as_str()).collect();
        assert!(caps.contains(&"adblock"), "{caps:?}");
        assert!(caps.contains(&"china"), "{caps:?}");
        let jp = report
            .routing
            .region_splits
            .iter()
            .find(|split| split.iso2 == "JP")
            .expect("JP region split");
        assert_eq!(jp.kind, "routed");
        assert!(jp.targets.iter().any(|target| target.contains("日本节点")));
        assert!(jp
            .evidence
            .iter()
            .any(|evidence| evidence.kind == "ruleset" && evidence.label.contains("Japan")));
    }

    #[test]
    fn clash_yaml_and_dynamic_rule_analysis_use_rule_content() {
        let yaml = "proxies: []
proxy-groups:
  - name: Ads
    type: select
    proxies: [REJECT, DIRECT]
  - name: Proxy
    type: select
    proxies: [DIRECT]
rules:
  - DOMAIN-SUFFIX,ads.example,Ads
  - GEOIP,CN,DIRECT
  - MATCH,Proxy
";
        let report = inspect_external_content(yaml, Some("yaml"), None).expect("inspect yaml");
        assert_eq!(report.summary.format, "clashYaml");
        assert_eq!(report.summary.final_target, "Proxy");
        assert_eq!(report.routing.final_role, "direct");
        assert_eq!(report.routing.china_mode, "china_direct_default");
        let caps: Vec<&str> = report.capabilities.iter().map(|c| c.id.as_str()).collect();
        assert!(caps.contains(&"adblock"), "{caps:?}");

        let mut spec = builtin_spec();
        spec.entries.push(RuleEntrySpec {
            id: "custom-final".into(),
            target: "🚀 节点选择".into(),
            value: "DOMAIN-SUFFIX,example.org".into(),
            kind: "inline".into(),
            enabled: true,
        });
        let profile = RulePostprocessProfile {
            extra_rules: vec!["DOMAIN-SUFFIX,example.net,DIRECT".into()],
            region_aliases: vec![crate::region_policy::RegionAliasRule {
                token: "Hinet".into(),
                iso2: "TW".into(),
            }],
            ..Default::default()
        };
        let rule = DynamicRule {
            id: "dyn-test".into(),
            name: "测试规则".into(),
            status: "published".into(),
            spec,
            profile,
            ..Default::default()
        };
        let report = inspect_dynamic_rule(&rule, &RuntimeSettings::default(), None);
        assert_eq!(report.target_kind, "internal");
        assert_eq!(report.rule_id, "dyn-test");
        assert_eq!(report.summary.final_target, "🐟 漏网之鱼");
        assert_eq!(report.routing.final_role, "proxy");
        assert!(report
            .summary
            .dynamic_features
            .contains(&"regionGroups".to_string()));
        assert!(report
            .summary
            .dynamic_features
            .contains(&"extraRules".to_string()));
        assert!(!report
            .summary
            .dynamic_features
            .contains(&"aliases".to_string()));
        let caps: Vec<&str> = report.capabilities.iter().map(|c| c.id.as_str()).collect();
        for expected in [
            "adblock",
            "streaming",
            "ai",
            "telegram",
            "microsoft",
            "apple",
            "gaming",
            "china",
        ] {
            assert!(caps.contains(&expected), "missing {expected}: {caps:?}");
        }
        assert!(report
            .capabilities
            .iter()
            .any(|item| item.id == "extraRules" && item.count == 1));
        assert_eq!(report.routing.china_mode, "china_direct_proxy_split");
        assert!(report.routing.region_splits.iter().any(|split| split.iso2 == "TW"));
        assert!(report.routing.region_splits.iter().any(|split| split.iso2 == "HK"));
    }

    #[test]
    fn route_helpers_and_dynamic_rule_validation_work() {
        assert_eq!(
            dynamic_rule_id_from_config_url("https://rules.subgate.invalid/__sg/rules/dyn-abc123.ini"),
            Some("dyn-abc123".to_string())
        );
        assert_eq!(
            dynamic_rule_id_from_config_url("http://127.0.0.1:27100/__sg/rules/dyn-abc123.ini?x=1"),
            Some("dyn-abc123".to_string())
        );
        assert_eq!(
            dynamic_rule_id_from_config_url(
                "https://rules.subgate.invalid/__sg/rules/subgate-online-full-cf.ini"
            ),
            None
        );
        assert_eq!(
            dynamic_rule_route_path("dyn-abc123"),
            "/__sg/rules/dyn-abc123.ini"
        );
        assert!(!is_valid_rule_id("Bad ID"));
        assert!(is_valid_domain("sub.example.com"));
        assert!(!is_valid_domain("https://example.com/path"));
        assert!(!is_valid_domain("example"));
        assert!(!is_valid_domain("bad domain.com"));

        let mut rule = DynamicRule {
            id: "dyn-abc123".into(),
            name: "  My Rule  ".into(),
            status: "published".into(),
            spec: parse_ini_content("[custom]
ruleset=Proxy,[]FINAL
custom_proxy_group=Proxy`select`.*
").unwrap(),
            ..Default::default()
        };
        rule = normalize_dynamic_rule(rule, true).expect("normalize published rule");
        assert_eq!(rule.name, "My Rule");
        assert!(rule.published_at.is_some());
        assert!(rule_content_hash(&rule).len() == 64);
        assert!(rule_ini_etag(&rule).starts_with('"'));
        let settings = crate::models::RuntimeSettings::default();
        assert!(
            dynamic_rule_public_url(&rule.id, &settings)
                .ends_with("/__sg/rules/dyn-abc123.ini")
        );
        assert_eq!(
            dynamic_rule_fetch_url(&rule.id, &settings, Some("http://127.0.0.1:27100/sub?x=1")),
            "http://127.0.0.1:27100/__sg/rules/dyn-abc123.ini"
        );
        let with_bogus_public = crate::models::RuntimeSettings {
            public_base_url: "https://bogus-display.invalid/".into(),
            ..crate::models::RuntimeSettings::default()
        };
        assert_eq!(
            dynamic_rule_fetch_url(
                &rule.id,
                &with_bogus_public,
                Some("http://127.0.0.1:27100/sub?x=1")
            ),
            "http://127.0.0.1:27100/__sg/rules/dyn-abc123.ini"
        );
        assert_eq!(
            dynamic_rule_fetch_url(&rule.id, &with_bogus_public, Some("https://live.example.com/sub")),
            "https://live.example.com/__sg/rules/dyn-abc123.ini"
        );
        let duplicate = vec![rule.clone(), rule];
        assert!(normalize_dynamic_rules(duplicate).is_err());
    }

    #[test]
    fn render_ini_synthesizes_group_raw_when_empty() {
        let spec = normalize_rule_spec(RuleSpec {
            entries: vec![],
            groups: vec![
                RuleGroupSpec {
                    name: "MySelect".into(),
                    kind: "select".into(),
                    members: vec!["[]DIRECT".into(), ".*".into()],
                    raw: String::new(),
                    ..Default::default()
                },
                RuleGroupSpec {
                    name: "Auto".into(),
                    kind: "url-test".into(),
                    members: vec![".*".into()],
                    test_url: "http://www.gstatic.com/generate_204".into(),
                    interval: Some(300),
                    timeout: Some(5),
                    tolerance: Some(0),
                    raw: String::new(),
                },
            ],
            options: RuleOptionsSpec::default(),
        })
        .unwrap();
        let rendered = render_ini_from_spec(&spec);
        assert!(rendered.contains("custom_proxy_group=MySelect`select`[]DIRECT`.*"), "{rendered}");
        assert!(
            rendered.contains("custom_proxy_group=Auto`url-test`.*`http://www.gstatic.com/generate_204`300,5,0"),
            "{rendered}"
        );
    }

    #[test]
    fn rule_export_and_import_round_trip_is_lossless_and_creates_new_draft() {
        let mut original = DynamicRule {
            id: "my-custom-rule".into(),
            name: "测试导出规则".into(),
            description: "用于校验导出与导入无损".into(),
            status: "published".into(),
            public_enabled: false,
            source: RuleSourceInfo {
                kind: "manual".into(),
                label: "手动编写".into(),
                group: "自定义".into(),
                url: String::new(),
                builtin_id: None,
            },
            spec: RuleSpec {
                entries: vec![
                    RuleEntrySpec {
                        id: "e1".into(),
                        kind: "inline".into(),
                        target: "DIRECT".into(),
                        value: "DOMAIN-SUFFIX,example.com".into(),
                        enabled: true,
                    },
                    RuleEntrySpec {
                        id: "e2".into(),
                        kind: "inline".into(),
                        target: "🚀 节点选择".into(),
                        value: "FINAL".into(),
                        enabled: true,
                    },
                ],
                groups: vec![RuleGroupSpec {
                    name: "🚀 节点选择".into(),
                    kind: "select".into(),
                    members: vec!["[]DIRECT".into()],
                    test_url: String::new(),
                    interval: None,
                    timeout: None,
                    tolerance: None,
                    raw: "🚀 节点选择`select`[]DIRECT".into(),
                }],
                options: RuleOptionsSpec::default(),
            },
            profile: RulePostprocessProfile {
                region_groups_enabled: false,
                auto_rename_nodes: true,
                node_rename_style: NodeRenameStyle::EntryPrefix,
                ..Default::default()
            },
            created_at: 1000,
            updated_at: 2000,
            published_at: Some(2000),
        };
        original = normalize_dynamic_rule(original, true).expect("valid original rule");

        let exported = build_rule_export_payload(&original);
        let bytes = serde_json::to_vec(&exported).expect("serialize export payload");
        let parsed = parse_rule_import_payload(&bytes).expect("parse exported payload");

        assert_eq!(parsed.format, RULE_EXPORT_FORMAT);
        assert_eq!(parsed.version, RULE_EXPORT_VERSION);
        assert_eq!(parsed.name, original.name);
        assert_eq!(parsed.description, original.description);
        assert_eq!(parsed.source, original.source);
        assert_eq!(parsed.spec, original.spec);
        assert_eq!(parsed.profile, original.profile);

        let mut settings = crate::models::RuntimeSettings::default();
        settings.dynamic_rules.clear();
        settings.dynamic_rules.push(original.clone());
        let imported = create_draft_from_import(&mut settings, parsed, None).expect("create draft");
        assert_ne!(imported.id, original.id);
        assert_eq!(imported.status, "draft");
        assert_eq!(imported.published_at, None);
        assert_eq!(imported.spec, original.spec);
        assert_eq!(imported.profile, original.profile);
        assert_eq!(settings.dynamic_rules.len(), 2);
        assert_eq!(settings.dynamic_rules[0].id, original.id);
        assert_eq!(settings.dynamic_rules[0].status, "published");
    }

    #[test]
    fn rule_import_rejects_invalid_schema_unknown_fields_bad_types_and_oversize() {
        // 1. Unknown field rejected
        let unknown_field = br#"{"format":"subgate.rule","version":1,"name":"ok","spec":{"entries":[],"groups":[],"options":{}},"extra":1}"#;
        assert_eq!(
            parse_rule_import_payload(unknown_field).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        // 2. Wrong format / version rejected
        let bad_format = br#"{"format":"other","version":1,"name":"ok","spec":{"entries":[],"groups":[],"options":{}}}"#;
        assert_eq!(
            parse_rule_import_payload(bad_format).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        let bad_version = br#"{"format":"subgate.rule","version":99,"name":"ok","spec":{"entries":[],"groups":[],"options":{}}}"#;
        assert_eq!(
            parse_rule_import_payload(bad_version).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        // 3. Wrong field types rejected
        let bad_type = br#"{"format":"subgate.rule","version":1,"name":123,"spec":{"entries":[],"groups":[],"options":{}}}"#;
        assert_eq!(
            parse_rule_import_payload(bad_type).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        let bad_tags = br#"{"format":"subgate.rule","version":1,"name":"ok","tags":"not-array","spec":{"entries":[],"groups":[],"options":{}}}"#;
        assert_eq!(
            parse_rule_import_payload(bad_tags).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        // 4. Over-length name / too many tags rejected
        let long_name = format!(
            r#"{{"format":"subgate.rule","version":1,"name":"{}","spec":{{"entries":[],"groups":[],"options":{{}}}}}}"#,
            "a".repeat(MAX_RULE_NAME_CHARS + 1)
        );
        assert_eq!(
            parse_rule_import_payload(long_name.as_bytes()).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        // 5. Oversize payload rejected with 413
        let oversized = vec![b' '; MAX_RULE_IMPORT_BYTES + 1];
        assert_eq!(
            parse_rule_import_payload(&oversized).unwrap_err().0,
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }

    #[test]
    fn standalone_export_renders_ini_clash_and_json_with_ruleset_modes() {
        let settings = RuntimeSettings {
            public_base_url: "https://sub.example.com".into(),
            ..RuntimeSettings::default()
        };
        let mut rs_map = HashMap::new();
        rs_map.insert(
            "cn-games".to_string(),
            crate::rule_sets::RuleSetRecord {
                id: "cn-games".into(),
                name: "CN Games".into(),
                description: String::new(),
                behavior: "domain".into(),
                content: "+.aki-game.com\n".into(),
                public_enabled: true,
                created_at: 1,
                updated_at: 1,
            },
        );
        let spec = RuleSpec {
            entries: vec![
                RuleEntrySpec {
                    id: "e1".into(),
                    target: "HiddenGroup".into(),
                    value: "cn-games".into(),
                    kind: "ruleset".into(),
                    enabled: true,
                },
                RuleEntrySpec {
                    id: "e2".into(),
                    target: "DIRECT".into(),
                    value: "GEOIP,CN".into(),
                    kind: "inline".into(),
                    enabled: true,
                },
                RuleEntrySpec {
                    id: "e3".into(),
                    target: "Proxy".into(),
                    value: "FINAL".into(),
                    kind: "inline".into(),
                    enabled: true,
                },
            ],
            groups: vec![
                RuleGroupSpec {
                    name: "Proxy".into(),
                    kind: "select".into(),
                    members: vec!["[]DIRECT".into(), "[]HiddenGroup".into()],
                    ..Default::default()
                },
                RuleGroupSpec {
                    name: "HiddenGroup".into(),
                    kind: "select".into(),
                    members: vec!["[]DIRECT".into()],
                    ..Default::default()
                },
            ],
            options: RuleOptionsSpec::default(),
        };
        let profile = RulePostprocessProfile {
            removed_groups: vec!["HiddenGroup".into()],
            extra_rules: vec!["DOMAIN-SUFFIX,extra.test,DIRECT".into()],
            prevent_dns_leak: true,
            auto_rename_nodes: true,
            ..RulePostprocessProfile::default()
        };

        let headers = HeaderMap::from_iter([(
            header::ORIGIN,
            HeaderValue::from_static("https://admin.example.org:8080"),
        )]);
        let base = export_public_base(&settings, &headers, 8443);
        assert_eq!(base.as_deref(), Some("https://sub.example.com"));
        assert_eq!(
            export_public_base(&RuntimeSettings::default(), &headers, 8443).as_deref(),
            Some("https://admin.example.org:8443")
        );
        let ini_inline = render_standalone_export(
            "demo",
            "Demo Rule",
            "",
            &spec,
            &profile,
            &rs_map,
            base.as_deref(),
            "ini",
            "inline",
            true,
        );
        assert_eq!(ini_inline.inlined_rule_sets, 1);
        assert!(ini_inline.content.contains("ruleset=DIRECT,[]DOMAIN-SUFFIX,aki-game.com"));
        assert!(ini_inline.content.contains("ruleset=DIRECT,[]GEOIP,CN,no-resolve"));
        assert!(ini_inline.content.contains("ruleset=DIRECT,[]DOMAIN-SUFFIX,extra.test"));
        assert!(!ini_inline.content.contains("custom_proxy_group=HiddenGroup`"));
        assert!(ini_inline.omitted_dynamic_policies.iter().any(|m| m.contains("重命名")));

        let ini_url = render_standalone_export(
            "demo",
            "Demo Rule",
            "",
            &spec,
            &profile,
            &rs_map,
            base.as_deref(),
            "ini",
            "url",
            true,
        );
        assert_eq!(ini_url.inlined_rule_sets, 0);
        assert!(ini_url.content.contains("https://sub.example.com/rulesets/cn-games.classical.list"));

        let clash_inline = render_standalone_export(
            "demo",
            "Demo Rule",
            "",
            &spec,
            &profile,
            &rs_map,
            base.as_deref(),
            "clash",
            "inline",
            true,
        );
        assert!(clash_inline.content.contains("geosite-cn:"));
        assert!(clash_inline.content.contains("RULE-SET,geosite-cn,DIRECT"));
        assert!(clash_inline.content.contains("type: inline"));
        assert!(clash_inline.content.contains("dns:"));
        assert!(clash_inline.content.contains("DOMAIN-SUFFIX,extra.test,DIRECT"));

        let json_out = render_standalone_export(
            "demo",
            "Demo Rule",
            "",
            &spec,
            &profile,
            &rs_map,
            base.as_deref(),
            "json",
            "inline",
            true,
        );
        assert_eq!(json_out.format, "json");
        assert!(json_out.omitted_dynamic_policies.is_empty());
    }
}


