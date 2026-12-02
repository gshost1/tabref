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
