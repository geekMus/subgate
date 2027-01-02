//! 项目规则目录（Project Rule Catalog）。
//!
//! 每个预设包独立存放在 `rules/presets/<id>/`，目录由 `bun run rules:catalog` 生成。
//! 本模块只负责「按通道拉取、按 sha256 校验、按 TTL/ETag 缓存、按内容指纹去重」，
//! 不做任何规则语法合并（合并属于 `rule_center` / `region_policy` 的职责）。

mod embedded;
pub(crate) mod legacy;

pub use embedded::{default_item, embedded_catalog, embedded_content, embedded_item_content};
pub use legacy::{canonical_rule_id, canonical_set_id};

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::models::RemoteConfigTag;

pub const CATALOG_SCHEMA_VERSION: u32 = 1;
/// 项目规则默认来源（GitHub raw，按分支取目录）。
pub const DEFAULT_SOURCE_BASE: &str = "https://raw.githubusercontent.com/geekMus/subgate";
pub const STABLE_BRANCH: &str = "main";
pub const TEST_BRANCH: &str = "dev";
/// 开发版路由后缀：`<id>--dev`（不用 `@`，避免被 URL 编码器吃掉）。
pub const TEST_SUFFIX: &str = "--dev";
pub const MAX_RULE_BYTES: usize = 2 * 1024 * 1024;
/// 单次刷新全部规则文件的总体积上限，避免一次刷新拉取过多内容。
pub const MAX_TOTAL_RULE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_CATALOG_BYTES: usize = 512 * 1024;
pub const DEFAULT_TTL_SECS: u64 = 1800;
pub const MIN_TTL_SECS: u64 = 60;
pub const MAX_TTL_SECS: u64 = 86_400;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    Test,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Test => "test",
        }
    }

    pub fn branch(self) -> &'static str {
        match self {
            Channel::Stable => STABLE_BRANCH,
            Channel::Test => TEST_BRANCH,
        }
    }

    pub fn display_name(self, label: &str) -> String {
        match self {
            Channel::Stable => label.to_string(),
            Channel::Test => format!("{}（开发版）", label),
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "stable" | "main" | "release" => Some(Channel::Stable),
            "test" | "dev" | "development" | "beta" => Some(Channel::Test),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct CatalogItem {
    pub id: String,
    pub label: String,
    pub description: String,
    /// 相对 `rules/` 的静态 INI 文件路径。
    pub file: String,
    /// 对外公开地址（由来源基址、通道分支与 `file` 推导，不参与内容指纹）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    pub sha256: String,
    pub kind: String,
    pub tags: Vec<RemoteConfigTag>,
    pub dependencies: Vec<String>,
    #[serde(skip_deserializing)]
    pub dependency_digest: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct CatalogRuleSetItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub behavior: String,
    /// 相对 `rules/` 的规则集文件路径。
    pub file: String,
    /// 对外公开地址（由来源基址、通道分支与 `file` 推导，不参与内容指纹）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Catalog {
    pub schema_version: u32,
    pub default_rule_id: String,
    pub updated_at: u64,
    pub items: Vec<CatalogItem>,
    #[serde(default)]
    pub rule_sets: Vec<CatalogRuleSetItem>,
}

/// 单个规则集通道的对外快照。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetChannelSnapshot {
    pub channel: String,
    pub branch: String,
    pub fetched_at: u64,
    pub items: Vec<CatalogRuleSetItem>,
    pub error: Option<String>,
    pub stale: bool,
}

/// 单个通道的对外快照（可直接序列化给前端）。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSnapshot {
    pub channel: String,
    pub branch: String,
    pub fetched_at: u64,
    pub items: Vec<CatalogItem>,
    /// 拉取/校验失败时的最近错误；成功时为空。
    pub error: Option<String>,
    /// 是否处于「使用旧缓存」状态。
    pub stale: bool,
}

#[derive(Debug, Clone, Default)]
struct ChannelCache {
    etag: Option<String>,
    items: Vec<CatalogItem>,
    contents: BTreeMap<String, String>,
    rule_sets: Vec<CatalogRuleSetItem>,
    rule_set_contents: BTreeMap<String, String>,
    /// 拉取来源基址；来源变化时缓存必须失效，避免拿旧源 ETag 请求新源。
    source_base: String,
    fetched_at: u64,
    last_check: Option<Instant>,
    last_error: Option<String>,
}

#[derive(Debug, Default)]
struct ProjectRuleCache {
    stable: ChannelCache,
    test: ChannelCache,
}

fn refresh_guard() -> &'static tokio::sync::Mutex<()> {
    static GUARD: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    GUARD.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Serialize the read/modify/write step after any asynchronous preset fetch.
pub(crate) fn lock_settings() -> std::sync::MutexGuard<'static, ()> {
    static GUARD: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    GUARD.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// 从相对路径 `/__sg/rules/<id>.ini` 或完整 URL 中提取规范化的 `(id, channel)`。
pub fn parse_route_url(url: &str) -> Option<(String, Channel)> {
    let trimmed = url.trim();
    let without_query = trimmed
        .split(['?', '#'])
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    let path = if without_query.starts_with(crate::rule_center::RULE_ROUTE_PREFIX) {
        without_query
    } else {
        let after_scheme = without_query
            .strip_prefix("https://")
            .or_else(|| without_query.strip_prefix("http://"))?;
        let idx = after_scheme.find('/')?;
        &after_scheme[idx..]
    };
    let rest = path.strip_prefix(crate::rule_center::RULE_ROUTE_PREFIX)?;
    let stem = rest.strip_suffix(".ini")?;
    if stem.contains('/') {
        return None;
    }
    split_route_id(stem)
}

/// 规则配置里的 URL 是否指向指定的项目规则路由。
pub fn url_matches_route(url: &str, id: &str, channel: Channel) -> bool {
    parse_route_url(url)
        .is_some_and(|(parsed_id, parsed_channel)| parsed_id == id && parsed_channel == channel)
}

fn cache() -> &'static Mutex<ProjectRuleCache> {
    static CACHE: OnceLock<Mutex<ProjectRuleCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(ProjectRuleCache::default()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 统一按 LF 归一化后取 SHA-256：仓库在 Windows 上可能以 CRLF 落盘，
/// 而远端 raw 内容可能是 LF，不归一化会导致校验必然失败。
fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn sha256_hex_normalized(text: &str) -> String {
    sha256_hex(normalize_newlines(text).as_bytes())
}

/// 归一化内容指纹：只取影响下发结果的字段，按 id 排序，忽略版本号 / 时间戳 / 分支。
pub fn fingerprint(items: &[CatalogItem]) -> String {
    let mut normalized: Vec<(&str, &str, &str, &str, &str, String)> = items
        .iter()
        .map(|item| {
            let tags = item
                .tags
                .iter()
                .map(|tag| format!("{}={}", tag.text, tag.color))
                .collect::<Vec<_>>()
                .join(";");
            (
                item.id.as_str(),
                item.label.as_str(),
                item.description.as_str(),
                item.file.as_str(),
                item.sha256.as_str(),
                format!("{}:{tags}", item.dependency_digest),
            )
        })
        .collect();
    normalized.sort();
    let mut hasher = Sha256::new();
    for (id, label, description, file, sha, tags) in normalized {
        hasher.update(id.as_bytes());
        hasher.update([0x1f]);
        hasher.update(label.as_bytes());
        hasher.update([0x1f]);
        hasher.update(description.as_bytes());
        hasher.update([0x1f]);
        hasher.update(file.as_bytes());
        hasher.update([0x1f]);
        hasher.update(sha.as_bytes());
        hasher.update([0x1f]);
        hasher.update(tags.as_bytes());
        hasher.update([0x1e]);
    }
    hex::encode(hasher.finalize())
}

pub fn rule_set_fingerprint(items: &[CatalogRuleSetItem]) -> String {
    let mut normalized: Vec<(&str, &str, &str, &str, &str, &str)> = items
        .iter()
        .map(|item| {
            (
                item.id.as_str(),
                item.name.as_str(),
                item.description.as_str(),
                item.behavior.as_str(),
                item.file.as_str(),
                item.sha256.as_str(),
            )
        })
        .collect();
    normalized.sort();
    let mut hasher = Sha256::new();
    for (id, name, description, behavior, file, sha) in normalized {
        hasher.update(id.as_bytes());
        hasher.update([0x1f]);
        hasher.update(name.as_bytes());
        hasher.update([0x1f]);
        hasher.update(description.as_bytes());
        hasher.update([0x1f]);
        hasher.update(behavior.as_bytes());
        hasher.update([0x1f]);
        hasher.update(file.as_bytes());
        hasher.update([0x1f]);
        hasher.update(sha.as_bytes());
        hasher.update([0x1e]);
    }
    hex::encode(hasher.finalize())
}

/// 规则集路由 id 拆解：`cn-game-cdn-direct` → Stable；`cn-game-cdn-direct--dev` → Test。
pub fn split_rule_set_route_id(raw: &str) -> Option<(String, Channel)> {
    let raw = raw.trim().to_ascii_lowercase();
    let id = canonical_set_id(&raw).to_owned();
    if id.is_empty() || id.len() > crate::rule_sets::MAX_RULE_SET_ID_CHARS {
        return None;
    }
    if let Some(base) = id.strip_suffix(TEST_SUFFIX) {
        if !crate::rule_sets::is_valid_rule_set_id(base) {
            return None;
        }
        return Some((base.to_string(), Channel::Test));
    }
    if !crate::rule_sets::is_valid_rule_set_id(&id) {
        return None;
    }
    Some((id, Channel::Stable))
}

/// 路由 id 拆解：`cm-online-full-cf` → (`cm-online-full-cf`, Stable)；`cm-online-full-cf--dev` → Test。
pub fn split_route_id(raw: &str) -> Option<(String, Channel)> {
    let id = canonical_rule_id(raw.trim().trim_end_matches(".ini"));
    if id.is_empty() || id.len() > 64 {
        return None;
    }
    if let Some(base) = id.strip_suffix(TEST_SUFFIX) {
        if base.is_empty() {
            return None;
        }
        return Some((base.to_string(), Channel::Test));
    }
    Some((id.to_string(), Channel::Stable))
}

/// 生成对外路由 id。
pub fn route_id(id: &str, channel: Channel) -> String {
    match channel {
        Channel::Stable => id.to_string(),
        Channel::Test => format!("{id}{TEST_SUFFIX}"),
    }
}

pub fn normalize_source(raw: &str) -> Result<String, String> {
    let value = raw.trim().to_ascii_lowercase();
    match value.as_str() {
        "" | "auto" => Ok("auto".to_string()),
        "custom" => Ok(value),
        "mirror" | "self_hosted" => Ok("auto".to_string()),
        _ => Err("项目规则来源无效（支持 auto / custom）".into()),
    }
}

/// 自定义项目规则来源校验：仅允许 http(s) 且拒绝回环 / 内网字面量主机。
pub fn normalize_custom_base_url(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    let parsed = url::Url::parse(value)
        .map_err(|_| "项目规则自定义来源需为有效的 http(s) 地址".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("项目规则自定义来源需为有效的 http(s) 地址".into());
    }
    let Some(host) = parsed.host() else {
        return Err("项目规则自定义来源需为有效的 http(s) 地址".into());
    };
    let blocked = match host {
        url::Host::Ipv4(v4) => {
            v4.is_loopback() || v4.is_unspecified() || v4.is_private() || v4.is_link_local()
        }
        url::Host::Ipv6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.to_ipv4_mapped().is_some_and(|v4| {
                    v4.is_loopback() || v4.is_unspecified() || v4.is_private() || v4.is_link_local()
                })
        }
        url::Host::Domain(domain) => {
            let lower = domain.to_ascii_lowercase();
            lower == "localhost"
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
                || lower.ends_with(".localhost")
        }
    };
    if blocked {
        return Err("项目规则自定义来源不能指向本机或内网地址".into());
    }
    Ok(value.trim_end_matches('/').to_string())
}

pub fn normalize_ttl(raw: u64) -> u64 {
    if raw == 0 {
        DEFAULT_TTL_SECS
    } else {
        raw.clamp(MIN_TTL_SECS, MAX_TTL_SECS)
    }
}

fn source_base(settings: &crate::models::RuntimeSettings) -> String {
    let custom = settings.project_rules_custom_base_url.trim();
    if settings
        .project_rules_source
        .eq_ignore_ascii_case("custom")
        && !custom.is_empty()
    {
        return custom.trim_end_matches('/').to_string();
    }
    DEFAULT_SOURCE_BASE.to_string()
}

fn catalog_url(settings: &crate::models::RuntimeSettings, channel: Channel) -> String {
    format!(
        "{}/{}/rules/catalog.json",
        source_base(settings),
        channel.branch()
    )
}

pub fn default_public_rule_url(file: &str) -> String {
    format!(
        "{}/{}/rules/{}",
        DEFAULT_SOURCE_BASE,
        STABLE_BRANCH,
        file.trim_start_matches('/')
    )
}

pub fn public_rule_url(
    settings: &crate::models::RuntimeSettings,
    channel: Channel,
    file: &str,
) -> String {
    rule_url(settings, channel, file)
}

fn normalize_comparable_url(raw: &str) -> String {
    raw.trim()
        .split(['?', '#'])
        .next()
        .unwrap_or(raw)
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// 将公开规则地址（当前来源或默认仓库 raw 地址）反查为 `(CatalogItem, Channel, 规范公开地址)`。
pub fn match_public_url(
    settings: &crate::models::RuntimeSettings,
    raw_url: &str,
) -> Option<(CatalogItem, Channel, String)> {
    let target = normalize_comparable_url(raw_url);
    if target.is_empty() || !(target.starts_with("http://") || target.starts_with("https://")) {
        return None;
    }
    let embedded = embedded_catalog();
    if let Some(channel) = legacy::match_old_raw_url(raw_url)
        && let Some(item) = embedded.items.iter().find(|item| item.id == legacy::RULE)
    {
        let mut meta = item.clone();
        meta.url = public_rule_url(settings, channel, &meta.file);
        return Some((meta.clone(), channel, meta.url));
    }
    let (stable_cached, test_cached) = {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        (guard.stable.items.clone(), guard.test.items.clone())
    };
    for (channel, cached) in [
        (Channel::Stable, &stable_cached),
        (Channel::Test, &test_cached),
    ] {
        for item in cached.iter().chain(embedded.items.iter()) {
            let current_url = public_rule_url(settings, channel, &item.file);
            let default_url = format!(
                "{}/{}/rules/{}",
                DEFAULT_SOURCE_BASE,
                channel.branch(),
                item.file.trim_start_matches('/')
            );
            if target == normalize_comparable_url(&current_url)
                || target == normalize_comparable_url(&default_url)
            {
                let mut enriched = item.clone();
                enriched.url = current_url.clone();
                return Some((enriched, channel, current_url));
            }
        }
    }
    None
}

fn rule_url(
    settings: &crate::models::RuntimeSettings,
    channel: Channel,
    file: &str,
) -> String {
    format!(
        "{}/{}/rules/{}",
        source_base(settings),
        channel.branch(),
        file.trim_start_matches('/')
    )
}

fn valid_catalog(catalog: &Catalog) -> Result<(), String> {
    if catalog.schema_version != CATALOG_SCHEMA_VERSION {
        return Err(format!(
            "catalog schemaVersion 不受支持：{}（期望 {}）",
            catalog.schema_version, CATALOG_SCHEMA_VERSION
        ));
    }
    if catalog.items.is_empty() {
        return Err("catalog 未包含任何规则条目".into());
    }
    if catalog.items.len() > 100 {
        return Err("catalog 条目过多".into());
    }
    for item in &catalog.items {
        let id = item.id.trim();
        if id != item.id || !crate::rule_center::is_valid_rule_id(&route_id(id, Channel::Test))
            || id.is_empty() || id.ends_with(TEST_SUFFIX) || id == crate::builtin_rules::SUBGATE_ONLINE_FULL_CF_ID
        {
            return Err(format!("catalog 条目 id 非法：{}", item.id));
        }
        let file = item.file.trim();
        if file.is_empty()
            || file.contains("..")
            || file.contains('?')
            || file.contains('#')
            || file.contains('\\')
            || file.chars().any(char::is_control)
        {
            return Err(format!("catalog 条目 file 非法：{}", item.file));
        }
        if catalog
            .items
            .iter()
            .filter(|other| other.id == item.id)
            .count()
            > 1
        {
            return Err(format!("catalog 条目 id 重复：{}", item.id));
        }
        if item.sha256.len() != 64 || !item.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("catalog 条目 sha256 非法：{}", item.id));
        }
    }
    if catalog.rule_sets.len() > 100 {
        return Err("catalog 规则集条目过多".into());
    }
    for rs in &catalog.rule_sets {
        let id = rs.id.trim();
        if id != rs.id || !crate::rule_sets::is_valid_rule_set_id(id)
            || id.len() + TEST_SUFFIX.len() > crate::rule_sets::MAX_RULE_SET_ID_CHARS
            || id.ends_with(TEST_SUFFIX)
        {
            return Err(format!("catalog 规则集 id 非法：{}", rs.id));
        }
        let file = rs.file.trim();
        if file.is_empty()
            || file.contains("..")
            || file.contains('?')
            || file.contains('#')
            || file.contains('\\')
            || file.chars().any(char::is_control)
        {
            return Err(format!("catalog 规则集 file 非法：{}", rs.file));
        }
        let behavior = rs.behavior.trim().to_ascii_lowercase();
        if !matches!(behavior.as_str(), "classical" | "domain" | "ipcidr") {
            return Err(format!("catalog 规则集 behavior 非法：{}", rs.id));
        }
        if catalog
            .rule_sets
            .iter()
            .filter(|other| other.id == rs.id)
            .count()
            > 1
        {
            return Err(format!("catalog 规则集 id 重复：{}", rs.id));
        }
        if rs.sha256.len() != 64 || !rs.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("catalog 规则集 sha256 非法：{}", rs.id));
        }
    }
    Ok(())
}

// Derive dependencies from the verified body even for catalogs written by older clients.
fn validate_dependencies(
    item: &mut CatalogItem,
    content: &str,
    sets: &[CatalogRuleSetItem],
) -> Result<(), String> {
    let spec = crate::rule_center::parse_ini_content(content)
        .and_then(crate::rule_center::normalize_rule_spec)?;
    let mut ids: Vec<_> = spec.entries.iter()
        .filter(|entry| entry.kind == "ruleset")
        .map(|entry| canonical_set_id(&entry.value).to_string())
        .collect();
    ids.sort();
    ids.dedup();
    if !item.dependencies.is_empty() && item.dependencies != ids {
        return Err(format!("规则集依赖清单不一致：{}", item.id));
    }
    let mut hasher = Sha256::new();
    for id in &ids {
        let set = sets.iter().find(|set| &set.id == id)
            .ok_or_else(|| format!("预设 {} 引用的规则集不存在：{}", item.id, id))?;
        hasher.update(set.behavior.as_bytes());
        hasher.update(set.sha256.as_bytes());
    }
    if !ids.is_empty() {
        item.dependency_digest = hex::encode(hasher.finalize());
    }
    item.dependencies = ids;
    Ok(())
}

/// 校验规则集内容与清单中的 sha256 是否一致。
pub fn verify_rule_set_item(item: &CatalogRuleSetItem, content: &str) -> Result<(), String> {
    if content.len() > crate::rule_sets::MAX_RULE_SET_CONTENT_BYTES {
        return Err(format!("规则集文件过大：{} 字节", content.len()));
    }
    let actual = sha256_hex_normalized(content);
    let expected = item.sha256.trim().to_ascii_lowercase();
    if actual != expected {
        return Err(format!(
            "规则集 sha256 不匹配：{}（期望 {}，实际 {}）",
            item.id, expected, actual
        ));
    }
    Ok(())
}

/// 校验规则内容与清单中的 sha256 是否一致。
pub fn verify_item(item: &CatalogItem, content: &str) -> Result<(), String> {
    if content.len() > MAX_RULE_BYTES {
        return Err(format!("规则文件过大：{} 字节", content.len()));
    }
    let actual = sha256_hex_normalized(content);
    let expected = item.sha256.trim().to_ascii_lowercase();
    if actual != expected {
        return Err(format!(
            "规则 sha256 不匹配：{}（期望 {}，实际 {}）",
            item.id, expected, actual
        ));
    }
    Ok(())
}

async fn fetch_text(
    _client: &reqwest::Client,
    url: &str,
    limit: usize,
    etag: Option<&str>,
) -> Result<(Option<String>, Option<String>), String> {
    static SAFE_OUTBOUND: std::sync::OnceLock<crate::net_guard::OutboundClient> =
        std::sync::OnceLock::new();
    let outbound = SAFE_OUTBOUND.get_or_init(|| {
        crate::net_guard::OutboundClient::new(crate::net_guard::OutboundPolicy::PublicOnly, None)
            .expect("project_rules outbound client")
    });
    let parsed = outbound
        .validate_target(url)
        .map_err(|err| format!("地址校验失败：{}", err.message()))?;
    outbound
        .check_resolved(&parsed)
        .await
        .map_err(|err| format!("地址校验失败：{}", err.message()))?;
    let mut request = outbound
        .get(&parsed)
        .map_err(|err| format!("请求失败：{}", err.message()))?
        .header(reqwest::header::USER_AGENT, "subgate-project-rules")
        .timeout(REQUEST_TIMEOUT);
    if let Some(tag) = etag {
        request = request.header(reqwest::header::IF_NONE_MATCH, tag);
    }
    let response = request
        .send()
        .await
        .map_err(|err| format!("请求失败：{}", err.without_url()))?;
    let next_etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_string());
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok((None, next_etag));
    }
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    let mut response = response;
    let mut body: Vec<u8> = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| format!("读取响应失败：{}", err.without_url()))?
    {
        if body.len() + chunk.len() > limit {
            return Err(format!("响应体过大：超过 {} 字节", limit));
        }
        body.extend_from_slice(&chunk);
    }
    let text = String::from_utf8(body).map_err(|_| "响应不是合法 UTF-8".to_string())?;
    Ok((Some(text), next_etag))
}

async fn refresh_channel(
    client: &reqwest::Client,
    settings: &crate::models::RuntimeSettings,
    channel: Channel,
    force: bool,
) -> Result<(), String> {
    let ttl = Duration::from_secs(normalize_ttl(settings.project_rules_ttl_secs));
    let base = source_base(settings);
    {
        let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        let entry = match channel {
            Channel::Stable => &mut guard.stable,
            Channel::Test => &mut guard.test,
        };
        if !entry.source_base.is_empty() && entry.source_base != base {
            entry.etag = None;
            entry.items.clear();
            entry.contents.clear();
            entry.rule_sets.clear();
            entry.rule_set_contents.clear();
            entry.last_check = None;
            entry.last_error = None;
        }
    }
    let (cached_etag, fresh) = {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        let entry = match channel {
            Channel::Stable => &guard.stable,
            Channel::Test => &guard.test,
        };
        (
            entry.etag.clone(),
            entry
                .last_check
                .is_some_and(|at| at.elapsed() < ttl && entry.last_error.is_none()),
        )
    };
    if fresh && !force {
        return Ok(());
    }
    let url = catalog_url(settings, channel);
    let etag = if force { None } else { cached_etag.as_deref() };
    let (body, next_etag) = fetch_text(client, &url, MAX_CATALOG_BYTES, etag).await?;
    struct RefreshedChannel {
        catalog: Catalog,
        contents: BTreeMap<String, String>,
        rule_set_contents: BTreeMap<String, String>,
    }
    let mut new_state: Option<RefreshedChannel> = None;
    if let Some(body) = body {
        let mut catalog: Catalog =
            serde_json::from_str(&body).map_err(|err| format!("catalog 解析失败：{err}"))?;
        legacy::upgrade_catalog(&mut catalog);
        valid_catalog(&catalog)?;
        let mut contents = BTreeMap::new();
        let mut rule_set_contents = BTreeMap::new();
        let mut total_bytes = 0usize;
        for item in &mut catalog.items {
            let file_url = rule_url(settings, channel, &item.file);
            let (content, _) = fetch_text(client, &file_url, MAX_RULE_BYTES, None).await?;
            let content = content.ok_or_else(|| {
                format!("规则文件未返回内容：{}", item.file)
            })?;
            verify_item(item, &content)?;
            // 缓存与校验口径保持一致（LF 归一化），避免下发字节与 sha256 口径不一
            let content = normalize_newlines(&content);
            validate_dependencies(item, &content, &catalog.rule_sets)?;
            total_bytes += content.len();
            if total_bytes > MAX_TOTAL_RULE_BYTES {
                return Err(format!("规则总体积过大：{total_bytes} 字节"));
            }
            contents.insert(item.id.clone(), content);
        }
        for rs in &catalog.rule_sets {
            let file_url = rule_url(settings, channel, &rs.file);
            let (content, _) = fetch_text(
                client,
                &file_url,
                crate::rule_sets::MAX_RULE_SET_CONTENT_BYTES,
                None,
            )
            .await?;
            let content =
                content.ok_or_else(|| format!("规则集文件未返回内容：{}", rs.file))?;
            verify_rule_set_item(rs, &content)?;
            if !crate::rule_sets::validate_rule_set_content(&rs.behavior, &content).ok {
                return Err(format!("规则集内容校验失败：{}", rs.id));
            }
            let content = normalize_newlines(&content);
            total_bytes += content.len();
            if total_bytes > MAX_TOTAL_RULE_BYTES {
                return Err(format!("规则总体积过大：{total_bytes} 字节"));
            }
            rule_set_contents.insert(rs.id.clone(), content);
        }
        new_state = Some(RefreshedChannel {
            catalog,
            contents,
            rule_set_contents,
        });
    }
    let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    let entry = match channel {
        Channel::Stable => &mut guard.stable,
        Channel::Test => &mut guard.test,
    };
    entry.last_check = Some(Instant::now());
    match new_state {
        Some(RefreshedChannel {
            catalog,
            contents,
            rule_set_contents,
        }) => {
            entry.items = catalog.items.clone();
            entry.contents = contents;
            entry.rule_sets = catalog.rule_sets.clone();
            entry.rule_set_contents = rule_set_contents;
            entry.etag = next_etag;
            entry.source_base = source_base(settings);
            entry.fetched_at = now_ms();
            entry.last_error = None;
        }
        None => {
            // 304：内容未变，仅刷新 etag 与检查时间
            if let Some(tag) = next_etag {
                entry.etag = Some(tag);
            }
        }
    }
    Ok(())
}

fn enrich_items_with_public_urls(
    settings: &crate::models::RuntimeSettings,
    channel: Channel,
    items: &[CatalogItem],
) -> Vec<CatalogItem> {
    items
        .iter()
        .cloned()
        .map(|mut item| {
            item.url = public_rule_url(settings, channel, &item.file);
            item
        })
        .collect()
}

/// 从当前缓存生成快照（无网络 IO）。`include_test` 为 false 时不暴露开发通道。
pub fn snapshot(settings: &crate::models::RuntimeSettings) -> Vec<ChannelSnapshot> {
    let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::with_capacity(2);
    let stable = &guard.stable;
    out.push(ChannelSnapshot {
        channel: Channel::Stable.as_str().to_string(),
        branch: STABLE_BRANCH.to_string(),
        fetched_at: stable.fetched_at,
        items: enrich_items_with_public_urls(settings, Channel::Stable, &stable.items),
        error: stable.last_error.clone(),
        stale: stable.last_error.is_some(),
    });
    if settings.project_rules_include_test {
        let test = &guard.test;
        out.push(ChannelSnapshot {
            channel: Channel::Test.as_str().to_string(),
            branch: TEST_BRANCH.to_string(),
            fetched_at: test.fetched_at,
            items: enrich_items_with_public_urls(settings, Channel::Test, &test.items),
            error: test.last_error.clone(),
            stale: test.last_error.is_some(),
        });
    }
    out
}

/// 预设导入、重置、修改比对都读取已经过摘要校验的同一份元数据和正文。
pub fn preset_source(
    settings: &crate::models::RuntimeSettings,
    id: &str,
    channel: Channel,
) -> Option<(CatalogItem, String)> {
    let id = canonical_rule_id(id);
    if settings.project_rules_enabled && (channel == Channel::Stable || settings.project_rules_include_test) {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        let entry = match channel {
            Channel::Stable => &guard.stable,
            Channel::Test => &guard.test,
        };
        if entry.source_base == source_base(settings)
            && let Some(item) = entry.items.iter().find(|item| item.id == id)
            && let Some(content) = entry.contents.get(id)
        {
            let mut item = item.clone();
            item.url = public_rule_url(settings, channel, &item.file);
            return Some((item, content.clone()));
        }
    }
    if channel == Channel::Test {
        return None;
    }
    let mut item = embedded_catalog().items.iter().find(|item| item.id == id)?.clone();
    let content = embedded_content(&item.file)?;
    item.url = public_rule_url(settings, channel, &item.file);
    Some((item, content.to_string()))
}

/// 两个通道内容是否等价（用内容指纹而非版本号判断）。
pub fn test_matches_stable() -> bool {
    let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    if guard.stable.items.is_empty() || guard.test.items.is_empty() {
        return false;
    }
    fingerprint(&guard.stable.items) == fingerprint(&guard.test.items)
}

#[allow(dead_code)]
pub struct ResolvedRule {
    pub id: String,
    pub channel: Channel,
    pub content: String,
    pub etag: String,
}

/// 按路由 id / 通道取规则内容。
pub fn resolve(
    settings: &crate::models::RuntimeSettings,
    route: &str,
) -> Option<ResolvedRule> {
    if !settings.project_rules_enabled {
        return None;
    }
    let (id, channel) = split_route_id(route)?;
    if channel == Channel::Test && !settings.project_rules_include_test {
        return None;
    }
    let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    let entry = match channel {
        Channel::Stable => &guard.stable,
        Channel::Test => &guard.test,
    };
    if entry.source_base != source_base(settings) {
        return None;
    }
    let content = entry.contents.get(&id)?.clone();
    let item = entry.items.iter().find(|item| item.id == id)?;
    Some(ResolvedRule {
        id,
        channel,
        etag: format!("\"{}-{}\"", item.sha256, channel.as_str()),
        content,
    })
}

/// 缓存过期或尚未拉取时自动刷新两个通道（单飞）；失败不阻断返回。
pub async fn ensure_fresh(
    client: &reqwest::Client,
    settings: &crate::models::RuntimeSettings,
) -> Vec<ChannelSnapshot> {
    if !settings.project_rules_enabled {
        return report(settings);
    }
    let _guard = refresh_guard().lock().await;
    for channel in [Channel::Stable, Channel::Test] {
        if channel == Channel::Test && !settings.project_rules_include_test {
            continue;
        }
        if let Err(err) = refresh_channel(client, settings, channel, false).await {
            let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
            let entry = match channel {
                Channel::Stable => &mut guard.stable,
                Channel::Test => &mut guard.test,
            };
            entry.last_error = Some(err);
        }
    }
    snapshot(settings)
}

/// 按需刷新单个通道（供导入/重置精准同步远端基线）。
pub async fn ensure_fresh_channel(
    client: &reqwest::Client,
    settings: &crate::models::RuntimeSettings,
    channel: Channel,
    force: bool,
) -> Result<(), String> {
    if !settings.project_rules_enabled {
        return Err("项目规则目录未启用".into());
    }
    if channel == Channel::Test && !settings.project_rules_include_test {
        return Err("当前未启用开发通道".into());
    }
    let _guard = refresh_guard().lock().await;
    let res = refresh_channel(client, settings, channel, force).await;
    if let Err(err) = &res {
        let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        let entry = match channel {
            Channel::Stable => &mut guard.stable,
            Channel::Test => &mut guard.test,
        };
        entry.last_error = Some(err.clone());
    }
    res
}

/// 强制刷新两个通道；任一个失败不影响另一个。
pub async fn refresh(
    client: &reqwest::Client,
    settings: &crate::models::RuntimeSettings,
) -> Vec<ChannelSnapshot> {
    // 单飞：并发刷新只跑一轮，避免重复拉取与旧结果覆盖新结果
    let _guard = refresh_guard().lock().await;
    for channel in [Channel::Stable, Channel::Test] {
        if channel == Channel::Test && !settings.project_rules_include_test {
            continue;
        }
        if let Err(err) = refresh_channel(client, settings, channel, true).await {
            let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
            let entry = match channel {
                Channel::Stable => &mut guard.stable,
                Channel::Test => &mut guard.test,
            };
            entry.last_error = Some(err);
        }
    }
    snapshot(settings)
}

#[allow(dead_code)]
pub struct ResolvedRuleSet {
    pub id: String,
    pub channel: Channel,
    pub meta: CatalogRuleSetItem,
    pub content: String,
}

fn enrich_rule_sets_with_urls(
    settings: &crate::models::RuntimeSettings,
    channel: Channel,
    items: &[CatalogRuleSetItem],
) -> Vec<CatalogRuleSetItem> {
    items
        .iter()
        .cloned()
        .map(|mut item| {
            item.url = public_rule_url(settings, channel, &item.file);
            item
        })
        .collect()
}

pub fn effective_stable_rule_sets(
    settings: &crate::models::RuntimeSettings,
) -> Vec<CatalogRuleSetItem> {
    let cached = {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if guard.stable.source_base == source_base(settings) {
            guard.stable.rule_sets.clone()
        } else {
            Vec::new()
        }
    };
    let source = if !settings.project_rules_enabled || cached.is_empty() {
        embedded_catalog().rule_sets.clone()
    } else {
        cached
    };
    enrich_rule_sets_with_urls(settings, Channel::Stable, &source)
}

pub fn is_known_rule_set_preset(id: &str) -> bool {
    let target = id.trim().to_ascii_lowercase();
    if embedded_catalog()
        .rule_sets
        .iter()
        .any(|item| item.id.eq_ignore_ascii_case(&target))
    {
        return true;
    }
    let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .stable
        .rule_sets
        .iter()
        .chain(guard.test.rule_sets.iter())
        .any(|item| item.id.eq_ignore_ascii_case(&target))
}

pub fn rule_set_test_matches_stable(settings: &crate::models::RuntimeSettings) -> bool {
    if !settings.project_rules_include_test {
        return true;
    }
    let stable_items = effective_stable_rule_sets(settings);
    let test_items = {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        guard.test.rule_sets.clone()
    };
    if stable_items.is_empty() || test_items.is_empty() {
        return false;
    }
    rule_set_fingerprint(&stable_items) == rule_set_fingerprint(&test_items)
}

pub fn rule_set_channel_snapshots(
    settings: &crate::models::RuntimeSettings,
) -> Vec<RuleSetChannelSnapshot> {
    let stable_meta = {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        (
            guard.stable.fetched_at,
            guard.stable.last_error.clone(),
            !settings.project_rules_enabled || guard.stable.rule_sets.is_empty(),
        )
    };
    let stable_items = effective_stable_rule_sets(settings);
    let mut out = vec![RuleSetChannelSnapshot {
        channel: Channel::Stable.as_str().to_string(),
        branch: STABLE_BRANCH.to_string(),
        fetched_at: if stable_meta.2 { 0 } else { stable_meta.0 },
        items: stable_items,
        error: if stable_meta.2 { None } else { stable_meta.1.clone() },
        stale: !stable_meta.2 && stable_meta.1.is_some(),
    }];
    if settings.project_rules_include_test && settings.project_rules_enabled {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        let test = &guard.test;
        out.push(RuleSetChannelSnapshot {
            channel: Channel::Test.as_str().to_string(),
            branch: TEST_BRANCH.to_string(),
            fetched_at: test.fetched_at,
            items: enrich_rule_sets_with_urls(settings, Channel::Test, &test.rule_sets),
            error: test.last_error.clone(),
            stale: test.last_error.is_some(),
        });
    }
    out
}

pub fn resolve_rule_set(
    settings: &crate::models::RuntimeSettings,
    route: &str,
) -> Option<ResolvedRuleSet> {
    if !settings.project_rules_enabled {
        return None;
    }
    let (id, channel) = split_rule_set_route_id(route)?;
    if channel == Channel::Test && !settings.project_rules_include_test {
        return None;
    }
    let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    let entry = match channel {
        Channel::Stable => &guard.stable,
        Channel::Test => &guard.test,
    };
    if entry.source_base != source_base(settings) {
        return None;
    }
    let content = entry.rule_set_contents.get(&id)?.clone();
    let mut meta = entry.rule_sets.iter().find(|item| item.id == id)?.clone();
    meta.url = public_rule_url(settings, channel, &meta.file);
    Some(ResolvedRuleSet {
        id,
        channel,
        meta,
        content,
    })
}

pub fn resolve_rule_set_or_embedded(
    settings: &crate::models::RuntimeSettings,
    route: &str,
) -> Option<ResolvedRuleSet> {
    let (id, channel) = split_rule_set_route_id(route)?;
    if channel == Channel::Test {
        if !settings.project_rules_include_test || !settings.project_rules_enabled {
            return None;
        }
        if let Some(hit) = resolve_rule_set(settings, route) {
            return Some(hit);
        }
        if rule_set_test_matches_stable(settings) {
            return resolve_rule_set(settings, &id);
        }
        return None;
    }
    if let Some(hit) = resolve_rule_set(settings, &id) {
        return Some(hit);
    }
    let mut meta = embedded_catalog()
        .rule_sets
        .iter()
        .find(|item| item.id == id)
        .cloned()?;
    let content = embedded_content(&meta.file)?.to_string();
    meta.url = public_rule_url(settings, Channel::Stable, &meta.file);
    Some(ResolvedRuleSet {
        id,
        channel: Channel::Stable,
        meta,
        content,
    })
}

/// 路由是否属于项目规则（用于规则配置的地址合法性校验，离线也可用）。
pub fn is_known_route(path: &str) -> bool {
    let trimmed = path.trim();
    let id = if let Some((parsed_id, _)) = parse_route_url(trimmed) {
        parsed_id
    } else if let Some((parsed_id, _)) = split_route_id(trimmed) {
        parsed_id
    } else {
        return false;
    };
    if embedded_catalog().items.iter().any(|item| item.id == id) {
        return true;
    }
    // 远程目录新增的条目（尚未进入内嵌清单）同样允许加入规则配置。
    let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .stable
        .items
        .iter()
        .chain(guard.test.items.iter())
        .any(|item| item.id == id)
}

fn snapshot_from_embedded(settings: &crate::models::RuntimeSettings) -> Vec<ChannelSnapshot> {
    let catalog = embedded_catalog();
    let stable = ChannelSnapshot {
        channel: Channel::Stable.as_str().to_string(),
        branch: STABLE_BRANCH.to_string(),
        fetched_at: 0,
        items: enrich_items_with_public_urls(settings, Channel::Stable, &catalog.items),
        error: None,
        stale: false,
    };
    vec![stable]
}

/// 对外快照：已有缓存用缓存，否则退回编译期内嵌清单。
pub fn report(settings: &crate::models::RuntimeSettings) -> Vec<ChannelSnapshot> {
    if !settings.project_rules_enabled {
        return snapshot_from_embedded(settings);
    }
    let mut channels = snapshot(settings);
    if let Some(stable) = channels.iter_mut().find(|ch| ch.channel == "stable" && ch.items.is_empty()) {
        stable.items = enrich_items_with_public_urls(settings, Channel::Stable, &embedded_catalog().items);
    }
    channels
}

/// 本地预设规则是否仍是「未改动」状态：未改动时允许远程项目规则接管，
/// 一旦用户改过内容就永远以本地为准，避免远程覆盖用户编辑。
pub fn dynamic_rule_is_untouched(rule: &crate::rule_center::DynamicRule) -> bool {
    if rule.id != crate::rule_center::default_rule_id() || rule.source.kind != "default" {
        return false;
    }
    static DEFAULT_INI: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let default_ini = DEFAULT_INI.get_or_init(|| {
        crate::rule_center::render_ini(&crate::rule_center::default_dynamic_rule())
    });
    crate::rule_center::render_ini(rule) == *default_ini
}

fn resolve_with_embedded(
    settings: &crate::models::RuntimeSettings,
    route: &str,
) -> Option<ResolvedRule> {
    if !settings.project_rules_enabled {
        return None;
    }
    let (id, channel) = split_route_id(route)?;
    if channel == Channel::Test && !settings.project_rules_include_test {
        return None;
    }
    let catalog = embedded_catalog();
    let item = catalog.items.iter().find(|item| item.id == id)?;
    let content = embedded_content(&item.file)?.to_string();
    Some(ResolvedRule {
        id,
        channel,
        etag: format!("\"{}-embedded\"", item.sha256),
        content,
    })
}

/// 对外解析：远程缓存优先，未命中退回编译期内嵌内容。
pub fn resolve_or_embedded(
    settings: &crate::models::RuntimeSettings,
    route: &str,
) -> Option<ResolvedRule> {
    // 开发通道与稳定版内容一致时，带 --dev 后缀的链接静默回退到稳定版内容：
    // 已分发出去的订阅链接不会因为「dev 已合入 main」而 404。
    if let Some((id, Channel::Test)) = split_route_id(route.trim_end_matches(".ini"))
        && settings.project_rules_include_test && test_matches_stable()
    {
        return resolve(settings, &id).or_else(|| resolve_with_embedded(settings, &id));
    }
    resolve(settings, route).or_else(|| resolve_with_embedded(settings, route))
}

// ---------------------------------------------------------------------------
// HTTP handlers
// ---------------------------------------------------------------------------

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::app::AppState;

fn err(status: StatusCode, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({ "error": crate::i18n::localize(message) })),
    )
        .into_response()
}

/// 已加入规则配置的项目规则集合（`(id, channel)`，按规范化路由判重）。
fn applied_routes(settings: &crate::models::RuntimeSettings) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for item in &settings.remote_configs {
        let Some((id, channel)) = parse_route_url(&item.url) else {
            continue;
        };
        let route = route_id(&id, channel);
        if is_known_route(&route) {
            let pair = (id, channel.as_str().to_string());
            if !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    out
}

pub async fn admin_list_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let channels = if settings.project_rules_enabled {
        let client = state.http.current();
        ensure_fresh(&client, &settings).await;
        report(&settings)
    } else {
        report(&settings)
    };
    Json(serde_json::json!({
        "enabled": settings.project_rules_enabled,
        "source": settings.project_rules_source,
        "includeTest": settings.project_rules_include_test,
        "ttlSecs": normalize_ttl(settings.project_rules_ttl_secs),
        "channels": channels,
        "applied": applied_routes(&settings),
        "testMatchesStable": test_matches_stable(),
    }))
    .into_response()
}

pub async fn admin_refresh_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let client = state.http.current();
    refresh(&client, &settings).await;
    let channels = report(&settings);
    Json(serde_json::json!({
        "enabled": settings.project_rules_enabled,
        "source": settings.project_rules_source,
        "includeTest": settings.project_rules_include_test,
        "ttlSecs": normalize_ttl(settings.project_rules_ttl_secs),
        "channels": channels,
        "applied": applied_routes(&settings),
        "testMatchesStable": test_matches_stable(),
    }))
    .into_response()
}

pub async fn public_catalog_handler(State(state): State<AppState>) -> Response {
    let settings = state.get_settings();
    if !settings.project_rules_enabled || !settings.public_page_enabled {
        return crate::public_error::public_json_error(
            StatusCode::NOT_FOUND,
            crate::public_error::PublicErrorCode::ProjectRulesDisabled,
            None,
        );
    }
    let channels = report(&settings);
    let same = test_matches_stable();
    let mut items = Vec::new();
    for channel in &channels {
        // 公开页永不暴露开发通道（管理端 include_test 只影响管理端视图）
        if channel.channel != "stable" {
            continue;
        }
        for item in &channel.items {
            items.push(serde_json::json!({
                "id": item.id,
                "label": item.label,
                "description": item.description,
                "chapter": channel.channel,
                "channelLabel": if channel.channel == "test" { "Test" } else { "Stable" },
                "url": if item.url.is_empty() {
                    public_rule_url(
                        &settings,
                        if channel.channel == "test" { Channel::Test } else { Channel::Stable },
                        &item.file,
                    )
                } else {
                    item.url.clone()
                },
                "tags": item.tags,
            }));
        }
    }
    Json(serde_json::json!({ "items": items, "sameAsStable": same })).into_response()
}

#[derive(Debug, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ApplyRequest {
    pub id: String,
    pub channel: String,
}

pub async fn admin_apply_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ApplyRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let Some(channel) = Channel::parse(&body.channel) else {
        return err(StatusCode::BAD_REQUEST, "项目规则通道无效");
    };
    // 串行化配置写入，避免并发点击丢失 remote_configs 变更
    let _write_guard = lock_settings();
    let rule_id = canonical_rule_id(body.id.trim());
    let route = route_id(rule_id, channel);
    if !is_known_route(&route) {
        return err(StatusCode::NOT_FOUND, "项目规则不存在");
    }
    let settings = state.get_settings();
    if channel == Channel::Test && !settings.project_rules_include_test {
        return err(StatusCode::BAD_REQUEST, "当前未启用开发通道");
    }
    let mut next = settings.as_ref().clone();
    let url = format!("{}{}.ini", crate::rule_center::RULE_ROUTE_PREFIX, route);
    if next
        .remote_configs
        .iter()
        .any(|item| url_matches_route(&item.url, rule_id, channel))
    {
        return Json(serde_json::json!({ "url": url, "added": false })).into_response();
    }
    let label = report(&settings)
        .into_iter()
        .find(|snapshot| snapshot.channel == channel.as_str())
        .and_then(|snapshot| snapshot.items.into_iter().find(|item| item.id == rule_id))
        .map(|item| item.label)
        .unwrap_or_else(|| rule_id.to_string());
    let label = channel.display_name(&label);
    next.remote_configs.push(crate::models::RemoteConfigItem {
        group: "项目规则".into(),
        label,
        url: url.clone(),
        tags: vec![crate::models::RemoteConfigTag {
            text: if channel == Channel::Test { "开发版".into() } else { "稳定版".into() },
            color: if channel == Channel::Test { "#d97706".into() } else { "#2563eb".into() },
        }],
        is_default: false,
        builtin_id: None,
        dynamic_rule_id: None,
    });
    if let Err(message) = crate::rule_center::persist_rule_settings(&state, next) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, &message);
    }
    Json(serde_json::json!({ "url": url, "added": true })).into_response()
}

pub async fn admin_remove_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ApplyRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let Some(channel) = Channel::parse(&body.channel) else {
        return err(StatusCode::BAD_REQUEST, "项目规则通道无效");
    };
    let _write_guard = lock_settings();
    let rule_id = canonical_rule_id(body.id.trim());
    let settings = state.get_settings();
    let mut next = settings.as_ref().clone();
    let before = next.remote_configs.len();
    next.remote_configs
        .retain(|item| !url_matches_route(&item.url, rule_id, channel));
    if next.remote_configs.len() == before {
        return Json(serde_json::json!({ "removed": false })).into_response();
    }
    if let Err(message) = crate::rule_center::persist_rule_settings(&state, next) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, &message);
    }
    Json(serde_json::json!({ "removed": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, sha: &str) -> CatalogItem {
        CatalogItem {
            id: id.into(),
            label: format!("规则 {id}"),
            description: String::new(),
            file: format!("presets/{id}.ini"),
            url: String::new(),
            sha256: sha.into(),
            kind: "full".into(),
            tags: Vec::new(),
            dependencies: Vec::new(),
            dependency_digest: String::new(),
        }
    }

    #[test]
    fn route_id_splits_channel_suffix() {
        assert_eq!(split_route_id("subgate-default--dev.ini"), split_route_id("cm-online-full-cf--dev.ini"));
        assert_eq!(split_rule_set_route_id("subgate-direct"), split_rule_set_route_id("cn-game-cdn-direct"));
        assert_eq!(
            split_route_id("cm-online-full-cf"),
            Some(("cm-online-full-cf".to_string(), Channel::Stable))
        );
        assert_eq!(
            split_route_id("cm-online-full-cf--dev.ini"),
            Some(("cm-online-full-cf".to_string(), Channel::Test))
        );
        assert!(split_route_id("--dev").is_none());
        assert!(split_route_id("").is_none());
    }

    #[test]
    fn route_id_round_trips() {
        assert_eq!(route_id("abc", Channel::Stable), "abc");
        assert_eq!(route_id("abc", Channel::Test), "abc--dev");
    }

    #[test]
    fn fingerprint_ignores_ordering_and_metadata() {
        let a = item("a", &"1".repeat(64));
        let b = item("b", &"2".repeat(64));
        assert_eq!(fingerprint(&[a.clone(), b.clone()]), fingerprint(&[b, a]));
    }

    #[test]
    fn fingerprint_changes_with_content() {
        let a = item("a", &"1".repeat(64));
        let mut b = a.clone();
        b.sha256 = "3".repeat(64);
        assert_ne!(fingerprint(&[a]), fingerprint(&[b]));
    }

    #[test]
    fn catalog_validation_rejects_bad_items() {
        let mut catalog = Catalog {
            schema_version: CATALOG_SCHEMA_VERSION,
            default_rule_id: "ok".into(),
            updated_at: 0,
            items: vec![item("ok", &"1".repeat(64))],
            rule_sets: Vec::new(),
        };
        assert!(valid_catalog(&catalog).is_ok());
        catalog.schema_version = 99;
        assert!(valid_catalog(&catalog).is_err());
        catalog.schema_version = CATALOG_SCHEMA_VERSION;
        catalog.items[0].file = "../escape.ini".into();
        assert!(valid_catalog(&catalog).is_err());
    }

    #[test]
    fn verify_item_detects_mismatch() {
        let content = "ruleset=a,b\n";
        let mut entry = item("x", &sha256_hex(content.as_bytes()));
        assert!(verify_item(&entry, content).is_ok());
        entry.sha256 = "0".repeat(64);
        assert!(verify_item(&entry, content).is_err());
    }

    #[test]
    fn repo_catalog_matches_rule_file() {
        assert_eq!(default_item().id, "cm-online-full-cf");
        for item in &embedded_catalog().items {
            assert!(embedded_item_content(&item.id).is_some());
        }
        for set in &embedded_catalog().rule_sets {
            let record = crate::rule_sets::preset_rule_set_by_id(&set.id).expect("available offline");
            assert!(crate::rule_sets::validate_rule_set_content(&record.behavior, &record.content).ok);
        }
        let catalog: Catalog = serde_json::from_str(include_str!("../rules/catalog.json"))
            .expect("catalog.json 必须可解析");
        valid_catalog(&catalog).expect("catalog.json 结构必须合法");
        for entry in &catalog.items {
            let path = format!(
                "{}/rules/{}",
                env!("CARGO_MANIFEST_DIR"),
                entry.file.trim_start_matches('/')
            );
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|err| panic!("读取 {path} 失败：{err}"));
            let text = String::from_utf8_lossy(&bytes).to_string();
            let actual = sha256_hex_normalized(&text);
            assert_eq!(
                actual, entry.sha256,
                "{} 的 sha256 与 rules/catalog.json 不一致",
                entry.file
            );
        }
        for rs in &catalog.rule_sets {
            let path = format!(
                "{}/rules/{}",
                env!("CARGO_MANIFEST_DIR"),
                rs.file.trim_start_matches('/')
            );
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|err| panic!("读取 {path} 失败：{err}"));
            let text = String::from_utf8_lossy(&bytes).to_string();
            let actual = sha256_hex_normalized(&text);
            assert_eq!(
                actual, rs.sha256,
                "{} 的 sha256 与 rules/catalog.json 不一致",
                rs.file
            );
        }
    }

    #[test]
    fn rule_set_route_id_and_fingerprint_work() {
        assert_eq!(
            split_rule_set_route_id("cn-game-cdn-direct"),
            Some(("cn-game-cdn-direct".into(), Channel::Stable))
        );
        assert_eq!(
            split_rule_set_route_id("cn-game-cdn-direct--dev"),
            Some(("cn-game-cdn-direct".into(), Channel::Test))
        );
        assert!(split_rule_set_route_id("geosite-cn").is_none());
        assert!(split_rule_set_route_id("--dev").is_none());
        let a = CatalogRuleSetItem {
            id: "a".into(),
            name: "A".into(),
            description: String::new(),
            behavior: "classical".into(),
            file: "rulesets/a.list".into(),
            url: String::new(),
            sha256: "1".repeat(64),
        };
        let mut b = a.clone();
        b.id = "b".into();
        assert_eq!(
            rule_set_fingerprint(&[a.clone(), b.clone()]),
            rule_set_fingerprint(&[b, a.clone()])
        );
        let mut c = a.clone();
        c.sha256 = "2".repeat(64);
        assert_ne!(rule_set_fingerprint(&[a]), rule_set_fingerprint(&[c]));
    }

    #[test]
    fn parse_route_url_normalizes_relative_and_absolute_paths() {
        assert_eq!(
            parse_route_url("/__sg/rules/subgate-online-full-cf.ini"),
            Some(("subgate-online-full-cf".into(), Channel::Stable))
        );
        assert_eq!(
            parse_route_url(" https://example.com/__sg/rules/subgate-online-full-cf--dev.ini?v=1#top "),
            Some(("subgate-online-full-cf".into(), Channel::Test))
        );
        assert_eq!(
            parse_route_url("/__sg/rules/subgate-online-full-cf.ini/"),
            Some(("subgate-online-full-cf".into(), Channel::Stable))
        );
        assert!(parse_route_url("https://example.com/nested/__sg/rules/subgate-online-full-cf.ini").is_none());
        assert!(url_matches_route(
            "https://sub.example.com/__sg/rules/subgate-online-full-cf--dev.ini",
            "subgate-online-full-cf",
            Channel::Test
        ));
        assert!(is_known_route("/__sg/rules/cm-online-full-cf--dev.ini"));
        assert!(!is_known_route("/__sg/rules/subgate-online-full-cf--dev.ini"));
    }

    #[test]
    fn public_rule_url_and_match_respect_custom_base_and_default_repo() {
        let mut settings = crate::models::RuntimeSettings::default();
        let stable_url = public_rule_url(
            &settings,
            Channel::Stable,
            "presets/cm-online-full-cf/routing.ini",
        );
        assert_eq!(
            stable_url,
            format!("{DEFAULT_SOURCE_BASE}/{STABLE_BRANCH}/rules/presets/cm-online-full-cf/routing.ini")
        );
        let test_url = public_rule_url(
            &settings,
            Channel::Test,
            "presets/cm-online-full-cf/routing.ini",
        );
        assert_eq!(
            test_url,
            format!("{DEFAULT_SOURCE_BASE}/{TEST_BRANCH}/rules/presets/cm-online-full-cf/routing.ini")
        );

        let matched = match_public_url(&settings, &format!(" {stable_url}?raw=1#top "))
            .expect("should match stable public url");
        assert_eq!(matched.0.id, "cm-online-full-cf");
        let previous_url = format!("{DEFAULT_SOURCE_BASE}/main/rules/{}", legacy::OLD_FILE);
        let migrated = match_public_url(&settings, &previous_url).expect("legacy raw URL");
        assert_eq!(migrated.0.id, matched.0.id);
        assert_eq!(migrated.2, matched.2);
        assert_eq!(matched.1, Channel::Stable);
        assert_eq!(matched.2, stable_url);

        let matched_test = match_public_url(&settings, &test_url)
            .expect("should match test public url");
        assert_eq!(matched_test.0.id, "cm-online-full-cf");
        assert_eq!(matched_test.1, Channel::Test);

        settings.project_rules_source = "custom".into();
        settings.project_rules_custom_base_url = "https://rules.example.com/subgate".into();
        let custom_url = public_rule_url(
            &settings,
            Channel::Stable,
            "presets/cm-online-full-cf/routing.ini",
        );
        assert_eq!(
            custom_url,
            "https://rules.example.com/subgate/main/rules/presets/cm-online-full-cf/routing.ini"
        );
        // 切换自定义基址后，仍可匹配默认仓库公开地址并归一到当前基址
        let matched_from_default = match_public_url(&settings, &stable_url)
            .expect("should match default url even with custom base");
        assert_eq!(matched_from_default.2, custom_url);
        assert!(match_public_url(&settings, "https://example.com/other.ini").is_none());
        assert!(match_public_url(&settings, "/__sg/rules/cm-online-full-cf.ini").is_none());
    }
}
