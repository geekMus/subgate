//! Transport policy is separate from backend liveness and from the display URL.
pub mod access;
mod backends;
mod cascade;
mod error;
pub(crate) mod formats;
mod native;
mod origin;
mod planner;
mod private;
pub mod rules;
mod transport;
mod v2;

use crate::db::GuardDatabase;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use tokio::sync::Semaphore;

pub(crate) use backends::{allows_forward, requires_native, runtime_summary};
pub use backends::{admin_routes, refresh};
pub use error::Failure;
pub use native::public_routes;
pub(crate) use planner::{Readiness, preflight};
pub use private::router as private_router;
pub(crate) use transport::{Job, execute};

pub struct Exchange {
    pub access: access::Access,
    instance: u128,
    pub listen: OnceLock<SocketAddr>,
    insert: Option<String>,
    store: private::Store,
    backends: backends::Registry,
    http: reqwest::Client,
    slots: Arc<Semaphore>,
    input_bytes: Arc<Semaphore>,
}

impl Exchange {
    #[cfg(test)]
    pub(crate) fn set_test_http(&mut self, client: reqwest::Client) {
        self.http = client;
    }

    pub fn add_exchange_stats(&self, stats: &mut serde_json::Value) {
        self.store.add_stats(stats);
    }
    pub(crate) fn clear_stale_credential(&self, id: i64, current_url: &str, db: &GuardDatabase) {
        self.backends.clear_stale_credential(id, current_url, db);
    }
    pub fn new(db: &GuardDatabase) -> Self {
        Self {
            access: access::Access::new(db),
            instance: rand::random(),
            listen: OnceLock::new(),
            insert: origin::insert_nodes(),
            store: private::Store::default(),
            backends: backends::Registry::new(db),
            http: reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(std::time::Duration::from_secs(4))
                .build()
                .expect("exchange HTTP client"),
            slots: Arc::new(Semaphore::new(16)),
            input_bytes: Arc::new(Semaphore::new(32 * 1024 * 1024)),
        }
    }
}

#[cfg(test)]
pub(crate) use backends::opt_in_legacy;
