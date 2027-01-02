use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::app::AppState;
use crate::db::now_ms;

const ITEM_TIMEOUT: Duration = Duration::from_secs(3);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(15);
const STORAGE_WARN_DISK_BYTES: i64 = 512 * 1024 * 1024;
const MAX_BACKENDS_TO_PROBE: usize = 5;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SelfCheckLevel {
    Ok,
    Warn,
    Fail,
    Skip,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SelfCheckItem {
    pub id: String,
    pub level: SelfCheckLevel,
    pub title: String,
    pub detail: String,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelfCheckResponse {
    pub overall: String,
    pub elapsed_ms: u64,
    pub items: Vec<SelfCheckItem>,
}

pub fn compute_overall(items: &[SelfCheckItem]) -> &'static str {
    if items.iter().any(|item| item.level == SelfCheckLevel::Fail) {
        return "fail";
    }
    if items.iter().any(|item| item.level == SelfCheckLevel::Warn) {
        return "warn";
    }
    "ok"
}

fn make_item(
    id: &str,
    level: SelfCheckLevel,
    title: &str,
    detail: impl Into<String>,
    hint: &str,
) -> SelfCheckItem {
    SelfCheckItem {
        id: id.to_string(),
        level,
        title: crate::i18n::localize(title),
        detail: crate::i18n::localize(&detail.into()),
        hint: if hint.is_empty() {
            String::new()
        } else {
            crate::i18n::localize(hint)
        },
    }
}

fn timeout_item(id: &str, title: &str) -> SelfCheckItem {
    make_item(
        id,
        SelfCheckLevel::Warn,
        title,
        "单项检测超时（超过 3 秒）",
        "请检查对应依赖服务响应速度或网络连接",
    )
}

async fn run_with_timeout<F>(id: &str, title: &str, fut: F) -> SelfCheckItem
where
    F: std::future::Future<Output = SelfCheckItem>,
{
    match tokio::time::timeout(ITEM_TIMEOUT, fut).await {
        Ok(item) => item,
        Err(_) => timeout_item(id, title),
    }
}

fn format_bytes_human(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b < 1024.0 {
        format!("{} B", bytes.max(0))
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
    }
}

fn is_valid_hex_key(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
}

enum DbCheckOutcome {
    QuickCheckError,
    QuickCheckFailed,
    MemoryOk,
    KeyOk,
    KeyInvalid,
    KeyUnreadable,
}

async fn check_db(state: AppState) -> SelfCheckItem {
    let res = tokio::task::spawn_blocking(move || {
        let quick = state.db.with_conn(|conn| {
            conn.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0))
        });
        let quick_ok = match quick {
            Ok(val) => val.eq_ignore_ascii_case("ok"),
            Err(_) => return DbCheckOutcome::QuickCheckError,
        };
        if !quick_ok {
            return DbCheckOutcome::QuickCheckFailed;
        }

        let _settings = state.get_settings();
        if state.config.db_path == ":memory:" {
            return DbCheckOutcome::MemoryOk;
        }

        let key_path = Path::new(&state.config.db_path)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.join("db.key"))
            .unwrap_or_else(|| PathBuf::from("db.key"));

        match std::fs::read_to_string(&key_path) {
            Ok(raw) if is_valid_hex_key(&raw) => DbCheckOutcome::KeyOk,
            Ok(_) => DbCheckOutcome::KeyInvalid,
            Err(_) => DbCheckOutcome::KeyUnreadable,
        }
    })
    .await;

    match res {
        Ok(DbCheckOutcome::QuickCheckError) => make_item(
            "db",
            SelfCheckLevel::Fail,
            "数据库与密钥",
            "PRAGMA quick_check 执行失败",
            "请检查数据库文件权限、磁盘空间或从备份恢复",
        ),
        Ok(DbCheckOutcome::QuickCheckFailed) => make_item(
            "db",
            SelfCheckLevel::Fail,
            "数据库与密钥",
            "数据库完整性校验未通过",
            "建议立即备份数据并执行数据库修复或恢复",
        ),
        Ok(DbCheckOutcome::MemoryOk) => make_item(
            "db",
            SelfCheckLevel::Ok,
            "数据库与密钥",
            "PRAGMA quick_check 通过，设置可读（内存数据库模式）",
            "",
        ),
        Ok(DbCheckOutcome::KeyOk) => make_item(
            "db",
            SelfCheckLevel::Ok,
            "数据库与密钥",
            "PRAGMA quick_check 通过，运行设置与 db.key 均可读",
            "",
        ),
        Ok(DbCheckOutcome::KeyInvalid) => make_item(
            "db",
            SelfCheckLevel::Fail,
            "数据库与密钥",
            "db.key 文件格式无效",
            "请检查 db.key 是否被截断或损坏，必要时从备份恢复",
        ),
        Ok(DbCheckOutcome::KeyUnreadable) => make_item(
            "db",
            SelfCheckLevel::Fail,
            "数据库与密钥",
            "无法读取 db.key 文件",
            "请检查数据目录挂载与文件读写权限，确保 db.key 存在",
        ),
        Err(_) => make_item(
            "db",
            SelfCheckLevel::Fail,
            "数据库与密钥",
            "数据库自检任务异常中断",
            "请检查服务运行日志",
        ),
    }
}

async fn check_storage(state: AppState) -> SelfCheckItem {
    let res = tokio::task::spawn_blocking(move || crate::admin::build_storage_overview(&state)).await;
    let overview = match res {
        Ok(Ok(overview)) => overview,
        _ => {
            return make_item(
                "storage",
                SelfCheckLevel::Fail,
                "存储与日志容量",
                "无法读取存储概览统计",
                "请检查数据库可用性与磁盘状态",
            );
        }
    };

    let size_text = format_bytes_human(overview.disk_bytes);
    let total_logs = overview.log_storage.total_logs;
    let expired = overview.log_storage.expired_logs;
    let over_limit = overview.log_storage.over_limit_logs;
    let max_rows = overview.log_storage.max_rows;

    let near_row_cap = max_rows > 0 && total_logs >= max_rows * 9 / 10;
    let large_db = overview.disk_bytes >= STORAGE_WARN_DISK_BYTES;

    if large_db || expired > 0 || over_limit > 0 || near_row_cap {
        let mut reasons = Vec::new();
        if large_db {
            reasons.push("数据库体积超过 512 MB");
        }
        if expired > 0 || over_limit > 0 {
            reasons.push("存在待清理的过期或超限日志");
        } else if near_row_cap {
            reasons.push("日志行数接近上限");
        }
        let reason_text = reasons
            .into_iter()
            .map(crate::i18n::localize)
            .collect::<Vec<_>>()
            .join("；");
        return make_item(
            "storage",
            SelfCheckLevel::Warn,
            "存储与日志容量",
            format!("DB {size_text} · 日志 {total_logs} 条（{reason_text}）"),
            "建议在存储管理中清理历史日志或调低保留天数",
        );
    }

    make_item(
        "storage",
        SelfCheckLevel::Ok,
        "存储与日志容量",
        format!("DB {size_text} · 日志 {total_logs} 条"),
        "",
    )
}

async fn check_backends(state: AppState) -> SelfCheckItem {
    let all = state.pool.backends();
    let enabled: Vec<_> = all.into_iter().filter(|b| b.enabled && !b.drain).collect();
    let enabled_count = enabled.len();
    if enabled_count == 0 {
        return make_item(
            "backends",
            SelfCheckLevel::Fail,
            "后端池健康",
            "未启用任何可用后端",
            "请前往后端池添加或启用至少一个转换后端",
        );
    }

    let sample: Vec<_> = enabled.into_iter().take(MAX_BACKENDS_TO_PROBE).collect();
    let probed_count = sample.len();
    let http = state.http.current();

    let mut handles = Vec::with_capacity(probed_count);
    for backend in sample {
        let client = http.clone();
        handles.push(tokio::spawn(async move {
            matches!(
                tokio::time::timeout(
                    ITEM_TIMEOUT,
                    crate::upstream::probe_backend(&client, &backend)
                )
                .await,
                Ok(Ok(_))
            )
        }));
    }

    let mut healthy = 0usize;
    for handle in handles {
        if let Ok(true) = handle.await {
            healthy += 1;
        }
    }

    if healthy == 0 {
        make_item(
            "backends",
            SelfCheckLevel::Fail,
            "后端池健康",
            format!("已启用 {enabled_count} 个后端，探测前 {probed_count} 个均不可用"),
            "请检查转换后端服务状态、网络连通性或前往后端池执行手动探测",
        )
    } else if healthy < probed_count {
        make_item(
            "backends",
            SelfCheckLevel::Warn,
            "后端池健康",
            format!("已启用 {enabled_count} 个后端，探测 {probed_count} 个中 {healthy} 个健康"),
            "部分后端异常，建议在后端池查看失败节点并修复或降权",
        )
    } else if state.get_settings().node_mask_enabled
        && !crate::exchange::runtime_summary(&state).ready
    {
        make_item(
            "backends",
            SelfCheckLevel::Warn,
            "后端池健康",
            format!("已启用 {enabled_count} 个后端，探测 {probed_count} 个健康，但当前没有就绪的脱敏交换后端"),
            "请在后端池检查 Exchange 能力探测结果或确认内网回调可达",
        )
    } else {
        make_item(
            "backends",
            SelfCheckLevel::Ok,
            "后端池健康",
            format!("已启用 {enabled_count} 个后端，探测 {probed_count} 个全部健康"),
            "",
        )
    }
}

fn resolve_docker_endpoint_for_check(state: &AppState) -> Option<String> {
    if let Some(raw) = state.db.get_app_setting("converterSettings")
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Some(url) = val.get("dockerApiUrl").and_then(|v| v.as_str())
    {
        let trimmed = url.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let cfg_url = state.config.docker_api_url.trim();
    if !cfg_url.is_empty() {
        return Some(cfg_url.to_string());
    }
    #[cfg(unix)]
    {
        if Path::new("/var/run/docker.sock").exists() {
            return Some("unix:///var/run/docker.sock".to_string());
        }
    }
    None
}

async fn ping_docker_endpoint(endpoint: &str) -> bool {
    let trimmed = endpoint.trim().trim_end_matches('/');
    if let Some(sock_path) = trimmed.strip_prefix("unix://") {
        #[cfg(unix)]
        {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            if let Ok(mut stream) = tokio::net::UnixStream::connect(sock_path).await {
                let req = b"GET /_ping HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
                if stream.write_all(req).await.is_ok() {
                    let mut buf = [0u8; 256];
                    if let Ok(n) = stream.read(&mut buf).await {
                        let text = String::from_utf8_lossy(&buf[..n]);
                        return text.contains("200 OK") || text.contains("\r\n\r\nOK");
                    }
                }
            }
            return false;
        }
        #[cfg(not(unix))]
        {
            let _ = sock_path;
            return false;
        }
    }

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let ping_url = format!("{trimmed}/_ping");
        let client = crate::converters::direct_http();
        if let Ok(resp) = client.get(&ping_url).timeout(ITEM_TIMEOUT).send().await {
            return resp.status().is_success();
        }
    }
    false
}

async fn check_converters(state: AppState) -> SelfCheckItem {
    let instances = state.db.list_converters().unwrap_or_default();
    let total = instances.len();
    let running = instances.iter().filter(|i| i.status == "running").count();

    let Some(endpoint) = resolve_docker_endpoint_for_check(&state) else {
        return make_item(
            "converters",
            SelfCheckLevel::Warn,
            "托管转换器",
            "未配置或未检测到 Docker 守护进程（不影响核心订阅转换功能）",
            "如需使用托管转换器或容器一键更新，请挂载 /var/run/docker.sock 或在转换器设置中配置 Docker API 地址",
        );
    };

    let docker_ok = ping_docker_endpoint(&endpoint).await;
    if !docker_ok {
        if total == 0 {
            return make_item(
                "converters",
                SelfCheckLevel::Warn,
                "托管转换器",
                "Docker 守护进程不可达，当前无托管实例（不影响核心订阅转换功能）",
                "如需使用托管转换器或容器一键更新，请检查 Docker 服务状态或宿主机套接字挂载",
            );
        }
        return make_item(
            "converters",
            SelfCheckLevel::Warn,
            "托管转换器",
            format!("Docker 守护进程不可达，数据库记录有 {total} 个托管实例"),
            "请检查 Docker 服务状态或宿主机套接字挂载",
        );
    }

    if total == 0 {
        make_item(
            "converters",
            SelfCheckLevel::Ok,
            "托管转换器",
            "Docker 连接正常，当前无托管转换器实例",
            "",
        )
    } else if running < total {
        make_item(
            "converters",
            SelfCheckLevel::Warn,
            "托管转换器",
            format!("Docker 连接正常，运行中 {running}/{total} 个实例"),
            "存在未运行的托管转换器实例，可前往托管转换器页检查日志或启动",
        )
    } else {
        make_item(
            "converters",
            SelfCheckLevel::Ok,
            "托管转换器",
            format!("Docker 连接正常，运行中 {running}/{total} 个实例"),
            "",
        )
    }
}

async fn check_egress(state: AppState) -> SelfCheckItem {
    let settings = state.get_settings();
    let mode = settings.proxy_mode.trim().to_ascii_lowercase();
    if mode.is_empty() || mode == "none" || mode == "direct" {
        return make_item(
            "egress",
            SelfCheckLevel::Skip,
            "出站代理",
            "当前未配置出站代理（直连模式），已跳过",
            "",
        );
    }

    let plan = match crate::net_proxy::ResolvedProxy::from_settings(&settings) {
        Ok(Some(plan)) => plan,
        Ok(None) => {
            return make_item(
                "egress",
                SelfCheckLevel::Skip,
                "出站代理",
                "当前未检测到生效的出站代理，已跳过",
                "",
            );
        }
        Err(_) => {
            return make_item(
                "egress",
                SelfCheckLevel::Fail,
                "出站代理",
                "出站代理配置格式无效",
                "请前往网络设置检查代理模式与代理地址配置",
            );
        }
    };

    let builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(3))
        .timeout(ITEM_TIMEOUT)
        .pool_max_idle_per_host(1);
    let client = match crate::net_proxy::apply_proxy(builder, Some(&plan)).build() {
        Ok(client) => client,
        Err(_) => {
            return make_item(
                "egress",
                SelfCheckLevel::Fail,
                "出站代理",
                "无法基于当前出站代理配置创建 HTTP 客户端",
                "请检查代理协议与端口设置",
            );
        }
    };

    let started = Instant::now();
    for (source, url) in crate::admin::PROXY_ECHO_SOURCES {
        if let Ok(resp) = client.get(url).timeout(ITEM_TIMEOUT).send().await {
            if resp.status().is_success() {
                let body = resp.text().await.unwrap_or_default();
                if crate::admin::parse_echo_ip(source, &body).is_some() {
                    let ms = started.elapsed().as_millis() as u64;
                    return make_item(
                        "egress",
                        SelfCheckLevel::Ok,
                        "出站代理",
                        format!("出站代理连通正常（{ms} ms）"),
                        "",
                    );
                }
            } else if resp.status().as_u16() == 407 {
                return make_item(
                    "egress",
                    SelfCheckLevel::Fail,
                    "出站代理",
                    "出站代理鉴权失败（HTTP 407）",
                    "请检查出站代理的用户名与密码配置",
                );
            }
        }
    }

    make_item(
        "egress",
        SelfCheckLevel::Warn,
        "出站代理",
        "出站代理连通性检测未通过",
        "请确认代理服务运行正常且可访问外部网络",
    )
}

async fn check_aggregation(state: AppState) -> SelfCheckItem {
    let res = tokio::task::spawn_blocking(move || {
        let profiles = crate::aggregation::list_profiles(&state.db)?;
        let sources = crate::aggregation::list_sources_meta(&state.db)?;
        Ok::<_, rusqlite::Error>((profiles, sources))
    })
    .await;

    let (profiles, sources) = match res {
        Ok(Ok(data)) => data,
        _ => {
            return make_item(
                "aggregation",
                SelfCheckLevel::Fail,
                "聚合订阅",
                "无法读取聚合分组与订阅源数据",
                "请检查数据库表完整性",
            );
        }
    };

    if profiles.is_empty() {
        return make_item(
            "aggregation",
            SelfCheckLevel::Skip,
            "聚合订阅",
            "尚未配置聚合分组，已跳过",
            "",
        );
    }

    let source_ids: HashSet<i64> = sources.iter().map(|s| s.id).collect();
    let enabled_profiles: Vec<_> = profiles.iter().filter(|p| p.enabled).collect();
    let enabled_count = enabled_profiles.len();
    let missing_token = enabled_profiles
        .iter()
        .filter(|p| p.token.trim().is_empty())
        .count();
    let empty_sources = enabled_profiles
        .iter()
        .filter(|p| {
            p.source_ids.is_empty() || !p.source_ids.iter().any(|id| source_ids.contains(id))
        })
        .count();

    if missing_token > 0 {
        return make_item(
            "aggregation",
            SelfCheckLevel::Fail,
            "聚合订阅",
            format!("有 {missing_token} 个启用分组缺少访问令牌"),
            "请前往聚合分组页重新生成缺失的访问令牌",
        );
    }

    if enabled_count == 0 {
        return make_item(
            "aggregation",
            SelfCheckLevel::Ok,
            "聚合订阅",
            format!("共 {total_profiles} 个分组，当前均未启用", total_profiles = profiles.len()),
            "",
        );
    }

    if empty_sources > 0 {
        return make_item(
            "aggregation",
            SelfCheckLevel::Warn,
            "聚合订阅",
            format!("已启用 {enabled_count} 个分组，其中 {empty_sources} 个未关联有效订阅源"),
            "请前往聚合分组页为对应分组绑定可用订阅源",
        );
    }

    make_item(
        "aggregation",
        SelfCheckLevel::Ok,
        "聚合订阅",
        format!("已启用 {enabled_count} 个分组，令牌与关联源配置完整"),
        "",
    )
}

async fn check_short_links(state: AppState) -> SelfCheckItem {
    let res = tokio::task::spawn_blocking(move || {
        let now = now_ms();
        let all = state.db.list_short_links("", "all", 1, 1, now)?;
        let expired = state.db.list_short_links("", "expired", 1, 1, now)?;
        Ok::<_, rusqlite::Error>((all.total, expired.total))
    })
    .await;

    let (total, expired) = match res {
        Ok(Ok(data)) => data,
        _ => {
            return make_item(
                "short_links",
                SelfCheckLevel::Fail,
                "短链服务",
                "无法读取短链数据表",
                "请检查数据库完整性",
            );
        }
    };

    if expired > 0 {
        make_item(
            "short_links",
            SelfCheckLevel::Warn,
            "短链服务",
            format!("短链表可读，共 {total} 条记录，其中 {expired} 条已过期"),
            "可在短链管理页按需清理过期短链",
        )
    } else {
        make_item(
            "short_links",
            SelfCheckLevel::Ok,
            "短链服务",
            format!("短链表可读，共 {total} 条记录，无过期短链"),
            "",
        )
    }
}

async fn check_rules(state: AppState) -> SelfCheckItem {
    let settings = state.get_settings();
    let builtins = crate::builtin_rules::all();
    let builtin_count = builtins.len();
    let builtin_complete =
        builtin_count > 0 && builtins.iter().all(|r| !r.static_config.trim().is_empty());

    if !builtin_complete {
        return make_item(
            "rules",
            SelfCheckLevel::Fail,
            "规则配置",
            "内置规则预设缺失或不完整",
            "请重新构建或部署完整发行包",
        );
    }

    let total_dynamic = settings.dynamic_rules.len();
    let published_dynamic = settings
        .dynamic_rules
        .iter()
        .filter(|r| r.status == "published")
        .count();

    let missing_sets = settings
        .dynamic_rules
        .iter()
        .filter(|r| r.status == "published")
        .flat_map(|r| r.spec.entries.iter())
        .filter(|entry| entry.enabled && entry.kind == "ruleset")
        .map(|entry| entry.value.trim().strip_prefix("ruleset:").unwrap_or(entry.value.trim()).trim())
        .filter(|id| !id.is_empty())
        .filter(|id| {
            let direct = state.db.get_rule_set(id).ok().flatten();
            if direct.is_some() {
                return false;
            }
            let canon = crate::project_rules::canonical_set_id(id);
            canon == *id || state.db.get_rule_set(canon).ok().flatten().is_none()
        })
        .count();

    if published_dynamic == 0 {
        make_item(
            "rules",
            SelfCheckLevel::Warn,
            "规则配置",
            format!("内置预设完整（{builtin_count} 项），暂无已发布的自定义规则"),
            "如需使用自定义分流规则，请在规则管理页发布规则",
        )
    } else if missing_sets > 0 {
        make_item(
            "rules",
            SelfCheckLevel::Warn,
            "规则配置",
            format!("已发布 {published_dynamic}/{total_dynamic} 条规则，但存在 {missing_sets} 处缺失的本地规则集引用"),
            "请在规则集管理中补齐对应规则集，或编辑相关分流规则移除失效引用",
        )
    } else {
        make_item(
            "rules",
            SelfCheckLevel::Ok,
            "规则配置",
            format!(
                "内置预设完整（{builtin_count} 项），已发布 {published_dynamic}/{total_dynamic} 条自定义规则"
            ),
            "",
        )
    }
}

async fn check_public_endpoint(state: AppState) -> SelfCheckItem {
    let settings = state.get_settings();
    let base = settings.public_base_url.trim();
    if base.is_empty() {
        return make_item(
            "public",
            SelfCheckLevel::Skip,
            "公网端点",
            "未配置公开访问地址，已跳过公网 /healthz 探测",
            "如需检测公网可达性，请在公开页设置中填写公开访问地址",
        );
    }

    let parsed = match url::Url::parse(base) {
        Ok(u) if matches!(u.scheme(), "http" | "https") => u,
        _ => {
            return make_item(
                "public",
                SelfCheckLevel::Warn,
                "公网端点",
                "公开访问地址格式无效",
                "请检查公开页设置中的公开访问地址是否为有效 http(s) 地址",
            );
        }
    };

    let healthz_url = format!("{}/healthz", parsed.as_str().trim_end_matches('/'));
    let client = crate::converters::direct_http();
    let started = Instant::now();
    match client.get(&healthz_url).timeout(ITEM_TIMEOUT).send().await {
        Ok(resp) if resp.status().is_success() => {
            let ms = started.elapsed().as_millis() as u64;
            make_item(
                "public",
                SelfCheckLevel::Ok,
                "公网端点",
                format!("公网 /healthz 响应正常（HTTP {status}，{ms} ms）", status = resp.status().as_u16()),
                "",
            )
        }
        Ok(resp) => make_item(
            "public",
            SelfCheckLevel::Fail,
            "公网端点",
            format!("公网 /healthz 返回异常状态（HTTP {status}）", status = resp.status().as_u16()),
            "请检查反向代理转发规则与公开监听端口状态",
        ),
        Err(_) => make_item(
            "public",
            SelfCheckLevel::Fail,
            "公网端点",
            "公网 /healthz 端点无法连通",
            "请检查域名解析、防火墙、TLS 证书或容器网络回环配置",
        ),
    }
}

pub async fn run_self_check(state: &AppState) -> SelfCheckResponse {
    let started = Instant::now();
    let all_fut = async {
        let (db, storage, backends, converters, egress, aggregation, short_links, rules, public) = tokio::join!(
            run_with_timeout("db", "数据库与密钥", check_db(state.clone())),
            run_with_timeout("storage", "存储与日志容量", check_storage(state.clone())),
            run_with_timeout("backends", "后端池健康", check_backends(state.clone())),
            run_with_timeout("converters", "托管转换器", check_converters(state.clone())),
            run_with_timeout("egress", "出站代理", check_egress(state.clone())),
            run_with_timeout("aggregation", "聚合订阅", check_aggregation(state.clone())),
            run_with_timeout("short_links", "短链服务", check_short_links(state.clone())),
            run_with_timeout("rules", "规则配置", check_rules(state.clone())),
            run_with_timeout("public", "公网端点", check_public_endpoint(state.clone())),
        );
        vec![
            db,
            storage,
            backends,
            converters,
            egress,
            aggregation,
            short_links,
            rules,
            public,
        ]
    };

    let items = match tokio::time::timeout(TOTAL_TIMEOUT, all_fut).await {
        Ok(items) => items,
        Err(_) => vec![make_item(
            "timeout",
            SelfCheckLevel::Fail,
            "整体自检",
            "自检总耗时超过 15 秒上限",
            "请检查后端池、出站代理或公网端点是否长时间阻塞",
        )],
    };

    let overall = compute_overall(&items).to_string();
    SelfCheckResponse {
        overall,
        elapsed_ms: started.elapsed().as_millis() as u64,
        items,
    }
}

pub async fn self_check_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let report = run_self_check(&state).await;
    let mut res = (StatusCode::OK, Json(report)).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(id: &str, level: SelfCheckLevel) -> SelfCheckItem {
        SelfCheckItem {
            id: id.into(),
            level,
            title: id.into(),
            detail: String::new(),
            hint: String::new(),
        }
    }

    #[test]
    fn compute_overall_aggregates_levels_correctly() {
        assert_eq!(compute_overall(&[]), "ok");
        assert_eq!(
            compute_overall(&[
                sample_item("db", SelfCheckLevel::Ok),
                sample_item("egress", SelfCheckLevel::Skip),
            ]),
            "ok"
        );
        assert_eq!(
            compute_overall(&[
                sample_item("db", SelfCheckLevel::Ok),
                sample_item("storage", SelfCheckLevel::Warn),
                sample_item("public", SelfCheckLevel::Skip),
            ]),
            "warn"
        );
        assert_eq!(
            compute_overall(&[
                sample_item("db", SelfCheckLevel::Ok),
                sample_item("storage", SelfCheckLevel::Warn),
                sample_item("backends", SelfCheckLevel::Fail),
            ]),
            "fail"
        );
        assert_eq!(
            compute_overall(&[
                sample_item("public", SelfCheckLevel::Skip),
                sample_item("db", SelfCheckLevel::Fail),
            ]),
            "fail"
        );
    }

    #[tokio::test]
    async fn self_check_endpoint_requires_admin_auth() {
        let mut cfg = crate::config::ServerConfig::from_env();
        cfg.host = "127.0.0.1".into();
        cfg.port = 0;
        cfg.admin_host = "127.0.0.1".into();
        cfg.admin_port = 0;
        cfg.admin_password = Some("secret-password".into());
        cfg.db_path = ":memory:".into();
        cfg.dev_frontend_url = None;
        cfg.dev_public_url = None;
        let state = crate::app::AppState::new(cfg).expect("init test state");

        let direct_res = self_check_handler(State(state.clone()), HeaderMap::new()).await;
        assert_eq!(direct_res.status(), StatusCode::UNAUTHORIZED);

        let app = crate::app::build_admin_router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral admin port");
        let addr = listener.local_addr().expect("local addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build test client");
        let res = client
            .post(format!("http://{addr}/api/admin/self-check"))
            .send()
            .await
            .expect("request self-check");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        server.abort();
    }
}
