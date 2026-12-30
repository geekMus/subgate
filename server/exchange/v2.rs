//! Native v2: only normalized, masked node material crosses the trust boundary.
//! The remote converter reads one private node list. It cannot author configuration,
//! return new credentials, or choose the origin's policy, labels, DNS or destination URLs.
use super::{
    Failure, formats,
    native::{self, Payload},
    transport,
};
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
use std::collections::{BTreeMap, HashMap};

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
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Receipt {
    version: u8,
    request_id: String,
    target: String,
    order: Vec<String>,
}

fn aliases(sources: &[String]) -> Result<Vec<String>, Failure> {
    let mut names = Vec::new();
    for text in sources {
        let doc: Value = serde_yaml::from_str(text).map_err(|_| Failure::INVALID)?;
        for node in doc["proxies"].as_sequence().ok_or(Failure::INVALID)? {
            names.push(node["name"].as_str().ok_or(Failure::INVALID)?.to_owned());
        }
    }
    Ok(names)
}

/// Keep optional, client-specific attributes on A. Project only masked identity and
/// protocol fields needed to normalize a node. A reattaches its own typed fields.
fn project(body: &[u8]) -> Result<String, Failure> {
    let mut doc: Value = serde_yaml::from_slice(body).map_err(|_| Failure::INVALID)?;
    let proxies = doc["proxies"].as_sequence_mut().ok_or(Failure::INVALID)?;
    for node in proxies {
        let fields = node.as_mapping_mut().ok_or(Failure::INVALID)?;
        fields.retain(|key, _| {
            matches!(
                key.as_str(),
                Some(
                    "name"
                        | "type"
                        | "server"
                        | "port"
                        | "uuid"
                        | "username"
                        | "cipher"
                        | "protocol"
                        | "protocol-param"
                        | "obfs"
                        | "obfs-param"
                        | "auth-str"
                        | "alterId"
                        | "tls"
                        | "sni"
                        | "servername"
                        | "flow"
                        | "encryption"
                )
            ) || key.as_str() == Some(concat!("pass", "word"))
        });
    }
    serde_yaml::to_string(&doc).map_err(|_| Failure::INVALID)
}

impl Submission {
    pub(super) fn fits(&self, caps: &native::Capabilities) -> Result<(), Failure> {
        if self.sources.len() > caps.max_sources
            || self.sources.iter().map(String::len).sum::<usize>() > caps.max_source_bytes
        {
            return Err(Failure::LARGE);
        }
        let mut count = 0;
        for src in &self.sources {
            let doc: Value = serde_yaml::from_str(src).map_err(|_| Failure::INVALID)?;
            for node in doc["proxies"].as_sequence().ok_or(Failure::INVALID)? {
                count += 1;
                if !caps
                    .protocols
                    .iter()
                    .any(|p| node["type"].as_str() == Some(p))
                {
                    return Err(Failure::UNSUPPORTED);
                }
            }
        }
        if count > caps.max_nodes {
            return Err(Failure::LARGE);
        }
        Ok(())
    }

    pub(super) fn build(job: &transport::Job<'_>, mask: &MaskedRequest) -> Result<Self, Failure> {
        let sources = mask
            .sources()
            .into_iter()
            .map(|(_, body)| project(&body))
            .collect::<Result<Vec<_>, _>>()?;
        let task = Self {
            version: 2,
            request_id: format!("{:032x}", rand::rng().random::<u128>()),
            target: job.target.into(),
            target_version: formats::param(job.query, "ver"),
            sources,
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
    pub(super) fn validate(&self) -> Result<(), Failure> {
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
        native::validate_sources(&self.sources, true)?;
        let ids = aliases(&self.sources)?;
        if ids.iter().collect::<std::collections::HashSet<_>>().len() != ids.len() {
            return Err(Failure::INVALID);
        }
        Ok(())
    }
    fn verify(&self, receipt: Receipt) -> Result<Vec<usize>, Failure> {
        if receipt.version != 2
            || receipt.request_id != self.request_id
            || receipt.target != self.target
        {
            return Err(Failure::OUTPUT);
        }
        let mut map: HashMap<String, usize> = aliases(&self.sources)?
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        if receipt.order.len() != map.len() {
            return Err(Failure::OUTPUT);
        }
        let order = receipt
            .order
            .into_iter()
            .map(|id| map.remove(&id).ok_or(Failure::OUTPUT))
            .collect::<Result<Vec<_>, _>>()?;
        if !map.is_empty() {
            return Err(Failure::OUTPUT);
        }
        Ok(order)
    }
}

// Normalize via the receiver's existing private converter. The only returned values are
// opaque IDs matched against this request. Never send converter YAML, headers or logs back.
pub(super) async fn receive(
    state: &AppState,
    ip: &str,
    job: Submission,
) -> Result<Response, Failure> {
    let mut options = BTreeMap::new();
    for (k, v) in [
        ("new_name", "true"),
        ("list", "true"),
        ("emoji", "false"),
        ("insert", "false"),
        ("sort", "false"),
    ] {
        options.insert(k.to_string(), v.to_string());
    }
    let input = Payload {
        version: 1,
        target: "clash".into(),
        sources: job.sources,
        options,
        rule: None,
    };
    let response = transport::receive(state, ip, &input).await?;
    let order = verified_order(&input.sources, &response.body)?;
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
pub(super) async fn push(
    s: &AppState,
    b: &Backend,
    job: &Submission,
    max_bytes: usize,
) -> Result<Vec<usize>, Failure> {
    let data = serde_json::to_vec(job).map_err(|_| Failure::INVALID)?;
    if data.len() > max_bytes.min(native::LIMIT) {
        return Err(Failure::LARGE);
    }
    let res = native::submit(s, b, SUBMIT, data, false).await?;
    let bytes = read_response_bytes_limited(res, RECEIPT_LIMIT)
        .await
        .map_err(|_| Failure::OUTPUT)?;
    job.verify(serde_json::from_slice(&bytes).map_err(|_| Failure::OUTPUT)?)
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
            canonical: None,
            short_code: None,
            mask: true,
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
        let order = aliases(&task.sources).unwrap();
        assert_eq!(order.len(), 2);
        let receipt = || Receipt {
            version: 2,
            target: "clash".into(),
            request_id: task.request_id.clone(),
            order: order.clone(),
        };
        assert_eq!(task.verify(receipt()).unwrap(), [0, 1]);
        let mut missing = receipt();
        missing.order.pop();
        assert_eq!(task.verify(missing), Err(Failure::OUTPUT));
        let mut wrong = receipt();
        wrong.request_id.clear();
        assert_eq!(task.verify(wrong), Err(Failure::OUTPUT));
        let mut extra = receipt();
        extra.order.push("extra".into());
        assert_eq!(task.verify(extra), Err(Failure::OUTPUT));
        let mut wrong = receipt();
        wrong.target = "surge".into();
        assert_eq!(task.verify(wrong), Err(Failure::OUTPUT));
        let returned = task.sources[0].replace(".invalid", ".example");
        assert_eq!(
            verified_order(&task.sources, returned.as_bytes()),
            Err(Failure::OUTPUT)
        );
        mask.finish_success();
    }
}
