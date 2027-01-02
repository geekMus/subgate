use std::collections::HashSet;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::app::AppState;
use crate::db::now_ms;
use crate::models::RuntimeSettings;

pub const RULE_SET_ROUTE_PREFIX: &str = "/rulesets/";
pub const MAX_RULE_SETS: usize = 200;
pub const MAX_RULE_SET_ID_CHARS: usize = 64;
pub const MAX_RULE_SET_NAME_CHARS: usize = 120;
pub const MAX_RULE_SET_DESC_CHARS: usize = 240;
pub const MAX_RULE_SET_CONTENT_BYTES: usize = 1_048_576;
pub const MAX_RULE_SET_LINES: usize = 20_000;

// The original inline-block migration targets this specific historical preset.
pub const DEFAULT_DIRECT_RULE_SET_ID: &str = crate::project_rules::legacy::SET;

pub fn preset_rule_set_by_id(id: &str) -> Option<RuleSetRecord> {
    let target = id.trim().to_ascii_lowercase();
    let def = crate::project_rules::embedded_catalog()
        .rule_sets.iter().find(|item| item.id == target)?;
    let now = now_ms();
    Some(RuleSetRecord {
        id: def.id.clone(),
        name: def.name.clone(),
        description: def.description.clone(),
        behavior: def.behavior.clone(),
        content: normalize_content_text(crate::project_rules::embedded_content(&def.file)?),
        public_enabled: true,
        created_at: now,
        updated_at: now,
    })
}

pub fn is_preset_rule_set_id(id: &str) -> bool {
    crate::project_rules::is_known_rule_set_preset(id)
}

pub fn resolve_rule_set_preset_target(
    settings: &RuntimeSettings,
    id: &str,
) -> Option<(String, crate::project_rules::Channel)> {
    let (base_id, channel) = crate::project_rules::split_rule_set_route_id(id)?;
    if !is_preset_rule_set_id(&base_id) {
        return None;
    }
    if channel == crate::project_rules::Channel::Test && !settings.project_rules_include_test {
        return None;
    }
    Some((base_id, channel))
}

pub(crate) fn build_preset_baseline(
    settings: &RuntimeSettings,
    preset_id: &str,
    channel: crate::project_rules::Channel,
) -> Option<RuleSetRecord> {
    let route = crate::project_rules::route_id(preset_id, channel);
    let now = now_ms();
    let resolved = crate::project_rules::resolve_rule_set_or_embedded(settings, &route)?;
    Some(RuleSetRecord {
        id: route,
        name: channel.display_name(&resolved.meta.name),
        description: resolved.meta.description,
        behavior: resolved.meta.behavior,
        content: normalize_content_text(&resolved.content),
        public_enabled: true,
        created_at: now,
        updated_at: now,
    })
}

pub fn is_preset_modified(settings: &RuntimeSettings, record: &RuleSetRecord) -> bool {
    let Some((base_id, channel)) = resolve_rule_set_preset_target(settings, &record.id) else {
        return false;
    };
    let Some(baseline) = build_preset_baseline(settings, &base_id, channel) else {
        return false;
    };
    record.name != baseline.name
        || record.description != baseline.description
        || !record.behavior.eq_ignore_ascii_case(&baseline.behavior)
        || normalize_content_text(&record.content) != baseline.content
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub behavior: String,
    pub content: String,
    pub public_enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetRef {
    pub rule_id: String,
    pub rule_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub behavior: String,
    pub public_enabled: bool,
    pub is_preset: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_channel: Option<crate::project_rules::Channel>,
    pub preset_modified: bool,
    pub rule_count: usize,
    pub referenced_by: Vec<RuleSetRef>,
    pub ini_url: String,
    pub public_list_url: String,
    pub public_yaml_url: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetDetail {
    #[serde(flatten)]
    pub summary: RuleSetSummary,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetPresetItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub behavior: String,
    pub rule_count: usize,
    pub exists: bool,
    pub modified: bool,
    pub public_list_url: String,
    pub public_yaml_url: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleSetImportInput {
    pub kind: String,
    pub preset_id: Option<String>,
    pub channel: Option<String>,
    pub overwrite: Option<bool>,
    pub url: Option<String>,
    pub filename: Option<String>,
    pub content: Option<String>,
    pub id: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub behavior: Option<String>,
    pub public_enabled: Option<bool>,
    pub skip_invalid: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetImportResponse {
    pub rule_set: RuleSetDetail,
    pub detected_behavior: String,
    pub skipped_count: usize,
    pub overwritten: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleSetInput {
    pub id: Option<String>,
    pub name: String,
    pub description: String,
    pub behavior: String,
    pub content: String,
    pub public_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetIssue {
    pub line: usize,
    pub message: String,
    pub sample: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetValidation {
    pub ok: bool,
    pub count: usize,
    pub issues: Vec<RuleSetIssue>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleSetValidateInput {
    pub behavior: String,
    pub content: String,
}

#[derive(Debug, Deserialize, Default)]
pub struct DeleteRuleSetQuery {
    #[serde(default)]
    pub force: Option<String>,
}

fn err_response(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

pub fn is_valid_rule_set_id(id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_RULE_SET_ID_CHARS || id.eq_ignore_ascii_case("geosite-cn") {
        return false;
    }
    let bytes = id.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(*b, b'-' | b'_'))
}

fn normalize_behavior(raw: &str) -> Result<String, String> {
    let behavior = raw.trim().to_ascii_lowercase();
    if behavior.is_empty() {
        return Ok("classical".into());
    }
    match behavior.as_str() {
        "classical" | "domain" | "ipcidr" => Ok(behavior),
        _ => Err("规则集类型无效（仅支持 classical / domain / ipcidr）".into()),
    }
}

fn normalize_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("请填写规则集名称".into());
    }
    if name.chars().count() > MAX_RULE_SET_NAME_CHARS {
        return Err("规则集名称不能超过 120 个字符".into());
    }
    if name.chars().any(char::is_control) {
        return Err("规则集名称不能包含控制字符".into());
    }
    Ok(name.to_string())
}

fn normalize_description(raw: &str) -> Result<String, String> {
    let desc = raw.trim();
    if desc.chars().count() > MAX_RULE_SET_DESC_CHARS {
        return Err("规则集说明不能超过 240 个字符".into());
    }
    if desc.chars().any(|ch| ch.is_control() && ch != '\n') {
        return Err("规则集说明不能包含控制字符".into());
    }
    Ok(desc.to_string())
}

fn slugify_rule_set_id(name: &str, existing: &HashSet<String>) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.len() > 48 {
        slug.truncate(48);
        while slug.ends_with('-') {
            slug.pop();
        }
    }
    let base = if slug.is_empty() || slug == "geosite-cn" {
        "rs".to_string()
    } else {
        slug
    };
    let mut candidate = base.clone();
    let mut suffix = 2usize;
    while existing.contains(&candidate) || !is_valid_rule_set_id(&candidate) {
        let tail = format!("-{suffix}");
        let max_prefix = MAX_RULE_SET_ID_CHARS.saturating_sub(tail.len());
        let prefix = if base.len() > max_prefix {
            &base[..max_prefix]
        } else {
            &base
        };
        candidate = format!("{prefix}{tail}");
        suffix += 1;
    }
    candidate
}

fn strip_comment(raw: &str) -> Option<&str> {
    let line = raw.trim();
    if line.is_empty() || line.starts_with(['#', ';']) || line.starts_with("//") {
        return None;
    }
    let cleaned = line
        .split_once(" #")
        .map_or(line, |(head, _)| head.trim_end());
    (!cleaned.is_empty()).then_some(cleaned)
}

fn is_valid_domain_pattern(line: &str) -> bool {
    if line.is_empty()
        || line.len() > 253
        || line.chars().any(|c| c.is_whitespace() || c.is_control() || c == ',')
    {
        return false;
    }
    let body = line
        .strip_prefix("+.")
        .or_else(|| line.strip_prefix("*."))
        .or_else(|| line.strip_prefix('.'))
        .unwrap_or(line);
    if body.is_empty() || body.starts_with('.') || body.ends_with('.') || body.contains("..") {
        return false;
    }
    body.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'*')
    })
}

pub fn clean_entries(content: &str) -> Vec<String> {
    content
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(strip_comment)
        .map(str::to_owned)
        .collect()
}

pub fn validate_rule_set_content(behavior: &str, content: &str) -> RuleSetValidation {
    if content.len() > MAX_RULE_SET_CONTENT_BYTES {
        return RuleSetValidation {
            ok: false,
            count: 0,
            issues: vec![RuleSetIssue {
                line: 0,
                message: "规则集内容不能超过 1 MB".into(),
                sample: String::new(),
            }],
        };
    }
    let mut issues = Vec::new();
    let mut count = 0usize;
    let mode = behavior.trim().to_ascii_lowercase();
    for (idx, raw) in content.trim_start_matches('\u{feff}').lines().enumerate() {
        let Some(line) = strip_comment(raw) else {
            continue;
        };
        count += 1;
        if count > MAX_RULE_SET_LINES {
            if issues.len() < 50 {
                issues.push(RuleSetIssue {
                    line: idx + 1,
                    message: "规则集条目数量超过上限（最多 20000 条）".into(),
                    sample: line.chars().take(120).collect(),
                });
            }
            break;
        }
        let err = match mode.as_str() {
            "domain" => (!is_valid_domain_pattern(line)).then_some("域名格式无效"),
            "ipcidr" => line
                .parse::<ipnet::IpNet>()
                .err()
                .map(|_| "IP/CIDR 格式无效"),
            _ => {
                let upper = line.to_ascii_uppercase();
                if matches!(upper.as_str(), "MATCH" | "FINAL")
                    || upper.starts_with("RULE-SET,")
                    || upper.starts_with("SCRIPT,")
                    || upper.starts_with("SUB-RULE,")
                {
                    Some("classical 规则集不支持 MATCH/FINAL/RULE-SET/SCRIPT/SUB-RULE")
                } else if !crate::exchange::rules::valid_rule(line) {
                    Some("规则语法无效")
                } else {
                    None
                }
            }
        };
        if let Some(msg) = err
            && issues.len() < 50
        {
            issues.push(RuleSetIssue {
                line: idx + 1,
                message: msg.into(),
                sample: line.chars().take(120).collect(),
            });
        }
    }
    RuleSetValidation {
        ok: issues.is_empty(),
        count,
        issues,
    }
}

pub fn render_list_text(rs: RuleSetRecord, format: PublicFormat) -> String {
    if format == PublicFormat::Classical {
        let mut text = to_classical_lines(&rs).join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        return text;
    }
    let raw = rs.content.trim_start_matches('\u{feff}');
    let mut out = String::with_capacity(raw.len());
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if trimmed.starts_with(';') || trimmed.starts_with("//") {
            continue;
        }
        let cleaned = line
            .split_once(" #")
            .map_or(line, |(head, _)| head.trim_end());
        if !cleaned.trim().is_empty() {
            out.push_str(cleaned);
            out.push('\n');
        }
    }
    out
}

pub fn render_yaml_text(rs: &RuleSetRecord) -> String {
    let entries = clean_entries(&rs.content);
    let mut out = String::from("payload:\n");
    for entry in entries {
        let escaped = entry.replace('\'', "''");
        out.push_str(&format!("  - '{escaped}'\n"));
    }
    out
}

pub fn to_classical_lines(rs: &RuleSetRecord) -> Vec<String> {
    let entries = clean_entries(&rs.content);
    match rs.behavior.trim().to_ascii_lowercase().as_str() {
        "domain" => entries
            .into_iter()
            .map(|entry| {
                if let Some(suffix) = entry
                    .strip_prefix("+.")
                    .or_else(|| entry.strip_prefix("*."))
                    .or_else(|| entry.strip_prefix('.'))
                {
                    if suffix.contains('*') {
                        format!("DOMAIN-WILDCARD,{entry}")
                    } else {
                        format!("DOMAIN-SUFFIX,{suffix}")
                    }
                } else if entry.contains('*') {
                    format!("DOMAIN-WILDCARD,{entry}")
                } else {
                    format!("DOMAIN,{entry}")
                }
            })
            .collect(),
        "ipcidr" => entries
            .into_iter()
            .filter_map(|entry| {
                let net = entry.parse::<ipnet::IpNet>().ok()?;
                let kind = match net {
                    ipnet::IpNet::V4(_) => "IP-CIDR",
                    ipnet::IpNet::V6(_) => "IP-CIDR6",
                };
                Some(format!("{kind},{net},no-resolve"))
            })
            .collect(),
        _ => entries,
    }
}

fn public_urls(base: &str, id: &str) -> (String, String) {
    let prefix = format!("{base}{RULE_SET_ROUTE_PREFIX}{id}");
    (format!("{prefix}.list"), format!("{prefix}.yaml"))
}

#[derive(Debug, PartialEq, Eq)]
pub enum PublicFormat {
    List,
    Yaml,
    Classical,
}

/// Subconverter expects a classical list even when the stored lines are bare domains or CIDRs.
pub fn ini_rule_set_url(base: &str, id: &str, behavior: &str) -> String {
    let suffix = if behavior == "classical" { ".list" } else { ".classical.list" };
    format!("{base}{RULE_SET_ROUTE_PREFIX}{id}{suffix}")
}

pub fn parse_public_route(path: &str) -> Option<(String, PublicFormat)> {
    let rest = path.strip_prefix(RULE_SET_ROUTE_PREFIX)?;
    let (id, format) = if let Some(stem) = rest.strip_suffix(".classical.list") {
        (stem, PublicFormat::Classical)
    } else if let Some(stem) = rest.strip_suffix(".list").or_else(|| rest.strip_suffix(".txt")) {
        (stem, PublicFormat::List)
    } else {
        let stem = rest.strip_suffix(".yaml").or_else(|| rest.strip_suffix(".yml"))?;
        (stem, PublicFormat::Yaml)
    };
    is_valid_rule_set_id(id).then(|| (id.to_owned(), format))
}

fn references_for(settings: &RuntimeSettings, id: &str) -> Vec<RuleSetRef> {
    settings
        .dynamic_rules
        .iter()
        .filter(|rule| {
            rule.spec.entries.iter().any(|entry| {
                entry.kind.trim().eq_ignore_ascii_case("ruleset")
                    && entry.value.trim().eq_ignore_ascii_case(id)
            })
        })
        .map(|rule| RuleSetRef {
            rule_id: rule.id.clone(),
            rule_name: rule.name.clone(),
        })
        .collect()
}

fn to_summary(settings: &RuntimeSettings, record: &RuleSetRecord) -> RuleSetSummary {
    let base = crate::rule_center::valid_public_base(settings).unwrap_or_default();
    let (public_list_url, public_yaml_url) = public_urls(base, &record.id);
    let preset_channel = crate::project_rules::split_rule_set_route_id(&record.id)
        .filter(|(base, _)| is_preset_rule_set_id(base))
        .map(|(_, channel)| channel);
    RuleSetSummary {
        id: record.id.clone(),
        name: record.name.clone(),
        description: record.description.clone(),
        behavior: record.behavior.clone(),
        public_enabled: record.public_enabled,
        is_preset: preset_channel.is_some(),
        preset_channel,
        preset_modified: is_preset_modified(settings, record),
        rule_count: clean_entries(&record.content).len(),
        referenced_by: references_for(settings, &record.id),
        ini_url: ini_rule_set_url(base, &record.id, &record.behavior),
        public_list_url,
        public_yaml_url,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

fn to_detail(settings: &RuntimeSettings, record: &RuleSetRecord) -> RuleSetDetail {
    RuleSetDetail {
        summary: to_summary(settings, record),
        content: record.content.clone(),
    }
}

fn normalize_content_text(content: &str) -> String {
    content
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

struct ParsedImportPayload {
    content: String,
    detected_behavior: String,
    skipped_count: usize,
    meta_name: Option<String>,
    meta_description: Option<String>,
}

fn derive_name_from_source(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "导入规则集".into();
    }
    let last_segment = if let Ok(parsed) = url::Url::parse(trimmed) {
        parsed
            .path_segments()
            .and_then(|mut segs| segs.next_back())
            .unwrap_or("")
            .to_string()
    } else {
        trimmed
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(trimmed)
            .to_string()
    };
    let stem = crate::rule_center::rule_file_stem(last_segment.trim(), &["list", "txt", "yaml", "yml", "json"])
        .trim()
        .replace(['_', '-'], " ");
    let collapsed = stem.split_whitespace().collect::<Vec<_>>().join(" ");
    let result = if collapsed.is_empty() {
        "导入规则集".to_string()
    } else {
        collapsed
    };
    result.chars().take(MAX_RULE_SET_NAME_CHARS).collect()
}

fn detect_behavior(content: &str) -> &'static str {
    let sample: Vec<String> = clean_entries(content).into_iter().take(300).collect();
    if sample.is_empty() {
        return "classical";
    }
    if sample.iter().all(|line| line.parse::<ipnet::IpNet>().is_ok()) {
        return "ipcidr";
    }
    if sample
        .iter()
        .all(|line| !line.contains(',') && is_valid_domain_pattern(line))
    {
        return "domain";
    }
    "classical"
}

fn extract_yaml_payload(normalized: &str) -> Option<String> {
    if !normalized.contains("payload:") {
        return None;
    }
    let doc: serde_yaml::Value = serde_yaml::from_str(normalized).ok()?;
    let map = doc.as_mapping()?;
    let payload = map.get(serde_yaml::Value::String("payload".into()))?;
    let seq = payload.as_sequence()?;
    let mut lines = Vec::with_capacity(seq.len());
    for item in seq {
        if let Some(text) = item.as_str() {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    Some(out)
}

fn is_single_line_valid(mode: &str, line: &str) -> bool {
    match mode {
        "domain" => is_valid_domain_pattern(line),
        "ipcidr" => line.parse::<ipnet::IpNet>().is_ok(),
        _ => {
            let upper = line.to_ascii_uppercase();
            !(matches!(upper.as_str(), "MATCH" | "FINAL")
                || upper.starts_with("RULE-SET,")
                || upper.starts_with("SCRIPT,")
                || upper.starts_with("SUB-RULE,"))
                && crate::exchange::rules::valid_rule(line)
        }
    }
}

fn parse_and_detect_rule_set(
    raw: &str,
    requested_behavior: Option<&str>,
    skip_invalid: bool,
) -> Result<ParsedImportPayload, String> {
    let normalized = normalize_content_text(raw);
    if normalized.len() > MAX_RULE_SET_CONTENT_BYTES {
        return Err("规则集内容不能超过 1 MB".into());
    }
    let mut meta_name = None;
    let mut meta_description = None;
    let mut meta_behavior = None;
    let mut text = normalized.clone();

    let trimmed_start = normalized.trim_start();
    if trimmed_start.starts_with('{')
        && let Ok(json_val) = serde_json::from_str::<serde_json::Value>(trimmed_start)
        && let Some(obj) = json_val.as_object()
    {
        if let Some(content) = obj.get("content").and_then(serde_json::Value::as_str) {
            text = normalize_content_text(content);
            meta_name = obj
                .get("name")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            meta_description = obj
                .get("description")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            meta_behavior = obj
                .get("behavior")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_lowercase());
        } else if let Some(arr) = obj.get("payload").and_then(serde_json::Value::as_array) {
            let mut lines = Vec::with_capacity(arr.len());
            for item in arr {
                if let Some(s) = item.as_str() {
                    let line = s.trim();
                    if !line.is_empty() {
                        lines.push(line.to_string());
                    }
                }
            }
            text = if lines.is_empty() {
                String::new()
            } else {
                format!("{}\n", lines.join("\n"))
            };
        }
    } else if let Some(extracted) = extract_yaml_payload(&normalized) {
        text = extracted;
    }

    if text.len() > MAX_RULE_SET_CONTENT_BYTES {
        return Err("规则集内容不能超过 1 MB".into());
    }

    let req_clean = requested_behavior
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "auto");
    let detected_behavior = if let Some(explicit) = req_clean {
        normalize_behavior(&explicit)?
    } else if let Some(from_meta) = meta_behavior {
        if matches!(from_meta.as_str(), "classical" | "domain" | "ipcidr") {
            from_meta
        } else {
            detect_behavior(&text).to_string()
        }
    } else {
        detect_behavior(&text).to_string()
    };

    let mut skipped_count = 0usize;
    let final_content = if skip_invalid {
        let mut kept_lines = Vec::new();
        let mut valid_count = 0usize;
        for raw_line in text.lines() {
            let Some(cleaned) = strip_comment(raw_line) else {
                kept_lines.push(raw_line.to_string());
                continue;
            };
            if is_single_line_valid(&detected_behavior, cleaned) {
                if valid_count >= MAX_RULE_SET_LINES {
                    skipped_count += 1;
                    continue;
                }
                valid_count += 1;
                kept_lines.push(raw_line.to_string());
            } else {
                skipped_count += 1;
            }
        }
        if valid_count == 0 && !clean_entries(&text).is_empty() {
            return Err("未找到符合当前类型的有效规则条目".into());
        }
        let mut out = kept_lines.join("\n");
        if !out.is_empty() {
            out.push('\n');
        }
        out
    } else {
        let validation = validate_rule_set_content(&detected_behavior, &text);
        if !validation.ok {
            let first = validation
                .issues
                .first()
                .map(|i| format!("第 {} 行：{}", i.line, i.message))
                .unwrap_or_else(|| "规则集校验未通过".into());
            return Err(first);
        }
        text
    };

    Ok(ParsedImportPayload {
        content: final_content,
        detected_behavior,
        skipped_count,
        meta_name,
        meta_description,
    })
}

async fn fetch_remote_rule_set_text(state: &AppState, raw_url: &str) -> Result<String, String> {
    let url = state
        .outbound
        .validate_target(raw_url)
        .map_err(|err| err.message().to_string())?;
    state
        .outbound
        .check_resolved(&url)
        .await
        .map_err(|err| err.message().to_string())?;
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
            Ok(resp) => break resp,
            Err(_) if attempts < 2 => continue,
            Err(err) => return Err(format!("拉取远程规则集失败：{}", err)),
        }
    };
    if !response.status().is_success() {
        return Err(format!(
            "远程规则集服务器返回 HTTP {}",
            response.status().as_u16()
        ));
    }
    if let Some(len) = response.content_length()
        && len as usize > MAX_RULE_SET_CONTENT_BYTES
    {
        return Err("规则集内容不能超过 1 MB".into());
    }
    let bytes = crate::net_guard::read_response_bytes_limited(response, MAX_RULE_SET_CONTENT_BYTES)
        .await
        .map_err(|err| match err {
            crate::net_guard::ReadLimitedError::TooLarge => "规则集内容不能超过 1 MB".to_string(),
            crate::net_guard::ReadLimitedError::Transport(e) => {
                format!("读取远程规则集失败：{}", e)
            }
        })?;
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

fn build_rule_set_presets_report(
    settings: &RuntimeSettings,
    existing_records: &[RuleSetRecord],
) -> serde_json::Value {
    let base = crate::rule_center::valid_public_base(settings).unwrap_or_default();
    let raw_channels = crate::project_rules::rule_set_channel_snapshots(settings);
    let mut channels = Vec::with_capacity(raw_channels.len());
    for snap in raw_channels {
        let ch = crate::project_rules::Channel::parse(&snap.channel)
            .unwrap_or(crate::project_rules::Channel::Stable);
        let items: Vec<serde_json::Value> = snap
            .items
            .iter()
            .map(|item| {
                let route_id = crate::project_rules::route_id(&item.id, ch);
                let (public_list_url, public_yaml_url) = public_urls(base, &route_id);
                let existing = existing_records.iter().find(|r| r.id == route_id);
                let rule_count =
                    crate::project_rules::resolve_rule_set_or_embedded(settings, &route_id)
                        .map(|r| clean_entries(&r.content).len())
                        .unwrap_or(0);
                json!({
                    "id": item.id,
                    "routeId": route_id,
                    "name": item.name,
                    "description": item.description,
                    "behavior": item.behavior,
                    "file": item.file,
                    "url": item.url,
                    "sha256": item.sha256,
                    "ruleCount": rule_count,
                    "exists": existing.is_some(),
                    "modified": existing.is_some_and(|r| is_preset_modified(settings, r)),
                    "publicListUrl": public_list_url,
                    "publicYamlUrl": public_yaml_url,
                })
            })
            .collect();
        channels.push(json!({
            "channel": snap.channel,
            "branch": snap.branch,
            "fetchedAt": snap.fetched_at,
            "items": items,
            "error": snap.error,
            "stale": snap.stale,
        }));
    }
    let stable_items = crate::project_rules::effective_stable_rule_sets(settings);
    let presets: Vec<RuleSetPresetItem> = stable_items
        .iter()
        .map(|item| {
            let (public_list_url, public_yaml_url) = public_urls(base, &item.id);
            let existing = existing_records.iter().find(|r| r.id == item.id);
            let rule_count =
                crate::project_rules::resolve_rule_set_or_embedded(settings, &item.id)
                    .map(|r| clean_entries(&r.content).len())
                    .unwrap_or(0);
            RuleSetPresetItem {
                id: item.id.clone(),
                name: item.name.clone(),
                description: item.description.clone(),
                behavior: item.behavior.clone(),
                rule_count,
                exists: existing.is_some(),
                modified: existing.is_some_and(|r| is_preset_modified(settings, r)),
                public_list_url,
                public_yaml_url,
            }
        })
        .collect();
    json!({
        "enabled": settings.project_rules_enabled,
        "source": settings.project_rules_source,
        "includeTest": settings.project_rules_include_test,
        "testMatchesStable": crate::project_rules::rule_set_test_matches_stable(settings),
        "channels": channels,
        "presets": presets,
    })
}

pub async fn list_rule_set_presets_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let settings = state.get_settings();
    if settings.project_rules_enabled {
        let client = state.http.current();
        crate::project_rules::ensure_fresh(&client, &settings).await;
    }
    let existing_records = match state.db.list_rule_sets() {
        Ok(list) => list,
        Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    Json(build_rule_set_presets_report(&settings, &existing_records)).into_response()
}

pub async fn refresh_rule_set_presets_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let settings = state.get_settings();
    if settings.project_rules_enabled {
        let client = state.http.current();
        crate::project_rules::refresh(&client, &settings).await;
    }
    let existing_records = match state.db.list_rule_sets() {
        Ok(list) => list,
        Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    Json(build_rule_set_presets_report(&settings, &existing_records)).into_response()
}

pub async fn reset_rule_set_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let id = id.trim().to_ascii_lowercase();
    let settings = state.get_settings();
    let Some(existing) = (match state.db.get_rule_set(&id) {
        Ok(v) => v,
        Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }) else {
        return err_response(StatusCode::NOT_FOUND, "规则集不存在");
    };
    let Some((base_id, channel)) = resolve_rule_set_preset_target(&settings, &id) else {
        return if crate::project_rules::split_rule_set_route_id(&id)
            .is_some_and(|(_, ch)| ch == crate::project_rules::Channel::Test)
            && !settings.project_rules_include_test
        {
            err_response(StatusCode::BAD_REQUEST, "当前未启用开发通道")
        } else {
            err_response(StatusCode::BAD_REQUEST, "仅仓库预设规则集支持重置预设")
        };
    };
    if settings.project_rules_enabled {
        let _ = crate::project_rules::ensure_fresh_channel(
            &state.http.current(),
            &settings,
            channel,
            true,
        )
        .await;
    }
    let Some(mut record) = build_preset_baseline(&settings, &base_id, channel) else {
        return if channel == crate::project_rules::Channel::Test {
            err_response(
                StatusCode::BAD_GATEWAY,
                "无法拉取开发版规则集，请检查网络或点击刷新重试",
            )
        } else {
            err_response(StatusCode::NOT_FOUND, "预设规则集不存在")
        };
    };
    let _guard = crate::project_rules::lock_settings();
    match state.db.get_rule_set(&id) {
        Ok(Some(current)) if current == existing => {}
        Ok(Some(_)) => return err_response(StatusCode::CONFLICT, "规则已更新，请刷新后重试"),
        Ok(None) => return err_response(StatusCode::NOT_FOUND, "规则集不存在"),
        Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
    record.id = existing.id;
    record.public_enabled = existing.public_enabled;
    record.created_at = existing.created_at;
    record.updated_at = now_ms();
    if let Err(err) = state.db.upsert_rule_set(&record) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
    }
    state.bump_rule_sets_revision();
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule_set_reset",
        &record.id,
        &format!("preset={} channel={}", base_id, channel.as_str()),
    );
    Json(to_detail(&settings, &record)).into_response()
}

pub async fn import_rule_set_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RuleSetImportInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let kind = input.kind.trim().to_ascii_lowercase();
    let skip_invalid = input.skip_invalid.unwrap_or(false);

    if kind == "preset" {
        let preset_id = input
            .preset_id
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase();
        if preset_id.is_empty() {
            return err_response(StatusCode::BAD_REQUEST, "请选择要导入的预设规则集");
        }
        let preset_id = crate::project_rules::canonical_set_id(&preset_id);
        let channel_raw = input.channel.as_deref().unwrap_or("stable");
        let Some(channel) = crate::project_rules::Channel::parse(channel_raw) else {
            return err_response(StatusCode::BAD_REQUEST, "项目规则通道无效");
        };
        let settings = state.get_settings();
        if channel == crate::project_rules::Channel::Test && !settings.project_rules_include_test {
            return err_response(StatusCode::BAD_REQUEST, "当前未启用开发通道");
        }
        let route_id = crate::project_rules::route_id(preset_id, channel);
        if crate::project_rules::resolve_rule_set(&settings, &route_id).is_none()
            && settings.project_rules_enabled
        {
            let _ = crate::project_rules::ensure_fresh_channel(
                &state.http.current(),
                &settings,
                channel,
                false,
            )
            .await;
        }
        let Some(mut record) = build_preset_baseline(&settings, preset_id, channel) else {
            return if channel == crate::project_rules::Channel::Test {
                err_response(
                    StatusCode::BAD_GATEWAY,
                    "无法拉取开发版规则集，请检查网络或点击刷新重试",
                )
            } else {
                err_response(StatusCode::NOT_FOUND, "预设规则集不存在")
            };
        };
        let _guard = crate::project_rules::lock_settings();
        let current = match state.db.get_rule_set(&route_id) {
            Ok(record) => record,
            Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        };
        let existing = current.as_ref();
        let overwrite = input.overwrite.unwrap_or(false);
        if existing.is_some() && !overwrite {
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "error": "该预设规则集已存在",
                    "existingId": route_id,
                })),
            )
                .into_response();
        }
        if existing.is_none() {
            match state.db.count_rule_sets() {
                Ok(count) if count >= MAX_RULE_SETS => {
                    return err_response(StatusCode::BAD_REQUEST, "规则集数量已达上限（最多 200 个）");
                }
                Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
                _ => {}
            }
        }
        let now = now_ms();
        record.created_at = existing.map_or(now, |r| r.created_at);
        record.updated_at = now;
        record.public_enabled = input.public_enabled
            .or_else(|| existing.map(|record| record.public_enabled))
            .unwrap_or(false);
        if let Err(err) = state.db.upsert_rule_set(&record) {
            return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
        }
        state.bump_rule_sets_revision();
        crate::admin::audit(
            &state,
            Some(&headers),
            "",
            "rule_set_import",
            &record.id,
            &format!(
                "kind=preset channel={} overwrite={}",
                channel.as_str(),
                existing.is_some()
            ),
        );
        let settings = state.get_settings();
        let status = if existing.is_some() {
            StatusCode::OK
        } else {
            StatusCode::CREATED
        };
        return (
            status,
            Json(RuleSetImportResponse {
                detected_behavior: record.behavior.clone(),
                rule_set: to_detail(&settings, &record),
                skipped_count: 0,
                overwritten: existing.is_some(),
            }),
        )
            .into_response();
    }

    let (raw_text, source_hint) = match kind.as_str() {
        "url" => {
            let url = input.url.as_deref().map(str::trim).unwrap_or("");
            if url.is_empty() {
                return err_response(StatusCode::BAD_REQUEST, "请填写远程规则集地址");
            }
            match fetch_remote_rule_set_text(&state, url).await {
                Ok(text) => (text, url.to_string()),
                Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
            }
        }
        "file" => {
            let content = input.content.as_deref().unwrap_or("");
            if content.len() > MAX_RULE_SET_CONTENT_BYTES {
                return err_response(StatusCode::BAD_REQUEST, "规则集内容不能超过 1 MB");
            }
            if content.trim().is_empty() {
                return err_response(StatusCode::BAD_REQUEST, "导入文件内容为空");
            }
            let fname = input.filename.as_deref().unwrap_or("").trim().to_string();
            (content.to_string(), fname)
        }
        _ => {
            return err_response(
                StatusCode::BAD_REQUEST,
                "导入来源无效（仅支持 preset / url / file）",
            );
        }
    };

    let parsed = match parse_and_detect_rule_set(
        &raw_text,
        input.behavior.as_deref(),
        skip_invalid,
    ) {
        Ok(p) => p,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };

    let raw_name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or(parsed.meta_name)
        .unwrap_or_else(|| derive_name_from_source(&source_hint));
    let name = match normalize_name(&raw_name) {
        Ok(v) => v,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };
    let raw_desc = input
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or(parsed.meta_description)
        .unwrap_or_default();
    let description = match normalize_description(&raw_desc) {
        Ok(v) => v,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };
    let _guard = crate::project_rules::lock_settings();
    let existing_ids = match state.db.rule_set_ids() {
        Ok(ids) => ids,
        Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    if existing_ids.len() >= MAX_RULE_SETS {
        return err_response(StatusCode::BAD_REQUEST, "规则集数量已达上限（最多 200 个）");
    }
    let id = match input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let clean = raw.to_ascii_lowercase();
            if !is_valid_rule_set_id(&clean) {
                return err_response(
                    StatusCode::BAD_REQUEST,
                    "规则集标识无效（仅支持小写字母、数字、-、_，且不可为 geosite-cn）",
                );
            }
            if existing_ids.contains(&clean) {
                return err_response(StatusCode::CONFLICT, "规则集标识已存在");
            }
            clean
        }
        None => {
            let seed_name = if !name.is_empty() && name.chars().any(|c| c.is_ascii_alphanumeric()) {
                name.clone()
            } else {
                derive_name_from_source(&source_hint)
            };
            slugify_rule_set_id(&seed_name, &existing_ids)
        }
    };

    let now = now_ms();
    let record = RuleSetRecord {
        id,
        name,
        description,
        behavior: parsed.detected_behavior.clone(),
        content: parsed.content,
        public_enabled: input.public_enabled.unwrap_or(false),
        created_at: now,
        updated_at: now,
    };
    if let Err(err) = state.db.upsert_rule_set(&record) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
    }
    state.bump_rule_sets_revision();
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule_set_import",
        &record.id,
        &format!(
            "kind={} behavior={} skipped={}",
            kind, record.behavior, parsed.skipped_count
        ),
    );
    let settings = state.get_settings();
    (
        StatusCode::CREATED,
        Json(RuleSetImportResponse {
            detected_behavior: parsed.detected_behavior,
            rule_set: to_detail(&settings, &record),
            skipped_count: parsed.skipped_count,
            overwritten: false,
        }),
    )
        .into_response()
}

pub async fn list_rule_sets_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let settings = state.get_settings();
    match state.db.list_rule_sets() {
        Ok(records) => {
            let items: Vec<RuleSetSummary> = records.iter().map(|r| to_summary(&settings, r)).collect();
            Json(json!({ "ruleSets": items })).into_response()
        }
        Err(err) => err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

pub async fn get_rule_set_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let id = id.trim().to_ascii_lowercase();
    let settings = state.get_settings();
    match state.db.get_rule_set(&id) {
        Ok(Some(record)) => Json(to_detail(&settings, &record)).into_response(),
        Ok(None) => err_response(StatusCode::NOT_FOUND, "规则集不存在"),
        Err(err) => err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

pub async fn validate_rule_set_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RuleSetValidateInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let behavior = match normalize_behavior(&input.behavior) {
        Ok(v) => v,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };
    Json(validate_rule_set_content(&behavior, &input.content)).into_response()
}

pub async fn create_rule_set_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<RuleSetInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let _guard = crate::project_rules::lock_settings();
    let existing_ids = match state.db.rule_set_ids() {
        Ok(ids) => ids,
        Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    if existing_ids.len() >= MAX_RULE_SETS {
        return err_response(StatusCode::BAD_REQUEST, "规则集数量已达上限（最多 200 个）");
    }
    let name = match normalize_name(&input.name) {
        Ok(v) => v,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };
    let description = match normalize_description(&input.description) {
        Ok(v) => v,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };
    let behavior = match normalize_behavior(&input.behavior) {
        Ok(v) => v,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };
    let id = match input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let clean = raw.to_ascii_lowercase();
            if !is_valid_rule_set_id(&clean) {
                return err_response(
                    StatusCode::BAD_REQUEST,
                    "规则集标识无效（仅支持小写字母、数字、-、_，且不可为 geosite-cn）",
                );
            }
            if existing_ids.contains(&clean) {
                return err_response(StatusCode::CONFLICT, "规则集标识已存在");
            }
            clean
        }
        None => slugify_rule_set_id(&name, &existing_ids),
    };
    let content = normalize_content_text(&input.content);
    let validation = validate_rule_set_content(&behavior, &content);
    if !validation.ok {
        let first = validation
            .issues
            .first()
            .map(|i| format!("第 {} 行：{}", i.line, i.message))
            .unwrap_or_else(|| "规则集校验未通过".into());
        return err_response(StatusCode::BAD_REQUEST, first);
    }
    let now = now_ms();
    let record = RuleSetRecord {
        id,
        name,
        description,
        behavior,
        content,
        public_enabled: input.public_enabled.unwrap_or(false),
        created_at: now,
        updated_at: now,
    };
    if let Err(err) = state.db.upsert_rule_set(&record) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
    }
    state.bump_rule_sets_revision();
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule_set_create",
        &record.id,
        &format!("behavior={} count={}", record.behavior, validation.count),
    );
    let settings = state.get_settings();
    (StatusCode::CREATED, Json(to_detail(&settings, &record))).into_response()
}

pub async fn set_rule_set_sharing_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<crate::rule_center::SharingInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let _guard = crate::project_rules::lock_settings();
    let id = id.trim().to_ascii_lowercase();
    match state.db.set_rule_set_sharing(&id, input.public_enabled) {
        Ok(0) => return err_response(StatusCode::NOT_FOUND, "规则集不存在"),
        Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        Ok(_) => state.bump_rule_sets_revision(),
    }
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule_set_sharing",
        &id,
        &format!("publicEnabled={}", input.public_enabled),
    );
    Json(json!({ "publicEnabled": input.public_enabled })).into_response()
}

pub async fn update_rule_set_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<RuleSetInput>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let id = id.trim().to_ascii_lowercase();
    let _guard = crate::project_rules::lock_settings();
    let existing = match state.db.get_rule_set(&id) {
        Ok(Some(record)) => record,
        Ok(None) => return err_response(StatusCode::NOT_FOUND, "规则集不存在"),
        Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    let name = match normalize_name(&input.name) {
        Ok(v) => v,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };
    let description = match normalize_description(&input.description) {
        Ok(v) => v,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };
    let behavior = match normalize_behavior(&input.behavior) {
        Ok(v) => v,
        Err(msg) => return err_response(StatusCode::BAD_REQUEST, msg),
    };
    let content = normalize_content_text(&input.content);
    let validation = validate_rule_set_content(&behavior, &content);
    if !validation.ok {
        let first = validation
            .issues
            .first()
            .map(|i| format!("第 {} 行：{}", i.line, i.message))
            .unwrap_or_else(|| "规则集校验未通过".into());
        return err_response(StatusCode::BAD_REQUEST, first);
    }
    let now = now_ms();
    let record = RuleSetRecord {
        id: existing.id,
        name,
        description,
        behavior,
        content,
        public_enabled: input.public_enabled.unwrap_or(existing.public_enabled),
        created_at: existing.created_at,
        updated_at: now,
    };
    if let Err(err) = state.db.upsert_rule_set(&record) {
        return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
    }
    state.bump_rule_sets_revision();
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "rule_set_update",
        &record.id,
        &format!("behavior={} count={}", record.behavior, validation.count),
    );
    let settings = state.get_settings();
    Json(to_detail(&settings, &record)).into_response()
}

pub async fn delete_rule_set_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<DeleteRuleSetQuery>,
) -> Response {
    if let Some(res) = crate::admin::require_auth(&headers, &state) {
        return res;
    }
    let id = id.trim().to_ascii_lowercase();
    let _guard = crate::project_rules::lock_settings();
    let settings = state.get_settings();
    let refs = references_for(&settings, &id);
    let force = query
        .force
        .as_deref()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    if !refs.is_empty() && !force {
        let names = refs
            .iter()
            .map(|r| r.rule_name.as_str())
            .collect::<Vec<_>>()
            .join("、");
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!("规则集仍被以下规则引用：{}", names),
                "referencedBy": refs,
            })),
        )
            .into_response();
    }
    match state.db.delete_rule_set(&id) {
        Ok(0) => err_response(StatusCode::NOT_FOUND, "规则集不存在"),
        Ok(_) => {
            state.bump_rule_sets_revision();
            crate::admin::audit(&state, Some(&headers), "", "rule_set_delete", &id, "");
            Json(json!({ "ok": true, "deleted": id })).into_response()
        }
        Err(err) => err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::GuardDatabase;

    #[test]
    fn validates_and_renders_classical_domain_and_ipcidr_rule_sets() {
        assert!(is_valid_rule_set_id("my-games_1"));
        assert!(!is_valid_rule_set_id("geosite-cn"));
        assert!(!is_valid_rule_set_id("BadCase"));
        assert!(!is_valid_rule_set_id("-leading"));

        let c_val = validate_rule_set_content(
            "classical",
            "# comment\nDOMAIN-SUFFIX,aki-game.com\nIP-CIDR,192.0.2.0/24,no-resolve\n",
        );
        assert!(c_val.ok && c_val.count == 2);
        let c_bad = validate_rule_set_content("classical", "MATCH,DIRECT\nRULE-SET,foo\n");
        assert!(!c_bad.ok && c_bad.issues.len() == 2);

        let d_val = validate_rule_set_content("domain", "+.example.com\nfoo.bar.cn\n*.cdn.test\n");
        assert!(d_val.ok && d_val.count == 3);
        let d_rec = RuleSetRecord {
            id: "demo".into(),
            name: "Demo".into(),
            description: String::new(),
            behavior: "domain".into(),
            content: "# hdr\n+.example.com\nexact.test\n*.sub.test\n".into(),
            public_enabled: true,
            created_at: 1,
            updated_at: 1,
        };
        assert_eq!(
            to_classical_lines(&d_rec),
            vec![
                "DOMAIN-SUFFIX,example.com",
                "DOMAIN,exact.test",
                "DOMAIN-SUFFIX,sub.test",
            ]
        );
        assert_eq!(
            render_yaml_text(&d_rec),
            "payload:\n  - '+.example.com'\n  - 'exact.test'\n  - '*.sub.test'\n"
        );
        assert_eq!(render_list_text(d_rec.clone(), PublicFormat::List), d_rec.content);
        assert_eq!(
            render_list_text(d_rec.clone(), PublicFormat::Classical),
            "DOMAIN-SUFFIX,example.com\nDOMAIN,exact.test\nDOMAIN-SUFFIX,sub.test\n"
        );

        let ip_rec = RuleSetRecord {
            behavior: "ipcidr".into(),
            content: "198.51.100.0/24\n2001:db8::/32\n".into(),
            ..d_rec.clone()
        };
        assert!(validate_rule_set_content("ipcidr", &ip_rec.content).ok);
        assert!(!validate_rule_set_content("ipcidr", "not-an-ip").ok);
        assert_eq!(
            to_classical_lines(&ip_rec),
            vec![
                "IP-CIDR,198.51.100.0/24,no-resolve",
                "IP-CIDR6,2001:db8::/32,no-resolve",
            ]
        );

        let noisy_classical = RuleSetRecord {
            behavior: "classical".into(),
            content: "\u{feff}# header\n// slash comment\n; semicolon comment\nDOMAIN-SUFFIX,example.org # inline note\n\nIP-CIDR,198.51.100.0/24,no-resolve\n".into(),
            ..d_rec.clone()
        };
        assert_eq!(
            render_list_text(noisy_classical.clone(), PublicFormat::List),
            "# header\nDOMAIN-SUFFIX,example.org\n\nIP-CIDR,198.51.100.0/24,no-resolve\n"
        );
        assert_eq!(
            render_list_text(noisy_classical, PublicFormat::Classical),
            "DOMAIN-SUFFIX,example.org\nIP-CIDR,198.51.100.0/24,no-resolve\n"
        );
    }

    #[test]
    fn sqlite_crud_and_route_parsing() {
        let db = GuardDatabase::open(":memory:").unwrap();
        let initial_count = db.count_rule_sets().unwrap();
        assert_eq!(initial_count, 1);
        assert!(db.get_rule_set(DEFAULT_DIRECT_RULE_SET_ID).unwrap().is_some());
        let rec = RuleSetRecord {
            id: "cn-games".into(),
            name: "CN Games".into(),
            description: "Domestic games".into(),
            behavior: "domain".into(),
            content: "+.aki-game.com\n".into(),
            public_enabled: true,
            created_at: 10,
            updated_at: 10,
        };
        db.upsert_rule_set(&rec).unwrap();
        assert_eq!(db.count_rule_sets().unwrap(), initial_count + 1);
        assert_eq!(db.get_rule_set("cn-games").unwrap().unwrap().name, "CN Games");
        assert_eq!(db.list_rule_sets().unwrap().len(), initial_count + 1);
        assert_eq!(db.delete_rule_set("cn-games").unwrap(), 1);
        assert!(db.get_rule_set("cn-games").unwrap().is_none());

        assert_eq!(
            parse_public_route("/rulesets/cn-games.list"),
            Some(("cn-games".into(), PublicFormat::List))
        );
        assert_eq!(
            parse_public_route("/rulesets/cn-games.yaml"),
            Some(("cn-games".into(), PublicFormat::Yaml))
        );
        assert_eq!(
            parse_public_route("/rulesets/cn-games.classical.list"),
            Some(("cn-games".into(), PublicFormat::Classical))
        );
        assert!(parse_public_route("/rulesets/a/b.list").is_none());
        assert!(parse_public_route("/rulesets/geosite-cn.list").is_none());
    }

    #[test]
    fn preset_registry_and_import_parsers_work() {
        let preset = preset_rule_set_by_id(DEFAULT_DIRECT_RULE_SET_ID).expect("preset exists");
        assert_eq!(preset.behavior, "classical");
        assert!(preset.public_enabled);
        let entries = clean_entries(&preset.content);
        assert_eq!(entries.len(), 28);
        assert!(entries.contains(&"DOMAIN-SUFFIX,aki-game.com".to_string()));
        let settings = RuntimeSettings::default();
        assert!(!is_preset_modified(&settings, &preset));
        assert_eq!(
            to_summary(&settings, &preset).preset_channel,
            Some(crate::project_rules::Channel::Stable)
        );
        assert_eq!(
            resolve_rule_set_preset_target(&settings, "subgate-direct"),
            Some(("cn-game-cdn-direct".into(), crate::project_rules::Channel::Stable))
        );
        assert_eq!(
            resolve_rule_set_preset_target(&settings, "subgate-direct--dev"),
            Some(("cn-game-cdn-direct".into(), crate::project_rules::Channel::Test))
        );
        let mut no_test = settings.clone();
        no_test.project_rules_include_test = false;
        assert_eq!(
            resolve_rule_set_preset_target(&no_test, "subgate-direct--dev"),
            None
        );

        let mut modified = preset.clone();
        modified.content.push_str("DOMAIN-SUFFIX,extra.cn\n");
        assert!(is_preset_modified(&settings, &modified));

        let mut renamed = preset.clone();
        renamed.name = "自定义名称".into();
        assert!(is_preset_modified(&settings, &renamed));

        let mut privatized = preset.clone();
        privatized.public_enabled = false;
        // Restoring content must neither enable sharing nor flag a visibility-only edit.
        assert!(!is_preset_modified(&settings, &privatized));
        let mut annotated = preset.clone();
        annotated.content.push_str("# local comment\n");
        assert!(is_preset_modified(&settings, &annotated));

        // YAML payload extraction + auto behavior detection
        let yaml_domain = "payload:\n  - '+.foo.cn'\n  - 'exact.bar.cn'\n";
        let p_dom = parse_and_detect_rule_set(yaml_domain, Some("auto"), false).unwrap();
        assert_eq!(p_dom.detected_behavior, "domain");
        assert_eq!(clean_entries(&p_dom.content).len(), 2);

        let yaml_ip = "payload:\n  - '192.0.2.0/24'\n  - '2001:db8::/32'\n";
        let p_ip = parse_and_detect_rule_set(yaml_ip, None, false).unwrap();
        assert_eq!(p_ip.detected_behavior, "ipcidr");
        assert_eq!(clean_entries(&p_ip.content).len(), 2);

        // JSON rule set export format
        let json_rs = r#"{"format":"subgate.ruleset","name":"My List","description":"demo","behavior":"classical","content":"DOMAIN-SUFFIX,example.com\n"}"#;
        let p_json = parse_and_detect_rule_set(json_rs, Some("auto"), false).unwrap();
        assert_eq!(p_json.detected_behavior, "classical");
        assert_eq!(p_json.meta_name.as_deref(), Some("My List"));
        assert_eq!(p_json.meta_description.as_deref(), Some("demo"));

        // skip_invalid filters incompatible lines and counts them
        let dirty = "# comment\nDOMAIN-SUFFIX,ok.cn\nMATCH,DIRECT\nRULE-SET,nested\n";
        assert!(parse_and_detect_rule_set(dirty, Some("classical"), false).is_err());
        let p_skip = parse_and_detect_rule_set(dirty, Some("classical"), true).unwrap();
        assert_eq!(p_skip.skipped_count, 2);
        assert_eq!(clean_entries(&p_skip.content), vec!["DOMAIN-SUFFIX,ok.cn"]);

        assert_eq!(
            derive_name_from_source("https://example.com/rules/cn_games.yaml"),
            "cn games"
        );
        assert_eq!(derive_name_from_source("my-direct.list"), "my direct");
    }
}
