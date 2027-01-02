//! 原生交换只传规则基座。源地址只存在于发送端的 Plan，接收端没有解析外部引用的入口。
mod dependency;
pub(crate) mod local;
mod output;
mod syntax;

pub use output::check_output;

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use url::Url;

use super::Failure;
use crate::{app::AppState, auth::sha256_hex, rule_center};
use dependency::{Base, MAX_LIST_BYTES, MAX_SOURCES, MAX_TOTAL_BYTES};
pub(crate) use syntax::valid_rule;
use syntax::{Group, valid_label};

fn unsupported() -> Failure {
    Failure::new(422, "rule_dependency_unsupported", false)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSnapshot {
    // 内容版本用于区分同一 INI 各次拉取的不同资源，并非信任凭据。
    sha256: String,
    rules: Rules,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    entries: Vec<Entry>,
    groups: Vec<Group>,
    generate: Option<bool>,
    overwrite: Option<bool>,
    lists: Vec<String>,
    base: Option<Base>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum Entry {
    Inline { target: String, rule: String },
    List { target: String, index: usize },
    LocalSet { target: String, index: usize },
}

impl Rules {
    fn digest(&self) -> Result<String, Failure> {
        Ok(sha256_hex(
            &serde_json::to_string(self).map_err(|_| Failure::INVALID)?,
        ))
    }

    fn validate_template(&self) -> Result<(), Failure> {
        if self.entries.len() > rule_center::MAX_RULE_ENTRIES
            || self.groups.len() > rule_center::MAX_RULE_GROUPS
        {
            return Err(Failure::LARGE);
        }
        if self.entries.is_empty() && self.groups.is_empty() {
            return Err(unsupported());
        }
        for entry in &self.entries {
            let valid = match entry {
                Entry::Inline { target, rule } => valid_label(target) && valid_rule(rule),
                Entry::List { target, .. } | Entry::LocalSet { target, .. } => {
                    valid_label(target)
                }
            };
            if !valid {
                return Err(unsupported());
            }
        }
        for group in &self.groups {
            group.validate()?;
        }
        Ok(())
    }
}

impl RuleSnapshot {
    pub fn validate(&self) -> Result<(), Failure> {
        let rules = &self.rules;
        rules.validate_template()?;
        if rules.lists.len() + usize::from(rules.base.is_some()) > MAX_SOURCES {
            return Err(Failure::LARGE);
        }
        // 受限于 private::Store 每个临时地址的读取次数，避免后续引用静默丢失。
        const MAX_REFERENCES: usize = 6;
        const MAX_EXPANDED_RULES: usize = 120_000;
        let mut references = vec![0; rules.lists.len()];
        let mut lines = vec![0; rules.lists.len()];
        let mut expanded = 0;
        let mut total = 0;
        if let Some(base) = &rules.base {
            total += base.render()?.len();
        }
        for entry in &rules.entries {
            if let Entry::LocalSet { .. } = entry {
                return Err(unsupported());
            }
            if let Entry::List { index, .. } = entry {
                // 同一份规则被多次引用也要按展开后的大小计费。
                let list = rules.lists.get(*index).ok_or(Failure::INVALID)?;
                total += list.len();
                if list.len() > MAX_LIST_BYTES || total > MAX_TOTAL_BYTES {
                    return Err(Failure::LARGE);
                }
                if references[*index] == 0 {
                    if list.is_empty() {
                        return Err(unsupported());
                    }
                    for line in list.split_terminator('\n') {
                        if !valid_rule(line) {
                            return Err(unsupported());
                        }
                        lines[*index] += 1;
                    }
                }
                references[*index] += 1;
                expanded += lines[*index];
                if references[*index] > MAX_REFERENCES || expanded > MAX_EXPANDED_RULES {
                    return Err(Failure::LARGE);
                }
            }
        }
        if references.contains(&0) || self.sha256.len() != 64 || self.sha256 != rules.digest()? {
            return Err(Failure::INVALID);
        }
        Ok(())
    }

    #[cfg(test)]
    fn render(
        &self,
        mut publish: impl FnMut(&[u8]) -> Result<String, Failure>,
    ) -> Result<String, Failure> {
        // 匿名提交方即使重新计算了摘要，也必须在首次发布前通过完整的语义检查。
        self.validate()?;
        let rules = &self.rules;
        let urls = rules
            .lists
            .iter()
            .map(|list| publish(list.as_bytes()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut ini = String::from("[custom]\n");
        for entry in &rules.entries {
            match entry {
                Entry::Inline { target, rule } => {
                    ini.push_str(&format!("ruleset={target},[]{rule}\n"))
                }
                Entry::List { target, index } => {
                    ini.push_str(&format!("ruleset={target},{}\n", urls[*index]))
                }
                Entry::LocalSet { .. } => return Err(unsupported()),
            }
        }
        if let Some(enabled) = rules.generate {
            ini.push_str(&format!("enable_rule_generator={enabled}\n"));
        }
        if let Some(enabled) = rules.overwrite {
            ini.push_str(&format!("overwrite_original_rules={enabled}\n"));
        }
        if let Some(base) = &rules.base {
            ini.push_str(&format!(
                "clash_rule_base={}\n",
                publish(base.render()?.as_bytes())?
            ));
        }
        for group in &rules.groups {
            ini.push_str(&format!("custom_proxy_group={}\n", group.render()));
        }
        Ok(ini)
    }
}

#[derive(Default)]
struct Plan {
    rules: Rules,
    lists: Vec<Url>,
    local_sets: Vec<String>,
    base: Option<Url>,
}

impl Plan {
    fn parse(ini: &str) -> Result<Self, Failure> {
        if ini.len() > rule_center::MAX_EXTERNAL_CONTENT_BYTES {
            return Err(Failure::LARGE);
        }
        let mut plan = Self::default();
        let mut custom = false;
        for line in ini.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.is_empty() || line.starts_with([';', '#']) {
                continue;
            }
            if !custom && line == "[custom]" {
                custom = true;
                continue;
            }
            if !custom {
                return Err(unsupported());
            }
            let (key, value) = line.split_once('=').ok_or_else(unsupported)?;
            let value = value.trim();
            match key.trim() {
                "ruleset" => {
                    let (target, source) = value.split_once(',').ok_or_else(unsupported)?;
                    let target = target.trim().to_owned();
                    let source = source.trim();
                    let entry = if let Some(rule) = source.strip_prefix("[]") {
                        Entry::Inline {
                            target,
                            rule: rule.to_owned(),
                        }
                    } else if let Some(id) = source.strip_prefix("ruleset:") {
                        let id = id.trim().to_ascii_lowercase();
                        if !crate::rule_sets::is_valid_rule_set_id(&id) {
                            return Err(unsupported());
                        }
                        let index = plan
                            .local_sets
                            .iter()
                            .position(|existing| *existing == id)
                            .unwrap_or_else(|| {
                                plan.local_sets.push(id);
                                plan.local_sets.len() - 1
                            });
                        Entry::LocalSet { target, index }
                    } else {
                        let url = dependency::public_url(source, false)?;
                        let index = plan
                            .lists
                            .iter()
                            .position(|existing| *existing == url)
                            .unwrap_or_else(|| {
                                plan.lists.push(url);
                                plan.lists.len() - 1
                            });
                        Entry::List { target, index }
                    };
                    plan.rules.entries.push(entry);
                }
                "custom_proxy_group" => plan.rules.groups.push(Group::parse(value)?),
                "enable_rule_generator" if plan.rules.generate.is_none() => {
                    plan.rules.generate = Some(value.parse().map_err(|_| unsupported())?)
                }
                "overwrite_original_rules" if plan.rules.overwrite.is_none() => {
                    plan.rules.overwrite = Some(value.parse().map_err(|_| unsupported())?)
                }
                "clash_rule_base" if plan.base.is_none() => {
                    plan.base = Some(dependency::public_url(value, true)?)
                }
                _ => return Err(unsupported()),
            }
            if plan.lists.len() + plan.local_sets.len() + usize::from(plan.base.is_some())
                > MAX_SOURCES
                || plan.rules.entries.len() > rule_center::MAX_RULE_ENTRIES
                || plan.rules.groups.len() > rule_center::MAX_RULE_GROUPS
            {
                return Err(Failure::LARGE);
            }
        }
        plan.rules.validate_template()?;
        Ok(plan)
    }

    #[cfg(test)]
    fn finish(self, documents: Vec<String>) -> Result<RuleSnapshot, Failure> {
        self.finish_for(documents, false)
            .map(|(snapshot, _)| snapshot)
    }

    fn resolve_local_sets_with(
        &mut self,
        documents: &mut Vec<String>,
        mut load: impl FnMut(&str) -> Result<crate::rule_sets::RuleSetRecord, Failure>,
    ) -> Result<(), Failure> {
        if self.local_sets.is_empty() {
            return Ok(());
        }
        let mut remap: Vec<Option<usize>> = Vec::with_capacity(self.local_sets.len());
        let local_start = self.lists.len();
        let mut added = 0usize;
        for id in &self.local_sets {
            let record = load(id)?;
            let lines = crate::rule_sets::to_classical_lines(&record);
            if lines.is_empty() {
                remap.push(None);
            } else {
                let mut text = lines.join("\n");
                text.push('\n');
                documents.push(text);
                remap.push(Some(local_start + added));
                added += 1;
            }
        }
        let mut new_entries = Vec::with_capacity(self.rules.entries.len());
        for entry in self.rules.entries.drain(..) {
            match entry {
                Entry::LocalSet { target, index } => {
                    if let Some(list_idx) = remap.get(index).copied().flatten() {
                        new_entries.push(Entry::List {
                            target,
                            index: list_idx,
                        });
                    }
                }
                other => new_entries.push(other),
            }
        }
        self.rules.entries = new_entries;
        for _ in 0..added {
            self.lists.push(
                Url::parse("https://raw.githubusercontent.com/subgate/local/main/set.list")
                    .expect("static placeholder"),
            );
        }
        self.local_sets.clear();
        Ok(())
    }

    fn finish_for(
        mut self,
        mut documents: Vec<String>,
        clash: bool,
    ) -> Result<(RuleSnapshot, usize), Failure> {
        if self.base.is_some() {
            self.rules.base = Some(Base::parse(&documents.pop().ok_or(Failure::INVALID)?)?);
        }
        if self.lists.len() != documents.len() {
            return Err(Failure::INVALID);
        }
        let mut skipped = 0;
        self.rules.lists = documents
            .iter()
            .map(|text| dependency::clean_list(text, clash, &mut skipped))
            .collect::<Result<_, _>>()?;
        let snapshot = RuleSnapshot {
            sha256: self.rules.digest()?,
            rules: self.rules,
        };
        snapshot.validate()?;
        Ok((snapshot, skipped))
    }
}

// 仅发送端缓存最近一个完整成功快照。固定 TTL（命中不续期），过期重取，失败不使用旧值。
// 并发冷启动共用一次拉取；连等待锁在内整个准备过程有硬超时。
struct Cached {
    key: (Instant, u64, u64, String, bool),
    fetched: Instant,
    snapshot: RuleSnapshot,
    skipped: usize,
}

#[derive(Clone)]
struct ProviderPlan {
    rules: Rules,
    list_urls: Vec<Url>,
    local_sets: Vec<crate::rule_sets::RuleSetRecord>,
    public_base_url: String,
}

async fn prepare_providers(
    state: &AppState,
    ini: &str,
) -> Result<ProviderPlan, Failure> {
    let mut plan = Plan::parse(ini)?;
    let mut local_sets = Vec::with_capacity(plan.local_sets.len());
    for id in &plan.local_sets {
        let found = state
            .db
            .get_rule_set(id)
            .map_err(|_| Failure::UNAVAILABLE)?;
        let record = match found {
            Some(rec) => rec,
            None => {
                let canon = crate::project_rules::canonical_set_id(id);
                if canon != id.as_str() {
                    state
                        .db
                        .get_rule_set(canon)
                        .map_err(|_| Failure::UNAVAILABLE)?
                        .ok_or(Failure::RULE)?
                } else {
                    return Err(Failure::RULE);
                }
            }
        };
        local_sets.push(record);
    }
    if let Some(url) = &plan.base {
        let yaml = dependency::fetch_base(state, url).await?;
        let base = Base::parse(&yaml)?;
        base.render()?;
        plan.rules.base = Some(base);
    }
    Ok(ProviderPlan {
        rules: plan.rules,
        list_urls: plan.lists,
        local_sets,
        public_base_url: state.get_settings().public_base_url.clone(),
    })
}

async fn prepare_for(
    state: &AppState,
    ini: &str,
    clash: bool,
) -> Result<(RuleSnapshot, usize), Failure> {
    static CACHE: Mutex<Option<Cached>> = Mutex::const_new(None);
    const TTL: Duration = Duration::from_secs(300);
    let mut plan = Plan::parse(ini)?;
    if plan.lists.is_empty() && plan.local_sets.is_empty() && plan.base.is_none() {
        return plan.finish_for(Vec::new(), clash);
    }
    let key = (
        state.started_at,
        state.settings_revision(),
        state.rule_sets_revision(),
        sha256_hex(ini),
        clash,
    );
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut cache = CACHE.lock().await;
        if let Some(hit) = cache.as_ref()
            && hit.key == key
            && hit.fetched.elapsed() < TTL
        {
            return Ok((hit.snapshot.clone(), hit.skipped));
        }
        let mut documents = if plan.lists.is_empty() && plan.base.is_none() {
            Vec::new()
        } else {
            dependency::fetch(state, &plan).await?
        };
        let base_doc = if plan.base.is_some() {
            documents.pop()
        } else {
            None
        };
        plan.resolve_local_sets_with(&mut documents, |id| {
            let found = state
                .db
                .get_rule_set(id)
                .map_err(|_| Failure::UNAVAILABLE)?;
            match found {
                Some(rec) => Ok(rec),
                None => {
                    let canon = crate::project_rules::canonical_set_id(id);
                    if canon != id {
                        state
                            .db
                            .get_rule_set(canon)
                            .map_err(|_| Failure::UNAVAILABLE)?
                            .ok_or(Failure::RULE)
                    } else {
                        Err(Failure::RULE)
                    }
                }
            }
        })?;
        if let Some(base) = base_doc {
            documents.push(base);
        }
        let (snapshot, skipped) = plan.finish_for(documents, clash)?;
        *cache = Some(Cached {
            key,
            fetched: Instant::now(),
            snapshot: snapshot.clone(),
            skipped,
        });
        Ok((snapshot, skipped))
    })
    .await
    .map_err(|_| Failure::TIMEOUT)?
}

#[cfg(test)]
mod tests;
