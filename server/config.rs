use std::env;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use crate::models::{
    DEFAULT_AGG_REFRESH_MINUTES, DEFAULT_NODE_MASK_ENABLED, DEFAULT_TRUSTED_PROXIES, RuntimeSettings,
    default_remote_config_tag_palette, default_remote_configs,
};

/// Fixed fallback administrator password used when ADMIN_PASSWORD is unset in release/Docker builds.
pub const DEFAULT_ADMIN_PASSWORD: &str = "password";

#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Public listener: exposes vanilla subconverter public endpoints (+ /version, /healthz).
    pub host: String,
    pub port: u16,
    /// Internal admin listener: serves /admin UI, /api/admin APIs and /metrics.
    pub admin_host: String,
    pub admin_port: u16,
    /// Optional initial admin console password (env: ADMIN_PASSWORD). When unset, AppState
    /// uses the persisted DB hash, the debug default `pw`, or the fixed default `password`.
    pub admin_password: Option<String>,
    /// Admin session lifetime in hours (env: SESSION_TTL_HOURS).
    pub session_ttl_hours: u64,
    pub upstream_timeout_ms: u64,
    pub db_path: String,
    pub cleanup_interval_sec: u64,
    pub redirect_root_to_admin: bool,
    /// Optional Vite dev server origin (e.g. http://127.0.0.1:27102).
    /// When set, /admin requests on the admin listener are 302-redirected there.
    pub dev_frontend_url: Option<String>,
    /// Optional public-page Vite dev server origin (e.g. http://127.0.0.1:27103).
    /// When set, "/" and "/ui/*" on the public listener are proxied there (hot reload).
    pub dev_public_url: Option<String>,
    pub secret_key: Option<String>,
    /// Allow subscription/aggregation outbound requests to resolve to
    /// loopback or private networks (metadata and link-local remain blocked).
    pub allow_private_outbound: bool,
    /// Exact internal origins allowed only for fetching Subgate aggregation links.
    pub agg_source_origins: Vec<url::Origin>,
    /// Docker Engine endpoint (env: DOCKER_API_URL, then DOCKER_HOST). Supports
    /// unix:///var/run/docker.sock, npipe:////./pipe/docker_engine, tcp://, http(s)://.
    /// Empty means auto-detect /var/run/docker.sock (or /run/docker.sock) on Unix.
    pub docker_api_url: String,
    /// Docker network joined by managed converter containers (empty = auto-detect).
    pub docker_network: String,
    /// Legacy process-mode directory; only used to stop/clean old local processes during upgrade.
    pub converters_dir: String,
    pub converter_auto_update_check_sec: u64,
    pub default_settings: RuntimeSettings,
}

fn env_var(key: &str) -> Option<String> {
    env::var(key).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Debug/dev builds fall back to the well-known password `pw` when ADMIN_PASSWORD
/// is unset. Release builds (Docker/production) use `DEFAULT_ADMIN_PASSWORD` instead.
fn dev_default_admin_password() -> Option<String> {
    if cfg!(debug_assertions) {
        Some("pw".to_string())
    } else {
        None
    }
}

fn admin_password_from_env() -> Option<String> {
    env_var("ADMIN_PASSWORD").or_else(dev_default_admin_password)
}

fn parse_bool(key: &str, fallback: bool) -> bool {
    match env_var(key).map(|v| v.to_lowercase()).as_deref() {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => fallback,
    }
}

fn parse_u64(key: &str, fallback: u64, min: u64, max: u64) -> u64 {
    env_var(key)
        .and_then(|v| v.parse::<u64>().ok())
        .map(|n| n.clamp(min, max))
        .unwrap_or(fallback)
}

fn parse_i64(key: &str, fallback: i64, min: i64, max: i64) -> i64 {
    env_var(key)
        .and_then(|v| v.parse::<i64>().ok())
        .map(|n| n.clamp(min, max))
        .unwrap_or(fallback)
}

fn parse_agg_source_origins(raw: &str) -> Vec<url::Origin> {
    raw.split(',').filter_map(|item| {
        let raw = item.trim();
        let (scheme, authority) = raw.split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        let default_port = match scheme.as_str() {
            "http" => 80,
            "https" => 443,
            _ => return None,
        };
        // Parse the literal authority before URL normalization can erase paths or expand 127.1.
        let addr = authority.parse::<SocketAddr>()
            .or_else(|_| format!("{authority}:{default_port}").parse())
            .ok()?;
        if addr.port() == 0 || (addr.ip().is_loopback() && addr.port() == default_port) {
            return None;
        }
        let host = match addr.ip() {
            IpAddr::V4(ip) if ip.is_private() || ip.is_loopback() => url::Host::Ipv4(ip),
            IpAddr::V6(ip) if ip.is_unique_local() || ip.is_loopback() => url::Host::Ipv6(ip),
            _ => return None,
        };
        crate::net_guard::validate_internal_url(raw).ok()?;
        Some(url::Origin::Tuple(scheme, host, addr.port()))
    }).collect()
}

impl ServerConfig {
    pub fn outbound_policy(&self) -> crate::net_guard::OutboundPolicy {
        crate::net_guard::OutboundPolicy::from_allow_private(self.allow_private_outbound)
    }

    pub fn from_env() -> Self {
        let data_dir = env_var("DATA_DIR").unwrap_or_else(|| "data".to_string());
        let db_path = match env_var("DB_PATH") {
            Some(raw) if raw == ":memory:" => raw,
            Some(raw) => raw,
            None => PathBuf::from(&data_dir).join("subgate.db").to_string_lossy().to_string(),
        };

        let converters_dir = PathBuf::from(&data_dir)
            .join("converters")
            .to_string_lossy()
            .to_string();
        let dev_frontend_url = env_var("DEV_FRONTEND_URL")
            .map(|v| v.trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty());
        let dev_public_url = env_var("DEV_PUBLIC_URL")
            .map(|v| v.trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty());
        Self {
            host: env_var("HOST").unwrap_or_else(|| "0.0.0.0".to_string()),
            port: parse_u64("PORT", 27100, 0, 65535) as u16,
            admin_host: env_var("ADMIN_HOST").unwrap_or_else(|| "127.0.0.1".to_string()),
            admin_port: parse_u64("ADMIN_PORT", 27101, 1, 65535) as u16,
            admin_password: admin_password_from_env(),
            session_ttl_hours: parse_u64("SESSION_TTL_HOURS", 168, 1, 2160),
            upstream_timeout_ms: parse_u64("UPSTREAM_TIMEOUT_MS", 35_000, 1_000, 120_000),
            db_path,
            cleanup_interval_sec: parse_u64("CLEANUP_INTERVAL_SEC", 3600, 10, 86_400),
            redirect_root_to_admin: parse_bool("REDIRECT_ROOT_TO_ADMIN", true),
            dev_frontend_url,
            dev_public_url,
            secret_key: env_var("SUBGATE_SECRET_KEY"),
            allow_private_outbound: parse_bool("SSRF_ALLOW_PRIVATE_NETWORKS", false),
            agg_source_origins: env_var("AGG_SOURCE_ORIGINS")
                .map(|raw| parse_agg_source_origins(&raw))
                .unwrap_or_default(),
            docker_api_url: env_var("DOCKER_API_URL")
                .or_else(|| env_var("DOCKER_HOST"))
                .unwrap_or_default(),
            docker_network: env_var("DOCKER_NETWORK").unwrap_or_default(),
            converters_dir,
            converter_auto_update_check_sec: parse_u64("CONVERTER_AUTO_UPDATE_CHECK_SEC", 60, 10, 3600),
            default_settings: RuntimeSettings {
                rate_limit_enabled: parse_bool("RATE_LIMIT_ENABLED", true),
                rate_limit_max: parse_u64("RATE_LIMIT_MAX", 60, 1, 100_000) as u32,
                rate_limit_window_sec: parse_u64("RATE_LIMIT_WINDOW_SEC", 60, 1, 3600),
                auto_ban_enabled: parse_bool("AUTO_BAN_ENABLED", false),
                auto_ban_threshold: parse_u64("AUTO_BAN_THRESHOLD", 120, 5, 100_000) as u32,
                auto_ban_duration_min: parse_i64("AUTO_BAN_DURATION_MIN", 60, 1, 60 * 24 * 365),
                log_retention_days: parse_i64("LOG_RETENTION_DAYS", 30, 1, 3650),
                log_max_rows: parse_i64("LOG_MAX_ROWS", 200_000, 1_000, 10_000_000),
                sub_id_rate_limit_enabled: parse_bool("SUB_ID_RATE_LIMIT_ENABLED", false),
                sub_id_rate_limit_max: parse_u64("SUB_ID_RATE_LIMIT_MAX", 120, 1, 100_000) as u32,
                sub_id_rate_limit_window_sec: parse_u64("SUB_ID_RATE_LIMIT_WINDOW_SEC", 60, 1, 3600),
                trust_proxy: false,
                trusted_proxies: DEFAULT_TRUSTED_PROXIES.to_string(),
                version_provider: env_var("VERSION_PROVIDER").unwrap_or_default(),
                brand_name: "Subgate".into(),
                brand_icon: String::new(),
                default_subscription_name: crate::naming::DEFAULT_TEMPLATE.into(),
                geo_mode: match env_var("GEO_MODE")
                    .unwrap_or_default()
                    .to_lowercase()
                    .as_str()
                {
                    "local" => "local",
                    "auto" => "auto",
                    "off" => "off",
                    _ => "online",
                }
                .into(),
                geo_local_db_path: env_var("GEO_LOCAL_DB_PATH").unwrap_or_default(),
                public_base_url: env_var("PUBLIC_BASE_URL").unwrap_or_default(),
                project_rules_enabled: parse_bool("PROJECT_RULES_ENABLED", true),
                project_rules_source: env_var("PROJECT_RULES_SOURCE")
                    .unwrap_or_else(|| "auto".into())
                    .to_ascii_lowercase(),
                project_rules_custom_base_url: env_var("PROJECT_RULES_CUSTOM_BASE_URL")
                    .unwrap_or_default(),
                project_rules_include_test: parse_bool("PROJECT_RULES_INCLUDE_TEST", true),
                project_rules_ttl_secs: parse_u64(
                    "PROJECT_RULES_TTL_SECS",
                    crate::project_rules::DEFAULT_TTL_SECS,
                    crate::project_rules::MIN_TTL_SECS,
                    crate::project_rules::MAX_TTL_SECS,
                ),
                builtin_rules_enabled: parse_bool("BUILTIN_RULES_ENABLED", true),
                builtin_fetch_mode: match env_var("BUILTIN_FETCH_MODE")
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "self_hosted" => "self_hosted".into(),
                    "mirror" => "mirror".into(),
                    _ => "auto".into(),
                },
                region_policy_geo_fallback: parse_bool("REGION_POLICY_GEO_FALLBACK", true),
                region_priority: env_var("REGION_PRIORITY")
                    .map(|raw| {
                        crate::regions::normalize_priority_codes(raw.split(','))
                            .unwrap_or_default()
                    })
                    .unwrap_or_default(),
                rule_postprocess: crate::region_policy::RulePostprocessProfile::default(),
                dynamic_rules: Vec::new(),
                short_link_enabled: true,
                short_link_default_ttl_days: 90,
                short_link_sliding_renewal: true,
                short_link_create_per_minute: 10,
                public_page_enabled: true,
                public_convert_enabled: true,
                public_aggregation_enabled: true,
                remote_configs: default_remote_configs(),
                remote_config_tag_palette: default_remote_config_tag_palette(),
                node_mask_enabled: parse_bool("NODE_MASK_ENABLED", DEFAULT_NODE_MASK_ENABLED),
                agg_default_refresh_minutes: DEFAULT_AGG_REFRESH_MINUTES,
                proxy_mode: crate::net_proxy::PROXY_MODE_DIRECT.into(),
                proxy_url: String::new(),
                proxy_bypass: String::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agg_source_origins_keep_only_exact_internal_origins() {
        let origins = parse_agg_source_origins(
            " http://10.0.0.8:27100, invalid, https://172.16.0.2:443, http://192.168.1.1, \
             https://[fd12::1]:8443, http://127.0.0.1:27100, https://[::1]:8443,",
        );
        assert_eq!(origins.len(), 6);
        for raw in [
            "http://10.0.0.8:27100", "https://172.16.0.2", "http://192.168.1.1",
            "https://[fd12::1]:8443", "http://127.0.0.1:27100", "https://[::1]:8443",
        ] {
            assert!(origins.contains(&url::Url::parse(raw).unwrap().origin()));
        }
        for raw in ["https://10.0.0.8:27100", "http://10.0.0.8:27101", "http://10.0.0.9:27100"] {
            assert!(!origins.contains(&url::Url::parse(raw).unwrap().origin()));
        }
    }

    #[test]
    fn agg_source_origins_reject_invalid_or_unsafe_entries() {
        for raw in [
            "", " , ", "*", "http://10.0.0.*", "http://10.0.0.0/8", "ftp://10.0.0.1",
            "http://localhost:27100", "http://node.local", "http://8.8.8.8", "http://100.64.0.1",
            "http://169.254.169.254", "http://[fd00:ec2::254]", "http://[fe80::1]",
            "http://[::ffff:10.0.0.1]", "http://127.0.0.1", "http://127.0.0.1:80",
            "https://[::1]", "https://[::1]:443", "http://127.1:27100", "http://10.0.0.1:0",
            "http://10.0.0.1:65536", "http://user:@10.0.0.1", "http://@10.0.0.1",
            "http://10.0.0.1/", "http://10.0.0.1/path/..", "http://10.0.0.1?x", "http://10.0.0.1#x",
        ] {
            assert!(parse_agg_source_origins(raw).is_empty());
        }
    }

    #[test]
    fn debug_builds_use_pw_as_dev_admin_password() {
        assert_eq!(dev_default_admin_password(), Some("pw".into()));
    }

    #[test]
    fn release_default_admin_password_is_fixed() {
        assert_eq!(DEFAULT_ADMIN_PASSWORD, "password");
        assert!(DEFAULT_ADMIN_PASSWORD.len() >= 8);
    }
}
