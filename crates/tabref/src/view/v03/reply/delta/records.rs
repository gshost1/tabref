use std::collections::{HashMap, HashSet};

use tabref_core::contract::{
    Block, Change, ChangeSet, HIDDEN_VALUE, Item, NodeId, PageModel, redact_url,
};

use super::super::super::RefBook;
use super::super::super::metadata::{frames_line, is_untitled, title_urls, truncation_line};
use super::super::super::tokens::short_address;
use super::super::Cursor;
use super::super::cursor::document_order;
use super::super::page_text::secure;
use super::{Delta, Kind, Line};

mod blocks;
mod format;
mod insert;
mod moves;

use format::{block_name, block_type, item_text, label, modal, quoted_label, text};
use moves::{MoveGroup, fold_pairs};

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
    title_urls: (&'a str, &'a str),
    before: Option<&'a PageModel>,
    cursor: &'a Cursor,
    current: HashMap<NodeId, Entry<'a>>,
    old: HashMap<NodeId, Entry<'a>>,
    folded_moves: HashMap<usize, (NodeId, NodeId)>,
    skipped: HashSet<usize>,
    moves: HashMap<NodeId, MoveGroup>,
    refs: &'a mut RefBook,
    order: HashMap<NodeId, usize>,
    old_order: HashMap<NodeId, usize>,
}

impl<'a> RecordContext<'a> {
    pub(super) fn new(
        delta: &Delta<'a>,
        changes: &'a ChangeSet,
        cursor: &'a Cursor,
        refs: &'a mut RefBook,
    ) -> Self {
        let model = &delta.look.model;
        let same_tab_before = delta.before.filter(|before| before.tab == model.tab);
        let before = same_tab_before.filter(|before| before.version == changes.from);
        let old = before.map(index).unwrap_or_default();
        let (folded_moves, skipped) = fold_pairs(&changes.records, &old);
        refs.select_tab(&model.tab);
        let positions = |model: &PageModel| {
            document_order(model)
                .into_iter()
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect()
        };
        let mut context = Self {
            model,
            title_urls: title_urls(&changes.records, &model.url),
            before,
            cursor,
            current: index(model),
            old,
            folded_moves,
            skipped,
            moves: HashMap::new(),
            refs,
            order: positions(model),
            old_order: same_tab_before.map(positions).unwrap_or_default(),
        };
        context.group_moves(&changes.records);
        context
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
        if let Some((id, parent)) = self.move_ids(position, record) {
            if self.moves.get(&parent).is_some_and(|group| group.visible) {
                return None;
            }
            return self.cut_for(id, Some(parent));
        }
        match record {
            Change::Added {
                parent,
                after,
                item,
            } => return self.insertion_cut(*parent, *after, item.id()),
            Change::Moved { id, parent, after } => {
                return self.insertion_cut(*parent, *after, *id);
            }
            _ => {}
        }
        let (id, parent) = self.record_ids(record)?;
        self.cut_for(id, parent)
    }

    fn cut_for(&self, id: NodeId, parent: Option<NodeId>) -> Option<(usize, &str)> {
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
                    return Some(Line::uncapped(
                        format!("closed {}", block_name(block)),
                        vec![],
                    ));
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
                    HIDDEN_VALUE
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
                format!(
                    "~ title {} -> {}",
                    title_label(old, self.title_urls.0),
                    title_label(new, self.title_urls.1)
                ),
                vec![],
                Kind::Text,
            ),
            Change::Url { old, new } => {
                return Some(Line::uncapped(
                    format!("~ -> {}", url_change(old, new)),
                    vec![],
                ));
            }
            Change::Meta { .. } => {
                let lines: Vec<_> = [
                    self.before
                        .is_none_or(|before| before.frames != self.model.frames)
                        .then(|| frames_line(&self.model.frames))
                        .flatten(),
                    self.model
                        .truncated
                        .as_ref()
                        .filter(|_| {
                            self.before
                                .is_none_or(|before| before.truncated != self.model.truncated)
                        })
                        .and_then(truncation_line),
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
}

fn in_block(block: Option<&Block>, model: &PageModel) -> String {
    block
        .filter(|block| block.id != model.body.id && block.id != model.dialogs.id)
        .and_then(|block| block.label.as_deref())
        .map(|label| format!("in {}: ", quoted_label(label)))
        .unwrap_or_default()
}

fn title_label(title: &str, url: &str) -> String {
    if is_untitled(title, url) {
        "(untitled)".into()
    } else {
        quoted_label(title)
    }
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
