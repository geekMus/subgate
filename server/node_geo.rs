use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::geo::IpGeoResolver;
use crate::models::{IpGeoInfo, RuntimeSettings};
use crate::region_policy::{GeoConfidence, GeoDecision};
use crate::regions;

/// Total wall-clock budget for node geo enrichment per conversion request.
pub const ENRICH_TIMEOUT_MS: u64 = 8_000;
const HOST_CACHE_TTL: Duration = Duration::from_secs(600);
const HOST_NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(30);
const HOST_CACHE_MAX: usize = 4_096;
const DNS_TIMEOUT: Duration = Duration::from_millis(1_500);
const DNS_BATCH_BUDGET: Duration = Duration::from_millis(4_500);
const DOH_TIMEOUT: Duration = Duration::from_millis(1_500);
const DNS_CONCURRENCY: usize = 16;
const ONLINE_MAX_HOSTS_PER_REQUEST: usize = 48;
const LOCAL_MAX_HOSTS_PER_REQUEST: usize = 128;
const ONLINE_GEO_BATCH_SIZE: usize = 6;

pub(crate) fn lookup_enabled(settings: &RuntimeSettings) -> bool {
    settings.region_policy_geo_fallback && !settings.geo_mode.trim().eq_ignore_ascii_case("off")
}

/// ASNs of CDN / Anycast networks whose IP geolocation does not identify the
/// node exit region.
const CDN_ASNS: &[u32] = &[
    13335, 209242, // Cloudflare
    54113, // Fastly
    20940, 16625, // Akamai
    15133, // Edgecast / Verizon
    19551, // Incapsula / Imperva
    22822, // Limelight
    60068, // CDN77
    200325, // Bunny.net
    199524, // Gcore
];
const CDN_KEYWORDS: &[&str] = &[
    "cloudflare",
    "fastly",
    "akamai",
    "cloudfront",
    "incapsula",
    "imperva",
    "cdn77",
    "bunny.net",
    "stackpath",
    "edgecast",
    "limelight",
    "gcore",
    "vercel",
    "netlify",
];

#[derive(Clone)]
struct CacheEntry {
    decision: GeoDecision,
    expires_at: Instant,
}

#[derive(Debug, Default)]
pub struct GeoEnrichment {
    pub decisions: HashMap<String, GeoDecision>,
    pub lookups: u32,
    pub cache_hits: u32,
    pub degraded: bool,
    pub timed_out: bool,
}

pub struct NodeGeoResolver {
    cache: Mutex<HashMap<String, CacheEntry>>,
}

impl Default for NodeGeoResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl NodeGeoResolver {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn clear_cache(&self) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.clear();
        }
    }

    pub async fn enrich(
        &self,
        candidate_servers: &[String],
        geo: &IpGeoResolver,
        settings: &RuntimeSettings,
    ) -> GeoEnrichment {
        if !lookup_enabled(settings) {
            return GeoEnrichment::default();
        }
        let deadline = tokio::time::Instant::now() + Duration::from_millis(ENRICH_TIMEOUT_MS);
        let mut seen = HashSet::new();
        let now = Instant::now();
        let mut decisions: HashMap<String, GeoDecision> = HashMap::new();
        let mut missing: Vec<String> = Vec::new();
        let mut cache_hits = 0u32;
        {
            let mut cache = match self.cache.lock() {
                Ok(guard) => guard,
                Err(_) => return GeoEnrichment::default(),
            };
            cache.retain(|_, entry| entry.expires_at > now);
            for server in candidate_servers {
                let key = normalize_host_key(server);
                if key.is_empty() || !seen.insert(key.clone()) {
                    continue;
                }
                if let Some(entry) = cache.get(&key) {
                    decisions.insert(key, entry.decision.clone());
                    cache_hits += 1;
                } else {
                    missing.push(key);
                }
            }
        }
        let local_only = settings.geo_mode.trim().eq_ignore_ascii_case("local");
        let has_local_db = local_only
            || (settings.geo_mode.trim().eq_ignore_ascii_case("auto")
                && !settings.geo_local_db_path.trim().is_empty());
        let max_hosts = if has_local_db {
            LOCAL_MAX_HOSTS_PER_REQUEST
        } else {
            ONLINE_MAX_HOSTS_PER_REQUEST
        };
        // Literal IPs with a local MMDB require neither DNS nor an external service.
        // Keep the DNS/online caps, but don't discard large local IP subscriptions.
        let mut remaining = max_hosts;
        let mut result = GeoEnrichment { decisions, cache_hits, ..Default::default() };
        let mut batch = Vec::new();
        for host in missing {
            if !has_local_db || host.trim_matches(['[', ']']).parse::<IpAddr>().is_err() {
                if remaining == 0 {
                    result.degraded = true;
                    continue;
                }
                remaining -= 1;
            }
            batch.push(host);
        }
        if batch.is_empty() {
            return result;
        }
        result.lookups = batch.len() as u32;
        // Stop slow DNS without discarding literal IPs or completed resolutions.
        let mut resolved: HashMap<String, DnsOutcome> = HashMap::new();
        let dns_deadline = deadline.min(tokio::time::Instant::now() + DNS_BATCH_BUDGET);
        let doh_client = geo.http_client().current();
        if tokio::time::timeout_at(
            dns_deadline,
            resolve_hosts_batch(&batch, &mut resolved, local_only, &doh_client),
        )
        .await
        .is_err()
        {
            result.timed_out = true;
            result.degraded = true;
        }

        let mut unique_ips: Vec<String> = Vec::new();
        let mut seen_ips: HashSet<String> = HashSet::new();
        for host in &batch {
            if let Some(DnsOutcome::Resolved(ips)) = resolved.get(host) {
                for ip in ips {
                    let raw = ip.to_string();
                    if seen_ips.insert(raw.clone()) {
                        unique_ips.push(raw);
                    }
                }
            }
        }
        // Preserve cache hits and completed batches if a later lookup times out.
        let mut geo_by_ip = HashMap::new();
        let mut geo_timed_out = false;
        let batch_size = if has_local_db {
            LOCAL_MAX_HOSTS_PER_REQUEST
        } else {
            ONLINE_GEO_BATCH_SIZE
        };
        for ips in unique_ips.chunks(batch_size) {
            let lookup = geo.resolve_many(ips, &settings.geo_mode, &settings.geo_local_db_path);
            let Ok(rows) = tokio::time::timeout_at(deadline, lookup).await else {
                result.degraded = true;
                result.timed_out = true;
                geo_timed_out = true;
                break;
            };
            for info in rows {
                geo_by_ip.insert(normalize_ip_key(&info.ip), info);
            }
        }

        let mut cache = match self.cache.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return GeoEnrichment {
                    degraded: true,
                    ..result
                };
            }
        };
        for host in &batch {
            let Some(outcome) = resolved.get(host) else {
                continue;
            };
            match outcome {
                DnsOutcome::Failed | DnsOutcome::FakeIpOnly => {
                    // Transient DNS / Fake-IP failures must not be negative-cached.
                    result.degraded = true;
                }
                DnsOutcome::UnusableOnly => {
                    let decision = GeoDecision::default();
                    if cache.len() >= HOST_CACHE_MAX {
                        cache.clear();
                    }
                    cache.insert(
                        host.clone(),
                        CacheEntry {
                            decision: decision.clone(),
                            expires_at: Instant::now() + HOST_NEGATIVE_CACHE_TTL,
                        },
                    );
                    result.decisions.insert(host.clone(), decision);
                }
                DnsOutcome::Resolved(ips) => {
                    let infos: Vec<&IpGeoInfo> = ips
                        .iter()
                        .filter_map(|ip| geo_by_ip.get(&normalize_ip_key(&ip.to_string())))
                        .collect();
                    if geo_timed_out && infos.len() != ips.len() {
                        // Do not negative-cache an unattempted or interrupted lookup.
                        continue;
                    }
                    if !local_only && infos.is_empty() {
                        // All online geo lookups failed transiently; avoid negative-caching.
                        result.degraded = true;
                        continue;
                    }
                    let decision = decision_from_infos(ips, &infos);
                    let ttl = if matches!(decision.confidence, GeoConfidence::Unknown) {
                        HOST_NEGATIVE_CACHE_TTL
                    } else {
                        HOST_CACHE_TTL
                    };
                    if cache.len() >= HOST_CACHE_MAX {
                        cache.clear();
                    }
                    cache.insert(
                        host.clone(),
                        CacheEntry {
                            decision: decision.clone(),
                            expires_at: Instant::now() + ttl,
                        },
                    );
                    result.decisions.insert(host.clone(), decision);
                }
            }
        }
        result
    }
}

pub(crate) fn normalize_host_key(server: &str) -> String {
    let trimmed = server.trim();
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && IpAddr::from_str(inner).is_ok()
    {
        return inner.to_ascii_lowercase();
    }
    trimmed.to_ascii_lowercase()
}

fn normalize_ip_key(raw: &str) -> String {
    let trimmed = raw.trim();
    IpAddr::from_str(trimmed)
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| trimmed.to_ascii_lowercase())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DnsOutcome {
    Resolved(Vec<IpAddr>),
    UnusableOnly,
    FakeIpOnly,
    Failed,
}

pub(crate) fn is_fake_ip(ip: IpAddr) -> bool {
    crate::net_guard::is_fake_ip(ip)
}

pub(crate) fn is_doh_eligible_domain(host: &str) -> bool {
    let trimmed = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.trim_matches(['[', ']']).parse::<IpAddr>().is_ok()
        || !trimmed.contains('.')
        || trimmed == "localhost"
    {
        return false;
    }
    const BLOCKED_SUFFIXES: &[&str] = &[
        ".local",
        ".internal",
        ".lan",
        ".home.arpa",
        ".invalid",
        ".test",
        ".example",
        ".localhost",
    ];
    !BLOCKED_SUFFIXES.iter().any(|suffix| trimmed.ends_with(suffix))
}

fn parse_doh_answer_ips(payload: &serde_json::Value) -> Vec<IpAddr> {
    let Some(answers) = payload.get("Answer").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for entry in answers {
        let rr_type = entry.get("type").and_then(serde_json::Value::as_u64);
        if !matches!(rr_type, Some(1 | 28)) {
            continue;
        }
        let Some(raw) = entry.get("data").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if let Ok(ip) = IpAddr::from_str(raw.trim())
            && is_usable_geo_ip(ip)
            && seen.insert(ip)
        {
            out.push(ip);
        }
    }
    out
}

async fn fetch_doh_rr(
    client: &reqwest::Client,
    url: &str,
    accept_dns_json: bool,
) -> Vec<IpAddr> {
    let mut req = client.get(url).timeout(DOH_TIMEOUT);
    if accept_dns_json {
        req = req.header(reqwest::header::ACCEPT, "application/dns-json");
    }
    let Ok(resp) = req.send().await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(payload) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    parse_doh_answer_ips(&payload)
}

async fn resolve_host_via_doh(client: &reqwest::Client, host: &str) -> Option<Vec<IpAddr>> {
    let encoded: String = url::form_urlencoded::byte_serialize(host.as_bytes()).collect();
    for (base, accept_json) in [
        ("https://223.5.5.5/resolve", false),
        ("https://1.1.1.1/dns-query", true),
    ] {
        let url_a = format!("{base}?name={encoded}&type=A");
        let url_aaaa = format!("{base}?name={encoded}&type=AAAA");
        let (v4, v6) = tokio::join!(
            fetch_doh_rr(client, &url_a, accept_json),
            fetch_doh_rr(client, &url_aaaa, accept_json),
        );
        let mut seen = HashSet::new();
        let mut combined = Vec::new();
        for ip in v4.into_iter().chain(v6) {
            if seen.insert(ip) {
                combined.push(ip);
            }
        }
        if !combined.is_empty() {
            return Some(combined);
        }
    }
    None
}

/// Resolve hosts in small concurrent chunks with a per-host timeout. Literal
/// IPs bypass DNS and are filtered by public-address checks.
async fn resolve_hosts_batch(
    hosts: &[String],
    out: &mut HashMap<String, DnsOutcome>,
    local_only: bool,
    doh_client: &reqwest::Client,
) {
    let mut dns_hosts: Vec<String> = Vec::new();
    for host in hosts {
        if let Ok(ip) = IpAddr::from_str(host.trim_matches(['[', ']'])) {
            out.insert(
                host.clone(),
                if is_usable_geo_ip(ip) {
                    DnsOutcome::Resolved(vec![ip])
                } else if is_fake_ip(ip) {
                    DnsOutcome::FakeIpOnly
                } else {
                    DnsOutcome::UnusableOnly
                },
            );
        } else if !host.trim().is_empty() {
            dns_hosts.push(host.clone());
        }
    }
    for chunk in dns_hosts.chunks(DNS_CONCURRENCY) {
        let mut set = tokio::task::JoinSet::new();
        for host in chunk {
            let host = host.clone();
            let client = doh_client.clone();
            set.spawn(async move {
                let initial = resolve_one_host(&host).await;
                let final_outcome = match initial {
                    DnsOutcome::FakeIpOnly if !local_only && is_doh_eligible_domain(&host) => {
                        match resolve_host_via_doh(&client, &host).await {
                            Some(ips) => DnsOutcome::Resolved(ips),
                            None => DnsOutcome::FakeIpOnly,
                        }
                    }
                    DnsOutcome::Failed if !local_only && is_doh_eligible_domain(&host) => {
                        match resolve_host_via_doh(&client, &host).await {
                            Some(ips) => DnsOutcome::Resolved(ips),
                            None => DnsOutcome::Failed,
                        }
                    }
                    other => other,
                };
                (host, final_outcome)
            });
        }
        while let Some(result) = set.join_next().await {
            if let Ok((host, outcome)) = result {
                out.insert(host, outcome);
            }
        }
    }
}

async fn resolve_one_host(host: &str) -> DnsOutcome {
    let query = host.trim();
    if query.is_empty() {
        return DnsOutcome::UnusableOnly;
    }
    let lookup = tokio::net::lookup_host((query, 0));
    let Ok(Ok(addrs)) = tokio::time::timeout(DNS_TIMEOUT, lookup).await else {
        return DnsOutcome::Failed;
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut saw_fake = false;
    let mut saw_unusable = false;
    for addr in addrs {
        let ip = addr.ip();
        if is_usable_geo_ip(ip) {
            if seen.insert(ip) {
                out.push(ip);
            }
        } else if is_fake_ip(ip) {
            saw_fake = true;
        } else {
            saw_unusable = true;
        }
    }
    if !out.is_empty() {
        DnsOutcome::Resolved(out)
    } else if saw_fake && !saw_unusable {
        DnsOutcome::FakeIpOnly
    } else if saw_unusable {
        DnsOutcome::UnusableOnly
    } else {
        DnsOutcome::Failed
    }
}

pub(crate) fn is_usable_geo_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_usable_ipv4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || (v6.segments()[0] & 0xffc0) == 0xfec0
            {
                return false;
            }
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_usable_ipv4(v4);
            }
            true
        }
    }
}

fn is_usable_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    if ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        || a >= 224
    {
        return false;
    }
    // Shared CGNAT, documentation ranges and benchmarking ranges.
    if a == 100 && (64..128).contains(&b) {
        return false;
    }
    if (a == 192 && b == 0 && ip.octets()[2] == 2)
        || (a == 198 && b == 51 && ip.octets()[2] == 100)
        || (a == 203 && b == 0 && ip.octets()[2] == 113)
        || (a == 198 && (b == 18 || b == 19))
    {
        return false;
    }
    true
}

fn info_is_cdn_or_anycast(info: &IpGeoInfo) -> bool {
    if let Some(asn) = info.asn
        && CDN_ASNS.contains(&asn)
    {
        return true;
    }
    let hay = format!(
        "{} {}",
        info.organization.as_deref().unwrap_or(""),
        info.isp.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    CDN_KEYWORDS.iter().any(|keyword| hay.contains(keyword))
}

/// Decide the country for a host from its resolved IP list and their geo rows.
/// Mixed-country answers and CDN/Anycast networks are kept as low confidence so
/// the region compiler ignores them. Partial dual-stack coverage still classifies
/// when every resolved row agrees on one non-CDN country.
pub(crate) fn decision_from_infos(ips: &[IpAddr], infos: &[&IpGeoInfo]) -> GeoDecision {
    if ips.is_empty() || infos.is_empty() {
        return GeoDecision::default();
    }
    let mut countries: Vec<String> = Vec::new();
    for info in infos {
        if info.special.is_some() {
            return GeoDecision::default();
        }
        let Some(code) = info
            .country_code
            .as_deref()
            .map(str::trim)
            .filter(|code| code.len() == 2 && code.chars().all(|ch| ch.is_ascii_alphabetic()))
        else {
            continue;
        };
        let code = code.to_ascii_uppercase();
        if regions::region_by_iso2(&code).is_none() {
            continue;
        }
        if !countries.contains(&code) {
            countries.push(code);
        }
    }
    let Some(first) = countries.first().cloned() else {
        return GeoDecision::default();
    };
    if countries.len() > 1 || infos.iter().any(|info| info_is_cdn_or_anycast(info)) {
        return GeoDecision {
            iso2: Some(first),
            confidence: GeoConfidence::Low,
        };
    }
    GeoDecision {
        iso2: Some(first),
        confidence: GeoConfidence::High,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::IpGeoInfo;
    use std::sync::Arc;

    fn geo_info(ip: &str, code: &str, org: Option<&str>, asn: Option<u32>) -> IpGeoInfo {
        IpGeoInfo {
            ip: ip.into(),
            country: None,
            country_code: Some(code.into()),
            region: None,
            city: None,
            isp: None,
            organization: org.map(str::to_string),
            asn,
            timezone: None,
            postal_code: None,
            special: None,
            source: None,
        }
    }

    #[test]
    fn private_and_reserved_ips_are_rejected() {
        for raw in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "224.0.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
        ] {
            assert!(!is_usable_geo_ip(raw.parse().unwrap()), "{raw}");
        }
        assert!(is_usable_geo_ip("81.2.69.142".parse().unwrap()));
        assert!(is_usable_geo_ip("2001:218::".parse().unwrap()));
    }

    #[test]
    fn cdn_and_multi_country_answers_are_low_confidence() {
        let ip: IpAddr = "81.2.69.142".parse().unwrap();
        let gb = geo_info("81.2.69.142", "GB", Some("Some ISP"), Some(12345));
        let high = decision_from_infos(&[ip], &[&gb]);
        assert_eq!(high.confidence, GeoConfidence::High);
        assert_eq!(high.iso2.as_deref(), Some("GB"));

        let cloudflare = geo_info("81.2.69.142", "GB", Some("Cloudflare, Inc."), Some(13335));
        let low = decision_from_infos(&[ip], &[&cloudflare]);
        assert_eq!(low.confidence, GeoConfidence::Low);

        let ip2: IpAddr = "1.1.1.1".parse().unwrap();
        let us = geo_info("1.1.1.1", "US", None, Some(999));
        let mixed = decision_from_infos(&[ip, ip2], &[&gb, &us]);
        assert_eq!(mixed.confidence, GeoConfidence::Low);

        let partial = decision_from_infos(&[ip, ip2], &[&gb]);
        assert_eq!(partial.confidence, GeoConfidence::High);
        assert_eq!(partial.iso2.as_deref(), Some("GB"));

        let missing = decision_from_infos(&[ip], &[]);
        assert_eq!(missing.confidence, GeoConfidence::Unknown);
        let special = IpGeoInfo {
            special: Some("内网地址".into()),
            ..gb.clone()
        };
        assert_eq!(
            decision_from_infos(&[ip], &[&special]).confidence,
            GeoConfidence::Unknown
        );
    }

    #[test]
    fn fake_ip_doh_eligibility_and_answer_parsing() {
        assert!(is_fake_ip("198.18.0.105".parse().unwrap()));
        assert!(is_fake_ip("198.19.255.1".parse().unwrap()));
        assert!(!is_fake_ip("160.16.107.95".parse().unwrap()));
        assert!(!is_fake_ip("192.168.1.1".parse().unwrap()));

        assert!(is_doh_eligible_domain("node.example-host.net"));
        assert!(!is_doh_eligible_domain("160.16.107.95"));
        assert!(!is_doh_eligible_domain("localhost"));
        assert!(!is_doh_eligible_domain("router.local"));
        assert!(!is_doh_eligible_domain("svc.internal"));
        assert!(!is_doh_eligible_domain("bad.invalid"));
        assert!(!is_doh_eligible_domain("node.test"));
        assert!(!is_doh_eligible_domain("node.example"));
        assert!(!is_doh_eligible_domain("singlelabel"));

        let payload = serde_json::json!({
            "Status": 0,
            "Answer": [
                { "type": 5, "data": "alias.example.net." },
                { "type": 1, "data": "198.18.0.1" },
                { "type": 1, "data": "160.16.107.95" },
                { "type": 28, "data": "2602:fd6f:80::175" },
                { "type": 1, "data": "160.16.107.95" }
            ]
        });
        assert_eq!(
            parse_doh_answer_ips(&payload),
            vec![
                "160.16.107.95".parse::<IpAddr>().unwrap(),
                "2602:fd6f:80::175".parse::<IpAddr>().unwrap()
            ]
        );
    }

    #[tokio::test]
    async fn enrich_uses_local_mmdb_and_host_cache() {
        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("server/tests/fixtures/GeoIP2-City-Test.mmdb");
        let path = fixture.to_string_lossy().into_owned();
        let db = Arc::new(crate::db::GuardDatabase::open(":memory:").unwrap());
        let geo = IpGeoResolver::new(db, reqwest::Client::new());
        let settings = RuntimeSettings {
            geo_mode: "local".into(),
            geo_local_db_path: path,
            region_policy_geo_fallback: true,
            ..RuntimeSettings::default()
        };
        let resolver = NodeGeoResolver::new();
        let candidates = vec!["81.2.69.142".to_string(), "127.0.0.1".to_string()];
        let first = resolver.enrich(&candidates, &geo, &settings).await;
        assert_eq!(first.lookups, 2);
        assert_eq!(first.cache_hits, 0);
        assert_eq!(
            first.decisions.get("81.2.69.142").map(|d| (d.confidence, d.iso2.as_deref())),
            Some((GeoConfidence::High, Some("GB")))
        );
        assert_eq!(
            first.decisions.get("127.0.0.1").map(|d| d.confidence),
            Some(GeoConfidence::Unknown)
        );
        let second = resolver.enrich(&candidates, &geo, &settings).await;
        assert_eq!(second.lookups, 0);
        assert_eq!(second.cache_hits, 2);
        assert_eq!(
            second.decisions.get("81.2.69.142").map(|d| d.iso2.as_deref()),
            Some(Some("GB"))
        );
        resolver.clear_cache();
        let third = resolver.enrich(&candidates, &geo, &settings).await;
        assert_eq!(third.lookups, 2);
        assert_eq!(third.cache_hits, 0);

        let off = RuntimeSettings {
            geo_mode: "off".into(),
            geo_local_db_path: settings.geo_local_db_path.clone(),
            ..RuntimeSettings::default()
        };
        let disabled = resolver.enrich(&candidates, &geo, &off).await;
        assert!(disabled.decisions.is_empty());
        let fallback_off = RuntimeSettings {
            geo_mode: "local".into(),
            geo_local_db_path: settings.geo_local_db_path.clone(),
            region_policy_geo_fallback: false,
            ..RuntimeSettings::default()
        };
        let disabled = resolver.enrich(&candidates, &geo, &fallback_off).await;
        assert!(disabled.decisions.is_empty());
    }

    #[tokio::test]
    async fn local_ips_after_the_dns_batch_limit_are_still_classified() {
        let db = Arc::new(crate::db::GuardDatabase::open(":memory:").unwrap());
        let geo = IpGeoResolver::new(db, reqwest::Client::new());
        let settings = RuntimeSettings {
            geo_mode: "local".into(),
            geo_local_db_path: concat!(env!("CARGO_MANIFEST_DIR"), "/server/tests/fixtures/GeoIP2-City-Test.mmdb").into(),
            ..Default::default()
        };
        let mut servers: Vec<_> = (1..=LOCAL_MAX_HOSTS_PER_REQUEST).map(|i| format!("10.0.0.{i}")).collect();
        servers.extend(["81.2.69.142".into(), "81.2.69.142".into()]);
        let batch = NodeGeoResolver::new().enrich(&servers, &geo, &settings).await;
        assert_eq!(batch.lookups as usize, LOCAL_MAX_HOSTS_PER_REQUEST + 1);
        assert_eq!(batch.decisions["81.2.69.142"].iso2.as_deref(), Some("GB"));
        assert!(!batch.degraded);
    }

    #[test]
    fn geo_candidates_ignore_names_and_dedupe_servers_in_subscription_order() {
        let yaml = r#"
proxies:
  - name: "🇩🇪 德国 01"
    type: vless
    server: de.example.com
  - name: "专线 01"
    type: vless
    server: unknown.example.com
  - name: "node-in-01"
    type: vless
    server: in.example.com
  - name: "专线 02"
    type: vless
    server: UNKNOWN.example.com
proxy-groups:
  - name: "🚀 节点选择"
    type: select
    proxies: ["🇩🇪 德国 01"]
"#;
        let cfg = crate::region_policy::RegionPolicyConfig::default();
        let candidates = crate::region_policy::collect_geo_candidates(yaml.as_bytes(), &cfg);
        assert_eq!(
            candidates,
            vec![
                "de.example.com".to_string(),
                "unknown.example.com".to_string(),
                "in.example.com".to_string()
            ]
        );
        assert!(crate::region_policy::collect_geo_candidates(b"not: [valid", &cfg).is_empty());
    }
}
