use std::collections::{HashMap, VecDeque, hash_map::RandomState};
use std::hash::BuildHasher;
use std::sync::{
    LazyLock,
    atomic::{AtomicU64, Ordering},
};

use tabref_core::AppError;
use tabref_core::contract::{EngineConfig, NodeId, PageModel, RefusalCode, TabId};

const COUNTER_BITS: u32 = 40;
const COUNTER_MASK: u64 = (1 << COUNTER_BITS) - 1;
const SALT_MASK: u64 = u64::MAX >> COUNTER_BITS;
static NEXT_SALT: LazyLock<AtomicU64> =
    LazyLock::new(|| AtomicU64::new(RandomState::new().hash_one(0) & SALT_MASK));

pub struct MirrorModelStore {
    salt: u64,
    last_counter: u64,
    history: usize,
    documents: HashMap<TabId, HashMap<String, DocumentIds>>,
    live: HashMap<NodeId, (TabId, String)>,
    ranges: VecDeque<CounterRange>,
    models: HashMap<TabId, PageModel>,
}

struct DocumentIds {
    key: String,
    first_counter: u64,
}

struct CounterRange {
    tab: TabId,
    frame: String,
    document_start: u64,
    runs: VecDeque<(u64, u64)>,
}

impl Default for MirrorModelStore {
    fn default() -> Self {
        Self::new(EngineConfig::default().history_versions)
    }
}

impl MirrorModelStore {
    pub fn new(history: usize) -> Self {
        Self {
            salt: NEXT_SALT.fetch_add(1, Ordering::Relaxed) & SALT_MASK,
            last_counter: 0,
            history,
            documents: HashMap::new(),
            live: HashMap::new(),
            ranges: VecDeque::new(),
            models: HashMap::new(),
        }
    }
    pub(super) fn first_version(&self) -> u64 {
        self.salt << COUNTER_BITS
    }
    pub fn set_document(&mut self, tab: &TabId, key: &str) {
        self.set_frame_document(tab, tab, key);
    }

    pub fn set_frame_document(&mut self, tab: &TabId, frame: &str, key: &str) {
        let frames = self.documents.entry(tab.clone()).or_default();
        if frames.get(frame).is_some_and(|doc| doc.key == key) {
            return;
        }
        self.live.retain(|_, (t, f)| t != tab || f != frame);
        frames.insert(
            frame.to_owned(),
            DocumentIds {
                key: key.to_owned(),
                first_counter: self.last_counter + 1,
            },
        );
    }

    pub fn allocate_id(&mut self, tab: &TabId) -> Result<NodeId, AppError> {
        self.allocate_frame_id(tab, tab)
    }

    pub fn allocate_frame_id(&mut self, tab: &TabId, frame: &str) -> Result<NodeId, AppError> {
        let doc = self
            .documents
            .get(tab)
            .and_then(|frames| frames.get(frame))
            .ok_or_else(|| AppError::internal("Mirror model has no current document"))?;
        if self.last_counter == COUNTER_MASK {
            return Err(AppError::internal("Mirror model node IDs exhausted"));
        }
        self.last_counter += 1;
        let id = NodeId((self.salt << COUNTER_BITS) | self.last_counter);
        self.live.insert(id, (tab.clone(), frame.to_owned()));
        if let Some(index) = self.ranges.iter().position(|range| {
            range.tab == *tab && range.frame == frame && range.document_start == doc.first_counter
        }) {
            let Some(mut range) = self.ranges.remove(index) else {
                return Ok(id);
            };
            if let Some((_, last)) = range.runs.back_mut()
                && *last + 1 == self.last_counter
            {
                *last = self.last_counter;
            } else {
                range.runs.push_back((self.last_counter, self.last_counter));
                if range.runs.len() > self.history {
                    range.runs.pop_front();
                }
            }
            self.ranges.push_back(range);
        } else if self.history != 0 {
            self.ranges.push_back(CounterRange {
                tab: tab.clone(),
                frame: frame.to_owned(),
                document_start: doc.first_counter,
                runs: VecDeque::from([(self.last_counter, self.last_counter)]),
            });
            if self.ranges.len() > self.history {
                self.ranges.pop_front();
            }
        }
        Ok(id)
    }

    pub fn retire_id(&mut self, tab: &TabId, id: NodeId) -> bool {
        self.live.get(&id).is_some_and(|(t, _)| t == tab) && self.live.remove(&id).is_some()
    }

    pub fn check_id(&self, tab: &TabId, id: NodeId) -> Result<(), RefusalCode> {
        let counter = self.issued_counter(id).ok_or(RefusalCode::StaleRef)?;
        let frames = self.documents.get(tab).ok_or(RefusalCode::StaleRef)?;
        if let Some((owner, _)) = self.live.get(&id) {
            return if owner == tab {
                Ok(())
            } else {
                Err(RefusalCode::RefOtherTab)
            };
        }
        if frames
            .get(tab)
            .is_some_and(|doc| counter < doc.first_counter)
            || self.ranges.iter().any(|range| {
                range.tab == *tab
                    && range
                        .runs
                        .iter()
                        .any(|&(first, last)| (first..=last).contains(&counter))
                    && frames
                        .get(&range.frame)
                        .is_none_or(|doc| doc.first_counter != range.document_start)
            })
        {
            return Err(RefusalCode::StaleRef);
        }
        Err(RefusalCode::CdpNodeGone)
    }

    pub fn forget_tab(&mut self, tab: &TabId) {
        self.documents.remove(tab);
        self.live.retain(|_, (owner, _)| owner != tab);
        self.models.remove(tab);
    }

    pub fn forget_frame(&mut self, tab: &TabId, frame: &str) {
        if let Some(frames) = self.documents.get_mut(tab) {
            frames.remove(frame);
        }
        self.live.retain(|_, (t, f)| t != tab || f != frame);
    }

    pub fn model(&self, tab: &TabId) -> Option<&PageModel> {
        self.models.get(tab)
    }

    pub fn publish(&mut self, model: PageModel) {
        self.models.insert(model.tab.clone(), model);
    }

    fn issued_counter(&self, id: NodeId) -> Option<u64> {
        let counter = id.0 & COUNTER_MASK;
        (id.0 >> COUNTER_BITS == self.salt && (1..=self.last_counter).contains(&counter))
            .then_some(counter)
    }
}

#[cfg(test)]
mod tests {
    use tabref_core::contract::{Block, BlockKind, Frames};

    use super::*;

    #[test]
    fn retired_ids_are_gone_and_foreign_or_unissued_ids_are_stale() -> Result<(), AppError> {
        let mut store = MirrorModelStore::default();
        let tab = "tab".to_owned();
        store.set_document(&tab, "old");
        let first = store.allocate_id(&tab)?;
        assert_eq!(first.0 & COUNTER_MASK, 1);
        assert_eq!(first.0 >> COUNTER_BITS, store.salt);
        let foreign = NodeId(first.0 ^ (1 << COUNTER_BITS));
        let future = NodeId(first.0 + 2);
        assert_eq!(store.check_id(&tab, first), Ok(()));
        for id in [foreign, future, NodeId(first.0 - 1)] {
            assert_eq!(store.check_id(&tab, id), Err(RefusalCode::StaleRef));
            assert!(!store.retire_id(&tab, id));
        }
        assert!(store.retire_id(&tab, first));
        assert!(!store.retire_id(&tab, first));
        assert_eq!(store.check_id(&tab, first), Err(RefusalCode::CdpNodeGone));

        let replacement = store.allocate_id(&tab)?;
        assert_eq!(replacement.0, first.0 + 1);
        assert_eq!(store.check_id(&tab, replacement), Ok(()));
        let other = "other".to_owned();
        store.set_document(&other, "other");
        assert_eq!(
            store.check_id(&other, replacement),
            Err(RefusalCode::RefOtherTab)
        );
        store.set_document(&tab, "old");
        assert_eq!(store.check_id(&tab, first), Err(RefusalCode::CdpNodeGone));
        store.set_document(&tab, "new");
        assert_eq!(store.check_id(&tab, first), Err(RefusalCode::StaleRef));
        assert_eq!(
            store.check_id(&tab, replacement),
            Err(RefusalCode::StaleRef)
        );
        let newest = store.allocate_id(&tab)?;
        assert_eq!(store.live.len(), 1);
        assert_eq!(store.check_id(&tab, newest), Ok(()));
        Ok(())
    }

    #[test]
    fn frame_replacement_does_not_stale_interleaved_ids() -> Result<(), AppError> {
        let tab = "tab".to_owned();
        let mut store = MirrorModelStore::new(3);
        store.set_document(&tab, "main");
        store.set_frame_document(&tab, "a", "old");
        store.set_frame_document(&tab, "b", "unaffected");
        let a = store.allocate_frame_id(&tab, "a")?;
        let b = store.allocate_frame_id(&tab, "b")?;
        let a2 = store.allocate_frame_id(&tab, "a")?;
        assert!(store.retire_id(&tab, a));
        assert!(store.retire_id(&tab, b));
        store.set_frame_document(&tab, "a", "new");
        assert_eq!(store.check_id(&tab, a), Err(RefusalCode::StaleRef));
        assert_eq!(store.check_id(&tab, a2), Err(RefusalCode::StaleRef));
        assert_eq!(store.check_id(&tab, b), Err(RefusalCode::CdpNodeGone));
        let new = store.allocate_frame_id(&tab, "a")?;
        assert_eq!(store.check_id(&tab, new), Ok(()));
        assert_eq!(store.ranges.len(), 3);
        assert_eq!(store.check_id(&tab, a), Err(RefusalCode::StaleRef));
        Ok(())
    }

    #[test]
    fn id_exhaustion_cannot_wrap_into_the_salt() -> Result<(), AppError> {
        let mut store = MirrorModelStore {
            last_counter: COUNTER_MASK - 1,
            ..MirrorModelStore::default()
        };
        let tab = "tab".to_owned();
        store.set_document(&tab, "doc");
        let last = store.allocate_id(&tab)?;
        assert_eq!(last.0 & COUNTER_MASK, COUNTER_MASK);
        assert!(store.allocate_id(&tab).is_err());
        assert_eq!(store.check_id(&tab, last), Ok(()));
        Ok(())
    }

    #[test]
    fn published_models_are_kept_per_tab() -> Result<(), AppError> {
        let mut store = MirrorModelStore::default();
        for tab in ["first", "second"] {
            let tab = tab.to_owned();
            store.set_document(&tab, "doc");
            let block = |id, kind| Block {
                id,
                kind,
                items: Vec::new(),
                key: None,
                label: None,
                stable: None,
                rows_below: None,
            };
            let model = PageModel {
                tab: tab.clone(),
                version: 1,
                url: "about:blank".into(),
                title: String::new(),
                body: block(store.allocate_id(&tab)?, BlockKind::Generic),
                dialogs: block(store.allocate_id(&tab)?, BlockKind::Dialogs),
                ref_order: Vec::new(),
                frames: Frames::default(),
                truncated: None,
            };
            store.publish(model.clone());
            assert_eq!(store.model(&model.tab), Some(&model));
        }

        let tab = "first".to_owned();
        let Some(mut newer) = store.model(&tab).cloned() else {
            return Err(AppError::internal("Missing first tab's model"));
        };
        newer.version = 2;
        store.publish(newer.clone());
        assert_eq!(store.model(&tab), Some(&newer));
        assert_eq!(
            store.model(&"second".to_owned()).map(|m| m.version),
            Some(1)
        );
        Ok(())
    }
}
