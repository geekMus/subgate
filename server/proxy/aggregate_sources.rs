//! Resolve only direct aggregate references. Never grant an HTTP exception based
//! on the inbound Host: an own-origin match can only select a local DB record.
use super::{
    AppState, GuardedReject, HeaderMap, RequestMeta, StatusCode, build_request_url,
    is_browser_request,
};
use crate::{
    aggregation::{self, AggAccessLogInput, ProfileAccessOutcome, ProfileLookupOutcome},
    exchange::Failure,
    models::RuntimeSettings,
    net_guard, public_error, short_links,
};
use std::collections::HashMap;
use url::Url;

#[derive(Clone)]
pub(crate) enum Source {
    Local { token: String, code: Option<String> },
    Remote { url: Url, pinned: bool },
}

#[derive(Default)]
pub(crate) struct Sources(HashMap<String, Source>);

fn reject(status: StatusCode) -> GuardedReject {
    let code = public_error::code_for_status(status);
    GuardedReject::Block(status, code, code.default_message().into())
}

fn token(path: &str) -> Option<String> {
    let raw = path.strip_prefix("/agg/")?;
    let value = raw.to_ascii_lowercase();
    (value.trim() == value && aggregation::valid_token(&value)).then_some(value)
}

fn local_origin(
    state: &AppState,
    settings: &RuntimeSettings,
    request: Option<&Url>,
    url: &Url,
) -> bool {
    let origin = url.origin();
    if request.is_some_and(|r| r.origin() == origin)
        || Url::parse(&settings.public_base_url).is_ok_and(|base| base.origin() == origin)
    {
        return true;
    }
    if url.scheme() != "http" || url.port_or_known_default() != Some(state.config.port) {
        return false;
    }
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    let bind = state.config.host.trim_matches(['[', ']']);
    if matches!(host, "127.0.0.1" | "localhost" | "::1") {
        return true;
    }
    if !matches!(bind, "0.0.0.0" | "::") {
        return host.eq_ignore_ascii_case(bind);
    }
    // A dev proxy can replace Host. For a wildcard listener verify ownership of
    // the LAN address with the OS, without resolving names or sending packets.
    let Ok(ip) = host.parse::<std::net::IpAddr>() else {
        return false;
    };
    let lan = match ip {
        std::net::IpAddr::V4(v4) => v4.is_private() && bind == "0.0.0.0",
        std::net::IpAddr::V6(v6) => v6.is_unique_local() && bind == "::",
    };
    lan && std::net::UdpSocket::bind((ip, 0)).is_ok()
}

fn valid_query(url: &Url) -> bool {
    let mut seen = std::collections::HashSet::new();
    url.query_pairs().all(|(k, v)| {
        let key = k.to_ascii_lowercase();
        seen.insert(key.clone())
            && match key.as_str() {
                "target" | "format" => super::map_agg_target_to_sub(Some(&v)).is_some(),
                "raw" => matches!(v.as_ref(), "0" | "1" | "true" | "false"),
                "ver" => matches!(v.as_ref(), "2" | "3" | "4" | "5" | "6"),
                "config" => !v.is_empty(),
                _ => false,
            }
    })
}

impl Sources {
    pub(crate) fn get(&self, key: &str) -> Option<&Source> {
        self.0.get(key)
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn inspect(
        state: &AppState,
        settings: &RuntimeSettings,
        headers: &HeaderMap,
        trusted: bool,
        specs: &[crate::node_mask::SourceSpec],
        preflight: bool,
    ) -> Result<Self, GuardedReject> {
        let mut sources = Self::default();
        let request = Url::parse(&build_request_url(headers, "/", "", trusted)).ok();
        let browser = !preflight && is_browser_request(headers);
        for spec in specs {
            let raw = &spec.source;
            if sources.0.contains_key(raw) {
                continue;
            }
            if raw.starts_with("data:") || net_guard::is_direct_link_scheme(raw) {
                continue;
            }
            let relative = raw.starts_with('/') && !raw.starts_with("//");
            let parsed = if relative {
                Url::parse(&format!("http://local.invalid{raw}"))
            } else {
                Url::parse(raw)
            };
            let Ok(mut url) = parsed else { continue };
            if !matches!(url.scheme(), "http" | "https") {
                continue;
            }
            let direct = token(url.path());
            let short = url
                .path()
                .strip_prefix("/d/")
                .and_then(short_links::normalize_lookup_code);
            if direct.is_none() && short.is_none() {
                continue;
            }
            if !url.username().is_empty()
                || url.password().is_some()
                || url.fragment().is_some()
                || raw.contains('\\')
            {
                return Err(reject(StatusCode::BAD_REQUEST));
            }
            if sources.0.len() >= 16 {
                return Err(reject(StatusCode::BAD_REQUEST));
            }
            let local = relative || local_origin(state, settings, request.as_ref(), &url);
            if !local {
                if direct.is_some() {
                    // Never rewrite a third-party signed query or grant it a private exception.
                    let standard = valid_query(&url);
                    let pinned =
                        standard && state.config.agg_source_origins.contains(&url.origin());
                    if standard {
                        url.set_query(Some("target=clash&raw=1"));
                    }
                    sources
                        .0
                        .insert(raw.clone(), Source::Remote { url, pinned });
                }
                continue;
            }
            let (token, code) = if let Some(token) = direct {
                if !valid_query(&url) {
                    return Err(reject(StatusCode::BAD_REQUEST));
                }
                (token, None)
            } else if let Some(code) = short {
                if !settings.short_link_enabled {
                    return Err(reject(StatusCode::NOT_FOUND));
                }
                let Some(link) = state
                    .db
                    .get_short_link_by_code(&code)
                    .map_err(|_| reject(StatusCode::INTERNAL_SERVER_ERROR))?
                else {
                    continue;
                };
                let Some(token) = token(short_links::split_target_path(&link.target_path).0) else {
                    continue;
                };
                if !link.enabled || link.expires_at <= crate::db::now_ms() {
                    return Err(reject(StatusCode::NOT_FOUND));
                }
                if link
                    .max_access_count
                    .is_some_and(|max| link.access_count >= max)
                {
                    return Err(reject(StatusCode::GONE));
                }
                (token, Some(code))
            } else {
                continue;
            };
            if !settings.public_aggregation_enabled {
                return Err(reject(StatusCode::NOT_FOUND));
            }
            match aggregation::lookup_enabled_profile_meta_by_token(&state.db, &token) {
                Ok(ProfileLookupOutcome::Found(_, _, block)) if !block || !browser => (),
                Ok(ProfileLookupOutcome::LimitReached) => return Err(reject(StatusCode::GONE)),
                Ok(_) => return Err(reject(StatusCode::NOT_FOUND)),
                Err(_) => return Err(reject(StatusCode::INTERNAL_SERVER_ERROR)),
            }
            sources.0.insert(raw.clone(), Source::Local { token, code });
        }
        Ok(sources)
    }

    pub(super) fn needs_validation(&self, raw: &str) -> bool {
        !matches!(
            self.get(raw),
            Some(Source::Local { .. } | Source::Remote { pinned: true, .. })
        )
    }

    pub(super) async fn charge(
        &self,
        state: &AppState,
        meta: &RequestMeta<'_>,
        browser: bool,
        count: usize,
        status: u16,
    ) -> Result<(), Failure> {
        let entries: Vec<_> = self
            .0
            .values()
            .filter_map(|s| match s {
                Source::Local { token, code } => Some((token.clone(), code.clone())),
                Source::Remote { .. } => None,
            })
            .collect();
        if entries.is_empty() {
            return Ok(());
        }
        let settings = state.get_settings();
        if !settings.public_aggregation_enabled
            || (!settings.short_link_enabled && entries.iter().any(|(_, c)| c.is_some()))
        {
            return Err(Failure::DISABLED);
        }
        let db = state.db.clone();
        let ip = meta.client_ip.to_owned();
        let ua = meta.user_agent.to_owned();
        let format = meta.parsed.target.clone();
        let rule = super::sanitize_public_rule_url(&meta.parsed.config_url);
        let short = meta.short_code.map(str::to_owned);
        let result = tokio::task::spawn_blocking(move || {
            aggregation::record_source_accesses(
                &db,
                &entries,
                AggAccessLogInput {
                    client_ip: &ip,
                    user_agent: &ua,
                    format: &format,
                    via: if short.is_some() {
                        "short_link"
                    } else {
                        "convert"
                    },
                    short_code: short.as_deref().unwrap_or_default(),
                    rule_url: &rule,
                    node_count: count,
                    status,
                    ts: crate::db::now_ms(),
                },
                settings.short_link_sliding_renewal,
                browser,
            )
        })
        .await;
        match result {
            Ok(Ok(ProfileAccessOutcome::Allowed)) => Ok(()),
            Ok(Ok(ProfileAccessOutcome::NotFound)) => Err(Failure::new(404, "not_found", false)),
            Ok(Ok(ProfileAccessOutcome::LimitReached)) => Err(Failure::new(410, "gone", false)),
            _ => Err(Failure::new(500, "internal_error", true)),
        }
    }
}
