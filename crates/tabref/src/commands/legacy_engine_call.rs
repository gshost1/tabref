use tabref_core::contract::{EngineConfig, NodeId, TabId};
use tabref_core::{AppError, RefMap};
use tabref_page::ElementToken;
use tabref_page::engine::{LegacyEngine, control_id};

use super::action_report::styled;
use super::legacy_receipt::{RefWords, error_for_target};
use super::target_spec::TargetSpec;
use crate::session::Session;
use crate::session::ref_target::{RefTarget, is_short_ref};

pub(super) fn on_current_page<T>(
    session: &mut Session,
    call: impl FnOnce(&mut LegacyEngine<'_>, &TabId) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let page = session.page()?;
    let tab = page.target_id.clone();
    let launched = session.launched_by_tabref();
    let mut engine = LegacyEngine::new(session.connection(), EngineConfig::default(), None);
    engine.set_current_tab(tab.clone());
    engine.set_launched_by_tabref(launched);
    engine.adopt_session(&tab, page);
    call(&mut engine, &tab)
}

type SnapshotTokens = Vec<(ElementToken, String, Option<String>)>;

pub(super) struct BoundRef {
    target: RefTarget,
    refs: SnapshotTokens,
}

impl BoundRef {
    pub(super) fn lookup(
        session: &mut Session,
        spec: &TargetSpec,
        accepts: impl FnOnce(&str) -> bool,
    ) -> Result<Option<Self>, AppError> {
        let TargetSpec::Ref(text) = spec else {
            return Ok(None);
        };
        let short_tab = is_short_ref(text).then(|| session.tab_id()).transpose()?;
        let (ref_id, map, entry) = session.lookup_ref(text, short_tab.as_deref())?;
        let remembered = session
            .store()
            .read_state(&remembered_tab_key(session.endpoint().port()));
        let current = short_tab
            .as_deref()
            .or_else(|| session.known_tab())
            .or_else(|| remembered.as_deref().map(str::trim));
        if entry.token.is_empty() || current != Some(map.tab_id.as_str()) || !accepts(&entry.role) {
            return Ok(None);
        }
        let Some(refs) = snapshot_tokens(&map) else {
            return Ok(None);
        };
        let token = ElementToken::parse(&entry.token)?;
        let page = session.attach(&token.target_id)?;
        let target = RefTarget {
            ref_id,
            entry,
            token,
            session: page,
            tab_id: map.tab_id,
            known: Vec::new(),
        };
        Ok(Some(Self { target, refs }))
    }

    pub(super) fn target(&self) -> &RefTarget {
        &self.target
    }

    pub(super) fn label(&self) -> String {
        styled(&self.target.label())
    }

    pub(super) fn call<T>(
        self,
        session: &mut Session,
        call: impl FnOnce(&mut LegacyEngine<'_>, &TabId, NodeId) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        let subject = self.label();
        let tab = &self.target.tab_id;
        session.use_tab(tab)?;
        let launched = session.launched_by_tabref();
        let result = {
            let mut engine = LegacyEngine::new(session.connection(), EngineConfig::default(), None);
            engine.set_surface_reports_navigation();
            engine.set_current_tab(tab.clone());
            engine.set_launched_by_tabref(launched);
            engine.adopt_session(&self.target.token.target_id, self.target.session.clone());
            engine.bind_snapshot(tab, self.refs);
            call(&mut engine, tab, control_id(&self.target.token))
        };
        result.map_err(|error| {
            error_for_target(
                error,
                Some(RefWords {
                    subject: &subject,
                    ref_id: &self.target.ref_id,
                    entry: &self.target.entry,
                }),
                |error, id, entry| session.with_fresh_candidate(error, id, entry),
            )
        })
    }
}

/// The state key is defined by Session::tab_state_name in session/mod.rs.
fn remembered_tab_key(port: u16) -> String {
    format!("tab-{port}")
}

fn snapshot_tokens(map: &RefMap) -> Option<SnapshotTokens> {
    map.refs
        .iter()
        .filter(|entry| !entry.token.is_empty())
        .map(|entry| {
            ElementToken::parse(&entry.token)
                .ok()
                .map(|token| (token, entry.role.clone(), entry.name.clone()))
        })
        .collect()
}
