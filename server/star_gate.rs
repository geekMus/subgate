//! GitHub Star 验证（OAuth Device Flow）。
//!
//! 设计约束：
//! - 只读取公开身份（\`GET /user\`）与 star 状态（\`GET /user/starred/{owner}/{repo}\`），
//!   不申请任何 scope，也不需要 client secret 与回调地址；
//! - GitHub 访问令牌只以 AES-256-GCM 密文保存在 SQLite（star_sessions），用于每天复核
//!   star 状态；不写日志、不返回给前端；
//! - 验证结果以数据库为准，浏览器 Cookie（sg_star）只是索引：进程重启、换浏览器或 Cookie
//!   丢失后，已登录后台会自动恢复验证状态，不需要重新走 GitHub 授权；
//! - 仓库 owner 由 \`GET /repos/{owner}/{repo}\` 动态解析，owner 本人自动豁免，不写死作者；
//! - 受保护功能由 \`protectedFeatures\` 声明，默认为空，表示当前不限制任何既有功能。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::Rng;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::AppState;
use crate::config::ServerConfig;
use crate::db::now_ms;

/// 保存 Star 验证会话的 Cookie 名。
pub const STAR_COOKIE: &str = "sg_star";
/// 永不过期标记：新创建的 Star 验证会话在数据库中写入 `i64::MAX`，仅在重置或 GitHub 返回 401 时失效。
pub const SESSION_NEVER_EXPIRES: i64 = i64::MAX;
/// 浏览器 Cookie Max-Age（10 年），避免 Cookie 先于服务端永久会话过期。
pub const COOKIE_MAX_AGE_SECS: u64 = 10 * 365 * 24 * 60 * 60;
/// Star 状态复核间隔：每天一次；取消 Star 后功能重新受限。
const STAR_RECHECK_MS: i64 = 24 * 60 * 60 * 1000;
/// 后台复核失败后的退避间隔：15 分钟内不重复探测 GitHub。
const RECHECK_BACKOFF_MS: i64 = 15 * 60 * 1000;
/// 同时保留的活跃 Device Flow 上限，防止重复点击导致内存膨胀。
const MAX_ACTIVE_FLOWS: usize = 16;
/// 仓库 owner 缓存时间：10 分钟，避免每次状态刷新都请求 GitHub API。
const OWNER_CACHE_TTL_MS: i64 = 10 * 60 * 1000;
/// 头像代理缓存时间：GitHub 头像地址几乎不变，缓存 6 小时可避免每次开弹窗都回源。
const AVATAR_CACHE_TTL_MS: i64 = 6 * 60 * 60 * 1000;
/// 头像代理保留的缓存条目上限（当前实例只有一个验证会话，留少量余量即可）。
const AVATAR_CACHE_CAPACITY: usize = 8;
/// 头像体积上限：GitHub 头像通常小于 100KB，超过视为异常响应。
const AVATAR_MAX_BYTES: u64 = 512 * 1024;
const AVATAR_TIMEOUT_SECS: u64 = 10;
const HTTP_TIMEOUT_SECS: u64 = 15;
const USER_AGENT: &str = concat!("Subgate/", env!("SUBGATE_VERSION"));
const GITHUB_DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const GITHUB_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const GITHUB_DEVICE_VERIFY_URL: &str = "https://github.com/login/device";
const GITHUB_API: &str = "https://api.github.com";
/// 数据库里的「当前验证会话」标识；浏览器 Cookie 丢失或更换浏览器后据此恢复状态。
pub(crate) const CURRENT_SESSION_KEY: &str = "starGate.sessionId";

/// 项目自带的公开 OAuth App Client ID（Device Flow 不需要 client secret）。
///
/// 这是**项目级**固定内置值：维护者为仓库创建一次 OAuth App 并勾选 Enable Device Flow 后填在这里，
/// 之后所有自托管实例都直接使用该内置值完成验证；不允许通过设置或环境变量覆盖。
pub const PROJECT_CLIENT_ID: &str = "Ov23liJxewZFslme74YR";

/// 项目固定内置仓库。
pub const PROJECT_REPO: &str = "geekMus/subgate";

/// 项目仓库：使用构建元数据里的 Cargo repository，缺失时回退到固定内置常量 `PROJECT_REPO`。
fn builtin_repo() -> String {
    repo_from_url(env!("CARGO_PKG_REPOSITORY")).unwrap_or_else(|| PROJECT_REPO.to_string())
}

/// 把 `https://github.com/owner/repo(.git)` 解析成 `owner/repo`。
fn repo_from_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("github.com/"))
        .unwrap_or(trimmed);
    normalize_repo(rest.trim_end_matches(".git"))
        .ok()
        .filter(|repo| !repo.is_empty())
}

/// GitHub Star 验证配置，随 RuntimeSettings 保留字段以兼容旧版配置反序列化；
/// 运行时一律忽略这两个字段并强制使用项目内置值，保存时也会自动归零。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StarGateSettings {
    /// 历史兼容字段（已禁用覆盖，保存时强制清空）。
    pub client_id: String,
    /// 历史兼容字段（已禁用覆盖，保存时强制清空）。
    pub repo: String,
}

/// 当前管理员会话的验证结果（不含任何令牌）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StarSessionView {
    pub login: String,
    pub avatar_url: String,
    pub starred: bool,
    pub owner_exempt: bool,
    pub verified_at: i64,
    pub expires_at: Option<i64>,
}

impl StarSessionView {
    /// 是否满足 Star 门禁：作者豁免，或确实已 Star。
    pub fn satisfied(&self) -> bool {
        self.owner_exempt || self.starred
    }
}

/// 后台页面使用的验证状态。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StarGateStatus {
    pub mask_subscription_urls: bool,
    pub subscription_urls_masked: bool,
    pub rechecking: bool,
    pub client_id: String,
    /// settings / env / builtin / none
    pub client_id_source: String,
    pub repo: String,
    /// settings / env / builtin / none
    pub repo_source: String,
    /// 仓库 owner（来自 GitHub API 缓存）；未知时为 null
    pub owner: Option<String>,
    pub session: Option<StarSessionView>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StarPollRequest {
    pub flow_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StarDeviceStartResponse {
    flow_id: String,
    user_code: String,
    verification_uri: String,
    /// 带验证码的直达链接；GitHub 未提供时为 null。
    verification_uri_complete: Option<String>,
    expires_in: u64,
    interval: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StarPollResponse {
    state: String,
    message: String,
    interval: Option<u64>,
    session: Option<StarSessionView>,
}

struct Flow {
    client_id: String,
    device_code: String,
    interval: u64,
    expires_at: i64,
}

struct OwnerCache {
    owner: String,
    checked_at: i64,
}

/// 已取回的头像：`bytes::Bytes` 克隆共享底层缓冲，避免每次响应都复制整张图片。
#[derive(Clone)]
struct CachedAvatar {
    content_type: String,
    bytes: bytes::Bytes,
    fetched_at: i64,
}

#[derive(Default)]
struct StoreInner {
    flows: HashMap<String, Flow>,
    owners: HashMap<String, OwnerCache>,
    avatars: HashMap<String, CachedAvatar>,
}

impl StoreInner {
    fn prune(&mut self, now: i64) {
        self.flows.retain(|_, flow| flow.expires_at > now);
        self.owners
            .retain(|_, cache| now.saturating_sub(cache.checked_at) < OWNER_CACHE_TTL_MS);
        self.avatars
            .retain(|_, item| now.saturating_sub(item.fetched_at) < AVATAR_CACHE_TTL_MS);
    }
}

/// Star 验证状态（实例级持久化绑定 + Cookie 索引）：
/// 设备码与 owner 缓存留在内存，验证会话持久化到 SQLite（令牌加密存储）。
#[derive(Clone)]
pub struct StarGateStore {
    db: Arc<crate::db::GuardDatabase>,
    inner: Arc<Mutex<StoreInner>>,
    rechecking: Arc<AtomicBool>,
    next_recheck_after: Arc<AtomicI64>,
}

struct RecheckGuard(Arc<AtomicBool>);

impl Drop for RecheckGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl StarGateStore {
    pub fn new(db: Arc<crate::db::GuardDatabase>) -> Self {
        Self {
            db,
            inner: Arc::new(Mutex::new(StoreInner::default())),
            rechecking: Arc::new(AtomicBool::new(false)),
            next_recheck_after: Arc::new(AtomicI64::new(0)),
        }
    }

    pub(crate) fn is_rechecking(&self) -> bool {
        self.rechecking.load(Ordering::Acquire)
    }

    fn try_begin_recheck(&self) -> Option<RecheckGuard> {
        self.rechecking
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| RecheckGuard(self.rechecking.clone()))
    }

    pub(crate) fn next_recheck_after(&self) -> i64 {
        self.next_recheck_after.load(Ordering::Acquire)
    }

    pub(crate) fn set_next_recheck_after(&self, ts: i64) {
        self.next_recheck_after.store(ts, Ordering::Release);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StoreInner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn insert_flow(&self, flow: Flow) -> String {
        let id = random_hex();
        let mut inner = self.lock();
        inner.prune(now_ms());
        while inner.flows.len() >= MAX_ACTIVE_FLOWS {
            let Some(oldest_key) = inner
                .flows
                .iter()
                .min_by_key(|(_, item)| item.expires_at)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            inner.flows.remove(&oldest_key);
        }
        inner.flows.insert(id.clone(), flow);
        id
    }

    fn update_flow_interval(&self, id: &str, interval: u64) {
        let mut inner = self.lock();
        if let Some(flow) = inner.flows.get_mut(id) {
            flow.interval = interval;
        }
    }

    fn flow(&self, id: &str) -> Option<Flow> {
        let mut inner = self.lock();
        inner.prune(now_ms());
        inner.flows.get(id).map(|flow| Flow {
            client_id: flow.client_id.clone(),
            device_code: flow.device_code.clone(),
            interval: flow.interval,
            expires_at: flow.expires_at,
        })
    }

    fn drop_flow(&self, id: &str) {
        self.lock().flows.remove(id);
    }

    pub(crate) fn insert_session(&self, view: StarSessionView, token: String) -> String {
        let id = random_hex();
        let encrypted = self.db.secure_store().encrypt(&token);
        if self
            .db
            .upsert_star_session(
                &id,
                &view.login,
                &view.avatar_url,
                view.starred,
                view.owner_exempt,
                view.verified_at,
                view.expires_at.unwrap_or(SESSION_NEVER_EXPIRES),
                &encrypted,
            )
            .is_ok()
        {
            // 只保留最近一次验证：旧浏览器里的 Cookie 通过数据库回退到新会话，不会并存多份状态。
            let _ = self.db.delete_other_star_sessions(&id);
            // 记录当前会话标识：浏览器 Cookie 丢失或更换浏览器后据此恢复。
            let _ = self.db.set_app_setting(CURRENT_SESSION_KEY, &id);
        }
        id
    }

    /// 数据库里记录的最近一次验证会话标识（Cookie 缺失时的恢复来源）。
    fn stored_session_id(&self) -> Option<String> {
        self.db
            .get_app_setting(CURRENT_SESSION_KEY)
            .filter(|value| !value.is_empty())
    }

    /// 记住当前验证会话，后续请求即使没有 Cookie 也能恢复。
    fn remember_session(&self, id: &str) {
        let _ = self.db.set_app_setting(CURRENT_SESSION_KEY, id);
    }

    /// 最近一次未过期的验证会话：用于兼容早期只落库、没有恢复标识的验证记录。
    fn latest_session_id(&self) -> Option<String> {
        self.db.latest_star_session_id().ok().flatten()
    }

    /// 清空全部验证状态：会话记录与恢复标识一起删除。
    fn clear_all_sessions(&self) {
        let _ = self.db.delete_all_star_sessions();
        let _ = self.db.delete_app_setting(CURRENT_SESSION_KEY);
    }

    fn session_view(&self, id: &str) -> Option<StarSessionView> {
        let record = self.db.star_session(id).ok().flatten()?;
        if session_is_expired(record.expires_at, now_ms()) {
            return None;
        }
        Some(StarSessionView {
            login: record.login,
            avatar_url: record.avatar_url,
            starred: record.starred,
            owner_exempt: record.owner_exempt,
            verified_at: record.verified_at,
            expires_at: (record.expires_at != SESSION_NEVER_EXPIRES).then_some(record.expires_at),
        })
    }

    fn session_token(&self, id: &str) -> Option<String> {
        let record = self.db.star_session(id).ok().flatten()?;
        if session_is_expired(record.expires_at, now_ms()) {
            return None;
        }
        Some(record.github_token)
    }

    /// 供内部只读 GitHub 查询（如 Release Notes）复用令牌以提升限额；不写日志、不返回前端。
    pub(crate) fn active_github_token(&self) -> Option<String> {
        let id = self
            .stored_session_id()
            .or_else(|| self.latest_session_id())?;
        self.session_token(&id).filter(|token| !token.is_empty())
    }

    fn update_session(&self, id: &str, view: StarSessionView) {
        let _ = self.db.update_star_session_status(
            id,
            &view.login,
            &view.avatar_url,
            view.starred,
            view.owner_exempt,
            view.verified_at,
            view.expires_at.unwrap_or(SESSION_NEVER_EXPIRES),
        );
    }

    fn drop_session(&self, id: &str) {
        let _ = self.db.delete_star_session(id);
        if self.stored_session_id().as_deref() == Some(id) {
            let _ = self.db.delete_app_setting(CURRENT_SESSION_KEY);
        }
    }

    fn cached_owner(&self, repo: &str) -> Option<String> {
        let mut inner = self.lock();
        inner.prune(now_ms());
        inner.owners.get(repo).map(|cache| cache.owner.clone())
    }

    fn cache_owner(&self, repo: &str, owner: &str) {
        let mut inner = self.lock();
        inner.prune(now_ms());
        inner.owners.insert(
            repo.to_string(),
            OwnerCache {
                owner: owner.to_string(),
                checked_at: now_ms(),
            },
        );
    }

    fn cached_avatar(&self, url: &str) -> Option<CachedAvatar> {
        let mut inner = self.lock();
        inner.prune(now_ms());
        inner.avatars.get(url).cloned()
    }

    fn cache_avatar(&self, url: &str, content_type: &str, bytes: bytes::Bytes) {
        let mut inner = self.lock();
        let now = now_ms();
        inner.prune(now);
        if !inner.avatars.contains_key(url)
            && inner.avatars.len() >= AVATAR_CACHE_CAPACITY
            && let Some(oldest) = inner
                .avatars
                .iter()
                .min_by_key(|(_, item)| item.fetched_at)
                .map(|(key, _)| key.clone())
        {
            inner.avatars.remove(&oldest);
        }
        inner.avatars.insert(
            url.to_string(),
            CachedAvatar {
                content_type: content_type.to_string(),
                bytes,
                fetched_at: now,
            },
        );
    }
}

fn random_hex() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// 仓库 owner 是否与登录用户一致（GitHub 用户名不区分大小写）。
pub fn owner_matches(login: &str, owner: &str) -> bool {
    !owner.is_empty() && login.eq_ignore_ascii_case(owner)
}

fn is_valid_github_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value != "."
        && value != ".."
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

/// 规范化仓库地址，接受 \`owner/repo\`、\`owner/repo.git\` 与仓库链接尾段。
fn normalize_repo(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches(".git").trim_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let mut parts = trimmed.split('/');
    let (Some(owner), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err("仓库地址格式应为 owner/repo".into());
    };
    if !is_valid_github_name(owner) || !is_valid_github_name(name) {
        return Err("仓库地址包含非法字符，格式应为 owner/repo".into());
    }
    Ok(format!("{owner}/{name}"))
}

/// 保存设置前的规范化：强制将 `client_id` 与 `repo` 归零。
/// 采用归零而非拒绝，确保旧版数据库或历史备份里的残留值在保存其它设置或导入时可平滑迁移，
/// 同时保证任何 API 调用都无法持久化或生效覆盖值。
pub fn normalize_star_gate(_raw: StarGateSettings) -> Result<StarGateSettings, String> {
    Ok(StarGateSettings::default())
}

/// 解析生效的 Client ID：始终只返回项目内置常量，忽略设置与环境变量。
pub fn resolved_client_id(
    _gate: &StarGateSettings,
    _config: &ServerConfig,
) -> Option<(String, &'static str)> {
    if PROJECT_CLIENT_ID.is_empty() {
        return None;
    }
    Some((PROJECT_CLIENT_ID.to_string(), "builtin"))
}

/// 解析生效的仓库：始终只返回项目内置仓库（`geekMus/subgate`），忽略设置与环境变量。
pub fn resolved_repo(
    _gate: &StarGateSettings,
    _config: &ServerConfig,
) -> Option<(String, &'static str)> {
    let builtin = builtin_repo();
    if builtin.is_empty() {
        None
    } else {
        Some((builtin, "builtin"))
    }
}

fn error_response(status: StatusCode, msg: &str) -> Response {
    let msg = crate::i18n::localize(msg);
    (status, Json(json!({ "error": msg }))).into_response()
}

fn poll_response(
    state: &str,
    message: &str,
    interval: Option<u64>,
    session: Option<StarSessionView>,
) -> Response {
    Json(StarPollResponse {
        state: state.to_string(),
        message: crate::i18n::localize(message),
        interval,
        session,
    })
    .into_response()
}

fn star_cookie_token(headers: &HeaderMap) -> Option<String> {
    crate::admin::cookie_value(headers, STAR_COOKIE)
}

/// 当前验证会话：优先 Cookie 指向的会话；Cookie 缺失或失效时回退到数据库记录的最近一次验证。
///
/// 验证结果保存在 SQLite，浏览器 Cookie 只是索引。进程重启、换浏览器或访问地址变化导致
/// Cookie 不再发送时，只要数据库里仍有未过期的验证记录，就恢复已验证状态并补发 Cookie。
fn current_session(state: &AppState, headers: &HeaderMap) -> Option<(String, StarSessionView)> {
    if let Some(token) = star_cookie_token(headers)
        && let Some(view) = state.star.session_view(&token)
    {
        return Some((token, view));
    }
    if let Some(token) = state.star.stored_session_id()
        && let Some(view) = state.star.session_view(&token)
    {
        return Some((token, view));
    }
    // 兼容旧版本：早期只写入验证会话、没有恢复标识，取最近一次未过期的验证并记住。
    let token = state.star.latest_session_id()?;
    let view = state.star.session_view(&token)?;
    state.star.remember_session(&token);
    Some((token, view))
}

/// 当前实例是否已通过 GitHub Star 验证（作者豁免或已 Star）。
pub(crate) fn is_verified(state: &AppState, headers: &HeaderMap) -> bool {
    current_session(state, headers).is_some_and(|(_, view)| view.satisfied())
}

/// 纯函数计算订阅地址是否实际脱敏：
/// - 开关开启（默认 true）：始终脱敏；
/// - 开关关闭（false）：仅当完成 GitHub Star 验证（或作者豁免）后才返回完整明文，否则仍强制脱敏。
pub(crate) fn compute_subscription_urls_masked(mask_enabled: bool, verified: bool) -> bool {
    mask_enabled || !verified
}

/// 当前管理端响应是否需要对订阅地址进行保留域名打码。
pub(crate) fn subscription_urls_masked(state: &AppState, headers: &HeaderMap) -> bool {
    let settings = state.get_settings();
    if settings.mask_subscription_urls {
        return true;
    }
    compute_subscription_urls_masked(false, is_verified(state, headers))
}

/// 仅当显式设置了过去的有限过期时间时判定为过期；`SESSION_NEVER_EXPIRES` 永不过期。
fn session_is_expired(expires_at: i64, now: i64) -> bool {
    expires_at != SESSION_NEVER_EXPIRES && expires_at <= now
}

fn attach_cookie(
    res: &mut Response,
    token: &str,
    headers: &HeaderMap,
    state: &AppState,
    peer_ip: Option<std::net::IpAddr>,
) {
    let secure = crate::admin::secure_cookie_suffix(headers, state, peer_ip);
    let max_age = COOKIE_MAX_AGE_SECS;
    let value = format!(
        "{STAR_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    );
    if let Ok(value) = HeaderValue::from_str(&value) {
        res.headers_mut().insert(header::SET_COOKIE, value);
    }
}

fn clear_cookie(
    res: &mut Response,
    headers: &HeaderMap,
    state: &AppState,
    peer_ip: Option<std::net::IpAddr>,
) {
    let secure = crate::admin::secure_cookie_suffix(headers, state, peer_ip);
    let value = format!("{STAR_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}");
    if let Ok(value) = HeaderValue::from_str(&value) {
        res.headers_mut().insert(header::SET_COOKIE, value);
    }
}

#[derive(Debug)]
enum GithubError {
    /// 令牌失效或权限不足，需要重新授权。
    Unauthorized,
    Message(String),
}

async fn post_form(client: &Client, url: &str, form: &[(&str, &str)]) -> Result<Value, String> {
    let response = client
        .post(url)
        .header("Accept", "application/json")
        .header("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .form(form)
        .send()
        .await
        .map_err(|err| format!("无法连接 GitHub：{}", err.without_url()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|err| format!("读取 GitHub 响应失败：{}", err.without_url()))?;
    if !status.is_success() {
        return Err(format!("GitHub 返回异常状态（HTTP {}）", status.as_u16()));
    }
    serde_json::from_str(&text).map_err(|_| "GitHub 返回了无法解析的响应".to_string())
}

/// 读取 GitHub API；204/404 只返回状态码，避免把空响应当解析失败。
async fn github_get(client: &Client, url: &str, token: Option<&str>) -> Result<(u16, Option<Value>), String> {
    let mut request = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .map_err(|err| format!("无法连接 GitHub API：{}", err.without_url()))?;
    let status = response.status().as_u16();
    if status == 204 || status == 404 {
        return Ok((status, None));
    }
    let value = response.json::<Value>().await.ok();
    Ok((status, value))
}

async fn fetch_repo_owner(client: &Client, repo: &str) -> Result<String, String> {
    let (status, value) = github_get(client, &format!("{GITHUB_API}/repos/{repo}"), None).await?;
    match status {
        200 => {}
        404 => return Err("GitHub 仓库不存在或不可公开访问".into()),
        403 | 429 => return Err("GitHub API 访问受限，请稍后重试".into()),
        other => return Err(format!("GitHub 仓库查询失败（HTTP {other}）")),
    }
    value
        .as_ref()
        .and_then(|payload| payload.get("owner"))
        .and_then(|owner| owner.get("login"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|login| !login.is_empty())
        .ok_or_else(|| "GitHub 仓库信息缺少 owner 字段".to_string())
}

fn map_github_http_error(status: u16, fallback: &str) -> GithubError {
    match status {
        // 仅 401 代表授权确实失效/被撤销；403/429 可能是 GitHub 限流或代理风控，不能直接清掉已验证会话。
        401 => GithubError::Unauthorized,
        403 | 429 => GithubError::Message("GitHub API 访问受限，请稍后重试".into()),
        other => GithubError::Message(format!("{fallback}（HTTP {other}）")),
    }
}

async fn fetch_user(client: &Client, token: &str) -> Result<(String, String), GithubError> {
    let (status, value) = github_get(client, &format!("{GITHUB_API}/user"), Some(token))
        .await
        .map_err(GithubError::Message)?;
    if status != 200 {
        return Err(map_github_http_error(status, "无法读取 GitHub 账户信息"));
    }
    let payload = value.ok_or_else(|| GithubError::Message("无法读取 GitHub 账户信息".into()))?;
    let login = payload
        .get("login")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if login.is_empty() {
        return Err(GithubError::Message("无法读取 GitHub 账户信息".into()));
    }
    let avatar_url = payload
        .get("avatar_url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Ok((login, avatar_url))
}

async fn fetch_starred(client: &Client, repo: &str, token: &str) -> Result<bool, GithubError> {
    let (status, _) = github_get(client, &format!("{GITHUB_API}/user/starred/{repo}"), Some(token))
        .await
        .map_err(GithubError::Message)?;
    match status {
        200 | 204 => Ok(true),
        404 => Ok(false),
        other => Err(map_github_http_error(other, "GitHub Star 状态查询失败")),
    }
}

/// 验证结果：会话视图 + 本次解析到的仓库 owner（由 GitHub 仓库接口给出）。
struct VerifyOutcome {
    view: StarSessionView,
    owner: String,
}

/// 用 GitHub 令牌确认身份与 star 状态，生成不含令牌的验证结果。
async fn verify_identity(
    client: &Client,
    repo: &str,
    cached_owner: Option<&str>,
    token: &str,
    now: i64,
) -> Result<VerifyOutcome, GithubError> {
    let (login, avatar_url) = fetch_user(client, token).await?;
    let owner = match cached_owner {
        Some(owner) => owner.to_string(),
        None => fetch_repo_owner(client, repo)
            .await
            .map_err(GithubError::Message)?,
    };
    let owner_exempt = owner_matches(&login, &owner);
    let starred = if owner_exempt {
        true
    } else {
        fetch_starred(client, repo, token).await?
    };
    Ok(VerifyOutcome {
        view: StarSessionView {
            login,
            avatar_url,
            starred,
            owner_exempt,
            verified_at: now,
            expires_at: None,
        },
        owner,
    })
}

fn build_status(state: &AppState, headers: &HeaderMap) -> StarGateStatus {
    let settings = state.get_settings();
    let gate = &settings.star_gate;
    let client_id = resolved_client_id(gate, &state.config);
    let repo = resolved_repo(gate, &state.config);
    let owner = repo
        .as_ref()
        .and_then(|(repo, _)| state.star.cached_owner(repo));
    let session = current_session(state, headers).map(|(_, view)| view);
    let effective_masked = compute_subscription_urls_masked(
        settings.mask_subscription_urls,
        session.as_ref().is_some_and(StarSessionView::satisfied),
    );
    StarGateStatus {
        mask_subscription_urls: settings.mask_subscription_urls,
        subscription_urls_masked: effective_masked,
        rechecking: state.star.is_rechecking(),
        client_id: client_id
            .as_ref()
            .map(|(value, _)| value.clone())
            .unwrap_or_default(),
        client_id_source: client_id
            .map(|(_, source)| source.to_string())
            .unwrap_or_else(|| "none".to_string()),
        repo: repo
            .as_ref()
            .map(|(value, _)| value.clone())
            .unwrap_or_default(),
        repo_source: repo
            .map(|(_, source)| source.to_string())
            .unwrap_or_else(|| "none".to_string()),
        owner,
        session,
    }
}

/// 只允许代理 GitHub 头像域名，避免该接口被当成任意地址代理。
fn avatar_host_allowed(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > 2048 {
        return false;
    }
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    matches!(
        parsed.host_str(),
        Some("avatars.githubusercontent.com") | Some("secure.gravatar.com")
    )
}

/// 从 GitHub 取回头像字节，只接受常见图片格式并限制体积。
async fn fetch_avatar(client: &Client, url: &str) -> Result<(String, bytes::Bytes), String> {
    let response = client
        .get(url)
        .header(header::ACCEPT, "image/*")
        .header(header::USER_AGENT, USER_AGENT)
        .timeout(Duration::from_secs(AVATAR_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|err| format!("无法获取 GitHub 头像：{}", err.without_url()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("GitHub 头像请求失败（HTTP {}）", status.as_u16()));
    }
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if !matches!(
        content_type.as_str(),
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    ) {
        return Err("GitHub 返回的头像不是受支持的图片格式".into());
    }
    if response
        .content_length()
        .is_some_and(|len| len > AVATAR_MAX_BYTES)
    {
        return Err("GitHub 返回的头像体积过大".into());
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|err| format!("读取 GitHub 头像失败：{}", err.without_url()))?;
    if bytes.len() as u64 > AVATAR_MAX_BYTES {
        return Err("GitHub 返回的头像体积过大".into());
    }
    Ok((content_type, bytes))
}

fn avatar_response(content_type: &str, bytes: bytes::Bytes) -> Response {
    let mut response = Response::new(axum::body::Body::from(bytes));
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(content_type) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=21600"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// GitHub 头像代理：后台页面 CSP 只允许同源图片（\`img-src 'self' data:\`），
/// 而 GitHub 头像位于 \`avatars.githubusercontent.com\`；由后台按当前验证会话取回并缓存，
/// 浏览器只访问本站，同时复用后台出站代理，避免浏览器无法直连 GitHub 时出现破图。
pub async fn avatar_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let Some((_, session)) = current_session(&state, &headers) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let url = session.avatar_url.trim();
    if !avatar_host_allowed(url) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if let Some(cached) = state.star.cached_avatar(url) {
        return avatar_response(&cached.content_type, cached.bytes);
    }
    match fetch_avatar(&state.http.current(), url).await {
        Ok((content_type, bytes)) => {
            state.star.cache_avatar(url, &content_type, bytes.clone());
            avatar_response(&content_type, bytes)
        }
        Err(_) => StatusCode::BAD_GATEWAY.into_response(),
    }
}

/// Star 验证状态与当前生效的订阅地址展示模式。
pub async fn status_handler(
    State(state): State<AppState>,
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let cookie_id = star_cookie_token(&headers);
    // 验证结果长期有效，但 Star 状态每天在后台异步复核一次（单飞防并发 + 失败退避），不阻塞状态接口返回。
    let now = now_ms();
    if let Some((session_id, session)) = current_session(&state, &headers)
        && now - session.verified_at >= STAR_RECHECK_MS
        && now >= state.star.next_recheck_after()
        && let Some(guard) = state.star.try_begin_recheck()
    {
        if let Some(token) = state.star.session_token(&session_id) {
            let bg_state = state.clone();
            tokio::spawn(async move {
                let _guard = guard;
                revalidate_session(&bg_state, &session_id, &token).await;
            });
        } else {
            drop(guard);
        }
    }
    let mut response = Json(build_status(&state, &headers)).into_response();
    // Cookie 丢失、换了浏览器或访问地址变化时，用数据库里的验证结果补发 Cookie；
    // 会话已失效（过期或授权被撤销）时清掉浏览器里的残留 Cookie。
    match current_session(&state, &headers) {
        Some((session_id, _)) if cookie_id.as_deref() != Some(session_id.as_str()) => {
            attach_cookie(&mut response, &session_id, &headers, &state, Some(addr.ip()));
        }
        None if cookie_id.is_some() => clear_cookie(&mut response, &headers, &state, Some(addr.ip())),
        _ => {}
    }
    response
}

/// 用已保存的 GitHub 令牌重新确认 Star 状态；授权失效时清空会话，网络错误时保留原状态。
async fn revalidate_session(state: &AppState, session_id: &str, token: &str) {
    let settings = state.get_settings();
    let Some((repo, _)) = resolved_repo(&settings.star_gate, &state.config) else {
        return;
    };
    let cached_owner = state.star.cached_owner(&repo);
    match verify_identity(
        &state.http.current(),
        &repo,
        cached_owner.as_deref(),
        token,
        now_ms(),
    )
    .await
    {
        Ok(outcome) => {
            state.star.cache_owner(&repo, &outcome.owner);
            state.star.update_session(session_id, outcome.view);
            state.star.set_next_recheck_after(0);
            crate::admin::audit(
                state,
                None,
                "",
                "star_revalidate",
                "star_gate",
                "已按每日计划复核 GitHub Star 状态",
            );
        }
        Err(GithubError::Unauthorized) => {
            state.star.drop_session(session_id);
            state.star.set_next_recheck_after(0);
        }
        Err(GithubError::Message(_)) => {
            state
                .star
                .set_next_recheck_after(now_ms() + RECHECK_BACKOFF_MS);
        }
    }
}

/// 启动 Device Flow：返回用户码与验证地址。
pub async fn start_device_flow(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let settings = state.get_settings();
    let Some((client_id, _)) = resolved_client_id(&settings.star_gate, &state.config) else {
        return error_response(StatusCode::BAD_REQUEST, "当前构建未内置 GitHub Star 验证所需的 Client ID");
    };
    if resolved_repo(&settings.star_gate, &state.config).is_none() {
        return error_response(StatusCode::BAD_REQUEST, "当前构建未内置 GitHub Star 验证的目标仓库");
    }
    let client = state.http.current();
    let payload = match post_form(
        &client,
        GITHUB_DEVICE_CODE_URL,
        &[("client_id", client_id.as_str())],
    )
    .await
    {
        Ok(payload) => payload,
        Err(msg) => return error_response(StatusCode::BAD_GATEWAY, &msg),
    };
    let device_code = payload
        .get("device_code")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let user_code = payload
        .get("user_code")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if device_code.is_empty() || user_code.is_empty() {
        return error_response(
            StatusCode::BAD_GATEWAY,
            "GitHub 未返回有效的设备码，请检查 Client ID 是否正确",
        );
    }
    let verification_uri = payload
        .get("verification_uri")
        .and_then(Value::as_str)
        .unwrap_or(GITHUB_DEVICE_VERIFY_URL)
        .to_string();
    let verification_uri_complete = payload
        .get("verification_uri_complete")
        .and_then(Value::as_str)
        .map(str::to_string);
    let expires_in = payload
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(900)
        .clamp(60, 3600);
    let interval = payload
        .get("interval")
        .and_then(Value::as_u64)
        .unwrap_or(5)
        .clamp(5, 60);
    let now = now_ms();
    let flow_id = state.star.insert_flow(Flow {
        client_id,
        device_code,
        interval,
        expires_at: now + (expires_in as i64) * 1000,
    });
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "star_device_start",
        "star_gate",
        "已获取 GitHub 设备验证码",
    );
    Json(StarDeviceStartResponse {
        flow_id,
        user_code,
        verification_uri,
        verification_uri_complete,
        expires_in,
        interval,
    })
    .into_response()
}

/// 轮询 Device Flow 结果；成功后写入 Star 验证会话。
pub async fn poll_device_flow(
    State(state): State<AppState>,
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<StarPollRequest>,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let flow_id = body.flow_id.trim();
    if flow_id.is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "缺少设备验证标识");
    }
    let Some(flow) = state.star.flow(flow_id) else {
        return poll_response("expired", "验证码已过期，请重新获取", None, None);
    };
    let client = state.http.current();
    if flow.expires_at <= now_ms() {
        state.star.drop_flow(flow_id);
        return poll_response("expired", "验证码已过期，请重新获取", None, None);
    }
    let payload = match post_form(
        &client,
        GITHUB_TOKEN_URL,
        &[
            ("client_id", flow.client_id.as_str()),
            ("device_code", flow.device_code.as_str()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ],
    )
    .await
    {
        Ok(payload) => payload,
        Err(msg) => return poll_response("error", &msg, None, None),
    };
    if let Some(access_token) = payload
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        state.star.drop_flow(flow_id);
        let settings = state.get_settings();
        let Some((repo, _)) = resolved_repo(&settings.star_gate, &state.config) else {
            return error_response(StatusCode::BAD_REQUEST, "当前构建未内置 GitHub Star 验证的目标仓库");
        };
        let cached_owner = state.star.cached_owner(&repo);
        let now = now_ms();
        return match verify_identity(&client, &repo, cached_owner.as_deref(), &access_token, now).await
        {
            Ok(outcome) => {
                // owner 只来自 GitHub 仓库接口，不能由登录用户推断，否则任何人都能自我豁免。
                state.star.cache_owner(&repo, &outcome.owner);
                let view = outcome.view;
                let token = state
                    .star
                    .insert_session(view.clone(), access_token);
                let mut response =
                    poll_response("complete", "GitHub Star 验证已完成", None, Some(view)).into_response();
                attach_cookie(&mut response, &token, &headers, &state, Some(addr.ip()));
                crate::admin::audit(
                    &state,
                    Some(&headers),
                    "",
                    "star_verify",
                    "star_gate",
                    "已通过 GitHub Device Flow 完成 Star 验证",
                );
                response
            }
            Err(GithubError::Unauthorized) => {
                poll_response("error", "GitHub 授权已失效，请重新验证", None, None)
            }
            Err(GithubError::Message(msg)) => poll_response("error", &msg, None, None),
        };
    }
    let error = payload.get("error").and_then(Value::as_str).unwrap_or_default();
    match error {
        "authorization_pending" => poll_response("pending", "等待在 GitHub 完成授权", None, None),
        "slow_down" => {
            let interval = payload
                .get("interval")
                .and_then(Value::as_u64)
                .unwrap_or(flow.interval + 5)
                .clamp(5, 60);
            state.star.update_flow_interval(flow_id, interval);
            poll_response("pending", "GitHub 要求降低轮询频率，请稍候", Some(interval), None)
        }
        "expired_token" => {
            state.star.drop_flow(flow_id);
            poll_response("expired", "验证码已过期，请重新获取", None, None)
        }
        "access_denied" => {
            state.star.drop_flow(flow_id);
            poll_response("denied", "已取消 GitHub 授权", None, None)
        }
        _ => poll_response("error", "GitHub 授权失败，请重新获取验证码", None, None),
    }
}

/// 重新校验当前会话的 star 状态（用于 Star 被取消后立即失效）。
pub async fn refresh_handler(
    State(state): State<AppState>,
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    let Some((session_id, _)) = current_session(&state, &headers) else {
        return error_response(StatusCode::BAD_REQUEST, "尚未完成 GitHub Star 验证");
    };
    let Some(token) = state.star.session_token(&session_id) else {
        return error_response(StatusCode::BAD_REQUEST, "尚未完成 GitHub Star 验证");
    };
    let settings = state.get_settings();
    let Some((repo, _)) = resolved_repo(&settings.star_gate, &state.config) else {
        return error_response(StatusCode::BAD_REQUEST, "当前构建未内置 GitHub Star 验证的目标仓库");
    };
    let cached_owner = state.star.cached_owner(&repo);
    let now = now_ms();
    match verify_identity(&state.http.current(), &repo, cached_owner.as_deref(), &token, now).await {
        Ok(outcome) => {
            state.star.cache_owner(&repo, &outcome.owner);
            state.star.update_session(&session_id, outcome.view);
            state.star.set_next_recheck_after(0);
            let mut response = Json(build_status(&state, &headers)).into_response();
            // 通过数据库恢复的会话在这里一并补发 Cookie。
            if star_cookie_token(&headers).as_deref() != Some(session_id.as_str()) {
                attach_cookie(&mut response, &session_id, &headers, &state, Some(addr.ip()));
            }
            response
        }
        Err(GithubError::Unauthorized) => {
            state.star.drop_session(&session_id);
            let mut response =
                error_response(StatusCode::UNAUTHORIZED, "GitHub 授权已失效，请重新验证");
            clear_cookie(&mut response, &headers, &state, Some(addr.ip()));
            response
        }
        Err(GithubError::Message(msg)) => {
            // 刷新失败时不销毁已验证状态，只回报本次错误，避免网络抖动导致掉线。
            error_response(StatusCode::BAD_GATEWAY, &msg)
        }
    }
}

/// 解除当前会话的 Star 验证状态。
pub async fn reset_handler(
    State(state): State<AppState>,
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Some(response) = crate::admin::require_auth(&headers, &state) {
        return response;
    }
    // 解除验证时一并删除数据库记录，避免重启或更换浏览器后又被自动恢复。
    state.star.clear_all_sessions();
    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "star_reset",
        "star_gate",
        "已解除 Star 验证状态",
    );
    let mut response = Json(build_status(&state, &headers)).into_response();
    clear_cookie(&mut response, &headers, &state, Some(addr.ip()));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(client_id: &str, repo: &str) -> StarGateSettings {
        StarGateSettings {
            client_id: client_id.to_string(),
            repo: repo.to_string(),
        }
    }

    #[test]
    fn resolves_project_repo_from_build_metadata() {
        assert_eq!(
            repo_from_url("https://github.com/geekMus/subgate").as_deref(),
            Some("geekMus/subgate")
        );
        assert_eq!(
            repo_from_url("https://github.com/geekMus/subgate.git").as_deref(),
            Some("geekMus/subgate")
        );
        assert_eq!(
            repo_from_url("https://github.com/geekMus/subgate/").as_deref(),
            Some("geekMus/subgate")
        );
        assert!(repo_from_url("not-a-repo").is_none());
        // 构建元数据必须能解析出项目仓库，部署者无需手填。
        assert_eq!(builtin_repo(), "geekMus/subgate");
    }

    #[test]
    fn normalizes_repo_formats() {
        assert_eq!(
            normalize_repo("  geekMus/subgate  ").unwrap(),
            "geekMus/subgate"
        );
        assert_eq!(
            normalize_repo("https://github.com/geekMus/subgate/").unwrap_err(),
            "仓库地址格式应为 owner/repo"
        );
        assert_eq!(normalize_repo("geekMus/subgate.git").unwrap(), "geekMus/subgate");
        assert_eq!(normalize_repo("").unwrap(), "");
        assert!(normalize_repo("geekMus").is_err());
        assert!(normalize_repo("geekMus/sub gate").is_err());
    }

    #[test]
    fn normalize_star_gate_always_clears_overrides() {
        let normalized = normalize_star_gate(gate(" Iv1.abc123 ", "other/repo")).unwrap();
        assert_eq!(normalized.client_id, "");
        assert_eq!(normalized.repo, "");
        // 即使历史数据里带非法字符，保存时也直接归零，不阻塞其它设置保存或旧备份导入。
        let normalized_dirty = normalize_star_gate(gate("bad id", "https://evil.test/x")).unwrap();
        assert_eq!(normalized_dirty.client_id, "");
        assert_eq!(normalized_dirty.repo, "");
    }

    #[test]
    fn resolved_client_id_and_repo_always_use_builtin_ignoring_settings_and_env() {
        // 即使同时设置了环境变量与 settings.star_gate 覆盖值，也必须恒返回项目内置值。
        let prev_id = std::env::var_os("GITHUB_CLIENT_ID");
        let prev_repo = std::env::var_os("GITHUB_REPOSITORY");
        // SAFETY: 仅在单元测试中验证 ServerConfig::from_env 忽略这两个环境变量，测试结束立即恢复。
        unsafe {
            std::env::set_var("GITHUB_CLIENT_ID", "Ov23liEnvOverride0000");
            std::env::set_var("GITHUB_REPOSITORY", "someone/forked-subgate");
        }
        let config = ServerConfig::from_env();
        unsafe {
            match prev_id {
                Some(v) => std::env::set_var("GITHUB_CLIENT_ID", v),
                None => std::env::remove_var("GITHUB_CLIENT_ID"),
            }
            match prev_repo {
                Some(v) => std::env::set_var("GITHUB_REPOSITORY", v),
                None => std::env::remove_var("GITHUB_REPOSITORY"),
            }
        }

        // 默认配置不得从环境变量注入覆盖值
        assert!(config.default_settings.star_gate.client_id.is_empty());
        assert!(config.default_settings.star_gate.repo.is_empty());

        let dirty_gate = gate("Ov23liSettingsOverride", "attacker/fake-repo");
        assert_eq!(
            resolved_client_id(&dirty_gate, &config),
            Some((PROJECT_CLIENT_ID.to_string(), "builtin"))
        );
        assert_eq!(
            resolved_repo(&dirty_gate, &config),
            Some((PROJECT_REPO.to_string(), "builtin"))
        );
    }

    #[test]
    fn owner_exemption_and_satisfied() {
        assert!(owner_matches("GeekMus", "geekmus"));
        assert!(!owner_matches("someone", "geekMus"));
        assert!(!owner_matches("", ""));
        let view = StarSessionView {
            login: "geekMus".into(),
            avatar_url: String::new(),
            starred: false,
            owner_exempt: true,
            verified_at: 0,
            expires_at: None,
        };
        assert!(view.satisfied());
        let visitor = StarSessionView {
            login: "someone".into(),
            avatar_url: String::new(),
            starred: false,
            owner_exempt: false,
            verified_at: 0,
            expires_at: None,
        };
        assert!(!visitor.satisfied());
    }

    #[test]
    fn subscription_urls_masked_truth_table() {
        // 默认开关开启：无论是否 Star 都打码。
        assert!(compute_subscription_urls_masked(true, false));
        assert!(compute_subscription_urls_masked(true, true));
        // 开关关闭：未 Star 依然强制打码；已 Star 才解锁完整明文。
        assert!(compute_subscription_urls_masked(false, false));
        assert!(!compute_subscription_urls_masked(false, true));
    }

    #[test]
    fn store_drops_expired_sessions_and_keeps_owner_cache() {
        let db = std::sync::Arc::new(crate::db::GuardDatabase::open(":memory:").unwrap());
        let store = StarGateStore::new(db);
        let now = now_ms();
        let token = store.insert_session(
            StarSessionView {
                login: "someone".into(),
                avatar_url: String::new(),
                starred: true,
                owner_exempt: false,
                verified_at: now,
                expires_at: None,
            },
            "gh-token".into(),
        );
        assert!(store.session_view(&token).is_some());
        assert_eq!(store.session_token(&token).as_deref(), Some("gh-token"));
        store.drop_session(&token);
        assert!(store.session_view(&token).is_none());

        store.cache_owner("geekMus/subgate", "geekMus");
        assert_eq!(
            store.cached_owner("geekMus/subgate").as_deref(),
            Some("geekMus")
        );
        assert!(store.cached_owner("other/repo").is_none());
    }

    #[test]
    fn avatar_proxy_only_allows_github_hosts() {
        assert!(avatar_host_allowed(
            "https://avatars.githubusercontent.com/u/1234?v=4"
        ));
        assert!(avatar_host_allowed(
            "https://secure.gravatar.com/avatar/abc123?s=64"
        ));
        // 非 https、非 GitHub 域名与相似域名一律拒绝，避免接口被当成任意地址代理。
        assert!(!avatar_host_allowed(
            "http://avatars.githubusercontent.com/u/1234"
        ));
        assert!(!avatar_host_allowed("https://example.com/avatar.png"));
        assert!(!avatar_host_allowed(
            "https://avatars.githubusercontent.com.evil.test/u/1234"
        ));
        assert!(!avatar_host_allowed(""));
    }

    #[test]
    fn avatar_cache_reuses_fetched_bytes() {
        let db = std::sync::Arc::new(crate::db::GuardDatabase::open(":memory:").unwrap());
        let store = StarGateStore::new(db);
        let url = "https://avatars.githubusercontent.com/u/1234?v=4";
        assert!(store.cached_avatar(url).is_none());
        store.cache_avatar(url, "image/png", bytes::Bytes::from_static(b"png"));
        let cached = store.cached_avatar(url).expect("头像应命中缓存");
        assert_eq!(cached.content_type, "image/png");
        assert_eq!(&cached.bytes[..], b"png");
    }

    #[test]
    fn restores_verified_session_after_reopen_without_cookie() {
        // 模拟进程重启：重新打开数据库后仍能读到验证记录与加密令牌，且只保留最近一次验证。
        let dir = std::env::temp_dir().join(format!("subgate-star-{}", random_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("subgate.db").to_string_lossy().to_string();
        let now = now_ms();
        let session_id = {
            let db = std::sync::Arc::new(crate::db::GuardDatabase::open(&path).unwrap());
            let store = StarGateStore::new(db);
            let old_id = store.insert_session(
                StarSessionView {
                    login: "someone".into(),
                    avatar_url: String::new(),
                    starred: false,
                    owner_exempt: false,
                    verified_at: now,
                    expires_at: None,
                },
                "gh-token-old".into(),
            );
            let current = store.insert_session(
                StarSessionView {
                    login: "geekMus".into(),
                    avatar_url: String::new(),
                    starred: true,
                    owner_exempt: true,
                    verified_at: now,
                    expires_at: None,
                },
                "gh-token".into(),
            );
            assert!(store.session_view(&old_id).is_none(), "旧会话应被清理");
            assert_eq!(store.stored_session_id().as_deref(), Some(current.as_str()));
            current
        };

        let db = std::sync::Arc::new(crate::db::GuardDatabase::open(&path).unwrap());
        let store = StarGateStore::new(db);
        let restored = store
            .stored_session_id()
            .expect("数据库应保留当前验证会话标识");
        assert_eq!(restored, session_id);
        let view = store.session_view(&restored).expect("重启后应恢复验证状态");
        assert_eq!(view.login, "geekMus");
        assert!(view.satisfied());
        assert_eq!(store.session_token(&restored).as_deref(), Some("gh-token"));

        // 兼容旧数据：删掉恢复标识后，仍能按最近一次未过期的验证找回并重新记住。
        store
            .db
            .delete_app_setting(CURRENT_SESSION_KEY)
            .expect("clear recovery marker");
        assert!(store.stored_session_id().is_none());
        assert_eq!(store.latest_session_id().as_deref(), Some(restored.as_str()));
        store.remember_session(&restored);
        assert_eq!(store.stored_session_id().as_deref(), Some(restored.as_str()));

        store.clear_all_sessions();
        assert!(store.stored_session_id().is_none());
        assert!(store.session_view(&restored).is_none());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn permanent_session_never_expires_legacy_respects_expiry_and_reset_clears() {
        let db = std::sync::Arc::new(crate::db::GuardDatabase::open(":memory:").unwrap());
        let store = StarGateStore::new(db.clone());
        let now = now_ms();

        // 1. 新写入的验证会话持久化为 SESSION_NEVER_EXPIRES，永不过期
        let perm_id = store.insert_session(
            StarSessionView {
                login: "geekMus".into(),
                avatar_url: String::new(),
                starred: true,
                owner_exempt: true,
                verified_at: now,
                expires_at: None,
            },
            "gh-perm-token".into(),
        );
        let raw_record = db.star_session(&perm_id).unwrap().expect("record exists");
        assert_eq!(raw_record.expires_at, SESSION_NEVER_EXPIRES);
        assert!(!session_is_expired(SESSION_NEVER_EXPIRES, i64::MAX - 1));
        let perm_view = store.session_view(&perm_id).expect("permanent session active");
        assert_eq!(perm_view.expires_at, None);
        assert_eq!(store.session_token(&perm_id).as_deref(), Some("gh-perm-token"));
        assert_eq!(store.latest_session_id().as_deref(), Some(perm_id.as_str()));

        // 2. 重置验证（clear_all_sessions）后立即失效
        store.clear_all_sessions();
        assert!(store.session_view(&perm_id).is_none());
        assert!(store.session_token(&perm_id).is_none());
        assert!(store.stored_session_id().is_none());
        assert!(store.latest_session_id().is_none());

        // 3. 历史会话带过去有限 expires_at 时仍按原值判定过期
        db.upsert_star_session(
            "legacy-expired",
            "old-user",
            "",
            true,
            false,
            now - 10_000,
            now - 1_000,
            "gh-old-expired",
        )
        .unwrap();
        assert!(store.session_view("legacy-expired").is_none());
        assert!(store.session_token("legacy-expired").is_none());
        assert!(store.latest_session_id().is_none());

        // 4. 历史会话带未来有限 expires_at 时继续有效并保留原到期时间
        let future_ts = now + 60_000;
        db.upsert_star_session(
            "legacy-active",
            "old-user",
            "",
            true,
            false,
            now,
            future_ts,
            "gh-old-active",
        )
        .unwrap();
        let legacy_view = store.session_view("legacy-active").expect("future legacy session active");
        assert_eq!(legacy_view.expires_at, Some(future_ts));
        assert_eq!(store.latest_session_id().as_deref(), Some("legacy-active"));
    }

    #[test]
    fn startup_migration_upgrades_active_legacy_sessions_to_permanent_idempotently() {
        let dir = std::env::temp_dir().join(format!("subgate-star-mig-{}", random_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("subgate.db").to_string_lossy().to_string();
        let now = now_ms();
        let active_verified_at = now - 60_000;
        let active_legacy_expires = now + 365 * 24 * 60 * 60 * 1000;
        let expired_verified_at = now - 20_000;
        let expired_legacy_expires = now - 1_000;

        // 模拟旧版本落库：一条有效（有限 1 年有效期）+ 一条已过期
        {
            let db = crate::db::GuardDatabase::open(&path).unwrap();
            db.upsert_star_session(
                "legacy-active-tok",
                "geekMus",
                "https://avatars.githubusercontent.com/u/1",
                true,
                true,
                active_verified_at,
                active_legacy_expires,
                "gh-active-secret",
            )
            .unwrap();
            db.upsert_star_session(
                "legacy-expired-tok",
                "expiredUser",
                "",
                true,
                false,
                expired_verified_at,
                expired_legacy_expires,
                "gh-expired-secret",
            )
            .unwrap();
        }

        // 首次重启触发迁移，第二次重启验证幂等性
        for _ in 0..2 {
            let db = std::sync::Arc::new(crate::db::GuardDatabase::open(&path).unwrap());
            let store = StarGateStore::new(db.clone());

            // 有效历史会话升级为永久有效，其余字段保持原样
            let active_rec = db
                .star_session("legacy-active-tok")
                .unwrap()
                .expect("有效会话记录不得被删除");
            assert_eq!(active_rec.expires_at, SESSION_NEVER_EXPIRES);
            assert_eq!(active_rec.login, "geekMus");
            assert_eq!(active_rec.avatar_url, "https://avatars.githubusercontent.com/u/1");
            assert!(active_rec.starred);
            assert!(active_rec.owner_exempt);
            assert_eq!(active_rec.verified_at, active_verified_at);
            assert_eq!(active_rec.github_token, "gh-active-secret");

            let view = store
                .session_view("legacy-active-tok")
                .expect("迁移后会话应保持有效");
            assert_eq!(view.expires_at, None);
            assert_eq!(
                store.latest_session_id().as_deref(),
                Some("legacy-active-tok")
            );

            // 已过期历史会话不被复活、也不被删除，expires_at 保持原值
            let expired_rec = db
                .star_session("legacy-expired-tok")
                .unwrap()
                .expect("已过期记录不得被删除");
            assert_eq!(expired_rec.expires_at, expired_legacy_expires);
            assert_eq!(expired_rec.login, "expiredUser");
            assert!(store.session_view("legacy-expired-tok").is_none());
            assert!(store.session_token("legacy-expired-tok").is_none());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_expires_flow_after_deadline() {
        let db = std::sync::Arc::new(crate::db::GuardDatabase::open(":memory:").unwrap());
        let store = StarGateStore::new(db);
        let flow_id = store.insert_flow(Flow {
            client_id: "Iv1.abc".into(),
            device_code: "device".into(),
            interval: 5,
            expires_at: now_ms() - 1,
        });
        assert!(store.flow(&flow_id).is_none());
    }

    #[test]
    fn store_caps_active_flows_and_persists_slow_down_interval() {
        let db = std::sync::Arc::new(crate::db::GuardDatabase::open(":memory:").unwrap());
        let store = StarGateStore::new(db);
        let now = now_ms();
        let mut ids = Vec::new();
        for i in 0..(MAX_ACTIVE_FLOWS + 3) {
            ids.push(store.insert_flow(Flow {
                client_id: "Iv1.abc".into(),
                device_code: format!("device-{i}"),
                interval: 5,
                expires_at: now + 60_000 + (i as i64) * 1_000,
            }));
        }
        assert!(store.flow(&ids[0]).is_none(), "最早过期的 flow 应被淘汰");
        assert!(store.flow(&ids[1]).is_none());
        assert!(store.flow(&ids[2]).is_none());
        let latest = ids.last().unwrap();
        assert!(store.flow(latest).is_some());
        store.update_flow_interval(latest, 15);
        assert_eq!(store.flow(latest).unwrap().interval, 15);
    }

    #[test]
    fn only_401_is_treated_as_unauthorized() {
        assert!(matches!(
            map_github_http_error(401, "x"),
            GithubError::Unauthorized
        ));
        assert!(matches!(
            map_github_http_error(403, "x"),
            GithubError::Message(_)
        ));
        assert!(matches!(
            map_github_http_error(429, "x"),
            GithubError::Message(_)
        ));
        assert!(matches!(
            map_github_http_error(500, "x"),
            GithubError::Message(_)
        ));
    }
}
