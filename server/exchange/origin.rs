//! Origin-owned transformation. The final renderer never sees a backend document.
use super::{Failure, Job, backends, formats, planner::Route, rules::local, v2};
use crate::{
    app::AppState,
    cache::CachedResponse,
    node_mask::{self, MaskedRequest},
    upstream::Backend,
};
use serde_yaml::Value;
use std::time::Duration;

/// Optional public default nodes. Only the process owner selects this file; it is
/// read once at startup, never from an input path or a remotely supplied template.
pub(super) fn insert_nodes() -> Option<String> {
    use std::io::Read;
    let path = std::env::var_os("EXCHANGE_INSERT_FILE").filter(|p| !p.is_empty())?;
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut raw = Vec::new();
    file.take(1_048_577).read_to_end(&mut raw).ok()?;
    if raw.is_empty() || raw.len() > 1_048_576 {
        return None;
    }
    Some(format!(
        "data:text/plain;base64,{}",
        crate::aggregation::encode_base64_standard(&raw)
    ))
}

#[derive(Default)]
pub(super) struct Origin {
    mask: Option<MaskedRequest>,
    source_failure: Option<Failure>,
    wire: Option<v2::Submission>,
    rule: Option<local::LocalRule>,
}
impl Origin {
    pub(super) async fn run(
        &mut self,
        state: &AppState,
        job: &Job<'_>,
        peer: Option<(&Backend, Route, Duration, std::time::Instant)>,
    ) -> Result<CachedResponse, Failure> {
        if let Some(error) = self.source_failure {
            return Err(error);
        }
        if self.mask.is_none() {
            if self.rule.is_none() {
                let ini = if let Some(raw) = job.external() {
                    Some(local::external(state, &raw).await?)
                } else {
                    job.ini.clone()
                };
                if let Some(text) = ini {
                    let agent = crate::proxy::upstream_user_agent(job.headers);
                    let ua = agent.as_ref().and_then(|h| h.to_str().ok()).unwrap_or_default();
                    let use_providers = formats::supports_rule_providers(job.target, ua, job.query);
                    self.rule = Some(
                        local::LocalRule::compile_with_providers(
                            state,
                            &text,
                            job.target,
                            use_providers,
                        )
                        .await?,
                    );
                }
            }
            let mut query = job.query.to_owned();
            if formats::flag(job.query, "insert") {
                let data = state.exchange.insert.as_deref().ok_or(formats::NO_INSERT)?;
                let prefix = url::form_urlencoded::Serializer::new(String::new())
                    .append_pair("url", data)
                    .finish();
                query = format!("{prefix}&{query}");
            }
            let mask = node_mask::prepare_snapshot_with_sources(
                state,
                &query,
                job.headers,
                job.short_code,
                job.canonical.map(|s| s.yaml.as_bytes()).or(job.aggregate),
                job.sources,
            )
            .await
            .map_err(super::transport::convert_error)
            .inspect_err(|error| {
                // Retrying an executor must not fetch a metered source again.
                if job.sources.is_some_and(|s| !s.is_empty()) {
                    self.source_failure = Some(*error);
                }
            })?;
            mask.mark_dispatching();
            self.mask = Some(mask);
        }
        let mask = self.mask.as_mut().ok_or(Failure::OUTPUT)?;
        let mut nodes = mask
            .restored_nodes()
            .map_err(|_| Failure::new(502, "mask_restore_failed", false))?;
        // Aggregation already filtered and sorted nodes in A. Apply its private source
        // labels before reordering by B's receipt, never to a remote document.
        let mut labels = mask.source_labels();
        if let Some(snapshot) = job.canonical {
            if snapshot.labels.len() != labels.len() || formats::flag(job.query, "sort") {
                return Err(Failure::OUTPUT);
            }
            labels.clone_from(&snapshot.labels);
        }
        if let Some((b, route, budget, deadline)) = peer {
            mask.mark_backend(&b.name);
            if self.wire.is_none() {
                self.wire = Some(v2::Submission::build(job, mask)?);
            }
            let wire = self.wire.as_mut().ok_or(Failure::INVALID)?;
            let budget = budget.min(deadline.saturating_duration_since(std::time::Instant::now()));
            if budget.as_millis() == 0 {
                return Err(Failure::TIMEOUT);
            }
            let order = tokio::time::timeout(budget, async {
                match route {
                    Route::Private => v2::execute_private(state, b, wire, budget).await,
                    Route::Native => {
                        let caps = backends::negotiated(state, b).ok_or(Failure::UNAVAILABLE)?;
                        let path = super::cascade::Trace::origin(state, budget);
                        v2::push(state, b, wire, &caps, path)
                            .await
                            .map(|(order, _)| order)
                    }
                }
            })
            .await
            .map_err(|_| Failure::TIMEOUT)??;
            let original = nodes["proxies"].as_sequence_mut().ok_or(Failure::OUTPUT)?;
            if order.len() != original.len() || order.len() != labels.len() {
                return Err(Failure::OUTPUT);
            }
            // Sort and all name-dependent operations are local. Preserve the user's explicit order.
            if !formats::flag(job.query, "sort") {
                let mut batch = std::mem::take(original);
                let mut tags = std::mem::take(&mut labels);
                for i in order {
                    original.push(std::mem::replace(&mut batch[i], Value::Null));
                    labels.push(std::mem::take(&mut tags[i]));
                }
            }
        }
        // The preview consumes this document too. Count only nodes the selected
        // protocol will actually export; node-only targets never carry rule groups.
        if formats::node_only(job.target) {
            let proxies = nodes["proxies"].as_sequence_mut().ok_or(Failure::OUTPUT)?;
            proxies.retain(|p| {
                p["type"].as_str().is_some_and(|kind| {
                    crate::aggregation::render::matches_target(job.target, kind)
                })
            });
            if proxies.is_empty() {
                return Err(Failure::new(422, "node_not_representable", false));
            }
            labels.clear();
        }
        let body = local::assemble(
            nodes,
            &labels,
            self.rule.as_ref(),
            formats::node_only(job.target)
                || formats::flag(job.query, "list")
                || (job.target == "mellow" && self.rule.is_none()),
        )?;
        let mut response = CachedResponse {
            body: body.into(),
            status: 200,
            headers: vec![],
        };
        if let Some(rule) = &self.rule
            && rule.skipped_url_regex > 0
        {
            response.headers.push((
                formats::SKIPPED_URL_REGEX.into(),
                rule.skipped_url_regex.to_string(),
            ));
        }
        mask.apply_local_headers(&mut response);
        Ok(response)
    }
    pub(super) fn take(&mut self) -> Option<MaskedRequest> {
        self.mask.take()
    }
}
