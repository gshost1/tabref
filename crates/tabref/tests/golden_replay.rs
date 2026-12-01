#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tabref_core::contract::{Hit, NodeId, PageModel};

#[path = "../src/view/v03/mod.rs"]
mod v03;

use v03::{RefBook, ViewOptions, find_json, render_find, render_main, render_view, view_json};

#[derive(Deserialize)]
struct Replay {
    command: String,
    session: Session,
    model: Option<PageModel>,
    hits: Option<Vec<Hit>>,
    options: Options,
}

#[derive(Deserialize)]
struct Session {
    next: u32,
    refs: HashMap<String, HashMap<u64, u32>>,
    #[serde(default)]
    tab: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Options {
    text: String,
    page_url: String,
    json: bool,
    root: Option<NodeId>,
    #[serde(flatten)]
    view: ViewOptions,
}

impl Replay {
    fn book(&self) -> RefBook {
        let tab = self
            .model
            .as_ref()
            .map_or(self.session.tab.as_str(), |model| model.tab.as_str());
        let refs = self
            .session
            .refs
            .iter()
            .map(|(tab, refs)| {
                (
                    tab.clone(),
                    refs.iter()
                        .map(|(&id, &number)| (NodeId(id), number))
                        .collect(),
                )
            })
            .collect();
        RefBook::memory(tab, self.session.next, refs)
    }

    fn render(&self) -> String {
        let mut refs = self.book();
        match self.command.as_str() {
            "see --find" if self.options.json => {
                let reply = find_json(
                    &self.command,
                    &self.options.text,
                    self.hits.as_deref().unwrap(),
                    &self.options.page_url,
                    &mut refs,
                );
                format!("{}\n", serde_json::to_string(&reply).unwrap())
            }
            "see --find" => render_find(
                &self.options.text,
                self.hits.as_deref().unwrap(),
                &self.options.page_url,
                &mut refs,
            ),
            "open" | "see" | "see --rows" => {
                let model = self.model.as_ref().unwrap();
                let rendered = render_view(model, self.options.root, &self.options.view, &mut refs);
                if self.options.json {
                    let reply = view_json(&self.command, model, &rendered, &refs);
                    format!("{}\n", serde_json::to_string(&reply).unwrap())
                } else {
                    rendered.text
                }
            }
            "see --text" => {
                render_main(
                    self.model.as_ref().unwrap(),
                    None,
                    &self.options.view,
                    &mut refs,
                )
                .text
            }
            command => {
                let reference = command.strip_prefix("see ").expect("known replay command");
                let model = self.model.as_ref().unwrap();
                let root = refs.resolve(&model.tab, reference).expect("mapped root");
                render_view(model, Some(root), &self.options.view, &mut refs).text
            }
        }
    }
}

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/0.3")
}

fn load(path: &Path) -> Replay {
    let json = fs::read(path).unwrap();
    serde_json::from_slice(&json).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn replay_golden_pairs() {
    let mut entries: Vec<_> = fs::read_dir(directory())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    let mut failures = Vec::new();
    let mut pairs = 0;
    for path in entries {
        match path.extension().and_then(|extension| extension.to_str()) {
            Some("json") => {}
            Some("txt") => {
                assert!(
                    path.with_extension("json").is_file(),
                    "missing replay for {}",
                    path.display()
                );
                continue;
            }
            _ => continue,
        }
        pairs += 1;
        let expected_path = path.with_extension("txt");
        let expected = fs::read_to_string(&expected_path).unwrap();
        let actual = load(&path).render();
        if actual != expected {
            failures.push(diff(&expected_path, &expected, &actual));
        }
    }
    assert!(pairs >= 25, "expected at least 25 goldens, found {pairs}");
    assert!(
        failures.is_empty(),
        "{} of {pairs} goldens differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    println!("{pairs} golden pairs matched");
}

fn diff(path: &Path, expected: &str, actual: &str) -> String {
    let old: Vec<_> = expected.split_inclusive('\n').collect();
    let new: Vec<_> = actual.split_inclusive('\n').collect();
    let mut common = vec![vec![0; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] = if old[i] == new[j] {
                1 + common[i + 1][j + 1]
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let mut result = format!(
        "--- {}\n+++ rendered stdout\n@@ -{},{} +{},{} @@\n",
        path.display(),
        usize::from(!old.is_empty()),
        old.len(),
        usize::from(!new.is_empty()),
        new.len()
    );
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        let (prefix, line) = if i < old.len() && j < new.len() && old[i] == new[j] {
            i += 1;
            j += 1;
            (' ', old[i - 1])
        } else if i < old.len() && (j == new.len() || common[i + 1][j] >= common[i][j + 1]) {
            i += 1;
            ('-', old[i - 1])
        } else {
            j += 1;
            ('+', new[j - 1])
        };
        let _ = write!(result, "{prefix}{line}");
        if !line.ends_with('\n') {
            result.push_str("\n\\ No newline at end of file\n");
        }
    }
    result
}

#[test]
fn view_json_replaces_node_ids_and_annotates_printed_controls_only() {
    let replay = load(&directory().join("root-control.json"));
    let mut book = replay.book();
    let model = replay.model.unwrap();
    let root = book.resolve(&model.tab, "e3").unwrap();
    let rendering = render_view(&model, Some(root), &replay.options.view, &mut book);
    assert_eq!(rendering.printed, [root]);
    let json = serde_json::to_value(view_json("see", &model, &rendering, &book)).unwrap();
    assert_eq!(json["version"], "0.3");
    assert_eq!(json["text"], rendering.text.trim_end_matches('\n'));
    let mut view = json["data"]["view"].clone();
    assert!(view["body"]["items"][0]["control"].get("ref").is_none());
    let printed = view["body"]["items"][1]["control"].as_object_mut().unwrap();
    assert_eq!(printed.remove("ref").unwrap(), "e3");
    assert!(view["body"]["items"][0]["control"].get("id").is_none());
    assert!(view["body"].get("id").is_none());
    for entry in view["ref_order"].as_array_mut().unwrap() {
        assert!(entry.get("id").is_none());
        entry.as_object_mut().unwrap().remove("ref");
    }
    let mut expected = serde_json::to_value(model).unwrap();
    remove_fixture_ids(&mut expected);
    assert_eq!(view, expected);
}

#[test]
fn oversized_line_counts_page_characters_without_splitting_escapes() {
    let replay = load(&directory().join("paragraph-page-character-cap.json"));
    let mut book = replay.book();
    let mut model = replay.model.unwrap();
    let text = format!("{}[[[[", "a".repeat(11_996));
    if let tabref_core::contract::Item::Text { text: body, .. } = &mut model.body.items[0] {
        *body = text;
    } else {
        panic!("expected a paragraph");
    }
    let rendered = render_view(
        &model,
        None,
        &ViewOptions {
            full: true,
            ..ViewOptions::default()
        },
        &mut book,
    );
    let line = rendered.text.lines().nth(1).unwrap();
    assert_eq!(line, format!("{}\\[\\[…", "a".repeat(11_996)));
    assert!(rendered.text.contains("cut: 1 line;"));
}

#[test]
fn find_json_annotates_controls_and_expanders_only_in_the_printed_rows() {
    let replay = load(&directory().join("find-over-limit.json"));
    let mut book = replay.book();
    let hits = replay.hits.unwrap();
    let json = serde_json::to_value(find_json(
        &replay.command,
        &replay.options.text,
        &hits,
        &replay.options.page_url,
        &mut book,
    ))
    .unwrap();
    let mut data = json["data"]["hits"].clone();
    assert_eq!(json["version"], "0.3");
    assert_eq!(json["command"], "see --find");
    assert_eq!(
        data[0]["control"]
            .as_object_mut()
            .unwrap()
            .remove("ref")
            .unwrap(),
        "e1"
    );
    assert_eq!(
        data[0]["expander"]
            .as_object_mut()
            .unwrap()
            .remove("ref")
            .unwrap(),
        "e2"
    );
    assert!(
        book.number(book.tab(), hits[20].control.as_ref().unwrap().id)
            .is_none()
    );
    let mut expected = serde_json::to_value(hits).unwrap();
    remove_fixture_ids(&mut expected);
    assert_eq!(data, expected);
}

fn remove_fixture_ids(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(fields) => {
            fields.remove("id");
            for field in fields.values_mut() {
                remove_fixture_ids(field);
            }
        }
        serde_json::Value::Array(values) => {
            for item in values {
                remove_fixture_ids(item);
            }
        }
        _ => {}
    }
}
