use std::collections::{HashMap, HashSet, VecDeque};

use tabref_core::contract::{
    Change, ChangeSet, Coverage, EngineConfig, Item, NodeId, PageModel, Since,
};

use super::diff::diff;

pub struct ModelHistory {
    config: EngineConfig,
    versions: VecDeque<Version>,
    recent: VecDeque<(u64, HashSet<NodeId>)>,
    record_count: usize,
}

struct Version {
    document: String,
    model: PageModel,
    coverage: Coverage,
    records: usize,
}

impl ModelHistory {
    pub fn new(config: EngineConfig) -> Self {
        Self {
            config,
            versions: VecDeque::new(),
            recent: VecDeque::new(),
            record_count: 0,
        }
    }

    pub fn current(&self) -> Option<&PageModel> {
        self.versions.back().map(|version| &version.model)
    }

    pub fn publish(
        &mut self,
        document: &str,
        mut model: PageModel,
        coverage: Coverage,
    ) -> Option<ChangeSet> {
        let Some(previous) = self.versions.back() else {
            self.push(document, model, coverage, 0);
            return None;
        };
        model.version = previous.model.version;
        if document == previous.document && model == previous.model {
            if let Some(previous) = self.versions.back_mut() {
                merge_coverage(&mut previous.coverage, &coverage);
            }
            return None;
        }
        let from = previous.model.version;
        model.version = from.checked_add(1)?;
        let navigated = document != previous.document;
        let records = if navigated {
            Some(Vec::new())
        } else {
            diff(&previous.model, &model, self.config.record_cap)
        };
        let overflow = records.is_none();
        let records = records.unwrap_or_default();
        let churn = self.churn(from);
        let to = model.version;
        let cost = if overflow {
            self.config.record_cap.saturating_add(1)
        } else {
            records.len()
        };
        self.recent.push_back((to, changed_ids(&records)));
        self.push(document, model, coverage.clone(), cost);
        Some(ChangeSet {
            from,
            to,
            navigated,
            overflow,
            coverage,
            churn,
            records,
        })
    }

    pub fn changes_since(&self, from: u64) -> Since {
        let Some(current) = self.versions.back() else {
            return Since::Gone;
        };
        let Some(index) = self
            .versions
            .iter()
            .position(|version| version.model.version == from)
        else {
            return Since::Gone;
        };
        let start = &self.versions[index];
        let navigated = start.document != current.document;
        let records = if navigated || from == current.model.version {
            Some(Vec::new())
        } else {
            diff(&start.model, &current.model, self.config.record_cap)
        };
        let mut coverage = current.coverage.clone();
        for version in self.versions.iter().skip(index + 1) {
            merge_coverage(&mut coverage, &version.coverage);
        }
        Since::Changes(ChangeSet {
            from,
            to: current.model.version,
            navigated,
            overflow: records.is_none(),
            records: records.unwrap_or_default(),
            coverage,
            churn: self.churn(from),
        })
    }

    fn push(&mut self, document: &str, model: PageModel, coverage: Coverage, records: usize) {
        self.versions.push_back(Version {
            document: document.to_owned(),
            model,
            coverage,
            records,
        });
        self.record_count = self.record_count.saturating_add(records);
        while self.versions.len() > self.config.history_versions.max(1)
            || self.versions.len() > 1 && self.record_count > self.config.record_cap
        {
            self.versions.pop_front();
            if let Some(first) = self.versions.front_mut() {
                self.record_count = self
                    .record_count
                    .saturating_sub(std::mem::take(&mut first.records));
            }
        }
        if let Some(first) = self.versions.front() {
            let keep_from = first.model.version.saturating_sub(7);
            while self
                .recent
                .front()
                .is_some_and(|(version, _)| *version < keep_from)
            {
                self.recent.pop_front();
            }
        }
    }

    fn churn(&self, from: u64) -> Vec<NodeId> {
        let mut counts = HashMap::new();
        for (version, ids) in &self.recent {
            if (from.saturating_sub(7)..=from).contains(version) {
                for id in ids {
                    *counts.entry(*id).or_insert(0) += 1;
                }
            }
        }
        let mut ids: Vec<_> = counts
            .into_iter()
            .filter_map(|(id, n)| (n >= 2).then_some(id))
            .collect();
        ids.sort_unstable_by_key(|id| id.0);
        ids
    }
}

fn merge_coverage(coverage: &mut Coverage, next: &Coverage) {
    coverage.unread_frames = coverage.unread_frames.max(next.unread_frames);
    coverage.unchecked_blocks = coverage.unchecked_blocks.max(next.unchecked_blocks);
}

fn changed_ids(records: &[Change]) -> HashSet<NodeId> {
    fn add_tree(item: &Item, ids: &mut HashSet<NodeId>) {
        ids.insert(item.id());
        if let Item::Block(block) = item {
            for child in &block.items {
                add_tree(child, ids);
            }
        }
    }
    let mut ids = HashSet::new();
    for record in records {
        match record {
            Change::Added { item, .. } | Change::Removed { item, .. } => add_tree(item, &mut ids),
            Change::Moved { id, .. }
            | Change::Text { id, .. }
            | Change::Value { id, .. }
            | Change::States { id, .. }
            | Change::Replaced { id, .. }
            | Change::BlockMeta { id, .. } => {
                ids.insert(*id);
            }
            _ => {}
        }
    }
    ids
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
