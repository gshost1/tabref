use std::collections::HashMap;

use serde_json::json;
use tabref_cdp::CdpConnection;
use tabref_core::{AppError, Deadline, contract::PageModel};

use crate::mirror::Mirror;

use super::live::Tab;

impl Tab {
    pub(super) fn refresh_rows(
        &mut self,
        conn: &mut CdpConnection,
        mirror: &Mirror,
        deadline: Deadline,
    ) -> Result<bool, AppError> {
        let mut changed = false;
        'frames: for frame in self.frames.values_mut() {
            if !mirror.frames().any(|world| world == &frame.world) {
                continue;
            }
            let ids: Vec<_> = frame
                .dom
                .nodes
                .values()
                .filter(|node| matches!(node.tag.as_deref(), Some("ul" | "ol" | "dl" | "table")))
                .map(|node| node.id)
                .collect();
            let mut rows = HashMap::new();
            for wave in ids.chunks(512) {
                let observer = crate::mirror::OBSERVER;
                let count = super::super::rows::COUNT;
                let counts: Vec<(u64, u32)> = match frame.world.read(
                    conn,
                    &format!(
                        "({}).flatMap(id => {{ const list = {observer}.node(id); const n = list?.isConnected ? ({count}).call(list) : null; return n === null ? [] : [[id, n]]; }})",
                        json!(wave),
                    ),
                    deadline,
                ) {
                    Ok(counts) => counts,
                    Err(error) if crate::mirror::missing_context(&error) => continue 'frames,
                    Err(error) => return Err(error),
                };
                rows.extend(counts);
            }
            changed |= frame.rows != rows;
            frame.rows = rows;
        }
        Ok(changed)
    }

    pub(super) fn project_rows(&self, model: &mut PageModel) {
        let counts: HashMap<_, _> = self
            .frames
            .values()
            .flat_map(|frame| {
                frame
                    .rows
                    .iter()
                    .filter_map(|(&dom, &count)| Some((frame.projection.block_id(dom)?, count)))
            })
            .collect();
        let mut set = |block: &mut tabref_core::contract::Block| {
            block.rows_below = counts.get(&block.id).copied();
        };
        super::super::rows::visit(&mut model.body, &mut set);
        super::super::rows::visit(&mut model.dialogs, &mut set);
    }
}
