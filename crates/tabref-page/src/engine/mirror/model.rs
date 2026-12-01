use std::collections::{HashMap, HashSet, hash_map::RandomState};
use std::hash::BuildHasher;

use tabref_core::AppError;
use tabref_core::contract::{NodeId, PageModel, RefusalCode, TabId};

const COUNTER_BITS: u32 = 40;
const COUNTER_MASK: u64 = (1 << COUNTER_BITS) - 1;

pub struct MirrorModelStore {
    salt: u64,
    last_counter: u64,
    retired: HashSet<u64>,
    models: HashMap<TabId, PageModel>,
}

impl Default for MirrorModelStore {
    fn default() -> Self {
        Self {
            salt: RandomState::new().hash_one(0) & (u64::MAX >> COUNTER_BITS),
            last_counter: 0,
            retired: HashSet::new(),
            models: HashMap::new(),
        }
    }
}

impl MirrorModelStore {
    pub fn allocate_id(&mut self) -> Result<NodeId, AppError> {
        if self.last_counter == COUNTER_MASK {
            return Err(AppError::internal("Mirror model node IDs exhausted"));
        }
        self.last_counter += 1;
        Ok(NodeId((self.salt << COUNTER_BITS) | self.last_counter))
    }

    /// Remember removed IDs for the lifetime of this store, using only their
    /// counters rather than retaining the removed model items.
    pub fn retire_id(&mut self, id: NodeId) -> bool {
        self.issued_counter(id)
            .is_some_and(|counter| self.retired.insert(counter))
    }

    pub fn check_id(&self, id: NodeId) -> Result<(), RefusalCode> {
        let counter = self.issued_counter(id).ok_or(RefusalCode::StaleRef)?;
        if self.retired.contains(&counter) {
            return Err(RefusalCode::CdpNodeGone);
        }
        Ok(())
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
        let first = store.allocate_id()?;
        assert_eq!(first.0 & COUNTER_MASK, 1);
        assert_eq!(first.0 >> COUNTER_BITS, store.salt);
        let foreign = NodeId(first.0 ^ (1 << COUNTER_BITS));
        let future = NodeId(first.0 + 2);
        assert_eq!(store.check_id(first), Ok(()));
        for id in [foreign, future, NodeId(first.0 - 1)] {
            assert_eq!(store.check_id(id), Err(RefusalCode::StaleRef));
            assert!(!store.retire_id(id));
        }
        assert!(store.retire_id(first));
        assert!(!store.retire_id(first));
        assert_eq!(store.check_id(first), Err(RefusalCode::CdpNodeGone));

        let replacement = store.allocate_id()?;
        assert_eq!(replacement.0, first.0 + 1);
        assert_eq!(store.check_id(replacement), Ok(()));
        assert_eq!(store.check_id(first), Err(RefusalCode::CdpNodeGone));
        Ok(())
    }

    #[test]
    fn id_exhaustion_cannot_wrap_into_the_salt() -> Result<(), AppError> {
        let mut store = MirrorModelStore {
            last_counter: COUNTER_MASK - 1,
            ..MirrorModelStore::default()
        };
        let last = store.allocate_id()?;
        assert_eq!(last.0 & COUNTER_MASK, COUNTER_MASK);
        assert!(store.allocate_id().is_err());
        assert_eq!(store.check_id(last), Ok(()));
        Ok(())
    }

    #[test]
    fn published_models_are_kept_per_tab() -> Result<(), AppError> {
        let mut store = MirrorModelStore::default();
        for tab in ["first", "second"] {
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
                tab: tab.into(),
                version: 1,
                url: "about:blank".into(),
                title: String::new(),
                body: block(store.allocate_id()?, BlockKind::Generic),
                dialogs: block(store.allocate_id()?, BlockKind::Dialogs),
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
