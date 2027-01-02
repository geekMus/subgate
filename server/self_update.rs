use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::Mutex as AsyncMutex;

use crate::app::AppState;
use crate::docker::DockerClient;

pub const OFFICIAL_IMAGE_REPO: &str = "ghcr.io/geekmus/subgate";
pub const SELF_UPDATE_STATE_FILENAME: &str = "self-update.json";
pub const SELF_UPDATE_HELPER_COMMAND: &str = "self-update-helper";
pub const HELPER_ROLE_LABEL: &str = "subgate.role";
pub const HELPER_ROLE_VALUE: &str = "self-update-helper";
const SELF_UPDATE_IMAGE_CHANNEL_LABEL: &str = "subgate.self_update.image_channel";
pub const HELPER_MAX_RETRY_COUNT: u32 = 3;
pub const HELPER_MAX_ATTEMPTS: u32 = HELPER_MAX_RETRY_COUNT + 1;

static START_LOCK: OnceLock<AsyncMutex<()>> = OnceLock::new();
static ACTIVE_BACKGROUND_RUN: OnceLock<std::sync::Mutex<Option<String>>> = OnceLock::new();

fn start_lock() -> &'static AsyncMutex<()> {
    START_LOCK.get_or_init(|| AsyncMutex::new(()))
}

fn active_background_slot() -> &'static std::sync::Mutex<Option<String>> {
    ACTIVE_BACKGROUND_RUN.get_or_init(|| std::sync::Mutex::new(None))
}

struct ActiveBackgroundGuard(String);

impl ActiveBackgroundGuard {
    fn register(run_id: String) -> Self {
        let mut slot = active_background_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *slot = Some(run_id.clone());
        Self(run_id)
    }
}

impl Drop for ActiveBackgroundGuard {
    fn drop(&mut self) {
        let mut slot = active_background_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slot.as_deref() == Some(self.0.as_str()) {
            *slot = None;
        }
    }
}

fn is_background_job_active(run_id: Option<&str>) -> bool {
    let slot = active_background_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match (slot.as_deref(), run_id) {
        (Some(active), Some(id)) => active == id,
        (Some(_), None) => true,
        _ => false,
    }
}

fn now_u64() -> u64 {
    crate::db::now_ms().max(0) as u64
}

pub fn is_terminal_phase(phase: &str) -> bool {
    matches!(phase, "idle" | "committed" | "rolled_back" | "failed")
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SelfUpdateManualCommands {
    pub compose: String,
    pub docker_run: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SelfUpdateCapability {
    pub available: bool,
    pub reason: String,
    pub mode: String,
    pub docker_connected: bool,
    pub in_container: bool,
    pub container_id: String,
    pub container_name: String,
    pub current_image: String,
    pub current_version: String,
    pub target_version: Option<String>,
    pub target_image: String,
    pub compose_project: Option<String>,
    pub multi_replica: bool,
    pub data_mounted: bool,
    pub data_writable: bool,
    pub hostname_note: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub docker_endpoint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub docker_fallback_note: String,
    pub manual_commands: SelfUpdateManualCommands,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SelfUpdateStep {
    pub at: u64,
    pub phase: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SelfUpdateStatus {
    pub phase: String,
    /// 本轮更新的唯一标识（首次写入步骤时生成），用于前端按轮次展示进度
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_image_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_container_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_container_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_container_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_db_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_container_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_container_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_container_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_running: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_exit_code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compose_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compose_project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub steps: Vec<SelfUpdateStep>,
}

impl SelfUpdateStatus {
    pub fn idle() -> Self {
        Self {
            phase: "idle".to_string(),
            run_id: None,
            started_at: None,
            updated_at: None,
            target_image: None,
            target_image_id: None,
            target_digest: None,
            old_container_id: None,
            old_container_name: None,
            backup_container_name: None,
            backup_db_path: None,
            new_container_id: None,
            helper_container_id: None,
            helper_container_name: None,
            helper_running: None,
            helper_exit_code: None,
            compose_mode: None,
            compose_project: None,
            attempts: None,
            error: None,
            steps: Vec::new(),
        }
    }

    pub fn push_step(&mut self, phase: &str, message: impl Into<String>) {
        // 每轮更新的第一个步骤负责分配 run_id，旧状态文件反序列化为 None 也能自动补齐
        if self.run_id.is_none() {
            let seed = self.started_at.unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0)
            });
            self.run_id = Some(format!("{seed}-{:x}", std::process::id()));
        }
        let now = now_u64();
        self.phase = phase.to_string();
        self.updated_at = Some(now);
        self.steps.push(SelfUpdateStep {
            at: now,
            phase: phase.to_string(),
            message: message.into(),
        });
        if self.steps.len() > 64 {
            let drain = self.steps.len() - 64;
            self.steps.drain(..drain);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProbeInput {
    pub docker_connected: bool,
    pub docker_error: String,
    pub docker_endpoint: String,
    pub docker_fallback_from: Option<String>,
    pub in_container: bool,
    pub container_id: String,
    pub container_name: String,
    pub container_hostname: String,
    pub current_image: String,
    pub current_version: String,
    pub target_version: Option<String>,
    pub labels: HashMap<String, String>,
    pub auto_remove: bool,
    pub network_mode: String,
    pub compose_service_replicas: usize,
    pub data_mounted: bool,
    pub data_writable: bool,
    pub db_outside_data_dir: bool,
}

fn loc(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        crate::i18n::localize(text)
    }
}

pub fn build_manual_commands(target_image: &str, container_name: &str) -> SelfUpdateManualCommands {
    let image = if target_image.trim().is_empty() {
        format!("{OFFICIAL_IMAGE_REPO}:latest")
    } else {
        target_image.trim().to_string()
    };
    let name = if container_name.trim().is_empty() {
        "subgate"
    } else {
        container_name.trim()
    };
    SelfUpdateManualCommands {
        compose: "docker compose pull && docker compose up -d".to_string(),
        docker_run: format!(
            "docker pull {image} && docker stop {name} && docker rm {name} && docker run -d --name {name} ..."
        ),
    }
}

fn is_hex_image_id(value: &str) -> bool {
    let trimmed = value.trim();
    let hex_part = trimmed.strip_prefix("sha256:").unwrap_or(trimmed);
    (hex_part.len() == 12 || hex_part.len() == 64)
        && hex_part.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Validates that the container uses the official GHCR repository with a mutable tag (not a digest or raw image ID).
/// Returns the normalized tag on success.
pub fn validate_official_image(image: &str) -> Result<String, &'static str> {
    let trimmed = image.trim();
    if trimmed.is_empty() {
        return Err("无法读取当前容器镜像名称，请手动更新");
    }
    if trimmed.contains('@') || is_hex_image_id(trimmed) {
        return Err("当前容器固定了镜像摘要或镜像 ID，不支持一键更新，请手动切换标签后更新");
    }
    let lower = trimmed.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix(OFFICIAL_IMAGE_REPO) else {
        return Err("仅支持官方镜像 ghcr.io/geekmus/subgate 的标签更新，自定义或第三方镜像请手动更新");
    };
    if rest.is_empty() {
        return Ok("latest".to_string());
    }
    let Some(tag_lower) = rest.strip_prefix(':') else {
        return Err("仅支持官方镜像 ghcr.io/geekmus/subgate 的标签更新，自定义或第三方镜像请手动更新");
    };
    let tag_original = &trimmed[OFFICIAL_IMAGE_REPO.len() + 1..];
    if tag_lower.is_empty() || tag_lower.contains('/') || tag_lower.contains('@') {
        return Err("当前容器镜像标签格式无效，请手动更新");
    }
    Ok(tag_original.to_string())
}

/// Validates that the container's `HostConfig.NetworkMode` is safe to recreate via one-click
/// self-update. Shared network namespaces (`container:<id>` / `service:<name>`) are rejected
/// because recreating the container cannot safely re-bind an external container/service namespace.
pub fn validate_supported_network_mode(network_mode: &str) -> Result<(), &'static str> {
    let lower = network_mode.trim().to_ascii_lowercase();
    if lower.starts_with("container:") || lower.starts_with("service:") {
        return Err(
            "当前容器使用了共享网络命名空间（container:/service:），不支持一键自更新，请手动更新",
        );
    }
    Ok(())
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Checks that `db_path` resides directly inside `data_dir` so the helper container (which mounts
/// `data_dir`) can snapshot and restore `db_path` alongside `self-update-backup-*.db`.
pub fn is_db_path_within_data_dir(db_path: &str, data_dir: &Path) -> bool {
    let trimmed = db_path.trim();
    if trimmed.is_empty() || trimmed == ":memory:" {
        return true;
    }
    let db_p = Path::new(trimmed);
    let Some(db_parent) = db_p.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return false;
    };
    let norm_data = fs::canonicalize(data_dir).unwrap_or_else(|_| normalize_lexical_path(data_dir));
    let norm_parent =
        fs::canonicalize(db_parent).unwrap_or_else(|_| normalize_lexical_path(db_parent));
    norm_parent == norm_data
}

pub fn resolve_target_image(current_image: &str, target_version: Option<&str>) -> String {
    match validate_official_image(current_image) {
        Ok(tag) => {
            if tag.eq_ignore_ascii_case("latest") {
                format!("{OFFICIAL_IMAGE_REPO}:latest")
            } else if let Some(ver) = target_version.map(str::trim).filter(|v| !v.is_empty()) {
                format!("{OFFICIAL_IMAGE_REPO}:{ver}")
            } else {
                format!("{OFFICIAL_IMAGE_REPO}:{tag}")
            }
        }
        Err(_) => format!("{OFFICIAL_IMAGE_REPO}:latest"),
    }
}

pub fn evaluate_capability(input: &ProbeInput) -> SelfUpdateCapability {
    let target_image = resolve_target_image(&input.current_image, input.target_version.as_deref());
    let manual_commands = build_manual_commands(&target_image, &input.container_name);

    let has_swarm = input.labels.contains_key("com.docker.swarm.service.id")
        || input.labels.contains_key("com.docker.swarm.task.id")
        || input.labels.contains_key("com.docker.swarm.node.id");
    let has_k8s = input.labels.contains_key("io.kubernetes.pod.name")
        || input.labels.contains_key("io.kubernetes.pod.namespace")
        || input.labels.contains_key("io.kubernetes.container.name");
    let compose_project = input
        .labels
        .get("com.docker.compose.project")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mode = if has_swarm {
        "swarm"
    } else if has_k8s {
        "k8s"
    } else if compose_project.is_some() {
        "compose"
    } else if input.in_container && !input.container_id.trim().is_empty() {
        "standalone"
    } else if input.in_container {
        "container"
    } else {
        "host"
    }
    .to_string();

    let multi_replica = compose_project.is_some() && input.compose_service_replicas > 1;

    let hostname_matches_old_id = !input.container_hostname.is_empty()
        && !input.container_id.is_empty()
        && input.container_id.starts_with(input.container_hostname.trim());
    let hostname_note = if hostname_matches_old_id {
        loc("容器主机名与旧容器 ID 一致，重建时将自动使用新容器 ID")
    } else {
        String::new()
    };

    let (available, reason) = if !input.docker_connected {
        let msg = if input.docker_error.trim().is_empty() {
            loc("未检测到可用的 Docker 连接，无法自动重建容器，请挂载 Docker socket 或手动更新")
        } else {
            loc("未检测到可用的 Docker 连接，请挂载 Docker socket 或使用下方命令手动更新")
        };
        (false, msg)
    } else if !input.in_container {
        (
            false,
            loc("当前未在容器环境中运行，请手动更新"),
        )
    } else if input.container_id.trim().is_empty() {
        (
            false,
            loc("检测到运行在容器内，但无法识别当前 Subgate 容器 ID（请检查 Docker 连接权限或容器名称），请手动更新"),
        )
    } else if has_swarm {
        (
            false,
            loc("检测到当前运行在 Docker Swarm 集群中，请使用 Swarm 服务命令滚动更新"),
        )
    } else if has_k8s {
        (
            false,
            loc("检测到当前运行在 Kubernetes 集群中，请通过部署清单或 Helm 更新"),
        )
    } else if multi_replica {
        (
            false,
            loc("检测到同 Compose 服务存在多个副本，不支持一键更新，请使用 docker compose 更新"),
        )
    } else if input.auto_remove {
        (
            false,
            loc("当前容器启用了 --rm 自动删除模式，无法安全回滚，请移除 --rm 后手动重建"),
        )
    } else if let Err(err) = validate_supported_network_mode(&input.network_mode) {
        (false, loc(err))
    } else if let Err(err) = validate_official_image(&input.current_image) {
        (false, loc(err))
    } else if !input.data_mounted {
        (
            false,
            loc("数据目录未作为独立卷或宿主机目录挂载，重建容器会导致数据丢失，已禁止一键更新"),
        )
    } else if !input.data_writable {
        (
            false,
            loc("数据目录不可写，无法保存更新状态与数据库备份，请检查目录权限"),
        )
    } else if input.db_outside_data_dir {
        (
            false,
            loc("数据库文件路径（DB_PATH）位于数据目录（DATA_DIR）之外，更新助手无法安全备份与回滚，请将数据库置于数据目录内或手动更新"),
        )
    } else if compose_project.is_some() {
        (
            true,
            loc("检测到单副本 Docker Compose 部署：一键更新会临时重建容器，建议事后同步更新 compose 文件中的镜像标签"),
        )
    } else {
        (
            true,
            loc("当前容器满足自动更新条件，支持拉取新镜像并在失败时自动回滚"),
        )
    };

    let safe_endpoint = if input.docker_endpoint.trim().is_empty() {
        String::new()
    } else {
        crate::net_proxy::redact_proxy_credentials(input.docker_endpoint.trim())
    };
    let docker_fallback_note = if input.docker_connected
        && let Some(configured) = input
            .docker_fallback_from
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let safe_configured = crate::net_proxy::redact_proxy_credentials(configured);
        loc(&format!(
            "配置的 Docker 端点（{safe_configured}）不可达，已自动回退至本地 socket（{safe_endpoint}）"
        ))
    } else {
        String::new()
    };

    SelfUpdateCapability {
        available,
        reason,
        mode,
        docker_connected: input.docker_connected,
        in_container: input.in_container,
        container_id: input.container_id.clone(),
        container_name: input.container_name.clone(),
        current_image: input.current_image.clone(),
        current_version: input.current_version.clone(),
        target_version: input.target_version.clone(),
        target_image,
        compose_project,
        multi_replica,
        data_mounted: input.data_mounted,
        data_writable: input.data_writable,
        hostname_note,
        docker_endpoint: safe_endpoint,
        docker_fallback_note,
        manual_commands,
    }
}

pub fn parse_container_id_from_cgroup(content: &str) -> Option<String> {
    for line in content.lines() {
        for token in line.split(['/', ':', '-', '.']) {
            let candidate = token.trim();
            if candidate.len() == 64 && candidate.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(candidate.to_string());
            }
        }
    }
    None
}

fn detect_in_container_env() -> bool {
    if Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists() {
        return true;
    }
    if let Ok(cgroup) = fs::read_to_string("/proc/self/cgroup")
        && (cgroup.contains("docker")
            || cgroup.contains("kubepods")
            || cgroup.contains("containerd"))
    {
        return true;
    }
    false
}

/// Extracts a 64-character container ID from `/proc/self/mountinfo`.
/// Works reliably even under cgroup v2 with `CgroupnsMode=private` (where `/proc/self/cgroup` is only `0::/`),
/// because Docker bind-mounts container metadata paths such as `/docker/containers/<64-hex>/hostname`.
pub fn parse_container_id_from_mountinfo(content: &str) -> Option<String> {
    let is_hex64 = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    for line in content.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let mount_point = fields.get(4).copied().unwrap_or_default();
        let is_container_meta_mount =
            matches!(mount_point, "/etc/hostname" | "/etc/hosts" | "/etc/resolv.conf");
        for field in &fields {
            if !field.contains('/') {
                continue;
            }
            let segments: Vec<&str> = field.split('/').collect();
            for pair in segments.windows(2) {
                if matches!(pair[0], "containers" | "sandboxes" | "docker") && is_hex64(pair[1]) {
                    return Some(pair[1].to_string());
                }
            }
            if is_container_meta_mount {
                for seg in segments {
                    if is_hex64(seg) {
                        return Some(seg.to_string());
                    }
                }
            }
        }
    }
    None
}

fn detect_self_container_candidates() -> Vec<String> {
    let mut candidates = Vec::new();
    let mut push_unique = |val: String| {
        let trimmed = val.trim();
        if !trimmed.is_empty() && !candidates.iter().any(|c| c == trimmed) {
            candidates.push(trimmed.to_string());
        }
    };
    if let Ok(mountinfo) = fs::read_to_string("/proc/self/mountinfo")
        && let Some(id) = parse_container_id_from_mountinfo(&mountinfo)
    {
        push_unique(id);
    }
    if let Ok(cgroup) = fs::read_to_string("/proc/self/cgroup")
        && let Some(id) = parse_container_id_from_cgroup(&cgroup)
    {
        push_unique(id);
    }
    if let Ok(hostname) = std::env::var("HOSTNAME") {
        push_unique(hostname);
    }
    candidates
}

/// Resolves a unique full container ID from `GET /containers/json` using candidate ID prefixes (12+ hex chars)
/// or exact container names. Returns `None` if 0 or multiple containers match.
pub fn find_self_container_id_from_list(
    containers: &[Value],
    candidates: &[String],
) -> Option<String> {
    // 1. Exact ID or unique 12+ hex prefix match
    for candidate in candidates {
        let needle = candidate.trim().to_ascii_lowercase();
        if needle.len() >= 12 && needle.bytes().all(|b| b.is_ascii_hexdigit()) {
            let matches: Vec<&str> = containers
                .iter()
                .filter_map(|c| c.get("Id").and_then(Value::as_str))
                .filter(|id| id.to_ascii_lowercase().starts_with(&needle))
                .collect();
            if matches.len() == 1 {
                return Some(matches[0].to_string());
            }
        }
    }
    // 2. Unique container name match
    for candidate in candidates {
        let needle = candidate.trim().trim_start_matches('/');
        if needle.is_empty() {
            continue;
        }
        let matches: Vec<&str> = containers
            .iter()
            .filter(|c| {
                c.get("Names")
                    .and_then(Value::as_array)
                    .is_some_and(|names| {
                        names.iter().any(|n| {
                            n.as_str()
                                .map(|s| s.trim_start_matches('/'))
                                .is_some_and(|name| name == needle)
                        })
                    })
            })
            .filter_map(|c| c.get("Id").and_then(Value::as_str))
            .collect();
        if matches.len() == 1 {
            return Some(matches[0].to_string());
        }
    }
    None
}

/// Filters running containers from `GET /containers/json` that appear to be Subgate instances
/// (preferring those mounting `data_dir`) for secondary `Config.Hostname` matching.
pub fn filter_subgate_candidate_ids(containers: &[Value], data_dir: &Path) -> Vec<String> {
    let target_dest = normalize_mount_path(&data_dir.to_string_lossy());
    let mut with_mount = Vec::new();
    let mut all_subgate = Vec::new();
    for c in containers {
        let Some(id) = c.get("Id").and_then(Value::as_str) else {
            continue;
        };
        let image = c
            .get("Image")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !image.contains("subgate") {
            continue;
        }
        all_subgate.push(id.to_string());
        let has_data_mount = c
            .get("Mounts")
            .and_then(Value::as_array)
            .is_some_and(|mounts| {
                mounts.iter().any(|m| {
                    m.get("Destination")
                        .and_then(Value::as_str)
                        .map(normalize_mount_path)
                        .is_some_and(|d| d == target_dest)
                })
            });
        if has_data_mount {
            with_mount.push(id.to_string());
        }
    }
    if !with_mount.is_empty() {
        with_mount
    } else {
        all_subgate
    }
}

/// Matches a unique inspected container whose `Config.Hostname` equals the current container's `HOSTNAME`.
/// Handles deployments (e.g. DPanel) where `Config.Hostname` differs from the container's ID prefix
/// and cgroup v2 private namespace hides the ID from `/proc/self/cgroup`.
pub fn match_self_inspect_by_hostname(inspected: &[Value], hostname: &str) -> Option<Value> {
    let target = hostname.trim();
    if target.is_empty() {
        return None;
    }
    let matches: Vec<&Value> = inspected
        .iter()
        .filter(|info| {
            info.pointer("/Config/Hostname")
                .and_then(Value::as_str)
                .map(str::trim)
                .is_some_and(|h| h == target)
        })
        .collect();
    if matches.len() == 1 {
        Some(matches[0].clone())
    } else {
        None
    }
}

fn resolve_data_dir(state: &AppState) -> PathBuf {
    if let Ok(dir) = std::env::var("DATA_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if state.config.db_path != ":memory:"
        && let Some(parent) = Path::new(&state.config.db_path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
    {
        return parent.to_path_buf();
    }
    PathBuf::from("/data")
}

fn next_temp_seq() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);
    TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed)
}

fn check_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let seq = next_temp_seq();
    let probe = dir.join(format!(
        ".subgate-write-probe-{}-{}-{seq}",
        std::process::id(),
        crate::db::now_ms()
    ));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(file) => {
            // Explicitly close handle before removing so Windows does not leak probe files on sharing violation.
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn normalize_mount_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "/" {
        "/".to_string()
    } else {
        trimmed.trim_end_matches('/').to_string()
    }
}

fn find_mount_by_destination<'a>(inspect: &'a Value, dest: &str) -> Option<&'a Value> {
    let target = normalize_mount_path(dest);
    let mounts = inspect.get("Mounts")?.as_array()?;
    mounts.iter().find(|m| {
        m.get("Destination")
            .and_then(Value::as_str)
            .map(normalize_mount_path)
            .is_some_and(|d| d == target)
    })
}

fn check_data_mounted(inspect: &Value, data_dir: &Path) -> bool {
    find_mount_by_destination(inspect, &data_dir.to_string_lossy()).is_some()
}

/// Builds ordered Docker API endpoint candidates:
/// 1. Explicitly configured endpoint (DB `converterSettings.dockerApiUrl` or `DOCKER_API_URL`)
/// 2. `DOCKER_HOST` fallback (only when it specifies a local `unix://` socket)
/// 3. Auto-detected local Docker unix socket (`/var/run/docker.sock` or `/run/docker.sock`)
pub fn build_docker_endpoint_candidates(
    configured: Option<&str>,
    docker_host_env: Option<&str>,
    detected_local: Option<&str>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push_unique = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let normalized = crate::docker::normalize_docker_endpoint(trimmed)
            .unwrap_or_else(|_| trimmed.to_string());
        if !normalized.is_empty() && !out.iter().any(|existing| existing == &normalized) {
            out.push(normalized);
        }
    };

    if let Some(primary) = configured {
        push_unique(primary);
    }
    if let Some(host_env) = docker_host_env {
        let trimmed = host_env.trim();
        if trimmed.starts_with("unix://") {
            push_unique(trimmed);
        }
    }
    if let Some(local) = detected_local {
        push_unique(local);
    }
    out
}

fn resolve_docker_endpoint_candidates(state: &AppState) -> Vec<String> {
    let configured = state
        .db
        .get_app_setting("converterSettings")
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|val| {
            val.get("dockerApiUrl")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .or_else(|| {
            let trimmed = state.config.docker_api_url.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        });
    let docker_host_env = std::env::var("DOCKER_HOST").ok();
    let detected_local = crate::docker::detected_local_docker_endpoint();
    build_docker_endpoint_candidates(
        configured.as_deref(),
        docker_host_env.as_deref(),
        detected_local.as_deref(),
    )
}

pub(crate) struct ConnectedDocker {
    pub client: DockerClient,
    pub endpoint: String,
    pub fallback_from: Option<String>,
}

async fn connect_docker_endpoints(
    candidates: &[String],
    http: &reqwest::Client,
) -> Result<ConnectedDocker, String> {
    if candidates.is_empty() {
        return DockerClient::connect("", http).await.map(|client| ConnectedDocker {
            client,
            endpoint: String::new(),
            fallback_from: None,
        });
    }
    let mut first_err = String::new();
    let mut first_redacted = String::new();
    let mut last_err = String::new();
    for (idx, candidate) in candidates.iter().enumerate() {
        match DockerClient::connect(candidate, http).await {
            Ok(client) => {
                return Ok(ConnectedDocker {
                    client,
                    endpoint: candidate.clone(),
                    fallback_from: if idx > 0 { Some(first_redacted) } else { None },
                });
            }
            Err(err) => {
                if idx == 0 {
                    first_err = err.clone();
                    first_redacted = crate::net_proxy::redact_proxy_credentials(candidate);
                }
                last_err = err;
            }
        }
    }
    if candidates.len() > 1 {
        Err(format!("{first_err}；回退本地 socket 仍失败：{last_err}"))
    } else {
        Err(first_err)
    }
}

async fn connect_docker_with_fallback(
    state: &AppState,
    http: &reqwest::Client,
) -> Result<ConnectedDocker, String> {
    let candidates = resolve_docker_endpoint_candidates(state);
    connect_docker_endpoints(&candidates, http).await
}

/// Atomic state-file write via temp file + sync_all + rename.
pub fn write_state_atomic(path: &Path, status: &SelfUpdateStatus) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|err| format!("创建状态文件目录失败：{err}"))?;
    }
    let tmp_name = format!(
        ".{}.tmp.{}.{}.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("self-update.json"),
        std::process::id(),
        crate::db::now_ms(),
        next_temp_seq()
    );
    let tmp_path = path.with_file_name(tmp_name);
    let serialized = serde_json::to_vec_pretty(status)
        .map_err(|err| format!("序列化更新状态失败：{err}"))?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .map_err(|err| format!("创建临时状态文件失败：{err}"))?;
    file.write_all(&serialized)
        .map_err(|err| format!("写入临时状态文件失败：{err}"))?;
    file.sync_all()
        .map_err(|err| format!("刷新临时状态文件失败：{err}"))?;
    drop(file);
    fs::rename(&tmp_path, path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        format!("原子替换状态文件失败：{err}")
    })
}

pub fn read_state_file(path: &Path) -> SelfUpdateStatus {
    let raw = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return SelfUpdateStatus::idle(),
        Err(err) => {
            let mut st = SelfUpdateStatus::idle();
            st.phase = "corrupted".to_string();
            st.error = Some(format!("读取更新状态文件失败：{err}"));
            return st;
        }
    };
    match serde_json::from_str::<SelfUpdateStatus>(&raw) {
        Ok(st) => st,
        Err(_) => {
            let mut st = SelfUpdateStatus::idle();
            st.phase = "corrupted".to_string();
            st.error = Some("更新状态文件损坏或无法解析，请检查容器状态与数据目录".to_string());
            st
        }
    }
}

pub fn read_self_update_status(state: &AppState) -> SelfUpdateStatus {
    let path = resolve_data_dir(state).join(SELF_UPDATE_STATE_FILENAME);
    read_state_file(&path)
}

fn is_forbidden_error(err: &str) -> bool {
    err.contains("HTTP 403") || err.contains("HTTP 401")
}

/// Converts a Docker `inspect.Mounts` entry (`bind` or `volume`) into a
/// `HostConfig.Binds` string (`"source:target"` / `"source:target:ro"` /
/// `"source:target:rw,<prop>"`). Using `HostConfig.Binds` (and removing
/// `HostConfig.Mounts`) matches `docker run -v` so external tools like DPanel
/// do not emit duplicate mount definitions on rebuild.
fn mount_entry_to_bind_spec(m: &Value) -> Option<String> {
    let mount_type = m.get("Type").and_then(Value::as_str).unwrap_or("bind");
    let target = m
        .get("Destination")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?;
    let read_only = !m.get("RW").and_then(Value::as_bool).unwrap_or(true);
    match mount_type {
        "volume" => {
            let source = m
                .get("Name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    m.get("Source")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                })?;
            if read_only {
                Some(format!("{source}:{target}:ro"))
            } else {
                Some(format!("{source}:{target}"))
            }
        }
        "bind" => {
            let source = m
                .get("Source")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())?;
            let non_default_prop = m
                .get("Propagation")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "rprivate");
            match (read_only, non_default_prop) {
                (true, Some(prop)) => Some(format!("{source}:{target}:ro,{prop}")),
                (true, None) => Some(format!("{source}:{target}:ro")),
                (false, Some(prop)) => Some(format!("{source}:{target}:rw,{prop}")),
                (false, None) => Some(format!("{source}:{target}")),
            }
        }
        _ => None,
    }
}

/// Returns true if `docker_url` embeds URL userinfo credentials (`user:pass@`).
pub fn docker_url_has_credentials(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("unix:") || trimmed.starts_with("npipe:") {
        return false;
    }
    let candidate = if let Some(rest) = trimmed.strip_prefix("tcp://") {
        format!("http://{rest}")
    } else if !trimmed.contains("://") {
        format!("http://{trimmed}")
    } else {
        trimmed.to_string()
    };
    url::Url::parse(&candidate)
        .map(|u| !u.username().is_empty() || u.password().is_some())
        .unwrap_or(false)
}

fn write_helper_docker_url_file(path: &Path, docker_url: &str) -> Result<(), String> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(path)
        .map_err(|err| format!("创建更新助手凭据临时文件失败：{err}"))?;
    file.write_all(docker_url.as_bytes())
        .map_err(|err| format!("写入更新助手凭据临时文件失败：{err}"))?;
    let _ = file.sync_all();
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Removes the short-lived helper Docker URL credential file for `started_at` if it still exists.
/// Called when a helper reaches a terminal state or is converged after an unexpected crash/OOM/SIGKILL.
pub fn cleanup_helper_docker_url_file(data_dir: &Path, started_at: Option<u64>) {
    if let Some(ts) = started_at {
        let path = data_dir.join(format!(".self-update-docker-url-{ts}"));
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
    }
}

/// Builds the Docker container creation payload for the one-shot helper container.
/// Pure function for unit testing without a live Docker daemon.
/// When `docker_url` contains embedded `user:pass@` credentials, pass `docker_url_file`
/// so credentials are never persisted in plaintext inside `Config.Env` (visible via `docker inspect`).
#[allow(clippy::too_many_arguments)]
pub fn build_helper_container_spec(
    old_inspect: &Value,
    target_image_id: &str,
    docker_url: &str,
    docker_url_file: Option<&Path>,
    data_dir: &Path,
    db_path: &str,
    state_path: &Path,
    started_at: u64,
) -> Result<Value, String> {
    let old_network_mode = old_inspect
        .pointer("/HostConfig/NetworkMode")
        .and_then(Value::as_str)
        .unwrap_or_default();
    validate_supported_network_mode(old_network_mode).map_err(str::to_string)?;

    let old_id = old_inspect
        .get("Id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let data_dir_str = normalize_mount_path(&data_dir.to_string_lossy());
    let data_bind = find_mount_by_destination(old_inspect, &data_dir_str)
        .and_then(mount_entry_to_bind_spec)
        .ok_or_else(|| "无法从当前容器挂载信息中定位数据目录，已拒绝启动更新助手".to_string())?;

    let mut binds = vec![Value::String(data_bind)];
    let pass_url_via_file = docker_url_file.is_some() || docker_url_has_credentials(docker_url);
    let mut env = vec![format!("DATA_DIR={data_dir_str}")];
    if !pass_url_via_file {
        env.push(format!("DOCKER_API_URL={docker_url}"));
    }

    let is_unix_socket = docker_url.starts_with("unix://");
    if is_unix_socket {
        let sock_path = docker_url
            .strip_prefix("unix://")
            .unwrap_or(crate::docker::DEFAULT_DOCKER_SOCKET);
        let sock_bind = find_mount_by_destination(old_inspect, sock_path)
            .and_then(mount_entry_to_bind_spec)
            .ok_or_else(|| {
                "无法从当前容器挂载信息中定位 Docker socket，请检查宿主机 socket 挂载".to_string()
            })?;
        binds.push(Value::String(sock_bind));
    }

    // Preserve TZ if present in old container
    if let Some(old_env) = old_inspect.pointer("/Config/Env").and_then(Value::as_array) {
        for item in old_env.iter().filter_map(Value::as_str) {
            if item.starts_with("TZ=") {
                env.push(item.to_string());
                break;
            }
        }
    }

    let mut cmd = vec![
        SELF_UPDATE_HELPER_COMMAND.to_string(),
        "--state".to_string(),
        state_path.to_string_lossy().into_owned(),
        "--data-dir".to_string(),
        data_dir_str,
        "--db-path".to_string(),
        db_path.to_string(),
    ];
    if let Some(url_file) = docker_url_file {
        cmd.push("--docker-url-file".to_string());
        cmd.push(url_file.to_string_lossy().into_owned());
    }

    let mut host_config = Map::new();
    host_config.insert("AutoRemove".into(), Value::Bool(false));
    host_config.insert(
        "RestartPolicy".into(),
        json!({ "Name": "on-failure", "MaximumRetryCount": HELPER_MAX_RETRY_COUNT }),
    );
    host_config.insert("Binds".into(), Value::Array(binds));

    let mut payload = Map::new();
    payload.insert("Image".into(), Value::String(target_image_id.to_string()));
    payload.insert("Cmd".into(), json!(cmd));
    payload.insert("Env".into(), json!(env));
    payload.insert(
        "Labels".into(),
        json!({
            HELPER_ROLE_LABEL: HELPER_ROLE_VALUE,
            "subgate.self_update.old_id": old_id,
            "subgate.self_update.started_at": started_at.to_string(),
        }),
    );

    // Join the target container's primary network at create time (Docker Engine < 25 rejects >1
    // endpoint in NetworkingConfig) so the helper can reach both docker-socket-proxy (when in TCP
    // mode) and the recreated container's HTTP /healthz endpoints without needing docker exec.
    let (primary_net, _) = extract_helper_networks(old_inspect);
    if let Some(net_name) = primary_net {
        if net_name == "host" {
            host_config.insert("NetworkMode".into(), Value::String(net_name));
        } else if net_name == "none" {
            if is_unix_socket {
                host_config.insert("NetworkMode".into(), Value::String(net_name));
            }
        } else {
            let mut endpoints = Map::new();
            endpoints.insert(net_name, json!({}));
            payload.insert(
                "NetworkingConfig".into(),
                json!({ "EndpointsConfig": endpoints }),
            );
        }
    }

    payload.insert("HostConfig".into(), Value::Object(host_config));
    Ok(Value::Object(payload))
}

fn pick_primary_network_name(old_inspect: &Value, available: &[String]) -> Option<String> {
    if available.is_empty() {
        return None;
    }
    let network_mode = old_inspect
        .pointer("/HostConfig/NetworkMode")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mode_target = if network_mode == "default" {
        "bridge"
    } else {
        network_mode
    };
    if let Some(matched) = available.iter().find(|n| n.as_str() == mode_target) {
        return Some(matched.clone());
    }
    let mut sorted = available.to_vec();
    sorted.sort();
    sorted.into_iter().next()
}

/// Extracts `(primary_network, extra_networks)` for the helper container in TCP/HTTP proxy mode.
pub fn extract_helper_networks(old_inspect: &Value) -> (Option<String>, Vec<String>) {
    let Some(networks) = old_inspect
        .pointer("/NetworkSettings/Networks")
        .and_then(Value::as_object)
    else {
        return (None, Vec::new());
    };
    let mut user_nets: Vec<String> = Vec::new();
    let mut special_net: Option<String> = None;
    for net_name in networks.keys() {
        if matches!(net_name.as_str(), "host" | "none") {
            if networks.len() == 1 {
                special_net = Some(net_name.clone());
            }
            continue;
        }
        user_nets.push(net_name.clone());
    }
    if let Some(special) = special_net {
        return (Some(special), Vec::new());
    }
    let primary = pick_primary_network_name(old_inspect, &user_nets);
    let mut extras: Vec<String> = user_nets
        .into_iter()
        .filter(|n| primary.as_deref() != Some(n.as_str()))
        .collect();
    extras.sort();
    (primary, extras)
}

/// Named Docker network endpoint `(network_name, endpoint_config)`.
pub type NetworkEndpoint = (String, Value);

/// Split container networks into `(primary_endpoint, extra_endpoints)` for Docker Engine < 25 compatibility.
pub type NetworkEndpointPlan = (Option<NetworkEndpoint>, Vec<NetworkEndpoint>);

/// Extracts `(primary_endpoint, extra_endpoints)` for recreating the target container.
/// Docker Engine < 25 (API < 1.44) allows at most 1 network in `POST /containers/create`
/// `NetworkingConfig.EndpointsConfig`; additional networks must be attached via
/// `POST /networks/{name}/connect` after creation.
pub fn extract_recreate_networks(old_inspect: &Value) -> NetworkEndpointPlan {
    let network_mode = old_inspect
        .pointer("/HostConfig/NetworkMode")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if matches!(network_mode, "host" | "none")
        || network_mode.starts_with("container:")
        || network_mode.starts_with("service:")
    {
        return (None, Vec::new());
    }
    let Some(networks) = old_inspect
        .pointer("/NetworkSettings/Networks")
        .and_then(Value::as_object)
    else {
        return (None, Vec::new());
    };
    let old_id = old_inspect
        .get("Id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let old_short_id = if old_id.len() >= 12 {
        &old_id[..12]
    } else {
        old_id
    };

    let mut all_entries: Vec<NetworkEndpoint> = Vec::new();
    for (net_name, net_val) in networks {
        if matches!(net_name.as_str(), "host" | "none") {
            continue;
        }
        let mut ep = Map::new();
        if let Some(aliases) = net_val.get("Aliases").and_then(Value::as_array) {
            let filtered: Vec<Value> = aliases
                .iter()
                .filter_map(Value::as_str)
                .filter(|a| !a.is_empty() && *a != old_short_id && *a != old_id)
                .map(|a| Value::String(a.to_string()))
                .collect();
            if !filtered.is_empty() {
                ep.insert("Aliases".into(), Value::Array(filtered));
            }
        }
        if let Some(ipam) = net_val.get("IPAMConfig").and_then(Value::as_object) {
            let mut ipam_out = Map::new();
            for k in ["IPv4Address", "IPv6Address", "LinkLocalIPs"] {
                if let Some(v) = ipam.get(k)
                    && !v.is_null()
                    && v.as_str().is_none_or(|s| !s.is_empty())
                {
                    ipam_out.insert(k.into(), v.clone());
                }
            }
            if !ipam_out.is_empty() {
                ep.insert("IPAMConfig".into(), Value::Object(ipam_out));
            }
        }
        all_entries.push((net_name.clone(), Value::Object(ep)));
    }
    all_entries.sort_by(|a, b| a.0.cmp(&b.0));

    let names: Vec<String> = all_entries.iter().map(|(n, _)| n.clone()).collect();
    let primary_name = pick_primary_network_name(old_inspect, &names);
    let mut primary = None;
    let mut extras = Vec::new();
    for (name, ep) in all_entries {
        if primary.is_none() && primary_name.as_deref() == Some(name.as_str()) {
            primary = Some((name, ep));
        } else {
            extras.push((name, ep));
        }
    }
    (primary, extras)
}

/// Validates that `target_image_id` is a well-formed immutable image ID (`sha256:...`).
pub fn resolve_recreate_image_ref(target_image_id: Option<&str>) -> Result<String, String> {
    let trimmed = target_image_id.map(str::trim).unwrap_or_default();
    if trimmed.is_empty() || !is_hex_image_id(trimmed) {
        return Err("更新状态缺少已校验的不可变目标镜像 ID，已中止重建".to_string());
    }
    Ok(trimmed.to_string())
}

/// Verifies that the local image referenced by `target_image` (a pullable official tag) still
/// resolves to `expected_image_id`, then returns the pullable tag for `Config.Image`.
/// This prevents TOCTOU tag drift while keeping `Config.Image` a valid tag for external tools.
pub fn verify_recreate_image_tag(
    target_image: &str,
    expected_image_id: Option<&str>,
    inspected_tag_image: &Value,
) -> Result<String, String> {
    let trimmed_target = target_image.trim();
    validate_official_image(trimmed_target).map_err(str::to_string)?;
    let expected = resolve_recreate_image_ref(expected_image_id)?;
    let actual = inspected_tag_image
        .get("Id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if actual.is_empty() || !is_hex_image_id(actual) {
        return Err("无法读取目标镜像标签对应的本地镜像 ID，已中止重建".to_string());
    }
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(
            "目标镜像标签指向的镜像 ID 与校验值不一致（标签可能已被重推），已中止重建".to_string(),
        );
    }
    Ok(trimmed_target.to_string())
}

/// Reconstructs the Docker container create payload from the old container's inspect output,
/// preserving Env, Labels, Ports, RestartPolicy, Caps/Devices, Mounts (including anonymous volumes),
/// and the primary Network endpoint (aliases/static IPs) while dropping default container-ID hostnames.
pub fn build_recreated_container_spec(
    old_inspect: &Value,
    target_image: &str,
) -> Result<Value, String> {
    let network_mode = old_inspect
        .pointer("/HostConfig/NetworkMode")
        .and_then(Value::as_str)
        .unwrap_or_default();
    validate_supported_network_mode(network_mode).map_err(str::to_string)?;

    let old_id = old_inspect
        .get("Id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let old_config = old_inspect.get("Config").and_then(Value::as_object);
    let old_host_config = old_inspect.get("HostConfig").and_then(Value::as_object);

    let mut body = Map::new();
    body.insert("Image".into(), Value::String(target_image.to_string()));

    if let Some(cfg) = old_config {
        // Preserve custom Hostname only when it is not the old container's auto-generated ID prefix.
        if let Some(hostname) = cfg.get("Hostname").and_then(Value::as_str)
            && !hostname.trim().is_empty()
            && (old_id.is_empty() || !old_id.starts_with(hostname.trim()))
        {
            body.insert("Hostname".into(), Value::String(hostname.to_string()));
        }
        for key in [
            "Domainname",
            "User",
            "AttachStdin",
            "AttachStdout",
            "AttachStderr",
            "ExposedPorts",
            "Tty",
            "OpenStdin",
            "StdinOnce",
            "Env",
            "Cmd",
            "Healthcheck",
            "Entrypoint",
            "WorkingDir",
            "StopSignal",
            "StopTimeout",
            "Volumes",
        ] {
            if let Some(val) = cfg.get(key)
                && !val.is_null()
            {
                body.insert(key.into(), val.clone());
            }
        }
        // 丢弃旧镜像的 org.opencontainers.image.* OCI 标签，让新容器继承目标镜像自身的版本/revision 标签；
        // 同时保留 com.docker.compose.*、subgate.* 与用户自定义标签。
        if let Some(labels) = cfg.get("Labels").and_then(Value::as_object) {
            let filtered: Map<String, Value> = labels
                .iter()
                .filter(|(k, _)| !k.starts_with("org.opencontainers.image."))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if !filtered.is_empty() {
                body.insert("Labels".into(), Value::Object(filtered));
            }
        }
    }

    let mut host_config = old_host_config.cloned().unwrap_or_default();
    host_config.insert("AutoRemove".into(), Value::Bool(false));

    // Keep HostConfig.Tmpfs options intact and merge any tmpfs mounts from inspect.Mounts
    // without duplicating targets already declared in HostConfig.Tmpfs.
    let mut existing_tmpfs_targets: std::collections::HashSet<String> = host_config
        .get("Tmpfs")
        .and_then(Value::as_object)
        .map(|map| map.keys().map(|k| normalize_mount_path(k)).collect())
        .unwrap_or_default();

    // Reconstruct HostConfig.Binds from inspect.Mounts (binds, named/anonymous volumes)
    // and explicitly remove HostConfig.Mounts so the recreated container is isomorphic to
    // `docker run -v` and does not trigger duplicate mount point errors in DPanel.
    if let Some(raw_mounts) = old_inspect.get("Mounts").and_then(Value::as_array) {
        let mut binds: Vec<Value> = Vec::new();
        for m in raw_mounts {
            if m.get("Type").and_then(Value::as_str) == Some("tmpfs") {
                if let Some(dest) = m.get("Destination").and_then(Value::as_str) {
                    let norm = normalize_mount_path(dest);
                    if !norm.is_empty() && existing_tmpfs_targets.insert(norm) {
                        let read_only = !m.get("RW").and_then(Value::as_bool).unwrap_or(true);
                        let opts = if read_only { "ro" } else { "" };
                        let tmpfs_map = host_config
                            .entry("Tmpfs")
                            .or_insert_with(|| Value::Object(Map::new()));
                        if let Some(obj) = tmpfs_map.as_object_mut() {
                            obj.insert(dest.to_string(), Value::String(opts.to_string()));
                        }
                    }
                }
                continue;
            }
            if let Some(bind_spec) = mount_entry_to_bind_spec(m) {
                binds.push(Value::String(bind_spec));
            }
        }
        host_config.remove("Mounts");
        host_config.remove("Binds");
        if !binds.is_empty() {
            host_config.insert("Binds".into(), Value::Array(binds));
        }
    }
    body.insert("HostConfig".into(), Value::Object(host_config));

    // Attach only the primary network at container creation time for Docker Engine < 25 compatibility.
    // Remaining networks are attached via POST /networks/{name}/connect after create_container succeeds.
    if let (Some((primary_net, primary_ep)), _) = extract_recreate_networks(old_inspect) {
        let mut endpoints = Map::new();
        endpoints.insert(primary_net, primary_ep);
        body.insert(
            "NetworkingConfig".into(),
            json!({ "EndpointsConfig": endpoints }),
        );
    }

    Ok(Value::Object(body))
}

/// Maps a bind address to ordered loopback/local probe host(s).
/// For IPv6 wildcard `::`, probe `[::1]` first (works under both `bindv6only=0` and `bindv6only=1`)
/// with `127.0.0.1` as fallback. Rejects arbitrary hostnames, link-local/metadata IPs, and
/// malformed strings by falling back to `127.0.0.1`.
pub fn health_check_hosts(bind_host: &str) -> Vec<String> {
    let trimmed = bind_host.trim().trim_matches(['[', ']']);
    if trimmed == "::" {
        return vec!["[::1]".to_string(), "127.0.0.1".to_string()];
    }
    if trimmed.is_empty()
        || trimmed == "0.0.0.0"
        || trimmed.eq_ignore_ascii_case("localhost")
    {
        return vec!["127.0.0.1".to_string()];
    }
    match trimmed.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) if !v4.is_link_local() => vec![v4.to_string()],
        Ok(std::net::IpAddr::V6(v6)) if (v6.segments()[0] & 0xffc0) != 0xfe80 => {
            vec![format!("[{v6}]")]
        }
        _ => vec!["127.0.0.1".to_string()],
    }
}

fn parse_health_port(raw: Option<&str>, default_port: u16) -> u16 {
    raw.and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|port| *port > 0)
        .unwrap_or(default_port)
}

/// Returns two candidate URL groups (public port and admin port) for dual-port `/healthz` checks.
/// A port is considered healthy as soon as any candidate URL in its group succeeds.
/// Extracts TCP port numbers declared in a container's `Config.ExposedPorts`.
pub fn extract_exposed_tcp_ports(inspect: &Value) -> std::collections::HashSet<u16> {
    let mut ports = std::collections::HashSet::new();
    if let Some(map) = inspect.pointer("/Config/ExposedPorts").and_then(Value::as_object) {
        for key in map.keys() {
            let port_str = key.split('/').next().unwrap_or(key).trim();
            if let Ok(port) = port_str.parse::<u16>()
                && port > 0
            {
                ports.insert(port);
            }
        }
    }
    ports
}

fn parse_exposed_health_port(
    raw: Option<&str>,
    exposed: &std::collections::HashSet<u16>,
    default_port: u16,
) -> u16 {
    let parsed = parse_health_port(raw, default_port);
    if exposed.contains(&parsed) {
        parsed
    } else {
        default_port
    }
}

/// Builds dual-port `/healthz` targets from container inspect, restricting `PORT`/`ADMIN_PORT`
/// to ports explicitly declared in `Config.ExposedPorts` (falling back to defaults otherwise).
pub fn build_dual_port_health_targets_for_inspect(inspect: &Value) -> Vec<Vec<String>> {
    let env = env_vec_from_inspect(inspect);
    let exposed = extract_exposed_tcp_ports(inspect);
    let mut map: HashMap<&str, &str> = HashMap::new();
    for item in &env {
        if let Some((k, v)) = item.split_once('=') {
            map.insert(k.trim(), v.trim());
        }
    }
    let pub_hosts = health_check_hosts(map.get("HOST").copied().unwrap_or("0.0.0.0"));
    let pub_port = parse_exposed_health_port(map.get("PORT").copied(), &exposed, 27100);
    let admin_hosts = health_check_hosts(map.get("ADMIN_HOST").copied().unwrap_or("0.0.0.0"));
    let admin_port = parse_exposed_health_port(map.get("ADMIN_PORT").copied(), &exposed, 27101);

    vec![
        pub_hosts
            .into_iter()
            .map(|h| format!("http://{h}:{pub_port}/healthz"))
            .collect(),
        admin_hosts
            .into_iter()
            .map(|h| format!("http://{h}:{admin_port}/healthz"))
            .collect(),
    ]
}

#[cfg(test)]
pub fn build_dual_port_health_targets(env: &[String]) -> Vec<Vec<String>> {
    let mut map: HashMap<&str, &str> = HashMap::new();
    for item in env {
        if let Some((k, v)) = item.split_once('=') {
            map.insert(k.trim(), v.trim());
        }
    }
    let pub_hosts = health_check_hosts(map.get("HOST").copied().unwrap_or("0.0.0.0"));
    let pub_port = parse_health_port(map.get("PORT").copied(), 27100);
    let admin_hosts = health_check_hosts(map.get("ADMIN_HOST").copied().unwrap_or("0.0.0.0"));
    let admin_port = parse_health_port(map.get("ADMIN_PORT").copied(), 27101);

    vec![
        pub_hosts
            .into_iter()
            .map(|h| format!("http://{h}:{pub_port}/healthz"))
            .collect(),
        admin_hosts
            .into_iter()
            .map(|h| format!("http://{h}:{admin_port}/healthz"))
            .collect(),
    ]
}

fn env_vec_from_inspect(inspect: &Value) -> Vec<String> {
    inspect
        .pointer("/Config/Env")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Restores SQLite database from backup: removes `-wal`/`-shm`/`-journal`, never touches `db.key`,
/// and keeps the backup file intact by copying to a writable temp file, syncing, closing, and renaming over `db_path`.
/// Returns an optional non-fatal sync warning so rollback is never aborted solely due to filesystem sync restrictions.
/// Validates that `backup_db_path` is a regular, non-symlink `self-update-backup-*.db` file
/// located directly inside `db_path`'s parent directory, preventing state-file path traversal
/// or accidental overwrite from unrelated files such as `db.key`.
/// Creates a consistent SQLite snapshot via `VACUUM INTO` after the old container has stopped,
/// capturing any writes committed between the initial pre-update backup and container stop.
pub fn snapshot_stopped_db(db_path: &Path, dest_backup_path: &Path) -> Result<(), String> {
    if !db_path.is_file() {
        return Err(format!("数据库文件不存在，无法生成停机快照：{}", db_path.display()));
    }
    let tmp_path = dest_backup_path.with_file_name(format!(
        ".{}.tmp.{}.{}.{}",
        dest_backup_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("self-update-backup.db"),
        std::process::id(),
        crate::db::now_ms(),
        next_temp_seq()
    ));
    let _ = fs::remove_file(&tmp_path);
    let conn = rusqlite::Connection::open(db_path)
        .map_err(|err| format!("打开已停止容器数据库失败：{err}"))?;
    let _ = conn.busy_timeout(Duration::from_secs(5));
    let tmp_str = tmp_path.to_string_lossy().into_owned();
    if let Err(err) = conn.execute("VACUUM INTO ?1", rusqlite::params![tmp_str]) {
        drop(conn);
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("停机数据库快照 VACUUM INTO 失败：{err}"));
    }
    drop(conn);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp_path, dest_backup_path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        format!("保存停机数据库快照失败：{err}")
    })?;
    Ok(())
}

pub fn validate_backup_db_path(backup_db_path: &Path, db_path: &Path) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(backup_db_path).map_err(|_| {
        format!(
            "数据库备份文件不存在，无法恢复：{}",
            backup_db_path.display()
        )
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("数据库备份路径非法（仅允许数据目录内的普通备份文件），已拒绝恢复".to_string());
    }
    let db_dir = db_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let canon_dir = fs::canonicalize(db_dir)
        .map_err(|err| format!("校验数据库目录失败：{err}"))?;
    let canon_backup = fs::canonicalize(backup_db_path)
        .map_err(|err| format!("校验数据库备份路径失败：{err}"))?;
    if canon_backup.parent() != Some(canon_dir.as_path()) {
        return Err("数据库备份路径越界，已拒绝从数据目录外部恢复".to_string());
    }
    let file_name = canon_backup
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !file_name.starts_with("self-update-backup-") || !file_name.ends_with(".db") {
        return Err("数据库备份文件名不符合规范，已拒绝恢复".to_string());
    }
    if let Ok(canon_db) = fs::canonicalize(db_path)
        && canon_backup == canon_db
    {
        return Err("数据库备份路径不能与目标数据库文件相同".to_string());
    }
    Ok(canon_backup)
}

pub fn restore_db_backup(
    backup_db_path: &Path,
    db_path: &Path,
) -> Result<Option<String>, String> {
    let validated_backup = validate_backup_db_path(backup_db_path, db_path)?;
    let db_str = db_path.to_string_lossy();
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = PathBuf::from(format!("{db_str}{suffix}"));
        if sidecar.exists() {
            fs::remove_file(&sidecar)
                .map_err(|err| format!("清理 SQLite 临时文件失败：{err}"))?;
        }
    }
    let tmp_restore = db_path.with_file_name(format!(
        ".{}.restore.{}.{}.{}",
        db_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("subgate.db"),
        std::process::id(),
        crate::db::now_ms(),
        next_temp_seq()
    ));
    let mut src = fs::File::open(&validated_backup)
        .map_err(|err| format!("复制数据库备份失败：{err}"))?;
    let mut dst = {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        opts.open(&tmp_restore)
            .map_err(|err| format!("复制数据库备份失败：{err}"))?
    };
    if let Err(err) = std::io::copy(&mut src, &mut dst) {
        drop(dst);
        let _ = fs::remove_file(&tmp_restore);
        return Err(format!("复制数据库备份失败：{err}"));
    }
    // Sync via writable handle (required by FlushFileBuffers on Windows); treat sync errors as non-fatal warning.
    let sync_warning = dst.sync_all().err().map(|err| err.to_string());
    // Close handles explicitly before rename so Windows MoveFileExW never hits sharing violations.
    drop(dst);
    drop(src);
    fs::rename(&tmp_restore, db_path).map_err(|err| {
        let _ = fs::remove_file(&tmp_restore);
        format!("恢复数据库文件失败：{err}")
    })?;
    Ok(sync_warning)
}


/// Extracts ordered container IP literals (IPv4 and bracketed IPv6) from `docker inspect`
/// for direct HTTP health probing from the helper container over the shared Docker network.
pub fn extract_container_probe_ips(container_inspect: &Value) -> Vec<String> {
    let mut ips: Vec<String> = Vec::new();
    let mut push_ip = |raw: &str, ipv6: bool| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let formatted = if ipv6 {
            format!("[{}]", trimmed.trim_matches(['[', ']']))
        } else {
            trimmed.to_string()
        };
        if !ips.contains(&formatted) {
            ips.push(formatted);
        }
    };

    if let Some(networks) = container_inspect
        .pointer("/NetworkSettings/Networks")
        .and_then(Value::as_object)
    {
        let mut names: Vec<String> = networks.keys().cloned().collect();
        names.sort();
        if let Some(primary) = pick_primary_network_name(container_inspect, &names)
            && let Some(pos) = names.iter().position(|n| n == &primary)
        {
            let p = names.remove(pos);
            names.insert(0, p);
        }
        for name in names {
            if let Some(net) = networks.get(&name) {
                if let Some(v4) = net.get("IPAddress").and_then(Value::as_str) {
                    push_ip(v4, false);
                }
                if let Some(v6) = net.get("GlobalIPv6Address").and_then(Value::as_str) {
                    push_ip(v6, true);
                }
            }
        }
    }
    if let Some(v4) = container_inspect
        .pointer("/NetworkSettings/IPAddress")
        .and_then(Value::as_str)
    {
        push_ip(v4, false);
    }
    if let Some(v6) = container_inspect
        .pointer("/NetworkSettings/GlobalIPv6Address")
        .and_then(Value::as_str)
    {
        push_ip(v6, true);
    }
    ips
}

fn rewrite_url_with_host(url: &str, host: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let port = if let Some(after_bracket) = authority.strip_prefix('[') {
        after_bracket.split_once("]:")?.1
    } else {
        authority.rsplit_once(':')?.1
    };
    Some(format!("http://{host}:{port}{path}"))
}

/// Builds direct HTTP health probe URL groups reachable from inside the helper container.
/// - `host` network mode: probes loopback URLs directly (helper shares host network).
/// - `none` network mode: returns `None` (no container network; must fall back to docker exec).
/// - bridge / user-defined network: rewrites target URLs to the container's assigned network IP(s).
pub fn build_http_health_targets_for_container(
    container_inspect: &Value,
    loopback_groups: &[Vec<String>],
) -> Option<Vec<Vec<String>>> {
    let network_mode = container_inspect
        .pointer("/HostConfig/NetworkMode")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if network_mode == "none" {
        return None;
    }
    if network_mode == "host" {
        return Some(loopback_groups.to_vec());
    }
    let ips = extract_container_probe_ips(container_inspect);
    if ips.is_empty() {
        return None;
    }
    let mut groups = Vec::with_capacity(loopback_groups.len());
    for group in loopback_groups {
        let mut urls = Vec::new();
        for base in group {
            for ip in &ips {
                if let Some(rewritten) = rewrite_url_with_host(base, ip)
                    && !urls.contains(&rewritten)
                {
                    urls.push(rewritten);
                }
            }
        }
        groups.push(urls);
    }
    Some(groups)
}

async fn probe_health_url_via_http(http: &reqwest::Client, url: &str) -> Result<(), String> {
    let resp = http
        .get(url)
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .map_err(|err| format!("HTTP 健康检查 {url} 失败：{err}"))?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("HTTP 健康检查 {url} 返回状态码 {}", resp.status()))
    }
}

async fn probe_health_url_via_exec(
    docker: &DockerClient,
    container_id: &str,
    url: &str,
) -> Result<(), String> {
    let cmd = vec![
        "wget".to_string(),
        "-qO-".to_string(),
        "-T".to_string(),
        "3".to_string(),
        url.to_string(),
    ];
    let exec_id = docker.exec_create(container_id, &cmd).await?;
    docker.exec_start(&exec_id, 8).await?;
    let exec_info = docker.exec_inspect(&exec_id).await?;
    let code = exec_info
        .get("ExitCode")
        .and_then(Value::as_i64)
        .unwrap_or(-1);
    if code == 0 {
        Ok(())
    } else {
        Err(format!("健康检查 {url} 返回退出码 {code}"))
    }
}

async fn check_container_dual_health(
    docker: &DockerClient,
    http: &reqwest::Client,
    container_id: &str,
    target_groups: &[Vec<String>],
    max_attempts: usize,
    delay: Duration,
) -> Result<(), String> {
    let mut last_err = "健康检查未通过".to_string();
    for attempt in 0..max_attempts {
        if attempt > 0 {
            tokio::time::sleep(delay).await;
        }
        let info = match docker.inspect_container(container_id).await {
            Ok(v) => v,
            Err(err) => {
                last_err = err;
                continue;
            }
        };
        let running = info
            .pointer("/State/Running")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !running {
            let status_text = info
                .pointer("/State/Status")
                .and_then(Value::as_str)
                .unwrap_or("exited");
            return Err(format!("容器未能保持运行状态（当前：{status_text}）"));
        }

        // Prefer direct HTTP health checks over the shared container network (works with EXEC=0
        // in docker-socket-proxy). Only fall back to docker exec when the container has no
        // reachable network IP (e.g., network_mode=none).
        let http_groups = build_http_health_targets_for_container(&info, target_groups);
        let mut all_ok = true;
        if let Some(groups) = http_groups {
            for candidates in &groups {
                let mut port_ok = false;
                for url in candidates {
                    match probe_health_url_via_http(http, url).await {
                        Ok(()) => {
                            port_ok = true;
                            break;
                        }
                        Err(err) => {
                            last_err = err;
                        }
                    }
                }
                if !port_ok {
                    all_ok = false;
                    break;
                }
            }
        } else {
            for candidates in target_groups {
                let mut port_ok = false;
                for url in candidates {
                    match probe_health_url_via_exec(docker, container_id, url).await {
                        Ok(()) => {
                            port_ok = true;
                            break;
                        }
                        Err(err) => {
                            last_err = err;
                        }
                    }
                }
                if !port_ok {
                    all_ok = false;
                    break;
                }
            }
        }
        if all_ok {
            return Ok(());
        }
    }
    Err(last_err)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldContainerRunningState {
    Running,
    NotRunning,
    Unknown,
}

pub fn classify_old_container_running(
    inspect_result: Result<Option<&Value>, &str>,
) -> OldContainerRunningState {
    match inspect_result {
        Ok(Some(info)) => match info.pointer("/State/Running").and_then(Value::as_bool) {
            Some(true) => OldContainerRunningState::Running,
            Some(false) => OldContainerRunningState::NotRunning,
            None => OldContainerRunningState::Unknown,
        },
        Ok(None) | Err(_) => OldContainerRunningState::Unknown,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RollbackOutcome {
    RolledBack,
    Failed(String),
}

pub fn decide_rollback_outcome(
    restore_db_ok: bool,
    rename_back_ok: bool,
    start_old_ok: bool,
    old_health_ok: bool,
) -> RollbackOutcome {
    if restore_db_ok && rename_back_ok && start_old_ok && old_health_ok {
        RollbackOutcome::RolledBack
    } else {
        let mut reasons = Vec::new();
        if !restore_db_ok {
            reasons.push("数据库备份恢复失败");
        }
        if !rename_back_ok {
            reasons.push("旧容器恢复原名失败");
        }
        if !start_old_ok {
            reasons.push("旧容器重启失败");
        }
        if !old_health_ok {
            reasons.push("旧容器健康检查未通过");
        }
        RollbackOutcome::Failed(reasons.join("；"))
    }
}

async fn perform_rollback(
    docker: &DockerClient,
    http: &reqwest::Client,
    state_path: &Path,
    db_path: &Path,
    status: &mut SelfUpdateStatus,
    original_error: &str,
    health_urls: &[Vec<String>],
) {
    status.error = Some(original_error.to_string());
    status.push_step("rolling_back", format!("更新失败，开始回滚：{original_error}"));
    let _ = write_state_atomic(state_path, status);

    let old_id = status.old_container_id.clone().unwrap_or_default();
    let old_name = status.old_container_name.clone().unwrap_or_default();

    // 1. Stop & remove new container (best-effort), including orphan container occupying old_name
    let mut had_new_container = false;
    if let Some(new_id) = status.new_container_id.clone() {
        had_new_container = true;
        let _ = docker.stop_container(&new_id).await;
        let _ = docker.remove_container(&new_id).await;
    } else if !old_name.is_empty()
        && let Ok(Some(found)) = docker.inspect_container_optional(&old_name).await
        && let Some(found_id) = found.get("Id").and_then(Value::as_str)
        && found_id != old_id
    {
        had_new_container = true;
        let _ = docker.stop_container(found_id).await;
        let _ = docker.remove_container(found_id).await;
    }

    // 3. Restore DB backup ONLY when old container is confirmed stopped AND a new container existed.
    // Never delete -wal/-shm or overwrite subgate.db while the old container may still hold SQLite open.
    let old_running_state = if old_id.is_empty() {
        OldContainerRunningState::Unknown
    } else {
        match docker.inspect_container_optional(&old_id).await {
            Ok(ref opt) => classify_old_container_running(Ok(opt.as_ref())),
            Err(ref err) => classify_old_container_running(Err(err.as_str())),
        }
    };

    let restore_db_ok = match old_running_state {
        OldContainerRunningState::Running => {
            status.push_step(
                "rolling_back",
                "旧容器仍在运行，已跳过数据库备份覆盖以避免损坏运行中数据库",
            );
            let _ = write_state_atomic(state_path, status);
            true
        }
        OldContainerRunningState::Unknown => {
            status.push_step(
                "rolling_back",
                "无法确认旧容器运行状态，已保守跳过数据库恢复以避免损坏运行中数据库",
            );
            let _ = write_state_atomic(state_path, status);
            false
        }
        OldContainerRunningState::NotRunning if !had_new_container => {
            status.push_step("rolling_back", "新容器尚未创建或启动，无需覆盖数据库");
            let _ = write_state_atomic(state_path, status);
            true
        }
        OldContainerRunningState::NotRunning => match status.backup_db_path.as_deref() {
            Some(backup) => match restore_db_backup(Path::new(backup), db_path) {
                Ok(None) => {
                    status.push_step("rolling_back", "已从备份快照恢复数据库（快照之后的写入未保留，保留备份文件与 db.key）");
                    let _ = write_state_atomic(state_path, status);
                    true
                }
                Ok(Some(warn)) => {
                    status.push_step(
                        "rolling_back",
                        format!("已从备份快照恢复数据库（快照之后的写入未保留；同步落盘提示：{warn}，保留备份文件与 db.key）"),
                    );
                    let _ = write_state_atomic(state_path, status);
                    true
                }
                Err(err) => {
                    status.push_step("rolling_back", err);
                    let _ = write_state_atomic(state_path, status);
                    false
                }
            },
            None => true,
        },
    };

    // 4. Rename backup container back to original name
    let rename_back_ok = if !old_id.is_empty() && !old_name.is_empty() {
        match docker.inspect_container_optional(&old_id).await {
            Ok(Some(info)) => {
                let current_name = info
                    .get("Name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim_start_matches('/');
                if current_name == old_name {
                    true
                } else {
                    docker.rename_container(&old_id, &old_name).await.is_ok()
                }
            }
            _ => false,
        }
    } else {
        false
    };

    // 5. Start old container
    let start_old_ok = if !old_id.is_empty() && rename_back_ok {
        docker.start_container(&old_id).await.is_ok()
    } else {
        false
    };

    // 6. Check old container dual-port health
    let old_health_ok = if start_old_ok {
        check_container_dual_health(docker, http, &old_id, health_urls, 10, Duration::from_secs(2))
            .await
            .is_ok()
    } else {
        false
    };

    match decide_rollback_outcome(restore_db_ok, rename_back_ok, start_old_ok, old_health_ok) {
        RollbackOutcome::RolledBack => {
            status.push_step("rolled_back", "已回滚并恢复旧容器正常运行");
            let _ = write_state_atomic(state_path, status);
        }
        RollbackOutcome::Failed(reason) => {
            status.error = Some(format!("{original_error}；回滚未完全恢复：{reason}"));
            status.push_step("failed", format!("回滚未完全恢复，已保留现场：{reason}"));
            let _ = write_state_atomic(state_path, status);
        }
    }
}

/// Records a helper failure while preserving Docker `on-failure` retries:
/// keeps a non-terminal phase (`inspecting`) and returns exit code `1` while attempts remain,
/// and transitions to terminal `failed` with exit code `0` once retries are exhausted or non-retryable.
pub fn record_helper_retryable_failure(
    status: &mut SelfUpdateStatus,
    attempts: u32,
    err: &str,
    step_msg: String,
    retryable: bool,
) -> i32 {
    status.error = Some(err.to_string());
    if retryable && attempts < HELPER_MAX_ATTEMPTS {
        status.push_step(
            "inspecting",
            format!("{step_msg}（第 {attempts}/{HELPER_MAX_ATTEMPTS} 次，等待自动重试）"),
        );
        1
    } else {
        status.push_step("failed", step_msg);
        0
    }
}

/// Entrypoint for `subgate self-update-helper --state ... --data-dir ... --db-path ...`.
pub async fn run_self_update_helper(args: &[String]) -> i32 {
    let mut state_path = PathBuf::from("/data").join(SELF_UPDATE_STATE_FILENAME);
    let mut db_path = PathBuf::from("/data/subgate.db");
    let mut docker_url_file: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--state" if i + 1 < args.len() => {
                state_path = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--db-path" if i + 1 < args.len() => {
                db_path = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--docker-url-file" if i + 1 < args.len() => {
                docker_url_file = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--data-dir" if i + 1 < args.len() => {
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }
    let exit_code =
        run_self_update_helper_inner(&state_path, &db_path, docker_url_file.as_deref()).await;
    // Remove short-lived credential file once helper reaches a terminal exit (code 0);
    // retain it across retryable exits (code 1) so Docker on-failure retries can still connect.
    if exit_code == 0
        && let Some(ref url_file) = docker_url_file
    {
        let _ = fs::remove_file(url_file);
    }
    exit_code
}

async fn run_self_update_helper_inner(
    state_path: &Path,
    db_path: &Path,
    docker_url_file: Option<&Path>,
) -> i32 {

    let mut status = read_state_file(state_path);
    if status.phase == "corrupted" || is_terminal_phase(&status.phase) {
        return 0;
    }

    let attempts = status.attempts.unwrap_or(0).saturating_add(1);
    status.attempts = Some(attempts);
    status.push_step("inspecting", format!("更新助手第 {attempts} 次启动，正在检查容器状态"));
    if let Err(err) = write_state_atomic(state_path, &status) {
        eprintln!("[subgate-helper] {err}");
        return 1;
    }

    let configured_docker_url = docker_url_file
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            std::env::var("DOCKER_API_URL")
                .ok()
                .filter(|v| !v.trim().is_empty())
        });
    let docker_host_env = std::env::var("DOCKER_HOST").ok();
    let detected_local = crate::docker::detected_local_docker_endpoint();
    let docker_candidates = build_docker_endpoint_candidates(
        configured_docker_url.as_deref(),
        docker_host_env.as_deref(),
        detected_local.as_deref(),
    );
    let http = crate::converters::direct_http();
    let docker = match connect_docker_endpoints(&docker_candidates, &http).await {
        Ok(connected) => connected.client,
        Err(err) => {
            let code = record_helper_retryable_failure(
                &mut status,
                attempts,
                &err,
                format!("更新助手连接 Docker 失败：{err}"),
                true,
            );
            let _ = write_state_atomic(state_path, &status);
            return code;
        }
    };

    let old_id = status.old_container_id.clone().unwrap_or_default();
    let old_name = status.old_container_name.clone().unwrap_or_default();
    let backup_name = status.backup_container_name.clone().unwrap_or_default();
    let target_image = status.target_image.clone().unwrap_or_default();

    if old_id.is_empty() || old_name.is_empty() || backup_name.is_empty() || target_image.is_empty()
    {
        status.error = Some("更新状态文件缺少必要字段，无法继续".to_string());
        status.push_step("failed", "更新状态文件缺少必要字段，已中止");
        let _ = write_state_atomic(state_path, &status);
        return 0;
    }

    // Re-validate official image channel whitelist inside helper to guard against state-file tampering.
    if let Err(err) = validate_official_image(&target_image) {
        status.error = Some(err.to_string());
        status.push_step("failed", format!("目标镜像未通过官方白名单校验，已中止：{err}"));
        let _ = write_state_atomic(state_path, &status);
        return 0;
    }

    // 1. Inspect old container (also acts as socket-proxy permission check before stopping old container)
    let old_inspect = match docker.inspect_container(&old_id).await {
        Ok(v) => v,
        Err(err) => {
            let code = record_helper_retryable_failure(
                &mut status,
                attempts,
                &err,
                format!("读取旧容器配置失败：{err}"),
                !is_forbidden_error(&err),
            );
            let _ = write_state_atomic(state_path, &status);
            return code;
        }
    };

    let expected_image_id = match resolve_recreate_image_ref(status.target_image_id.as_deref()) {
        Ok(id) => id,
        Err(err) => {
            status.error = Some(err.clone());
            status.push_step("failed", err);
            let _ = write_state_atomic(state_path, &status);
            return 0;
        }
    };

    let health_urls = build_dual_port_health_targets_for_inspect(&old_inspect);
    let mut new_spec = match build_recreated_container_spec(&old_inspect, &target_image) {
        Ok(spec) => spec,
        Err(err) => {
            status.error = Some(err.clone());
            status.push_step("failed", err);
            let _ = write_state_atomic(state_path, &status);
            return 0;
        }
    };
    // Record the verified official channel tag in a label so subsequent self-update probes
    // recognize containers created by immutable image ID while still rejecting manually pinned IDs.
    if let Some(obj) = new_spec.as_object_mut() {
        let labels_entry = obj
            .entry("Labels")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(labels_map) = labels_entry.as_object_mut() {
            labels_map.insert(
                SELF_UPDATE_IMAGE_CHANNEL_LABEL.to_string(),
                Value::String(target_image.clone()),
            );
        }
    }
    let (_, extra_networks) = extract_recreate_networks(&old_inspect);

    // 2. Stopping old container (idempotent: inspect first)
    let old_running = old_inspect
        .pointer("/State/Running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if old_running {
        status.push_step(
            "backing_up",
            "正在确认数据库备份（self-update-backup-*.db）并准备切换容器",
        );
        let _ = write_state_atomic(state_path, &status);
        status.push_step("stopping", format!("正在停止旧容器 {old_name}"));
        let _ = write_state_atomic(state_path, &status);
        if let Err(err) = docker.stop_container(&old_id).await {
            if is_forbidden_error(&err) {
                status.error = Some(format!("Docker 代理拒绝停止容器：{err}"));
                status.push_step("failed", "Docker 代理权限不足（HTTP 403），未改动旧容器");
                let _ = write_state_atomic(state_path, &status);
                return 0;
            }
            perform_rollback(&docker, &http, state_path, db_path, &mut status, &err, &health_urls).await;
            return 0;
        }
    }

    // 2.5 Refresh consistent DB snapshot after old container has stopped (idempotent on retry)
    let already_post_stop_snapshot = status
        .backup_db_path
        .as_deref()
        .is_some_and(|p| p.ends_with("-stopped.db"));
    if status.new_container_id.is_none() && !already_post_stop_snapshot && db_path.is_file() {
        let ts = status.started_at.unwrap_or_else(now_u64);
        let post_stop_backup = db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .join(format!("self-update-backup-{ts}-stopped.db"));
        match snapshot_stopped_db(db_path, &post_stop_backup) {
            Ok(()) => {
                status.backup_db_path = Some(post_stop_backup.to_string_lossy().into_owned());
                status.push_step("stopping", "已刷新旧容器停机后的数据库一致性快照");
                let _ = write_state_atomic(state_path, &status);
            }
            Err(err) => {
                status.push_step(
                    "stopping",
                    format!("停机后刷新数据库快照失败，将保留启动前备份作为回滚基准：{err}"),
                );
                let _ = write_state_atomic(state_path, &status);
            }
        }
    }

    // 3. Renaming old container to backup name (idempotent: inspect first)
    let current_old_name = docker
        .inspect_container_optional(&old_id)
        .await
        .ok()
        .flatten()
        .and_then(|v| v.get("Name").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
        .trim_start_matches('/')
        .to_string();
    if current_old_name != backup_name {
        status.push_step("renaming", format!("正在将旧容器重命名为 {backup_name}"));
        let _ = write_state_atomic(state_path, &status);
        if let Err(err) = docker.rename_container(&old_id, &backup_name).await {
            perform_rollback(&docker, &http, state_path, db_path, &mut status, &err, &health_urls).await;
            return 0;
        }
    }

    // 4. Creating new container (idempotent: reuse if already created)
    let new_id = if let Some(existing_id) = status.new_container_id.clone()
        && docker
            .inspect_container_optional(&existing_id)
            .await
            .ok()
            .flatten()
            .is_some()
    {
        existing_id
    } else if let Ok(Some(found)) = docker.inspect_container_optional(&old_name).await
        && let Some(found_id) = found.get("Id").and_then(Value::as_str)
        && found_id != old_id
    {
        let id = found_id.to_string();
        status.new_container_id = Some(id.clone());
        let _ = write_state_atomic(state_path, &status);
        id
    } else {
        let verified_tag = match docker.inspect_image(&target_image).await {
            Ok(tag_info) => {
                verify_recreate_image_tag(&target_image, Some(&expected_image_id), &tag_info)
            }
            Err(err) => Err(format!("校验目标镜像标签失败：{err}")),
        };
        if let Err(err) = verified_tag {
            perform_rollback(&docker, &http, state_path, db_path, &mut status, &err, &health_urls)
                .await;
            return 0;
        }
        status.push_step("creating", format!("正在使用 {target_image} 创建新容器 {old_name}"));
        let _ = write_state_atomic(state_path, &status);
        match docker.create_container(Some(&old_name), &new_spec).await {
            Ok(id) => {
                status.new_container_id = Some(id.clone());
                let _ = write_state_atomic(state_path, &status);
                id
            }
            Err(err) => {
                perform_rollback(&docker, &http, state_path, db_path, &mut status, &err, &health_urls)
                    .await;
                return 0;
            }
        }
    };

    // 4.5 Attach additional networks for multi-network containers (idempotent on helper retry)
    if !extra_networks.is_empty() {
        let attached_nets: std::collections::HashSet<String> = docker
            .inspect_container_optional(&new_id)
            .await
            .ok()
            .flatten()
            .and_then(|v| {
                v.pointer("/NetworkSettings/Networks")
                    .and_then(Value::as_object)
                    .map(|m| m.keys().cloned().collect())
            })
            .unwrap_or_default();
        for (net_name, ep_cfg) in &extra_networks {
            if attached_nets.contains(net_name) {
                continue;
            }
            status.push_step("creating", format!("正在为新容器挂载附加网络 {net_name}"));
            let _ = write_state_atomic(state_path, &status);
            if let Err(err) = docker.connect_network(net_name, &new_id, ep_cfg).await {
                let msg = format!("挂载附加网络 {net_name} 失败：{err}");
                perform_rollback(&docker, &http, state_path, db_path, &mut status, &msg, &health_urls)
                    .await;
                return 0;
            }
        }
    }

    // 5. Starting new container (idempotent: inspect first)
    let new_running = docker
        .inspect_container_optional(&new_id)
        .await
        .ok()
        .flatten()
        .and_then(|v| v.pointer("/State/Running").and_then(Value::as_bool))
        .unwrap_or(false);
    if !new_running {
        status.push_step("starting", "正在启动新容器");
        let _ = write_state_atomic(state_path, &status);
        if let Err(err) = docker.start_container(&new_id).await {
            perform_rollback(&docker, &http, state_path, db_path, &mut status, &err, &health_urls).await;
            return 0;
        }
    }

    // 6. Dual-port health check via exec wget
    status.push_step("health_checking", "正在验证新容器公网与管理端口健康状态");
    let _ = write_state_atomic(state_path, &status);
    if let Err(err) =
        check_container_dual_health(&docker, &http, &new_id, &health_urls, 15, Duration::from_secs(3))
            .await
    {
        perform_rollback(&docker, &http, state_path, db_path, &mut status, &err, &health_urls).await;
        return 0;
    }

    // 7. Committed
    status.error = None;
    status.push_step("committed", format!("新容器已就绪并完成更新（{target_image}）"));
    let _ = write_state_atomic(state_path, &status);
    // Best-effort cleanup of renamed old container after commit
    let _ = docker.remove_container(&old_id).await;
    0
}

pub(crate) async fn inspect_self_container(docker: &DockerClient, data_dir: &Path) -> Option<Value> {
    let candidates = detect_self_container_candidates();
    for candidate in &candidates {
        if let Ok(info) = docker.inspect_container(candidate).await {
            return Some(info);
        }
    }
    let list = docker.list_containers(false, None).await.ok()?;
    if let Some(full_id) = find_self_container_id_from_list(&list, &candidates)
        && let Ok(info) = docker.inspect_container(&full_id).await
    {
        return Some(info);
    }
    let hostname = std::env::var("HOSTNAME").unwrap_or_default();
    if !hostname.trim().is_empty() {
        let mut inspected = Vec::new();
        for id in filter_subgate_candidate_ids(&list, data_dir) {
            if let Ok(info) = docker.inspect_container(&id).await {
                inspected.push(info);
            }
        }
        if let Some(found) = match_self_inspect_by_hostname(&inspected, &hostname) {
            return Some(found);
        }
    }
    None
}

async fn probe_capability_with_inspect(
    state: &AppState,
    target_version: Option<String>,
) -> (SelfUpdateCapability, Option<(DockerClient, String, Value)>) {
    let current_version = env!("SUBGATE_VERSION").to_string();
    let in_container = detect_in_container_env();
    let data_dir = resolve_data_dir(state);
    let data_writable = check_dir_writable(&data_dir);

    let http = crate::converters::direct_http();
    let connected = match connect_docker_with_fallback(state, &http).await {
        Ok(conn) => conn,
        Err(err) => {
            return (
                evaluate_capability(&ProbeInput {
                    docker_connected: false,
                    docker_error: err,
                    in_container,
                    current_version,
                    target_version,
                    data_writable,
                    ..ProbeInput::default()
                }),
                None,
            );
        }
    };
    let ConnectedDocker {
        client: docker,
        endpoint: docker_url,
        fallback_from: docker_fallback_from,
    } = connected;

    if !in_container {
        return (
            evaluate_capability(&ProbeInput {
                docker_connected: true,
                docker_endpoint: docker_url,
                docker_fallback_from,
                in_container: false,
                current_version,
                target_version,
                data_writable,
                ..ProbeInput::default()
            }),
            None,
        );
    }

    let Some(inspect) = inspect_self_container(&docker, &data_dir).await else {
        return (
            evaluate_capability(&ProbeInput {
                docker_connected: true,
                docker_endpoint: docker_url,
                docker_fallback_from,
                in_container,
                current_version,
                target_version,
                data_writable,
                ..ProbeInput::default()
            }),
            None,
        );
    };

    let container_id = inspect
        .get("Id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let container_name = inspect
        .get("Name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim_start_matches('/')
        .to_string();
    let container_hostname = inspect
        .pointer("/Config/Hostname")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let current_image = inspect
        .pointer("/Config/Image")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let auto_remove = inspect
        .pointer("/HostConfig/AutoRemove")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let network_mode = inspect
        .pointer("/HostConfig/NetworkMode")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let mut labels = HashMap::new();
    if let Some(map) = inspect.pointer("/Config/Labels").and_then(Value::as_object) {
        for (k, v) in map {
            if let Some(val) = v.as_str() {
                labels.insert(k.clone(), val.to_string());
            }
        }
    }
    let current_image = if is_hex_image_id(&current_image)
        && let Some(channel) = labels
            .get(SELF_UPDATE_IMAGE_CHANNEL_LABEL)
            .map(String::as_str)
            .filter(|c| validate_official_image(c).is_ok())
    {
        channel.to_string()
    } else {
        current_image
    };

    let mut compose_service_replicas = 0usize;
    if let (Some(project), Some(service)) = (
        labels.get("com.docker.compose.project"),
        labels.get("com.docker.compose.service"),
    ) {
        let filters = json!({
            "label": [
                format!("com.docker.compose.project={project}"),
                format!("com.docker.compose.service={service}")
            ]
        });
        // Include all container states (all=true) so crashing/restarting/stopped replicas
        // cannot bypass multi-replica Compose detection.
        if let Ok(list) = docker.list_containers(true, Some(&filters)).await {
            compose_service_replicas = list.len();
        }
    }

    let data_mounted = check_data_mounted(&inspect, &data_dir);
    let db_outside_data_dir = !is_db_path_within_data_dir(&state.config.db_path, &data_dir);

    let cap = evaluate_capability(&ProbeInput {
        docker_connected: true,
        docker_error: String::new(),
        docker_endpoint: docker_url.clone(),
        docker_fallback_from,
        in_container,
        container_id,
        container_name,
        container_hostname,
        current_image,
        current_version,
        target_version,
        labels,
        auto_remove,
        network_mode,
        compose_service_replicas,
        data_mounted,
        data_writable,
        db_outside_data_dir,
    });
    (cap, Some((docker, docker_url, inspect)))
}

pub async fn probe_self_update_capability(
    state: &AppState,
    target_version: Option<String>,
) -> SelfUpdateCapability {
    probe_capability_with_inspect(state, target_version).await.0
}

#[derive(Debug, Clone)]
pub(crate) struct LocalContainerImageInfo {
    pub official_tag: Result<String, &'static str>,
    pub repo_digests: Vec<String>,
    pub history_digest: Option<String>,
}

pub(crate) fn extract_matching_history_digest(
    status: &SelfUpdateStatus,
    container_id: &str,
    image_id: &str,
) -> Option<String> {
    if status.phase != "committed" {
        return None;
    }
    let digest = status
        .target_digest
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let image_match = !image_id.is_empty()
        && status
            .target_image_id
            .as_deref()
            .is_some_and(|saved_id| saved_id == image_id);
    let container_match = !container_id.is_empty()
        && status
            .new_container_id
            .as_deref()
            .is_some_and(|saved_cid| saved_cid == container_id);
    if image_match || container_match {
        Some(digest.to_string())
    } else {
        None
    }
}

/// Probes the running container's official image channel and local image digests
/// using the exact same Docker endpoint resolution, container detection, and
/// error redaction rules as self-update capability probing.
pub(crate) async fn inspect_local_container_image(
    state: &AppState,
) -> Result<LocalContainerImageInfo, String> {
    if !detect_in_container_env() {
        return Err("未在容器环境中运行".to_string());
    }
    let data_dir = resolve_data_dir(state);
    let http = crate::converters::direct_http();
    let connected = connect_docker_with_fallback(state, &http)
        .await
        .map_err(|err| format!("无法连接 Docker：{err}"))?;
    let docker = connected.client;
    let Some(inspect) = inspect_self_container(&docker, &data_dir).await else {
        return Err("无法定位当前容器信息".to_string());
    };

    let container_id = inspect
        .get("Id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let image_id = inspect
        .get("Image")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let raw_image = inspect
        .pointer("/Config/Image")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let image_ref = if is_hex_image_id(raw_image)
        && let Some(channel) = inspect
            .pointer("/Config/Labels")
            .and_then(Value::as_object)
            .and_then(|map| map.get(SELF_UPDATE_IMAGE_CHANNEL_LABEL))
            .and_then(Value::as_str)
            .filter(|c| validate_official_image(c).is_ok())
    {
        channel.to_string()
    } else {
        raw_image.to_string()
    };

    let official_tag = validate_official_image(&image_ref);
    if official_tag.is_err() {
        return Ok(LocalContainerImageInfo {
            official_tag,
            repo_digests: Vec::new(),
            history_digest: None,
        });
    }

    let inspect_target = if !image_id.is_empty() {
        image_id
    } else {
        &image_ref
    };
    let saved_status = read_self_update_status(state);
    let history_digest = extract_matching_history_digest(&saved_status, container_id, image_id);

    let repo_digests = match docker.inspect_image(inspect_target).await {
        Ok(image_info) => image_info
            .get("RepoDigests")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        Err(err) => {
            if history_digest.is_some() {
                Vec::new()
            } else {
                return Err(format!("读取本地镜像摘要失败：{err}"));
            }
        }
    };

    Ok(LocalContainerImageInfo {
        official_tag,
        repo_digests,
        history_digest,
    })
}

/// Returns true when the helper container is still active (running, restarting under on-failure,
/// or freshly created and awaiting start).
pub fn helper_container_is_active(info: &Value) -> bool {
    let running = info
        .pointer("/State/Running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let restarting = info
        .pointer("/State/Restarting")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let state_status = info
        .pointer("/State/Status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    running || restarting || state_status == "created"
}

/// Selects container IDs eligible for automatic post-update cleanup:
/// must carry `Labels["subgate.role"] == "self-update-helper"` AND be in an inactive state
/// (`exited`, `created`, or `dead`). Running or restarting helpers and unrelated containers are never selected.
pub fn select_stale_helper_container_ids(containers: &[Value]) -> Vec<String> {
    let mut ids = Vec::new();
    for item in containers {
        let role = item
            .pointer(&format!("/Labels/{HELPER_ROLE_LABEL}"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if role != HELPER_ROLE_VALUE {
            continue;
        }
        let state = item
            .get("State")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if !matches!(state.as_str(), "exited" | "created" | "dead") {
            continue;
        }
        if let Some(id) = item.get("Id").and_then(Value::as_str)
            && !id.trim().is_empty()
        {
            ids.push(id.to_string());
        }
    }
    ids
}

async fn cleanup_stale_helper_containers(docker: &DockerClient) {
    let filters = json!({
        "label": [format!("{HELPER_ROLE_LABEL}={HELPER_ROLE_VALUE}")]
    });
    let list = match docker.list_containers(true, Some(&filters)).await {
        Ok(items) => items,
        Err(err) => {
            eprintln!("[self-update] failed to list stale helper containers: {err}");
            return;
        }
    };
    for id in select_stale_helper_container_ids(&list) {
        if let Err(err) = docker.remove_container(&id).await {
            eprintln!("[self-update] failed to remove stale helper container {id}: {err}");
        }
    }
}

const HELPER_CLEANUP_POLL_INTERVAL: Duration = Duration::from_secs(4);
const HELPER_CLEANUP_MAX_POLLS: usize = 36; // 36 * 4s = 144s (~2.4 min)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperContainerState {
    NotFound,
    Active,
    Inactive,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperCleanupDecision {
    AlreadyGone,
    RemoveNow,
    Wait,
    GiveUp,
}

#[derive(Debug, Clone)]
pub struct HelperCleanupTarget {
    helper_ref: String,
    started_at: Option<u64>,
}

pub fn classify_helper_container_state(
    inspect_result: Result<Option<&Value>, ()>,
) -> HelperContainerState {
    match inspect_result {
        Ok(None) => HelperContainerState::NotFound,
        Err(()) => HelperContainerState::Unknown,
        Ok(Some(info)) => {
            let running = info
                .pointer("/State/Running")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let restarting = info
                .pointer("/State/Restarting")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let status = info
                .pointer("/State/Status")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if running || restarting || matches!(status.as_str(), "running" | "restarting") {
                HelperContainerState::Active
            } else if matches!(status.as_str(), "exited" | "created" | "dead") {
                HelperContainerState::Inactive
            } else {
                HelperContainerState::Unknown
            }
        }
    }
}

pub fn decide_helper_cleanup_step(
    state: HelperContainerState,
    attempt: usize,
    max_attempts: usize,
) -> HelperCleanupDecision {
    match state {
        HelperContainerState::NotFound => HelperCleanupDecision::AlreadyGone,
        HelperContainerState::Inactive => HelperCleanupDecision::RemoveNow,
        HelperContainerState::Active | HelperContainerState::Unknown => {
            if attempt + 1 >= max_attempts {
                HelperCleanupDecision::GiveUp
            } else {
                HelperCleanupDecision::Wait
            }
        }
    }
}

pub fn should_yield_helper_cleanup_watcher(
    fresh: &SelfUpdateStatus,
    target_helper_ref: &str,
    target_started_at: Option<u64>,
) -> bool {
    if fresh.phase == "corrupted" {
        return true;
    }
    if fresh.started_at != target_started_at {
        return true;
    }
    let matches_id = fresh.helper_container_id.as_deref() == Some(target_helper_ref);
    let matches_name = fresh.helper_container_name.as_deref() == Some(target_helper_ref);
    !(matches_id || matches_name)
}

fn inspect_has_helper_role_label(info: &Value) -> bool {
    info.pointer(&format!("/Config/Labels/{HELPER_ROLE_LABEL}"))
        .and_then(Value::as_str)
        == Some(HELPER_ROLE_VALUE)
}

pub async fn reconcile_self_update_state(state: &AppState) -> Option<HelperCleanupTarget> {
    let _guard = start_lock().lock().await;
    let data_dir = resolve_data_dir(state);
    let state_path = data_dir.join(SELF_UPDATE_STATE_FILENAME);
    let mut status = read_state_file(&state_path);
    if status.phase == "corrupted" {
        return None;
    }

    let http = crate::converters::direct_http();
    if is_terminal_phase(&status.phase) {
        cleanup_helper_docker_url_file(&data_dir, status.started_at);
        if let Ok(connected) = connect_docker_with_fallback(state, &http).await {
            cleanup_stale_helper_containers(&connected.client).await;
            // If helper just wrote a terminal state right before exiting, watch until it exits.
            if let Some(helper_ref) = status
                .helper_container_id
                .clone()
                .or_else(|| status.helper_container_name.clone())
                && let Ok(Some(info)) = connected.client.inspect_container_optional(&helper_ref).await
                && matches!(
                    classify_helper_container_state(Ok(Some(&info))),
                    HelperContainerState::Active
                )
            {
                return Some(HelperCleanupTarget {
                    helper_ref,
                    started_at: status.started_at,
                });
            }
        }
        return None;
    }

    if !is_terminal_phase(&status.phase) && is_background_job_active(status.run_id.as_deref()) {
        return None;
    }

    let Ok(connected) = connect_docker_with_fallback(state, &http).await else {
        return None;
    };
    let docker = connected.client;

    let helper_ref = status
        .helper_container_id
        .clone()
        .or_else(|| status.helper_container_name.clone());
    let (helper_active, exit_code) = match helper_ref.as_deref() {
        Some(id) => match docker.inspect_container_optional(id).await {
            Ok(Some(info)) => (
                helper_container_is_active(&info),
                info.pointer("/State/ExitCode").and_then(Value::as_i64),
            ),
            Ok(None) => (false, None),
            Err(_) => return None,
        },
        None => (false, None),
    };

    if !helper_active {
        // Re-read state in case helper wrote terminal state right before exiting
        let fresh = read_state_file(&state_path);
        cleanup_helper_docker_url_file(&data_dir, fresh.started_at.or(status.started_at));
        if is_terminal_phase(&fresh.phase) {
            cleanup_stale_helper_containers(&docker).await;
            return None;
        }
        status = fresh;
        status.phase = "failed".into();
        status.helper_running = Some(false);
        if exit_code.is_some() {
            status.helper_exit_code = exit_code;
        }
        status.error = Some("更新助手容器已退出或不存在，更新未完成，请检查容器与备份文件".to_string());
        status.push_step("failed", "启动巡检发现残留未完成更新且助手已退出，已标记为失败");
        let _ = write_state_atomic(&state_path, &status);
        cleanup_stale_helper_containers(&docker).await;
        return None;
    }

    // Active helper is still running health checks/commit; sweep older leftovers now and watch this helper.
    cleanup_stale_helper_containers(&docker).await;
    helper_ref.map(|id| HelperCleanupTarget {
        helper_ref: id,
        started_at: status.started_at,
    })
}

async fn watch_and_cleanup_helper_container(state: &AppState, target: HelperCleanupTarget) {
    let data_dir = resolve_data_dir(state);
    let state_path = data_dir.join(SELF_UPDATE_STATE_FILENAME);
    let http = crate::converters::direct_http();

    for attempt in 0..HELPER_CLEANUP_MAX_POLLS {
        tokio::time::sleep(HELPER_CLEANUP_POLL_INTERVAL).await;

        // Never hold start_lock while sleeping; acquire non-blockingly on each tick
        // so a newly initiated /start request is never blocked or raced.
        let Ok(_guard) = start_lock().try_lock() else {
            if attempt + 1 >= HELPER_CLEANUP_MAX_POLLS {
                eprintln!(
                    "[self-update] helper cleanup watcher timed out while start lock was busy; preserving {}",
                    target.helper_ref
                );
                return;
            }
            continue;
        };

        let fresh = read_state_file(&state_path);
        if should_yield_helper_cleanup_watcher(&fresh, &target.helper_ref, target.started_at) {
            eprintln!(
                "[self-update] helper cleanup watcher yielding because state changed or is corrupted (tracked={})",
                target.helper_ref
            );
            return;
        }

        let docker = match connect_docker_with_fallback(state, &http).await {
            Ok(connected) => connected.client,
            Err(err) => {
                if attempt + 1 >= HELPER_CLEANUP_MAX_POLLS {
                    eprintln!(
                        "[self-update] helper cleanup watcher could not reach Docker after {}s ({err}); preserving {}",
                        HELPER_CLEANUP_POLL_INTERVAL.as_secs() * HELPER_CLEANUP_MAX_POLLS as u64,
                        target.helper_ref
                    );
                    return;
                }
                continue;
            }
        };

        let inspect_res = docker.inspect_container_optional(&target.helper_ref).await;
        let container_state = match &inspect_res {
            Ok(Some(info)) => classify_helper_container_state(Ok(Some(info))),
            Ok(None) => classify_helper_container_state(Ok(None)),
            Err(_) => classify_helper_container_state(Err(())),
        };

        match decide_helper_cleanup_step(container_state, attempt, HELPER_CLEANUP_MAX_POLLS) {
            HelperCleanupDecision::AlreadyGone => {
                if is_terminal_phase(&fresh.phase) {
                    cleanup_helper_docker_url_file(&data_dir, target.started_at);
                }
                cleanup_stale_helper_containers(&docker).await;
                return;
            }
            HelperCleanupDecision::RemoveNow => {
                if let Ok(Some(info)) = &inspect_res
                    && !inspect_has_helper_role_label(info)
                {
                    eprintln!(
                        "[self-update] refusing to remove {} because helper role label is missing",
                        target.helper_ref
                    );
                    return;
                }
                if let Err(err) = docker.remove_container(&target.helper_ref).await {
                    eprintln!(
                        "[self-update] failed to remove finished helper container {}: {err}",
                        target.helper_ref
                    );
                }
                if is_terminal_phase(&fresh.phase) {
                    cleanup_helper_docker_url_file(&data_dir, target.started_at);
                }
                cleanup_stale_helper_containers(&docker).await;
                return;
            }
            HelperCleanupDecision::Wait => {
                // Drop _guard at end of loop iteration before sleeping.
            }
            HelperCleanupDecision::GiveUp => {
                eprintln!(
                    "[self-update] helper container {} did not exit within {}s; preserving container for inspection",
                    target.helper_ref,
                    HELPER_CLEANUP_POLL_INTERVAL.as_secs() * HELPER_CLEANUP_MAX_POLLS as u64
                );
                return;
            }
        }
    }
}

pub fn spawn_reconcile_task(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if let Some(target) = reconcile_self_update_state(&state).await {
            watch_and_cleanup_helper_container(&state, target).await;
        }
    })
}

async fn read_status_with_helper(state: &AppState) -> SelfUpdateStatus {
    let data_dir = resolve_data_dir(state);
    let state_path = data_dir.join(SELF_UPDATE_STATE_FILENAME);
    let mut status = read_self_update_status(state);
    if !is_terminal_phase(&status.phase) && is_background_job_active(status.run_id.as_deref()) {
        return status;
    }
    let Some(helper_ref) = status
        .helper_container_id
        .clone()
        .or_else(|| status.helper_container_name.clone())
    else {
        return status;
    };
    let http = crate::converters::direct_http();
    if let Ok(connected) = connect_docker_with_fallback(state, &http).await
        && let Ok(helper_opt) = connected.client.inspect_container_optional(&helper_ref).await
    {
        let (helper_active, running, exit_code) = match helper_opt {
            Some(ref info) => (
                helper_container_is_active(info),
                info.pointer("/State/Running").and_then(Value::as_bool),
                info.pointer("/State/ExitCode").and_then(Value::as_i64),
            ),
            None => (false, Some(false), None),
        };
        status.helper_running = running;
        if exit_code.is_some() {
            status.helper_exit_code = exit_code;
        }

        // If status is still non-terminal while helper has definitively exited/disappeared,
        // converge it to failed so polling stops and /start is not permanently locked with 409.
        if !is_terminal_phase(&status.phase)
            && !helper_active
            && let Ok(_guard) = start_lock().try_lock()
        {
            let mut fresh = read_state_file(&state_path);
            let fresh_helper_ref = fresh
                .helper_container_id
                .as_deref()
                .or(fresh.helper_container_name.as_deref());
            if fresh.phase == "corrupted"
                || is_background_job_active(fresh.run_id.as_deref())
                || fresh.run_id != status.run_id
                || fresh.started_at != status.started_at
                || fresh_helper_ref != Some(helper_ref.as_str())
            {
                return fresh;
            }
            cleanup_helper_docker_url_file(&data_dir, fresh.started_at.or(status.started_at));
            fresh.helper_running = Some(false);
            if exit_code.is_some() {
                fresh.helper_exit_code = exit_code;
            }
            if is_terminal_phase(&fresh.phase) {
                return fresh;
            }
            let detail = match exit_code {
                Some(code) => format!(
                    "更新助手容器已异常退出（退出码 {code}），更新未完成，请检查容器与备份文件"
                ),
                None => "更新助手容器已退出或不存在，更新未完成，请检查容器与备份文件".to_string(),
            };
            fresh.error = Some(detail.clone());
            fresh.push_step("failed", detail);
            let _ = write_state_atomic(&state_path, &fresh);
            return fresh;
        }
    }
    status
}

fn json_error(status: StatusCode, msg: impl Into<String>) -> Response {
    let message = loc(&msg.into());
    let mut res = (status, Json(json!({ "ok": false, "error": message }))).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityQuery {
    #[serde(default)]
    pub target_version: Option<String>,
}

pub async fn capability_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CapabilityQuery>,
) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let target_version = query
        .target_version
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let cap = probe_self_update_capability(&state, target_version).await;
    let mut res = (StatusCode::OK, Json(cap)).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// Localizes user-visible `error` and `steps[].message` fields according to the active request locale
/// without mutating the canonical Chinese state persisted on disk.
pub fn localize_self_update_status(status: &mut SelfUpdateStatus) {
    if let Some(err) = status.error.as_deref() {
        status.error = Some(loc(err));
    }
    for step in &mut status.steps {
        step.message = loc(&step.message);
    }
}

pub async fn status_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let mut status = read_status_with_helper(&state).await;
    localize_self_update_status(&mut status);
    let mut res = (StatusCode::OK, Json(status)).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

pub async fn start_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }

    let Ok(_guard) = start_lock().try_lock() else {
        return json_error(StatusCode::CONFLICT, "已有自更新任务正在启动中，请稍后再试");
    };

    let data_dir = resolve_data_dir(&state);
    let state_path = data_dir.join(SELF_UPDATE_STATE_FILENAME);
    let existing = read_state_file(&state_path);
    if existing.phase == "corrupted" {
        return json_error(
            StatusCode::CONFLICT,
            "更新状态文件已损坏或无法解析，为防止并发更新已阻止启动；请确认无更新助手容器运行后删除数据目录中的 self-update.json 再重试",
        );
    }
    if !is_terminal_phase(&existing.phase) {
        if is_background_job_active(existing.run_id.as_deref()) {
            return json_error(StatusCode::CONFLICT, "已有自更新任务正在进行中，请等待完成或检查状态");
        }
        let helper_ref = existing
            .helper_container_id
            .clone()
            .or_else(|| existing.helper_container_name.clone());
        if let Some(ref href) = helper_ref {
            let http = crate::converters::direct_http();
            if let Ok(connected) = connect_docker_with_fallback(&state, &http).await
                && let Ok(Some(info)) = connected.client.inspect_container_optional(href).await
                && helper_container_is_active(&info)
            {
                return json_error(StatusCode::CONFLICT, "已有自更新任务正在进行中，请等待完成或检查状态");
            }
        }
        // Stale non-terminal state without an active background job or helper: converge to failed before restarting.
        let mut stale = existing;
        cleanup_helper_docker_url_file(&data_dir, stale.started_at);
        stale.helper_running = Some(false);
        stale.error = Some("上一次更新任务在启动阶段中断，已自动标记为失败".to_string());
        stale.push_step("failed", "上一次更新任务在启动阶段中断，已自动标记为失败");
        let _ = write_state_atomic(&state_path, &stale);
    }

    // Quick local admission check only; GHCR lookup, image pull and DB backup run in background.
    let (cap, inspect_ctx) = probe_capability_with_inspect(&state, None).await;
    if !cap.available {
        return json_error(StatusCode::BAD_REQUEST, cap.reason);
    }
    let Some((docker, docker_url, old_inspect)) = inspect_ctx else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "无法读取当前容器信息，无法启动自更新",
        );
    };

    if let Err(err) = validate_official_image(&cap.target_image) {
        return json_error(StatusCode::BAD_REQUEST, err);
    }

    let started_at = now_u64();
    let backup_container_name = format!("{}-backup-{started_at}", cap.container_name);
    let helper_name = format!("subgate-self-update-helper-{started_at}");
    let mut status = SelfUpdateStatus {
        run_id: None,
        phase: "preparing".to_string(),
        started_at: Some(started_at),
        updated_at: Some(started_at),
        target_image: Some(cap.target_image.clone()),
        target_image_id: None,
        target_digest: None,
        old_container_id: Some(cap.container_id.clone()),
        old_container_name: Some(cap.container_name.clone()),
        backup_container_name: Some(backup_container_name),
        backup_db_path: None,
        new_container_id: None,
        helper_container_id: None,
        helper_container_name: Some(helper_name.clone()),
        helper_running: Some(false),
        helper_exit_code: None,
        compose_mode: Some(cap.mode == "compose"),
        compose_project: cap.compose_project.clone(),
        attempts: Some(0),
        error: None,
        steps: Vec::new(),
    };
    status.push_step("preparing", "已接收更新请求，正在后台准备目标镜像与更新环境");
    let run_id = status
        .run_id
        .clone()
        .unwrap_or_else(|| format!("{started_at}-{:x}", std::process::id()));
    let bg_guard = ActiveBackgroundGuard::register(run_id.clone());
    if let Err(err) = write_state_atomic(&state_path, &status) {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, err);
    }

    crate::admin::audit(
        &state,
        Some(&headers),
        "",
        "self_update.start",
        &cap.target_image,
        &format!("runId={run_id}, helper={helper_name}"),
    );

    let bg_state = state.clone();
    let bg_cap = cap;
    let bg_status = status.clone();
    let bg_data_dir = data_dir;
    let bg_state_path = state_path;
    tokio::spawn(async move {
        run_self_update_background(
            bg_guard,
            bg_state,
            docker,
            docker_url,
            old_inspect,
            bg_cap,
            bg_data_dir,
            bg_state_path,
            helper_name,
            started_at,
            bg_status,
        )
        .await;
    });

    localize_self_update_status(&mut status);
    let mut res = (StatusCode::ACCEPTED, Json(status)).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn fail_background_update(
    state: &AppState,
    state_path: &Path,
    status: &mut SelfUpdateStatus,
    docker_url_file: Option<&Path>,
    target_image: &str,
    err: String,
    step_message: String,
) {
    if let Some(path) = docker_url_file {
        let _ = fs::remove_file(path);
    }
    status.phase = "failed".into();
    status.helper_running = Some(false);
    status.error = Some(err.clone());
    status.push_step("failed", step_message);
    let _ = write_state_atomic(state_path, status);
    crate::admin::audit(state, None, "", "self_update.failed", target_image, &err);
}

#[allow(clippy::too_many_arguments)]
async fn run_self_update_background(
    _bg_guard: ActiveBackgroundGuard,
    state: AppState,
    docker: DockerClient,
    docker_url: String,
    old_inspect: Value,
    cap: SelfUpdateCapability,
    data_dir: PathBuf,
    state_path: PathBuf,
    helper_name: String,
    started_at: u64,
    mut status: SelfUpdateStatus,
) {
    let channel_tag = match validate_official_image(&cap.current_image) {
        Ok(tag) => tag,
        Err(err) => {
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                None,
                &cap.target_image,
                err.to_string(),
                err.to_string(),
            );
            return;
        }
    };

    let target_image = if channel_tag.eq_ignore_ascii_case("latest") {
        cap.target_image.clone()
    } else {
        let latest_tag = match crate::version_check::fetch_latest_official_tag(&state).await {
            Ok(tag) => tag,
            Err(err) => {
                fail_background_update(
                    &state,
                    &state_path,
                    &mut status,
                    None,
                    &cap.target_image,
                    err.clone(),
                    format!("解析目标版本标签失败：{err}"),
                );
                return;
            }
        };
        resolve_target_image(&cap.current_image, Some(&latest_tag))
    };

    if let Err(err) = validate_official_image(&target_image) {
        fail_background_update(
            &state,
            &state_path,
            &mut status,
            None,
            &target_image,
            err.to_string(),
            err.to_string(),
        );
        return;
    }

    status.target_image = Some(target_image.clone());
    status.push_step("preparing", format!("已确认目标镜像：{target_image}"));
    let _ = write_state_atomic(&state_path, &status);

    // 1. Pull target image and verify distribution digest before touching DB or containers
    status.push_step("pulling", format!("正在拉取目标镜像 {target_image}"));
    let _ = write_state_atomic(&state_path, &status);
    if let Err(err) = docker.pull_image(&target_image).await {
        fail_background_update(
            &state,
            &state_path,
            &mut status,
            None,
            &target_image,
            err.clone(),
            format!("拉取目标镜像失败：{err}"),
        );
        return;
    }

    let image_info = match docker.inspect_image(&target_image).await {
        Ok(v) => v,
        Err(err) => {
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                None,
                &target_image,
                err.clone(),
                format!("读取目标镜像信息失败：{err}"),
            );
            return;
        }
    };
    let target_image_id = match image_info
        .get("Id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        Some(id) => id.to_string(),
        None => {
            let msg = "拉取目标镜像成功但未返回镜像 ID".to_string();
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                None,
                &target_image,
                msg.clone(),
                msg,
            );
            return;
        }
    };

    let expected_digest = match docker.distribution_digest(&target_image).await {
        Ok(d) => d,
        Err(err) if is_forbidden_error(&err) => {
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                None,
                &target_image,
                err.clone(),
                format!("校验远端镜像摘要权限不足：{err}"),
            );
            return;
        }
        Err(_) => None,
    };
    if let Some(ref digest) = expected_digest {
        let repo_digests: Vec<&str> = image_info
            .get("RepoDigests")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if !repo_digests.is_empty() && !repo_digests.iter().any(|rd| rd.contains(digest)) {
            let msg = "本地拉取镜像摘要与远端 distribution digest 不一致，已中止更新".to_string();
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                None,
                &target_image,
                msg.clone(),
                msg,
            );
            return;
        }
    }

    status.target_image_id = Some(target_image_id.clone());
    status.target_digest = expected_digest;

    // 2. Online SQLite backup via VACUUM INTO — failure MUST block update
    status.push_step("backing_up", "正在在线备份数据库");
    let _ = write_state_atomic(&state_path, &status);
    let backup_db_path = data_dir.join(format!("self-update-backup-{started_at}.db"));
    let db = std::sync::Arc::clone(&state.db);
    let backup_target = backup_db_path.clone();
    let backup_res = tokio::task::spawn_blocking(move || db.backup_to(&backup_target)).await;
    match backup_res {
        Ok(Ok(())) => {
            status.backup_db_path = Some(backup_db_path.to_string_lossy().into_owned());
        }
        Ok(Err(err)) => {
            let msg = format!("数据库在线备份失败，已阻止更新：{err}");
            crate::admin::audit(
                &state,
                None,
                "",
                "self_update.backup_failed",
                &target_image,
                &err.to_string(),
            );
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                None,
                &target_image,
                msg.clone(),
                msg,
            );
            return;
        }
        Err(err) => {
            let msg = format!("数据库在线备份任务异常中止：{err}");
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                None,
                &target_image,
                msg.clone(),
                msg,
            );
            return;
        }
    }

    // 3. Build, create & start helper container
    let db_path = if state.config.db_path == ":memory:" {
        data_dir.join("subgate.db").to_string_lossy().into_owned()
    } else {
        state.config.db_path.clone()
    };
    let docker_url_file = if docker_url_has_credentials(&docker_url) {
        let path = data_dir.join(format!(".self-update-docker-url-{started_at}"));
        if let Err(err) = write_helper_docker_url_file(&path, &docker_url) {
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                None,
                &target_image,
                err.clone(),
                err,
            );
            return;
        }
        Some(path)
    } else {
        None
    };

    let helper_spec = match build_helper_container_spec(
        &old_inspect,
        &target_image_id,
        &docker_url,
        docker_url_file.as_deref(),
        &data_dir,
        &db_path,
        &state_path,
        started_at,
    ) {
        Ok(spec) => spec,
        Err(err) => {
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                docker_url_file.as_deref(),
                &target_image,
                err.clone(),
                err,
            );
            return;
        }
    };

    status.push_step("inspecting", "已完成镜像拉取与数据库备份，正在交由更新助手切换容器");
    if let Err(err) = write_state_atomic(&state_path, &status) {
        fail_background_update(
            &state,
            &state_path,
            &mut status,
            docker_url_file.as_deref(),
            &target_image,
            err.clone(),
            err,
        );
        return;
    }

    let helper_id = match docker.create_container(Some(&helper_name), &helper_spec).await {
        Ok(id) => id,
        Err(err) => {
            fail_background_update(
                &state,
                &state_path,
                &mut status,
                docker_url_file.as_deref(),
                &target_image,
                err.clone(),
                format!("创建更新助手容器失败：{err}"),
            );
            return;
        }
    };

    status.helper_container_id = Some(helper_id.clone());
    status.helper_running = Some(true);
    let _ = write_state_atomic(&state_path, &status);

    if !docker_url.starts_with("unix://") {
        let (_, extra_helper_nets) = extract_helper_networks(&old_inspect);
        for net_name in extra_helper_nets {
            if let Err(err) = docker.connect_network(&net_name, &helper_id, &json!({})).await {
                let _ = docker.remove_container(&helper_id).await;
                let msg = format!("为更新助手挂载附加网络 {net_name} 失败：{err}");
                fail_background_update(
                    &state,
                    &state_path,
                    &mut status,
                    docker_url_file.as_deref(),
                    &target_image,
                    msg.clone(),
                    msg,
                );
                return;
            }
        }
    }

    if let Err(err) = docker.start_container(&helper_id).await {
        let _ = docker.remove_container(&helper_id).await;
        fail_background_update(
            &state,
            &state_path,
            &mut status,
            docker_url_file.as_deref(),
            &target_image,
            err.clone(),
            format!("启动更新助手容器失败：{err}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_standalone_input() -> ProbeInput {
        ProbeInput {
            docker_connected: true,
            docker_error: String::new(),
            docker_endpoint: "unix:///var/run/docker.sock".into(),
            docker_fallback_from: None,
            in_container: true,
            container_id: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
            container_name: "subgate".into(),
            container_hostname: "my-subgate".into(),
            current_image: "ghcr.io/geekmus/subgate:latest".into(),
            current_version: "2026.12.27".into(),
            target_version: Some("2026.12.28".into()),
            labels: HashMap::new(),
            auto_remove: false,
            network_mode: "bridge".into(),
            compose_service_replicas: 0,
            data_mounted: true,
            data_writable: true,
            db_outside_data_dir: false,
        }
    }

    fn sample_old_inspect() -> Value {
        json!({
            "Id": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "Name": "/subgate",
            "Config": {
                "Hostname": "0123456789ab",
                "Image": "ghcr.io/geekmus/subgate:2026.12.27",
                "Env": [
                    "HOST=0.0.0.0",
                    "PORT=27100",
                    "ADMIN_HOST=::",
                    "ADMIN_PORT=27101",
                    "TZ=Asia/Shanghai"
                ],
                "Labels": {
                    "com.docker.compose.project": "subgate",
                    "subgate.self_update.image_channel": "ghcr.io/geekmus/subgate:latest",
                    "custom.key": "keep-me",
                    "org.opencontainers.image.version": "2026.12.29.4",
                    "org.opencontainers.image.revision": "oldrev123"
                },
                "ExposedPorts": {
                    "27100/tcp": {},
                    "27101/tcp": {}
                }
            },
            "HostConfig": {
                "AutoRemove": false,
                "Binds": ["/srv/subgate/data:/data:rw"],
                "PortBindings": {
                    "27100/tcp": [{ "HostIp": "0.0.0.0", "HostPort": "27100" }],
                    "27101/tcp": [{ "HostIp": "127.0.0.1", "HostPort": "27101" }]
                },
                "RestartPolicy": { "Name": "unless-stopped", "MaximumRetryCount": 0 },
                "CapAdd": ["NET_BIND_SERVICE"]
            },
            "Mounts": [
                {
                    "Type": "bind",
                    "Source": "/srv/subgate/data",
                    "Destination": "/data",
                    "RW": true,
                    "Propagation": "rprivate"
                },
                {
                    "Type": "bind",
                    "Source": "/var/run/docker.sock",
                    "Destination": "/var/run/docker.sock",
                    "RW": true
                },
                {
                    "Type": "volume",
                    "Name": "anon_vol_99887766",
                    "Source": "/var/lib/docker/volumes/anon_vol_99887766/_data",
                    "Destination": "/var/cache/subgate",
                    "RW": true
                }
            ],
            "NetworkSettings": {
                "Networks": {
                    "subgate_net": {
                        "Aliases": ["0123456789ab", "subgate-svc"],
                        "IPAMConfig": {
                            "IPv4Address": "172.28.0.10"
                        }
                    }
                }
            }
        })
    }

    #[test]
    fn evaluate_capability_rejection_matrix() {
        let ok = evaluate_capability(&valid_standalone_input());
        assert!(ok.available);
        assert_eq!(ok.mode, "standalone");
        assert_eq!(ok.target_image, "ghcr.io/geekmus/subgate:latest");
        assert!(ok.hostname_note.is_empty());

        let mut dated = valid_standalone_input();
        dated.current_image = "ghcr.io/geekmus/subgate:2026.12.27".into();
        let dated_cap = evaluate_capability(&dated);
        assert!(dated_cap.available);
        assert_eq!(dated_cap.target_image, "ghcr.io/geekmus/subgate:2026.12.28");

        let mut no_docker = valid_standalone_input();
        no_docker.docker_connected = false;
        assert!(!evaluate_capability(&no_docker).available);

        let mut host = valid_standalone_input();
        host.in_container = false;
        host.container_id.clear();
        let cap = evaluate_capability(&host);
        assert!(!cap.available);
        assert_eq!(cap.mode, "host");

        let mut swarm = valid_standalone_input();
        swarm
            .labels
            .insert("com.docker.swarm.service.id".into(), "svc1".into());
        assert!(!evaluate_capability(&swarm).available);

        let mut k8s = valid_standalone_input();
        k8s.labels
            .insert("io.kubernetes.pod.name".into(), "subgate-0".into());
        assert!(!evaluate_capability(&k8s).available);

        let mut compose_one = valid_standalone_input();
        compose_one
            .labels
            .insert("com.docker.compose.project".into(), "subgate".into());
        compose_one.compose_service_replicas = 1;
        let cap = evaluate_capability(&compose_one);
        assert!(cap.available);
        assert_eq!(cap.mode, "compose");

        let mut compose_multi = compose_one.clone();
        compose_multi.compose_service_replicas = 2;
        assert!(!evaluate_capability(&compose_multi).available);

        let mut rm = valid_standalone_input();
        rm.auto_remove = true;
        assert!(!evaluate_capability(&rm).available);

        let mut digest = valid_standalone_input();
        digest.current_image = "ghcr.io/geekmus/subgate@sha256:abcdef0123456789".into();
        assert!(!evaluate_capability(&digest).available);

        let mut custom = valid_standalone_input();
        custom.current_image = "myregistry.local/subgate:latest".into();
        assert!(!evaluate_capability(&custom).available);

        let mut unmounted = valid_standalone_input();
        unmounted.data_mounted = false;
        assert!(!evaluate_capability(&unmounted).available);

        let mut readonly = valid_standalone_input();
        readonly.data_writable = false;
        assert!(!evaluate_capability(&readonly).available);

        let mut default_host = valid_standalone_input();
        default_host.container_hostname = "0123456789ab".into();
        let cap = evaluate_capability(&default_host);
        assert!(cap.available);
        assert!(!cap.hostname_note.is_empty());
    }

    #[test]
    fn parse_container_id_from_cgroup_extracts_64_hex() {
        let sample = "0::/system.slice/docker-0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef.scope\n";
        assert_eq!(
            parse_container_id_from_cgroup(sample).as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(parse_container_id_from_cgroup("0::/user.slice\n"), None);
    }

    #[test]
    fn state_file_atomic_write_read_and_idempotency() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-self-update-state-{}-{}",
            std::process::id(),
            now_u64()
        ));
        let path = dir.join(SELF_UPDATE_STATE_FILENAME);
        assert_eq!(read_state_file(&path).phase, "idle");

        let mut st = SelfUpdateStatus::idle();
        st.target_image = Some("ghcr.io/geekmus/subgate:2026.12.28".into());
        st.push_step("inspecting", "checking");
        st.push_step("stopping", "stopping old");
        write_state_atomic(&path, &st).unwrap();

        let loaded = read_state_file(&path);
        assert_eq!(loaded.phase, "stopping");
        assert_eq!(loaded.steps.len(), 2);
        assert!(!is_terminal_phase(&loaded.phase));

        let mut done = loaded;
        done.push_step("committed", "ok");
        write_state_atomic(&path, &done).unwrap();
        let loaded_done = read_state_file(&path);
        assert!(is_terminal_phase(&loaded_done.phase));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recreate_container_spec_preserves_mounts_anonymous_volumes_network_and_drops_old_id_hostname() {
        let old = sample_old_inspect();
        let spec = build_recreated_container_spec(&old, "ghcr.io/geekmus/subgate:2026.12.28").unwrap();

        assert_eq!(
            spec.get("Image").and_then(Value::as_str),
            Some("ghcr.io/geekmus/subgate:2026.12.28")
        );
        // Hostname matched old container ID prefix -> dropped
        assert!(spec.get("Hostname").is_none());
        // Mounts cleared in favor of Binds (`docker run -v` style); anonymous volume preserved
        assert!(spec.pointer("/HostConfig/Mounts").is_none());
        let binds = spec
            .pointer("/HostConfig/Binds")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(
            binds,
            &vec![
                Value::String("/srv/subgate/data:/data".into()),
                Value::String("/var/run/docker.sock:/var/run/docker.sock".into()),
                Value::String("anon_vol_99887766:/var/cache/subgate".into()),
            ]
        );
        // Network alias filters out old short ID while keeping custom alias & static IP
        let aliases = spec
            .pointer("/NetworkingConfig/EndpointsConfig/subgate_net/Aliases")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(aliases, &vec![Value::String("subgate-svc".into())]);
        assert_eq!(
            spec.pointer("/NetworkingConfig/EndpointsConfig/subgate_net/IPAMConfig/IPv4Address")
                .and_then(Value::as_str),
            Some("172.28.0.10")
        );
        // 旧镜像 OCI 标签被丢弃，Compose / subgate.* / 自定义标签保留
        let labels = spec.get("Labels").and_then(Value::as_object).unwrap();
        assert!(!labels.contains_key("org.opencontainers.image.version"));
        assert!(!labels.contains_key("org.opencontainers.image.revision"));
        assert_eq!(
            labels.get("com.docker.compose.project").and_then(Value::as_str),
            Some("subgate")
        );
        assert_eq!(
            labels.get("subgate.self_update.image_channel").and_then(Value::as_str),
            Some("ghcr.io/geekmus/subgate:latest")
        );
        assert_eq!(
            labels.get("custom.key").and_then(Value::as_str),
            Some("keep-me")
        );
    }

    #[test]
    fn helper_spec_handles_socket_vs_proxy_mode() {
        let old = sample_old_inspect();
        let state_path = Path::new("/data/self-update.json");

        // Socket mode mounts both /data and docker.sock with real Source
        let sock_spec = build_helper_container_spec(
            &old,
            "sha256:targetimgid",
            "unix:///var/run/docker.sock",
            None,
            Path::new("/data"),
            "/data/subgate.db",
            state_path,
            1_700_000_000,
        )
        .unwrap();
        assert_eq!(
            sock_spec.pointer("/HostConfig/RestartPolicy/Name").and_then(Value::as_str),
            Some("on-failure")
        );
        assert_eq!(
            sock_spec
                .pointer("/HostConfig/RestartPolicy/MaximumRetryCount")
                .and_then(Value::as_i64),
            Some(3)
        );
        assert_eq!(
            sock_spec.pointer("/HostConfig/AutoRemove").and_then(Value::as_bool),
            Some(false)
        );
        assert!(sock_spec.pointer("/HostConfig/Mounts").is_none());
        let sock_binds = sock_spec
            .pointer("/HostConfig/Binds")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(
            sock_binds,
            &vec![
                Value::String("/srv/subgate/data:/data".into()),
                Value::String("/var/run/docker.sock:/var/run/docker.sock".into()),
            ]
        );

        // Proxy mode does NOT mount docker.sock, inherits DOCKER_API_URL, and joins subgate_net
        let proxy_spec = build_helper_container_spec(
            &old,
            "sha256:targetimgid",
            "http://docker-proxy:2375",
            None,
            Path::new("/data"),
            "/data/subgate.db",
            state_path,
            1_700_000_000,
        )
        .unwrap();
        assert!(proxy_spec.pointer("/HostConfig/Mounts").is_none());
        let proxy_binds = proxy_spec
            .pointer("/HostConfig/Binds")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(
            proxy_binds,
            &vec![Value::String("/srv/subgate/data:/data".into())]
        );
        assert!(
            proxy_spec
                .pointer("/NetworkingConfig/EndpointsConfig/subgate_net")
                .is_some()
        );
    }

    #[test]
    fn dual_port_health_urls_map_wildcard_hosts_to_loopback() {
        let env = vec![
            "HOST=0.0.0.0".to_string(),
            "PORT=28000".to_string(),
            "ADMIN_HOST=::".to_string(),
            "ADMIN_PORT=28001".to_string(),
        ];
        assert_eq!(
            build_dual_port_health_targets(&env),
            vec![
                vec!["http://127.0.0.1:28000/healthz".to_string()],
                vec![
                    "http://[::1]:28001/healthz".to_string(),
                    "http://127.0.0.1:28001/healthz".to_string(),
                ],
            ]
        );
        assert_eq!(health_check_hosts("::1"), vec!["[::1]".to_string()]);
        assert_eq!(health_check_hosts("127.0.0.1"), vec!["127.0.0.1".to_string()]);
    }

    #[test]
    fn restore_db_backup_cleans_wal_shm_preserves_key_and_backup_and_rollback_decision() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-db-restore-{}-{}",
            std::process::id(),
            now_u64()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("subgate.db");
        let wal_path = dir.join("subgate.db-wal");
        let shm_path = dir.join("subgate.db-shm");
        let journal_path = dir.join("subgate.db-journal");
        let key_path = dir.join("db.key");
        let backup_path = dir.join("self-update-backup-1.db");

        fs::write(&db_path, b"corrupted").unwrap();
        fs::write(&wal_path, b"wal").unwrap();
        fs::write(&shm_path, b"shm").unwrap();
        fs::write(&journal_path, b"journal").unwrap();
        fs::write(&key_path, b"secret-key").unwrap();
        fs::write(&backup_path, b"good-backup").unwrap();

        assert_eq!(
            restore_db_backup(&backup_path, &db_path).unwrap(),
            None
        );
        assert_eq!(fs::read(&db_path).unwrap(), b"good-backup");
        assert!(!wal_path.exists());
        assert!(!shm_path.exists());
        assert!(!journal_path.exists());
        assert_eq!(fs::read(&key_path).unwrap(), b"secret-key");
        assert!(backup_path.exists());

        assert_eq!(
            decide_rollback_outcome(true, true, true, true),
            RollbackOutcome::RolledBack
        );
        assert!(matches!(
            decide_rollback_outcome(true, true, true, false),
            RollbackOutcome::Failed(_)
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn helper_retryable_failure_keeps_non_terminal_until_attempts_exhausted() {
        let mut st = SelfUpdateStatus::idle();
        st.phase = "inspecting".into();

        for attempt in 1..HELPER_MAX_ATTEMPTS {
            let code = record_helper_retryable_failure(
                &mut st,
                attempt,
                "transient error",
                "更新助手连接 Docker 失败：transient error".into(),
                true,
            );
            assert_eq!(code, 1);
            assert!(!is_terminal_phase(&st.phase));
        }

        let final_code = record_helper_retryable_failure(
            &mut st,
            HELPER_MAX_ATTEMPTS,
            "transient error",
            "更新助手连接 Docker 失败：transient error".into(),
            true,
        );
        assert_eq!(final_code, 0);
        assert_eq!(st.phase, "failed");

        let mut st_403 = SelfUpdateStatus::idle();
        st_403.phase = "inspecting".into();
        let forbidden_code = record_helper_retryable_failure(
            &mut st_403,
            1,
            "HTTP 403",
            "读取旧容器配置失败：HTTP 403".into(),
            false,
        );
        assert_eq!(forbidden_code, 0);
        assert_eq!(st_403.phase, "failed");
    }

    #[test]
    fn helper_container_is_active_handles_restarting_created_and_exited_states() {
        assert!(helper_container_is_active(&json!({
            "State": { "Running": true, "Restarting": false, "Status": "running" }
        })));
        assert!(helper_container_is_active(&json!({
            "State": { "Running": false, "Restarting": true, "Status": "restarting" }
        })));
        assert!(helper_container_is_active(&json!({
            "State": { "Running": false, "Restarting": false, "Status": "created" }
        })));
        assert!(!helper_container_is_active(&json!({
            "State": { "Running": false, "Restarting": false, "Status": "exited", "ExitCode": 2 }
        })));
        assert!(!helper_container_is_active(&json!({
            "State": { "Running": false, "Restarting": false, "Status": "dead", "ExitCode": 137 }
        })));
    }

    #[test]
    fn recreate_container_spec_avoids_duplicate_tmpfs() {
        let mut old = sample_old_inspect();
        old["HostConfig"]["Tmpfs"] = json!({ "/tmp": "rw,size=64m" });
        old["Mounts"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "Type": "tmpfs", "Destination": "/tmp", "RW": true }));
        old["HostConfig"]["NetworkMode"] = json!("host");

        let spec =
            build_recreated_container_spec(&old, "ghcr.io/geekmus/subgate:2026.12.28").unwrap();
        assert_eq!(
            spec.pointer("/HostConfig/Tmpfs//tmp")
                .or_else(|| spec.pointer("/HostConfig/Tmpfs").and_then(|v| v.get("/tmp")))
                .and_then(Value::as_str),
            Some("rw,size=64m")
        );
        assert!(spec.pointer("/HostConfig/Mounts").is_none());
        let binds = spec
            .pointer("/HostConfig/Binds")
            .and_then(Value::as_array)
            .unwrap();
        assert!(!binds.iter().any(|b| b.as_str().unwrap_or_default().contains(":/tmp")));
        assert_eq!(
            spec.pointer("/HostConfig/NetworkMode").and_then(Value::as_str),
            Some("host")
        );
        assert!(spec.get("NetworkingConfig").is_none());
    }

    #[test]
    fn recreate_container_spec_converts_binds_volumes_ro_and_drops_host_config_mounts() {
        let mut old = sample_old_inspect();
        // Simulate an older self-updated container that still carried HostConfig.Mounts
        old["HostConfig"]["Mounts"] = json!([
            { "Type": "bind", "Source": "/srv/subgate/data", "Target": "/data", "ReadOnly": false }
        ]);
        old["HostConfig"]["Tmpfs"] = json!({ "/tmp": "rw,size=64m" });
        old["Mounts"] = json!([
            {
                "Type": "bind",
                "Source": "/root/subgate",
                "Destination": "/data",
                "RW": true,
                "Propagation": "rprivate"
            },
            {
                "Type": "bind",
                "Source": "/etc/localtime",
                "Destination": "/etc/localtime",
                "RW": false,
                "Propagation": "rprivate"
            },
            {
                "Type": "bind",
                "Source": "/mnt/shared",
                "Destination": "/mnt/shared",
                "RW": true,
                "Propagation": "rslave"
            },
            {
                "Type": "volume",
                "Name": "subgate_named_vol",
                "Source": "/var/lib/docker/volumes/subgate_named_vol/_data",
                "Destination": "/var/lib/named",
                "RW": false
            },
            {
                "Type": "volume",
                "Name": "anon_vol_1234",
                "Source": "/var/lib/docker/volumes/anon_vol_1234/_data",
                "Destination": "/var/cache/anon",
                "RW": true
            },
            {
                "Type": "tmpfs",
                "Destination": "/tmp",
                "RW": true
            },
            {
                "Type": "tmpfs",
                "Destination": "/run/subgate",
                "RW": false
            }
        ]);

        let spec =
            build_recreated_container_spec(&old, "ghcr.io/geekmus/subgate:latest").unwrap();
        // HostConfig.Mounts must be absent so DPanel does not see both Binds and Mounts
        assert!(spec.pointer("/HostConfig/Mounts").is_none());
        let binds = spec
            .pointer("/HostConfig/Binds")
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(
            binds,
            &vec![
                Value::String("/root/subgate:/data".into()),
                Value::String("/etc/localtime:/etc/localtime:ro".into()),
                Value::String("/mnt/shared:/mnt/shared:rw,rslave".into()),
                Value::String("subgate_named_vol:/var/lib/named:ro".into()),
                Value::String("anon_vol_1234:/var/cache/anon".into()),
            ]
        );
        // Existing Tmpfs entry preserved; new tmpfs entry merged without duplication
        let tmpfs = spec
            .pointer("/HostConfig/Tmpfs")
            .and_then(Value::as_object)
            .unwrap();
        assert_eq!(tmpfs.get("/tmp").and_then(Value::as_str), Some("rw,size=64m"));
        assert_eq!(tmpfs.get("/run/subgate").and_then(Value::as_str), Some("ro"));
        assert_eq!(tmpfs.len(), 2);
    }

    #[test]
    fn network_mode_validation_rejects_shared_namespaces_and_preserves_valid_modes() {
        // 1. container:<id> rejected in capability probe, recreate spec, and helper spec
        let mut cap_container = valid_standalone_input();
        cap_container.network_mode = "container:0123456789ab".into();
        let cap = evaluate_capability(&cap_container);
        assert!(!cap.available);
        assert!(cap.reason.contains("container:/service:"));

        let mut old_container_net = sample_old_inspect();
        old_container_net["HostConfig"]["NetworkMode"] = json!("container:0123456789ab");
        let err = build_recreated_container_spec(
            &old_container_net,
            "ghcr.io/geekmus/subgate:2026.12.28",
        )
        .unwrap_err();
        assert!(err.contains("container:/service:"));
        assert!(build_helper_container_spec(
            &old_container_net,
            "sha256:targetimgid",
            "unix:///var/run/docker.sock",
            None,
            Path::new("/data"),
            "/data/subgate.db",
            Path::new("/data/self-update.json"),
            1_700_000_000,
        )
        .is_err());

        // 2. service:<name> rejected in capability probe, recreate spec, and helper spec
        let mut cap_service = valid_standalone_input();
        cap_service.network_mode = "service:vpn".into();
        let cap = evaluate_capability(&cap_service);
        assert!(!cap.available);
        assert!(cap.reason.contains("container:/service:"));

        let mut old_service_net = sample_old_inspect();
        old_service_net["HostConfig"]["NetworkMode"] = json!("service:vpn");
        assert!(build_recreated_container_spec(
            &old_service_net,
            "ghcr.io/geekmus/subgate:2026.12.28",
        )
        .is_err());
        assert!(build_helper_container_spec(
            &old_service_net,
            "sha256:targetimgid",
            "http://docker-proxy:2375",
            None,
            Path::new("/data"),
            "/data/subgate.db",
            Path::new("/data/self-update.json"),
            1_700_000_000,
        )
        .is_err());

        // 3. host and none preserved with HostConfig.NetworkMode intact and no NetworkingConfig
        for mode in ["host", "none"] {
            let mut cap_in = valid_standalone_input();
            cap_in.network_mode = mode.into();
            assert!(evaluate_capability(&cap_in).available);

            let mut old = sample_old_inspect();
            old["HostConfig"]["NetworkMode"] = json!(mode);
            let spec =
                build_recreated_container_spec(&old, "ghcr.io/geekmus/subgate:2026.12.28").unwrap();
            assert_eq!(
                spec.pointer("/HostConfig/NetworkMode").and_then(Value::as_str),
                Some(mode)
            );
            assert!(spec.get("NetworkingConfig").is_none());
        }

        // 4. Custom network name preserved
        let mut old_custom = sample_old_inspect();
        old_custom["HostConfig"]["NetworkMode"] = json!("subgate_net");
        let spec_custom =
            build_recreated_container_spec(&old_custom, "ghcr.io/geekmus/subgate:2026.12.28")
                .unwrap();
        assert_eq!(
            spec_custom
                .pointer("/HostConfig/NetworkMode")
                .and_then(Value::as_str),
            Some("subgate_net")
        );
        assert!(spec_custom
            .pointer("/NetworkingConfig/EndpointsConfig/subgate_net")
            .is_some());

        // 5. default maps to bridge as primary network while preserving HostConfig.NetworkMode
        let mut old_default = sample_old_inspect();
        old_default["HostConfig"]["NetworkMode"] = json!("default");
        old_default["NetworkSettings"]["Networks"] = json!({
            "bridge": {
                "Aliases": ["0123456789ab", "subgate-bridge"],
                "IPAMConfig": { "IPv4Address": "172.17.0.5" }
            },
            "alpha_extra": {
                "Aliases": ["extra-alias"]
            }
        });
        let spec_default =
            build_recreated_container_spec(&old_default, "ghcr.io/geekmus/subgate:2026.12.28")
                .unwrap();
        assert_eq!(
            spec_default
                .pointer("/HostConfig/NetworkMode")
                .and_then(Value::as_str),
            Some("default")
        );
        let ep_map = spec_default
            .pointer("/NetworkingConfig/EndpointsConfig")
            .and_then(Value::as_object)
            .unwrap();
        assert_eq!(ep_map.len(), 1);
        assert!(ep_map.contains_key("bridge"));
        assert_eq!(
            ep_map["bridge"]
                .pointer("/IPAMConfig/IPv4Address")
                .and_then(Value::as_str),
            Some("172.17.0.5")
        );
    }

    #[test]
    fn read_state_file_reports_failed_when_corrupted() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-corrupt-state-{}-{}",
            std::process::id(),
            now_u64()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(SELF_UPDATE_STATE_FILENAME);
        assert_eq!(read_state_file(&path).phase, "idle");

        fs::write(&path, b"{truncated json").unwrap();
        let loaded = read_state_file(&path);
        assert_eq!(loaded.phase, "corrupted");
        assert!(!is_terminal_phase(&loaded.phase));
        assert!(loaded.error.as_deref().is_some_and(|e| !e.is_empty()));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_dir_writable_cleans_up_probe_files_without_leaking() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-write-probe-test-{}-{}",
            std::process::id(),
            now_u64()
        ));
        fs::create_dir_all(&dir).unwrap();
        assert!(check_dir_writable(&dir));
        assert!(check_dir_writable(&dir));
        let remaining: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert!(
            remaining.is_empty(),
            "probe files should be removed after closing handle"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_network_containers_split_primary_and_extra_networks() {
        let mut old = sample_old_inspect();
        old["HostConfig"]["NetworkMode"] = json!("net_b");
        old["NetworkSettings"]["Networks"] = json!({
            "net_a": {
                "Aliases": ["0123456789ab", "alias-a"],
                "IPAMConfig": { "IPv4Address": "172.28.1.10" }
            },
            "net_b": {
                "Aliases": ["0123456789ab", "alias-b"],
                "IPAMConfig": { "IPv4Address": "172.28.2.20" }
            }
        });

        let spec =
            build_recreated_container_spec(&old, "ghcr.io/geekmus/subgate:2026.12.28").unwrap();
        let ep_map = spec
            .pointer("/NetworkingConfig/EndpointsConfig")
            .and_then(Value::as_object)
            .unwrap();
        assert_eq!(ep_map.len(), 1);
        assert!(ep_map.contains_key("net_b"));
        assert_eq!(
            ep_map["net_b"]
                .pointer("/IPAMConfig/IPv4Address")
                .and_then(Value::as_str),
            Some("172.28.2.20")
        );

        let (primary, extras) = extract_recreate_networks(&old);
        assert_eq!(primary.as_ref().map(|(n, _)| n.as_str()), Some("net_b"));
        assert_eq!(extras.len(), 1);
        assert_eq!(extras[0].0, "net_a");
        assert_eq!(
            extras[0]
                .1
                .pointer("/IPAMConfig/IPv4Address")
                .and_then(Value::as_str),
            Some("172.28.1.10")
        );

        let helper_spec = build_helper_container_spec(
            &old,
            "sha256:targetimgid",
            "http://docker-proxy:2375",
            None,
            Path::new("/data"),
            "/data/subgate.db",
            Path::new("/data/self-update.json"),
            1_700_000_000,
        )
        .unwrap();
        let helper_eps = helper_spec
            .pointer("/NetworkingConfig/EndpointsConfig")
            .and_then(Value::as_object)
            .unwrap();
        assert_eq!(helper_eps.len(), 1);
        assert!(helper_eps.contains_key("net_b"));
        let (helper_primary, helper_extras) = extract_helper_networks(&old);
        assert_eq!(helper_primary.as_deref(), Some("net_b"));
        assert_eq!(helper_extras, vec!["net_a".to_string()]);
    }

    #[test]
    fn helper_spec_never_exposes_docker_url_credentials_in_env() {
        assert!(!docker_url_has_credentials("unix:///var/run/docker.sock"));
        assert!(!docker_url_has_credentials("http://docker-proxy:2375"));
        assert!(docker_url_has_credentials("http://admin:s3cr3t@docker-proxy:2375"));
        assert!(docker_url_has_credentials("tcp://admin:s3cr3t@10.0.0.5:2375"));

        let old = sample_old_inspect();
        let url_file = Path::new("/data/.self-update-docker-url-1700000000");
        let spec = build_helper_container_spec(
            &old,
            "sha256:targetimgid",
            "http://admin:s3cr3t@docker-proxy:2375",
            Some(url_file),
            Path::new("/data"),
            "/data/subgate.db",
            Path::new("/data/self-update.json"),
            1_700_000_000,
        )
        .unwrap();
        let env_list: Vec<&str> = spec
            .get("Env")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(!env_list.iter().any(|e| e.contains("s3cr3t") || e.starts_with("DOCKER_API_URL=")));
        let cmd_list: Vec<&str> = spec
            .get("Cmd")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(cmd_list.contains(&"--docker-url-file"));
        assert!(cmd_list.contains(&"/data/.self-update-docker-url-1700000000"));
    }

    #[tokio::test]
    async fn self_update_endpoints_require_admin_auth() {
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

        let cap_res =
            capability_handler(State(state.clone()), HeaderMap::new(), Query(CapabilityQuery::default()))
                .await;
        assert_eq!(cap_res.status(), StatusCode::UNAUTHORIZED);
        let st_res = status_handler(State(state.clone()), HeaderMap::new()).await;
        assert_eq!(st_res.status(), StatusCode::UNAUTHORIZED);
        let start_res = start_handler(State(state.clone()), HeaderMap::new()).await;
        assert_eq!(start_res.status(), StatusCode::UNAUTHORIZED);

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
        let r1 = client
            .get(format!("http://{addr}/api/admin/version/self-update/capability"))
            .send()
            .await
            .expect("request capability");
        assert_eq!(r1.status(), StatusCode::UNAUTHORIZED);
        let r2 = client
            .get(format!("http://{addr}/api/admin/version/self-update/status"))
            .send()
            .await
            .expect("request status");
        assert_eq!(r2.status(), StatusCode::UNAUTHORIZED);
        let r3 = client
            .post(format!("http://{addr}/api/admin/version/self-update/start"))
            .send()
            .await
            .expect("request start");
        assert_eq!(r3.status(), StatusCode::UNAUTHORIZED);
        server.abort();
    }

    #[test]
    fn localize_self_update_status_translates_steps_and_error_in_english() {
        let mut status = SelfUpdateStatus::idle();
        status.push_step("inspecting", "已完成镜像拉取与数据库备份，准备启动更新助手（ghcr.io/geekmus/subgate:2026.12.28）");
        status.push_step("rolling_back", "已从备份恢复数据库（保留备份文件与 db.key）");
        status.push_step("failed", "启动更新助手容器失败：timeout");
        status.error = Some("更新状态文件损坏或无法解析，请检查容器状态与数据目录".to_string());

        let mut zh_copy = status.clone();
        crate::i18n::with_locale_sync(crate::i18n::Locale::Zh, || {
            localize_self_update_status(&mut zh_copy);
        });
        assert_eq!(zh_copy.steps[0].message, "已完成镜像拉取与数据库备份，准备启动更新助手（ghcr.io/geekmus/subgate:2026.12.28）");
        assert_eq!(
            zh_copy.error.as_deref(),
            Some("更新状态文件损坏或无法解析，请检查容器状态与数据目录")
        );

        let mut en_copy = status.clone();
        crate::i18n::with_locale_sync(crate::i18n::Locale::En, || {
            localize_self_update_status(&mut en_copy);
        });
        assert_ne!(en_copy.steps[0].message, status.steps[0].message);
        assert_ne!(en_copy.steps[1].message, status.steps[1].message);
        assert_ne!(en_copy.steps[2].message, status.steps[2].message);
        assert!(en_copy.steps[2].message.contains("timeout"));
        assert_ne!(en_copy.error, status.error);
        // No leftover Chinese characters in localized English fields.
        let has_han = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        assert!(!has_han(en_copy.error.as_deref().unwrap()));
        for step in &en_copy.steps {
            assert!(!has_han(&step.message), "untranslated step: {}", step.message);
        }
    }

    #[test]
    fn write_state_atomic_rapid_calls_never_collide_or_leak_temp_files() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-state-atomic-seq-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        fs::create_dir_all(&dir).unwrap();
        let state_path = dir.join("self-update.json");

        for i in 0..8 {
            let mut st = SelfUpdateStatus::idle();
            st.phase = "inspecting".into();
            st.push_step("inspecting", format!("step-{i}"));
            write_state_atomic(&state_path, &st).unwrap();
        }

        let loaded = read_state_file(&state_path);
        assert_eq!(loaded.phase, "inspecting");
        assert_eq!(loaded.steps.last().map(|s| s.message.as_str()), Some("step-7"));

        let leftover_temps: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftover_temps.is_empty(), "leftover temp files: {leftover_temps:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_recreate_networks_preserves_primary_connect_list_aliases_and_static_ipam() {
        let mut old = sample_old_inspect();
        old["HostConfig"]["NetworkMode"] = json!("backend");
        old["NetworkSettings"]["Networks"] = json!({
            "mgmt": {
                "Aliases": ["0123456789ab", "subgate-mgmt"],
                "IPAMConfig": {
                    "IPv4Address": "10.20.30.40",
                    "IPv6Address": "fd00:20::40"
                }
            },
            "backend": {
                "Aliases": [
                    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "0123456789ab",
                    "subgate-backend"
                ],
                "IPAMConfig": {
                    "IPv4Address": "172.30.0.10"
                }
            },
            "frontend": {
                "Aliases": ["subgate-edge"],
                "IPAMConfig": {
                    "IPv4Address": "172.31.0.20"
                }
            }
        });

        let (primary, extras): NetworkEndpointPlan = extract_recreate_networks(&old);

        let (primary_name, primary_ep) = primary.expect("primary network should be returned");
        assert_eq!(primary_name, "backend");
        assert_eq!(
            primary_ep.pointer("/IPAMConfig/IPv4Address").and_then(Value::as_str),
            Some("172.30.0.10")
        );
        assert_eq!(primary_ep["Aliases"], json!(["subgate-backend"]));

        let extra_names: Vec<&str> = extras.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(extra_names, vec!["frontend", "mgmt"]);

        assert_eq!(
            extras[0].1.pointer("/IPAMConfig/IPv4Address").and_then(Value::as_str),
            Some("172.31.0.20")
        );
        assert_eq!(extras[0].1["Aliases"], json!(["subgate-edge"]));

        assert_eq!(
            extras[1].1.pointer("/IPAMConfig/IPv4Address").and_then(Value::as_str),
            Some("10.20.30.40")
        );
        assert_eq!(
            extras[1].1.pointer("/IPAMConfig/IPv6Address").and_then(Value::as_str),
            Some("fd00:20::40")
        );
        assert_eq!(extras[1].1["Aliases"], json!(["subgate-mgmt"]));
    }

    #[test]
    fn docker_endpoint_candidates_fallback_to_unix_socket_only() {
        // Configured unreachable TCP endpoint falls back to DOCKER_HOST unix socket then detected local socket.
        let candidates = build_docker_endpoint_candidates(
            Some("http://subgate-docker-proxy:2375"),
            Some("unix:///var/run/docker.sock"),
            Some("unix:///var/run/docker.sock"),
        );
        assert_eq!(
            candidates,
            vec![
                "http://subgate-docker-proxy:2375".to_string(),
                "unix:///var/run/docker.sock".to_string(),
            ]
        );

        // Non-unix DOCKER_HOST is never added as an automatic fallback; only local detected socket is appended.
        let tcp_host_ignored = build_docker_endpoint_candidates(
            Some("http://subgate-docker-proxy:2375"),
            Some("tcp://10.0.0.2:2375"),
            Some("unix:///run/docker.sock"),
        );
        assert_eq!(
            tcp_host_ignored,
            vec![
                "http://subgate-docker-proxy:2375".to_string(),
                "unix:///run/docker.sock".to_string(),
            ]
        );

        // Empty configured endpoint directly uses unix DOCKER_HOST and detected socket without duplicates.
        let local_only = build_docker_endpoint_candidates(
            None,
            Some("unix:///custom/docker.sock"),
            Some("unix:///var/run/docker.sock"),
        );
        assert_eq!(
            local_only,
            vec![
                "unix:///custom/docker.sock".to_string(),
                "unix:///var/run/docker.sock".to_string(),
            ]
        );
    }

    #[tokio::test]
    async fn connect_docker_endpoints_falls_back_and_redacts_credentials() {
        let app = axum::Router::new().route(
            "/version",
            axum::routing::get(|| async { axum::Json(json!({ "ApiVersion": "1.44" })) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let candidates = vec![
            "http://admin:supersecret@127.0.0.1:1".to_string(),
            format!("http://{addr}"),
        ];
        let http = crate::converters::direct_http();
        let connected = connect_docker_endpoints(&candidates, &http).await.unwrap();
        assert_eq!(connected.endpoint, format!("http://{addr}"));
        let fallback_from = connected.fallback_from.expect("should record fallback source");
        assert!(!fallback_from.contains("supersecret"), "credentials must be redacted: {fallback_from}");
        assert!(fallback_from.contains("127.0.0.1:1"));

        let mut input = valid_standalone_input();
        input.docker_endpoint = "unix:///var/run/docker.sock".into();
        input.docker_fallback_from = Some(fallback_from);
        let cap = evaluate_capability(&input);
        assert!(cap.available);
        assert_eq!(cap.docker_endpoint, "unix:///var/run/docker.sock");
        assert!(cap.docker_fallback_note.contains("unix:///var/run/docker.sock"));
        assert!(!cap.docker_fallback_note.contains("supersecret"));

        server.abort();
    }

    #[test]
    fn parse_container_id_from_mountinfo_handles_cgroupv2_private_namespace() {
        // Under cgroup v2 + CgroupnsMode=private, /proc/self/cgroup only contains "0::/".
        assert_eq!(parse_container_id_from_cgroup("0::/
"), None);

        let cid = "5026e7235d56e9831a0adcf083b687fc58a68339be32827d44de2d5c8175f36d";
        let mountinfo = format!(
            "742 718 0:45 / / rw,relatime - overlay overlay rw
             755 742 253:0 /docker/containers/{cid}/resolv.conf /etc/resolv.conf rw,relatime - ext4 /dev/vda1 rw
             756 742 253:0 /docker/containers/{cid}/hostname /etc/hostname rw,relatime - ext4 /dev/vda1 rw
"
        );
        assert_eq!(
            parse_container_id_from_mountinfo(&mountinfo).as_deref(),
            Some(cid)
        );
    }

    #[test]
    fn find_self_container_id_from_list_matches_short_id_prefix_and_hostname_fallback() {
        let full_id = "5026e7235d56e9831a0adcf083b687fc58a68339be32827d44de2d5c8175f36d";
        let containers = vec![
            json!({
                "Id": full_id,
                "Names": ["/subgate"],
                "Image": "ghcr.io/geekmus/subgate:latest",
                "Mounts": [{ "Destination": "/data" }]
            }),
            json!({
                "Id": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "Names": ["/nginx"],
                "Image": "nginx:latest",
                "Mounts": []
            }),
        ];

        // 12-char short ID prefix matches uniquely
        assert_eq!(
            find_self_container_id_from_list(&containers, &["5026e7235d56".to_string()]).as_deref(),
            Some(full_id)
        );

        // DPanel scenario: HOSTNAME (0f6cffea1544) differs from container ID prefix (5026e7235d56)
        assert_eq!(
            find_self_container_id_from_list(&containers, &["0f6cffea1544".to_string()]),
            None
        );
        let subgate_ids = filter_subgate_candidate_ids(&containers, Path::new("/data"));
        assert_eq!(subgate_ids, vec![full_id.to_string()]);

        let inspected = vec![json!({
            "Id": full_id,
            "Name": "/subgate",
            "Config": {
                "Hostname": "0f6cffea1544",
                "Image": "ghcr.io/geekmus/subgate:latest"
            }
        })];
        let matched = match_self_inspect_by_hostname(&inspected, "0f6cffea1544")
            .expect("should match uniquely by Config.Hostname");
        assert_eq!(matched.get("Id").and_then(Value::as_str), Some(full_id));

        // Ambiguous duplicate hostname must return None rather than guessing
        let duplicated = vec![inspected[0].clone(), inspected[0].clone()];
        assert!(match_self_inspect_by_hostname(&duplicated, "0f6cffea1544").is_none());
    }

    #[test]
    fn evaluate_capability_distinguishes_in_container_unknown_id_from_host() {
        let mut unknown_container = valid_standalone_input();
        unknown_container.in_container = true;
        unknown_container.container_id.clear();
        let cap = evaluate_capability(&unknown_container);
        assert!(!cap.available);
        assert!(cap.in_container);
        assert_eq!(cap.mode, "container");
        assert!(cap.reason.contains("容器内"));
        assert!(!cap.reason.contains("非容器"));

        let mut host = valid_standalone_input();
        host.in_container = false;
        host.container_id.clear();
        let host_cap = evaluate_capability(&host);
        assert!(!host_cap.available);
        assert!(!host_cap.in_container);
        assert_eq!(host_cap.mode, "host");
        assert!(host_cap.reason.contains("未在容器环境"));
    }

    #[test]
    fn restore_db_backup_rejects_path_traversal_wrong_filename_and_symlinks() {
        let base = std::env::temp_dir().join(format!(
            "subgate-backup-validate-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        let data_dir = base.join("data");
        let outside_dir = base.join("outside");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        let db_path = data_dir.join("subgate.db");
        let key_path = data_dir.join("db.key");
        let outside_backup = outside_dir.join("self-update-backup-999.db");
        fs::write(&db_path, b"orig-db").unwrap();
        fs::write(&key_path, b"secret-key").unwrap();
        fs::write(&outside_backup, b"evil-db").unwrap();

        // 1. Path traversal outside data_dir is rejected
        let traversal = data_dir.join("..").join("outside").join("self-update-backup-999.db");
        assert!(restore_db_backup(&traversal, &db_path).is_err());
        assert_eq!(fs::read(&db_path).unwrap(), b"orig-db");

        // 2. Non-backup file in same dir (e.g. db.key) is rejected
        assert!(restore_db_backup(&key_path, &db_path).is_err());
        assert_eq!(fs::read(&db_path).unwrap(), b"orig-db");

        // 3. Symlink inside data_dir pointing outside is rejected on Unix
        #[cfg(unix)]
        {
            let link_path = data_dir.join("self-update-backup-link.db");
            std::os::unix::fs::symlink(&outside_backup, &link_path).unwrap();
            assert!(restore_db_backup(&link_path, &db_path).is_err());
            assert_eq!(fs::read(&db_path).unwrap(), b"orig-db");
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn cleanup_helper_docker_url_file_removes_stale_credential_file() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-cred-cleanup-{}-{}",
            std::process::id(),
            crate::db::now_ms()
        ));
        fs::create_dir_all(&dir).unwrap();
        let ts = 1_700_000_123u64;
        let cred_file = dir.join(format!(".self-update-docker-url-{ts}"));
        write_helper_docker_url_file(&cred_file, "http://admin:secret@proxy:2375").unwrap();
        assert!(cred_file.exists());

        cleanup_helper_docker_url_file(&dir, Some(ts));
        assert!(!cred_file.exists());

        // Safe no-op when already removed or started_at is None
        cleanup_helper_docker_url_file(&dir, Some(ts));
        cleanup_helper_docker_url_file(&dir, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_dual_port_health_targets_sanitizes_malformed_and_ssrf_env_values() {
        let env = vec![
            "HOST=169.254.169.254".to_string(),
            "PORT=27100 --post-file=/data/db.key".to_string(),
            "ADMIN_HOST=evil.example.com/path".to_string(),
            "ADMIN_PORT=0".to_string(),
        ];
        assert_eq!(
            build_dual_port_health_targets(&env),
            vec![
                vec!["http://127.0.0.1:27100/healthz".to_string()],
                vec!["http://127.0.0.1:27101/healthz".to_string()],
            ]
        );
        assert_eq!(health_check_hosts("fe80::1"), vec!["127.0.0.1".to_string()]);
        assert_eq!(health_check_hosts("localhost"), vec!["127.0.0.1".to_string()]);
    }

    #[test]
    fn http_health_targets_use_container_network_ip_host_loopback_and_none_fallback() {
        let loopback = vec![
            vec!["http://127.0.0.1:27100/healthz".to_string()],
            vec!["http://127.0.0.1:27101/healthz".to_string()],
        ];

        // Bridge/custom network: probe container IP directly without docker exec
        let bridge_inspect = json!({
            "HostConfig": { "NetworkMode": "subgate_net" },
            "NetworkSettings": {
                "Networks": {
                    "subgate_net": { "IPAddress": "172.28.0.12" }
                }
            }
        });
        assert_eq!(
            build_http_health_targets_for_container(&bridge_inspect, &loopback),
            Some(vec![
                vec!["http://172.28.0.12:27100/healthz".to_string()],
                vec!["http://172.28.0.12:27101/healthz".to_string()],
            ])
        );

        // Host network: helper shares host network and probes loopback directly
        let host_inspect = json!({
            "HostConfig": { "NetworkMode": "host" },
            "NetworkSettings": { "Networks": { "host": {} } }
        });
        assert_eq!(
            build_http_health_targets_for_container(&host_inspect, &loopback),
            Some(loopback.clone())
        );

        // None network: returns None to signal exec fallback
        let none_inspect = json!({
            "HostConfig": { "NetworkMode": "none" },
            "NetworkSettings": { "Networks": { "none": {} } }
        });
        assert_eq!(
            build_http_health_targets_for_container(&none_inspect, &loopback),
            None
        );
    }

    #[test]
    fn recreate_container_verifies_tag_id_and_keeps_pullable_tag_in_spec() {
        let tag = "ghcr.io/geekmus/subgate:latest";
        let expected_id = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let drifted_id = "sha256:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

        let matching_inspect = json!({ "Id": expected_id });
        let verified = verify_recreate_image_tag(tag, Some(expected_id), &matching_inspect).unwrap();
        assert_eq!(verified, tag);

        let old = sample_old_inspect();
        let spec = build_recreated_container_spec(&old, &verified).unwrap();
        assert_eq!(spec.get("Image").and_then(Value::as_str), Some(tag));

        // Drifted tag (re-pushed in window) must fail verification and trigger rollback
        let drifted_inspect = json!({ "Id": drifted_id });
        let err = verify_recreate_image_tag(tag, Some(expected_id), &drifted_inspect).unwrap_err();
        assert!(err.contains("不一致"), "unexpected err: {err}");

        // Missing or non-hex expected ID / inspect ID must fail
        assert!(verify_recreate_image_tag(tag, None, &matching_inspect).is_err());
        assert!(verify_recreate_image_tag(tag, Some(expected_id), &json!({})).is_err());
        assert!(verify_recreate_image_tag(expected_id, Some(expected_id), &matching_inspect).is_err());
    }

    #[test]
    fn snapshot_stopped_db_captures_writes_committed_after_initial_backup() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-post-stop-snap-{}-{}",
            std::process::id(),
            now_u64()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("subgate.db");
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT); INSERT INTO kv VALUES ('a', 'initial');",
        )
        .unwrap();
        // Simulate write committed after initial backup, right before container stop
        conn.execute("INSERT INTO kv VALUES ('b', 'after_initial_backup')", [])
            .unwrap();
        drop(conn);

        let stopped_backup = dir.join("self-update-backup-1700000000-stopped.db");
        snapshot_stopped_db(&db_path, &stopped_backup).unwrap();

        // Simulate corrupted/mutated DB during failed new container run, then restore from stopped snapshot
        let conn2 = rusqlite::Connection::open(&db_path).unwrap();
        conn2.execute("DELETE FROM kv", []).unwrap();
        drop(conn2);

        restore_db_backup(&stopped_backup, &db_path).unwrap();

        let verify = rusqlite::Connection::open(&db_path).unwrap();
        let val: String = verify
            .query_row("SELECT v FROM kv WHERE k = 'b'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(val, "after_initial_backup");
        drop(verify);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_mode_rejects_even_when_docker_connected_and_container_id_present() {
        let mut input = valid_standalone_input();
        input.in_container = false;
        let cap = evaluate_capability(&input);
        assert!(!cap.available);
        assert!(!cap.in_container);
        assert_eq!(cap.mode, "host");
    }

    #[test]
    fn classify_old_container_running_treats_inspect_error_and_missing_state_as_unknown() {
        let running = json!({ "State": { "Running": true } });
        let stopped = json!({ "State": { "Running": false } });
        let malformed = json!({ "State": {} });

        assert_eq!(
            classify_old_container_running(Ok(Some(&running))),
            OldContainerRunningState::Running
        );
        assert_eq!(
            classify_old_container_running(Ok(Some(&stopped))),
            OldContainerRunningState::NotRunning
        );
        assert_eq!(
            classify_old_container_running(Ok(Some(&malformed))),
            OldContainerRunningState::Unknown
        );
        assert_eq!(
            classify_old_container_running(Ok(None)),
            OldContainerRunningState::Unknown
        );
        assert_eq!(
            classify_old_container_running(Err("docker timeout")),
            OldContainerRunningState::Unknown
        );
        assert!(matches!(
            decide_rollback_outcome(false, true, true, true),
            RollbackOutcome::Failed(reason) if reason.contains("数据库备份恢复失败")
        ));
    }

    #[test]
    fn db_path_outside_data_dir_is_rejected_at_capability_probe() {
        let data_dir = Path::new("/data");
        assert!(is_db_path_within_data_dir("/data/subgate.db", data_dir));
        assert!(is_db_path_within_data_dir(":memory:", data_dir));
        assert!(!is_db_path_within_data_dir("/var/lib/subgate/subgate.db", data_dir));
        assert!(!is_db_path_within_data_dir("/data/../tmp/subgate.db", data_dir));

        let mut input = valid_standalone_input();
        input.db_outside_data_dir = true;
        let cap = evaluate_capability(&input);
        assert!(!cap.available);
        assert!(cap.reason.contains("DB_PATH"));
    }

    #[test]
    fn health_targets_for_inspect_rejects_unexposed_env_port_such_as_6379() {
        let mut inspect = sample_old_inspect();
        inspect["Config"]["Env"] = json!([
            "HOST=0.0.0.0",
            "PORT=6379",
            "ADMIN_HOST=0.0.0.0",
            "ADMIN_PORT=27101"
        ]);
        let targets = build_dual_port_health_targets_for_inspect(&inspect);
        let flattened: Vec<&str> = targets.iter().flatten().map(String::as_str).collect();
        assert!(!flattened.iter().any(|u| u.contains(":6379/")));
        assert!(flattened.contains(&"http://127.0.0.1:27100/healthz"));
        assert!(flattened.contains(&"http://127.0.0.1:27101/healthz"));

        // Explicitly exposed custom port is accepted
        inspect["Config"]["ExposedPorts"]["28100/tcp"] = json!({});
        inspect["Config"]["Env"] = json!([
            "HOST=0.0.0.0",
            "PORT=28100",
            "ADMIN_HOST=0.0.0.0",
            "ADMIN_PORT=27101"
        ]);
        let custom_targets = build_dual_port_health_targets_for_inspect(&inspect);
        assert!(custom_targets[0].contains(&"http://127.0.0.1:28100/healthz".to_string()));
    }

    #[test]
    fn select_stale_helper_container_ids_filters_by_role_label_and_inactive_state() {
        let containers = vec![
            json!({
                "Id": "helper-exited",
                "State": "exited",
                "Labels": { "subgate.role": "self-update-helper" }
            }),
            json!({
                "Id": "helper-created",
                "State": "created",
                "Labels": { "subgate.role": "self-update-helper" }
            }),
            json!({
                "Id": "helper-dead",
                "State": "dead",
                "Labels": { "subgate.role": "self-update-helper" }
            }),
            json!({
                "Id": "helper-running",
                "State": "running",
                "Labels": { "subgate.role": "self-update-helper" }
            }),
            json!({
                "Id": "helper-restarting",
                "State": "restarting",
                "Labels": { "subgate.role": "self-update-helper" }
            }),
            json!({
                "Id": "other-project-exited",
                "State": "exited",
                "Labels": { "subgate.role": "converter" }
            }),
            json!({
                "Id": "unlabeled-exited",
                "State": "exited",
                "Labels": {}
            }),
        ];
        assert_eq!(
            select_stale_helper_container_ids(&containers),
            vec![
                "helper-exited".to_string(),
                "helper-created".to_string(),
                "helper-dead".to_string(),
            ]
        );
    }

    #[test]
    fn helper_cleanup_watcher_decisions_cover_wait_remove_gone_and_give_up() {
        let running = json!({ "State": { "Running": true, "Status": "running" } });
        let restarting = json!({ "State": { "Running": false, "Restarting": true, "Status": "restarting" } });
        let exited = json!({ "State": { "Running": false, "Status": "exited" } });
        let created = json!({ "State": { "Running": false, "Status": "created" } });
        let dead = json!({ "State": { "Running": false, "Status": "dead" } });

        assert_eq!(
            classify_helper_container_state(Ok(Some(&running))),
            HelperContainerState::Active
        );
        assert_eq!(
            classify_helper_container_state(Ok(Some(&restarting))),
            HelperContainerState::Active
        );
        assert_eq!(
            classify_helper_container_state(Ok(Some(&exited))),
            HelperContainerState::Inactive
        );
        assert_eq!(
            classify_helper_container_state(Ok(Some(&created))),
            HelperContainerState::Inactive
        );
        assert_eq!(
            classify_helper_container_state(Ok(Some(&dead))),
            HelperContainerState::Inactive
        );
        assert_eq!(
            classify_helper_container_state(Ok(None)),
            HelperContainerState::NotFound
        );
        assert_eq!(
            classify_helper_container_state(Err(())),
            HelperContainerState::Unknown
        );

        // Sequence 1: active -> active -> exited => wait, wait, remove
        let seq_remove = [
            classify_helper_container_state(Ok(Some(&running))),
            classify_helper_container_state(Ok(Some(&running))),
            classify_helper_container_state(Ok(Some(&exited))),
        ];
        let decisions_remove: Vec<_> = seq_remove
            .iter()
            .enumerate()
            .map(|(i, st)| decide_helper_cleanup_step(*st, i, 5))
            .collect();
        assert_eq!(
            decisions_remove,
            vec![
                HelperCleanupDecision::Wait,
                HelperCleanupDecision::Wait,
                HelperCleanupDecision::RemoveNow,
            ]
        );

        // Sequence 2: active -> disappeared => wait, already gone
        let seq_gone = [
            classify_helper_container_state(Ok(Some(&running))),
            classify_helper_container_state(Ok(None)),
        ];
        let decisions_gone: Vec<_> = seq_gone
            .iter()
            .enumerate()
            .map(|(i, st)| decide_helper_cleanup_step(*st, i, 5))
            .collect();
        assert_eq!(
            decisions_gone,
            vec![
                HelperCleanupDecision::Wait,
                HelperCleanupDecision::AlreadyGone,
            ]
        );

        // Sequence 3: stays active/unknown until max_attempts => wait..., give up (never force-remove)
        let seq_hang = [
            HelperContainerState::Active,
            HelperContainerState::Unknown,
            HelperContainerState::Active,
        ];
        let decisions_hang: Vec<_> = seq_hang
            .iter()
            .enumerate()
            .map(|(i, st)| decide_helper_cleanup_step(*st, i, 3))
            .collect();
        assert_eq!(
            decisions_hang,
            vec![
                HelperCleanupDecision::Wait,
                HelperCleanupDecision::Wait,
                HelperCleanupDecision::GiveUp,
            ]
        );

        // Race-prevention check: watcher yields if a newer update or corrupted state replaced tracked target
        let mut fresh = SelfUpdateStatus::idle();
        fresh.phase = "committed".into();
        fresh.started_at = Some(1000);
        fresh.helper_container_id = Some("helper-old".into());
        assert!(!should_yield_helper_cleanup_watcher(
            &fresh,
            "helper-old",
            Some(1000)
        ));

        let mut newer = fresh.clone();
        newer.phase = "preparing".into();
        newer.started_at = Some(2000);
        newer.helper_container_id = Some("helper-new".into());
        assert!(should_yield_helper_cleanup_watcher(
            &newer,
            "helper-old",
            Some(1000)
        ));

        let mut corrupted = fresh.clone();
        corrupted.phase = "corrupted".into();
        assert!(should_yield_helper_cleanup_watcher(
            &corrupted,
            "helper-old",
            Some(1000)
        ));
    }

    #[test]
    fn background_run_guard_tracks_active_run_and_clears_on_drop() {
        assert!(!is_background_job_active(Some("run-alpha")));
        {
            let _guard = ActiveBackgroundGuard::register("run-alpha".to_string());
            assert!(is_background_job_active(Some("run-alpha")));
            assert!(!is_background_job_active(Some("run-beta")));
            assert!(is_background_job_active(None));
        }
        assert!(!is_background_job_active(Some("run-alpha")));
        assert!(!is_background_job_active(None));
    }

    #[tokio::test]
    async fn fail_background_update_persists_failed_phase_and_cleans_url_file() {
        let dir = std::env::temp_dir().join(format!(
            "subgate-self-update-bg-test-{}",
            crate::db::now_ms()
        ));
        fs::create_dir_all(&dir).unwrap();
        let state_path = dir.join(SELF_UPDATE_STATE_FILENAME);
        let url_file = dir.join(".self-update-docker-url-123");
        fs::write(&url_file, "http://proxy.test:2375").unwrap();
        let mut cfg = crate::config::ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        let state = AppState::new(cfg).unwrap();
        let mut status = SelfUpdateStatus::idle();
        status.push_step("preparing", "started");
        write_state_atomic(&state_path, &status).unwrap();

        fail_background_update(
            &state,
            &state_path,
            &mut status,
            Some(&url_file),
            "ghcr.io/geekmus/subgate:latest",
            "pull boom".to_string(),
            "拉取目标镜像失败：pull boom".to_string(),
        );
        let persisted = read_state_file(&state_path);
        assert_eq!(persisted.phase, "failed");
        assert_eq!(persisted.helper_running, Some(false));
        assert_eq!(persisted.error.as_deref(), Some("pull boom"));
        assert!(!url_file.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
