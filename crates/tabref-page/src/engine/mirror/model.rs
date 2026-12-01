use std::collections::{HashMap, HashSet, hash_map::RandomState};
use std::hash::BuildHasher;

use tabref_core::AppError;
use tabref_core::contract::{NodeId, PageModel, RefusalCode, TabId};

const COUNTER_BITS: u32 = 40;
const COUNTER_MASK: u64 = (1 << COUNTER_BITS) - 1;

pub struct MirrorModelStore {
    salt: u64,
    last_counter: u64,
    documents: HashMap<TabId, DocumentIds>,
    models: HashMap<TabId, PageModel>,
}

struct DocumentIds {
    key: String,
    first_counter: u64,
    live: HashSet<NodeId>,
}

impl Default for MirrorModelStore {
    fn default() -> Self {
        Self {
            salt: RandomState::new().hash_one(0) & (u64::MAX >> COUNTER_BITS),
            last_counter: 0,
            documents: HashMap::new(),
            models: HashMap::new(),
        }
    }
}

impl MirrorModelStore {
    pub fn set_document(&mut self, tab: &TabId, key: &str) {
        if self.documents.get(tab).is_some_and(|doc| doc.key == key) {
            return;
        }
        self.documents.insert(
            tab.clone(),
            DocumentIds {
                key: key.to_owned(),
                first_counter: self.last_counter + 1,
                live: HashSet::new(),
            },
        );
    }

    pub fn allocate_id(&mut self, tab: &TabId) -> Result<NodeId, AppError> {
        let doc = self
            .documents
            .get_mut(tab)
            .ok_or_else(|| AppError::internal("Mirror model has no current document"))?;
        if self.last_counter == COUNTER_MASK {
            return Err(AppError::internal("Mirror model node IDs exhausted"));
        }
        self.last_counter += 1;
        let id = NodeId((self.salt << COUNTER_BITS) | self.last_counter);
        doc.live.insert(id);
        Ok(id)
    }

    pub fn retire_id(&mut self, tab: &TabId, id: NodeId) -> bool {
        self.documents
            .get_mut(tab)
            .is_some_and(|doc| doc.live.remove(&id))
    }

    pub fn check_id(&self, tab: &TabId, id: NodeId) -> Result<(), RefusalCode> {
        let counter = self.issued_counter(id).ok_or(RefusalCode::StaleRef)?;
        let doc = self.documents.get(tab).ok_or(RefusalCode::StaleRef)?;
        if doc.live.contains(&id) {
            return Ok(());
        }
        if self.documents.values().any(|doc| doc.live.contains(&id)) {
            return Err(RefusalCode::RefOtherTab);
        }
        // Counters precede every ID allocated for the current document. One
        // boundary per tab suffices; retired IDs need no storage.
        if counter < doc.first_counter {
            return Err(RefusalCode::StaleRef);
        }
        Err(RefusalCode::CdpNodeGone)
    }

    pub fn forget_tab(&mut self, tab: &TabId) {
        self.documents.remove(tab);
        self.models.remove(tab);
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
        assert!(store.documents[&tab].live.len() == 1);
        assert_eq!(store.check_id(&tab, newest), Ok(()));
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
