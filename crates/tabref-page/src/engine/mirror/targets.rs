use tabref_core::{
    AppError, Deadline,
    contract::{NodeId, TabId},
};

use crate::ElementToken;

use super::MirrorEngine;

impl MirrorEngine {
    pub(super) fn id_for_token(
        &mut self,
        tab: &TabId,
        token: &ElementToken,
        deadline: Deadline,
    ) -> Result<NodeId, AppError> {
        let frame = self
            .tabs
            .get(tab)
            .and_then(|state| state.frames.get(&token.frame_id))
            .ok_or_else(|| AppError::stale_ref("{ref}"))?;
        let dom = self
            .connection
            .with_tab(tab, |conn, _, mirror, _| {
                mirror.id_of(conn, &token.frame_id, token.backend_node_id, deadline)
            })
            .transpose()?
            .flatten()
            .ok_or_else(|| AppError::stale_ref("{ref}"))?;
        frame
            .projection
            .control_id(dom)
            .or_else(|| frame.projection.block_id(dom))
            .ok_or_else(|| AppError::stale_ref("{ref}"))
    }
}
