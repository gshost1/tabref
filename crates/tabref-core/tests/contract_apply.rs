#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "contract_apply/coverage.rs"]
mod coverage;
#[path = "contract_apply/files.rs"]
mod files;

use std::path::{Path, PathBuf};

use files::{Recording, RejectCheck, RejectExpectation, directories};
use tabref_core::contract::{
    ApplyError, ApplyErrorReason, Change, ChangeSet, PageModel, apply, check_order,
};

const RECORD_MUTATION_LIMIT: usize = 300;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tabref-page/tests/conformance")
}

#[test]
fn recorded_streams_replay_in_unique_order() {
    let streams = fixtures().join("streams");
    let mut checked = 0;
    let mut order_failures = Vec::new();
    for directory in directories(&streams) {
        let recording = Recording::read(&directory, false);
        for (path, set) in &recording.sets {
            let from = recording.model(set.from, path);
            let to = recording.model(set.to, path);
            check_set(path, from, to, set, &mut order_failures);
            checked += 1;
        }
    }
    println!("{checked} sets checked");
    assert!(order_failures.is_empty(), "{}", order_failures.join("\n"));
}

fn check_set(
    path: &Path,
    from: &PageModel,
    to: &PageModel,
    set: &ChangeSet,
    order_failures: &mut Vec<String>,
) {
    let result = apply(from, set);
    let special = if set.navigated {
        assert!(
            set.records.is_empty(),
            "{}: navigated set contains records",
            path.display()
        );
        Some(ApplyErrorReason::Navigated)
    } else if set.overflow {
        Some(ApplyErrorReason::Overflow)
    } else {
        None
    };
    if let Some(reason) = special {
        assert_eq!(
            result,
            Err(ApplyError {
                index: None,
                reason
            }),
            "{}",
            path.display()
        );
        return;
    }

    let applied = result.unwrap_or_else(|error| panic!("{}: apply: {error}", path.display()));
    assert_eq!(
        &applied,
        to,
        "{}: replay differs from target model",
        path.display()
    );
    if let Err(error) = check_order(from, to, set) {
        order_failures.push(format!("{}: check_order: {error}", path.display()));
    }
    if set.records.len() > RECORD_MUTATION_LIMIT {
        println!(
            "{}: skipping swap and drop checks for {} records (limit {RECORD_MUTATION_LIMIT})",
            path.display(),
            set.records.len()
        );
    } else {
        check_adjacent_swaps(path, from, to, set, order_failures);
        check_dropped_records(path, from, to, set);
    }
}

fn check_adjacent_swaps(
    path: &Path,
    from: &PageModel,
    to: &PageModel,
    set: &ChangeSet,
    order_failures: &mut Vec<String>,
) {
    for (index, pair) in set.records.windows(2).enumerate() {
        let mut swapped = set.clone();
        swapped.records.swap(index, index + 1);
        let result = check_order(from, to, &swapped);
        let rejected = matches!(
            result,
            Err(ApplyError { index: Some(earlier), reason: ApplyErrorReason::OutOfOrder(_) })
                if earlier == index
        ) || matches!(
            result,
            Err(ApplyError {
                reason: ApplyErrorReason::MetaNotLast | ApplyErrorReason::TitleOrUrlNotFirst,
                ..
            })
        );
        if !rejected {
            order_failures.push(format!(
                "{}: swap at {index} of {pair:?}: expected OutOfOrder at {index} or a placement error, got {result:?}",
                path.display()
            ));
        }
    }
}

fn check_dropped_records(path: &Path, from: &PageModel, to: &PageModel, set: &ChangeSet) {
    for (index, record) in set.records.iter().enumerate() {
        if matches!(record, Change::Meta { .. }) {
            continue;
        }
        let mut dropped = set.clone();
        dropped.records.remove(index);
        assert!(
            !matches!(apply(from, &dropped), Ok(ref applied) if applied == to),
            "{}: replay still reached the target without record {index}: {record:?}",
            path.display()
        );
    }
}

#[test]
fn recorded_rejections_have_exact_errors() {
    let rejects = fixtures().join("rejects");
    let mut checked = 0;
    for directory in directories(&rejects) {
        let recording = Recording::read(&directory, true);
        assert_eq!(
            recording.sets.len(),
            1,
            "{}: expected one changes file",
            directory.display()
        );
        let (path, set) = &recording.sets[0];
        let RejectExpectation {
            check,
            index,
            reason,
            from_model,
        } = recording.expectation(&directory);
        let from = recording.model(from_model.unwrap_or(set.from), path);
        let expected = Some(ApplyError {
            index: *index,
            reason: reason.clone(),
        });
        if matches!(check, RejectCheck::Apply | RejectCheck::Both) {
            assert_eq!(
                apply(from, set).err(),
                expected,
                "{}: apply",
                path.display()
            );
        }
        if matches!(check, RejectCheck::CheckOrder | RejectCheck::Both) {
            let to = recording.model(set.to, path);
            if matches!(check, RejectCheck::CheckOrder) {
                assert_eq!(
                    apply(from, set).as_ref(),
                    Ok(to),
                    "{}: ordering reject must replay to the target model",
                    path.display()
                );
            }
            assert_eq!(
                check_order(from, to, set).err(),
                expected,
                "{}: check_order",
                path.display()
            );
        }
        checked += 1;
    }
    println!("{checked} rejection fixtures checked");
}
