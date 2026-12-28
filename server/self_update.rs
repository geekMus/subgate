use std::collections::HashMap;
use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::AppState;
use crate::docker::DockerClient;

pub const OFFICIAL_IMAGE_REPO: &str = "ghcr.io/geekmus/subgate";
pub const SELF_UPDATE_STATE_FILENAME: &str = "self-update.json";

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
    pub manual_commands: SelfUpdateManualCommands,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SelfUpdateStatus {
    pub phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_image: Option<String>,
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
    pub attempts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl SelfUpdateStatus {
    pub fn idle() -> Self {
        Self {
            phase: "idle".to_string(),
            started_at: None,
            updated_at: None,
            target_image: None,
            target_digest: None,
            old_container_id: None,
            old_container_name: None,
            backup_container_name: None,
            backup_db_path: None,
            new_container_id: None,
            attempts: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProbeInput {
    pub docker_connected: bool,
    pub docker_error: String,
    pub in_container: bool,
    pub container_id: String,
    pub container_name: String,
    pub container_hostname: String,
    pub current_image: String,
    pub current_version: String,
    pub target_version: Option<String>,
    pub labels: HashMap<String, String>,
    pub auto_remove: bool,
    pub compose_service_replicas: usize,
    pub data_mounted: bool,
    pub data_writable: bool,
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
    } else if input.in_container && !input.container_id.is_empty() {
        "standalone"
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
    } else if !input.in_container || input.container_id.trim().is_empty() {
        (
            false,
            loc("无法识别当前 Subgate 容器（非容器运行或无权读取自身信息），请手动更新"),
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
    if let Ok(cgroup) = std::fs::read_to_string("/proc/self/cgroup")
        && (cgroup.contains("docker")
            || cgroup.contains("kubepods")
            || cgroup.contains("containerd"))
    {
        return true;
    }
    false
}

fn detect_self_container_candidates() -> Vec<String> {
    let mut candidates = Vec::new();
    if let Ok(hostname) = std::env::var("HOSTNAME") {
        let trimmed = hostname.trim();
        if !trimmed.is_empty() {
            candidates.push(trimmed.to_string());
        }
    }
    if let Ok(cgroup) = std::fs::read_to_string("/proc/self/cgroup")
        && let Some(id) = parse_container_id_from_cgroup(&cgroup)
        && !candidates.iter().any(|c| c == &id)
    {
        candidates.push(id);
    }
    candidates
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

fn check_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".subgate-write-probe-{}", crate::db::now_ms()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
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

fn check_data_mounted(inspect: &Value, data_dir: &Path) -> bool {
    let target = normalize_mount_path(&data_dir.to_string_lossy());
    let Some(mounts) = inspect.get("Mounts").and_then(Value::as_array) else {
        return false;
    };
    mounts.iter().any(|m| {
        m.get("Destination")
            .and_then(Value::as_str)
            .map(normalize_mount_path)
            .is_some_and(|dest| dest == target)
    })
}

fn resolve_docker_api_url(state: &AppState) -> String {
    if let Some(raw) = state.db.get_app_setting("converterSettings")
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && let Some(url) = val.get("dockerApiUrl").and_then(Value::as_str)
    {
        let trimmed = url.trim();
        if !trimmed.is_empty() {
            return crate::docker::resolve_docker_endpoint(trimmed);
        }
    }
    if !state.config.docker_api_url.trim().is_empty() {
        return crate::docker::resolve_docker_endpoint(&state.config.docker_api_url);
    }
    crate::docker::detected_local_docker_endpoint().unwrap_or_default()
}

pub async fn probe_self_update_capability(
    state: &AppState,
    target_version: Option<String>,
) -> SelfUpdateCapability {
    let current_version = env!("SUBGATE_VERSION").to_string();
    let in_container = detect_in_container_env();
    let data_dir = resolve_data_dir(state);
    let data_writable = check_dir_writable(&data_dir);

    let docker_url = resolve_docker_api_url(state);
    let http = crate::converters::direct_http();
    let docker = match DockerClient::connect(&docker_url, &http).await {
        Ok(client) => client,
        Err(err) => {
            return evaluate_capability(&ProbeInput {
                docker_connected: false,
                docker_error: err,
                in_container,
                current_version,
                target_version,
                data_writable,
                ..ProbeInput::default()
            });
        }
    };

    let mut self_inspect: Option<Value> = None;
    for candidate in detect_self_container_candidates() {
        if let Ok(info) = docker.inspect_container(&candidate).await {
            self_inspect = Some(info);
            break;
        }
    }

    let Some(inspect) = self_inspect else {
        return evaluate_capability(&ProbeInput {
            docker_connected: true,
            in_container,
            current_version,
            target_version,
            data_writable,
            ..ProbeInput::default()
        });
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

    let mut labels = HashMap::new();
    if let Some(map) = inspect.pointer("/Config/Labels").and_then(Value::as_object) {
        for (k, v) in map {
            if let Some(val) = v.as_str() {
                labels.insert(k.clone(), val.to_string());
            }
        }
    }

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
        if let Ok(list) = docker.list_containers(false, Some(&filters)).await {
            compose_service_replicas = list.len();
        }
    }

    let data_mounted = check_data_mounted(&inspect, &data_dir);

    evaluate_capability(&ProbeInput {
        docker_connected: true,
        docker_error: String::new(),
        in_container: true,
        container_id,
        container_name,
        container_hostname,
        current_image,
        current_version,
        target_version,
        labels,
        auto_remove,
        compose_service_replicas,
        data_mounted,
        data_writable,
    })
}

pub fn read_self_update_status(state: &AppState) -> SelfUpdateStatus {
    let path = resolve_data_dir(state).join(SELF_UPDATE_STATE_FILENAME);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return SelfUpdateStatus::idle();
    };
    serde_json::from_str::<SelfUpdateStatus>(&raw).unwrap_or_else(|_| SelfUpdateStatus::idle())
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

pub async fn status_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::admin::require_auth(&headers, &state) {
        return r;
    }
    let status = read_self_update_status(&state);
    let mut res = (StatusCode::OK, Json(status)).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_standalone_input() -> ProbeInput {
        ProbeInput {
            docker_connected: true,
            docker_error: String::new(),
            in_container: true,
            container_id: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
            container_name: "subgate".into(),
            container_hostname: "my-subgate".into(),
            current_image: "ghcr.io/geekmus/subgate:latest".into(),
            current_version: "2026.12.27".into(),
            target_version: Some("2026.12.28".into()),
            labels: HashMap::new(),
            auto_remove: false,
            compose_service_replicas: 0,
            data_mounted: true,
            data_writable: true,
        }
    }

    #[test]
    fn evaluate_capability_rejection_matrix() {
        // 1. Standalone OK
        let ok = evaluate_capability(&valid_standalone_input());
        assert!(ok.available);
        assert_eq!(ok.mode, "standalone");
        assert_eq!(ok.target_image, "ghcr.io/geekmus/subgate:latest");
        assert!(ok.hostname_note.is_empty());

        // 2. Date-tagged official image switches target tag
        let mut dated = valid_standalone_input();
        dated.current_image = "ghcr.io/geekmus/subgate:2026.12.27".into();
        let dated_cap = evaluate_capability(&dated);
        assert!(dated_cap.available);
        assert_eq!(dated_cap.target_image, "ghcr.io/geekmus/subgate:2026.12.28");

        // 3. Docker disconnected
        let mut no_docker = valid_standalone_input();
        no_docker.docker_connected = false;
        let cap = evaluate_capability(&no_docker);
        assert!(!cap.available);
        assert!(!cap.docker_connected);

        // 4. Not in container / self not found
        let mut host = valid_standalone_input();
        host.in_container = false;
        host.container_id.clear();
        let cap = evaluate_capability(&host);
        assert!(!cap.available);
        assert_eq!(cap.mode, "host");

        // 5. Swarm rejected
        let mut swarm = valid_standalone_input();
        swarm
            .labels
            .insert("com.docker.swarm.service.id".into(), "svc1".into());
        let cap = evaluate_capability(&swarm);
        assert!(!cap.available);
        assert_eq!(cap.mode, "swarm");

        // 6. K8s rejected
        let mut k8s = valid_standalone_input();
        k8s.labels
            .insert("io.kubernetes.pod.name".into(), "subgate-0".into());
        let cap = evaluate_capability(&k8s);
        assert!(!cap.available);
        assert_eq!(cap.mode, "k8s");

        // 7. Compose single replica allowed
        let mut compose_one = valid_standalone_input();
        compose_one
            .labels
            .insert("com.docker.compose.project".into(), "subgate".into());
        compose_one.compose_service_replicas = 1;
        let cap = evaluate_capability(&compose_one);
        assert!(cap.available);
        assert_eq!(cap.mode, "compose");
        assert!(!cap.multi_replica);
        assert_eq!(cap.compose_project.as_deref(), Some("subgate"));

        // 8. Compose multi replica rejected
        let mut compose_multi = compose_one.clone();
        compose_multi.compose_service_replicas = 2;
        let cap = evaluate_capability(&compose_multi);
        assert!(!cap.available);
        assert_eq!(cap.mode, "compose");
        assert!(cap.multi_replica);

        // 9. --rm rejected
        let mut rm = valid_standalone_input();
        rm.auto_remove = true;
        assert!(!evaluate_capability(&rm).available);

        // 10. Digest-pinned image rejected
        let mut digest = valid_standalone_input();
        digest.current_image = "ghcr.io/geekmus/subgate@sha256:abcdef0123456789".into();
        assert!(!evaluate_capability(&digest).available);

        // 11. Third-party image rejected
        let mut custom = valid_standalone_input();
        custom.current_image = "myregistry.local/subgate:latest".into();
        assert!(!evaluate_capability(&custom).available);

        // 12. Data dir not mounted or not writable rejected
        let mut unmounted = valid_standalone_input();
        unmounted.data_mounted = false;
        assert!(!evaluate_capability(&unmounted).available);

        let mut readonly = valid_standalone_input();
        readonly.data_writable = false;
        assert!(!evaluate_capability(&readonly).available);

        // 13. Hostname equals old container ID prefix emits note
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

        let cap_res = capability_handler(State(state.clone()), HeaderMap::new(), Query(CapabilityQuery::default())).await;
        assert_eq!(cap_res.status(), StatusCode::UNAUTHORIZED);
        let st_res = status_handler(State(state.clone()), HeaderMap::new()).await;
        assert_eq!(st_res.status(), StatusCode::UNAUTHORIZED);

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
        server.abort();
    }
}
