use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{
    MAX_NODE_TRAITS, NodeRenameStyle, ProxyEntry, RegionPolicyConfig, canonical_selector_key,
    effective_fallback_name, effective_naming_format, explicit_selector_mode,
    format_region_group_name, glob_match, node_display_names, policy_data, preferred_iso_list,
};

/// Public, language-switchable descriptions. Never serialize the runtime config itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct PolicyInspection {
    pub items: Vec<PolicyItem>,
    pub notices: Vec<PolicyText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<PolicyExample>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct PolicyExample {
    pub context: PolicyText,
    pub results: Vec<PolicyText>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct PolicyItem {
    pub id: String,
    pub title: PolicyText,
    pub description: PolicyText,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct PolicyText {
    pub zh: String,
    pub en: String,
}

impl From<&str> for PolicyText {
    fn from(zh: &str) -> Self {
        Self {
            zh: zh.into(),
            en: crate::i18n::to_english(zh),
        }
    }
}

impl PolicyText {
    fn with_value(template: &str, value: impl std::fmt::Display) -> Self {
        // Translate before interpolation so a user-defined group name remains an identifier.
        let value = value.to_string();
        Self {
            zh: template.replace("{value}", &value),
            en: crate::i18n::to_english(template).replace("{value}", &value),
        }
    }
}

impl PolicyInspection {
    fn push(&mut self, id: &str, title: &str, description: impl Into<PolicyText>) {
        self.items.push(PolicyItem {
            id: id.into(),
            title: title.into(),
            description: description.into(),
        });
    }
}

impl RegionPolicyConfig {
    /// Exercise the actual naming functions with a synthetic location and no network access.
    fn node_example(&self) -> Option<PolicyExample> {
        let proxy = ProxyEntry {
            name: "日本 01 · 家宽".into(),
            server: None,
        };
        let (location, context) = if self.geo_enabled {
            (
                Some(crate::regions::region_by_iso2("HK")?),
                "示例 · 原名「{value}」，服务器入口在香港",
            )
        } else {
            (None, "示例 · 原名「{value}」，入口地区未知")
        };
        let context = PolicyText::with_value(context, &proxy.name);
        let mut results = Vec::new();
        if self.region_groups_enabled {
            let group = match location {
                Some(region) => Some(format_region_group_name(
                    region,
                    &effective_naming_format(self),
                )),
                None if self.fallback_enabled => Some(effective_fallback_name(self)),
                None => None,
            };
            results.push(match group {
                Some(name)
                    if self
                        .removed_groups
                        .iter()
                        .any(|pattern| glob_match(pattern, &name)) =>
                {
                    "该地区组已隐藏".into()
                }
                Some(name) => PolicyText::with_value("地区组「{value}」", name),
                None => "未加入地区组".into(),
            });
        }
        let name = if self.auto_rename_nodes {
            node_display_names(&[proxy], &[location], self).pop()?
        } else {
            proxy.name
        };
        results.push(PolicyText::with_value("节点名「{value}」", name));
        Some(PolicyExample { context, results })
    }

    /// Use the converter's matching rules. A preset may mention selectors absent from this rule.
    pub(crate) fn configured_selectors<'a>(
        &self,
        groups: impl Iterator<Item = (&'a str, &'a str)>,
    ) -> Vec<(&'a str, Vec<String>)> {
        if !self.region_groups_enabled {
            return Vec::new();
        }
        let modes = self
            .selectors
            .as_ref()
            .unwrap_or(&policy_data().selector_modes);
        let fallback = effective_fallback_name(self);
        let mut seen = HashSet::new();
        groups
            .filter(|(_, kind)| crate::region_groups::is_repairable_group_kind(kind))
            .map(|(name, _)| name)
            .filter(|name| {
                *name != fallback && crate::region_groups::region_for_group_name(name).is_none()
            })
            .filter(|name| seen.insert(canonical_selector_key(name)))
            .filter_map(|name| {
                let preferred = preferred_iso_list(name, modes);
                (!preferred.is_empty() || explicit_selector_mode(name, modes).is_some())
                    .then_some((name, preferred))
            })
            .collect()
    }

    pub(crate) fn inspect(&self, selector_count: usize) -> PolicyInspection {
        // Intentionally exhaustive: a new runtime option needs an explicit display/privacy decision.
        let Self {
            priority: _,
            geo_enabled,
            region_groups_enabled,
            naming_format: _,
            fallback_name: _,
            fallback_enabled,
            prune_unused,
            group_template,
            selectors: _,
            extra_rules,
            removed_groups,
            drop_direct_only_groups,
            prevent_dns_leak,
            auto_rename_nodes,
            node_rename_style,
            node_rename_keep_traits,
        } = self;
        let mut report = PolicyInspection::default();
        if *region_groups_enabled || *auto_rename_nodes {
            report.example = self.node_example();
            if !geo_enabled {
                report
                    .notices
                    .push("站点已关闭服务器 IP 定位，所有节点都按地区未知处理。".into());
            }
        }
        if *region_groups_enabled {
            let template = group_template
                .as_ref()
                .unwrap_or(&policy_data().region_group_template);
            let method = match template.kind.as_str() {
                "select" => "手动选择",
                "fallback" => "故障转移",
                "load-balance" => "负载均衡",
                "url-test" | "" => "延迟优选",
                other => other,
            };
            let description = if *auto_rename_nodes {
                format!("按服务器入口地区归组，新组采用{method}。")
            } else {
                format!("按服务器入口地区归组并保留原名，新组采用{method}。")
            };
            report.push("regionGroups", "按服务器 IP 分组", description.as_str());
        }
        if *auto_rename_nodes {
            match node_rename_style {
                NodeRenameStyle::EntryPrefix => report.push(
                    "nodeEntryPrefix",
                    "标注入口地区",
                    "在原名前加上入口地区，无法定位时保留原名。",
                ),
                NodeRenameStyle::Numbered => {
                    let description = if *node_rename_keep_traits {
                        PolicyText::with_value(
                            "按地区编号，最多保留原名中的 {value} 个特性词。",
                            MAX_NODE_TRAITS,
                        )
                    } else {
                        "用入口地区和序号替换原名，无法定位时使用通用编号。".into()
                    };
                    report.push("autoRenameNodes", "按地区编号命名", description);
                }
            }
        }
        if *region_groups_enabled {
            if selector_count > 0 {
                report.push(
                    "selectorPolicy",
                    "地区组分配",
                    PolicyText::with_value(
                        "已为 {value} 个策略组指定地区组的加入方式。",
                        selector_count,
                    ),
                );
            }
            if *fallback_enabled {
                report.push(
                    "regionFallback",
                    "未知地区兜底",
                    PolicyText::with_value(
                        "无法可靠定位的节点归入「{value}」。",
                        effective_fallback_name(self),
                    ),
                );
            }
            if *prune_unused {
                report.push(
                    "regionPruneUnused",
                    "清理空地区组",
                    "移除没有匹配节点的地区组，清理相关引用。",
                );
            }
        }
        let extra_count = extra_rules
            .iter()
            .filter(|rule| !rule.trim().is_empty())
            .count();
        if extra_count > 0 {
            report.push(
                "extraRules",
                "附加规则",
                PolicyText::with_value(
                    "在兜底规则前补入 {value} 条内联规则，自动跳过重复项。",
                    extra_count,
                ),
            );
        }
        if *drop_direct_only_groups {
            report.push(
                "dropDirectOnlyGroups",
                "清理纯直连组",
                "移除仅含 DIRECT 的策略组，引用改为直连。",
            );
        }
        if !removed_groups.is_empty() {
            report.push(
                "removedGroups",
                "隐藏指定策略组",
                PolicyText::with_value(
                    "按 {value} 个名称条件移除匹配的组，并更新规则去向。",
                    removed_groups.len(),
                ),
            );
        }
        if *prevent_dns_leak {
            report.push(
                "preventDnsLeak",
                "防 DNS 泄露",
                "启用 Fake-IP，为相关 IP 规则补充 no-resolve。",
            );
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_example_tracks_the_conversion_template_naming_and_geo_settings() {
        let mut cfg = RegionPolicyConfig {
            naming_format: "{iso} pool".into(),
            fallback_name: "Unlocated".into(),
            ..Default::default()
        };
        let original = cfg.inspect(0).example.unwrap();
        assert!(original.results[0].en.contains("HK pool"));
        assert!(original.results[1].zh.contains("日本 01 · 家宽"));

        cfg.auto_rename_nodes = true;
        cfg.node_rename_style = NodeRenameStyle::EntryPrefix;
        cfg.removed_groups = vec!["HK*".into()];
        let labeled = cfg.inspect(0).example.unwrap();
        assert!(labeled.results[0].en.contains("hidden"));
        assert!(labeled.results[1].en.contains("香港入口 · 日本 01 · 家宽"));

        cfg.geo_enabled = false;
        cfg.node_rename_style = NodeRenameStyle::Numbered;
        let numbered = cfg.inspect(0).example.unwrap();
        assert!(numbered.results[0].zh.contains("Unlocated"));
        assert!(numbered.results[1].zh.contains("🌐 节点 01 · 家宽"));

        cfg.fallback_enabled = false;
        cfg.node_rename_keep_traits = false;
        let plain = cfg.inspect(0).example.unwrap();
        assert_eq!(plain.results[0].en, "No region group");
        assert!(!plain.results[1].zh.contains("家宽"));

        cfg.region_groups_enabled = false;
        assert_eq!(cfg.inspect(0).example.unwrap().results, plain.results[1..]);
        cfg.auto_rename_nodes = false;
        let remaining = cfg.inspect(0);
        assert!(remaining.example.is_none() && remaining.notices.is_empty());
        assert_eq!(remaining.items.len(), 1);
        assert_eq!(remaining.items[0].id, "removedGroups");
    }
}
