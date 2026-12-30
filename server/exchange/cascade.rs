//! A bounded v2 route carries no selectable destination, upstream URL or credential.
//! Only the local pool selects the next hop. GET and POST have separate budgets.
use super::{Failure, backends, native::Capabilities};
use crate::{app::AppState, upstream::Backend};
use axum::http::HeaderMap;
use rand::RngExt;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub(super) const FEATURE: &str = "cascade-v2";
pub(super) const HEADER: &str = "x-subgate-cascade";
pub(super) const MAX_HOPS: usize = 4;
const MAX_WORK: u32 = 16;
const MAX_MS: u64 = 30_000;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Trace {
    nonce: String,
    via: Vec<String>,
    budget_ms: u64,
    work: u32,
}

fn id() -> String {
    format!("{:032x}", rand::rng().random::<u128>())
}
fn valid_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
impl Trace {
    fn tag(&self, s: &AppState) -> String {
        // A random trace nonce prevents a stable public installation identifier.
        crate::auth::sha256_hex(&format!("{:032x}:{}", s.exchange.instance, self.nonce))[..32]
            .to_owned()
    }
    pub(super) fn origin(s: &AppState, budget: Duration) -> Self {
        let mut path = Self {
            nonce: id(),
            via: Vec::new(),
            budget_ms: budget.as_millis().min(MAX_MS as u128) as u64,
            work: MAX_WORK,
        };
        path.via.push(path.tag(s));
        path
    }
    pub(super) fn enter(s: &AppState, incoming: Option<Self>) -> Result<Self, Failure> {
        // A pre-cascade v2 sender has already used its first network hop.
        let mut path = incoming.unwrap_or_else(|| Self {
            nonce: id(),
            via: vec![id()],
            budget_ms: MAX_MS,
            work: MAX_WORK,
        });
        if !valid_id(&path.nonce)
            || path.via.is_empty()
            || !path.via.iter().all(|v| valid_id(v))
            || !(1..=MAX_MS).contains(&path.budget_ms)
            || !(1..=MAX_WORK).contains(&path.work)
        {
            return Err(Failure::INVALID);
        }
        if path.via.len() > MAX_HOPS {
            return Err(Failure::DEPTH);
        }
        let tag = path.tag(s);
        if path.via.len() == 1 && path.via[0] == tag {
            return Err(Failure::SELF);
        }
        if path.via.contains(&tag)
            || path
                .via
                .iter()
                .enumerate()
                .any(|(i, v)| path.via[..i].contains(v))
        {
            return Err(Failure::CYCLE);
        }
        path.via.push(tag);
        Ok(path)
    }
    pub(super) fn probe(s: &AppState, headers: &HeaderMap) -> Result<Self, Failure> {
        let mut values = headers.get_all(HEADER).iter();
        let path = if let Some(raw) = values.next() {
            if raw.len() > 512 || values.next().is_some() {
                return Err(Failure::INVALID);
            }
            Some(serde_json::from_slice(raw.as_bytes()).map_err(|_| Failure::INVALID)?)
        } else {
            None
        };
        Self::enter(s, path)
    }
    pub(super) fn deadline(&self, start: Instant, limit: u64) -> Instant {
        start + Duration::from_millis(self.budget_ms.min(limit))
    }
    pub(super) fn attempts(&self, configured: u32) -> u32 {
        self.work.min(configured.max(1))
    }
    pub(super) fn exhausted(&self) -> Failure {
        if self.via.len() > MAX_HOPS {
            Failure::DEPTH
        } else {
            Failure::BUSY
        }
    }
    pub(super) fn can_forward(&self) -> bool {
        self.via.len() <= MAX_HOPS && self.work > 1
    }
    // Each reserved branch costs one edge plus its entire subtree. Failed/timed-out
    // work is never reissued as a fresh full budget at another hop.
    pub(super) fn branch(&mut self, branches: u32, remaining: Duration) -> Result<Self, Failure> {
        if !self.can_forward() {
            return Err(self.exhausted());
        }
        let mut next = self.clone();
        let allocated = self.work.div_ceil(branches.max(1)).max(2);
        self.work -= allocated;
        next.work = allocated - 1;
        next.budget_ms = self
            .budget_ms
            .min(remaining.as_millis() as u64)
            .saturating_sub(1);
        if next.budget_ms == 0 {
            return Err(Failure::TIMEOUT);
        }
        Ok(next)
    }
    pub(super) fn spent(&mut self) {
        self.work = self.work.saturating_sub(1);
    }
}

/// A private executor covers the whole local protocol. For relay-only gateways,
/// publish a union of alternatives, capped locally. Every actual job must still
/// fit *one* peer, including all of its protocols and all size limits together.
pub(super) async fn advertise(s: &AppState, caps: &mut Capabilities, path: &Trace) {
    if caps.ready {
        return;
    }
    let deadline = path.deadline(Instant::now(), 5500);
    let peers = match candidates(s, path, deadline).await {
        Ok(ready) => ready,
        Err(e) => {
            // Only propagate structural failures. A downstream self-reference
            // is a loop from the caller's perspective, not the caller's own URL.
            caps.reason = e.relay_cause().map(|cause| cause.reason.into());
            return;
        }
    };
    let any =
        |test: fn(&Capabilities) -> usize| peers.iter().map(|(_, c)| test(c)).max().unwrap_or(0);
    caps.max_sources = caps.max_sources.min(any(|c| c.max_sources));
    caps.max_source_bytes = caps.max_source_bytes.min(any(|c| c.max_source_bytes));
    caps.max_nodes = caps.max_nodes.min(any(|c| c.max_nodes));
    caps.max_bytes = caps.max_bytes.min(any(|c| c.max_bytes));
    caps.targets
        .retain(|t| peers.iter().any(|(_, c)| c.targets.contains(t)));
    caps.protocols
        .retain(|p| peers.iter().any(|(_, c)| c.protocols.contains(p)));
    caps.features
        .retain(|f| f == FEATURE || peers.iter().any(|(_, c)| c.features.contains(f)));
    caps.rule_snapshot = peers
        .iter()
        .any(|(_, c)| c.rule_snapshot && c.features.iter().any(|f| f == "local-rules"));
    caps.ready = !caps.targets.is_empty() && !caps.protocols.is_empty();
}

pub(super) async fn candidates(
    s: &AppState,
    path: &Trace,
    deadline: Instant,
) -> Result<Vec<(Backend, Capabilities)>, Failure> {
    let mut ready = Vec::new();
    let mut cold = Vec::new();
    for b in s.pool.backends() {
        if !backends::native_candidate(s, &b) {
            continue;
        }
        if !path.can_forward() {
            return Err(path.exhausted());
        }
        if let Some(c) = backends::negotiated(s, &b) {
            if c.version == 2 {
                ready.push((b, c));
            }
        } else {
            cold.push(b);
        }
    }
    let mut probes = path.clone();
    let count = cold.len().min(4).min((path.work / 2) as usize);
    let mut pending = tokio::task::JoinSet::new();
    for (index, b) in cold.into_iter().take(count).enumerate() {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(5500));
        let Ok(next) = probes.branch((count - index) as u32, left) else {
            break;
        };
        let state = s.clone();
        pending.spawn(async move {
            let c = tokio::time::timeout(left, backends::probe_v2(&state, &b, next))
                .await
                .map_err(|_| Failure::TIMEOUT)??;
            Ok::<_, Failure>((b, c))
        });
    }
    let mut failure = Failure::NO_EXECUTOR;
    while let Some(result) = pending.join_next().await {
        match result {
            Ok(Ok(peer)) => ready.push(peer),
            Ok(Err(e)) if failure != Failure::CYCLE => {
                if let Some(cause) = e.relay_cause() {
                    failure = cause;
                }
            }
            _ => {}
        }
    }
    if ready.is_empty() {
        Err(failure)
    } else {
        Ok(ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sibling_retries_cannot_multiply_the_parent_work_budget() {
        for work in 1..=MAX_WORK {
            for branches in 1..=MAX_WORK {
                let mut trace = Trace {
                    nonce: id(),
                    via: vec![id()],
                    work,
                    budget_ms: 500,
                };
                let mut allocated = 0;
                for left in (1..=branches).rev() {
                    if !trace.can_forward() {
                        break;
                    }
                    let child = trace.branch(left, Duration::from_millis(250)).unwrap();
                    allocated += 1 + child.work;
                    assert!(child.budget_ms < 250);
                }
                assert_eq!(trace.work + allocated, work);
            }
        }
    }
}
