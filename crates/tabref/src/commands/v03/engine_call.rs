use tabref_core::AppError;
use tabref_core::contract::Engine;

use crate::commands::download_folder::download_folder;
use crate::daemon::engine_state;
use crate::session::Session;

pub(crate) fn with_engine<T>(
    session: &mut Session,
    f: impl FnOnce(&mut dyn Engine) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let folder = download_folder(session)?;
    engine_state::with_engine(session, folder, f)
}

pub(crate) fn with_wait_engine<T>(
    session: &mut Session,
    f: impl FnOnce(&mut dyn engine_state::WaitEngine) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let folder = download_folder(session)?;
    engine_state::with_wait_engine(session, folder, f)
}
