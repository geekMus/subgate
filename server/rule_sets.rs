use std::collections::HashSet;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::app::AppState;
use crate::auth::sha256_hex;
use crate::db::now_ms;
use crate::models::RuntimeSettings;

pub const RULE_SET_ROUTE_PREFIX: &str = "/rulesets/";
pub const MAX_RULE_SETS: usize = 200;
pub const MAX_RULE_SET_ID_CHARS: usize = 64;
pub const MAX_RULE_SET_NAME_CHARS: usize = 120;
pub const MAX_RULE_SET_DESC_CHARS: usize = 240;
pub const MAX_RULE_SET_CONTENT_BYTES: usize = 1_048_576;
pub const MAX_RULE_SET_LINES: usize = 20_000;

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
    pub rule_count: usize,
    pub referenced_by: Vec<RuleSetRef>,
    pub public_list_url: String,
    pub public_yaml_url: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetDetail {
    pub id: String,
    pub name: String,
    pub description: String,
    pub behavior: String,
    pub content: String,
    pub public_enabled: bool,
    pub rule_count: usize,
    pub referenced_by: Vec<RuleSetRef>,
    pub public_list_url: String,
    pub public_yaml_url: String,
    pub created_at: i64,
    pub updated_at: i64,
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

fn default_true() -> bool {
    true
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

pub fn render_list_text(rs: &RuleSetRecord) -> String {
    let entries = clean_entries(&rs.content);
    if entries.is_empty() {
        return String::new();
    }
    let mut out = entries.join("\n");
    out.push('\n');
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

pub fn rule_set_etag(body: &str) -> String {
    format!("\"{}\"", sha256_hex(body))
}

pub fn public_urls(settings: &RuntimeSettings, id: &str) -> (String, String) {
    let base = settings.public_base_url.trim().trim_end_matches('/');
    let prefix = if !base.is_empty()
        && url::Url::parse(base)
            .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
    {
        format!("{base}{RULE_SET_ROUTE_PREFIX}")
    } else {
        RULE_SET_ROUTE_PREFIX.to_string()
    };
    (format!("{prefix}{id}.list"), format!("{prefix}{id}.yaml"))
}

pub fn parse_public_route(path: &str) -> Option<(String, bool)> {
    let rest = path.strip_prefix(RULE_SET_ROUTE_PREFIX)?;
    if rest.contains('/') {
        return None;
    }
    let (id, is_yaml) = if let Some(stem) = rest.strip_suffix(".list") {
        (stem, false)
    } else if let Some(stem) = rest.strip_suffix(".txt") {
        (stem, false)
    } else if let Some(stem) = rest.strip_suffix(".yaml") {
        (stem, true)
    } else {
        let stem = rest.strip_suffix(".yml")?;
        (stem, true)
    };
    is_valid_rule_set_id(id).then(|| (id.to_owned(), is_yaml))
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
    let (public_list_url, public_yaml_url) = public_urls(settings, &record.id);
    RuleSetSummary {
        id: record.id.clone(),
        name: record.name.clone(),
        description: record.description.clone(),
        behavior: record.behavior.clone(),
        public_enabled: record.public_enabled,
        rule_count: clean_entries(&record.content).len(),
        referenced_by: references_for(settings, &record.id),
        public_list_url,
        public_yaml_url,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

fn to_detail(settings: &RuntimeSettings, record: &RuleSetRecord) -> RuleSetDetail {
    let (public_list_url, public_yaml_url) = public_urls(settings, &record.id);
    RuleSetDetail {
        id: record.id.clone(),
        name: record.name.clone(),
        description: record.description.clone(),
        behavior: record.behavior.clone(),
        content: record.content.clone(),
        public_enabled: record.public_enabled,
        rule_count: clean_entries(&record.content).len(),
        referenced_by: references_for(settings, &record.id),
        public_list_url,
        public_yaml_url,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

fn normalize_content_text(content: &str) -> String {
    content
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n")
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
    let existing = match state.db.list_rule_sets() {
        Ok(list) => list,
        Err(err) => return err_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    if existing.len() >= MAX_RULE_SETS {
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
    let existing_ids: HashSet<String> = existing.into_iter().map(|r| r.id).collect();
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
        public_enabled: input.public_enabled.unwrap_or(default_true()),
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
        assert_eq!(
            render_list_text(&d_rec),
            "+.example.com\nexact.test\n*.sub.test\n"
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
    }

    #[test]
    fn sqlite_crud_and_route_parsing() {
        let db = GuardDatabase::open(":memory:").unwrap();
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
        assert_eq!(db.count_rule_sets().unwrap(), 1);
        assert_eq!(db.get_rule_set("cn-games").unwrap().unwrap().name, "CN Games");
        assert_eq!(db.list_rule_sets().unwrap().len(), 1);
        assert_eq!(db.delete_rule_set("cn-games").unwrap(), 1);
        assert!(db.get_rule_set("cn-games").unwrap().is_none());

        assert_eq!(
            parse_public_route("/rulesets/cn-games.list"),
            Some(("cn-games".into(), false))
        );
        assert_eq!(
            parse_public_route("/rulesets/cn-games.yaml"),
            Some(("cn-games".into(), true))
        );
        assert!(parse_public_route("/rulesets/a/b.list").is_none());
        assert!(parse_public_route("/rulesets/geosite-cn.list").is_none());
    }
}
