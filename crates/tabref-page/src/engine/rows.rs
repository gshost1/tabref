use tabref_core::contract::{Block, BlockKind, Item};

pub(super) const COUNT: &str = include_str!("rows_below.js");

pub(super) fn is_collection(block: &Block) -> bool {
    matches!(block.kind, BlockKind::List | BlockKind::Table)
}

pub(super) fn visit(block: &mut Block, f: &mut impl FnMut(&mut Block)) {
    if is_collection(block) {
        f(block);
    }
    for item in &mut block.items {
        if let Item::Block(child) = item {
            visit(child, f);
        }
    }
}
