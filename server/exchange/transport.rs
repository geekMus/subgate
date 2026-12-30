use super::{
    Failure, backends,
    native::{self, Payload},
    planner::{self, Route},
    rules,
};
use crate::{
    app::AppState,
    cache::CachedResponse,
    models::AttemptRecord,
    node_mask::{self, MaskedRequest},
    proxy::DispatchResult,
    upstream::{Backend, SelectionContext},
};
use axum::http::HeaderMap;
use bytes::Bytes;
use std::time::{Duration, Instant};
use url::form_urlencoded;

pub struct Job<'a> {
    pub target: &'a str,
    pub query: &'a str,
    pub headers: &'a HeaderMap,
    pub mask: bool,
    pub aggregate: Option<&'a [u8]>,
    pub canonical: Option<&'a crate::aggregation::ConversionSnapshot>,
    pub short_code: Option<&'a str>,
    pub ini: Option<String>,
}

pub(super) async fn read(res: reqwest::Response) -> Result<CachedResponse, Failure> {
    let status = res.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(match status {
            401 | 403 => Failure::AUTH,
            429 => Failure::BUSY,
            504 => Failure::TIMEOUT,
            500..=599 => Failure::UNAVAILABLE,
            _ => Failure::OUTPUT,
        });
    }
    let headers = res
        .headers()
        .iter()
        .filter(|(key, _)| {
            matches!(
                key.as_str(),
                "content-type" | "profile-update-interval" | "subscription-userinfo"
            )
        })
        .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_owned())))
        .collect();
    let body = crate::net_guard::read_response_bytes_limited(res, 16 * 1024 * 1024)
        .await
        .map_err(|_| Failure::OUTPUT)?;
    if body.is_empty() || body.starts_with(b"<") {
        return Err(Failure::OUTPUT);
    }
    Ok(CachedResponse {
        status,
        headers,
        body: body.into(),
    })
}

struct Pull<'a> {
    query: &'a str,
    sources: Vec<(String, Bytes)>,
    ini: Option<&'a str>,
    snapshot: Option<&'a rules::RuleSnapshot>,
    check_reads: bool,
}
async fn pull(
    state: &AppState,
    b: &Backend,
    job: Pull<'_>,
    budget: Duration,
) -> Result<(CachedResponse, Vec<String>), Failure> {
    let endpoint = backends::resolve(state, b).await?;
    let mut resources = state
        .exchange
        .store
        .lease(&endpoint.base, endpoint.peer, budget);
    let mut urls = Vec::new();
    let mut tagged = Vec::new();
    for (tag, body) in job.sources {
        let url = resources.publish(body)?;
        tagged.push(format!("{tag}{url}"));
        urls.push(url);
    }
    let ini = if let Some(snapshot) = job.snapshot {
        Some(snapshot.render(|d| resources.publish(Bytes::copy_from_slice(d)))?)
    } else {
        job.ini.map(str::to_owned)
    };
    let query = {
        let mut out = form_urlencoded::Serializer::new(String::new());
        for (k, v) in form_urlencoded::parse(job.query.as_bytes()) {
            if (!urls.is_empty() && k.eq_ignore_ascii_case("url"))
                || (ini.is_some() && k.eq_ignore_ascii_case("config"))
                || k.eq_ignore_ascii_case("token")
            {
                continue;
            }
            out.append_pair(&k, &v);
        }
        if !urls.is_empty() {
            out.append_pair("url", &tagged.join("|"));
        }
        if let Some(data) = ini {
            out.append_pair("config", &resources.publish(data.into())?);
        }
        out.finish()
    };
    let target = b
        .adapter()
        .build_proxy_request(&endpoint.origin, "/sub", &query, &b.token)
        .map_err(|_| Failure::UNSUPPORTED)?;
    let response = endpoint
        .client
        .get(target.url)
        .header("x-subgate-executor", "private")
        .header(
            crate::short_links::SUBGATE_DEPTH_HEADER,
            crate::short_links::MAX_SUBGATE_FORWARD_DEPTH.to_string(),
        )
        .send()
        .await
        .map_err(|_| Failure::UNAVAILABLE)?;
    let data = read(response).await?;
    if job.check_reads && !resources.all_read() {
        return Err(Failure::UNREACHABLE);
    }
    Ok((data, urls))
}

pub(super) async fn probe_private(state: &AppState, b: &Backend) -> Result<(), Failure> {
    let source = Bytes::from_static(
        b"proxies:\n  - {name: 'SG-CHECK', type: http, server: example.invalid, port: 443}\n",
    );
    let check = Pull {
        query: "target=clash&new_name=true&emoji=false",
        sources: vec![(String::new(), source)],
        ini: Some(
            "[custom]\ncustom_proxy_group=SGTest`select`.*\nruleset=SGTest,[]FINAL\nenable_rule_generator=true\n",
        ),
        snapshot: None,
        check_reads: true,
    };
    let (res, _) = pull(state, b, check, Duration::from_secs(6)).await?;
    let text = String::from_utf8_lossy(&res.body);
    if !text.contains("SG-CHECK") || !text.contains("SGTest") {
        return Err(Failure::OUTPUT);
    }
    Ok(())
}

/// One terminal attempt. v2 owns the pool lease and retry budget across both
/// kinds of executor; this function must not start a nested retry loop.
pub(super) async fn normalize(
    state: &AppState,
    b: &Backend,
    sources: &[String],
    timeout: Duration,
) -> Result<CachedResponse, Failure> {
    let task = Pull {
        query: "target=clash&new_name=true&list=true&emoji=false&insert=false&sort=false",
        sources: sources
            .iter()
            .map(|s| (String::new(), Bytes::copy_from_slice(s.as_bytes())))
            .collect(),
        ini: None,
        snapshot: None,
        check_reads: true,
    };
    pull(state, b, task, timeout)
        .await
        .map(|(response, _)| response)
}

/// V1 is always terminal. A private converter is never a native relay.
pub(super) async fn receive(
    state: &AppState,
    ip: &str,
    input: &Payload,
) -> Result<CachedResponse, Failure> {
    let query = {
        let mut s = form_urlencoded::Serializer::new(String::new());
        s.append_pair("target", &input.target)
            .extend_pairs(&input.options);
        s.finish()
    };
    let ctx = SelectionContext {
        client_ip: ip.to_owned(),
        sub_id: None,
        sticky_url: String::new(),
    };
    let routing = state.pool.routing();
    let budget = Duration::from_millis(routing.total_timeout_ms.min(30000));
    let deadline = Instant::now() + budget;
    let mut tried = Vec::new();
    let mut failure = Failure::UNAVAILABLE;
    let eligible = state
        .pool
        .backends()
        .into_iter()
        .filter(|b| b.enabled && !b.drain && backends::can_execute(state, b))
        .map(|b| b.id)
        .collect::<Vec<_>>();
    for _ in 0..routing.max_attempts.max(1) {
        let Some(lease) = state.pool.pick_compatible(&ctx, &tried, &eligible) else {
            break;
        };
        let b = lease.backend_arc();
        tried.push(b.id);
        let started = Instant::now();
        let timeout = deadline
            .saturating_duration_since(started)
            .min(Duration::from_millis(
                b.timeout_ms.unwrap_or(routing.attempt_timeout_ms),
            ));
        if timeout.is_zero() {
            return Err(Failure::TIMEOUT);
        }
        let task = Pull {
            query: &query,
            sources: input
                .sources
                .iter()
                .map(|s| (String::new(), Bytes::copy_from_slice(s.as_bytes())))
                .collect(),
            ini: None,
            snapshot: input.rule.as_ref(),
            check_reads: true,
        };
        let result = tokio::time::timeout(timeout, pull(state, &b, task, timeout))
            .await
            .unwrap_or(Err(Failure::TIMEOUT));
        let latency = started.elapsed().as_millis() as u64;
        match result {
            Ok((res, _)) => {
                lease.finish_success(latency);
                return Ok(res);
            }
            Err(e) => {
                lease.finish_neutral(latency);
                failure = e;
                if !e.retryable {
                    break;
                }
            }
        }
    }
    Err(failure)
}

pub(super) fn convert_error(e: node_mask::MaskedRequestError) -> Failure {
    match e.status {
        400 => Failure::INVALID,
        413 => Failure::LARGE,
        503 => Failure::BUSY,
        _ => Failure::new(502, "mask_prepare_failed", true),
    }
}

fn verify_nodes(masked: &MaskedRequest, data: &[u8]) -> Result<(), Failure> {
    let doc: serde_yaml::Value = serde_yaml::from_slice(data).map_err(|_| Failure::OUTPUT)?;
    let nodes = doc.get("proxies").ok_or(Failure::OUTPUT)?;
    let mut subset = serde_yaml::Mapping::new();
    subset.insert("proxies".into(), nodes.clone());
    let subset = serde_yaml::to_string(&subset).map_err(|_| Failure::OUTPUT)?;
    if !masked.validate_remote_output(subset.as_bytes()) {
        return Err(Failure::OUTPUT);
    }
    Ok(())
}
struct Prepared<'a> {
    job: Job<'a>,
    origin: super::origin::Origin,
    local: Option<MaskedRequest>,
    remote: Option<MaskedRequest>,
    payload: Option<Payload>,
    snapshot: Option<rules::RuleSnapshot>,
}
impl Prepared<'_> {
    async fn attempt(
        &mut self,
        state: &AppState,
        b: &Backend,
        method: Route,
        budget: Duration,
        deadline: Instant,
    ) -> Result<CachedResponse, Failure> {
        let job = &self.job;
        let mut result = match method {
            Route::Private => {
                if job.mask && self.local.is_none() {
                    let mask = node_mask::prepare_snapshot(
                        state,
                        job.query,
                        job.headers,
                        job.short_code,
                        job.aggregate,
                    )
                    .await
                    .map_err(convert_error)?;
                    mask.mark_dispatching();
                    self.local = Some(mask);
                }
                let sources = if let Some(mask) = self.local.as_ref() {
                    mask.mark_backend(&b.name);
                    mask.sources()
                } else {
                    job.aggregate
                        .map(|body| vec![(String::new(), Bytes::copy_from_slice(body))])
                        .unwrap_or_default()
                };
                let task = Pull {
                    query: job.query,
                    sources,
                    ini: job.ini.as_deref(),
                    snapshot: None,
                    check_reads: true,
                };
                let (mut data, urls) = tokio::time::timeout(budget, pull(state, b, task, budget))
                    .await
                    .map_err(|_| Failure::TIMEOUT)??;
                if let Some(mask) = self.local.as_mut() {
                    mask.bind_urls(&urls);
                    restore(mask, &mut data)?;
                }
                data
            }
            Route::V1 => {
                if self.payload.is_none() {
                    if self.remote.is_none() {
                        let mask = node_mask::prepare_remote_snapshot(
                            state,
                            job.query,
                            job.headers,
                            job.short_code,
                            job.canonical.map(|s| s.yaml.as_bytes()).or(job.aggregate),
                        )
                        .await
                        .map_err(convert_error)?;
                        mask.mark_dispatching();
                        self.remote = Some(mask);
                    }
                    let rule = match &job.ini {
                        Some(ini) => Some(rules::prepare(state, ini).await?),
                        None => None,
                    };
                    self.snapshot = rule;
                    let rule = self
                        .snapshot
                        .as_ref()
                        .map(rules::RuleSnapshot::for_masked_names)
                        .transpose()?;
                    self.payload = Some(Payload::build(
                        job.target,
                        job.query,
                        &self.remote.as_ref().unwrap().sources(),
                        rule,
                    )?);
                }
                let payload = self.payload.as_ref().unwrap();
                let mask = self.remote.as_mut().unwrap();
                mask.mark_backend(&b.name);
                let mut data = tokio::time::timeout(budget, native::push(state, b, payload))
                    .await
                    .map_err(|_| Failure::TIMEOUT)??;
                let clean = rules::check_output(&data.body, payload.rule.as_ref())?;
                verify_nodes(mask, &clean)?;
                data.body = clean.into();
                data.headers = vec![("content-type".into(), "text/yaml; charset=utf-8".into())];
                restore(mask, &mut data)?;
                let emoji = form_urlencoded::parse(job.query.as_bytes())
                    .any(|(k, v)| k == "emoji" && matches!(v.as_ref(), "true" | "1"));
                data.body =
                    rules::restore_groups(&data.body, self.snapshot.as_ref(), emoji)?.into();
                data
            }
            Route::V2 => {
                self.origin
                    .run(state, job, Some((b, budget, deadline)))
                    .await?
            }
        };
        if String::from_utf8_lossy(&result.body).contains("/__sg/f/") {
            return Err(Failure::OUTPUT);
        }
        result.headers.retain(|(_, v)| !v.contains("/__sg/"));
        Ok(result)
    }
}
fn restore(mask: &mut MaskedRequest, res: &mut CachedResponse) -> Result<(), Failure> {
    mask.restore_response(res)
        .map_err(|_| Failure::new(502, "mask_restore_failed", false))
}

pub(crate) async fn execute(
    state: &AppState,
    job: Job<'_>,
    ctx: &SelectionContext,
    pinned: Option<i64>,
) -> DispatchResult {
    let Ok(_permit) = state.exchange.slots.clone().try_acquire_owned() else {
        return DispatchResult::rejected(Failure::BUSY);
    };
    let routing = state.pool.routing();
    let deadline = Instant::now() + Duration::from_millis(routing.total_timeout_ms);
    match job.local(state) {
        Err(e) => return DispatchResult::rejected(e),
        Ok(true) => {
            let mut origin = super::origin::Origin::default();
            let result = tokio::time::timeout(
                deadline.saturating_duration_since(Instant::now()),
                origin.run(state, &job, None),
            )
            .await
            .unwrap_or(Err(Failure::TIMEOUT));
            match result {
                Ok(response) => {
                    return DispatchResult {
                        canonical: Some(response.body.clone()),
                        pending_mask: origin.take(),
                        failure: None,
                        response,
                        attempts: Vec::new(),
                        backend_id: None,
                        backend_name: None,
                        from_upstream: true,
                        upstream_status: None,
                        error_detail: None,
                    };
                }
                Err(e) => {
                    if let Some(mask) = origin.take() {
                        mask.finish_failure(e.reason)
                    }
                    return DispatchResult::rejected(e);
                }
            }
        }
        Ok(false) => {}
    }
    let planner::Choices {
        methods,
        mut failed,
        count,
    } = planner::candidates(state, &job, pinned, deadline).await;
    let mut data = Prepared {
        origin: Default::default(),
        job,
        local: None,
        remote: None,
        payload: None,
        snapshot: None,
    };
    let mut attempts = Vec::new();
    let mut tried = Vec::new();
    let mut eligible = methods.keys().copied().collect::<Vec<_>>();
    for _ in 0..routing.max_attempts.max(1) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            failed = Failure::TIMEOUT;
            break;
        }
        let private = eligible
            .iter()
            .copied()
            .filter(|id| methods[id].0 == Route::Private && !tried.contains(id))
            .collect::<Vec<_>>();
        let candidates = if private.is_empty() {
            &eligible
        } else {
            &private
        };
        let Some(lease) = state.pool.pick_compatible(ctx, &tried, candidates) else {
            break;
        };
        let b = lease.backend_arc();
        tried.push(b.id);
        let (mode, version, url, internal) = &methods[&b.id];
        if (*version, url, internal) != (b.updated_at, &b.url, &b.internal_url) {
            lease.finish_neutral(0);
            failed = Failure::UNAVAILABLE;
            continue;
        }
        let started = Instant::now();
        let budget = left.min(Duration::from_millis(
            b.timeout_ms.unwrap_or(routing.attempt_timeout_ms),
        ));
        let result = tokio::time::timeout(left, data.attempt(state, &b, *mode, budget, deadline))
            .await
            .unwrap_or(Err(Failure::TIMEOUT));
        let ms = started.elapsed().as_millis() as u64;
        let error = result.as_ref().err().copied();
        attempts.push(AttemptRecord {
            backend_id: b.id,
            backend_name: b.name.clone(),
            status: result.as_ref().ok().map(|r| r.status),
            latency_ms: ms,
            outcome: error.map_or("success", |e| e.reason).into(),
            error: error.map(|e| e.reason.to_string()),
        });
        match result {
            Ok(response) => {
                lease.finish_success(ms);
                let selected = match mode {
                    Route::V2 => data.origin.take(),
                    Route::V1 => data.remote.take(),
                    Route::Private => data.local.take(),
                };
                return DispatchResult {
                    pending_mask: selected,
                    canonical: (*mode == Route::V2).then(|| response.body.clone()),
                    failure: None,
                    upstream_status: Some(response.status),
                    response,
                    attempts,
                    backend_id: Some(b.id),
                    backend_name: Some(b.name.clone()),
                    from_upstream: true,
                    error_detail: None,
                };
            }
            Err(e) => {
                if *mode == Route::V2 && (e.retryable || e == Failure::AUTH) {
                    backends::invalidate_native(state, &b);
                }
                failed = e;
                lease.finish_neutral(ms);
                if !e.retryable {
                    eligible.retain(|id| methods[id].0 != *mode);
                }
                if !eligible.iter().any(|id| !tried.contains(id)) {
                    break;
                }
            }
        }
    }
    for mask in [data.local, data.remote, data.origin.take()]
        .into_iter()
        .flatten()
    {
        mask.finish_failure(failed.reason);
    }
    let mut rejection = DispatchResult::rejected(failed);
    rejection.error_detail = Some(format!(
        "{}; configured={count}; compatible={}; attempts={}",
        rejection.error_detail.unwrap_or_default(),
        methods.len(),
        attempts.len()
    ));
    rejection.attempts = attempts;
    rejection
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::ServerConfig,
        exchange::{native::Payload, rules},
    };
    use axum::http::HeaderMap;
    use serde_yaml::Value;

    #[tokio::test]
    async fn remote_rule_and_aggregate_roundtrip_uses_real_names_only_locally() {
        let mut cfg = ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        let state = AppState::new(cfg).unwrap();
        let raw=b"proxies:\n- {name: HK-01, type: socks5, server: one.example.test, port: 443}\n- {name: JP-02, type: socks5, server: two.example.test, port: 8443}\n";
        let input = "target=clash&emoji=true&new_name=true";
        let mut mask =
            node_mask::prepare_remote_snapshot(&state, input, &HeaderMap::new(), None, Some(raw))
                .await
                .unwrap();
        let snapshot = rules::prepare(
            &state,
            "[custom]\nruleset=Proxy,[]FINAL\ncustom_proxy_group=Proxy`select`HK`[]DIRECT\n",
        )
        .await
        .unwrap();
        let payload = Payload::build(
            "clash",
            input,
            &mask.sources(),
            Some(snapshot.for_masked_names().unwrap()),
        )
        .unwrap();
        let wire = serde_json::to_string(&payload).unwrap();
        for field in [
            "HK-01",
            "JP-02",
            "one.example.test",
            "two.example.test",
            "`HK`",
            "/__sg/f/",
        ] {
            assert!(!wire.contains(field));
        }
        let request: Payload = serde_json::from_str(&wire).unwrap();
        request.validate().unwrap();
        assert_eq!(request.options["emoji"], "false");
        let ini = request
            .rule
            .as_ref()
            .unwrap()
            .render(|_| unreachable!())
            .unwrap();
        assert!(ini.contains("Proxy`select`.*`[]DIRECT"));
        let mut doc: Value = serde_yaml::from_str(&request.sources[0]).unwrap();
        let names = doc["proxies"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|p| p["name"].clone())
            .chain([Value::from("DIRECT")])
            .collect::<Vec<_>>();
        doc["proxy-groups"] = serde_yaml::to_value([
            serde_json::json!({"name":"Proxy","type":"select","proxies":names}),
        ])
        .unwrap();
        doc["rules"] = serde_yaml::to_value(["MATCH,Proxy"]).unwrap();
        let verified = rules::check_output(
            serde_yaml::to_string(&doc).unwrap().as_bytes(),
            payload.rule.as_ref(),
        )
        .unwrap();
        verify_nodes(&mask, &verified).unwrap();
        let mut response = CachedResponse {
            status: 200,
            headers: vec![],
            body: verified.into(),
        };
        restore(&mut mask, &mut response).unwrap();
        let final_doc: Value = serde_yaml::from_slice(
            &rules::restore_groups(&response.body, Some(&snapshot), false).unwrap(),
        )
        .unwrap();
        assert_eq!(final_doc["proxies"][0]["server"], "one.example.test");
        assert_eq!(final_doc["proxies"][1]["name"], "JP-02");
        assert_eq!(
            final_doc["proxy-groups"][0]["proxies"],
            serde_yaml::to_value(["HK-01", "DIRECT"]).unwrap()
        );
        assert_eq!(final_doc["rules"][0], "MATCH,Proxy");
        mask.finish_success();
    }
}
