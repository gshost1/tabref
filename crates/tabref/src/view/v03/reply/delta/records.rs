use std::collections::{HashMap, HashSet};

use tabref_core::contract::{Block, Change, ChangeSet, Item, NodeId, PageModel, redact_url};

use super::super::super::RefBook;
use super::super::super::metadata::{frames_line, truncation_line};
use super::super::super::tokens::short_address;
use super::super::Cursor;
use super::super::cursor::document_order;
use super::super::page_text::secure;
use super::{Delta, Kind, Line};

mod blocks;
mod format;
mod moves;

use format::{block_name, block_type, item_text, label, modal, quoted_label, text};
use moves::fold_pairs;

pub(super) struct Entry<'a> {
    item: Option<&'a Item>,
    block: Option<&'a Block>,
    parent: Option<&'a Block>,
}

pub(super) fn index(model: &PageModel) -> HashMap<NodeId, Entry<'_>> {
    let mut entries = HashMap::new();
    for root in [&model.body, &model.dialogs] {
        entries.insert(
            root.id,
            Entry {
                item: None,
                block: Some(root),
                parent: None,
            },
        );
        insert_children(root, &mut entries);
    }
    entries
}

fn insert_children<'a>(parent: &'a Block, entries: &mut HashMap<NodeId, Entry<'a>>) {
    for item in &parent.items {
        let block = match item {
            Item::Block(block) => Some(block),
            _ => None,
        };
        entries.insert(
            item.id(),
            Entry {
                item: Some(item),
                block,
                parent: Some(parent),
            },
        );
        if let Some(block) = block {
            insert_children(block, entries);
        }
    }
}

pub(super) struct RecordContext<'a> {
    model: &'a PageModel,
    before: Option<&'a PageModel>,
    cursor: &'a Cursor,
    current: HashMap<NodeId, Entry<'a>>,
    old: HashMap<NodeId, Entry<'a>>,
    folded_moves: HashMap<usize, (NodeId, NodeId)>,
    skipped: HashSet<usize>,
    moves: HashMap<NodeId, Vec<usize>>,
    refs: &'a mut RefBook,
    order: HashMap<NodeId, usize>,
    old_order: HashMap<NodeId, usize>,
}

impl<'a> RecordContext<'a> {
    pub(super) fn new(
        delta: &Delta<'a>,
        changes: &ChangeSet,
        cursor: &'a Cursor,
        refs: &'a mut RefBook,
    ) -> Self {
        let model = &delta.look.model;
        let before = delta
            .before
            .filter(|before| before.version == changes.from && before.tab == model.tab);
        let old = before.map(index).unwrap_or_default();
        let (folded_moves, skipped) = fold_pairs(&changes.records, &old);
        let mut moves = HashMap::<NodeId, Vec<usize>>::new();
        for (position, record) in changes.records.iter().enumerate() {
            if let Change::Moved { parent, .. } = record {
                moves.entry(*parent).or_default().push(position);
            } else if let Some((_, parent)) = folded_moves.get(&position) {
                moves.entry(*parent).or_default().push(position);
            }
        }
        refs.select_tab(&model.tab);
        let positions = |model: &PageModel| {
            document_order(model)
                .into_iter()
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect()
        };
        Self {
            model,
            before,
            cursor,
            current: index(model),
            old,
            folded_moves,
            skipped,
            moves,
            refs,
            order: positions(model),
            old_order: before.map(positions).unwrap_or_default(),
        }
    }

    pub(super) fn record_ids(&self, record: &Change) -> Option<(NodeId, Option<NodeId>)> {
        match record {
            Change::Added { parent, item, .. } => Some((item.id(), Some(*parent))),
            Change::Removed { id, .. } => Some((
                *id,
                self.old
                    .get(id)
                    .and_then(|entry| entry.parent)
                    .map(|block| block.id),
            )),
            Change::Moved { id, parent, .. } => Some((*id, Some(*parent))),
            Change::Text { id, .. }
            | Change::Value { id, .. }
            | Change::States { id, .. }
            | Change::Replaced { id, .. }
            | Change::BlockMeta { id, .. } => Some((*id, None)),
            Change::Title { .. } | Change::Url { .. } | Change::Meta { .. } => None,
        }
    }

    pub(super) fn cut_hint(&self, position: usize, record: &Change) -> Option<(usize, &str)> {
        if self.skipped.contains(&position) {
            return None;
        }
        let (id, parent) = self.record_ids(record)?;
        self.cursor
            .shown
            .cuts
            .iter()
            .enumerate()
            .find(|(_, region)| {
                let in_cut = |order: &HashMap<NodeId, usize>, id| match (
                    order.get(&region.first),
                    order.get(&region.last),
                    order.get(&id),
                ) {
                    (Some(first), Some(last), Some(index)) => first <= index && index <= last,
                    _ => false,
                };
                let order = if self.old_order.contains_key(&id) {
                    &self.old_order
                } else {
                    &self.order
                };
                in_cut(order, id) || parent.is_some_and(|parent| in_cut(order, parent))
            })
            .map(|(index, region)| (index, region.command.as_str()))
    }

    pub(super) fn unchanged_label(&self, record: &Change) -> bool {
        let Change::BlockMeta { id, label: new, .. } = record else {
            return false;
        };
        self.old
            .get(id)
            .and_then(|entry| entry.block)
            .is_some_and(|old| label(old) == new.as_deref().unwrap_or(""))
    }

    pub(super) fn kind(&self, position: usize, record: &Change) -> Kind {
        if self.folded_moves.contains_key(&position) {
            return Kind::Moved;
        }
        Kind::of(record)
    }

    pub(super) fn line(&mut self, position: usize, record: &Change) -> Option<Line> {
        if let Some(&(id, parent)) = self.folded_moves.get(&position) {
            return self.moved(position, id, parent);
        }
        if self.skipped.contains(&position) {
            return None;
        }
        let output = match record {
            Change::Added {
                item: Item::Block(block),
                ..
            } => return self.added_block(block),
            Change::Added { parent, item, .. } => {
                let prefix = in_block(
                    self.current.get(parent).and_then(|entry| entry.block),
                    self.model,
                );
                let rendered = self.item(item, false)?;
                (
                    format!("+ {prefix}{rendered}"),
                    vec![item.id()],
                    Kind::Added,
                )
            }
            Change::Removed { id, item } => {
                if let Item::Block(block) = item
                    && modal(block)
                {
                    (
                        format!("closed {}", block_name(block)),
                        vec![],
                        Kind::Removed,
                    )
                } else {
                    (
                        format!("- {}", self.item(item, true)?),
                        vec![*id],
                        Kind::Removed,
                    )
                }
            }
            Change::Text { id, old, new } => {
                let prefix = in_block(
                    self.current.get(id).and_then(|entry| entry.parent),
                    self.model,
                );
                (
                    format!("~ {prefix}{} -> {}", text(old), text(new)),
                    vec![*id],
                    Kind::Text,
                )
            }
            Change::Value { id, old, .. } => {
                let current = self.current.get(id)?.item?;
                let old = if (matches!(current, Item::Control(control) if secure(control))
                    || matches!(self.old.get(id).and_then(|entry| entry.item), Some(Item::Control(control)) if secure(control)))
                    && old.as_ref().is_some_and(|value| !value.is_empty())
                {
                    "••••"
                } else {
                    old.as_deref().unwrap_or("")
                };
                (
                    format!("~ {} was {}", self.item(current, true)?, text(old)),
                    vec![*id],
                    Kind::Changed,
                )
            }
            Change::States { id, .. } => {
                let current = self.current.get(id)?.item?;
                (
                    format!("~ {}", self.item(current, true)?),
                    vec![*id],
                    Kind::Changed,
                )
            }
            Change::Replaced { id, item } => {
                let mut line = format!("~ {}", self.item(item, true)?);
                if let Some(old) = self.old.get(id).and_then(|entry| entry.item)
                    && let Some(old) = self.item(old, true)
                {
                    line.push_str(" was ");
                    line.push_str(&old);
                }
                (line, vec![*id], Kind::Changed)
            }
            Change::BlockMeta {
                id,
                kind,
                label: new,
                ..
            } => {
                let mut line = format!(
                    "~ {} {}",
                    block_type(kind),
                    quoted_label(new.as_deref().unwrap_or(""))
                );
                if let Some(old) = self.old.get(id).and_then(|entry| entry.block) {
                    line.push_str(" was ");
                    line.push_str(&quoted_label(label(old)));
                }
                (line, vec![*id], Kind::Changed)
            }
            Change::Moved { id, parent, .. } => return self.moved(position, *id, *parent),
            Change::Title { old, new } => (
                format!("~ title {} -> {}", quoted_label(old), quoted_label(new)),
                vec![],
                Kind::Text,
            ),
            Change::Url { old, new } => (
                format!("~ -> {}", url_change(old, new)),
                vec![],
                Kind::Changed,
            ),
            Change::Meta {
                frames, truncated, ..
            } => {
                let lines: Vec<_> = [
                    self.before
                        .filter(|before| before.frames != *frames)
                        .and_then(|_| frames_line(frames)),
                    self.before
                        .filter(|before| before.truncated != *truncated)
                        .and_then(|_| truncated.as_ref().and_then(truncation_line)),
                ]
                .into_iter()
                .flatten()
                .collect();
                return (!lines.is_empty())
                    .then(|| Line::change(lines.join("\n"), vec![], 1, Kind::Changed));
            }
        };
        Some(Line::change(output.0, output.1, 1, output.2))
    }

    fn item(&mut self, item: &Item, quote_text: bool) -> Option<String> {
        self.limited_item(item, quote_text, 80)
    }

    fn limited_item(&mut self, item: &Item, quote_text: bool, limit: usize) -> Option<String> {
        let mut numbers = self.refs.numbering();
        let text = item_text(item, quote_text, limit, &mut numbers, &self.model.url);
        numbers.finish();
        text
    }

    fn moved(&mut self, position: usize, id: NodeId, parent: NodeId) -> Option<Line> {
        let parent = self.current.get(&parent)?.block?;
        let positions = self.moves.get(&parent.id)?;
        let count = positions.len();
        if count > 1 {
            if position != positions[0] {
                return None;
            }
            let items: Vec<_> = parent
                .items
                .iter()
                .filter(|item| !matches!(item, Item::Break { .. }))
                .collect();
            let first = items
                .iter()
                .take(3)
                .filter_map(|item| self.limited_item(item, true, 40))
                .collect::<Vec<_>>();
            let ids = items.iter().take(3).map(|item| item.id()).collect();
            Some(Line::change(
                format!(
                    "~ {} reordered: {count} of {} items moved; now first: {}",
                    block_name(parent),
                    items.len(),
                    first.join(", ")
                ),
                ids,
                count,
                Kind::Moved,
            ))
        } else {
            let item = self.current.get(&id)?.item?;
            Some(Line::change(
                format!(
                    "~ moved {} to {}",
                    self.item(item, true)?,
                    quoted_label(label(parent))
                ),
                vec![id],
                1,
                Kind::Moved,
            ))
        }
    }
}

fn in_block(block: Option<&Block>, model: &PageModel) -> String {
    block
        .filter(|block| block.id != model.body.id && block.id != model.dialogs.id)
        .and_then(|block| block.label.as_deref())
        .map(|label| format!("in {}: ", quoted_label(label)))
        .unwrap_or_default()
}

fn url_change(old: &str, new: &str) -> String {
    let old_document = old.split_once('#').map_or(old, |(document, _)| document);
    if let Some((document, fragment)) = new.split_once('#')
        && document == old_document
    {
        return short_address(old, &format!("#{fragment}")).text;
    }
    short_address(old, &redact_url(new)).text
}

pub(super) fn opens_modal(record: &Change) -> bool {
    matches!(record, Change::Added { item: Item::Block(block), .. } if modal(block))
}
