#[cfg(test)]
mod snapshot {
    use super::super::*;

    const LIST: &str = "https://raw.githubusercontent.com/example/rules/main/public.list";
    const BASE: &str = "https://cdn.jsdelivr.net/gh/example/rules@main/base.yaml";

    fn sample() -> RuleSnapshot {
        let ini = format!(
            "[custom]\nruleset=Proxy,{LIST}\nruleset=DIRECT,{LIST}\nruleset=Proxy,[]FINAL\ncustom_proxy_group=Proxy`select`[]DIRECT`(HK|JP)\nclash_rule_base={BASE}\n"
        );
        Plan::parse(&ini)
            .unwrap()
            .finish(vec![
            "# private comment\r\nDOMAIN-SUFFIX,example.org\r\nIP-CIDR,192.0.2.0/24,no-resolve\n"
                .into(),
            "mixed-port: 7890\nmode: rule\nallow-lan: false\nrules: []\n".into(),
        ])
            .unwrap()
    }

    #[test]
    fn builtin_and_default_dynamic_use_the_same_safe_subset() {
        let dynamic = rule_center::render_ini(&rule_center::default_dynamic_rule());
        for ini in [
            crate::builtin_rules::all()[0].static_config,
            dynamic.as_str(),
        ] {
            let mut plan = Plan::parse(ini).unwrap();
            let remote_count = plan.lists.len();
            let local_count = plan.local_sets.len();
            assert!(remote_count > 40);
            assert_eq!(local_count, 1);
            let mut docs = vec!["DOMAIN,example.com\n".into(); remote_count];
            plan.resolve_local_sets_with(&mut docs, |id| {
                crate::rule_sets::preset_rule_set_by_id(id).ok_or(Failure::RULE)
            })
            .unwrap();
            let total_count = remote_count + local_count;
            let snapshot = plan.finish(docs).unwrap();
            let encoded = serde_json::to_string(&snapshot).unwrap();
            assert!(!encoded.contains("://") && !encoded.contains("profile"));
            let decoded: RuleSnapshot = serde_json::from_str(&encoded).unwrap();
            let rendered = decoded
                .render(|_| Ok("http://private.test/temp".into()))
                .unwrap();
            assert_eq!(
                rendered.matches("http://private.test/temp").count(),
                total_count
            );
            assert!(rendered.contains("ruleset=🐟 漏网之鱼,[]FINAL\n"));
            assert!(rendered.contains("`url-test`.*`http://www.gstatic.com/generate_204`300,,50"));
            assert!(rendered.contains("`load-balance`(官方|防"));
        }
    }

    #[test]
    fn inline_round_trip_preserves_flags_and_order() {
        let ini = "[custom]\nruleset=Proxy,[]DOMAIN-SUFFIX,example.test\nruleset=DIRECT,[]GEOIP,CN\nruleset=Proxy,[]FINAL\nenable_rule_generator=true\noverwrite_original_rules=false\ncustom_proxy_group=Proxy`select`.*`[]DIRECT\n";
        let snapshot = Plan::parse(ini).unwrap().finish(vec![]).unwrap();
        assert_eq!(snapshot.render(|_| panic!("no resources")).unwrap(), ini);
    }

    #[test]
    fn pins_and_deduplicates_lists_and_rebuilds_base() {
        let snapshot = sample();
        let encoded = serde_json::to_string(&snapshot).unwrap();
        assert!(!encoded.contains("://") && !encoded.contains("private comment"));
        let mut published = Vec::new();
        let rendered = serde_json::from_str::<RuleSnapshot>(&encoded)
            .unwrap()
            .render(|bytes| {
                published.push(String::from_utf8(bytes.to_vec()).unwrap());
                Ok(format!("http://private.test/{}", published.len()))
            })
            .unwrap();
        assert_eq!(published.len(), 2);
        assert_eq!(
            published[0],
            "DOMAIN-SUFFIX,example.org\nIP-CIDR,192.0.2.0/24,no-resolve\n"
        );
        assert!(published[1].contains("mixed-port: 7890"));
        assert!(rendered.contains(
            "ruleset=Proxy,http://private.test/1\nruleset=DIRECT,http://private.test/1\n"
        ));
        assert!(rendered.contains("clash_rule_base=http://private.test/2\n"));
    }

    #[test]
    fn unsupported_input_is_not_fetched_or_silently_dropped() {
        for line in [
            "ruleset=Proxy,https://example.org/user.list",
            "ruleset=Proxy,https://127.0.0.1/test.list",
            "ruleset=Proxy,file:///test.list",
            "ruleset=Proxy,[]RULE-SET,dynamic",
            "ruleset=Proxy,[]SCRIPT,dynamic",
            "clash_rule_base=/local.yaml",
            "custom_proxy_group=Proxy`select`!!script:path",
            "custom_proxy_group=Proxy`url-test`.*`https://example.org/check`300",
            "custom_proxy_group=Proxy`select`(a+)+",
            "rename_node=!!script:file",
            "[profile]",
            "include=anything",
            "enable_rule_generator=maybe",
        ] {
            let ini = format!("[custom]\nruleset=DIRECT,[]FINAL\n{line}");
            assert_eq!(Plan::parse(&ini).err(), Some(unsupported()), "{line}");
        }
        for raw in [
            format!("{LIST}?key=x"),
            format!("{LIST}#x"),
            LIST.replace("https://", "https://user@"),
            LIST.replace("https:", "http:"),
        ] {
            assert_eq!(
                dependency::public_url(&raw, false).err(),
                Some(unsupported())
            );
        }
    }

    #[test]
    fn anonymous_payload_cannot_bypass_validation_by_rehashing() {
        let original = serde_json::to_value(sample()).unwrap();
        for (path, value) in [
            ("/rules/lists/0", "RULE-SET,https://example.org/list"),
            ("/rules/lists/0", "DOMAIN,example.org\r\nSCRIPT,run"),
            ("/rules/groups/0/name", "name\ninclude=foo"),
            ("/rules/groups/0/members/0", "[]DIRECT`!!script:file"),
            ("/rules/entries/0/list/target", "A,https://example.org/x"),
            (
                "/rules/entries/2/inline/rule",
                "FINAL\nclash_rule_base=file:///x",
            ),
            ("/rules/base/mode", "{{ readFile }}"),
        ] {
            let mut forged = original.clone();
            *forged.pointer_mut(path).unwrap() = value.into();
            let mut snapshot: RuleSnapshot = serde_json::from_value(forged).unwrap();
            snapshot.sha256 = snapshot.rules.digest().unwrap();
            assert_eq!(
                snapshot
                    .render(|_| panic!("publication before validation"))
                    .err(),
                Some(unsupported()),
                "{path}"
            );
        }
        let mut unknown = original;
        unknown["rules"]["extraLines"] = serde_json::json!(["include=anything"]);
        assert!(serde_json::from_value::<RuleSnapshot>(unknown).is_err());
    }

    #[test]
    fn rejects_sensitive_or_unsupported_base_and_dependency_content() {
        for yaml in [
            "secret: test",
            "proxy-providers: {}",
            "script: test",
            "external-ui: ./file",
            "rules: [MATCH,DIRECT]",
            "allow-lan: true",
            "proxies: &p []\nproxy-groups: *p",
            "mode: rule\n---\nmode: global",
            "mode: rule\nmode: global",
        ] {
            let plan = Plan::parse(&format!(
                "[custom]\nruleset=DIRECT,[]FINAL\nclash_rule_base={BASE}"
            ))
            .unwrap();
            assert_eq!(
                plan.finish(vec![yaml.into()]).err(),
                Some(unsupported()),
                "{yaml}"
            );
        }
        for list in [
            "# empty",
            "[custom]\ninclude=foo",
            "DOMAIN,a\nRULE-SET,nested",
            "https://example.test/config",
            "payload:\n- example.org",
        ] {
            let plan = Plan::parse(&format!("[custom]\nruleset=DIRECT,{LIST}")).unwrap();
            assert_eq!(plan.finish(vec![list.into()]).err(), Some(unsupported()));
        }
    }

    #[test]
    fn checks_digest_indices_and_size_even_with_valid_syntax() {
        let mut snapshot = sample();
        snapshot.rules.lists[0] = "DOMAIN,changed.test".into();
        assert_eq!(snapshot.validate(), Err(Failure::INVALID));
        snapshot.sha256 = snapshot.rules.digest().unwrap();
        assert_ne!(snapshot.sha256, sample().sha256);
        assert!(snapshot.validate().is_ok());
        snapshot.rules.lists[0] = "FINAL\n".repeat(60_001);
        assert_eq!(snapshot.validate(), Err(Failure::LARGE));
        snapshot.rules.lists[0] = "X".repeat(MAX_LIST_BYTES + 1);
        assert_eq!(snapshot.validate(), Err(Failure::LARGE));
        snapshot.rules.lists.clear();
        assert_eq!(snapshot.validate(), Err(Failure::INVALID));
        let mut ini = String::from("[custom]\n");
        for i in 0..=MAX_SOURCES {
            ini.push_str(&format!(
                "ruleset=DIRECT,https://raw.githubusercontent.com/example/rules/main/{i}.list\n"
            ));
        }
        assert_eq!(Plan::parse(&ini).err(), Some(Failure::LARGE));
    }
}

#[cfg(test)]
mod output {
    use super::super::*;
    use serde_yaml::Value;

    const RESPONSE: &str = "proxies:
  - {name: HK 01, type: socks5}
  - {name: JP 01, type: socks5}
proxy-groups:
  - {name: Proxy, type: select, proxies: [Auto, DIRECT, HK 01]}
  - {name: Auto, type: url-test, proxies: [HK 01, JP 01], url: 'http://www.gstatic.com/generate_204', interval: 300}
rules:
  - DOMAIN,example.org,Proxy
  - IP-CIDR,192.0.2.0/24,DIRECT,no-resolve
  - FINAL,Proxy
";

    fn rule() -> RuleSnapshot {
        Plan::parse(
            "[custom]
ruleset=Proxy,https://raw.githubusercontent.com/example/rules/main/test.list
ruleset=DIRECT,[]IP-CIDR,192.0.2.0/24,no-resolve
ruleset=Proxy,[]MATCH
custom_proxy_group=Proxy`select`[]Auto`[]DIRECT`(?i)^(hk|sg)
custom_proxy_group=Auto`url-test`.*`http://www.gstatic.com/generate_204`300,,50
clash_rule_base=https://raw.githubusercontent.com/example/rules/main/base.yml
",
        )
        .unwrap()
        .finish(vec![
            "DOMAIN,example.org".into(),
            "port: 7890\nmode: rule\nrules: []".into(),
        ])
        .unwrap()
    }

    #[test]
    fn only_nodes_survive_without_snapshot() {
        let body = format!(
            "{RESPONSE}rule-providers: {{a: {{url: 'https://example.test'}}}}\nscript: discarded\n"
        );
        let result = check_output(body.as_bytes(), None).unwrap();
        let doc: Value = serde_yaml::from_slice(&result).unwrap();
        assert_eq!(doc.as_mapping().unwrap().len(), 1);
        assert_eq!(doc["proxies"].as_sequence().unwrap().len(), 2);
        for malformed in [
            "proxies: []",
            "proxies: [bad]",
            "proxies: &a [*a]",
            "proxies: [{}]\nproxies: [{}]",
            "proxies: [{}]\n---\nproxies: [{}]",
        ] {
            assert_eq!(
                check_output(malformed.as_bytes(), None),
                Err(Failure::OUTPUT)
            );
        }
    }

    #[test]
    fn rebuilds_from_local_base_and_preserves_only_authorized_routes() {
        let body = format!(
            "{RESPONSE}port: 9999\nmode: direct\ndns: {{enable: true}}\nproxy-providers: {{z: {{url: 'https://example.test'}}}}\nscript: discarded\n"
        );
        let snapshot = rule();
        let result = check_output(body.as_bytes(), Some(&snapshot)).unwrap();
        let doc: Value = serde_yaml::from_slice(&result).unwrap();
        assert_eq!(doc["mode"], "rule");
        assert_eq!(doc["port"], 7890);
        assert_eq!(doc["proxy-groups"][1]["tolerance"], 50);
        assert_eq!(doc["rules"][2], "MATCH,Proxy");
        assert_eq!(doc["proxies"][1]["name"], "JP 01");
        for key in ["dns", "proxy-providers", "script"] {
            assert!(doc.get(key).is_none());
        }
        assert_eq!(check_output(&result, Some(&snapshot)).unwrap(), result);
    }

    #[test]
    fn rejects_dropped_added_reordered_or_modified_routes_and_references() {
        let snapshot = rule();
        for (from, to) in [
            ("DOMAIN,example.org,Proxy", "DOMAIN,example.org,DIRECT"),
            (
                "DOMAIN,example.org,Proxy",
                "DOMAIN,added.test,Proxy\n  - DOMAIN,example.org,Proxy",
            ),
            ("  - DOMAIN,example.org,Proxy\n", ""),
            ("DOMAIN,example.org,Proxy", "RULE-SET,remote,Proxy"),
            ("DOMAIN,example.org,Proxy", "SCRIPT,remote,Proxy"),
            (",DIRECT,no-resolve", ",DIRECT"),
            ("FINAL,Proxy", "FINAL,DIRECT"),
            ("proxy-groups:", "ignored:"),
            (
                "proxy-groups:",
                "proxy-groups:\n  - {name: Extra, type: select, proxies: [DIRECT]}",
            ),
            ("type: select", "type: fallback"),
            ("type: select", "type: select, use: [remote]"),
            (
                "type: select",
                "type: select, icon: 'https://example.test/x'",
            ),
            ("[Auto, DIRECT, HK 01]", "[DIRECT, Auto, HK 01]"),
            ("[Auto, DIRECT, HK 01]", "[Auto, DIRECT, JP 01]"),
            ("[HK 01, JP 01]", "[HK 01]"),
            ("www.gstatic.com", "example.test"),
            ("interval: 300", "interval: 1"),
            ("interval: 300", "interval: 300, tolerance: 999"),
            ("name: JP 01", "name: HK 01"),
        ] {
            let bad = RESPONSE.replace(from, to);
            assert_ne!(bad, RESPONSE);
            assert_eq!(
                check_output(bad.as_bytes(), Some(&snapshot)),
                Err(Failure::OUTPUT),
                "{to}"
            );
        }
    }
}
