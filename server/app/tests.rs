use super::*;
use crate::models::{BlacklistEntry, DashboardStats, PaginatedResponse};
use axum::routing::get as axum_get;
use reqwest::Client;
use serde_json::json;
use tokio::net::TcpListener;

async fn spawn_dual(state: AppState) -> (String, String) {
    let private = TcpListener::bind("127.0.0.1:0").await.unwrap();
    state.exchange.listen.set(private.local_addr().unwrap()).unwrap();
    let internal = crate::exchange::private_router(state.clone());
    tokio::spawn(async move {
        axum::serve(private, internal.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    let public_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let public_addr = public_listener.local_addr().unwrap();
    let admin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let admin_addr = admin_listener.local_addr().unwrap();
    let public_app = build_public_router(state.clone());
    let admin_app = build_admin_router(state);
    tokio::spawn(async move {
        axum::serve(
            public_listener,
            public_app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    tokio::spawn(async move {
        axum::serve(
            admin_listener,
            admin_app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    (format!("http://{public_addr}"), format!("http://{admin_addr}"))
}

// -----------------------------------------------------------------------
// Converter / managed lifecycle test helpers
// -----------------------------------------------------------------------
use axum::Json;
use axum::routing::{delete as axum_delete, post as axum_post};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64 as MockAtomicU64, Ordering as MockOrdering};

type Share<T> = std::sync::Arc<std::sync::Mutex<T>>;

fn share<T>(value: T) -> Share<T> {
    std::sync::Arc::new(std::sync::Mutex::new(value))
}

async fn spawn_marker_upstream(marker: &str) -> String {
    let body_text = format!("proxies:\n  - name: {marker}\n");
    let router = Router::new()
        .route("/version", axum_get(|| async { "mock v1" }))
        .route(
            "/sub",
            axum_get({
                let body_text = body_text.clone();
                move || {
                    let body_text = body_text.clone();
                    async move {
                        Response::builder()
                            .status(StatusCode::OK)
                            .header("content-type", "text/plain; charset=utf-8")
                            .header("subscription-userinfo", "upload=1; download=2; total=3")
                            .body(Body::from(body_text))
                            .unwrap()
                    }
                }
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{addr}")
}

#[derive(Clone)]
struct MockConverterState {
    version: String,
    name: String,
}

async fn mock_conv_version(
    axum::extract::State(st): axum::extract::State<MockConverterState>,
) -> Response {
    if st.version.contains("bad") {
        return (StatusCode::SERVICE_UNAVAILABLE, "bad release").into_response();
    }
    (StatusCode::OK, st.version).into_response()
}

async fn mock_conv_sub(
    axum::extract::State(st): axum::extract::State<MockConverterState>,
) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/plain; charset=utf-8")
        .body(Body::from(format!(
            "proxies:\n  - name: {}-sub\n",
            st.name
        )))
        .unwrap()
}

async fn wait_converter_task<A>(
    client: &reqwest::Client,
    admin_base: &str,
    task_id: u64,
    auth: &A,
) -> serde_json::Value
where
    A: Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
{
    for _ in 0..200 {
        let detail: serde_json::Value = auth(client
            .get(format!("{admin_base}/api/admin/converters/tasks/{task_id}")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let task = detail["task"].clone();
        if matches!(task["status"].as_str(), Some("success" | "error")) {
            return task;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("converter task {task_id} did not finish in time");
}

fn mock_converter_router(state: MockConverterState) -> Router {
    Router::new()
        .route("/version", axum_get(mock_conv_version))
        .route("/sub", axum_get(mock_conv_sub))
        .with_state(state)
}

#[derive(Clone)]
struct MockDockerState {
    remote_digest: Share<String>,
    remote_image_id: Share<String>,
    image_refs: Share<HashMap<String, String>>,
    local_images: Share<std::collections::HashSet<String>>,
    containers: Share<HashMap<String, MockContainer>>,
    next_idx: Share<u32>,
}

struct MockContainer {
    id: String,
    name: String,
    image: String,
    running: bool,
    ip: String,
    port: u16,
    token: String,
    body: serde_json::Value,
    network: String,
    fixed_host_ports: Vec<String>,
    server: Option<tokio::task::AbortHandle>,
}

impl MockDockerState {
    fn new() -> Self {
        Self {
            remote_digest: share("sha256:digest01".to_string()),
            remote_image_id: share("sha256:image01".to_string()),
            image_refs: share(HashMap::new()),
            local_images: share(std::collections::HashSet::new()),
            containers: share(HashMap::new()),
            next_idx: share(0),
        }
    }
}

static MOCK_CONTAINER_SERIAL: MockAtomicU64 = MockAtomicU64::new(1);
static TEST_DIR_SERIAL: MockAtomicU64 = MockAtomicU64::new(1);

async fn mock_docker_version() -> Json<serde_json::Value> {
    Json(json!({ "ApiVersion": "1.41" }))
}

async fn mock_docker_networks() -> Json<serde_json::Value> {
    Json(json!([
        { "Name": "bridge", "Driver": "bridge" },
        { "Name": "DockerBridge", "Driver": "bridge" },
        { "Name": "host", "Driver": "host" },
        { "Name": "none", "Driver": "null" }
    ]))
}

async fn mock_docker_pull(
    axum::extract::State(st): axum::extract::State<MockDockerState>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> Response {
    let repo = q.get("fromImage").cloned().unwrap_or_default();
    let tag = q.get("tag").cloned().unwrap_or_else(|| "latest".into());
    let id = st.remote_image_id.lock().unwrap().clone();
    st.image_refs
        .lock()
        .unwrap()
        .insert(format!("{repo}:{tag}"), id.clone());
    st.local_images.lock().unwrap().insert(id);
    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        "{\"status\":\"Pull complete\"}\n",
    )
        .into_response()
}

async fn mock_docker_image(
    axum::extract::State(st): axum::extract::State<MockDockerState>,
    axum::extract::Path(rest): axum::extract::Path<String>,
) -> Response {
    let name = rest.trim_end_matches("/json");
    let found = if let Some(id) = st.image_refs.lock().unwrap().get(name) {
        Some(id.clone())
    } else if st.local_images.lock().unwrap().contains(name) {
        Some(name.to_string())
    } else {
        None
    };
    match found {
        Some(id) => Json(json!({ "Id": id })).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "message": "No such image" }))).into_response(),
    }
}

async fn mock_docker_distribution(
    axum::extract::State(st): axum::extract::State<MockDockerState>,
    axum::extract::Path(_rest): axum::extract::Path<String>,
) -> Json<serde_json::Value> {
    Json(json!({
        "Descriptor": { "digest": st.remote_digest.lock().unwrap().clone() }
    }))
}

async fn mock_docker_create(
    axum::extract::State(st): axum::extract::State<MockDockerState>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let serial = MOCK_CONTAINER_SERIAL.fetch_add(1, MockOrdering::Relaxed);
    let idx = {
        let mut guard = st.next_idx.lock().unwrap();
        *guard += 1;
        *guard
    };
    let ip = format!("127.0.0.{}", 9 + idx.min(200));
    let id = format!("mock-cid-{serial}");
    let name = q.get("name").cloned().unwrap_or_else(|| id.clone());
    let image = body["Image"].as_str().unwrap_or("").to_string();
    let port = body["Labels"]["subgate.port"]
        .as_str()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(25500);
    let envs: Vec<String> = body["Env"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let token = envs
        .iter()
        .find_map(|entry| entry.strip_prefix("SUBGATE_ADAPTER_TOKEN="))
        .map(str::to_string)
        .unwrap_or_default();
    let network = body
        .pointer("/HostConfig/NetworkMode")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("bridge")
        .to_string();
    let fixed_host_ports: Vec<String> = body
        .pointer("/HostConfig/PortBindings")
        .and_then(serde_json::Value::as_object)
        .map(|bindings| {
            bindings
                .values()
                .filter_map(serde_json::Value::as_array)
                .flatten()
                .filter_map(|binding| {
                    let host_port = binding.get("HostPort").and_then(serde_json::Value::as_str)?;
                    if host_port.trim().is_empty() {
                        return None;
                    }
                    let host_ip = binding.get("HostIp").and_then(serde_json::Value::as_str).unwrap_or("");
                    Some(format!("{host_ip}:{host_port}"))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut containers = st.containers.lock().unwrap();
    if containers.values().any(|container| container.name == name) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "message": format!("Conflict. The container name \"/{name}\" is already in use") })),
        )
            .into_response();
    }
    containers.insert(
        id.clone(),
        MockContainer {
            id: id.clone(),
            name,
            image,
            running: false,
            ip,
            port,
            token,
            body,
            network,
            fixed_host_ports,
            server: None,
        },
    );
    drop(containers);
    (StatusCode::CREATED, Json(json!({ "Id": id }))).into_response()
}

async fn mock_docker_start(
    axum::extract::State(st): axum::extract::State<MockDockerState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let (ip, port, image, name, _token) = {
        let containers = st.containers.lock().unwrap();
        let Some(container) = containers.get(&id) else {
            return (StatusCode::NOT_FOUND, Json(json!({ "message": "No such container" }))).into_response();
        };
        let port_conflict = containers.values().any(|other| {
            other.id != id
                && other.running
                && other
                    .fixed_host_ports
                    .iter()
                    .any(|port| container.fixed_host_ports.contains(port))
        });
        if port_conflict {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "message": "driver failed programming external connectivity: port is already allocated" })),
            )
                .into_response();
        }
        (
            container.ip.clone(),
            container.port,
            container.image.clone(),
            container.name.clone(),
            container.token.clone(),
        )
    };
    let addr: std::net::Ipv4Addr = ip.parse().unwrap_or(std::net::Ipv4Addr::LOCALHOST);
    let listener = match TcpListener::bind((addr, port)).await {
        Ok(listener) => listener,
        Err(err) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, format!("bind failed: {err}")).into_response();
        }
    };
    let app = mock_converter_router(MockConverterState { version: image, name });
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let mut containers = st.containers.lock().unwrap();
    if let Some(container) = containers.get_mut(&id) {
        container.running = true;
        container.server = Some(handle.abort_handle());
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn mock_docker_stop(
    axum::extract::State(st): axum::extract::State<MockDockerState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let handle = {
        let mut containers = st.containers.lock().unwrap();
        let Some(container) = containers.get_mut(&id) else {
            return (StatusCode::NOT_FOUND, Json(json!({ "message": "No such container" }))).into_response();
        };
        container.running = false;
        container.server.take()
    };
    if let Some(handle) = handle {
        handle.abort();
    }
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    StatusCode::NO_CONTENT.into_response()
}

async fn mock_docker_delete(
    axum::extract::State(st): axum::extract::State<MockDockerState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let removed = st.containers.lock().unwrap().remove(&id);
    if let Some(container) = removed
        && let Some(handle) = container.server
    {
        handle.abort();
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn mock_docker_rename(
    axum::extract::State(st): axum::extract::State<MockDockerState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> Response {
    let new_name = q.get("name").cloned().unwrap_or_default();
    if new_name.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "message": "name is required" }))).into_response();
    }
    let mut containers = st.containers.lock().unwrap();
    if containers
        .values()
        .any(|container| container.id != id && container.name == new_name)
    {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "message": format!("Conflict. The container name \"/{new_name}\" is already in use") })),
        )
            .into_response();
    }
    let Some(container) = containers.get_mut(&id) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "message": "No such container" }))).into_response();
    };
    container.name = new_name;
    StatusCode::NO_CONTENT.into_response()
}

async fn mock_docker_inspect(
    axum::extract::State(st): axum::extract::State<MockDockerState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let containers = st.containers.lock().unwrap();
    let Some(container) = containers.get(&id) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "message": "No such container" }))).into_response();
    };
    let mut networks = serde_json::Map::new();
    networks.insert(
        container.network.clone(),
        json!({ "IPAddress": container.ip }),
    );
    if container.network != "bridge" {
        networks.insert(
            "bridge".into(),
            json!({ "IPAddress": container.ip }),
        );
    }
    Json(json!({
        "Id": container.id,
        "Name": format!("/{}", container.name),
        "State": {
            "Running": container.running,
            "Status": if container.running { "running" } else { "exited" }
        },
        "Config": { "Image": container.image },
        "NetworkSettings": {
            "Networks": serde_json::Value::Object(networks)
        }
    }))
    .into_response()
}

async fn mock_docker_logs(
    axum::extract::State(_st): axum::extract::State<MockDockerState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let text = format!("mock-log-line-{id}\n");
    let mut body = vec![1u8, 0, 0, 0];
    body.extend_from_slice(&(text.len() as u32).to_be_bytes());
    body.extend_from_slice(text.as_bytes());
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/octet-stream")
        .body(Body::from(body))
        .unwrap()
}

fn mock_docker_router(state: MockDockerState) -> Router {
    Router::new()
        .route("/version", axum_get(mock_docker_version))
        .route("/v1.41/images/create", axum_post(mock_docker_pull))
        .route("/v1.41/images/{*rest}", axum_get(mock_docker_image))
        .route("/v1.41/distribution/{*rest}", axum_get(mock_docker_distribution))
        .route("/v1.41/containers/create", axum_post(mock_docker_create))
        .route("/v1.41/containers/{id}/start", axum_post(mock_docker_start))
        .route("/v1.41/containers/{id}/stop", axum_post(mock_docker_stop))
        .route("/v1.41/containers/{id}/rename", axum_post(mock_docker_rename))
        .route("/v1.41/containers/{id}/logs", axum_get(mock_docker_logs))
        .route("/v1.41/containers/{id}/json", axum_get(mock_docker_inspect))
        .route("/v1.41/containers/{id}", axum_delete(mock_docker_delete))
        .route("/v1.41/networks", axum_get(mock_docker_networks))
        .with_state(state)
}

fn mock_container_count(st: &MockDockerState) -> usize {
    st.containers.lock().unwrap().len()
}

fn mock_single_container_body(st: &MockDockerState) -> serde_json::Value {
    let guard = st.containers.lock().unwrap();
    guard
        .values()
        .next()
        .map(|container| container.body.clone())
        .unwrap_or(serde_json::Value::Null)
}

fn mock_single_container_name(st: &MockDockerState) -> String {
    let guard = st.containers.lock().unwrap();
    guard
        .values()
        .next()
        .map(|container| container.name.clone())
        .unwrap_or_default()
}

async fn test_admin_state() -> (AppState, String, String, reqwest::Client) {
    let mut cfg = ServerConfig::from_env();
    cfg.host = "127.0.0.1".into();
    cfg.port = 0;
    cfg.allow_private_outbound = true;
    cfg.admin_password = Some("test-admin-secret".into());
    cfg.db_path = ":memory:".into();
    cfg.dev_frontend_url = None;
    cfg.docker_api_url = String::new();
    cfg.docker_network = String::new();
    let test_dir_serial = TEST_DIR_SERIAL.fetch_add(1, MockOrdering::Relaxed);
    cfg.converters_dir = std::env::temp_dir().join(format!(
        "subgate-converters-test-{}-{}",
        crate::db::now_ms(),
        test_dir_serial
    ))
    .to_string_lossy()
    .to_string();
    cfg.default_settings.rate_limit_enabled = false;
    let state = AppState::new(cfg).unwrap();
    let (public_base, admin_base) = spawn_dual(state.clone()).await;
    (state, public_base, admin_base, Client::new())
}

fn seed_test_backend(state: &AppState, name: &str, url: &str, token: &str) -> i64 {
    let encrypted = state.encrypt_secret(token);
    let record = state
        .db
        .insert_backend(name, url, &encrypted, 1, true, false, None, "", "manual")
        .unwrap();
    crate::admin::reload_pool_from_db(state).unwrap();
    record.id
}

mod access;
mod aggregation;
mod alerts;
mod auth;
mod converters;
mod dev_proxy;
mod exchange;
mod exchange_v2;
mod gateway;
mod public_services;
mod publishing;
mod remote_config;
mod routing;
mod rules;
mod settings;
mod short_links;
