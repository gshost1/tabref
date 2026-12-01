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
    contract::{Block, BlockKind, ChangeSet, Event, Item, PageModel, STATE_ORDER},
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

    pub fn verify(
        &self,
        mirror: &PageModel,
        legacy: &PageModel,
        gaps: u32,
        replayed: bool,
    ) -> Result<(), AppError> {
        let Some(path) = &self.verify else {
            return Ok(());
        };
        let have = signatures(mirror);
        let want = signatures(legacy);
        let mut missed = difference(&want, &have);
        let mut extra = difference(&have, &want);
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
        for entry in &mut extra {
            *entry = format!("stale: {entry}");
        }
        missed.extend(extra.iter().cloned());
        if !replayed {
            missed.push("change replay".into());
        }
        append(
            path,
            &json!({
                "tab": mirror.tab, "version": mirror.version, "missed": missed,
                "extra": extra, "shadow_gaps": gaps,
            }),
        )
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
    for i in 0..want.len().max(have.len()) {
        if want.get(i) == have.get(i) {
            continue;
        }
        if let Some(value) = want.get(i) {
            missed.push(format!("{field}[{i}]:{value}"));
        }
        if let Some(value) = have.get(i) {
            extra.push(format!("{field}[{i}]:{value}"));
        }
    }
}

fn signatures(model: &PageModel) -> BTreeMap<String, usize> {
    fn visit(block: &Block, ancestors: &mut Vec<BlockKind>, counts: &mut BTreeMap<String, usize>) {
        ancestors.push(match block.kind {
            BlockKind::AlertDialog => BlockKind::Dialog,
            _ => block.kind.clone(),
        });
        let path = format!("{ancestors:?}");
        *counts.entry(format!("{path}:block")).or_default() += 1;
        for item in &block.items {
            match item {
                Item::Text { text, .. } => {
                    for token in text.split_whitespace() {
                        *counts.entry(format!("{path}:text:{token}")).or_default() += 1;
                    }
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
                    *counts
                        .entry(format!(
                            "{path}:{}:{:?}:{:?}:{states:?}:{:?}",
                            control.role, control.name, control.value, control.href
                        ))
                        .or_default() += 1;
                }
                Item::Block(block) => visit(block, ancestors, counts),
                Item::Break { .. } => {}
            }
        }
        ancestors.pop();
    }
    let mut counts = BTreeMap::new();
    visit(&model.body, &mut vec![], &mut counts);
    visit(&model.dialogs, &mut vec![], &mut counts);
    counts
}

fn difference(a: &BTreeMap<String, usize>, b: &BTreeMap<String, usize>) -> Vec<String> {
    a.iter()
        .flat_map(|(key, count)| {
            std::iter::repeat_n(key.clone(), count.saturating_sub(*b.get(key).unwrap_or(&0)))
        })
        .collect()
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
