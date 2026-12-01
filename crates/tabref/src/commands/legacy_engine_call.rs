use tabref_core::AppError;
use tabref_core::contract::{EngineConfig, TabId};
use tabref_page::engine::LegacyEngine;

use crate::session::Session;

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
