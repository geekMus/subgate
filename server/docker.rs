use std::time::Duration;

use serde_json::Value;

pub(crate) const DEFAULT_DOCKER_SOCKET: &str = "/var/run/docker.sock";

pub(crate) fn qs(pairs: &[(&str, &str)]) -> String {
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        ser.append_pair(key, value);
    }
    ser.finish()
}

pub(crate) fn strip_docker_log_headers(raw: &[u8]) -> String {
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut framed = false;
    while i + 8 <= raw.len() {
        let stream = raw[i];
        if stream <= 2 && raw[i + 1] == 0 && raw[i + 2] == 0 && raw[i + 3] == 0 {
            let len = u32::from_be_bytes([raw[i + 4], raw[i + 5], raw[i + 6], raw[i + 7]]) as usize;
            if i + 8 + len > raw.len() {
                break;
            }
            out.extend_from_slice(&raw[i + 8..i + 8 + len]);
            i += 8 + len;
            framed = true;
        } else {
            break;
        }
    }
    if framed && i >= raw.len() {
        String::from_utf8_lossy(&out).into_owned()
    } else {
        String::from_utf8_lossy(raw).into_owned()
    }
}

pub(crate) fn normalize_docker_endpoint(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > 512
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("Docker 连接地址格式无效".into());
    }
    if value.starts_with("unix:") {
        let Some(path) = value.strip_prefix("unix://") else {
            return Err("unix socket 地址格式应为 unix:///var/run/docker.sock".into());
        };
        let path = path.trim_end_matches('/');
        if path.is_empty() || !path.starts_with('/') {
            return Err("unix:// 地址必须使用绝对路径，例如 unix:///var/run/docker.sock".into());
        }
        return Ok(format!("unix://{path}"));
    }
    if value.starts_with("npipe:") {
        parse_npipe_path(value)?;
        return Ok(value.to_string());
    }
    let check_not_metadata = |parsed: &url::Url| -> Result<(), String> {
        if let Err(crate::net_guard::OutboundError::BlockedMetadata) =
            crate::net_guard::validate_url_syntax(
                parsed,
                crate::net_guard::OutboundPolicy::AllowPrivate,
            )
        {
            return Err("Docker 连接地址不能指向云元数据服务".into());
        }
        Ok(())
    };
    if let Some(rest) = value.strip_prefix("tcp://") {
        if rest.is_empty() {
            return Err("tcp:// 地址缺少主机端口，例如 tcp://127.0.0.1:2375".into());
        }
        let candidate = format!("http://{rest}");
        let parsed = url::Url::parse(&candidate)
            .map_err(|_| "Docker 连接地址不是有效的 URL".to_string())?;
        if parsed.host_str().is_none() {
            return Err("Docker 连接地址缺少主机名".into());
        }
        check_not_metadata(&parsed)?;
        return Ok(candidate.trim_end_matches('/').to_string());
    }
    if !value.contains("://") {
        let candidate = format!("http://{value}");
        let parsed = url::Url::parse(&candidate)
            .map_err(|_| "Docker 连接地址不是有效的 URL".to_string())?;
        if parsed.host_str().is_none() {
            return Err("Docker 连接地址缺少主机名".into());
        }
        check_not_metadata(&parsed)?;
        return Ok(candidate.trim_end_matches('/').to_string());
    }
    let parsed =
        url::Url::parse(value).map_err(|_| "Docker 连接地址不是有效的 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Docker 连接地址仅支持 unix://、npipe://、tcp://、http:// 或 https://".into());
    }
    check_not_metadata(&parsed)?;
    Ok(value.trim_end_matches('/').to_string())
}

pub(crate) fn parse_npipe_path(value: &str) -> Result<Option<String>, String> {
    if !value.starts_with("npipe:") {
        return Ok(None);
    }
    let Some(rest) = value.strip_prefix("npipe://") else {
        return Err("npipe 地址格式应为 npipe:////./pipe/docker_engine".into());
    };
    let trimmed = rest.trim_start_matches('/');
    let cleaned = trimmed
        .strip_prefix("./")
        .unwrap_or(trimmed)
        .trim_start_matches('/');
    if cleaned.is_empty()
        || !cleaned.chars().any(|ch| ch.is_ascii_alphanumeric())
        || !cleaned
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/'))
    {
        return Err("npipe 地址格式无效，应类似 npipe:////./pipe/docker_engine".into());
    }
    Ok(Some(format!(r"\\.\{}", cleaned.replace('/', r"\"))))
}

pub(crate) fn detected_local_docker_endpoint() -> Option<String> {
    #[cfg(all(unix, not(test)))]
    {
        use std::os::unix::fs::FileTypeExt;
        for path in [DEFAULT_DOCKER_SOCKET, "/run/docker.sock"] {
            if std::fs::metadata(path)
                .map(|meta| meta.file_type().is_socket())
                .unwrap_or(false)
            {
                return Some(format!("unix://{path}"));
            }
        }
    }
    None
}

pub(crate) fn resolve_docker_endpoint(configured: &str) -> String {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        detected_local_docker_endpoint().unwrap_or_default()
    } else {
        trimmed.to_string()
    }
}

#[cfg(unix)]
fn docker_socket_transport(endpoint: &str) -> Result<(String, reqwest::Client), String> {
    use std::os::unix::fs::FileTypeExt;
    let path = endpoint.strip_prefix("unix://").unwrap_or(endpoint);
    let meta = std::fs::metadata(path).map_err(|err| {
        format!(
            "无法访问 Docker socket（{path}）：{err}。请在创建 Subgate 容器时，把宿主机文件 {DEFAULT_DOCKER_SOCKET} 挂载到容器内同一路径 {DEFAULT_DOCKER_SOCKET}（DPanel 在「挂载目录」中分别填写宿主机路径与容器内路径），不要留空或使用匿名卷"
        )
    })?;
    if !meta.file_type().is_socket() {
        return Err(format!(
            "Docker socket 路径不是宿主机的 Unix socket 文件：{path}。请删除该路径上的匿名卷或目录，并把宿主机文件 {DEFAULT_DOCKER_SOCKET} 重新挂载到容器内同一路径"
        ));
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .pool_max_idle_per_host(16)
        .unix_socket(path)
        .build()
        .map_err(|err| format!("初始化 Docker socket 连接失败：{err}"))?;
    Ok(("http://localhost".to_string(), client))
}

#[cfg(not(unix))]
fn docker_socket_transport(_endpoint: &str) -> Result<(String, reqwest::Client), String> {
    Err("当前系统不支持 unix:// Docker socket，请改用 tcp:// 或 http:// Docker API 地址".into())
}

#[cfg(windows)]
fn docker_npipe_transport(pipe: &str) -> Result<(String, reqwest::Client), String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .pool_max_idle_per_host(16)
        .windows_named_pipe(pipe.to_string())
        .build()
        .map_err(|err| format!("初始化 Docker named pipe 连接失败：{err}"))?;
    Ok(("http://localhost".to_string(), client))
}

#[cfg(not(windows))]
fn docker_npipe_transport(_pipe: &str) -> Result<(String, reqwest::Client), String> {
    Err("当前系统不支持 npipe://（仅 Windows 可用），请使用 unix:// 或 http:// Docker API 地址".into())
}

pub(crate) struct DockerClient {
    base: String,
    prefix: String,
    http: reqwest::Client,
}

impl DockerClient {
    pub(crate) async fn connect(raw: &str, http: &reqwest::Client) -> Result<Self, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err(format!(
                "未检测到可用的 Docker 连接：请把宿主机 Docker socket {DEFAULT_DOCKER_SOCKET} 挂载到容器内同一路径，或在「转换器 → Docker 设置」或环境变量 DOCKER_API_URL、DOCKER_HOST 中配置连接地址"
            ));
        }
        let endpoint = normalize_docker_endpoint(raw)?;
        let (base, client) = if endpoint.starts_with("unix://") {
            docker_socket_transport(&endpoint)?
        } else if endpoint.starts_with("npipe:") {
            let pipe = parse_npipe_path(&endpoint)?
                .ok_or_else(|| "npipe 地址格式无效".to_string())?;
            docker_npipe_transport(&pipe)?
        } else {
            (endpoint.clone(), http.clone())
        };
        let version: Value = client
            .get(format!("{base}/version"))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|err| {
                if endpoint.starts_with("unix://") {
                    format!(
                        "无法连接 Docker socket（{endpoint}）：{}。请确认 Subgate 容器已把宿主机文件 {DEFAULT_DOCKER_SOCKET} 挂载到容器内同一路径，且当前进程有读取权限",
                        err.without_url()
                    )
                } else if endpoint.starts_with("npipe:") {
                    format!(
                        "无法连接 Docker named pipe（{endpoint}）：{}",
                        err.without_url()
                    )
                } else {
                    let safe_base = crate::net_proxy::redact_proxy_credentials(&base);
                    format!(
                        "无法连接 Docker API（{safe_base}）：{}",
                        err.without_url()
                    )
                }
            })?
            .json()
            .await
            .map_err(|err| format!("Docker API /version 响应无效：{err}"))?;
        let api_version = version
            .get("ApiVersion")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or("1.41")
            .to_string();
        Ok(Self {
            base,
            prefix: format!("/v{api_version}"),
            http: client,
        })
    }

    pub(crate) fn api_version(&self) -> &str {
        self.prefix.trim_start_matches("/v")
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{}{}", self.base, self.prefix, path)
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub(crate) async fn get_json(&self, path: &str) -> Result<Value, String> {
        let response = self
            .http
            .get(self.url(path))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|err| format!("Docker API 请求失败：{}", err.without_url()))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!(
                "Docker API 返回 HTTP {}：{}",
                status.as_u16(),
                text.chars().take(200).collect::<String>()
            ));
        }
        serde_json::from_str(&text).map_err(|err| format!("Docker API 响应 JSON 无效：{err}"))
    }

    pub(crate) async fn post_json(
        &self,
        path: &str,
        body: &Value,
        timeout_sec: u64,
    ) -> Result<Value, String> {
        let response = self
            .http
            .post(self.url(path))
            .timeout(Duration::from_secs(timeout_sec))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|err| format!("Docker API 请求失败：{}", err.without_url()))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!(
                "Docker API 返回 HTTP {}：{}",
                status.as_u16(),
                text.chars().take(240).collect::<String>()
            ));
        }
        if text.trim().is_empty() {
            Ok(Value::Null)
        } else {
            Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
        }
    }

    pub(crate) async fn post_empty(&self, path: &str, timeout_sec: u64) -> Result<(), String> {
        let response = self
            .http
            .post(self.url(path))
            .timeout(Duration::from_secs(timeout_sec))
            .send()
            .await
            .map_err(|err| format!("Docker API 请求失败：{}", err.without_url()))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let text = response.text().await.unwrap_or_default();
        if status.as_u16() == 304 {
            return Ok(());
        }
        Err(format!(
            "Docker API 返回 HTTP {}：{}",
            status.as_u16(),
            text.chars().take(200).collect::<String>()
        ))
    }

    pub(crate) async fn delete(&self, path: &str) -> Result<(), String> {
        let response = self
            .http
            .delete(self.url(path))
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|err| format!("Docker API 请求失败：{}", err.without_url()))?;
        let status = response.status();
        if status.is_success() || status.as_u16() == 404 {
            return Ok(());
        }
        let text = response.text().await.unwrap_or_default();
        Err(format!(
            "Docker API 返回 HTTP {}：{}",
            status.as_u16(),
            text.chars().take(200).collect::<String>()
        ))
    }

    pub(crate) async fn inspect_image(&self, image: &str) -> Result<Value, String> {
        self.get_json(&format!("/images/{image}/json")).await
    }

    pub(crate) async fn distribution_digest(&self, image: &str) -> Result<Option<String>, String> {
        let info = self
            .get_json(&format!("/distribution/{image}/json"))
            .await?;
        let digest = info
            .pointer("/Descriptor/digest")
            .or_else(|| info.pointer("/Descriptor/Digest"))
            .or_else(|| info.get("Digest"))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        Ok(digest)
    }

    pub(crate) async fn inspect_container(&self, id_or_name: &str) -> Result<Value, String> {
        self.get_json(&format!("/containers/{id_or_name}/json")).await
    }

    pub(crate) async fn list_containers(
        &self,
        all: bool,
        filters: Option<&Value>,
    ) -> Result<Vec<Value>, String> {
        let mut pairs: Vec<(&str, String)> = Vec::new();
        if all {
            pairs.push(("all", "1".to_string()));
        }
        if let Some(filters) = filters {
            pairs.push(("filters", filters.to_string()));
        }
        let query_pairs: Vec<(&str, &str)> =
            pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let path = if query_pairs.is_empty() {
            "/containers/json".to_string()
        } else {
            format!("/containers/json?{}", qs(&query_pairs))
        };
        let value = self.get_json(&path).await?;
        Ok(value.as_array().cloned().unwrap_or_default())
    }

    pub(crate) async fn start_container(&self, id: &str) -> Result<(), String> {
        self.post_empty(&format!("/containers/{id}/start"), 30).await
    }

    pub(crate) async fn stop_container(&self, id: &str) -> Result<(), String> {
        self.post_empty(&format!("/containers/{id}/stop"), 30).await
    }

    pub(crate) async fn rename_container(&self, id: &str, name: &str) -> Result<(), String> {
        self.post_empty(
            &format!("/containers/{id}/rename?{}", qs(&[("name", name)])),
            30,
        )
        .await
    }

    pub(crate) async fn remove_container(&self, id: &str) -> Result<(), String> {
        self.delete(&format!("/containers/{id}?force=true")).await
    }

    pub(crate) async fn container_logs(&self, id: &str, tail: u32) -> Result<String, String> {
        let url = self.url(&format!(
            "/containers/{id}/logs?{}",
            qs(&[
                ("stdout", "1"),
                ("stderr", "1"),
                ("timestamps", "1"),
                ("tail", &tail.to_string()),
            ])
        ));
        let response = self
            .http
            .get(url)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|err| format!("获取容器日志失败：{}", err.without_url()))?;
        let status = response.status();
        let bytes = response.bytes().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!("获取容器日志失败：HTTP {}", status.as_u16()));
        }
        Ok(strip_docker_log_headers(&bytes))
    }

    pub(crate) async fn inspect_network(&self, id: &str) -> Result<Value, String> {
        self.get_json(&format!("/networks/{id}")).await
    }

    pub(crate) async fn connect_network(
        &self,
        network: &str,
        container_id: &str,
        endpoint_config: &Value,
    ) -> Result<(), String> {
        let body = serde_json::json!({
            "Container": container_id,
            "EndpointConfig": endpoint_config,
        });
        let encoded_net =
            percent_encoding::utf8_percent_encode(network, percent_encoding::NON_ALPHANUMERIC)
                .to_string();
        self.post_json(&format!("/networks/{encoded_net}/connect"), &body, 30)
            .await
            .map(|_| ())
    }

    #[allow(dead_code)]
    pub(crate) async fn inspect_container_optional(
        &self,
        id_or_name: &str,
    ) -> Result<Option<Value>, String> {
        let response = self
            .http
            .get(self.url(&format!("/containers/{id_or_name}/json")))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|err| format!("Docker API 请求失败：{}", err.without_url()))?;
        let status = response.status();
        if status.as_u16() == 404 {
            return Ok(None);
        }
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!(
                "Docker API 返回 HTTP {}：{}",
                status.as_u16(),
                text.chars().take(200).collect::<String>()
            ));
        }
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|err| format!("Docker API 响应 JSON 无效：{err}"))
    }

    #[allow(dead_code)]
    pub(crate) async fn pull_image(&self, image: &str) -> Result<(), String> {
        let trimmed = image.trim();
        let (from_image, tag) = match trimmed.rsplit_once(':') {
            Some((repo, t)) if !t.contains('/') && !trimmed.contains('@') => (repo, t),
            _ => (trimmed, ""),
        };
        let mut params = vec![("fromImage", from_image)];
        if !tag.is_empty() {
            params.push(("tag", tag));
        }
        let url = self.url(&format!("/images/create?{}", qs(&params)));
        let response = self
            .http
            .post(url)
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .map_err(|err| format!("拉取镜像失败：{}", err.without_url()))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(format!(
                "拉取镜像失败：HTTP {} {}",
                status.as_u16(),
                text.chars().take(200).collect::<String>()
            ));
        }
        for line in text.lines() {
            let trimmed_line = line.trim();
            if trimmed_line.is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(trimmed_line)
                && let Some(error) = value.get("error").and_then(Value::as_str)
            {
                return Err(format!("拉取镜像失败：{error}"));
            }
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub(crate) async fn create_container(
        &self,
        name: Option<&str>,
        body: &Value,
    ) -> Result<String, String> {
        let path = match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => format!("/containers/create?{}", qs(&[("name", n)])),
            None => "/containers/create".to_string(),
        };
        let value = self.post_json(&path, body, 30).await?;
        value
            .get("Id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .ok_or_else(|| "创建容器成功但未返回容器 ID".to_string())
    }

    #[allow(dead_code)]
    pub(crate) async fn exec_create(
        &self,
        container_id: &str,
        cmd: &[String],
    ) -> Result<String, String> {
        let body = serde_json::json!({
            "AttachStdout": true,
            "AttachStderr": true,
            "Tty": false,
            "Cmd": cmd,
        });
        let value = self
            .post_json(&format!("/containers/{container_id}/exec"), &body, 15)
            .await?;
        value
            .get("Id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .ok_or_else(|| "创建容器 exec 任务失败：未返回 exec ID".to_string())
    }

    #[allow(dead_code)]
    pub(crate) async fn exec_start(&self, exec_id: &str, timeout_sec: u64) -> Result<String, String> {
        let body = serde_json::json!({
            "Detach": false,
            "Tty": false,
        });
        let response = self
            .http
            .post(self.url(&format!("/exec/{exec_id}/start")))
            .timeout(Duration::from_secs(timeout_sec))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|err| format!("执行容器 exec 失败：{}", err.without_url()))?;
        let status = response.status();
        let bytes = response.bytes().await.unwrap_or_default();
        if !status.is_success() {
            let text = String::from_utf8_lossy(&bytes);
            return Err(format!(
                "执行容器 exec 失败：HTTP {} {}",
                status.as_u16(),
                text.chars().take(200).collect::<String>()
            ));
        }
        Ok(strip_docker_log_headers(&bytes))
    }

    #[allow(dead_code)]
    pub(crate) async fn exec_inspect(&self, exec_id: &str) -> Result<Value, String> {
        self.get_json(&format!("/exec/{exec_id}/json")).await
    }
}
