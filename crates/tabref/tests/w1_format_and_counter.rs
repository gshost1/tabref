#![allow(clippy::unwrap_used)]

use std::fs;
use std::process::Command;
use std::sync::Barrier;

use tabref_core::RefStore;

#[path = "../src/view/v03/counter.rs"]
mod counter;

#[test]
fn format_02_is_default_and_global() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_tabref"))
            .args(args)
            .output()
            .unwrap()
    };
    let default = run(&["skill"]);
    assert!(default.status.success());
    for args in [["--format", "0.2", "skill"], ["skill", "--format", "0.2"]] {
        let explicit = run(&args);
        assert!(explicit.status.success());
        assert_eq!(explicit.stdout, default.stdout);
        assert_eq!(explicit.stderr, default.stderr);
    }
    for value in ["0.3", "junk", "-wrong"] {
        let refused = run(&["skill", "--format", value]);
        assert_eq!(refused.status.code(), Some(2));
        assert!(refused.stdout.is_empty());
        assert_eq!(refused.stderr, b"error usage: --format takes 0.2\n");
    }
}

#[test]
fn ref_counter_serializes_two_independent_writers_and_never_decreases() {
    let dir = std::env::temp_dir().join(tabref_core::new_snapshot_id());
    let ready = Barrier::new(2);
    let mut given = std::thread::scope(|scope| {
        let write = || {
            let store = RefStore::new(&dir);
            ready.wait();
            counter::allocate(&store, |next| {
                let given = *next;
                std::thread::sleep(std::time::Duration::from_millis(25));
                *next += 1;
                given
            })
            .unwrap()
        };
        let first = scope.spawn(write);
        let second = scope.spawn(write);
        [first.join().unwrap(), second.join().unwrap()]
    });
    given.sort_unstable();
    assert_eq!(given, [1, 2]);
    let store = RefStore::new(&dir);
    counter::allocate(&store, |next| *next = 1).unwrap();
    assert_eq!(counter::next_number(&store), 3);
    fs::remove_dir_all(dir).unwrap();
}
