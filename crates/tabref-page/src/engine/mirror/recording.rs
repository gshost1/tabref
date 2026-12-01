use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use serde::Serialize;
use serde_json::json;
use tabref_core::{
    AppError,
    contract::{Block, BlockKind, ChangeSet, Event, Item, PageModel, STATE_ORDER, TabId},
};

pub(super) struct Recording {
    directory: Option<PathBuf>,
    verify: Option<PathBuf>,
}

impl Recording {
    pub fn from_env() -> Self {
        Self {
            directory: std::env::var_os("TABREF_ENGINE_RECORD").map(PathBuf::from),
            verify: std::env::var_os("TABREF_MIRROR_VERIFY").map(PathBuf::from),
        }
    }

    pub fn model(&self, model: &PageModel, changes: Option<&ChangeSet>) -> Result<(), AppError> {
        let Some(dir) = &self.directory else {
            return Ok(());
        };
        fs::create_dir_all(dir)?;
        write_json(&dir.join(format!("model-{}.json", model.version)), model)?;
        if let Some(changes) = changes {
            write_json(
                &dir.join(format!("changes-{}-{}.json", changes.from, changes.to)),
                changes,
            )?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("events.jsonl"))?;
        Ok(())
    }

    pub fn events(&self, events: &[Event]) -> Result<(), AppError> {
        if let Some(dir) = &self.directory {
            for event in events {
                append(&dir.join("events.jsonl"), event)?;
            }
        }
        Ok(())
    }

    pub fn verifying(&self) -> bool {
        self.verify.is_some()
    }

    pub fn verify_unavailable(
        &self,
        tab: &TabId,
        version: u64,
        unchecked: u32,
    ) -> Result<(), AppError> {
        if let Some(path) = &self.verify {
            append(
                path,
                &json!({
                    "tab": tab, "version": version,
                    "missed": ["legacy outline unavailable"], "extra": [], "shadow_gaps": 0,
                    "unchecked": unchecked,
                }),
            )?;
        }
        Ok(())
    }

    pub fn verify(
        &self,
        tab: &TabId,
        version: u64,
        (gaps, unchecked): (u32, u32),
        ((missed, extra), caught_up): ((Vec<String>, Vec<String>), bool),
    ) -> Result<(), AppError> {
        let Some(path) = &self.verify else {
            return Ok(());
        };
        append(
            path,
            &json!({
                "tab": tab, "version": version, "missed": missed, "extra": extra,
                "shadow_gaps": gaps, "unchecked": unchecked, "caught_up": caught_up,
            }),
        )
    }

    pub fn compare(mirror: &PageModel, legacy: &PageModel) -> (Vec<String>, Vec<String>) {
        let (mut missed, mut extra) = (Vec::new(), Vec::new());
        compare_outline(&legacy.body, &mirror.body, "body", &mut missed, &mut extra);
        compare_outline(
            &legacy.dialogs,
            &mirror.dialogs,
            "dialogs",
            &mut missed,
            &mut extra,
        );
        compare_order(
            "ref_order",
            refs(legacy),
            refs(mirror),
            &mut missed,
            &mut extra,
        );
        compare_order(
            "rows_below",
            rows(legacy),
            rows(mirror),
            &mut missed,
            &mut extra,
        );
        (missed, extra)
    }
}

fn refs(model: &PageModel) -> Vec<String> {
    model
        .ref_order
        .iter()
        .map(|node| format!("{}:{:?}", node.role, node.name))
        .collect()
}

fn rows(model: &PageModel) -> Vec<String> {
    fn visit(block: &Block, counts: &mut Vec<String>) {
        if let Some(count) = block.rows_below {
            counts.push(format!("{:?}:{count}", block.kind));
        }
        for item in &block.items {
            if let Item::Block(child) = item {
                visit(child, counts);
            }
        }
    }
    let mut counts = vec![];
    visit(&model.body, &mut counts);
    visit(&model.dialogs, &mut counts);
    counts
}

fn compare_order(
    field: &str,
    want: Vec<String>,
    have: Vec<String>,
    missed: &mut Vec<String>,
    extra: &mut Vec<String>,
) {
    compare_entries(
        |i| format!("{field}[{i}]"),
        &want.into_iter().enumerate().collect(),
        &have.into_iter().enumerate().collect(),
        missed,
        extra,
    );
}

fn compare_outline(
    want: &Block,
    have: &Block,
    root: &str,
    missed: &mut Vec<String>,
    extra: &mut Vec<String>,
) {
    fn visit(
        block: &Block,
        path: &mut Vec<usize>,
        entries: &mut BTreeMap<Vec<usize>, String>,
        preformatted: bool,
    ) {
        let kind = match &block.kind {
            BlockKind::AlertDialog => &BlockKind::Dialog,
            kind => kind,
        };
        let preformatted = preformatted || *kind == BlockKind::Pre;
        entries.insert(path.clone(), format!("block:{kind:?}"));
        let items = block.items.iter().filter(|item| {
            preformatted || !matches!(item, Item::Text { text, .. } if text.trim().is_empty())
        });
        for (index, item) in items.enumerate() {
            path.push(index);
            let signature = match item {
                Item::Text { text, .. } => {
                    let text = if preformatted {
                        text.as_str()
                    } else {
                        text.trim()
                    };
                    Some(format!("text:{text:?}"))
                }
                Item::Control(control) => {
                    let mut states: Vec<_> = control.states.iter().map(String::as_str).collect();
                    states.sort_by_key(|state| {
                        (
                            STATE_ORDER
                                .iter()
                                .position(|&token| token == *state)
                                .unwrap_or(STATE_ORDER.len()),
                            *state,
                        )
                    });
                    Some(format!(
                        "{}:{:?}:{:?}:{states:?}:{:?}",
                        control.role, control.name, control.value, control.href
                    ))
                }
                Item::Block(block) => {
                    visit(block, path, entries, preformatted);
                    None
                }
                Item::Break { .. } => Some("break".to_owned()),
            };
            if let Some(signature) = signature {
                entries.insert(path.clone(), signature);
            }
            path.pop();
        }
    }

    let (mut expected, mut actual) = (BTreeMap::new(), BTreeMap::new());
    visit(want, &mut vec![], &mut expected, false);
    visit(have, &mut vec![], &mut actual, false);
    compare_entries(
        |path| format!("{root}{path:?}"),
        &expected,
        &actual,
        missed,
        extra,
    );
}

fn compare_entries<K: Ord>(
    describe: impl Fn(&K) -> String,
    expected: &BTreeMap<K, String>,
    actual: &BTreeMap<K, String>,
    missed: &mut Vec<String>,
    extra: &mut Vec<String>,
) {
    let mut displaced = BTreeMap::new();
    for (path, value) in expected {
        if actual.get(path) != Some(value) {
            missed.push(format!("{}:{value}", describe(path)));
            *displaced.entry(value).or_insert(0) += 1;
        }
    }
    for (path, value) in actual {
        if expected.get(path) == Some(value) {
            continue;
        }
        let entry = if let Some(count) = displaced.get_mut(value).filter(|count| **count > 0) {
            *count -= 1;
            format!("misplaced: {}:{value}", describe(path))
        } else {
            let entry = format!("stale: {}:{value}", describe(path));
            extra.push(entry.clone());
            entry
        };
        missed.push(entry);
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), AppError> {
    let mut writer = BufWriter::new(fs::File::create(path)?);
    serde_json::to_writer(&mut writer, value)?;
    writer.flush()?;
    Ok(())
}

fn append(path: &Path, value: &impl Serialize) -> Result<(), AppError> {
    let mut encoded = serde_json::to_vec(value)?;
    encoded.push(b'\n');
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&encoded)?;
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tabref_core::contract::NodeId;

    fn block(items: Vec<Item>) -> Block {
        Block {
            id: NodeId(0),
            kind: BlockKind::Paragraph,
            items,
            key: None,
            label: None,
            stable: None,
            rows_below: None,
        }
    }

    fn text(text: &str) -> Item {
        Item::Text {
            id: NodeId(0),
            text: text.into(),
        }
    }

    fn differences(want: Block, have: Block) -> (Vec<String>, Vec<String>) {
        let (mut missed, mut extra) = (Vec::new(), Vec::new());
        compare_outline(&want, &have, "body", &mut missed, &mut extra);
        (missed, extra)
    }

    #[test]
    fn detects_reordered_words() {
        let (missed, extra) =
            differences(block(vec![text("one two")]), block(vec![text("two one")]));
        assert_eq!(
            missed,
            [
                "body[0]:text:\"one two\"",
                "stale: body[0]:text:\"two one\""
            ]
        );
        assert_eq!(extra, ["stale: body[0]:text:\"two one\""]);
    }

    #[test]
    fn detects_reordered_items_without_stale_leftovers() {
        let (missed, extra) = differences(
            block(vec![text("one"), text("two")]),
            block(vec![text("two"), text("one")]),
        );
        assert_eq!(
            missed,
            [
                "body[0]:text:\"one\"",
                "body[1]:text:\"two\"",
                "misplaced: body[0]:text:\"two\"",
                "misplaced: body[1]:text:\"one\"",
            ]
        );
        assert!(extra.is_empty());
    }

    #[test]
    fn detects_moves_between_same_kind_siblings() {
        let (missed, extra) = differences(
            block(vec![
                Item::Block(block(vec![text("keep")])),
                Item::Block(block(vec![text("move")])),
            ]),
            block(vec![
                Item::Block(block(vec![text("keep"), text("move")])),
                Item::Block(block(vec![])),
            ]),
        );
        assert_eq!(
            missed,
            [
                "body[1, 0]:text:\"move\"",
                "misplaced: body[0, 1]:text:\"move\""
            ]
        );
        assert!(extra.is_empty());
    }

    #[test]
    fn detects_a_missing_or_stale_break() {
        let with_break = block(vec![text("one"), Item::Break { id: NodeId(1) }]);
        let without_break = block(vec![text("one")]);
        assert_eq!(
            differences(with_break.clone(), without_break.clone()),
            (vec!["body[1]:break".into()], vec![])
        );
        assert_eq!(
            differences(without_break, with_break),
            (
                vec!["stale: body[1]:break".into()],
                vec!["stale: body[1]:break".into()]
            )
        );
    }

    #[test]
    fn normalizes_text_edge_whitespace_only_outside_preformatted_blocks() {
        let mut want = block(vec![text(" one two ")]);
        let mut have = block(vec![text("one two")]);
        assert_eq!(differences(want.clone(), have.clone()), (vec![], vec![]));
        want.items.insert(0, text(" \n "));
        assert_eq!(differences(want.clone(), have.clone()), (vec![], vec![]));
        want.kind = BlockKind::Pre;
        have.kind = BlockKind::Pre;
        assert!(!differences(want, have).0.is_empty());
    }
}
