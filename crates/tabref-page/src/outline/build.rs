use std::collections::BTreeMap;

use super::block_kind::BlockKind;
use super::outline_builder::{BlockOrigin, Loaders, OutlineBuilder, TrackedBlock};
use super::outline_input::OutlineInput;
use super::page_outline::PageOutline;
use super::walk_context::WalkContext;

/// Reads the page's main document into an outline: the body in reading
/// order with dialogs and fixed overlays lifted out, frames shown or
/// counted.
pub fn build_outline(input: &OutlineInput) -> PageOutline {
    outline_with_origins(input, None).outline
}

pub(crate) struct OutlineWithOrigins {
    pub(crate) outline: PageOutline,
    pub(crate) body: BlockOrigin,
    pub(crate) dialogs: BTreeMap<usize, BlockOrigin>,
}

pub(crate) fn outline_with_origins(
    input: &OutlineInput,
    loaders: Option<&Loaders>,
) -> OutlineWithOrigins {
    let mut builder = OutlineBuilder::new(input, true, loaders);
    let mut body = TrackedBlock::new(BlockKind::Generic, None);
    if let Some(tree) = input.trees.first() {
        builder.visit(&WalkContext::default(), tree.body(), &mut body);
    }
    finish(builder, body)
}

/// Reads one element, found by its target and backend node id in any
/// captured document, into an outline whose body is that element. Dialogs
/// inside it stay where they are. `None` when no document holds it.
pub fn build_outline_at(
    input: &OutlineInput,
    target_id: &str,
    backend_id: i64,
) -> Option<PageOutline> {
    outline_at_with_origins(input, target_id, backend_id, None).map(|tracked| tracked.outline)
}

pub(crate) fn outline_at_with_origins(
    input: &OutlineInput,
    target_id: &str,
    backend_id: i64,
    loaders: Option<&Loaders>,
) -> Option<OutlineWithOrigins> {
    let mut builder = OutlineBuilder::new(input, false, loaders);
    let (capture, document, index) =
        builder
            .captures
            .iter()
            .enumerate()
            .find_map(|(capture, trees)| {
                trees.iter().enumerate().find_map(|(document, tree)| {
                    (tree.target_id == target_id)
                        .then(|| tree.find_backend(backend_id))
                        .flatten()
                        .map(|index| (capture, document, index))
                })
            })?;
    let context = WalkContext {
        capture,
        document,
        ..WalkContext::default()
    };
    let mut body = TrackedBlock::new(BlockKind::Generic, None);
    builder.visit(&context, index, &mut body);
    Some(finish(builder, body))
}

fn finish(builder: OutlineBuilder<'_>, mut body: TrackedBlock) -> OutlineWithOrigins {
    body.flatten_root();
    OutlineWithOrigins {
        outline: PageOutline {
            body: body.block,
            dialogs: builder.dialogs,
            frames: builder.frames,
        },
        body: body.origin,
        dialogs: builder.dialog_origins,
    }
}
