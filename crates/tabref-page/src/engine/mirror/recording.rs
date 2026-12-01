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
    contract::{Block, ChangeSet, Event, Item, PageModel},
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
        if !replayed {
            missed.push("change replay".into());
        }
        append(
            path,
            &json!({
                "tab": mirror.tab, "version": mirror.version, "missed": missed,
                "extra": difference(&have, &want), "shadow_gaps": gaps,
            }),
        )
    }
}

fn signatures(model: &PageModel) -> BTreeMap<String, usize> {
    fn visit(block: &Block, counts: &mut BTreeMap<String, usize>) {
        for item in &block.items {
            match item {
                Item::Text { text, .. } => {
                    for token in text.split_whitespace() {
                        *counts.entry(format!("text:{token}")).or_default() += 1;
                    }
                }
                Item::Control(control) => {
                    *counts
                        .entry(format!(
                            "{}:{}:{:?}",
                            control.role, control.name, control.value
                        ))
                        .or_default() += 1;
                }
                Item::Block(block) => visit(block, counts),
                Item::Break { .. } => {}
            }
        }
    }
    let mut counts = BTreeMap::new();
    visit(&model.body, &mut counts);
    visit(&model.dialogs, &mut counts);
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
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(&encoded)?;
    Ok(())
}
