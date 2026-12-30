//! Transit is intentionally not `/sub`: no source fetching, rendering, rules,
//! user headers or caller-provided URLs. A hop chooses only from its own pool.
use super::{Submission, push, verified_order};
use crate::{
    app::AppState,
    exchange::{
        Failure, backends,
        cascade::{self, Trace},
        transport,
    },
    upstream::SelectionContext,
};
use std::time::{Duration, Instant};

pub(super) async fn execute(
    state: &AppState,
    ip: &str,
    job: &mut Submission,
    mut path: Trace,
    deadline: Instant,
) -> Result<Vec<String>, Failure> {
    let routing = state.pool.routing();
    let ctx = SelectionContext {
        client_ip: ip.into(),
        sub_id: None,
        sticky_url: String::new(),
    };
    let mut eligible: Vec<_> = state
        .pool
        .backends()
        .iter()
        .filter(|b| b.enabled && !b.drain && backends::can_execute(state, b))
        .map(|b| b.id)
        .collect();
    let mut tried = Vec::new();
    let mut failure = Failure::UNAVAILABLE;
    let mut peers = None;
    let attempts = path.attempts(routing.max_attempts);
    for turn in 0..attempts {
        // Prefer terminal execution. Only probe native alternatives when needed.
        if peers.is_some() && !path.can_forward() {
            break;
        }
        let lease = if let Some(lease) = state.pool.pick_compatible(&ctx, &tried, &eligible) {
            lease
        } else {
            if peers.is_some() {
                break;
            }
            let until = deadline.min(Instant::now() + Duration::from_millis(5500));
            let remote = match cascade::candidates(state, &path, until).await {
                Ok(ready) => ready,
                // An absent relay does not change the failure of a private attempt.
                Err(Failure::NO_EXECUTOR) if !tried.is_empty() => break,
                Err(e) => return Err(e),
            };
            eligible.clear();
            for (backend, caps) in &remote {
                match job.fits(caps) {
                    Ok(()) => eligible.push(backend.id),
                    Err(e) => failure = e,
                }
            }
            peers = Some(remote);
            let Some(lease) = state.pool.pick_compatible(&ctx, &tried, &eligible) else {
                break;
            };
            lease
        };
        let b = lease.backend_arc();
        let started = Instant::now();
        let budget = deadline
            .saturating_duration_since(started)
            .min(Duration::from_millis(
                b.timeout_ms.unwrap_or(routing.attempt_timeout_ms),
            ));
        if budget.is_zero() {
            lease.finish_neutral(0);
            return Err(Failure::TIMEOUT);
        }
        tried.push(b.id);
        let result = tokio::time::timeout(budget, async {
            if let Some(peers) = &peers {
                let (_, caps) = peers
                    .iter()
                    .find(|(p, _)| {
                        p.id == b.id
                            && p.updated_at == b.updated_at
                            && p.url == b.url
                            && p.internal_url == b.internal_url
                    })
                    .ok_or(Failure::UNAVAILABLE)?;
                if !backends::native_candidate(state, &b) {
                    return Err(Failure::UNAVAILABLE);
                }
                let branches = (attempts - turn)
                    .min(1 + eligible.iter().filter(|id| !tried.contains(id)).count() as u32);
                let next = path.branch(branches, budget)?;
                return push(state, &b, job, caps, next)
                    .await
                    .map(|(_, order)| order);
            }
            if !backends::can_execute(state, &b) {
                return Err(Failure::UNAVAILABLE);
            }
            path.spent();
            let data = transport::normalize(state, &b, &job.sources, budget).await?;
            verified_order(&job.sources, &data.body)
        })
        .await
        .unwrap_or(Err(Failure::TIMEOUT));
        let latency = started.elapsed().as_millis() as u64;
        match result {
            Ok(order) => {
                lease.finish_success(latency);
                return Ok(order);
            }
            Err(e) => {
                if peers.is_some() && (e.retryable || e == Failure::AUTH) {
                    backends::invalidate_native(state, &b);
                }
                if matches!(
                    e,
                    Failure::TIMEOUT | Failure::UNAVAILABLE | Failure::UNREACHABLE
                ) {
                    lease.finish_failure(latency, e.reason)
                } else {
                    lease.finish_neutral(latency)
                }
                // A malformed receipt is not a license to relax validation or
                // obtain an alternate result for the same untrusted response.
                if !e.retryable && e != Failure::AUTH {
                    return Err(e);
                }
                failure = e;
            }
        }
    }
    Err(failure)
}
