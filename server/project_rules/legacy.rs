//! Names used by the original v1 catalog. Keep the channel suffix intact when
//! following an old subscription, importing a backup or reading an older branch.
use super::{Catalog, Channel};

pub const OLD_RULE: &str = "subgate-default";
pub const OLD_SET: &str = "subgate-direct";
pub const OLD_FILE: &str = "presets/subgate-online-full-cf.ini";
pub const RULE: &str = "cm-online-full-cf";
pub const SET: &str = "cn-game-cdn-direct";

pub fn canonical_rule_id(id: &str) -> &str {
    match id {
        OLD_RULE => RULE,
        "subgate-default--dev" => "cm-online-full-cf--dev",
        _ => id,
    }
}

pub fn canonical_set_id(id: &str) -> &str {
    match id {
        OLD_SET => SET,
        "subgate-direct--dev" => "cn-game-cdn-direct--dev",
        _ => id,
    }
}

pub fn upgrade_catalog(catalog: &mut Catalog) {
    for item in &mut catalog.items {
        if item.id == OLD_RULE {
            item.id = RULE.into();
            if item.file == OLD_FILE
                && let Some(current) = super::embedded_catalog()
                    .items
                    .iter()
                    .find(|r| r.id == RULE)
            {
                item.label.clone_from(&current.label);
                item.description.clone_from(&current.description);
            }
        }
    }
    for item in &mut catalog.rule_sets {
        if item.id == OLD_SET {
            item.id = SET.into();
            if item.file == "rulesets/subgate-direct.list"
                && let Some(current) = super::embedded_catalog()
                    .rule_sets
                    .iter()
                    .find(|r| r.id == SET)
            {
                item.name.clone_from(&current.name);
                item.description.clone_from(&current.description);
            }
        }
    }
}

pub fn match_old_raw_url(url: &str) -> Option<Channel> {
    let comparable = super::normalize_comparable_url(url);
    [Channel::Stable, Channel::Test]
        .into_iter()
        .find(|channel| {
            let old = format!(
                "{}/{}/rules/{OLD_FILE}",
                super::DEFAULT_SOURCE_BASE,
                channel.branch()
            );
            comparable == super::normalize_comparable_url(&old)
        })
}
