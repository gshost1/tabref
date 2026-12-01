use std::collections::BTreeMap;
use std::fs::{DirEntry, File, read_dir};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tabref_core::contract::{ApplyErrorReason, ChangeSet, Event, PageModel};

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectCheck {
    Apply,
    CheckOrder,
    Both,
}

#[derive(Deserialize, Serialize)]
pub struct RejectExpectation {
    pub check: RejectCheck,
    pub index: Option<usize>,
    pub reason: ApplyErrorReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_model: Option<u64>,
}

impl RejectExpectation {
    fn validate(&self, path: &Path) {
        assert!(
            self.from_model.is_none()
                || matches!(self.reason, ApplyErrorReason::VersionMismatch { .. }),
            "{}: from_model is only allowed for VersionMismatch",
            path.display()
        );
    }
}

#[test]
#[should_panic(expected = "from_model is only allowed for VersionMismatch")]
fn rejects_from_model_for_other_reasons() {
    let expectation = RejectExpectation {
        check: RejectCheck::Apply,
        index: None,
        reason: ApplyErrorReason::Overflow,
        from_model: Some(1),
    };
    expectation.validate(Path::new("expect.json"));
}

#[derive(Default)]
pub struct Recording {
    models: BTreeMap<u64, PageModel>,
    pub sets: Vec<(PathBuf, ChangeSet)>,
    expect: Option<RejectExpectation>,
}

impl Recording {
    pub fn read(directory: &Path, rejection: bool) -> Self {
        let mut recording = Self::default();
        for entry in entries(directory) {
            let path = entry.path();
            assert!(
                entry_type(&entry).is_file(),
                "{}: expected fixture file",
                path.display()
            );
            match fixture_name(&path, rejection) {
                Fixture::Model(version) => {
                    let model: PageModel = read(&path);
                    assert_eq!(
                        model.version,
                        version,
                        "{}: version disagrees with file name",
                        path.display()
                    );
                    let existing = recording.models.insert(version, model);
                    assert!(
                        existing.is_none(),
                        "{}: duplicate model version {version}",
                        path.display()
                    );
                }
                Fixture::Changes(from, to) => {
                    let set: ChangeSet = read(&path);
                    assert_eq!(
                        (set.from, set.to),
                        (from, to),
                        "{}: versions disagree with file name",
                        path.display()
                    );
                    recording.sets.push((path, set));
                }
                Fixture::Events => events(&path),
                Fixture::Expect => {
                    let expectation: RejectExpectation = read(&path);
                    expectation.validate(&path);
                    recording.expect = Some(expectation);
                }
            }
        }
        assert!(
            !recording.sets.is_empty(),
            "{}: no changes files",
            directory.display()
        );
        recording
    }

    pub fn model(&self, version: u64, changes_path: &Path) -> &PageModel {
        self.models
            .get(&version)
            .unwrap_or_else(|| panic!("{}: missing model-{version}.json", changes_path.display()))
    }

    pub fn expectation(&self, directory: &Path) -> &RejectExpectation {
        self.expect
            .as_ref()
            .unwrap_or_else(|| panic!("{}: missing expect.json", directory.display()))
    }
}

pub fn directories(root: &Path) -> Vec<PathBuf> {
    let directories: Vec<_> = entries(root)
        .into_iter()
        .map(|entry| {
            let path = entry.path();
            assert!(
                entry_type(&entry).is_dir(),
                "{}: expected fixture directory",
                path.display()
            );
            path
        })
        .collect();
    assert!(
        !directories.is_empty(),
        "{}: no fixture directories",
        root.display()
    );
    directories
}

fn entries(root: &Path) -> Vec<DirEntry> {
    let mut entries: Vec<_> = checked(root, read_dir(root))
        .map(|entry| checked(root, entry))
        .collect();
    entries.sort_unstable_by_key(DirEntry::file_name);
    entries
}

fn entry_type(entry: &DirEntry) -> std::fs::FileType {
    checked(&entry.path(), entry.file_type())
}

enum Fixture {
    Model(u64),
    Changes(u64, u64),
    Events,
    Expect,
}

fn fixture_name(path: &Path, rejection: bool) -> Fixture {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name == "events.jsonl" && !rejection {
        return Fixture::Events;
    }
    if name == "expect.json" && rejection {
        return Fixture::Expect;
    }
    if let Some(stem) = name.strip_suffix(".json") {
        if let Some(version) = stem.strip_prefix("model-").and_then(version) {
            return Fixture::Model(version);
        }
        if let Some((from, to)) = stem
            .strip_prefix("changes-")
            .and_then(|range| range.split_once('-'))
            && let (Some(from), Some(to)) = (version(from), version(to))
        {
            return Fixture::Changes(from, to);
        }
    }
    panic!("{}: invalid fixture file name", path.display());
}

fn version(number: &str) -> Option<u64> {
    if number.bytes().all(|byte| byte.is_ascii_digit()) {
        number.parse().ok()
    } else {
        None
    }
}

fn read<T: DeserializeOwned + Serialize>(path: &Path) -> T {
    let file = checked(path, File::open(path));
    let label = path.display().to_string();
    let value = checked(path, serde_json::from_reader(BufReader::new(file)));
    round_trip(&label, value)
}

fn events(path: &Path) {
    let file = checked(path, File::open(path));
    for (index, line) in BufReader::new(file).lines().enumerate() {
        let label = format!("{}:{}", path.display(), index + 1);
        let line = line.unwrap_or_else(|error| panic!("{label}: {error}"));
        let value = serde_json::from_str(&line).unwrap_or_else(|error| panic!("{label}: {error}"));
        round_trip::<Event>(&label, value);
    }
}

fn round_trip<T: DeserializeOwned + Serialize>(label: &str, original: Value) -> T {
    let decoded: T =
        serde_json::from_value(original.clone()).unwrap_or_else(|error| panic!("{label}: {error}"));
    let encoded = serde_json::to_value(&decoded).unwrap_or_else(|error| panic!("{label}: {error}"));
    assert_eq!(encoded, original, "{label}: serde round trip changed JSON");
    decoded
}

fn checked<T, E: std::fmt::Display>(path: &Path, result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}
