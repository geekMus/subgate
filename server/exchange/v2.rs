//! Native v2: only normalized, masked node material crosses the trust boundary.
//! The remote converter reads one private node list. It cannot author configuration,
//! return new credentials, or choose the origin's policy, labels, DNS or destination URLs.
use super::{Failure, cascade, formats, native, transport};
use crate::{
    app::AppState, net_guard::read_response_bytes_limited, node_mask::MaskedRequest,
    upstream::Backend,
};
use axum::{
    Json,
    http::header,
    response::{IntoResponse, Response},
};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::{collections::HashMap, time::Instant};

mod relay;

pub(super) const CAP: &str = "/api/exchange/v2/capabilities";
pub(super) const SUBMIT: &str = "/api/exchange/v2/convert";
pub(super) const IDENTITY: &str = "canonical-nodes";
const RECEIPT_LIMIT: usize = 512 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Submission {
    version: u8,
    request_id: String,
    target: String,
    #[serde(default)]
    target_version: Option<String>,
    sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cascade: Option<cascade::Trace>,
    #[serde(skip)]
    index: Option<NodeIndex>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Receipt {
    version: u8,
    request_id: String,
    target: String,
    order: Vec<String>,
}

// Build once in the existing blocking validator, not once for every candidate
// in each hop's pool. This index is not a client-supplied or serialized field.
#[derive(Default)]
struct NodeIndex {
    positions: HashMap<String, usize>,
    protocols: std::collections::HashSet<String>,
}
impl NodeIndex {
    fn parse(sources: &[String]) -> Result<Self, Failure> {
        let mut index = Self::default();
        for text in sources {
            let doc: Value = serde_yaml::from_str(text).map_err(|_| Failure::INVALID)?;
            for node in doc["proxies"].as_sequence().ok_or(Failure::INVALID)? {
                let name = node["name"].as_str().ok_or(Failure::INVALID)?;
                let kind = node["type"].as_str().ok_or(Failure::INVALID)?;
                let position = index.positions.len();
                if index.positions.insert(name.to_owned(), position).is_some() {
                    return Err(Failure::INVALID);
                }
                index.protocols.insert(kind.to_owned());
            }
        }
        Ok(index)
    }
}

/// Keep optional, client-specific attributes on A. Project only masked identity and
/// protocol fields needed to normalize a node. A reattaches its own typed fields.
fn project(body: &[u8]) -> Result<String, Failure> {
    const PASSWORD: &str = concat!("pass", "word");
    let mut doc: Value = serde_yaml::from_slice(body).map_err(|_| Failure::INVALID)?;
    let proxies = doc["proxies"].as_sequence_mut().ok_or(Failure::INVALID)?;
    for node in proxies {
        // The executor only orders identities. Client options such as empty
        // SNI and flow values stay in the origin's snapshot.
        let protocol_fields: &[&str] = match node["type"].as_str() {
            Some("ss") => &["cipher", PASSWORD],
            Some("ssr") => &["cipher", PASSWORD, "protocol", "obfs"],
            Some("vmess") => {
                // Give Clash parsers a complete VMess identity even when the
                // source omits these options or supplies a string alterId.
                node["cipher"] = Value::from("auto");
                node["alterId"] = Value::from(0);
                &["uuid", "cipher", "alterId"]
            }
            Some("vless") => &["uuid"],
            Some("tuic") => &["uuid", PASSWORD, "token"],
            Some("trojan" | "hysteria2" | "anytls") => &[PASSWORD],
            Some("hysteria") => &["auth-str"],
            Some("socks5" | "http") => &[],
            _ => return Err(Failure::UNSUPPORTED),
        };
        let fields = node.as_mapping_mut().ok_or(Failure::INVALID)?;
        fields.retain(|key, value| {
            let Some(name) = key.as_str() else {
                return false;
            };
            // Treat blank optional fields as absent. The wire schema still
            // checks every required field after projection.
            let keep = matches!(name, "name" | "type" | "server" | "port")
                || protocol_fields.contains(&name);
            keep && !value.is_null() && value.as_str().is_none_or(|s| !s.trim().is_empty())
        });
    }
    serde_yaml::to_string(&doc).map_err(|_| Failure::INVALID)
}

impl Submission {
    pub(super) fn fits(&self, caps: &native::Capabilities) -> Result<(), Failure> {
        if !caps.targets.contains(&self.target)
            || self.target_version.as_deref().is_some_and(|v| {
                !caps
                    .features
                    .iter()
                    .filter_map(|f| f.strip_prefix("surge:"))
                    .any(|vs| vs.split(',').any(|n| n == v))
            })
        {
            return Err(Failure::TARGET);
        }
        if self.sources.len() > caps.max_sources
            || self.sources.iter().map(String::len).sum::<usize>() > caps.max_source_bytes
        {
            return Err(Failure::LARGE);
        }
        let index = self.index.as_ref().ok_or(Failure::INVALID)?;
        if index.positions.len() > caps.max_nodes {
            return Err(Failure::LARGE);
        }
        if !index
            .protocols
            .iter()
            .all(|kind| caps.protocols.contains(kind))
        {
            return Err(Failure::UNSUPPORTED);
        }
        Ok(())
    }

    pub(super) fn build(job: &transport::Job<'_>, mask: &MaskedRequest) -> Result<Self, Failure> {
        let sources = mask
            .sources()
            .into_iter()
            .map(|(_, body)| project(&body))
            .collect::<Result<Vec<_>, _>>()?;
        let mut task = Self {
            version: 2,
            request_id: format!("{:032x}", rand::rng().random::<u128>()),
            target: job.target.into(),
            target_version: formats::param(job.query, "ver"),
            sources,
            cascade: None,
            index: Default::default(),
        };
        task.validate().map_err(|e| {
            if e == Failure::INVALID {
                Failure::UNSUPPORTED
            } else {
                e
            }
        })?;
        Ok(task)
    }
    pub(super) fn validate(&mut self) -> Result<(), Failure> {
        if self.version != 2
            || self.request_id.len() != 32
            || !self.request_id.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(Failure::INVALID);
        }
        if !formats::TARGETS.contains(&self.target.as_str())
            || self.target_version.as_deref().is_some_and(|v| {
                self.target != "surge" || !matches!(v, "2" | "3" | "4" | "5" | "6")
            })
        {
            return Err(Failure::TARGET);
        }
        native::validate_sources(&self.sources)?;
        self.index = Some(NodeIndex::parse(&self.sources)?);
        Ok(())
    }
    fn verify(&self, receipt: &Receipt) -> Result<Vec<usize>, Failure> {
        if receipt.version != 2
            || receipt.request_id != self.request_id
            || receipt.target != self.target
        {
            return Err(Failure::OUTPUT);
        }
        self.verify_order(&receipt.order)
    }
    fn verify_order(&self, aliases: &[String]) -> Result<Vec<usize>, Failure> {
        let mut map = self
            .index
            .as_ref()
            .ok_or(Failure::INVALID)?
            .positions
            .clone();
        if aliases.len() != map.len() {
            return Err(Failure::OUTPUT);
        }
        let order = aliases
            .iter()
            .map(|id| map.remove(id).ok_or(Failure::OUTPUT))
            .collect::<Result<Vec<_>, _>>()?;
        if !map.is_empty() {
            return Err(Failure::OUTPUT);
        }
        Ok(order)
    }
}

// Only rebuild the receipt after verifying the complete permutation at this hop.
pub(super) async fn receive(
    state: &AppState,
    ip: &str,
    mut job: Submission,
    started: Instant,
) -> Result<Response, Failure> {
    let path = cascade::Trace::enter(state, job.cascade.take().ok_or(Failure::INVALID)?)?;
    let deadline = path.deadline(started, state.pool.routing().total_timeout_ms);
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(Failure::TIMEOUT);
    }
    let order = tokio::time::timeout(left, relay::execute(state, ip, &mut job, path, deadline))
        .await
        .map_err(|_| Failure::TIMEOUT)??;
    Ok((
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Json(Receipt {
            version: 2,
            request_id: job.request_id,
            target: job.target,
            order,
        }),
    )
        .into_response())
}
fn verified_order(sources: &[String], body: &[u8]) -> Result<Vec<String>, Failure> {
    let mut expected = HashMap::new();
    for src in sources {
        let doc: Value = serde_yaml::from_str(src).map_err(|_| Failure::INVALID)?;
        for node in doc["proxies"].as_sequence().ok_or(Failure::INVALID)? {
            let id = node["name"].as_str().ok_or(Failure::INVALID)?.to_owned();
            if expected.insert(id, node.clone()).is_some() {
                return Err(Failure::INVALID);
            }
        }
    }
    let clean = super::rules::check_output(body, None)?;
    let doc: Value = serde_yaml::from_slice(&clean).map_err(|_| Failure::OUTPUT)?;
    let mut order = Vec::new();
    for node in doc["proxies"].as_sequence().ok_or(Failure::OUTPUT)? {
        let id = node["name"].as_str().ok_or(Failure::OUTPUT)?;
        let origin = expected.remove(id).ok_or(Failure::OUTPUT)?;
        if ["type", "server", "port"]
            .into_iter()
            .any(|k| node.get(k) != origin.get(k))
        {
            return Err(Failure::OUTPUT);
        }
        order.push(id.to_string());
    }
    if order.is_empty() || !expected.is_empty() {
        return Err(Failure::OUTPUT);
    }
    Ok(order)
}

async fn normalize_order(
    state: &AppState,
    b: &Backend,
    job: &Submission,
    budget: std::time::Duration,
) -> Result<Vec<String>, Failure> {
    let data = transport::normalize(state, b, &job.sources, budget).await?;
    verified_order(&job.sources, &data.body)
}

pub(super) async fn execute_private(
    state: &AppState,
    b: &Backend,
    job: &Submission,
    budget: std::time::Duration,
) -> Result<Vec<usize>, Failure> {
    let aliases = normalize_order(state, b, job, budget).await?;
    job.verify_order(&aliases)
}

pub(super) async fn push(
    s: &AppState,
    b: &Backend,
    job: &mut Submission,
    caps: &native::Capabilities,
    path: cascade::Trace,
) -> Result<(Vec<usize>, Vec<String>), Failure> {
    job.fits(caps)?;
    // Carry the hop and work budgets inside the validated request body.
    job.cascade = Some(path);
    let data = serde_json::to_vec(job).map_err(|_| Failure::INVALID)?;
    job.cascade = None;
    if data.len() > caps.max_bytes.min(native::LIMIT) {
        return Err(Failure::LARGE);
    }
    let res = native::submit(s, b, data).await?;
    let bytes = read_response_bytes_limited(res, RECEIPT_LIMIT)
        .await
        .map_err(|_| Failure::OUTPUT)?;
    let receipt: Receipt = serde_json::from_slice(&bytes).map_err(|_| Failure::OUTPUT)?;
    let order = job.verify(&receipt)?;
    Ok((order, receipt.order))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ServerConfig, node_mask};
    use axum::http::HeaderMap;
    const SOURCE:&[u8]=b"proxies:\n- {name: Original, type: socks5, server: hidden.example.test, port: 1080}\n- {name: Local, type: http, server: private.example.test, port: 8080}\n";
    #[tokio::test]
    async fn v2_never_accepts_mismatched_requests_or_missing_nodes() {
        let mut cfg = ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        let state = AppState::new(cfg).unwrap();
        let headers = HeaderMap::new();
        let query = "target=clash&rename=Original%40Renamed&include=Original%7CLocal";
        let mask = node_mask::prepare_v2_snapshot(&state, query, &headers, None, Some(SOURCE))
            .await
            .unwrap();
        let job = transport::Job {
            target: "clash",
            query,
            headers: &headers,
            aggregate: Some(SOURCE),
            sources: None,
            canonical: None,
            short_code: None,
            ini: None,
        };
        let task = Submission::build(&job, &mask).unwrap();
        let data = serde_json::to_string(&task).unwrap();
        for text in [
            "hidden.example.test",
            "private.example.test",
            "Original",
            "Local",
            "Renamed",
            "rename=",
            "include=",
        ] {
            assert!(!data.contains(text))
        }
        let mut order: Vec<_> = task
            .index
            .as_ref()
            .unwrap()
            .positions
            .keys()
            .cloned()
            .collect();
        order.sort_by_key(|id| task.index.as_ref().unwrap().positions[id]);
        assert_eq!(order.len(), 2);
        let receipt = || Receipt {
            version: 2,
            target: "clash".into(),
            request_id: task.request_id.clone(),
            order: order.clone(),
        };
        assert_eq!(task.verify(&receipt()).unwrap(), [0, 1]);
        let mut wrong = receipt();
        wrong.version = 1;
        assert_eq!(task.verify(&wrong), Err(Failure::OUTPUT));
        let mut missing = receipt();
        missing.order.pop();
        assert_eq!(task.verify(&missing), Err(Failure::OUTPUT));
        let mut wrong = receipt();
        wrong.request_id.clear();
        assert_eq!(task.verify(&wrong), Err(Failure::OUTPUT));
        let mut extra = receipt();
        extra.order.push("extra".into());
        assert_eq!(task.verify(&extra), Err(Failure::OUTPUT));
        let mut wrong = receipt();
        wrong.target = "surge".into();
        assert_eq!(task.verify(&wrong), Err(Failure::OUTPUT));
        let returned = task.sources[0].replace(".invalid", ".example");
        assert_eq!(
            verified_order(&task.sources, returned.as_bytes()),
            Err(Failure::OUTPUT)
        );
        mask.finish_success();
    }
}
