use super::*;

#[tokio::test]
async fn managed_docker_converters_update_rollback_autoupdate_and_suggestions() {
    let port_listener_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port_listener_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let conv_port = port_listener_a.local_addr().unwrap().port();
    let proc_port = port_listener_b.local_addr().unwrap().port();
    let _ = proc_port;
    drop(port_listener_a);
    drop(port_listener_b);

    let docker_state = MockDockerState::new();
    let docker_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let docker_addr = docker_listener.local_addr().unwrap();
    let docker_router = mock_docker_router(docker_state.clone());
    tokio::spawn(async move {
        axum::serve(docker_listener, docker_router).await.unwrap();
    });
    let docker_base = format!("http://{docker_addr}");

    let (state, public_base, admin_base, client) = test_admin_state().await;
    // The mock container serves marker text via ordinary forwarding, not anonymous lists.
    let mut settings = (*state.get_settings()).clone();
    settings.node_mask_enabled = false;
    state.set_settings(settings);
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    // Converter settings save + connectivity test.
    let saved = auth(client.put(format!("{admin_base}/api/admin/converters/settings")))
        .json(&json!({ "dockerApiUrl": docker_base, "dockerNetwork": "bridge" }))
        .send().await.unwrap();
    assert_eq!(saved.status(), StatusCode::OK);
    let tested: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/settings/test")))
        .json(&json!({}))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(tested["ok"], true, "{tested}");
    assert_eq!(tested["resolvedNetwork"], "bridge");
    assert!(tested["networks"].as_array().unwrap().iter().any(|n| n == "DockerBridge"));

    let docker_networks: serde_json::Value = auth(client
        .get(format!("{admin_base}/api/admin/converters/docker/networks")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(docker_networks["ok"], true, "{docker_networks}");
    assert!(
        docker_networks["networks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n == "DockerBridge")
    );

    let catalog: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/converters/catalog")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(catalog["engines"].as_array().unwrap().len(), 1);
    assert_eq!(catalog["engines"][0]["id"], "subconverter");
    assert!(catalog.get("adapterProtocol").is_none());
    assert!(catalog["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("docker-socket-proxy")));

    // Install managed docker subconverter instance.
    let install = auth(client.post(format!("{admin_base}/api/admin/converters")))
        .json(&json!({
            "name": "dock1",
            "engine": "subconverter",
            "driver": "docker",
            "image": "asdlokj1qpi23/subconverter:latest",
            "port": conv_port,
            "env": { "SUBCONVERTER_FEATURE": "1" },
            "dockerConfig": {
                "network": "DockerBridge",
                "mounts": [{ "source": "/srv/subgate/conf", "target": "/etc/subconverter", "readOnly": true }],
                "ports": [{ "hostIp": "127.0.0.1", "hostPort": 18888, "containerPort": conv_port, "protocol": "tcp" }],
                "dns": ["1.1.1.1", "2606:4700:4700::1111"],
                "extraHosts": [{ "host": "host.docker.internal", "ip": "host-gateway" }],
                "restartPolicy": "on-failure"
            },
            "autoUpdate": true,
            "updateIntervalSec": 60
        }))
        .send().await.unwrap();
    let install_status = install.status();
    let installed: serde_json::Value = install.json().await.unwrap();
    assert_eq!(install_status, StatusCode::OK, "docker install failed: {installed}");
    assert_eq!(installed["instance"]["status"], "running");
    assert_eq!(installed["instance"]["currentDigest"], "sha256:digest01");
    assert_eq!(installed["instance"]["imageId"], "sha256:image01");
    let dock_id = installed["instance"]["id"].as_i64().unwrap();
    let converter_metrics = auth(client.get(format!("{admin_base}/metrics")))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(converter_metrics.contains("subgate_converters_total 1"), "{converter_metrics}");
    assert!(converter_metrics.contains("subgate_converters_running 1"));
    let expected_metric = format!(
        "subgate_converter_up{{converter=\"dock1\",id=\"{dock_id}\",engine=\"subconverter\",driver=\"docker\"}} 1"
    );
    assert!(converter_metrics.contains(&expected_metric), "{converter_metrics}");
    let dock_backend_id = installed["instance"]["backendId"].as_i64().unwrap();
    let installed_backends: serde_json::Value = auth(client
        .get(format!("{admin_base}/api/admin/backends")))
        .send().await.unwrap().json().await.unwrap();
    let managed_backend = installed_backends["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == dock_backend_id)
        .expect("managed backend present");
    assert_eq!(managed_backend["name"], "dock1");
    assert_eq!(managed_backend["source"], "managed");
    let dock_url1 = installed["instance"]["url"].as_str().unwrap().to_string();
    assert!(dock_url1.starts_with("http://127.0.0."), "{dock_url1}");
    assert_eq!(mock_container_count(&docker_state), 1);
    assert_eq!(installed["instance"]["containerName"], "dock1");
    assert_eq!(mock_single_container_name(&docker_state), "dock1");
    assert_eq!(installed["instance"]["dockerConfig"]["network"], "DockerBridge");
    assert_eq!(installed["instance"]["dockerConfig"]["restartPolicy"], "on-failure");
    let body1 = mock_single_container_body(&docker_state);
    assert_eq!(body1["HostConfig"]["NetworkMode"], "DockerBridge");
    assert_eq!(
        body1["HostConfig"]["Binds"][0],
        "/srv/subgate/conf:/etc/subconverter:ro"
    );
    let port_key = format!("{conv_port}/tcp");
    assert!(body1["ExposedPorts"].get(&port_key).is_some(), "{body1}");
    assert_eq!(
        body1["HostConfig"]["PortBindings"][&port_key][0]["HostIp"],
        "127.0.0.1"
    );
    assert_eq!(
        body1["HostConfig"]["PortBindings"][&port_key][0]["HostPort"],
        "18888"
    );
    assert_eq!(body1["HostConfig"]["DNS"][0], "1.1.1.1");
    assert_eq!(
        body1["HostConfig"]["ExtraHosts"][0],
        "host.docker.internal:host-gateway"
    );
    assert_eq!(body1["HostConfig"]["RestartPolicy"]["Name"], "on-failure");
    assert!(
        body1["Env"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item == "SUBCONVERTER_FEATURE=1")
    );
    assert_eq!(
        body1["NetworkingConfig"]["EndpointsConfig"]["DockerBridge"]["Aliases"],
        json!(["dock1"])
    );

    // Legacy generated container names are migrated to the user-defined name on startup.
    {
        let mut containers = docker_state.containers.lock().unwrap();
        containers.values_mut().next().unwrap().name = "subgate-dock1-1-1".into();
    }
    let mut legacy_record = state.db.get_converter(dock_id).unwrap().unwrap();
    legacy_record.container_name = "subgate-dock1-1-1".into();
    state.db.update_converter(&legacy_record).unwrap();
    crate::converters::migrate_managed_container_names(&state).await;
    assert_eq!(mock_single_container_name(&docker_state), "dock1");
    assert_eq!(
        state.db.get_converter(dock_id).unwrap().unwrap().container_name,
        "dock1"
    );

    // Container config validation and live reconfigure (rebuilds container, keeps traffic working).
    let bad_config = auth(client
        .patch(format!("{admin_base}/api/admin/converters/{dock_id}")))
        .json(&json!({
            "dockerConfig": { "mounts": [{ "source": "/srv/x", "target": "relative/path" }] }
        }))
        .send().await.unwrap();
    assert_eq!(bad_config.status(), StatusCode::BAD_REQUEST);
    let reconfigured: serde_json::Value = auth(client
        .patch(format!("{admin_base}/api/admin/converters/{dock_id}")))
        .json(&json!({
            "dockerConfig": {
                "network": "DockerBridge",
                "mounts": [{ "source": "/srv/subgate/conf2", "target": "/etc/subconverter", "readOnly": false }],
                "ports": [{ "hostIp": "0.0.0.0", "hostPort": 18889, "containerPort": conv_port, "protocol": "tcp" }],
                "dns": ["8.8.8.8"],
                "extraHosts": [],
                "restartPolicy": "always"
            }
        }))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(reconfigured["ok"], true, "{reconfigured}");
    assert_eq!(reconfigured["instance"]["status"], "running");
    assert_eq!(reconfigured["instance"]["dockerConfig"]["restartPolicy"], "always");
    let dock_url_reconfigured = reconfigured["instance"]["url"].as_str().unwrap().to_string();
    assert_ne!(dock_url1, dock_url_reconfigured);
    assert_eq!(mock_container_count(&docker_state), 1);
    assert_eq!(mock_single_container_name(&docker_state), "dock1");
    let body_re = mock_single_container_body(&docker_state);
    assert_eq!(
        body_re["HostConfig"]["Binds"][0],
        "/srv/subgate/conf2:/etc/subconverter:rw"
    );
    assert_eq!(body_re["HostConfig"]["DNS"][0], "8.8.8.8");
    assert_eq!(body_re["HostConfig"]["RestartPolicy"]["Name"], "always");
    let res = client
        .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=afterreconfig"))
        .send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.text().await.unwrap().contains("dock1-sub"));

    // Managed backend is protected from direct mutation/deletion.
    let mutate_managed = auth(client.patch(format!("{admin_base}/api/admin/backends/{dock_backend_id}")))
        .json(&json!({ "url": "http://127.0.0.1:9" }))
        .send().await.unwrap();
    assert!(!mutate_managed.status().is_success());
    let delete_managed = auth(client.delete(format!("{admin_base}/api/admin/backends/{dock_backend_id}")))
        .send().await.unwrap();
    assert!(!delete_managed.status().is_success());

    // Public traffic flows through the managed backend.
    for index in 0..6 {
        let res = client
            .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=sug{index}"))
            .send().await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = res.text().await.unwrap();
        assert!(body.contains("dock1-sub"), "unexpected body: {body}");
    }

    let suggestions: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends/weight-suggestions")))
        .send().await.unwrap().json().await.unwrap();
    let sug_items = suggestions["items"].as_array().unwrap();
    let dock_sug = sug_items.iter().find(|item| item["backendId"] == dock_backend_id)
        .expect("dock1 suggestion present");
    assert!(dock_sug["requests"].as_u64().unwrap() >= 6);
    assert!(dock_sug["suggestedWeight"].as_u64().unwrap() >= 1);
    assert!(dock_sug["rationale"].as_str().unwrap().contains("成功率"));
    assert!(suggestions["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("不会自动修改")));

    // Check-update reports no update, then mock registry advances.
    let chk: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/check-update")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(chk["updateAvailable"], false, "{chk}");
    *docker_state.remote_digest.lock().unwrap() = "sha256:digest02".into();
    *docker_state.remote_image_id.lock().unwrap() = "sha256:image02".into();
    let chk2: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/check-update")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(chk2["updateAvailable"], true, "{chk2}");
    assert_eq!(chk2["latest"], "sha256:digest02");

    // Blue-green update: new container healthy, backend switched, old container removed.
    let updated: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/update")))
        .json(&json!({}))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(updated["updated"], true, "update failed: {updated}");
    assert_eq!(updated["instance"]["currentDigest"], "sha256:digest02");
    assert_eq!(updated["instance"]["dockerConfig"]["restartPolicy"], "always");
    assert_eq!(mock_single_container_body(&docker_state)["HostConfig"]["RestartPolicy"]["Name"], "always");
    assert_eq!(updated["instance"]["hasPreviousVersion"], true);
    let dock_url2 = updated["instance"]["url"].as_str().unwrap().to_string();
    assert_ne!(dock_url1, dock_url2);
    assert_eq!(mock_container_count(&docker_state), 1);
    let res = client
        .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=afterupdate"))
        .send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.text().await.unwrap().contains("dock1-sub"));

    // Failed update (health check fails) keeps old version running and cleans up the new container.
    *docker_state.remote_digest.lock().unwrap() = "sha256:digestbad".into();
    *docker_state.remote_image_id.lock().unwrap() = "sha256:imagebad".into();
    let bad_update = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/update")))
        .json(&json!({}))
        .send().await.unwrap();
    assert!(!bad_update.status().is_success(), "bad update must fail");
    let bad_body: serde_json::Value = bad_update.json().await.unwrap();
    assert_eq!(bad_body["instance"]["status"], "running");
    assert_eq!(bad_body["instance"]["currentDigest"], "sha256:digest02");
    assert_eq!(bad_body["instance"]["url"], dock_url2);
    assert_eq!(mock_container_count(&docker_state), 1);
    assert!(bad_body["instance"]["lastError"].as_str().unwrap().contains("更新失败"));
    let res = client
        .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=afterbad"))
        .send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.text().await.unwrap().contains("dock1-sub"));

    // Rollback restores previous image and a healthy container.
    let rolled: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/rollback")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(rolled["ok"], true, "rollback failed: {rolled}");
    assert_eq!(rolled["instance"]["currentDigest"], "sha256:digest01");
    assert_eq!(rolled["instance"]["dockerConfig"]["restartPolicy"], "always");
    assert_eq!(rolled["instance"]["imageId"], "sha256:image01");
    assert_eq!(rolled["instance"]["hasPreviousVersion"], true);
    assert_eq!(mock_container_count(&docker_state), 1);
    let res = client
        .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=afterrollback"))
        .send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.text().await.unwrap().contains("dock1-sub"));

    // Stop / start lifecycle with logs.
    let stopped: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/stop")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(stopped["instance"]["status"], "stopped");
    let backends_after_stop: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
        .send().await.unwrap().json().await.unwrap();
    let managed_backend = backends_after_stop["items"].as_array().unwrap()
        .iter().find(|item| item["id"] == dock_backend_id).unwrap();
    assert_eq!(managed_backend["enabled"], false);
    let started: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/start")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(started["instance"]["status"], "running", "{started}");
    let logs: serde_json::Value = auth(client
        .get(format!("{admin_base}/api/admin/converters/{dock_id}/logs?tail=10")))
        .send().await.unwrap().json().await.unwrap();
    assert!(logs["logs"].as_str().unwrap().contains("mock-log-line"));

    // Reconfiguring a stopped instance drops the stale container and rebuilds on next start.
    let stopped_again: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/stop")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(stopped_again["instance"]["status"], "stopped");
    let stopped_cfg: serde_json::Value = auth(client
        .patch(format!("{admin_base}/api/admin/converters/{dock_id}")))
        .json(&json!({
            "dockerConfig": {
                "network": "DockerBridge",
                "mounts": [],
                "ports": [],
                "dns": ["9.9.9.9"],
                "extraHosts": [],
                "restartPolicy": "unless-stopped"
            }
        }))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(stopped_cfg["ok"], true, "{stopped_cfg}");
    assert_eq!(stopped_cfg["instance"]["status"], "stopped");
    assert_eq!(stopped_cfg["instance"]["dockerConfig"]["dns"][0], "9.9.9.9");
    assert_eq!(mock_container_count(&docker_state), 0);
    *docker_state.remote_digest.lock().unwrap() = "sha256:digest01".into();
    *docker_state.remote_image_id.lock().unwrap() = "sha256:image01".into();
    docker_state
        .image_refs
        .lock()
        .unwrap()
        .insert("asdlokj1qpi23/subconverter:latest".into(), "sha256:image01".into());
    let restarted: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/start")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(restarted["instance"]["status"], "running", "{restarted}");
    assert_eq!(mock_container_count(&docker_state), 1);
    let body_stopped_re = mock_single_container_body(&docker_state);
    assert_eq!(body_stopped_re["HostConfig"]["DNS"][0], "9.9.9.9");
    assert_eq!(body_stopped_re["HostConfig"]["RestartPolicy"]["Name"], "unless-stopped");

    // Only subconverter is supported: adapter engine installs are rejected.
    let rejected_adapter = auth(client.post(format!("{admin_base}/api/admin/converters")))
        .json(&json!({
            "name": "adapt1",
            "engine": "adapter",
            "driver": "docker",
            "image": "mock/adapter:latest",
            "port": conv_port
        }))
        .send().await.unwrap();
    assert_eq!(rejected_adapter.status(), StatusCode::BAD_REQUEST);
    assert_eq!(mock_container_count(&docker_state), 1);

    // Auto-update sweep: dock1 is due, mock registry advances to digest03.
    if let Some(mut record) = state.db.get_converter(dock_id).unwrap() {
        record.last_checked_at = Some(crate::db::now_ms() - 10 * 60 * 1000);
        state.db.update_converter(&record).unwrap();
    }
    *docker_state.remote_digest.lock().unwrap() = "sha256:digest03".into();
    *docker_state.remote_image_id.lock().unwrap() = "sha256:image03".into();
    let sweep: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/auto-update/run")))
        .send().await.unwrap().json().await.unwrap();
    let results = sweep["results"].as_array().unwrap();
    assert!(
        results.iter().any(|r| r["name"] == "dock1" && r["updated"] == true),
        "auto update sweep did not update dock1: {sweep}"
    );
    let dock_after_sweep: serde_json::Value = auth(client
        .get(format!("{admin_base}/api/admin/converters/{dock_id}")))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(dock_after_sweep["instance"]["currentDigest"], "sha256:digest03");
    let res = client
        .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=aftersweep"))
        .send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.text().await.unwrap().contains("dock1-sub"));

    // Async operation tasks expose status and incremental logs.
    let async_check = auth(client
        .post(format!("{admin_base}/api/admin/converters/{dock_id}/check-update?async=1")))
        .send().await.unwrap();
    assert_eq!(async_check.status(), StatusCode::ACCEPTED);
    let async_check_body: serde_json::Value = async_check.json().await.unwrap();
    let check_task_id = async_check_body["task"]["id"].as_u64().unwrap();
    let check_task = wait_converter_task(&client, &admin_base, check_task_id, &auth).await;
    assert_eq!(check_task["status"], "success", "{check_task}");
    assert_eq!(check_task["action"], "check-update");
    assert!(check_task["logs"].as_array().unwrap().len() >= 3, "{check_task}");
    let task_list: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/converters/tasks")))
        .send().await.unwrap().json().await.unwrap();
    assert!(task_list["tasks"].as_array().unwrap().iter().any(|t| t["id"] == check_task_id));

    // Uninstall removes containers and managed backends.
    let del_dock = auth(client.delete(format!("{admin_base}/api/admin/converters/{dock_id}")))
        .send().await.unwrap();
    assert!(del_dock.status().is_success());
    assert_eq!(mock_container_count(&docker_state), 0);
    let backends_final: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
        .send().await.unwrap().json().await.unwrap();
    let items_final = backends_final["items"].as_array().unwrap();
    assert!(!items_final.iter().any(|item| item["id"] == dock_backend_id));

    // Async install and async uninstall complete as tracked tasks with logs.
    docker_state.local_images.lock().unwrap().clear();
    docker_state.image_refs.lock().unwrap().clear();
    let async_install = auth(client.post(format!("{admin_base}/api/admin/converters?async=1")))
        .json(&json!({
            "name": "dock2",
            "engine": "subconverter",
            "driver": "docker",
            "image": "asdlokj1qpi23/subconverter:latest",
            "port": conv_port,
            "dockerConfig": { "network": "bridge", "mounts": [], "ports": [], "dns": [], "extraHosts": [] }
        }))
        .send().await.unwrap();
    assert_eq!(async_install.status(), StatusCode::ACCEPTED);
    let async_install_body: serde_json::Value = async_install.json().await.unwrap();
    let install_task_id = async_install_body["task"]["id"].as_u64().unwrap();
    let install_task = wait_converter_task(&client, &admin_base, install_task_id, &auth).await;
    assert_eq!(install_task["status"], "success", "{install_task}");
    assert_eq!(install_task["action"], "install");
    let install_logs = install_task["logs"].as_array().unwrap();
    assert!(
        install_logs.iter().any(|line| line["text"].as_str().unwrap_or("").contains("健康检查通过")),
        "{install_task}"
    );
    assert!(
        install_logs.iter().any(|line| line["text"].as_str().unwrap_or("").contains("镜像拉取完成")),
        "{install_task}"
    );
    let installed_async: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/converters")))
        .send().await.unwrap().json().await.unwrap();
    let dock2 = installed_async["items"].as_array().unwrap().iter()
        .find(|item| item["name"] == "dock2").expect("dock2 installed");
    assert_eq!(dock2["status"], "running");
    assert_eq!(dock2["dockerConfig"]["restartPolicy"], "unless-stopped");
    let created = mock_single_container_body(&docker_state);
    assert_eq!(created["HostConfig"]["RestartPolicy"]["Name"], "unless-stopped");
    let dock2_id = dock2["id"].as_i64().unwrap();
    let async_delete = auth(client
        .delete(format!("{admin_base}/api/admin/converters/{dock2_id}?async=1")))
        .send().await.unwrap();
    assert_eq!(async_delete.status(), StatusCode::ACCEPTED);
    let async_delete_body: serde_json::Value = async_delete.json().await.unwrap();
    let delete_task_id = async_delete_body["task"]["id"].as_u64().unwrap();
    let delete_task = wait_converter_task(&client, &admin_base, delete_task_id, &auth).await;
    assert_eq!(delete_task["status"], "success", "{delete_task}");
    assert_eq!(delete_task["action"], "uninstall");
    assert_eq!(mock_container_count(&docker_state), 0);
    let after_async_delete: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/converters")))
        .send().await.unwrap().json().await.unwrap();
    assert!(!after_async_delete["items"].as_array().unwrap().iter().any(|item| item["name"] == "dock2"));
    let _ = std::fs::remove_dir_all(&state.config.converters_dir);
}

#[tokio::test]
async fn bind_deployed_converter_reuses_runtime() {
    let port_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let conv_port = port_listener.local_addr().unwrap().port();
    drop(port_listener);
    let docker_state = MockDockerState::new();
    let docker_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let docker_addr = docker_listener.local_addr().unwrap();
    let docker_router = mock_docker_router(docker_state.clone());
    tokio::spawn(async move {
        axum::serve(docker_listener, docker_router).await.unwrap();
    });
    let docker_base = format!("http://{docker_addr}");
    let (state, public_base, admin_base, client) = test_admin_state().await;
    // The mock container serves marker text via ordinary forwarding, not anonymous lists.
    let mut settings = (*state.get_settings()).clone();
    settings.node_mask_enabled = false;
    state.set_settings(settings);
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");
    let saved = auth(client.put(format!("{admin_base}/api/admin/converters/settings")))
        .json(&json!({ "dockerApiUrl": docker_base, "dockerNetwork": "bridge" }))
        .send().await.unwrap();
    assert_eq!(saved.status(), StatusCode::OK);

    let install = auth(client.post(format!("{admin_base}/api/admin/converters")))
        .json(&json!({
            "name": "bind1",
            "engine": "subconverter",
            "driver": "docker",
            "image": "asdlokj1qpi23/subconverter:latest",
            "port": conv_port
        }))
        .send().await.unwrap();
    let install_status = install.status();
    let installed: serde_json::Value = install.json().await.unwrap();
    assert_eq!(install_status, StatusCode::OK, "install failed: {installed}");
    let conv_id = installed["instance"]["id"].as_i64().unwrap();
    let old_backend_id = installed["instance"]["backendId"].as_i64().unwrap();

    // Managed backend can be adjusted without resending URL/token.
    let edit_res = auth(client.patch(format!("{admin_base}/api/admin/backends/{old_backend_id}")))
        .json(&json!({
            "name": "bind1",
            "weight": 55,
            "enabled": true,
            "drain": false,
            "timeoutMs": 0,
            "tags": "东京,主力"
        }))
        .send().await.unwrap();
    assert_eq!(edit_res.status(), StatusCode::OK);
    let backends_after_edit: serde_json::Value = auth(client.get(format!("{admin_base}/api/admin/backends")))
        .send().await.unwrap().json().await.unwrap();
    let managed_edit = backends_after_edit["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == old_backend_id)
        .expect("managed backend present");
    assert_eq!(managed_edit["name"], "bind1");
    assert_eq!(managed_edit["weight"], 55);
    assert!(managed_edit["tags"].as_str().unwrap().contains("东京"));
    assert_eq!(managed_edit["source"], "managed");

    // Binding an already-linked converter is idempotent and applies overrides without duplicating.
    let linked: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{conv_id}/bind-backend")))
        .json(&json!({ "weight": 42, "timeoutMs": 5000, "tags": "东京,主力" }))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(linked["ok"], true, "{linked}");
    assert_eq!(linked["alreadyLinked"], true);
    assert_eq!(linked["backendId"], old_backend_id);
    assert_eq!(linked["backend"]["weight"], 42);
    assert_eq!(linked["backend"]["timeoutMs"], 5000);
    let linked_tags = linked["backend"]["tags"].as_str().unwrap();
    assert!(linked_tags.contains("managed") && linked_tags.contains("subconverter") && linked_tags.contains("东京"));
    // Simulate a legacy/unbound instance: binding recreates the managed backend from converter runtime.
    let backends_before_unlink = state.db.list_backends().unwrap().len();
    let mut record = state.db.get_converter(conv_id).unwrap().unwrap();
    record.backend_id = None;
    state.db.update_converter(&record).unwrap();
    state.db.delete_backend(old_backend_id).unwrap();
    crate::admin::reload_pool_from_db(&state).unwrap();
    let rebound: serde_json::Value = auth(client
        .post(format!("{admin_base}/api/admin/converters/{conv_id}/bind-backend")))
        .json(&json!({ "weight": 37, "enabled": true, "timeoutMs": 8000, "tags": "高配,东京" }))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(rebound["ok"], true, "{rebound}");
    assert_eq!(rebound["alreadyLinked"], false);
    let new_backend_id = rebound["backendId"].as_i64().unwrap();
    assert_ne!(new_backend_id, old_backend_id);
    assert_eq!(rebound["instance"]["backendId"], new_backend_id);
    assert_eq!(rebound["backend"]["source"], "managed");
    assert_eq!(rebound["backend"]["name"], "bind1");
    assert_eq!(rebound["backend"]["weight"], 37);
    assert_eq!(rebound["backend"]["timeoutMs"], 8000);
    assert!(rebound["backend"]["url"].as_str().unwrap().starts_with("http://127.0.0."));
    let rebound_tags = rebound["backend"]["tags"].as_str().unwrap();
    assert!(rebound_tags.contains("managed") && rebound_tags.contains("subconverter") && rebound_tags.contains("高配"));
    assert_eq!(state.db.list_backends().unwrap().len(), backends_before_unlink);
    let res = client
        .get(format!("{public_base}/sub?target=clash&url=https%3A%2F%2Fexample.com%2Fsub&cb=boundrebind"))
        .send().await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.text().await.unwrap().contains("bind1-sub"));

    // Binding a stopped/unbound converter returns a clear error instead of a broken backend.
    let stopped = auth(client.post(format!("{admin_base}/api/admin/converters/{conv_id}/stop")))
        .send().await.unwrap();
    assert_eq!(stopped.status(), StatusCode::OK);
    let mut record = state.db.get_converter(conv_id).unwrap().unwrap();
    record.backend_id = None;
    state.db.update_converter(&record).unwrap();
    state.db.delete_backend(new_backend_id).unwrap();
    crate::admin::reload_pool_from_db(&state).unwrap();
    let failed = auth(client
        .post(format!("{admin_base}/api/admin/converters/{conv_id}/bind-backend")))
        .json(&json!({}))
        .send().await.unwrap();
    assert_eq!(failed.status(), StatusCode::BAD_REQUEST);
    let failed_body: serde_json::Value = failed.json().await.unwrap();
    assert!(failed_body["error"].as_str().unwrap().contains("未运行"), "{failed_body}");
    let _ = std::fs::remove_dir_all(&state.config.converters_dir);
}

#[tokio::test]
async fn process_converter_mode_is_removed_and_legacy_instances_can_be_uninstalled() {
    let (state, _public_base, admin_base, client) = test_admin_state().await;
    let auth = |req: reqwest::RequestBuilder| req.bearer_auth("test-admin-secret");

    let rejected = auth(client.post(format!("{admin_base}/api/admin/converters")))
        .json(&json!({
            "name": "proc1",
            "engine": "subconverter",
            "driver": "process",
            "port": 25500,
            "command": "bun",
            "args": ["{binary}"],
            "binaryUrl": "https://example.com/converter-linux-arm64"
        }))
        .send().await.unwrap();
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    let rejected_body: serde_json::Value = rejected.json().await.unwrap();
    assert!(rejected_body["error"].as_str().unwrap().contains("仅支持 Docker"), "{rejected_body}");

    let mut legacy = crate::converters::ConverterRecord::new("proc-legacy", "subconverter", "process");
    legacy.status = "running".into();
    legacy.port = 25500;
    let legacy = state.db.insert_converter(&legacy).unwrap();
    let started = auth(client.post(format!("{admin_base}/api/admin/converters/{}/start", legacy.id)))
        .send().await.unwrap();
    assert_eq!(started.status(), StatusCode::BAD_REQUEST);
    let deleted = auth(client.delete(format!("{admin_base}/api/admin/converters/{}", legacy.id)))
        .send().await.unwrap();
    assert!(deleted.status().is_success());
    assert!(state.db.get_converter(legacy.id).unwrap().is_none());
}
