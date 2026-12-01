#![allow(clippy::unwrap_used)]

use std::fs;
use std::process::Command;
use std::sync::Barrier;

use tabref_core::RefStore;

mod common;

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
    let accepted = run(&["skill", "--format", "0.3"]);
    assert!(accepted.status.success());
    assert_eq!(accepted.stdout, default.stdout);
    assert_eq!(accepted.stderr, default.stderr);
    for value in ["0.4", "junk", "-wrong"] {
        let refused = run(&["skill", "--format", value]);
        assert_eq!(refused.status.code(), Some(2));
        assert!(refused.stdout.is_empty());
        assert_eq!(refused.stderr, b"error usage: --format takes 0.2 or 0.3\n");
    }
}

/// Help and usage text as the base prints it on Linux: clap names the binary
/// after argv[0], so Windows prints `tabref.exe`; line ends are LF.
fn normalized(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .replace("\r\n", "\n")
        .replace("tabref.exe", "tabref")
}

#[test]
fn help_matches_the_02_base() {
    let expected = concat!(
        "Read and drive Chrome from the shell. Start in one call: `tabref skill && tabref open <url>`.\n",
        "\n",
        "`tabref skill` prints the short guide. `tabref open` prints the page with a ref (e4) on each control; actions take a ref or a name the page shows (\"Save\"). Commands talk to Chrome over the DevTools protocol.\n",
        "\n",
        "Usage: tabref [OPTIONS] <COMMAND>\n",
        "\n",
        "Commands:\n",
        "  open  Navigate the current tab and print a snapshot of the loaded page\n",
        "  see   Inspect the page, find text, or save a screenshot\n",
        "  do    Run one action or a batch of steps\n",
        "  js    Evaluate a JavaScript expression in the page and print its value\n",
        "  tabs  List, switch, or close tabs, or quit the browser\n",
        "\n",
        "Options:\n",
        "      --cdp <ENDPOINT>\n",
        "          DevTools endpoint: a port, http://127.0.0.1:PORT or the browser's ws:// URL\n",
        "          \n",
        "          [env: TABREF_CDP=]\n",
        "\n",
        "      --tab <TAB>\n",
        "          Tab to act in: its index in 'tabs' or its target id\n",
        "\n",
        "      --json\n",
        "          Print the JSON envelope {version, ok, command, data|error}\n",
        "\n",
        "      --timeout <MS>\n",
        "          Deadline for the whole command, in milliseconds (default 10000, and 120000 for a `do` batch)\n",
        "\n",
        "      --dialog <ANSWER>\n",
        "          How to answer the first confirm, prompt or leave-page dialog of the whole command, a `do` batch included: accept, dismiss, or accept=TEXT (for the first prompt). Alerts, and every other dialog, are accepted, as without it; so is a dialog that opens after a command ends, which the next command reports. Without the daemon (always on Windows) such a dialog blocks the page until it is answered in the browser\n",
        "\n",
        "  -h, --help\n",
        "          Print help (see a summary with '-h')\n",
        "\n",
        "  -V, --version\n",
        "          Print version\n",
        "\n",
        "Setup: tabref connect --user-chrome | tabref skill | tabref daemon status\n",
    );
    let output = Command::new(env!("CARGO_BIN_EXE_tabref"))
        .arg("--help")
        .env_remove("TABREF_CDP")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(normalized(&output.stdout), expected);
    for args in [["open", "-h"], ["open", "--help"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_tabref"))
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
        let help = normalized(&output.stdout);
        assert!(!help.contains("--format"));
        assert!(help.find("--dialog").unwrap() < help.find("--download-dir").unwrap());
    }
    for (args, usage) in [
        (&["--forma"][..], "Usage: tabref [OPTIONS] <COMMAND>"),
        (
            &["see", "--forma"][..],
            "  tip: a similar argument exists: '--from'\n\nUsage: tabref see [OPTIONS] [T]",
        ),
        (
            &["--format=0.2", "see", "--forma"][..],
            "  tip: a similar argument exists: '--from'\n\nUsage: tabref see [OPTIONS] [T]",
        ),
        (
            &["open", "--forma"][..],
            "  tip: to pass '--forma' as a value, use '-- --forma'\n\nUsage: tabref open [OPTIONS] <URL>",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_tabref"))
            .args(args)
            .output()
            .unwrap();
        let expected = format!(
            "error: unexpected argument '--forma' found\n\n{usage}\n\nFor more information, try '--help'.\n"
        );
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(normalized(&output.stderr), expected);
    }
}

#[test]
fn snapshot_still_numbers_refs_when_the_lock_cannot_be_opened() {
    if !common::live() {
        return;
    }
    let port = common::serve(&[(
        "/",
        "<!doctype html><title>Shop</title><button>Save</button>",
    )]);
    let tabref = common::harness("counter-lock-fallback");
    let lock = tabref.home.join("refs-next.lock");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(&lock, "").unwrap();
        fs::set_permissions(&lock, fs::Permissions::from_mode(0o400)).unwrap();
        if fs::OpenOptions::new().write(true).open(&lock).is_ok() {
            fs::remove_file(&lock).unwrap();
        }
    }
    if !lock.exists() {
        fs::create_dir(&lock).unwrap();
    }
    let snapshot = tabref.ok(&["open", &format!("http://127.0.0.1:{port}/")]);
    assert!(snapshot.ref_for("button Save").ends_with(":e1"));
    assert!(!snapshot.stdout.contains("refs-next"));
    assert!(!snapshot.stdout.contains("could not read"));
    assert_eq!(counter::next_number(&RefStore::new(&tabref.home)), 2);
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
