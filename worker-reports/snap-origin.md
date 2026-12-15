# Snapshot main-frame origin

## Checkpoint 1 — branch setup

Fetched `fix/sticky-click-and-warning-stderr` and created `feat/snap-main-frame-origin` at `283872adb6cca6d0b782c3626a25f588c0936698`.

Author/committer audit (required before every push):

```text
George Shostakovych <106793646+gshost1@users.noreply.github.com>|George Shostakovych <106793646+gshost1@users.noreply.github.com>
```

## Checkpoint 2 — implementation, documentation, and regression coverage

- `tabref-page` now passes the main frame entry from the snapshot reader to its caller. This crate is the existing owner of the frame-tree reply, so passing the entry through here avoids another CDP read. No `tabref-core` or CDP parser changes were needed.
- The saved capture pairs that entry with its page target; the common snapshot view adds `data.origin` to the DOM and accessibility reports alike. No loader yields explicit JSON null. The origin URL uses the existing redaction policy, independently of the older target-info URL field.
- Added the JSON contract to the README, scripted-CDP and report unit tests, and a real Chrome CLI regression for a text-only page, a cut view, `history.pushState`, and cross-document navigation back to the same URL. No new JSON schema file is needed; this repo documents the envelope and command data in Markdown.
- Gate results and real sample to follow in checkpoint 3.

Author/committer audit:

```text
George Shostakovych <106793646+gshost1@users.noreply.github.com>|George Shostakovych <106793646+gshost1@users.noreply.github.com>
```

## Checkpoint 3 — repository gates and real Chrome sample

All commands below exited 0 on Linux:

| Command | Output tail or result |
| --- | --- |
| `cargo fmt --all -- --check` | No output. |
| `bash scripts/check-rust-file-size.sh` | No output. |
| `cargo test --workspace` | 1,513 passed, 4 ignored across 101 suites; final doc-test line: `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| `cargo test --locked --workspace` | 1,513 passed, 4 ignored across 101 suites; same final doc-test line. |
| `cargo clippy --workspace -- -D warnings` | ``Finished `dev` profile [unoptimized + debuginfo] target(s) in 9.14s`` |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | ``Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.88s`` |
| `cargo clippy --locked --workspace --all-targets --target x86_64-pc-windows-msvc -- -D warnings` | ``Finished `dev` profile [unoptimized + debuginfo] target(s) in 19.96s`` |
| `cargo clippy --locked --workspace --all-targets --target aarch64-apple-darwin -- -D warnings` | ``Finished `dev` profile [unoptimized + debuginfo] target(s) in 8.71s`` |
| `cargo build --locked --release -p tabref` | ``Finished `release` profile [optimized] target(s) in 1m 23s`` |
| `git diff --check 283872ad..HEAD` | No output. |

Live gate with `TABREF_LIVE=1 TABREF_CHROME_ARGS=--no-sandbox`:

| Command | Output tail |
| --- | --- |
| `cargo test --locked -p tabref-page --test live_page` | `test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.43s` |
| `cargo test --locked -p tabref --test live_cli` | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.97s` |
| `cargo test --locked -p tabref --test live_dialogs` | `test result: ok. 8 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 6.70s` |
| `TABREF_NO_DAEMON=1 cargo test --locked -p tabref --test live_dialogs` | `test result: ok. 8 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 18.87s` |
| `cargo test --locked -p tabref --test live_password_hidden --test live_password_echo --test live_url_secrets --test live_url_secrets_more --test live_bot_check --test user_chrome_prompts --test user_chrome_stale_port --test endpoint_owner --test launch_profile` | 51 passed across 9 suites; final line: `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.71s` |

The native Windows Chrome download job and non-Linux release builds were not
run on this Linux host. No publish or release actions were run.

Real `snap --json` `data.origin` from the live regression using Google Chrome for
Testing 156.0.8078.47, with a text-only localhost page and `--to 1`:

```json
{
  "frame_id": "2B1355C394F37C5C65C36CE5887DA0FD",
  "loader_id": "821177A14D139F42B13058CD6EAAC7DF",
  "target_id": "2B1355C394F37C5C65C36CE5887DA0FD",
  "url": "http://127.0.0.1:45541/"
}
```

Author/committer audit:

```text
George Shostakovych <106793646+gshost1@users.noreply.github.com>|George Shostakovych <106793646+gshost1@users.noreply.github.com>
```
