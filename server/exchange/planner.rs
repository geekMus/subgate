//! Preflight and execution share the same backend/target checks, without fetching any source.
use super::{
    Failure, Job,
    backends::{self, Transport},
    formats, rules,
};
use crate::{app::AppState, upstream::Backend};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Route {
    Private,
    V2,
    V1,
}

#[derive(serde::Serialize)]
pub(crate) struct Readiness {
    ok: bool,
    target: String,
    transport: &'static str,
    version: Option<u8>,
}
impl Readiness {
    pub(crate) fn new(target: &str, transport: &'static str, version: Option<u8>) -> Self {
        Self {
            ok: true,
            target: target.into(),
            transport,
            version,
        }
    }
}
impl Job<'_> {
    pub(super) fn external(&self) -> Option<String> {
        if self.ini.is_some() {
            return None;
        }
        formats::param(self.query, "config").filter(|v| !v.trim().is_empty())
    }
    fn check_origin(&self, state: &AppState) -> Result<(), Failure> {
        if formats::flag(self.query, "insert")
            && (self.aggregate.is_some() || state.exchange.insert.is_none())
        {
            return Err(formats::NO_INSERT);
        }
        formats::validate(
            self.target,
            self.query,
            self.ini.is_some() || self.external().is_some(),
        )?;
        if let Some(ini) = &self.ini {
            rules::local::precheck(ini, self.target)?;
        }
        if let Some(url) = self.external() {
            rules::local::check_url(&url)?;
        }
        Ok(())
    }
    pub(super) fn local(&self, state: &AppState) -> Result<bool, Failure> {
        if formats::node_only(self.target)
            || (self.target == "singbox" && self.ini.is_none() && self.external().is_none())
        {
            self.check_origin(state)?;
            return Ok(true);
        }
        Ok(false)
    }
    fn admit(&self, s: &AppState, b: &Backend, method: Transport) -> Result<Route, Failure> {
        if method == Transport::PrivatePull {
            if self.ini.is_some() && !matches!(self.target, "clash" | "clashr" | "mihomo") {
                return Err(Failure::TARGET);
            }
            return Ok(Route::Private);
        }
        let caps = backends::negotiated(s, b).ok_or(Failure::UNAVAILABLE)?;
        if !caps.targets.iter().any(|t| t == self.target) {
            return Err(Failure::TARGET);
        }
        if caps.version == 2 {
            self.check_origin(s)?;
            if (self.ini.is_some() || self.external().is_some())
                && !caps.features.iter().any(|f| f == "local-rules")
            {
                return Err(Failure::RULE);
            }
            if self.target == "surge"
                && let Some(v) = formats::param(self.query, "ver")
                && !caps
                    .features
                    .iter()
                    .filter_map(|f| f.strip_prefix("surge:"))
                    .any(|versions| versions.split(',').any(|s| s == v))
            {
                return Err(Failure::TARGET);
            }
            return Ok(Route::V2);
        }
        if self.external().is_some() {
            return Err(Failure::RULE);
        }
        super::native::Payload::options(self.query)?;
        if let Some(ini) = &self.ini {
            rules::precheck_v1(ini)?;
        }
        Ok(Route::V1)
    }
}

pub(super) struct Choices {
    pub methods: std::collections::HashMap<i64, (Route, i64, String, String)>,
    pub failed: Failure,
    pub count: usize,
}

pub(super) async fn candidates(
    state: &AppState,
    job: &Job<'_>,
    pinned: Option<i64>,
    deadline: Instant,
) -> Choices {
    let mut methods = std::collections::HashMap::new();
    let mut failed = Failure::UNAVAILABLE;
    let mut configured = false;
    let mut backends = state.pool.backends();
    backends.retain(|b| b.enabled && !b.drain && pinned.is_none_or(|id| id == b.id));
    let count = backends.len();
    // Probe cold HTTPS candidates together, with bounded fanout and per-backend single flight.
    // Do not spend a local request's deadline waiting for unrelated remote installations.
    let have_local = backends.iter().any(|b| backends::can_execute(state, b));
    let discovery_budget = if have_local {
        Duration::from_millis(150)
    } else {
        Duration::from_secs(6)
    };
    let until = deadline.min(Instant::now() + discovery_budget);
    let mut pending = tokio::task::JoinSet::new();
    let needs_rule = job.ini.is_some();
    for b in backends {
        let s = state.clone();
        pending.spawn(async move {
            let found = tokio::time::timeout(
                until.saturating_duration_since(Instant::now()),
                backends::capability(&s, &b, needs_rule),
            )
            .await
            .unwrap_or(Err(Failure::TIMEOUT));
            (b, found)
        });
    }
    while let Some(outcome) = pending.join_next().await {
        let Ok((b, found)) = outcome else {
            failed = Failure::UNAVAILABLE;
            continue;
        };
        match found.and_then(|method| job.admit(state, &b, method)) {
            Ok(method) => {
                methods.insert(b.id, (method, b.updated_at, b.url, b.internal_url));
            }
            Err(e) => {
                if !configured || e.retryable || e == Failure::AUTH {
                    failed = e;
                }
                configured = true;
            }
        }
    }

    Choices {
        methods,
        failed,
        count,
    }
}

pub(crate) async fn preflight(state: &AppState, job: &Job<'_>) -> Result<Readiness, Failure> {
    if job.local(state)? {
        return Ok(Readiness::new(job.target, "local", None));
    }
    let choices = candidates(state, job, None, Instant::now() + Duration::from_secs(6)).await;
    let route = choices
        .methods
        .values()
        .map(|c| c.0)
        .min()
        .ok_or(choices.failed)?;
    let (transport, version) = match route {
        Route::Private => ("private_pull", None),
        Route::V1 => ("native_push", Some(1)),
        Route::V2 => ("native_push", Some(2)),
    };
    Ok(Readiness::new(job.target, transport, version))
}
