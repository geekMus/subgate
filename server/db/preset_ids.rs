//! Move pre-package IDs and the references to them in one transaction. An
//! existing destination wins its own name; in a collision both records stay put.
use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::project_rules::{self, Channel, legacy};
use crate::rule_center::{self, LEGACY_DEFAULT_RULE_DESCRIPTIONS, LEGACY_DEFAULT_RULE_NAMES};

const VERSION: &str = "migration.rule_packages.v1";

type IdMap = HashMap<String, String>;

pub(super) fn setting(conn: &Connection, key: &str) -> rusqlite::Result<Vec<Value>> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    serde_json::from_str(&raw).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(err))
    })
}

pub(super) fn save(conn: &Connection, key: &str, value: &[Value]) -> rusqlite::Result<()> {
    let data = serde_json::to_string(value)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.execute(
        "UPDATE settings SET value = ?1, updated_at = ?2 WHERE key = ?3",
        params![data, super::now_ms(), key],
    )?;
    Ok(())
}

fn rename(value: &mut Value, ids: &IdMap) -> bool {
    let Some(new) = value.as_str().and_then(|id| ids.get(id)) else {
        return false;
    };
    *value = Value::String(new.clone());
    true
}

fn update_url(url: &str, rules: &IdMap) -> Option<String> {
    if let Some(channel) = legacy::match_old_raw_url(url) {
        let item = project_rules::embedded_catalog()
            .items
            .iter()
            .find(|r| r.id == legacy::RULE)?;
        return Some(format!(
            "{}/{}/rules/{}",
            project_rules::DEFAULT_SOURCE_BASE,
            channel.branch(),
            item.file
        ));
    }
    let id = rule_center::dynamic_rule_id_from_config_url(url)?;
    let new = rules.get(&id)?;
    Some(url.replacen(
        &rule_center::dynamic_rule_route_path(&id),
        &rule_center::dynamic_rule_route_path(new),
        1,
    ))
}

fn update_rule(rule: &mut Value, rules: &IdMap, sets: &IdMap, snapshot: bool) -> bool {
    let renamed = rule.get_mut("id").is_some_and(|id| rename(id, rules));
    let mut changed = renamed;
    if renamed && !snapshot {
        let channel = project_rules::split_route_id(rule["id"].as_str().unwrap_or_default())
            .map(|(_, ch)| ch)
            .unwrap_or(Channel::Stable);
        if let Some(item) = project_rules::embedded_catalog()
            .items
            .iter()
            .find(|r| r.id == legacy::RULE)
        {
            for name in LEGACY_DEFAULT_RULE_NAMES {
                if rule["name"] == *name || rule["name"] == format!("{}（测试版）", name) {
                    rule["name"] = channel.display_name(&item.label).into();
                }
                if rule["source"]["label"] == *name {
                    rule["source"]["label"] = item.label.clone().into();
                }
            }
            if LEGACY_DEFAULT_RULE_DESCRIPTIONS
                .contains(&rule["description"].as_str().unwrap_or_default())
            {
                rule["description"] = item.description.clone().into();
            }
        }
    }
    if let Some(source) = rule.get_mut("source").and_then(Value::as_object_mut) {
        if let Some(label) = source.get_mut("label") {
            changed |= rename(label, rules);
        }
        if let Some(new) = source
            .get("url")
            .and_then(Value::as_str)
            .and_then(|url| update_url(url, rules))
        {
            source.insert("url".into(), new.into());
            changed = true;
        }
    }
    if let Some(entries) = rule
        .pointer_mut("/spec/entries")
        .and_then(Value::as_array_mut)
    {
        for entry in entries {
            if entry["kind"] == "ruleset" {
                changed |= rename(&mut entry["value"], sets);
            }
        }
    }
    changed
}

pub(super) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    if conn
        .prepare("SELECT 1 FROM settings WHERE key = ?1 AND value = 'true'")?
        .exists([VERSION])?
    {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    let mut library = setting(&tx, "dynamicRules")?;
    let mut rules = IdMap::new();
    let mut sets = IdMap::new();
    for ch in [Channel::Stable, Channel::Test] {
        let old = project_rules::route_id(legacy::OLD_RULE, ch);
        let new = project_rules::route_id(legacy::RULE, ch);
        if !library.iter().any(|rule| rule["id"] == new) {
            rules.insert(old, new);
        }
        let old = project_rules::route_id(legacy::OLD_SET, ch);
        let new = project_rules::route_id(legacy::SET, ch);
        if tx
            .prepare("SELECT 1 FROM rule_sets WHERE id = ?1")?
            .exists([&new])?
        {
            continue;
        }
        if let Some(preset) = crate::rule_sets::preset_rule_set_by_id(legacy::SET) {
            tx.execute(
                "UPDATE rule_sets SET id = ?1,
                 name = CASE WHEN name IN (?6, ?7) THEN ?2 ELSE name END,
                 description = CASE WHEN description = ?3 THEN ?4 ELSE description END
                 WHERE id = ?5",
                params![new, ch.display_name(&preset.name),
                    "内置国内游戏与资源 CDN 直连域名规则集，默认供预设分流规则引用，可自由编辑、删除或重新导入",
                    preset.description, old, "默认直连规则集", format!("{}（测试版）", "默认直连规则集")],
            )?;
            sets.insert(old, new);
        }
    }
    let mut changed = false;
    for rule in &mut library {
        changed |= update_rule(rule, &rules, &sets, false);
    }
    if changed {
        save(&tx, "dynamicRules", &library)?;
    }
    let mut configs = setting(&tx, "remoteConfigs")?;
    let mut changed = false;
    for item in &mut configs {
        if let Some(id) = item.get_mut("dynamicRuleId")
            && rename(id, &rules)
        {
            changed = true;
            if LEGACY_DEFAULT_RULE_NAMES.contains(&item["label"].as_str().unwrap_or_default())
                && let Some(rule) = library.iter().find(|r| r["id"] == item["dynamicRuleId"])
            {
                item["label"] = rule["name"].clone();
            }
        }
        if let Some(new) = item["url"].as_str().and_then(|url| update_url(url, &rules)) {
            item["url"] = new.into();
            changed = true;
        }
    }
    if changed {
        save(&tx, "remoteConfigs", &configs)?;
    }
    {
        let mut stmt =
            tx.prepare("SELECT id, rule_config_url FROM agg_profiles WHERE rule_config_url != ''")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            if let Some(new) = update_url(&row.get::<_, String>(1)?, &rules) {
                tx.execute(
                    "UPDATE agg_profiles SET rule_config_url = ?1 WHERE id = ?2",
                    params![new, row.get::<_, i64>(0)?],
                )?;
            }
        }
    }
    // Preserve snapshot names, edits and unknown fields while updating identity and set references.
    {
        let mut stmt = tx.prepare("SELECT id, rule_id, snapshot_json FROM rule_revisions WHERE rule_id LIKE 'subgate-%' OR snapshot_json LIKE '%subgate-%'")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(1)?;
            let raw: String = row.get(2)?;
            let Ok(mut snapshot) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            if update_rule(&mut snapshot, &rules, &sets, true) || rules.contains_key(&id) {
                tx.execute(
                    "UPDATE rule_revisions SET rule_id = ?1, snapshot_json = ?2 WHERE id = ?3",
                    params![
                        rules.get(&id).unwrap_or(&id),
                        snapshot.to_string(),
                        row.get::<_, i64>(0)?
                    ],
                )?;
            }
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO settings (key, value, updated_at) VALUES (?1, 'true', ?2)",
        params![VERSION, super::now_ms()],
    )?;
    tx.commit()
}
