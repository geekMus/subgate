//! Request-owned, bounded, source-bound resources. Never merged into either external router.
use super::Failure;
use crate::app::AppState;
use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, Path, State},
    http::{Method, StatusCode, header},
    response::Response,
    routing::get,
};
use bytes::Bytes;
use rand::Rng;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};

const MAX_ENTRIES: usize = 256;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_READS: u8 = 6;
const PATH: &str = "/__sg/f/";
struct Entry {
    peer: IpAddr,
    body: Bytes,
    deadline: Instant,
    reads: u8,
    fetched: bool,
}
#[derive(Default)]
pub(super) struct Store {
    entries: Mutex<HashMap<String, Entry>>,
    created: AtomicU64,
    expired: AtomicU64,
    hits: AtomicU64,
}

/// The guard stays on the request future, so timeout, task cancellation and retries all revoke access.
pub(super) struct Lease<'a> {
    store: &'a Store,
    peer: IpAddr,
    base: &'a str,
    deadline: Instant,
    ids: Vec<String>,
}
impl Store {
    pub(super) fn add_stats(&self, stats: &mut serde_json::Value) {
        let Ok(entries) = self.entries.lock() else {
            return;
        };
        let now = Instant::now();
        let mut count = 0u64;
        let mut bytes = 0u64;
        for e in entries.values().filter(|e| e.deadline > now) {
            count += 1;
            bytes += e.body.len() as u64;
        }
        let created = self.created.load(Ordering::Relaxed);
        let expired = self.expired.load(Ordering::Relaxed);
        for (key, amount) in [
            ("tokensActive", count),
            ("bytesActive", bytes),
            ("tokensCreated", created),
            ("callbackHits", self.hits.load(Ordering::Relaxed)),
            ("tokensExpired", expired),
            ("tokensRemoved", created.saturating_sub(expired + count)),
        ] {
            stats[key] = serde_json::json!(
                stats[key]
                    .as_u64()
                    .unwrap_or_default()
                    .saturating_add(amount)
            );
        }
    }
    pub(super) fn lease<'a>(&'a self, base: &'a str, peer: IpAddr, timeout: Duration) -> Lease<'a> {
        Lease {
            store: self,
            base,
            peer: peer.to_canonical(),
            deadline: Instant::now() + timeout.min(Duration::from_secs(120)),
            ids: Vec::new(),
        }
    }
    fn read(&self, id: &str, peer: IpAddr, get: bool) -> Option<Bytes> {
        let mut entries = self.entries.lock().ok()?;
        let entry = entries.get_mut(id)?;
        if entry.peer != peer.to_canonical()
            || entry.deadline <= Instant::now()
            || entry.reads >= MAX_READS
        {
            return None;
        }
        self.hits.fetch_add(1, Ordering::Relaxed);
        entry.reads += 1;
        entry.fetched |= get;
        Some(entry.body.clone())
    }
}
impl Lease<'_> {
    pub(super) fn publish(&mut self, body: Bytes) -> Result<String, Failure> {
        let mut entries = self.store.entries.lock().map_err(|_| Failure::BUSY)?;
        let now = Instant::now();
        let before = entries.len();
        entries.retain(|_, v| v.deadline > now);
        self.store
            .expired
            .fetch_add((before - entries.len()) as u64, Ordering::Relaxed);
        if entries.len() >= MAX_ENTRIES
            || entries.values().map(|e| e.body.len()).sum::<usize>() + body.len() > MAX_BYTES
        {
            return Err(Failure::BUSY);
        }
        let mut random = [0u8; 24];
        rand::rng().fill_bytes(&mut random);
        let id = hex::encode(random);
        if entries.contains_key(&id) {
            return Err(Failure::BUSY);
        }
        let url = format!("{}{PATH}{id}", self.base);
        self.ids.push(id.clone());
        self.store.created.fetch_add(1, Ordering::Relaxed);
        entries.insert(
            id,
            Entry {
                body,
                peer: self.peer,
                deadline: self.deadline,
                reads: 0,
                fetched: false,
            },
        );
        Ok(url)
    }
    pub(super) fn all_read(&self) -> bool {
        self.store.entries.lock().is_ok_and(|m| {
            self.ids
                .iter()
                .all(|id| m.get(id).is_some_and(|e| e.fetched))
        })
    }
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if let Ok(mut entries) = self.store.entries.lock() {
            for id in &self.ids {
                entries.remove(id);
            }
        }
    }
}
async fn fetch(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    method: Method,
) -> Result<Response, StatusCode> {
    let data = state
        .exchange
        .store
        .read(&id, peer.ip(), method == Method::GET)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_LENGTH, data.len())
        .body(if method == Method::HEAD {
            Body::empty()
        } else {
            Body::from(data)
        })
        .unwrap())
}
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/__sg/f/{id}", get(fetch))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bound_and_revoked() {
        let store = Store::default();
        let peer = "127.0.0.1".parse().unwrap();
        let mut lease = store.lease("http://localhost", peer, Duration::from_secs(10));
        let url = lease.publish(Bytes::from_static(b"fixture")).unwrap();
        let id = url.rsplit('/').next().unwrap();
        assert!(store.read(id, "127.0.0.2".parse().unwrap(), true).is_none());
        assert!(!lease.all_read());
        for _ in 0..MAX_READS {
            assert!(store.read(id, peer, true).is_some());
        }
        assert!(lease.all_read());
        assert!(store.read(id, peer, true).is_none());
        drop(lease);
        assert!(store.entries.lock().unwrap().is_empty());
        let mut expired = store.lease("", peer, Duration::ZERO);
        let link = expired.publish(Bytes::new()).unwrap();
        assert!(
            store
                .read(link.rsplit('/').next().unwrap(), peer, true)
                .is_none()
        );
    }
}
