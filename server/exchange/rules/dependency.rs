use std::{collections::BTreeMap, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use url::Url;

use super::{AppState, Failure, Plan, unsupported};
use crate::net_guard::{self, OutboundClient, OutboundError, OutboundPolicy, ReadLimitedError};

pub(super) const MAX_SOURCES: usize = 64;
pub(super) const MAX_LIST_BYTES: usize = 2 * 1024 * 1024;
pub(super) const MAX_TOTAL_BYTES: usize = 6 * 1024 * 1024;
const MAX_BASE_BYTES: usize = 64 * 1024;
const CONCURRENCY: usize = 6;

// 只允许匿名读取公开仓库中的静态文件。PublicOnly 本身不能保证 URL 可分享，
// 例如公开 IP 上的私有订阅、签名查询、路径口令等均不应当作规则集抓取。
pub(super) fn public_url(raw: &str, base: bool) -> Result<Url, Failure> {
    let url = net_guard::parse_and_validate_url(raw, OutboundPolicy::PublicOnly)
        .map_err(|_| unsupported())?;
    let path = url.path();
    let host_ok = match url.host_str() {
        Some("raw.githubusercontent.com") => path.matches('/').count() >= 4,
        Some("cdn.jsdelivr.net") => path.starts_with("/gh/") && path.matches('/').count() >= 4,
        _ => false,
    };
    let extension_ok = if base {
        path.ends_with(".yaml") || path.ends_with(".yml")
    } else {
        path.ends_with(".list") || path.ends_with(".txt")
    };
    if !host_ok
        || !extension_ok
        || raw.len() > 2048
        || raw != url.as_str()
        || url.scheme() != "https"
        || !raw.starts_with(&format!("https://{}/", url.host_str().unwrap_or_default()))
        || url.query().is_some()
        || url.fragment().is_some()
        || !path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_' | '@'))
    {
        return Err(unsupported());
    }
    Ok(url)
}

fn transport(error: reqwest::Error) -> Failure {
    if error.is_timeout() {
        Failure::TIMEOUT
    } else if error.is_redirect() {
        unsupported()
    } else {
        Failure::UNAVAILABLE
    }
}

pub(super) async fn download(
    client: OutboundClient,
    url: Url,
    limit: usize,
) -> Result<String, Failure> {
    client.check_resolved(&url).await.map_err(|e| match e {
        OutboundError::ResolveFailed => Failure::UNAVAILABLE,
        _ => unsupported(),
    })?;
    let response = client
        .get(&url)
        .map_err(|_| unsupported())?
        .send()
        .await
        .map_err(transport)?;
    if response.url() != &url {
        return Err(unsupported());
    }
    if response.status() != reqwest::StatusCode::OK {
        return Err(Failure::UNAVAILABLE);
    }
    let bytes = net_guard::read_response_bytes_limited(response, limit)
        .await
        .map_err(|error| match error {
            ReadLimitedError::TooLarge => Failure::LARGE,
            ReadLimitedError::Transport(error) => transport(error),
        })?;
    String::from_utf8(bytes).map_err(|_| unsupported())
}

pub(super) fn public_client(state: &AppState) -> Result<OutboundClient, Failure> {
    let client = if state.outbound.policy() == OutboundPolicy::PublicOnly {
        state.outbound.clone()
    } else {
        let proxy = crate::net_proxy::ResolvedProxy::from_settings(&state.get_settings())
            .map_err(|_| Failure::UNAVAILABLE)?;
        OutboundClient::new(OutboundPolicy::PublicOnly, proxy.as_ref())
            .map_err(|_| Failure::UNAVAILABLE)?
    };
    Ok(client)
}

pub(super) async fn fetch_base(state: &AppState, url: &Url) -> Result<String, Failure> {
    let client = public_client(state)?;
    tokio::time::timeout(
        Duration::from_secs(7),
        download(client, url.clone(), MAX_BASE_BYTES),
    )
    .await
    .map_err(|_| Failure::TIMEOUT)?
}

pub(super) async fn fetch(state: &AppState, plan: &Plan) -> Result<Vec<String>, Failure> {
    let client = public_client(state)?;
    let mut urls = plan.lists.iter().chain(&plan.base).enumerate();
    let mut documents = vec![String::new(); plan.lists.len() + usize::from(plan.base.is_some())];
    let mut total = 0;
    let mut jobs = JoinSet::new();
    loop {
        while jobs.len() < CONCURRENCY {
            let Some((index, url)) = urls.next() else {
                break;
            };
            let limit = if index < plan.lists.len() {
                MAX_LIST_BYTES
            } else {
                MAX_BASE_BYTES
            };
            let request = download(client.clone(), url.clone(), limit);
            jobs.spawn(async move {
                let text = tokio::time::timeout(Duration::from_secs(7), request)
                    .await
                    .map_err(|_| Failure::TIMEOUT)??;
                Ok::<_, Failure>((index, text))
            });
        }
        let Some(result) = jobs.join_next().await else {
            return Ok(documents);
        };
        let (index, text) = result.map_err(|_| Failure::UNAVAILABLE)??;
        total += text.len();
        if total > MAX_TOTAL_BYTES {
            return Err(Failure::LARGE);
        }
        documents[index] = text;
    }
}

// 注释可能含源地址、作者信息等；只保留生效行，未知语法由快照校验拒绝。
pub(super) fn clean_list(text: &str, clash: bool, skipped: &mut usize) -> Result<String, Failure> {
    let mut out = String::new();
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', ';']) || line.starts_with("//") {
            continue;
        }
        let line = line
            .split_once(" #")
            .map_or(line, |(rule, _)| rule.trim_end());
        // Public cross-client lists can contain URL patterns that Clash cannot
        // match. Never execute or translate them into broader domain rules.
        // Empty lists and unknown directives still fail validation.
        if clash && let Some(pattern) = line.strip_prefix("URL-REGEX,") {
            if pattern.trim().is_empty()
                || pattern.contains(',')
                || pattern.chars().any(char::is_control)
                || line.len() > crate::rule_center::MAX_INLINE_RULE_CHARS * 4
            {
                return Err(unsupported());
            }
            *skipped += 1;
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if out.len() > MAX_LIST_BYTES {
            return Err(Failure::LARGE);
        }
    }
    Ok(out)
}

// 上传的是受限标量映射而不是原始 YAML；不支持额外提供者、脚本、凭据、
// 自定义网络服务或非空路由表。重建时不能使用原始 YAML 字节。
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Base(BTreeMap<String, Setting>);

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum Setting {
    Flag(bool),
    Port(u16),
    Name(String),
    Empty([u8; 0]),
    Null(()),
}

impl Base {
    pub(super) fn parse(yaml: &str) -> Result<Self, Failure> {
        if yaml.len() > MAX_BASE_BYTES {
            return Err(Failure::LARGE);
        }
        // 禁止锚点、别名、标签和模板，不把不可信 YAML 当作通用文档展开。
        if yaml.lines().any(|line| {
            line.split('#')
                .next()
                .unwrap_or_default()
                .contains(['&', '*', '!', '{', '}'])
        }) {
            return Err(unsupported());
        }
        // serde_yaml::Value 会拒绝重复映射键；直接读入 BTreeMap 则会静默覆盖。
        let document: serde_yaml::Value = serde_yaml::from_str(yaml).map_err(|_| unsupported())?;
        serde_yaml::from_value(document).map_err(|_| unsupported())
    }

    pub(super) fn render(&self) -> Result<String, Failure> {
        use Setting::*;
        if self.0.is_empty() {
            return Err(unsupported());
        }
        for (key, value) in &self.0 {
            let valid = match (key.as_str(), value) {
                ("port" | "socks-port" | "mixed-port" | "redir-port" | "tproxy-port", Port(_)) => {
                    true
                }
                ("ipv6" | "unified-delay" | "tcp-concurrent", Flag(_)) => true,
                ("allow-lan", Flag(false)) => true,
                ("mode", Name(s)) => matches!(
                    s.to_ascii_lowercase().as_str(),
                    "rule" | "global" | "direct"
                ),
                ("log-level", Name(s)) => matches!(
                    s.as_str(),
                    "info" | "warning" | "error" | "silent" | "debug"
                ),
                (
                    "proxies" | "proxy-groups" | "rules" | "Proxy" | "Proxy Group" | "Rule",
                    Empty(_) | Null(_),
                ) => true,
                _ => false,
            };
            if !valid {
                return Err(unsupported());
            }
        }
        serde_yaml::to_string(self).map_err(|_| unsupported())
    }
}
