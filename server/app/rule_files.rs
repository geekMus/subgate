//! Public rule files share response semantics. Conversion callbacks keep their
//! own allowlist, independent of the explicit Raw sharing switches.
use std::net::IpAddr;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;

use super::{AppState, apply_security_headers, public_error_response};
use crate::project_rules::Channel;
use crate::rule_sets::PublicFormat;
use crate::{aggregation, builtin_rules, project_rules, rule_center, rule_sets};

const TEXT: &str = "text/plain; charset=utf-8";
const YAML: &str = "text/yaml; charset=utf-8";

pub(super) fn response(
    state: &AppState,
    path: &str,
    method: &Method,
    headers: &HeaderMap,
    peer: IpAddr,
) -> Option<Response> {
    let is_set = path.starts_with(rule_sets::RULE_SET_ROUTE_PREFIX);
    let is_raw = path.starts_with(rule_center::RAW_RULE_ROUTE_PREFIX);
    if !is_set && !is_raw && !path.starts_with(rule_center::RULE_ROUTE_PREFIX) {
        return None;
    }
    if method != Method::GET && method != Method::HEAD {
        let mut res = public_error_response(method, headers, StatusCode::METHOD_NOT_ALLOWED, state);
        res.headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
        return Some(res);
    }
    let file = if is_set {
        rule_set_file(state, path)
    } else {
        ini_file(state, path, headers, peer).map(|text| (text, TEXT))
    };
    let Some((body, content_type)) = file else {
        return Some(public_error_response(
            method,
            headers,
            StatusCode::NOT_FOUND,
            state,
        ));
    };
    let etag = format!("\"{}\"", crate::auth::sha256_hex(&body));
    let not_modified = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .map(str::trim)
                .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag)
        });
    let mut builder = Response::builder()
        .header(header::ETAG, etag)
        .header(header::CACHE_CONTROL, "public, no-cache");
    if !is_set {
        builder = builder.header(header::VARY, "X-Forwarded-Host, X-Forwarded-Proto");
    }
    if not_modified {
        builder = builder.status(StatusCode::NOT_MODIFIED);
    } else {
        builder = builder
            .header(header::CONTENT_TYPE, content_type)
            .header(header::CONTENT_LENGTH, body.len());
    }
    let mut res = builder
        .body(if not_modified || method == Method::HEAD {
            Body::empty()
        } else {
            Body::from(body)
        })
        .unwrap();
    apply_security_headers(res.headers_mut(), false);
    Some(res)
}

fn fallback_rule_set_id(id: &str) -> Option<String> {
    let base = id.strip_suffix(project_rules::TEST_SUFFIX).unwrap_or(id);
    let canon = project_rules::canonical_set_id(base);
    (canon != id).then(|| canon.to_owned())
}

fn rule_set_file(state: &AppState, path: &str) -> Option<(String, &'static str)> {
    let (id, format) = rule_sets::parse_public_route(path)?;
    let record = match state.db.get_rule_set(&id).ok()? {
        Some(record) => record,
        None => {
            let fallback = fallback_rule_set_id(&id)?;
            state.db.get_rule_set(&fallback).ok()??
        }
    };
    if !record.public_enabled {
        return None;
    }
    match format {
        PublicFormat::Yaml => Some((rule_sets::render_yaml_text(&record), YAML)),
        PublicFormat::List | PublicFormat::Classical => {
            Some((rule_sets::render_list_text(record, format), TEXT))
        }
    }
}

fn local_rule_set(line: &str, project_channel: Option<Channel>) -> Option<(&str, String)> {
    let (target, source) = line.trim().strip_prefix("ruleset=")?.split_once(',')?;
    let id = source.trim().strip_prefix("ruleset:")?.trim().to_ascii_lowercase();
    let id = match project_channel {
        Some(channel) => project_rules::route_id(project_rules::canonical_set_id(&id), channel),
        None => id,
    };
    Some((target.trim(), id))
}

/// Keep each reference in its original position. The linked file has its own
/// visibility check and ETag, so editing a set never embeds a stale copy here.
fn link_rule_sets(
    state: &AppState,
    ini: &str,
    base: Option<&str>,
    project_channel: Option<Channel>,
) -> Option<String> {
    if !ini.contains("ruleset:") {
        return Some(ini.to_owned());
    }
    let mut ids: Vec<String> = Vec::new();
    for (_, id) in ini.lines().filter_map(|line| local_rule_set(line, project_channel)) {
        if let Some(fallback) = fallback_rule_set_id(&id) {
            ids.push(fallback);
        }
        ids.push(id);
    }
    ids.sort_unstable();
    ids.dedup();
    let visible = state.db.public_rule_set_behaviors(&ids).ok()?;
    let mut result = String::with_capacity(ini.len());
    for line in ini.lines() {
        if let Some((target, id)) = local_rule_set(line, project_channel) {
            let behavior = visible.get(&id).or_else(|| {
                fallback_rule_set_id(&id).and_then(|fallback| visible.get(&fallback))
            })?;
            let url = rule_sets::ini_rule_set_url(base?, &id, behavior);
            result.push_str(&format!("ruleset={target},{url}"));
        } else {
            result.push_str(line);
        }
        result.push('\n');
    }
    Some(result)
}

fn ini_file(state: &AppState, path: &str, headers: &HeaderMap, peer: IpAddr) -> Option<String> {
    let settings = state.get_settings();
    let base = rule_center::public_rule_base(state, &settings, headers, peer);
    let render = |ini: &str, channel| link_rule_sets(state, ini, base.as_deref(), channel);
    if let Some(filename) = path.strip_prefix(rule_center::RAW_RULE_ROUTE_PREFIX) {
        let id = filename.strip_suffix(".ini")?;
        let rule = settings.dynamic_rules.iter()
            .find(|rule| rule.id == id && rule.status == "published" && rule.public_enabled)?;
        return render(&rule_center::render_ini(rule), None);
    }
    if let Some(rule) = builtin_rules::rule_from_route_path(path) {
        return if settings.builtin_rules_enabled {
            render(rule.static_config, Some(Channel::Stable))
        } else {
            None
        };
    }
    let used_by_profile = |matches: &dyn Fn(&str) -> bool| {
        aggregation::list_profiles(&state.db)
            .ok()
            .is_some_and(|profiles| {
                profiles
                    .iter()
                    .any(|profile| matches(&profile.rule_config_url))
            })
    };
    if let Some(id) = rule_center::dynamic_rule_id_from_route_path(path)
        && let Some(rule) = rule_center::library_rule(&settings, &id)
    {
        let matches = |url: &str| {
            rule_center::dynamic_rule_id_from_config_url(url).as_deref() == Some(rule.id.as_str())
        };
        let listed = settings.remote_configs.iter().any(|item| {
            item.dynamic_rule_id.as_deref() == Some(rule.id.as_str()) || matches(&item.url)
        });
        if rule.status != "published" || (!listed && !used_by_profile(&matches)) {
            return None;
        }
        if project_rules::dynamic_rule_is_untouched(rule)
            && let Some(project) = project_rules::resolve_or_embedded(&settings, &rule.id)
        {
            return render(&project.content, Some(project.channel));
        }
        return render(&rule_center::render_ini(rule), None);
    }
    let route = path.strip_prefix(rule_center::RULE_ROUTE_PREFIX)?;
    let project = project_rules::resolve_or_embedded(&settings, route)?;
    // Always authorize the requested channel, even if the files have identical contents.
    let (id, channel) = project_rules::split_route_id(route.trim_end_matches(".ini"))
        .unwrap_or((project.id, project.channel));
    let matches = |url: &str| project_rules::url_matches_route(url, &id, channel);
    if !settings
        .remote_configs
        .iter()
        .any(|item| matches(&item.url))
        && !used_by_profile(&matches)
    {
        return None;
    }
    render(&project.content, Some(channel))
}
