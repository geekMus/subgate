//! Transport policy is separate from backend liveness and from the display URL.
pub mod access;
mod backends;
mod error;
mod native;
mod private;
pub mod rules;
mod transport;

use crate::db::GuardDatabase;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use tokio::sync::Semaphore;

pub use backends::{admin_routes, legacy_only, private_base, refresh};
pub use error::Failure;
pub use native::public_routes;
pub use private::router as private_router;
pub(crate) use transport::{Job, execute};

pub struct Exchange {
    pub access: access::Access,
    pub listen: OnceLock<SocketAddr>,
    store: private::Store,
    backends: backends::Registry,
    http: reqwest::Client,
    slots: Arc<Semaphore>,
    input_bytes: Arc<Semaphore>,
}

impl Exchange {
    pub fn add_exchange_stats(&self, stats: &mut serde_json::Value) {
        self.store.add_stats(stats);
    }
    pub fn new(db: &GuardDatabase) -> Self {
        Self {
            access: access::Access::new(db),
            listen: OnceLock::new(),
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
