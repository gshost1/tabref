use tabref_core::AppError;
use tabref_core::contract::{Engine, EngineConfig};
use tabref_page::LegacyEngine;

use crate::commands::download_folder::download_folder;
use crate::session::Session;

pub(crate) fn with_engine<T>(
    session: &mut Session,
    f: impl FnOnce(&mut dyn Engine) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let folder = download_folder(session)?;
    let current = session.known_tab().map(str::to_owned);
    let launched = session.launched_by_tabref();
    let mut engine = LegacyEngine::new(session.connection(), EngineConfig::default(), folder);
    if let Some(current) = current {
        engine.set_current_tab(current);
    }
    engine.set_launched_by_tabref(launched);
    f(&mut engine)
}
