//! Anonymous transport is deliberately narrower than trusted local conversion.
//! Never accept arbitrary converter configuration as a subscription snapshot.
use super::{
    HashMap, MASK_PLACEHOLDER_PREFIX, MAX_NODES, MAX_TOTAL_FAKE_BYTES, MaskedRequest,
    UUID_MARKER_PREFIX, YamlMapping, YamlValue,
};

// Keep the exact name in the local map, even for duplicate names. A unique
// alias per node lets us verify that a converter did not mix up credentials.
pub(super) fn protect_names(nodes: &mut [YamlValue], ctx: &mut super::Sanitizer) {
    for node in nodes {
        let Some(name) = node.get("name").and_then(YamlValue::as_str) else {
            continue;
        };
        // Unnamed links already use a synthetic host:port as their display name.
        let original = if let Some((host, port)) = name.split_once(':')
            && node["server"].as_str() == Some(host)
            && let Some(real_host) = ctx.map.strings.get(host)
            && let Ok(port) = port.parse::<u16>()
            && let Some(real_port) = ctx.map.ports.get(&port)
        {
            format!("{real_host}:{real_port}")
        } else {
            name.to_owned()
        };
        let alias = ctx.next_token('n');
        ctx.map.strings.insert(alias.clone(), original);
        node["name"] = YamlValue::String(alias);
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    proxies: Vec<YamlValue>,
}

fn parse(body: &[u8]) -> Option<Snapshot> {
    // No directives, tags, aliases, comments or escapes. Require the same YAML
    // entry point as ResponseRestorer, not a document it would treat as text.
    if body.len() > MAX_TOTAL_FAKE_BYTES
        || !body.starts_with(b"proxies:")
        || body
            .iter()
            .any(|b| !b.is_ascii() || matches!(b, b'&' | b'*' | b'!' | b'%' | b'#' | b'\\'))
    {
        return None;
    }
    let doc: Snapshot = serde_yaml::from_slice(body).ok()?;
    (1..=MAX_NODES).contains(&doc.proxies.len()).then_some(doc)
}

/// Only bytes emitted by the canonical serializer, with an allowlist of safe
/// protocol options. Validate both before sending and on anonymous receipt.
pub fn validate_snapshot_body(body: &[u8]) -> bool {
    canonical(body).is_some()
}

pub fn validate_v2_body(body: &[u8]) -> bool {
    check_canonical(body, true).is_some()
}
fn canonical(body: &[u8]) -> Option<Snapshot> {
    check_canonical(body, false)
}
fn check_canonical(body: &[u8], v2: bool) -> Option<Snapshot> {
    let doc = parse(body)?;
    let nonce = doc
        .proxies
        .first()?
        .get("server")?
        .as_str()?
        .strip_prefix(MASK_PLACEHOLDER_PREFIX)?
        .strip_prefix('-')?
        .split_once('-')?
        .0;
    if nonce.len() != 8
        || !nonce
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return None;
    }
    let schema = Schema {
        nonce,
        prefix: format!("{MASK_PLACEHOLDER_PREFIX}-{nonce}-"),
    };
    let mut names = std::collections::HashSet::with_capacity(doc.proxies.len());
    for node in &doc.proxies {
        if !schema.node(node.as_mapping()?, v2) || !names.insert(node.get("name")?.as_str()?) {
            return None;
        }
    }
    if serde_yaml::to_string(&doc).ok()?.as_bytes() != body {
        return None;
    }
    Some(doc)
}

struct Schema<'a> {
    nonce: &'a str,
    prefix: String,
}

impl Schema<'_> {
    fn token(&self, value: &str, kind: char) -> bool {
        value
            .strip_prefix(&self.prefix)
            .and_then(|s| s.strip_prefix(kind))
            .is_some_and(|id| {
                !id.starts_with('0')
                    && id.bytes().all(|c| c.is_ascii_digit())
                    && id.parse::<u32>().is_ok()
            })
    }

    fn host(&self, value: &str) -> bool {
        value
            .strip_suffix(".invalid")
            .is_some_and(|s| self.token(s, 'h'))
    }

    fn uuid(&self, value: &str) -> bool {
        let Some(rest) = value
            .strip_prefix(UUID_MARKER_PREFIX)
            .and_then(|s| s.strip_prefix("-4"))
        else {
            return false;
        };
        let Some((lo, rest)) = rest.split_once("-8") else {
            return false;
        };
        let Some((hi, tail)) = rest.split_once('-') else {
            return false;
        };
        if lo.len() != 3
            || hi.len() != 3
            || !lo
                .bytes()
                .chain(hi.bytes())
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return false;
        }
        let id = format!("{hi}{lo}");
        id != "000000" && tail == format!("{}{}", self.nonce, &id[2..])
    }

    fn node(&self, node: &YamlMapping, v2: bool) -> bool {
        let string = |key: &str| {
            node.get(key)
                .and_then(YamlValue::as_str)
                .unwrap_or_default()
        };
        let server = string("server");
        let Some(port) = node.get("port").and_then(YamlValue::as_u64) else {
            return false;
        };
        let name = string("name");
        if !self.host(server) || !(28000..58000).contains(&port) || !self.token(name, 'n') {
            return false;
        }
        let credentials = match string("type") {
            "ss" | "ssr" => !string("cipher").is_empty() && self.token(string("password"), 's'),
            "trojan" | "hysteria2" | "anytls" => self.token(string("password"), 's'),
            "vmess" | "vless" | "tuic" => self.uuid(string("uuid")),
            "hysteria" => self.token(string("auth-str"), 's'),
            "socks5" => true,
            "http" if v2 => true,
            _ => false,
        };
        credentials
            && node.iter().all(|(key, value)| {
                let s = value.as_str().unwrap_or_default();
                match key.as_str().unwrap_or_default() {
                    "type" | "name" | "server" | "port" => true,
                    "password" | "username" | "auth-str" | "obfs-password" | "protocol-param"
                    | "obfs-param" | "fingerprint" => self.token(s, 's'),
                    "sni" | "servername" => self.host(s),
                    "uuid" => self.uuid(s),
                    "alterId" => value.as_u64().is_some_and(|v| v <= u16::MAX as u64),
                    "tls" | "skip-cert-verify" | "udp" | "fast-open" | "tfo" | "mptcp"
                    | "udp-over-tcp" | "reduce-rtt" | "disable-sni" => value.is_bool(),
                    "cipher" => matches!(
                        s,
                        "auto"
                            | "none"
                            | "zero"
                            | "aes-128-gcm"
                            | "aes-192-gcm"
                            | "aes-256-gcm"
                            | "aes-128-cfb"
                            | "aes-192-cfb"
                            | "aes-256-cfb"
                            | "chacha20-ietf"
                            | "chacha20-ietf-poly1305"
                            | "chacha20-poly1305"
                            | "xchacha20-ietf-poly1305"
                            | "2022-blake3-aes-128-gcm"
                            | "2022-blake3-aes-256-gcm"
                            | "2022-blake3-chacha20-poly1305"
                    ),
                    "network" => matches!(s, "tcp" | "ws" | "http" | "h2" | "grpc" | "httpupgrade"),
                    "plugin" => matches!(s, "obfs" | "v2ray-plugin"),
                    "flow" => s == "xtls-rprx-vision",
                    "encryption" => s == "none",
                    "packet-encoding" => matches!(s, "xudp" | "packetaddr"),
                    "client-fingerprint" => matches!(
                        s,
                        "chrome"
                            | "firefox"
                            | "safari"
                            | "ios"
                            | "android"
                            | "edge"
                            | "random"
                            | "randomized"
                    ),
                    "alpn" => value.as_sequence().is_some_and(|items| {
                        (1..=8).contains(&items.len())
                            && items
                                .iter()
                                .all(|v| matches!(v.as_str(), Some("h2" | "h3" | "http/1.1")))
                    }),
                    "protocol" => matches!(
                        s,
                        "origin"
                            | "auth_sha1_v4"
                            | "auth_aes128_md5"
                            | "auth_aes128_sha1"
                            | "auth_chain_a"
                            | "auth_chain_b"
                            | "udp"
                            | "wechat-video"
                            | "faketcp"
                    ),
                    "obfs" => matches!(
                        s,
                        "plain"
                            | "http_simple"
                            | "http_post"
                            | "tls1.2_ticket_auth"
                            | "tls1.2_ticket_fastauth"
                            | "salamander"
                    ),
                    "congestion-controller" => matches!(s, "cubic" | "bbr" | "new_reno"),
                    "udp-relay-mode" => matches!(s, "native" | "quic"),
                    kind @ ("ws-opts" | "h2-opts" | "http-opts" | "grpc-opts" | "reality-opts"
                    | "plugin-opts") => self.options(kind, value),
                    _ => false,
                }
            })
    }

    fn options(&self, kind: &str, value: &YamlValue) -> bool {
        let Some(opts) = value.as_mapping() else {
            return false;
        };
        let path = |s: &str| self.token(s.strip_prefix('/').unwrap_or(s), 'p');
        let hosts = |v: &YamlValue| v.as_str().is_some_and(|s| self.host(s));
        fn single(v: &YamlValue) -> Option<&YamlValue> {
            match v.as_sequence()?.as_slice() {
                [item] => Some(item),
                _ => None,
            }
        }
        !opts.is_empty()
            && opts.iter().all(|(k, v)| {
                let s = v.as_str().unwrap_or_default();
                match (kind, k.as_str().unwrap_or_default()) {
                    ("ws-opts" | "h2-opts" | "plugin-opts", "path")
                    | ("grpc-opts", "grpc-service-name") => path(s),
                    ("http-opts", "path") => {
                        single(v).and_then(YamlValue::as_str).is_some_and(path)
                    }
                    ("h2-opts", "host") => single(v).is_some_and(hosts),
                    ("ws-opts" | "http-opts", "headers") => v.as_mapping().is_some_and(|headers| {
                        headers.len() == 1
                            && headers
                                .get("Host")
                                .is_some_and(|host| hosts(host) || single(host).is_some_and(hosts))
                    }),
                    ("reality-opts", "public-key" | "short-id") => self.token(s, 's'),
                    ("plugin-opts", "host") => self.host(s),
                    ("plugin-opts", "mode") => matches!(s, "http" | "tls" | "websocket" | "quic"),
                    ("plugin-opts", "tls" | "mux" | "skip-cert-verify") => v.is_bool(),
                    _ => false,
                }
            })
    }
}

impl MaskedRequest {
    /// A remote converter can filter/reorder proxies, but not rewrite a field,
    /// duplicate a proxy or supply rules, providers, groups or external references.
    pub fn validate_remote_output(&self, body: &[u8]) -> bool {
        if !self.remote_target {
            return false;
        }
        let Some(output) = parse(body) else {
            return false;
        };
        let mut expected = HashMap::<YamlValue, usize>::new();
        for (_, bytes) in &self.sources {
            let Some(source) = canonical(bytes) else {
                return false;
            };
            for proxy in source.proxies {
                *expected.entry(proxy).or_default() += 1;
            }
        }
        output.proxies.iter().all(|proxy| {
            let Some(count) = expected.get_mut(proxy) else {
                return false;
            };
            if *count == 0 {
                return false;
            }
            *count -= 1;
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::config::ServerConfig;

    fn state() -> AppState {
        let mut cfg = ServerConfig::from_env();
        cfg.db_path = ":memory:".into();
        cfg.port = 0;
        cfg.default_settings = RuntimeSettings::default();
        AppState::new(cfg).unwrap()
    }

    fn response(body: impl Into<Bytes>) -> CachedResponse {
        CachedResponse {
            status: 200,
            headers: vec![],
            body: body.into(),
        }
    }

    const FIRST: &str = "trojan://fixture-a@one.example.test:443?type=ws&host=ws.example.test&path=%2Fsocket#US%2002";
    const SECOND: &str = "vless://11111111-2222-3333-4444-555555555555@two.example.test:8443?security=reality&pbk=fixture-b#HK%2001";

    #[tokio::test]
    async fn aggregate_never_fetches_or_allocates_callbacks() {
        let state = state();
        let status = state
            .node_mask
            .status_json_for_state(&state, &state.get_settings());
        assert_eq!(status["requiresReachableDomain"], false);
        assert_eq!(status["transportMode"], "auto");
        let body = base64_encode_standard(format!("{FIRST}\n{SECOND}").as_bytes());
        let headers = HeaderMap::new();
        for query in [
            "target=clash",
            "target=clashr",
            "target=auto",
            "target=mihomo&url=ignored-invalid-source",
        ] {
            let mut req =
                prepare_remote_snapshot(&state, query, &headers, None, Some(body.as_bytes()))
                    .await
                    .unwrap();
            let sources = req.sources();
            assert_eq!(sources.len(), 1);
            assert_eq!(sources[0].0, "");
            assert!(req.forward_query_raw().is_empty());
            assert!(validate_snapshot_body(&sources[0].1));
            assert!(req.validate_remote_output(&sources[0].1));
            let fake = std::str::from_utf8(&sources[0].1).unwrap();
            for secret in [
                "example.test",
                "fixture-",
                "socket",
                "11111111",
                "ignored-invalid-source",
                "US 02",
                "HK 01",
            ] {
                assert!(!fake.contains(secret));
            }
            let callback = "http://127.0.0.1:1234/__sg/f/ephemeral-example";
            req.bind_urls(&[callback.into()]);
            let mut res = response(format!("{fake}profile: {callback}\n"));
            res.headers
                .push(("profile-web-page-url".into(), callback.into()));
            req.restore_response(&mut res).unwrap();
            let restored = std::str::from_utf8(&res.body).unwrap();
            assert!(restored.contains("one.example.test"));
            assert!(restored.contains("two.example.test"));
            assert!(restored.contains("US 02"));
            assert!(!restored.contains("127.0.0.1"));
            assert!(!restored.contains("sgmask-"));
            assert!(!res.headers.iter().any(|(_, v)| v.contains(callback)));
            req.finish_success();
        }
        for query in [
            "target=clash&upload=true",
            "target=clash&filter_script=x",
            "target=clash&sort_script=x",
        ] {
            assert!(
                prepare_snapshot(&state, query, &headers, None, Some(body.as_bytes()))
                    .await
                    .is_err()
            );
        }
        assert!(
            prepare_snapshot(&state, "target=clash", &headers, None, None)
                .await
                .is_err()
        );
        assert_eq!(
            state.node_mask.status_json(&state.get_settings())["stats"]["tokensCreated"],
            0
        );
    }

    #[tokio::test]
    async fn tagged_sources_rebind_in_order_without_reusing_private_links() {
        let state = state();
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("target", "clash")
            .append_pair("url", &format!("tag:one,{FIRST}|tag:two,{SECOND}"))
            .finish();
        let mut req = prepare_snapshot(&state, &query, &HeaderMap::new(), None, None)
            .await
            .unwrap();
        let sources = req.sources();
        assert_eq!(sources[0].0, "tag:one,");
        assert_eq!(sources[1].0, "tag:two,");
        assert!(
            sources
                .iter()
                .all(|(_, body)| !validate_snapshot_body(body))
        );
        assert!(
            prepare_remote_snapshot(&state, &query, &HeaderMap::new(), None, None)
                .await
                .is_err()
        );
        let old = "http://127.0.0.1:1234/__sg/f/old";
        req.bind_urls(&[old.into(), format!("{old}-second")]);
        let new = [
            "http://127.0.0.1:1234/__sg/f/new-a".to_string(),
            "http://127.0.0.1:1234/__sg/f/new-b".to_string(),
        ];
        req.bind_urls(&new);
        let mut res = response(new.join("|"));
        req.restore_response(&mut res).unwrap();
        assert_eq!(res.body.as_ref(), format!("{FIRST}|{SECOND}").as_bytes());
        assert!(req.restore_response(&mut response(old)).is_err());
        req.bind_urls(&[]);
        assert!(req.restore_response(&mut response(new.join("|"))).is_err());
        req.finish_success();
    }

    #[tokio::test]
    async fn anonymous_input_and_output_reject_directives_and_unexpected_fields() {
        let state = state();
        let headers = HeaderMap::new();
        let body = base64_encode_standard(FIRST.as_bytes());
        let req = prepare_remote_snapshot(
            &state,
            "target=clash",
            &headers,
            None,
            Some(body.as_bytes()),
        )
        .await
        .unwrap();
        let fake = String::from_utf8(req.sources()[0].1.to_vec()).unwrap();
        assert!(validate_snapshot_body(fake.as_bytes()));
        for invalid in [
            "proxies: []\n".into(),
            "proxies:\n- https://external.example.test\n".into(),
            format!("{fake}proxy-providers: {{}}\n"),
            format!("{fake}rules: [MATCH,DIRECT]\n"),
            format!("{fake}  dialer-proxy: DIRECT\n"),
            format!("{fake}  plugin: arbitrary\n"),
            format!("{fake}  plugin-opts:\n    url: https://external.example.test/\n"),
            format!("{fake}# extra metadata\n"),
            format!("{fake}---\n{fake}"),
            fake.replace("- name:", "- &anchor name:"),
            fake.replace(".invalid", ".invalid.example.test"),
            fake.replace("network: ws", "network: https://external.example.test/"),
            fake.replace("path: /", "path: https://external.example.test/"),
            fake.replace("password: ", "password: plaintext-"),
        ] {
            assert!(!validate_snapshot_body(invalid.as_bytes()));
            assert!(!req.validate_remote_output(invalid.as_bytes()));
        }
        req.finish_success();
    }

    #[tokio::test]
    async fn remote_requires_the_whole_matching_node_not_just_a_marker() {
        let state = state();
        let headers = HeaderMap::new();
        let body = base64_encode_standard(
            format!("{FIRST}\ntrojan://fixture-c@three.example.test:443#JP").as_bytes(),
        );
        let req = prepare_remote_snapshot(
            &state,
            "target=clash",
            &headers,
            None,
            Some(body.as_bytes()),
        )
        .await
        .unwrap();
        let fake = req.sources()[0].1.clone();
        let mut doc: YamlValue = serde_yaml::from_slice(&fake).unwrap();
        let nodes = doc["proxies"].as_sequence_mut().unwrap();
        nodes.reverse();
        let serialize = |value: &YamlValue| serde_yaml::to_string(value).unwrap().into_bytes();
        assert!(req.validate_remote_output(&serialize(&doc)));
        let mut swapped = doc.clone();
        swapped["proxies"][0]["password"] = doc["proxies"][1]["password"].clone();
        assert!(validate_snapshot_body(&serialize(&swapped)));
        assert!(!req.validate_remote_output(&serialize(&swapped)));
        doc["proxies"][0] = doc["proxies"][1].clone();
        assert!(!validate_snapshot_body(&serialize(&doc)));
        assert!(!req.validate_remote_output(&serialize(&doc)));
        doc["proxies"].as_sequence_mut().unwrap().pop();
        assert!(req.validate_remote_output(&serialize(&doc)));
        let other = prepare_remote_snapshot(
            &state,
            "target=mihomo",
            &headers,
            None,
            Some(body.as_bytes()),
        )
        .await
        .unwrap();
        assert!(!other.validate_remote_output(&fake));
        let unsupported = prepare_remote_snapshot(
            &state,
            "target=surge",
            &headers,
            None,
            Some(body.as_bytes()),
        )
        .await
        .unwrap();
        assert!(!unsupported.validate_remote_output(&unsupported.sources()[0].1));
        req.finish_success();
        other.finish_success();
        unsupported.finish_failure("不支持的远端格式");
    }

    #[tokio::test]
    async fn private_keeps_filter_labels_that_are_not_safe_for_anonymous_transport() {
        let state = state();
        let body = base64_encode_standard(b"trojan://fixture@one.example.test:443#private-label");
        let req = prepare_snapshot(
            &state,
            "target=clash&include=private-label",
            &HeaderMap::new(),
            None,
            Some(body.as_bytes()),
        )
        .await
        .unwrap();
        let fake = req.sources()[0].1.clone();
        assert!(
            std::str::from_utf8(&fake)
                .unwrap()
                .contains("private-label")
        );
        assert!(!validate_snapshot_body(&fake));
        assert!(!req.validate_remote_output(&fake));
        req.finish_success();

        let body = base64_encode_standard(b"trojan://fixture@one.example.test:443#private-label\ntrojan://fixture@two.example.test:8443");
        let mut remote = prepare_remote_snapshot(
            &state,
            "target=clash&list=false",
            &HeaderMap::new(),
            None,
            Some(body.as_bytes()),
        )
        .await
        .unwrap();
        let fake = remote.sources()[0].1.clone();
        assert!(validate_snapshot_body(&fake));
        assert!(remote.validate_remote_output(&fake));
        assert!(
            !std::str::from_utf8(&fake)
                .unwrap()
                .contains("private-label")
        );
        let mut res = response(fake);
        remote.restore_response(&mut res).unwrap();
        let restored = std::str::from_utf8(&res.body).unwrap();
        assert!(restored.contains("private-label"));
        assert!(restored.contains("two.example.test:8443"));
        remote.finish_success();
    }
}
