# w-nav-flake: missing Navigated after mirror click

Branch fix/mirror-click-nav-event off feat/mirror-0.3 (d110c293). Laptop, Opus, single session.

## Log
- Started. Reading settlement.rs, methods.rs, events.rs. c16 is a plain `<a href=/next>` click, c25 a sync `location.href` in onclick, round_one a 30 ms setTimeout nav: two of the three are not "late" navigations, so the late window alone can't explain them.
- Repro (base d110c293, mirror, 8 busy-loop CPU burners, 30 runs each): c16 5/30 fail, c25 1/30, round_one 30 ms 0/30 in isolation.
- Evidence (temporary NAVDBG eprintln tracing in settle/act, not committed): every failure (4 c16 + 1 c25 in the traced 20) has the same shape. The click dispatches, Chrome emits frameScheduledNavigation/frameStartedNavigating, then the first settle `sync` fails with CDP -32000 `Inspected target navigated or closed` from Runtime.evaluate. `read_can_keep_delivery` didn't know that message, so `run_settle` returned `Capped` straight away (settle ~31 ms) before `Page.frameNavigated`: no Navigated event, and `synced.is_err()` made `changes = Gone` (the c16 actions.rs:240 "must report a ChangeSet" panic).
- Not a timing window: LATE_NAVIGATION/TURN_CAP never came into play in the failing runs. Legacy doesn't hit it because it never issues mirror coverage reads during settle.
- Fix: `missing_context` (mirror/uninstall.rs) also matches `Inspected target navigated or closed`, the same meaning as "Execution context was destroyed". Settle then refreshes and keeps waiting for the commit. A real close still fails the next sync via the detached-session/target-gone check. Unit test added in delivery_tests.rs.
- After (same load, 20 runs each): c16 0/20, c25 0/20, round_one 0/20.
- Parity with Legacy: Legacy's `settle_action` calls `tracker.expect_navigation()` when `page_turn` fails with anything but a timeout. Mirror now does the same when the page-turn read loses its document, so it waits for `frameNavigated` and doesn't depend on `frameStartedNavigating` having been read already. Scripted unit test `a_page_turn_cut_off_by_a_commit_waits_for_the_navigation`: fails without either half (Err without the classification; ends before the commit without expect_navigation).
- Pre-existing, unrelated: live_mirror_engine `review::visibility::fallback_group_name_skips_control_contents_and_hidden_text` fails every run on the base d110c293 too (left Some(""), right Some("Category"); Chrome 156.0.8078.79 here). Not touched.
- round_one 30 ms test: no repro on this laptop even on the base (0/30 isolated with 8 CPU burners, 0/30 isolated with a looping `cargo build --release -j8`, 0/6 full live_mirror_engine runs under that build load). Its navigation commits ~30 ms after the click, inside settle's 10 ms sync/evaluate sampling, which is the same window where the -32000 read fails. So it most likely had the same cause, but that is inferred, not observed. The 60 ms late window (same length as Legacy's `follow_late_navigation`) was not changed.
- Spec: no contract change (settle still ends as §7 describes; this removes a spurious early Capped). spec/engine-contract-0.3.md untouched.

## Result
| test (mirror) | before, CPU load | after, idle | after, CPU load | after, build load |
|---|---|---|---|---|
| c16 | 5/30 fail | 0/20 | 0/40 | - |
| c25 | 1/30 fail | 0/20 | 0/40 | - |
| round_one 30 ms | 0/30 (no repro) | 0/20 | 0/40 | 0/20 |

Legacy, CPU load: 0/10 on each. Full suites: conformance (fault-inject) 35/35 on mirror and legacy; live_mirror_engine 56 passed, 1 failed on both engines: the pre-existing `fallback_group_name_skips_control_contents_and_hidden_text`, which also fails on the base.

Gates: `cargo fmt --all -- --check` ok; `bash scripts/check-rust-file-size.sh` exit 0; `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo test --locked --workspace` exit 0 (111 suites, 2150 passed, 0 failed).
