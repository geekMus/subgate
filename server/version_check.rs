use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use crate::app::AppState;
use crate::db::now_ms;
use crate::self_update::OFFICIAL_IMAGE_REPO;

const REPO_URL: &str = "https://github.com/geekMus/subgate";
const IMAGE_URL: &str = "https://github.com/geekMus/subgate/pkgs/container/subgate";
const IMAGE_NAME: &str = OFFICIAL_IMAGE_REPO;
const GHCR_TOKEN_URL: &str =
    "https://ghcr.io/token?service=ghcr.io&scope=repository:geekmus/subgate:pull";
const GHCR_TAGS_URL: &str = "https://ghcr.io/v2/geekmus/subgate/tags/list?n=1000";
const GHCR_MANIFESTS_BASE_URL: &str = "https://ghcr.io/v2/geekmus/subgate/manifests";
const MANIFEST_ACCEPT_HEADER: &str = concat!(
    "application/vnd.oci.image.index.v1+json, ",
    "application/vnd.docker.distribution.manifest.list.v2+json, ",
    "application/vnd.oci.image.manifest.v1+json, ",
    "application/vnd.docker.distribution.manifest.v2+json, ",
    "application/vnd.docker.distribution.manifest.v1+prettyjws, ",
    "application/vnd.docker.distribution.manifest.v1+json"
);
const RELEASE_NOTES_MAX_CHARS: usize = 4000;
const USER_AGENT: &str = concat!("Subgate/", env!("SUBGATE_VERSION"));

#[derive(Debug, Clone, Default)]
struct ReleaseSummary {
    title: Option<String>,
    notes: Option<String>,
    url: Option<String>,
    published_at: Option<String>,
}

/// 与更新内容相关的附加字段（待更新版本数量、破坏性变更、升级来源）。
#[derive(Debug, Clone, Default)]
struct ReleaseExtras {
    pending_release_count: usize,
    has_breaking_changes: bool,
    upgraded_from: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckBasis {
    Digest,
    Tag,
    Unknown,
}

impl CheckBasis {
    fn as_str(self) -> &'static str {
        match self {
            Self::Digest => "digest",
            Self::Tag => "tag",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Default)]
struct DigestProbe {
    image_tag: Option<String>,
    local_digests: Vec<String>,
    history_digest: Option<String>,
    remote_digest: Option<String>,
    unavailable_reason: Option<String>,
}

#[derive(Debug, Clone)]
struct UpdateEvaluation {
    update_available: bool,
    check_basis: CheckBasis,
    fallback_reason: Option<String>,
    image_tag: Option<String>,
    local_digest: Option<String>,
    local_digest_source: Option<&'static str>,
    remote_digest: Option<String>,
}

pub(crate) fn parse_version_tuple(raw: &str) -> Option<[u64; 4]> {
    let trimmed = raw.trim().trim_start_matches('v');
    let core = trimmed.split(['+', '-']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    if parts.iter().any(|part| part.is_empty() || !part.chars().all(|ch| ch.is_ascii_digit())) {
        return None;
    }
    let mut values = [0u64; 4];
    for (index, part) in parts.iter().enumerate() {
        if index < 3 && part.len() != [4, 2, 2][index] {
            return None;
        }
        if index == 3 && (part.starts_with('0') || part.parse::<u64>().ok()? == 0) {
            return None;
        }
        values[index] = part.parse::<u64>().ok()?;
    }
    Some(values)
}

fn latest_release_tag(tags: &[String]) -> Option<String> {
    tags.iter()
        .filter(|tag| parse_version_tuple(tag).is_some())
        .max_by_key(|tag| parse_version_tuple(tag))
        .cloned()
}

fn is_safe_registry_tag(tag: &str) -> bool {
    let trimmed = tag.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return false;
    }
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphanumeric() || first == '_') {
        return false;
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

fn normalize_digest(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let (algo, hex) = trimmed.split_once(':')?;
    if algo.is_empty()
        || hex.is_empty()
        || !algo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'_' | b'-'))
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some(trimmed)
}

fn extract_digest_from_local_entry(entry: &str) -> Option<String> {
    let trimmed = entry.trim();
    let candidate = trimmed
        .rsplit_once('@')
        .map(|(_, digest)| digest)
        .unwrap_or(trimmed);
    normalize_digest(candidate)
}

fn local_digest_matches_remote(local_entry: &str, remote_digest: &str) -> bool {
    let local = local_entry.trim().to_ascii_lowercase();
    let remote = remote_digest.trim().to_ascii_lowercase();
    if local.is_empty() || remote.is_empty() {
        return false;
    }
    local == remote || local.ends_with(&format!("@{remote}"))
}

fn pick_primary_local_digest(
    local_digests: &[String],
    remote_digest: Option<&str>,
) -> Option<String> {
    if let Some(remote) = remote_digest
        && local_digests
            .iter()
            .any(|entry| local_digest_matches_remote(entry, remote))
    {
        return Some(remote.to_string());
    }
    if let Some(official) = local_digests.iter().find(|entry| {
        entry
            .trim()
            .to_ascii_lowercase()
            .starts_with(&format!("{OFFICIAL_IMAGE_REPO}@"))
    }) && let Some(digest) = extract_digest_from_local_entry(official)
    {
        return Some(digest);
    }
    local_digests
        .iter()
        .find_map(|entry| extract_digest_from_local_entry(entry))
}

fn format_fallback_reason(reason: &str, fell_back_to_tag: bool) -> String {
    let trimmed = reason.trim().trim_end_matches('。');
    if !fell_back_to_tag {
        return trimmed.to_string();
    }
    format!("{trimmed}，已回退版本号比较")
}

fn evaluate_version_update(
    current: &str,
    latest: Option<&str>,
    probe: &DigestProbe,
) -> UpdateEvaluation {
    let remote_digest = probe.remote_digest.as_deref().and_then(normalize_digest);
    let history_digest = probe.history_digest.as_deref().and_then(normalize_digest);

    let has_repo_digests = probe
        .local_digests
        .iter()
        .any(|entry| extract_digest_from_local_entry(entry).is_some());

    let (local_digest, local_digest_source) = if has_repo_digests {
        (
            pick_primary_local_digest(&probe.local_digests, remote_digest.as_deref()),
            Some("repo_digests"),
        )
    } else if let Some(ref hist) = history_digest {
        (Some(hist.clone()), Some("history"))
    } else {
        (None, None)
    };

    if probe.unavailable_reason.is_none()
        && let Some(ref remote) = remote_digest
    {
        let matched = match local_digest_source {
            Some("repo_digests") => probe
                .local_digests
                .iter()
                .any(|entry| local_digest_matches_remote(entry, remote)),
            Some("history") => history_digest
                .as_deref()
                .is_some_and(|entry| local_digest_matches_remote(entry, remote)),
            _ => false,
        };
        return UpdateEvaluation {
            update_available: !matched,
            check_basis: CheckBasis::Digest,
            fallback_reason: None,
            image_tag: probe.image_tag.clone(),
            local_digest,
            local_digest_source,
            remote_digest,
        };
    }

    let raw_reason = probe
        .unavailable_reason
        .clone()
        .unwrap_or_else(|| "未能获取远端镜像摘要".to_string());

    if let (Some(latest_tuple), Some(current_tuple)) = (
        latest.and_then(parse_version_tuple),
        parse_version_tuple(current),
    ) {
        return UpdateEvaluation {
            update_available: latest_tuple > current_tuple,
            check_basis: CheckBasis::Tag,
            fallback_reason: Some(format_fallback_reason(&raw_reason, true)),
            image_tag: probe.image_tag.clone(),
            local_digest,
            local_digest_source,
            remote_digest,
        };
    }

    UpdateEvaluation {
        update_available: false,
        check_basis: CheckBasis::Unknown,
        fallback_reason: Some(format_fallback_reason(&raw_reason, false)),
        image_tag: probe.image_tag.clone(),
        local_digest,
        local_digest_source,
        remote_digest,
    }
}

fn normalize_release_notes(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(crate::release_notes::clamp_note_chars(
        trimmed,
        RELEASE_NOTES_MAX_CHARS,
    ))
}

/// 仅返回与目标镜像标签严格一致的 Release；缺失时不回退到更早版本，避免说明错位。
fn find_release_for_tag<'a>(
    releases: &'a [crate::release_notes::RawGitHubRelease],
    latest: Option<&str>,
) -> Option<&'a crate::release_notes::RawGitHubRelease> {
    let tag = latest?;
    releases
        .iter()
        .find(|item| crate::release_notes::same_version(&item.version, tag))
}

/// 把缓存中的 release 转换为版本弹窗摘要：按语言裁剪并剥离安装段落。
fn release_summary_from(
    release: &crate::release_notes::RawGitHubRelease,
    lang: &str,
) -> ReleaseSummary {
    let localized = crate::release_notes::extract_lang(&release.body, lang);
    let cleaned = crate::release_notes::strip_install_section(&localized);
    ReleaseSummary {
        title: Some(release.title.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        notes: normalize_release_notes(&cleaned),
        url: Some(release.url.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        published_at: release.published_at.clone(),
    }
}

fn build_payload_with_release(
    current: &str,
    latest: Option<String>,
    error: Option<String>,
    release: Option<ReleaseSummary>,
    eval: &UpdateEvaluation,
    extras: &ReleaseExtras,
) -> Value {
    let release = release.unwrap_or_default();
    json!({
        "ok": error.is_none(),
        "current": current,
        "latest": latest,
        "updateAvailable": eval.update_available,
        "checkBasis": eval.check_basis.as_str(),
        "fallbackReason": eval.fallback_reason,
        "imageTag": eval.image_tag,
        "localDigest": eval.local_digest,
        "localDigestSource": eval.local_digest_source,
        "remoteDigest": eval.remote_digest,
        "checkedAt": now_ms(),
        "repoUrl": REPO_URL,
        "image": IMAGE_NAME,
        "imageUrl": IMAGE_URL,
        "source": "ghcr",
        "error": error,
        "commit": env!("SUBGATE_BUILD_COMMIT"),
        "branch": env!("SUBGATE_BUILD_BRANCH"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "releaseTitle": release.title,
        "releaseNotes": release.notes,
        "releaseUrl": release.url,
        "publishedAt": release.published_at,
        "pendingReleaseCount": extras.pending_release_count,
        "hasBreakingChanges": extras.has_breaking_changes,
        "upgradedFrom": extras.upgraded_from,
    })
}

#[cfg(test)]
fn build_payload(current: &str, latest: Option<String>, error: Option<String>) -> Value {
    let probe = DigestProbe {
        unavailable_reason: Some("未在容器环境中运行".into()),
        ..DigestProbe::default()
    };
    let eval = evaluate_version_update(current, latest.as_deref(), &probe);
    build_payload_with_release(current, latest, error, None, &eval, &ReleaseExtras::default())
}

async fn fetch_ghcr_token(client: &reqwest::Client) -> Result<String, String> {
    let token_response = client
        .get(GHCR_TOKEN_URL)
        .header("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|err| format!("无法连接更新服务：{}", err.without_url()))?;
    if !token_response.status().is_success() {
        return Err(format!(
            "无法获取镜像仓库凭据：HTTP {}",
            token_response.status().as_u16()
        ));
    }
    let token_json: Value = token_response
        .json()
        .await
        .map_err(|_| "镜像仓库凭据响应格式无效".to_string())?;
    token_json
        .get("token")
        .and_then(Value::as_str)
        .or_else(|| token_json.get("access_token").and_then(Value::as_str))
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "镜像仓库凭据为空".to_string())
}

async fn fetch_ghcr_tags_with_token(
    client: &reqwest::Client,
    token: &str,
) -> Result<Vec<String>, String> {
    let tags_response = client
        .get(GHCR_TAGS_URL)
        .bearer_auth(token)
        .header("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|err| format!("无法读取版本标签：{}", err.without_url()))?;
    if !tags_response.status().is_success() {
        return Err(format!(
            "无法读取版本标签：HTTP {}",
            tags_response.status().as_u16()
        ));
    }
    let payload: Value = tags_response
        .json()
        .await
        .map_err(|_| "版本标签响应格式无效".to_string())?;
    Ok(payload
        .get("tags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default())
}

async fn fetch_ghcr_manifest_digest(
    client: &reqwest::Client,
    token: &str,
    tag: &str,
) -> Result<String, String> {
    if !is_safe_registry_tag(tag) {
        return Err("镜像标签格式无效，无法查询远端摘要".to_string());
    }
    let url = format!("{GHCR_MANIFESTS_BASE_URL}/{tag}");
    let response = client
        .head(&url)
        .bearer_auth(token)
        .header("Accept", MANIFEST_ACCEPT_HEADER)
        .header("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|err| format!("无法读取远端镜像摘要：{}", err.without_url()))?;
    if !response.status().is_success() {
        return Err(format!(
            "获取远端镜像摘要失败：HTTP {}",
            response.status().as_u16()
        ));
    }
    response
        .headers()
        .get("docker-content-digest")
        .and_then(|v| v.to_str().ok())
        .and_then(normalize_digest)
        .ok_or_else(|| "远端镜像仓库未返回 Docker-Content-Digest".to_string())
}

async fn fetch_ghcr_tags(client: &reqwest::Client) -> Result<Vec<String>, String> {
    let token = fetch_ghcr_token(client).await?;
    fetch_ghcr_tags_with_token(client, &token).await
}

#[allow(dead_code)]
pub(crate) async fn fetch_latest_official_tag(state: &AppState) -> Result<String, String> {
    let http = state.http.current();
    let tags = fetch_ghcr_tags(&http).await?;
    latest_release_tag(&tags).ok_or_else(|| "镜像仓库中未找到日期版本标签".to_string())
}

pub async fn fetch_version_check(state: &AppState, lang: &str) -> Value {
    let current = env!("SUBGATE_VERSION").to_string();
    let http = state.http.current();

    let (local_probe, token_result) = tokio::join!(
        crate::self_update::inspect_local_container_image(state),
        fetch_ghcr_token(&http),
    );

    let mut probe = DigestProbe::default();
    let mut official_tag_for_head: Option<String> = None;

    match local_probe {
        Ok(info) => match info.official_tag {
            Ok(tag) => {
                probe.image_tag = Some(tag.clone());
                probe.local_digests = info.repo_digests;
                probe.history_digest = info.history_digest;
                official_tag_for_head = Some(tag);
            }
            Err(reason) => {
                probe.unavailable_reason = Some(reason.to_string());
            }
        },
        Err(reason) => {
            probe.unavailable_reason = Some(reason);
        }
    }

    let (latest, tags_err) = match token_result {
        Ok(token) => {
            if official_tag_for_head.as_deref() == Some("latest") {
                let tags_fut = fetch_ghcr_tags_with_token(&http, &token);
                let head_fut = fetch_ghcr_manifest_digest(&http, &token, "latest");
                let (tags_res, head_res) = tokio::join!(tags_fut, head_fut);
                match head_res {
                    Ok(digest) => probe.remote_digest = Some(digest),
                    Err(err) => probe.unavailable_reason = Some(err),
                }
                match tags_res {
                    Ok(tags) => match latest_release_tag(&tags) {
                        Some(tag) => (Some(tag), None),
                        None => (None, Some("镜像仓库中未找到日期版本标签".to_string())),
                    },
                    Err(err) => (None, Some(err)),
                }
            } else {
                let tags_res = fetch_ghcr_tags_with_token(&http, &token).await;
                let (latest_tag, tags_err) = match tags_res {
                    Ok(tags) => match latest_release_tag(&tags) {
                        Some(tag) => (Some(tag), None),
                        None => (None, Some("镜像仓库中未找到日期版本标签".to_string())),
                    },
                    Err(err) => (None, Some(err)),
                };
                if let Some(local_tag) = official_tag_for_head.as_deref() {
                    // For pinned date-tag deployments, compare against the resolved latest tag
                    // rather than HEADing the pinned tag itself (whose digest never changes).
                    let head_tag = latest_tag.as_deref().unwrap_or(local_tag);
                    probe.image_tag = Some(head_tag.to_string());
                    match fetch_ghcr_manifest_digest(&http, &token, head_tag).await {
                        Ok(digest) => probe.remote_digest = Some(digest),
                        Err(err) => probe.unavailable_reason = Some(err),
                    }
                }
                (latest_tag, tags_err)
            }
        }
        Err(err) => {
            if probe.unavailable_reason.is_none() {
                probe.unavailable_reason = Some(err.clone());
            }
            (None, Some(err))
        }
    };

    let eval = evaluate_version_update(&current, latest.as_deref(), &probe);

    // 复用 ReleaseNotesService 的缓存，失败只影响说明文本，绝不影响 GHCR 判定。
    let snapshot = state.release_notes.snapshot(false).await;
    let summary_release = find_release_for_tag(&snapshot.releases, latest.as_deref()).cloned();
    let release = summary_release
        .as_ref()
        .map(|item| release_summary_from(item, lang));

    let (pending_release_count, has_breaking_changes) = match (eval.update_available, latest.as_deref())
    {
        (true, Some(target)) => {
            let (items, total) = crate::release_notes::filter_releases_between(
                &snapshot.releases,
                Some(&current),
                Some(target),
                crate::release_notes::MAX_RELEASES,
            );
            let breaking = items.iter().any(|item| {
                crate::release_notes::detect_breaking_changes(&crate::release_notes::extract_lang(
                    &item.body, lang,
                ))
            });
            (total, breaking)
        }
        _ => (0, false),
    };
    let extras = ReleaseExtras {
        pending_release_count,
        has_breaking_changes,
        upgraded_from: crate::release_notes::pending_upgraded_from(&state.db, &current),
    };

    let error = match eval.check_basis {
        CheckBasis::Digest | CheckBasis::Tag => None,
        CheckBasis::Unknown => tags_err.or_else(|| eval.fallback_reason.clone()),
    };

    build_payload_with_release(&current, latest, error, release, &eval, &extras)
}

pub async fn check_version_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let lang = crate::release_notes::resolve_lang(&headers, None);
    let payload = fetch_version_check(&state, &lang).await;
    (StatusCode::OK, Json(payload)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST_A: &str =
        "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DIGEST_B: &str =
        "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn version_tuples_compare_dates_and_sequence_numbers() {
        assert_eq!(parse_version_tuple("2026.12.21"), Some([2026, 12, 21, 0]));
        assert_eq!(parse_version_tuple("v2026.12.21.5"), Some([2026, 12, 21, 5]));
        assert_eq!(parse_version_tuple("2026.12.21+dev"), Some([2026, 12, 21, 0]));
        assert_eq!(parse_version_tuple("2026.12.21.0"), None);
        assert_eq!(parse_version_tuple("main"), None);
        assert!(parse_version_tuple("2026.12.21.5") > parse_version_tuple("2026.12.21"));
        assert!(parse_version_tuple("2026.12.21") > parse_version_tuple("2026.12.20.30"));
    }

    #[test]
    fn latest_tag_ignores_non_release_labels() {
        let tags = vec![
            "main".into(),
            "latest".into(),
            "2026.12.20.30".into(),
            "2026.12.20".into(),
            "2026.12.21.1".into(),
            "2026.9.99".into(),
        ];
        assert_eq!(latest_release_tag(&tags), Some("2026.12.21.1".into()));
    }

    #[test]
    fn payload_marks_newer_release_as_update_available() {
        let newer = build_payload("2026.12.20.20", Some("2026.12.20.30".into()), None);
        assert_eq!(newer["updateAvailable"], true);
        assert_eq!(newer["checkBasis"], "tag");
        assert!(newer["fallbackReason"].as_str().unwrap().contains("回退版本号比较"));
        assert_eq!(newer["ok"], true);
        let dev_ahead = build_payload("2026.12.21+dev", Some("2026.12.20.30".into()), None);
        assert_eq!(dev_ahead["updateAvailable"], false);
        assert_eq!(dev_ahead["checkBasis"], "tag");
        assert_eq!(dev_ahead["repoUrl"], REPO_URL);
        assert_eq!(dev_ahead["commit"], env!("SUBGATE_BUILD_COMMIT"));
        assert_eq!(dev_ahead["branch"], env!("SUBGATE_BUILD_BRANCH"));
        assert_eq!(dev_ahead["os"], std::env::consts::OS);
        assert_eq!(dev_ahead["arch"], std::env::consts::ARCH);
    }

    #[test]
    fn digest_same_reports_no_update() {
        let probe = DigestProbe {
            image_tag: Some("latest".into()),
            local_digests: vec![format!("{OFFICIAL_IMAGE_REPO}@{DIGEST_A}")],
            history_digest: None,
            remote_digest: Some(DIGEST_A.into()),
            unavailable_reason: None,
        };
        let eval = evaluate_version_update("2026.12.29.7", Some("2026.12.29.8"), &probe);
        assert_eq!(eval.check_basis, CheckBasis::Digest);
        assert!(!eval.update_available);
        assert!(eval.fallback_reason.is_none());
        assert_eq!(eval.local_digest.as_deref(), Some(DIGEST_A));
        assert_eq!(eval.local_digest_source, Some("repo_digests"));
        assert_eq!(eval.remote_digest.as_deref(), Some(DIGEST_A));
    }

    #[test]
    fn digest_different_reports_update_available_even_on_same_version() {
        let probe = DigestProbe {
            image_tag: Some("2026.12.29.7".into()),
            local_digests: vec![format!("{OFFICIAL_IMAGE_REPO}@{DIGEST_A}")],
            history_digest: None,
            remote_digest: Some(DIGEST_B.into()),
            unavailable_reason: None,
        };
        let eval = evaluate_version_update("2026.12.29.7", Some("2026.12.29.7"), &probe);
        assert_eq!(eval.check_basis, CheckBasis::Digest);
        assert!(eval.update_available);
        assert!(eval.fallback_reason.is_none());
        assert_eq!(eval.local_digest.as_deref(), Some(DIGEST_A));
        assert_eq!(eval.remote_digest.as_deref(), Some(DIGEST_B));
    }

    #[test]
    fn missing_remote_digest_falls_back_with_explicit_basis_and_reason() {
        let probe = DigestProbe {
            image_tag: Some("latest".into()),
            local_digests: vec![format!("{OFFICIAL_IMAGE_REPO}@{DIGEST_A}")],
            history_digest: None,
            remote_digest: None,
            unavailable_reason: Some("远端镜像仓库未返回 Docker-Content-Digest".into()),
        };
        let eval = evaluate_version_update("2026.12.29.7", Some("2026.12.29.8"), &probe);
        assert_eq!(eval.check_basis, CheckBasis::Tag);
        assert!(eval.update_available);
        assert!(
            eval.fallback_reason
                .as_deref()
                .unwrap()
                .contains("Docker-Content-Digest")
        );

        let unknown = evaluate_version_update("2026.12.29.7", None, &probe);
        assert_eq!(unknown.check_basis, CheckBasis::Unknown);
        assert!(!unknown.update_available);
        assert!(unknown.fallback_reason.is_some());
    }

    #[test]
    fn empty_local_digests_uses_history_digest_compensation() {
        let probe = DigestProbe {
            image_tag: Some("latest".into()),
            local_digests: Vec::new(),
            history_digest: Some(DIGEST_A.into()),
            remote_digest: Some(DIGEST_A.into()),
            unavailable_reason: None,
        };
        let eval = evaluate_version_update("2026.12.29.7", Some("2026.12.29.7"), &probe);
        assert_eq!(eval.check_basis, CheckBasis::Digest);
        assert!(!eval.update_available);
        assert_eq!(eval.local_digest.as_deref(), Some(DIGEST_A));
        assert_eq!(eval.local_digest_source, Some("history"));
    }

    #[test]
    fn non_official_image_channel_falls_back_to_tag_comparison() {
        let err = crate::self_update::validate_official_image("custom.registry/my/subgate:latest")
            .unwrap_err();
        let probe = DigestProbe {
            image_tag: None,
            local_digests: Vec::new(),
            history_digest: None,
            remote_digest: None,
            unavailable_reason: Some(err.to_string()),
        };
        let eval = evaluate_version_update("2026.12.29.7", Some("2026.12.29.8"), &probe);
        assert_eq!(eval.check_basis, CheckBasis::Tag);
        assert!(eval.update_available);
        assert!(eval.fallback_reason.as_deref().unwrap().contains("官方镜像"));
    }

    #[test]
    fn history_digest_matches_only_committed_current_container_or_image() {
        let mut status = crate::self_update::SelfUpdateStatus::idle();
        status.phase = "committed".into();
        status.target_digest = Some(DIGEST_A.into());
        status.target_image_id = Some("sha256:img1".into());
        status.new_container_id = Some("cid1".into());

        assert_eq!(
            crate::self_update::extract_matching_history_digest(&status, "cid_other", "sha256:img1")
                .as_deref(),
            Some(DIGEST_A)
        );
        assert_eq!(
            crate::self_update::extract_matching_history_digest(&status, "cid1", "sha256:img_other")
                .as_deref(),
            Some(DIGEST_A)
        );
        assert_eq!(
            crate::self_update::extract_matching_history_digest(&status, "cid_other", "sha256:img_other"),
            None
        );

        status.phase = "rolled_back".into();
        assert_eq!(
            crate::self_update::extract_matching_history_digest(&status, "cid1", "sha256:img1"),
            None
        );
    }

    #[test]
    fn registry_tag_and_digest_validation_rejects_unsafe_inputs() {
        assert!(is_safe_registry_tag("latest"));
        assert!(is_safe_registry_tag("2026.12.29.7"));
        assert!(!is_safe_registry_tag(""));
        assert!(!is_safe_registry_tag("../latest"));
        assert!(!is_safe_registry_tag("latest?foo=bar"));
        assert!(!is_safe_registry_tag("latest@sha256:1234"));
        assert_eq!(normalize_digest("SHA256:ABCDEF12"), Some("sha256:abcdef12".into()));
        assert_eq!(normalize_digest("not-a-digest"), None);
    }

    #[test]
    fn release_notes_normalize_and_truncate() {
        assert_eq!(normalize_release_notes("   \n  "), None);
        assert_eq!(
            normalize_release_notes("  - fix: one  ").as_deref(),
            Some("- fix: one")
        );
        let long = "a".repeat(RELEASE_NOTES_MAX_CHARS + 50);
        let truncated = normalize_release_notes(&long).unwrap();
        assert!(truncated.ends_with('…'));
        assert_eq!(truncated.chars().count(), RELEASE_NOTES_MAX_CHARS + 1);
    }

    #[test]
    fn release_summary_strips_install_section_and_keeps_safe_fields() {
        let release = crate::release_notes::RawGitHubRelease {
            version: "2026.12.26".into(),
            title: "2026.12.26".into(),
            body: "### Highlights\n- Improved Star verification\n\n### 镜像与安装\n- 镜像：`x`".into(),
            url: "https://github.com/geekMus/subgate/releases/tag/2026.12.26".into(),
            published_at: Some("2026-12-26T00:00:00Z".into()),
        };
        let summary = release_summary_from(&release, "zh");
        assert_eq!(summary.title.as_deref(), Some("2026.12.26"));
        let notes = summary.notes.unwrap();
        assert!(notes.contains("Improved Star verification"));
        assert!(!notes.contains("镜像与安装"));
        assert_eq!(
            summary.url.as_deref(),
            Some("https://github.com/geekMus/subgate/releases/tag/2026.12.26")
        );
        assert!(crate::release_notes::RawGitHubRelease::from_api(&json!({ "tag_name": "main" })).is_none());
    }

    #[test]
    fn payload_reports_pending_count_breaking_flag_and_upgrade_source() {
        let probe = DigestProbe {
            unavailable_reason: Some("未在容器环境中运行".into()),
            ..DigestProbe::default()
        };
        let eval = evaluate_version_update("2026.12.30", Some("2026.12.31"), &probe);
        let extras = ReleaseExtras {
            pending_release_count: 2,
            has_breaking_changes: true,
            upgraded_from: Some("2026.12.29".into()),
        };
        let payload = build_payload_with_release(
            "2026.12.30",
            Some("2026.12.31".into()),
            None,
            None,
            &eval,
            &extras,
        );
        assert_eq!(payload["pendingReleaseCount"], 2);
        assert_eq!(payload["hasBreakingChanges"], true);
        assert_eq!(payload["upgradedFrom"], "2026.12.29");
        assert_eq!(payload["updateAvailable"], true);

        let baseline = build_payload("2026.12.30", None, None);
        assert_eq!(baseline["pendingReleaseCount"], 0);
        assert_eq!(baseline["hasBreakingChanges"], false);
        assert!(baseline["upgradedFrom"].is_null());
    }

    #[test]
    fn find_release_for_tag_requires_exact_version_match() {
        let releases = vec![crate::release_notes::RawGitHubRelease {
            version: "2026.12.30".into(),
            title: "v2026.12.30".into(),
            body: "## ✨ 新功能\n- 旧版本说明".into(),
            url: "https://github.com/geekMus/subgate/releases/tag/2026.12.30".into(),
            published_at: None,
        }];
        assert_eq!(
            find_release_for_tag(&releases, Some("2026.12.30")).map(|item| item.version.as_str()),
            Some("2026.12.30")
        );
        assert_eq!(
            find_release_for_tag(&releases, Some("v2026.12.30")).map(|item| item.version.as_str()),
            Some("2026.12.30")
        );
        assert!(find_release_for_tag(&releases, Some("2026.12.31")).is_none());
        assert!(find_release_for_tag(&releases, None).is_none());
    }
}
