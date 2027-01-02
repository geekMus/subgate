//! 跨版本更新内容：GitHub Releases 拉取、缓存、语言裁剪与升级感知状态。
//!
//! 设计要点：内存 + SQLite 双层缓存、ETag 条件请求、失败保留旧缓存并标记
//! `stale`；任何网络失败都不能影响 GHCR 版本判定链路。纯函数集中在此模块，
//! 便于单测覆盖。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::RwLock;

use crate::app::AppState;
use crate::db::{now_ms, GuardDatabase};
use crate::version_check::parse_version_tuple;

const GITHUB_RELEASES_API: &str = "https://api.github.com/repos/geekMus/subgate/releases?per_page=100";
const USER_AGENT: &str = concat!("Subgate/", env!("SUBGATE_VERSION"));
const RELEASE_FETCH_TIMEOUT_SECS: u64 = 6;
const CACHE_TTL_MS: i64 = 600_000;
const DEFAULT_NOTES_LIMIT: usize = 10;

pub const MAX_RELEASES: usize = 40;
pub const MAX_NOTE_CHARS: usize = 16_000;
pub const CACHE_KEY: &str = "version.release_notes_cache";
pub const LAST_RUNNING_KEY: &str = "version.last_running";
pub const UPGRADED_FROM_KEY: &str = "version.upgraded_from";
pub const WHATS_NEW_DISMISSED_KEY: &str = "version.whats_new_dismissed";

const INSTALL_HEADINGS: [&str; 7] = [
    "install",
    "installation",
    "docker image",
    "安装",
    "镜像与安装",
    "镜像与校验",
    "升级方式",
];

/// GitHub Release 原始数据（已去前缀 `v`，`url` 仅接受 https）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawGitHubRelease {
    pub version: String,
    pub title: String,
    pub body: String,
    pub url: String,
    pub published_at: Option<String>,
}

impl RawGitHubRelease {
    /// 从 GitHub Releases API 的单个条目构造；草稿与非日期版本直接丢弃。
    pub fn from_api(payload: &Value) -> Option<Self> {
        if payload.get("draft").and_then(Value::as_bool).unwrap_or(false) {
            return None;
        }
        let version = payload.get("tag_name").and_then(Value::as_str)?.trim().trim_start_matches('v');
        parse_version_tuple(version)?;
        let title = payload
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| version.to_string());
        let body = payload
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let url = payload
            .get("html_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| value.starts_with("https://"))
            .unwrap_or_default()
            .to_string();
        let published_at = payload
            .get("published_at")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        Some(Self {
            version: version.to_string(),
            title,
            body,
            url,
            published_at,
        })
    }
}

/// 解析 Releases 列表响应，过滤并排序（最新在前、按版本去重）。
pub fn parse_release_list(payload: &Value) -> Vec<RawGitHubRelease> {
    let items = payload.as_array().cloned().unwrap_or_default();
    sort_and_dedupe(items.iter().filter_map(RawGitHubRelease::from_api).collect())
}

/// 去重（保留首次出现）后按版本倒序排列。
pub fn sort_and_dedupe(releases: Vec<RawGitHubRelease>) -> Vec<RawGitHubRelease> {
    let mut seen = HashSet::new();
    let mut kept: Vec<RawGitHubRelease> = releases
        .into_iter()
        .filter(|item| seen.insert(item.version.clone()))
        .collect();
    kept.sort_by_key(|item| std::cmp::Reverse(parse_version_tuple(&item.version)));
    kept
}

/// 判断两个版本字符串是否指向同一日期版本。
pub fn same_version(a: &str, b: &str) -> bool {
    match (parse_version_tuple(a), parse_version_tuple(b)) {
        (Some(left), Some(right)) => left == right,
        _ => a.trim().trim_start_matches('v') == b.trim().trim_start_matches('v'),
    }
}

/// 版本是否比当前版本更新（用于 `pending` 标记）。
pub fn is_pending(version: &str, current: &str) -> bool {
    match (parse_version_tuple(version), parse_version_tuple(current)) {
        (Some(item), Some(base)) => item > base,
        _ => false,
    }
}

/// 取 `(after, upto]` 区间内的版本，截断到 `max_items`，返回 `(列表, 截断前总数)`。
/// 若显式传入了起点或终点但无法解析为日期版本，返回空列表而非退化为全部历史。
pub fn filter_releases_between(
    all: &[RawGitHubRelease],
    after: Option<&str>,
    upto: Option<&str>,
    max_items: usize,
) -> (Vec<RawGitHubRelease>, usize) {
    let lower = match after {
        Some(raw) => match parse_version_tuple(raw) {
            Some(bound) => Some(bound),
            None => return (Vec::new(), 0),
        },
        None => None,
    };
    let upper = match upto {
        Some(raw) => match parse_version_tuple(raw) {
            Some(bound) => Some(bound),
            None => return (Vec::new(), 0),
        },
        None => None,
    };
    let mut list: Vec<RawGitHubRelease> = sort_and_dedupe(all.to_vec())
        .into_iter()
        .filter(|item| {
            let Some(tuple) = parse_version_tuple(&item.version) else {
                return false;
            };
            upper.is_none_or(|bound| tuple <= bound) && lower.is_none_or(|bound| tuple > bound)
        })
        .collect();
    let total = list.len();
    list.truncate(max_items.clamp(1, MAX_RELEASES));
    (list, total)
}

/// 取 `<= upto`（`upto` 为空或非日期版本时不限制上限）的最近 `limit` 个版本，
/// 返回 `(截断后的列表, 截断前的真实总数)`。
pub fn filter_releases_recent(
    all: &[RawGitHubRelease],
    upto: Option<&str>,
    limit: usize,
) -> (Vec<RawGitHubRelease>, usize) {
    let upper = upto.and_then(parse_version_tuple);
    let mut list: Vec<RawGitHubRelease> = sort_and_dedupe(all.to_vec())
        .into_iter()
        .filter(|item| {
            let Some(tuple) = parse_version_tuple(&item.version) else {
                return false;
            };
            upper.is_none_or(|bound| tuple <= bound)
        })
        .collect();
    let total = list.len();
    list.truncate(limit.clamp(1, MAX_RELEASES));
    (list, total)
}

/// 精确查找 `<!-- lang:zh -->` 双语分隔标记（忽略大小写与前后空白），
/// 避免把普通 HTML 注释误认作双语分隔。
fn find_lang_zh_marker(md: &str) -> Option<(usize, usize)> {
    let mut search_from = 0;
    while let Some(rel_start) = md[search_from..].find("<!--") {
        let start = search_from + rel_start;
        let inner_start = start + "<!--".len();
        let rel_end = md[inner_start..].find("-->")?;
        let end = inner_start + rel_end + "-->".len();
        let inner = md[inner_start..inner_start + rel_end].trim();
        if let Some(value) = inner
            .strip_prefix("lang:")
            .or_else(|| {
                inner
                    .get(..5)
                    .filter(|prefix| prefix.eq_ignore_ascii_case("lang:"))
                    .map(|_| &inner[5..])
            })
            && value.trim().eq_ignore_ascii_case("zh")
        {
            return Some((start, end));
        }
        search_from = end;
    }
    None
}

/// 按 `<!-- lang:zh -->` 标记裁剪双语说明：`lang` 以 `zh` 开头取标记后段，
/// 其他语言取标记前段；无标记时返回 trim 后的全文。
pub fn extract_lang(md: &str, lang: &str) -> String {
    let Some((marker_at, body_start)) = find_lang_zh_marker(md) else {
        return md.trim().to_string();
    };
    let before = md[..marker_at].trim();
    let after = md[body_start..].trim();
    let wants_chinese = lang.trim().to_ascii_lowercase().starts_with("zh");
    let (primary, fallback) = if wants_chinese {
        (after, before)
    } else {
        (before, after)
    };
    if !primary.is_empty() {
        primary.to_string()
    } else {
        fallback.to_string()
    }
}

fn heading_level(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let level = trimmed.chars().take_while(|ch| *ch == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &trimmed[level..];
    if !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
        return None;
    }
    Some((level, rest))
}

fn normalize_heading(text: &str) -> String {
    let trimmed = text.trim().trim_end_matches('#').trim();
    let mut cleaned = String::new();
    for ch in trimmed.chars() {
        if ch.is_alphanumeric() {
            cleaned.extend(ch.to_lowercase());
        } else if ch.is_whitespace() {
            cleaned.push(' ');
        }
    }
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_install_heading(text: &str) -> bool {
    let normalized = normalize_heading(text);
    INSTALL_HEADINGS.iter().any(|item| normalized == *item)
}

/// 剥离「镜像与安装」类段落（从该标题到下一个同级或更高级标题）。
pub fn strip_install_section(md: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut skipping_at: Option<usize> = None;
    for line in md.lines() {
        if let Some((level, text)) = heading_level(line) {
            if skipping_at.is_some_and(|target| level <= target) {
                skipping_at = None;
            }
            if skipping_at.is_none() && is_install_heading(text) {
                skipping_at = Some(level);
                continue;
            }
        }
        if skipping_at.is_some() {
            continue;
        }
        kept.push(line);
    }
    kept.join("\n").trim().to_string()
}

/// 是否包含破坏性变更标题或关键字（先剥离安装段落，避免误判）。
pub fn detect_breaking_changes(md: &str) -> bool {
    let cleaned = strip_install_section(md);
    let lowered = cleaned.to_ascii_lowercase();
    lowered.contains("breaking change") || cleaned.contains("破坏性")
}

/// 说明长度保护：最多 `MAX_NOTE_CHARS` 字符，超长截断并追加省略号。
pub fn clamp_note_chars(md: &str, max_chars: usize) -> String {
    let limit = max_chars.clamp(1, MAX_NOTE_CHARS);
    let trimmed = md.trim();
    if trimmed.chars().count() <= limit {
        return trimmed.to_string();
    }
    let truncated: String = trimmed.chars().take(limit).collect();
    format!("{}…", truncated.trim_end())
}

fn is_release_version(version: &str) -> bool {
    !version.ends_with("+dev") && parse_version_tuple(version).is_some()
}

/// 记录当前运行版本并维护升级感知状态，返回本次升级的来源版本（如有）。
pub fn record_running_version(db: &GuardDatabase, current: &str) -> Option<String> {
    if !is_release_version(current) {
        return None;
    }
    let Some(last) = db.get_app_setting(LAST_RUNNING_KEY) else {
        let _ = db.set_app_setting(LAST_RUNNING_KEY, current);
        return None;
    };
    let current_tuple = parse_version_tuple(current);
    let last_tuple = parse_version_tuple(&last);
    match (current_tuple, last_tuple) {
        (Some(cur), Some(prev)) if cur > prev => {
            let _ = db.set_app_setting(UPGRADED_FROM_KEY, &last);
            let _ = db.set_app_setting(LAST_RUNNING_KEY, current);
            if db.get_app_setting(WHATS_NEW_DISMISSED_KEY).as_deref() != Some(current) {
                let _ = db.delete_app_setting(WHATS_NEW_DISMISSED_KEY);
            }
            Some(last)
        }
        (Some(cur), Some(prev)) if cur < prev => {
            let _ = db.set_app_setting(LAST_RUNNING_KEY, current);
            let _ = db.delete_app_setting(UPGRADED_FROM_KEY);
            None
        }
        _ => {
            let _ = db.set_app_setting(LAST_RUNNING_KEY, current);
            None
        }
    }
}

/// 待展示的升级来源版本：当前必须是正式日期版本、存在升级记录、当前版本更高且尚未忽略时才返回。
pub fn pending_upgraded_from(db: &GuardDatabase, current: &str) -> Option<String> {
    if !is_release_version(current) {
        return None;
    }
    let upgraded = db.get_app_setting(UPGRADED_FROM_KEY)?;
    let current_tuple = parse_version_tuple(current)?;
    let upgraded_tuple = parse_version_tuple(&upgraded)?;
    if current_tuple <= upgraded_tuple {
        return None;
    }
    if db.get_app_setting(WHATS_NEW_DISMISSED_KEY).as_deref() == Some(current) {
        return None;
    }
    Some(upgraded)
}

/// 记录当前版本的新内容已读。
pub fn ack_whats_new(db: &GuardDatabase, current: &str) {
    let _ = db.set_app_setting(WHATS_NEW_DISMISSED_KEY, current);
}

pub fn cache_is_fresh(fetched_at: i64, now: i64) -> bool {
    fetched_at > 0 && now.saturating_sub(fetched_at) < CACHE_TTL_MS
}

fn github_token() -> Option<String> {
    std::env::var("SUBGATE_GITHUB_TOKEN")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[derive(Debug, Default, Clone)]
struct CachedReleaseFeed {
    releases: Vec<RawGitHubRelease>,
    etag: Option<String>,
    fetched_at: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedFeed {
    #[serde(default)]
    releases: Vec<RawGitHubRelease>,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    fetched_at: i64,
}

/// 一次读取的结果：即使失败也会带上可用缓存。
#[derive(Debug, Default, Clone)]
pub struct ReleaseSnapshot {
    pub releases: Vec<RawGitHubRelease>,
    pub cached_at: i64,
    pub stale: bool,
    pub error: Option<String>,
}

enum FetchOutcome {
    NotModified,
    Updated {
        releases: Vec<RawGitHubRelease>,
        etag: Option<String>,
    },
}

/// Releases 拉取与缓存服务，挂在 `AppState` 上供版本检查与更新内容接口共用。
pub struct ReleaseNotesService {
    db: Arc<GuardDatabase>,
    http: crate::net_proxy::DynamicClient,
    cache: RwLock<CachedReleaseFeed>,
}

impl ReleaseNotesService {
    /// 启动初始化：预热 SQLite 持久化缓存并记录升级感知状态（不发起网络请求）。
    pub fn new(db: Arc<GuardDatabase>, http: crate::net_proxy::DynamicClient) -> Self {
        let restored = db
            .get_app_setting(CACHE_KEY)
            .and_then(|raw| serde_json::from_str::<PersistedFeed>(&raw).ok())
            .map(|feed| CachedReleaseFeed {
                releases: sort_and_dedupe(feed.releases),
                etag: feed.etag,
                fetched_at: feed.fetched_at,
            })
            .unwrap_or_default();
        record_running_version(&db, env!("SUBGATE_VERSION"));
        Self {
            db,
            http,
            cache: RwLock::new(restored),
        }
    }

    fn persist(&self, feed: &CachedReleaseFeed) {
        let payload = PersistedFeed {
            releases: feed.releases.clone(),
            etag: feed.etag.clone(),
            fetched_at: feed.fetched_at,
        };
        if let Ok(raw) = serde_json::to_string(&payload) {
            let _ = self.db.set_app_setting(CACHE_KEY, &raw);
        }
    }

    /// 读取 releases 列表：命中未过期缓存时直接返回，否则条件请求刷新。
    pub async fn snapshot(&self, force: bool) -> ReleaseSnapshot {
        let now = now_ms();
        let (etag, cached_releases, cached_at) = {
            let cache = self.cache.read().await;
            if !force && cache_is_fresh(cache.fetched_at, now) {
                return ReleaseSnapshot {
                    releases: cache.releases.clone(),
                    cached_at: cache.fetched_at,
                    stale: false,
                    error: None,
                };
            }
            (cache.etag.clone(), cache.releases.clone(), cache.fetched_at)
        };

        match self.fetch_remote(etag.as_deref()).await {
            Ok(FetchOutcome::NotModified) => {
                let mut cache = self.cache.write().await;
                cache.fetched_at = now_ms();
                let snapshot = ReleaseSnapshot {
                    releases: cache.releases.clone(),
                    cached_at: cache.fetched_at,
                    stale: false,
                    error: None,
                };
                self.persist(&cache);
                snapshot
            }
            Ok(FetchOutcome::Updated { releases, etag }) => {
                let mut cache = self.cache.write().await;
                cache.releases = releases;
                cache.etag = etag;
                cache.fetched_at = now_ms();
                let snapshot = ReleaseSnapshot {
                    releases: cache.releases.clone(),
                    cached_at: cache.fetched_at,
                    stale: false,
                    error: None,
                };
                self.persist(&cache);
                snapshot
            }
            Err(err) => {
                if cached_releases.is_empty() {
                    ReleaseSnapshot {
                        releases: Vec::new(),
                        cached_at: 0,
                        stale: false,
                        error: Some(err),
                    }
                } else {
                    ReleaseSnapshot {
                        releases: cached_releases,
                        cached_at,
                        stale: true,
                        error: Some(err),
                    }
                }
            }
        }
    }

    async fn fetch_remote(&self, etag: Option<&str>) -> Result<FetchOutcome, String> {
        let client = self.http.current();
        let mut request = client
            .get(GITHUB_RELEASES_API)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", USER_AGENT)
            .header("X-GitHub-Api-Version", "2022-11-28")
            .timeout(Duration::from_secs(RELEASE_FETCH_TIMEOUT_SECS));
        if let Some(token) = github_token() {
            request = request.bearer_auth(token);
        }
        if let Some(etag) = etag.map(str::trim).filter(|value| !value.is_empty()) {
            request = request.header("If-None-Match", etag);
        }
        let response = request
            .send()
            .await
            .map_err(|err| format!("无法读取 GitHub Releases：{}", err.without_url()))?;
        if response.status() == StatusCode::NOT_MODIFIED {
            return Ok(FetchOutcome::NotModified);
        }
        if !response.status().is_success() {
            return Err(format!(
                "GitHub Releases 返回 HTTP {}",
                response.status().as_u16()
            ));
        }
        let new_etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let payload: Value = response
            .json()
            .await
            .map_err(|_| "GitHub Releases 响应格式无效".to_string())?;
        Ok(FetchOutcome::Updated {
            releases: parse_release_list(&payload),
            etag: new_etag,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseNoteItem {
    pub version: String,
    pub title: String,
    pub notes: String,
    pub url: String,
    pub published_at: Option<String>,
    pub pending: bool,
    pub has_breaking: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionNotesResponse {
    pub ok: bool,
    pub current: String,
    pub latest: Option<String>,
    pub from_version: Option<String>,
    pub to_version: Option<String>,
    pub total: usize,
    pub releases: Vec<ReleaseNoteItem>,
    pub cached_at: i64,
    pub stale: bool,
    pub error: Option<String>,
}

/// 从请求头或显式参数推断语言，缺省中文。
pub fn resolve_lang(headers: &HeaderMap, explicit: Option<&str>) -> String {
    let raw = explicit
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            headers
                .get(header::ACCEPT_LANGUAGE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
        });
    match raw {
        Some(value) if value.trim().to_ascii_lowercase().starts_with("en") => "en".to_string(),
        _ => "zh".to_string(),
    }
}

fn build_item(release: &RawGitHubRelease, lang: &str, pending: bool) -> ReleaseNoteItem {
    let localized = extract_lang(&release.body, lang);
    let has_breaking = detect_breaking_changes(&localized);
    let notes = clamp_note_chars(&strip_install_section(&localized), MAX_NOTE_CHARS);
    let title = if release.title.trim().is_empty() {
        format!("v{}", release.version)
    } else {
        release.title.clone()
    };
    ReleaseNoteItem {
        version: release.version.clone(),
        title,
        notes,
        url: release.url.clone(),
        published_at: release.published_at.clone(),
        pending,
        has_breaking,
    }
}

#[derive(Debug, Deserialize)]
pub struct NotesQuery {
    pub mode: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: Option<usize>,
    pub lang: Option<String>,
    pub refresh: Option<String>,
}

fn clean_param(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
}

pub async fn notes_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<NotesQuery>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let force = matches!(
        query.refresh.as_deref().map(str::trim),
        Some("1" | "true" | "yes")
    );
    let snapshot = state.release_notes.snapshot(force).await;
    let current = env!("SUBGATE_VERSION").to_string();
    let latest = snapshot.releases.first().map(|item| item.version.clone());
    let lang = resolve_lang(&headers, query.lang.as_deref());
    let mode = query
        .mode
        .as_deref()
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .unwrap_or("pending");
    let explicit_from = clean_param(&query.from);
    let explicit_to = clean_param(&query.to);

    let (items, total, from_version, to_version) = match mode {
        "since_last" => {
            let limit = query.limit.unwrap_or(MAX_RELEASES).clamp(1, MAX_RELEASES);
            let upgraded = pending_upgraded_from(&state.db, &current);
            let from = explicit_from.clone().or(upgraded.clone());
            let to = explicit_to.clone().or_else(|| Some(current.clone()));
            if from.is_some() {
                let (list, total) =
                    filter_releases_between(&snapshot.releases, from.as_deref(), to.as_deref(), limit);
                let items = list
                    .iter()
                    .map(|item| build_item(item, &lang, false))
                    .collect();
                (items, total, from, to)
            } else {
                // 无升级记录且未指定起点：只返回当前版本自身的 release（可能为空）。
                let own: Vec<RawGitHubRelease> = snapshot
                    .releases
                    .iter()
                    .filter(|item| same_version(&item.version, &current))
                    .cloned()
                    .collect();
                let total = own.len();
                let items = own
                    .iter()
                    .take(limit)
                    .map(|item| build_item(item, &lang, false))
                    .collect();
                (items, total, None, to)
            }
        }
        "recent" => {
            let limit = query
                .limit
                .unwrap_or(DEFAULT_NOTES_LIMIT)
                .clamp(1, MAX_RELEASES);
            let (list, total) =
                filter_releases_recent(&snapshot.releases, explicit_to.as_deref(), limit);
            let items = list
                .iter()
                .map(|item| build_item(item, &lang, is_pending(&item.version, &current)))
                .collect();
            (items, total, None, explicit_to)
        }
        _ => {
            let limit = query.limit.unwrap_or(MAX_RELEASES).clamp(1, MAX_RELEASES);
            let from = explicit_from.clone().or_else(|| Some(current.clone()));
            let to = explicit_to.clone().or_else(|| latest.clone());
            let (list, total) =
                filter_releases_between(&snapshot.releases, from.as_deref(), to.as_deref(), limit);
            let items = list.iter().map(|item| build_item(item, &lang, true)).collect();
            (items, total, from, to)
        }
    };

    let ok = snapshot.error.is_none() || !snapshot.releases.is_empty();
    let payload = VersionNotesResponse {
        ok,
        current,
        latest,
        from_version,
        to_version,
        total,
        releases: items,
        cached_at: snapshot.cached_at,
        stale: snapshot.stale,
        error: snapshot.error,
    };
    (StatusCode::OK, Json(payload)).into_response()
}

pub async fn ack_whats_new_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let current = env!("SUBGATE_VERSION");
    ack_whats_new(&state.db, current);
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "dismissedVersion": current })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn release(version: &str, body: &str) -> RawGitHubRelease {
        RawGitHubRelease {
            version: version.to_string(),
            title: format!("v{version}"),
            body: body.to_string(),
            url: format!("https://github.com/geekMus/subgate/releases/tag/{version}"),
            published_at: Some("2026-12-31T00:00:00Z".to_string()),
        }
    }

    fn versions(items: &[RawGitHubRelease]) -> Vec<String> {
        items.iter().map(|item| item.version.clone()).collect()
    }

    #[test]
    fn extract_lang_handles_markers_and_plain_text() {
        let bilingual = "English section\n\n<!-- lang:zh -->\n中文段落";
        assert_eq!(extract_lang(bilingual, "zh"), "中文段落");
        assert_eq!(extract_lang(bilingual, "zh-CN"), "中文段落");
        assert_eq!(extract_lang(bilingual, "en"), "English section");
        let spaced = "EN\n<!--  LANG: zh  -->\n中文";
        assert_eq!(extract_lang(spaced, "zh"), "中文");
        assert_eq!(extract_lang(spaced, "en"), "EN");
        let other_comment = "正文 <!-- note --> 继续\n<!-- lang:en --> 英文注释保留";
        assert_eq!(extract_lang(other_comment, "zh"), other_comment);
        assert_eq!(extract_lang("  纯中文说明  ", "en"), "纯中文说明");
    }

    #[test]
    fn extract_lang_falls_back_when_selected_side_is_empty() {
        assert_eq!(extract_lang("<!-- lang:zh -->\n中文", "en"), "中文");
        assert_eq!(extract_lang("English\n<!-- lang:zh -->", "zh"), "English");
    }

    #[test]
    fn strip_install_section_removes_trailing_block_only() {
        let md = "## ✨ 新功能\n### 规则管理\n- 新增校验\n\n### 镜像与安装\n- 镜像：`x`\n- 架构：all";
        assert_eq!(
            strip_install_section(md),
            "## ✨ 新功能\n### 规则管理\n- 新增校验"
        );
    }

    #[test]
    fn strip_install_section_keeps_following_sections() {
        let md = "## Installation\n- step\n\n## 其他\n- 保留";
        assert_eq!(strip_install_section(md), "## 其他\n- 保留");
        let nested = "# Release\n## Install ##\n- step\n### Sub\n- gone\n## Changelog\n- kept";
        assert_eq!(strip_install_section(nested), "# Release\n## Changelog\n- kept");
    }

    #[test]
    fn strip_install_section_matches_common_aliases_and_emoji() {
        for heading in [
            "### 镜像与安装",
            "### 镜像与校验",
            "### 🐳 Docker Image",
            "## INSTALLATION",
            "#### 安装",
            "### 升级方式",
        ] {
            let md = format!("## 变更\n- 一条\n\n{heading}\n- 步骤");
            assert_eq!(strip_install_section(&md), "## 变更\n- 一条", "heading={heading}");
        }
        assert_eq!(strip_install_section("## 安装说明\n- 保留"), "## 安装说明\n- 保留");
    }

    #[test]
    fn detect_breaking_changes_scans_titles_and_keywords() {
        assert!(detect_breaking_changes("## ⚠️ 重要与破坏性变更\n- 移除旧接口"));
        assert!(detect_breaking_changes("### Breaking Changes\n- removed"));
        assert!(detect_breaking_changes("BREAKING CHANGE: 客户端需升级"));
        assert!(!detect_breaking_changes("## ✨ 新功能\n- 新增校验"));
        assert!(!detect_breaking_changes(
            "## 变更\n- 一条\n\n### 镜像与安装\n- 破坏性说明仅在安装段落"
        ));
    }

    #[test]
    fn clamp_note_chars_limits_length_and_appends_ellipsis() {
        assert_eq!(clamp_note_chars("  短说明  ", 100), "短说明");
        let long = "中".repeat(MAX_NOTE_CHARS + 10);
        let clamped = clamp_note_chars(&long, usize::MAX);
        assert_eq!(clamped.chars().count(), MAX_NOTE_CHARS + 1);
        assert!(clamped.ends_with('…'));
        let short_limit = clamp_note_chars(&long, 5);
        assert_eq!(short_limit.chars().count(), 6);
    }

    #[test]
    fn release_items_filter_drafts_and_invalid_versions() {
        let payload = json!([
            {
                "tag_name": "v2026.12.31.2",
                "name": "v2026.12.31.2",
                "body": "## ✨ 新功能",
                "html_url": "https://github.com/geekMus/subgate/releases/tag/2026.12.31.2",
                "published_at": "2026-12-31T01:00:00Z",
                "draft": false
            },
            {
                "tag_name": "2026.12.31",
                "html_url": "javascript:alert(1)"
            },
            { "tag_name": "2026.12.30", "draft": true },
            { "tag_name": "latest" }
        ]);
        let list = parse_release_list(&payload);
        assert_eq!(versions(&list), vec!["2026.12.31.2", "2026.12.31"]);
        assert!(list[1].url.is_empty());
        assert_eq!(list[1].title, "2026.12.31");
    }

    #[test]
    fn filter_between_is_exclusive_at_lower_and_inclusive_at_upper() {
        let all = vec![
            release("2026.12.31.2", ""),
            release("2026.12.31", ""),
            release("2026.12.30", ""),
            release("2026.12.30", ""),
            release("2026.12.29", ""),
        ];
        let (items, total) =
            filter_releases_between(&all, Some("2026.12.29"), Some("2026.12.31"), 10);
        assert_eq!(versions(&items), vec!["2026.12.31", "2026.12.30"]);
        assert_eq!(total, 2);

        let (all_items, all_total) = filter_releases_between(&all, None, None, MAX_RELEASES);
        assert_eq!(
            versions(&all_items),
            vec!["2026.12.31.2", "2026.12.31", "2026.12.30", "2026.12.29"]
        );
        assert_eq!(all_total, 4);

        let (truncated, total_before) =
            filter_releases_between(&all, Some("2026.12.29"), Some("2026.12.31.2"), 1);
        assert_eq!(versions(&truncated), vec!["2026.12.31.2"]);
        assert_eq!(total_before, 3);

        let (bad_lower, bad_lower_total) =
            filter_releases_between(&all, Some("unknown"), Some("2026.12.31.2"), 10);
        assert!(bad_lower.is_empty());
        assert_eq!(bad_lower_total, 0);

        let (bad_upper, bad_upper_total) =
            filter_releases_between(&all, Some("2026.12.29"), Some("latest"), 10);
        assert!(bad_upper.is_empty());
        assert_eq!(bad_upper_total, 0);
    }

    #[test]
    fn filter_recent_respects_upper_bound_and_limit() {
        let all = vec![
            release("2026.12.29", ""),
            release("2026.12.31", ""),
            release("2026.12.30", ""),
        ];
        let (top2, top2_total) = filter_releases_recent(&all, None, 2);
        assert_eq!(versions(&top2), vec!["2026.12.31", "2026.12.30"]);
        assert_eq!(top2_total, 3);
        let (upto30, upto30_total) = filter_releases_recent(&all, Some("2026.12.30"), 5);
        assert_eq!(versions(&upto30), vec!["2026.12.30", "2026.12.29"]);
        assert_eq!(upto30_total, 2);
        let (invalid_upper, invalid_total) = filter_releases_recent(&all, Some("main"), 1);
        assert_eq!(versions(&invalid_upper), vec!["2026.12.31"]);
        assert_eq!(invalid_total, 3);
        let (clamped, _) = filter_releases_recent(&all, None, 0);
        assert_eq!(clamped.len(), 1);
    }

    #[test]
    fn filter_recent_reports_true_total_above_max_releases() {
        let mut all = Vec::new();
        for seq in 1..=45 {
            all.push(release(&format!("2026.12.31.{seq}"), ""));
        }
        let (items, total) = filter_releases_recent(&all, None, 10);
        assert_eq!(items.len(), 10);
        assert_eq!(total, 45);
    }

    #[test]
    fn is_pending_and_same_version_compare_date_versions() {
        assert!(is_pending("2026.12.31.2", "2026.12.31"));
        assert!(!is_pending("2026.12.31", "2026.12.31"));
        assert!(!is_pending("main", "2026.12.31"));
        assert!(same_version("v2026.12.31", "2026.12.31"));
        assert!(!same_version("2026.12.31", "2026.12.30"));
    }

    #[test]
    fn cache_freshness_uses_ten_minute_ttl() {
        let now = 1_000_000_000;
        assert!(cache_is_fresh(now - 1_000, now));
        assert!(!cache_is_fresh(now - CACHE_TTL_MS, now));
        assert!(!cache_is_fresh(0, now));
    }

    #[test]
    fn resolve_lang_prefers_explicit_and_infers_from_headers() {
        assert_eq!(resolve_lang(&HeaderMap::new(), Some("en-US")), "en");
        assert_eq!(resolve_lang(&HeaderMap::new(), Some("zh-CN")), "zh");
        assert_eq!(resolve_lang(&HeaderMap::new(), None), "zh");
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.9"));
        assert_eq!(resolve_lang(&headers, None), "en");
        headers.insert(header::ACCEPT_LANGUAGE, HeaderValue::from_static("zh-CN,zh;q=0.9"));
        assert_eq!(resolve_lang(&headers, None), "zh");
        assert_eq!(resolve_lang(&headers, Some("en")), "en");
    }

    #[test]
    fn build_item_strips_install_section_and_marks_breaking() {
        let item = build_item(
            &release(
                "2026.12.31",
                "## ⚠️ 重要与破坏性变更\n- 移除旧接口\n\n### 镜像与安装\n- 镜像：`x`",
            ),
            "zh",
            true,
        );
        assert_eq!(item.version, "2026.12.31");
        assert!(item.pending);
        assert!(item.has_breaking);
        assert!(!item.notes.contains("镜像与安装"));
        assert!(item.notes.contains("移除旧接口"));
    }

    #[test]
    fn upgrade_state_tracks_upgrade_downgrade_and_ack() {
        let db = GuardDatabase::open(":memory:").unwrap();
        assert_eq!(record_running_version(&db, "2026.12.30"), None);
        assert_eq!(db.get_app_setting(LAST_RUNNING_KEY).as_deref(), Some("2026.12.30"));
        assert_eq!(db.get_app_setting(UPGRADED_FROM_KEY), None);
        assert_eq!(pending_upgraded_from(&db, "2026.12.30"), None);

        assert_eq!(
            record_running_version(&db, "2026.12.31"),
            Some("2026.12.30".to_string())
        );
        assert_eq!(db.get_app_setting(UPGRADED_FROM_KEY).as_deref(), Some("2026.12.30"));
        assert_eq!(
            pending_upgraded_from(&db, "2026.12.31").as_deref(),
            Some("2026.12.30")
        );

        ack_whats_new(&db, "2026.12.31");
        assert_eq!(pending_upgraded_from(&db, "2026.12.31"), None);

        assert_eq!(record_running_version(&db, "2026.12.29"), None);
        assert_eq!(db.get_app_setting(LAST_RUNNING_KEY).as_deref(), Some("2026.12.29"));
        assert_eq!(db.get_app_setting(UPGRADED_FROM_KEY), None);
    }

    #[test]
    fn dev_builds_and_same_version_do_not_touch_upgrade_state() {
        let db = GuardDatabase::open(":memory:").unwrap();
        assert_eq!(record_running_version(&db, "2026.12.31+dev"), None);
        assert_eq!(db.get_app_setting(LAST_RUNNING_KEY), None);

        record_running_version(&db, "2026.12.31");
        assert_eq!(record_running_version(&db, "2026.12.31"), None);
        assert_eq!(db.get_app_setting(UPGRADED_FROM_KEY), None);
        assert_eq!(record_running_version(&db, "2026.12.31+dev"), None);
        assert_eq!(db.get_app_setting(LAST_RUNNING_KEY).as_deref(), Some("2026.12.31"));

        let _ = db.set_app_setting(UPGRADED_FROM_KEY, "2026.12.30");
        assert_eq!(pending_upgraded_from(&db, "2026.12.31+dev"), None);
    }

    #[tokio::test]
    async fn empty_cache_within_ttl_skips_remote_fetch() {
        let db = Arc::new(GuardDatabase::open(":memory:").unwrap());
        let client = crate::net_proxy::DynamicClient::new(reqwest::Client::new());
        let fresh_payload = serde_json::to_string(&PersistedFeed {
            releases: Vec::new(),
            etag: Some("\"empty-v1\"".to_string()),
            fetched_at: now_ms(),
        })
        .unwrap();
        db.set_app_setting(CACHE_KEY, &fresh_payload).unwrap();
        let service = ReleaseNotesService::new(db, client);
        let snap = service.snapshot(false).await;
        assert!(snap.releases.is_empty());
        assert!(!snap.stale);
        assert!(snap.error.is_none());
        assert!(snap.cached_at > 0);
    }

    #[test]
    fn acking_a_new_version_clears_previous_dismissal_on_upgrade() {
        let db = GuardDatabase::open(":memory:").unwrap();
        record_running_version(&db, "2026.12.30");
        ack_whats_new(&db, "2026.12.30");
        assert_eq!(
            db.get_app_setting(WHATS_NEW_DISMISSED_KEY).as_deref(),
            Some("2026.12.30")
        );
        record_running_version(&db, "2026.12.31");
        assert_eq!(db.get_app_setting(WHATS_NEW_DISMISSED_KEY), None);
        assert_eq!(
            pending_upgraded_from(&db, "2026.12.31").as_deref(),
            Some("2026.12.30")
        );
    }
}
