# mirror action settle worker report

## Checkpoint 1: setup

- Branch: `fix/mirror-action-settle`
- Base: `origin/feat/mirror-0.3`
- Starting SHA: `9355e0d23ed1ee2349a4501f293d41e77337db55` (identical to base at start)
- Scope: `crates/tabref-page/src/engine/mirror/{settlement.rs,delivery.rs,methods.rs,events.rs}` plus new sibling tests/files if needed
- Constraint observed: no live Chrome and no `TABREF_LIVE` tests on this VM

## Audit in progress

Initial reading:

- Legacy `settle_action` first waits for one page task through `page_turn`, but when no navigation or tracked network event is present `SettleTracker::next_wait` is `Done`, so `follow` returns without a fixed quiet window.
- Mirror `run_settle` also performs `page_turn`, but for click/press/select (`follow_late = true`) lines around `LATE_NAVIGATION` appear to keep polling for the full 60 ms even when no navigation, tracked network request, same-document navigation, or child-frame activity has been observed.
- Mirror additionally synchronizes the mirror model each 10 ms sample. That model synchronization cost is architecturally different from legacy and needs separating from deliberate fixed sleeps/windows.

Next: complete the file:line audit across `settlement.rs`, `methods.rs`, `delivery.rs`, `events.rs`, and the legacy action path; inspect the git history for why `LATE_NAVIGATION` exists; then implement early exit on negative evidence without weakening late-navigation coverage.

## Checkpoint 2: audit and first fix

### Audit: mirror action path versus legacy

| Wait | Mirror path | Legacy path | Typical quiet-action cost before fix | Finding |
|---|---|---|---|---|
| Page-event-loop turn | `engine/mirror/settlement.rs:122-127`, cap `TURN_CAP` 100 ms at line 22 | `settle/action_settle.rs:59`, cap 1000 ms at line 16 | One CDP evaluation, usually milliseconds | Shared design; mirror cap is smaller, not the regression |
| Late navigation window | `settlement.rs:212-225`, fixed `LATE_NAVIGATION` 60 ms at line 23 | `engine/legacy/action_effects.rs:32-43` calls `follow_late_navigation` only when options request it; `engine/legacy/actions.rs:60-67` further limits it to click count 1/2 and press | Mirror paid about 60 ms for click/press/select even when callers passed `follow_late_navigation: false` | Primary regression. Mirror discarded `ActOptions`; fixed in `methods.rs` by honoring the option and legacy's action-type gate |
| Settle polling sample | `settlement.rs:195`, `201`, `224`, `243`: 10 ms `SAMPLE` | Legacy waits on the CDP event stream in `settle/action_settle.rs:149-151` and `177-187` | Zero loops after the quiet-page fix; requested late-follow still polls during the necessary 60 ms window | Mirror needs polls to synchronize its model, but they must not be entered on a quiet action that does not need late-follow |
| Network quiet/cap | Config read at `settlement.rs:117-120`; readiness at `settlement.rs:227-231` | `settle/action_settle.rs:134-145`: 50 ms network quiet, 1.5 s cap | Before fix any tracked request could hold settle until the 1.5 s cap even after it finished and went quiet | Secondary mismatch. Fixed so `QuietUntil(until)` is network-ready at `until` (the cap remains a backstop) |
| DOM quiet/cap | `settlement.rs:232-239`: 30 ms quiet, 300 ms cap, using mirror model versions | `settle/action_settle.rs:155-174`: same 30/300 ms windows using mutation counts, only after network or same-document activity | No cost on a page with no request/navigation/DOM effect | Parity; not the quiet-page regression |
| Child-frame transition retry | `settlement.rs:190-205`, sampled at 10 ms | Legacy frame reads are synchronous in its settle/read path rather than a separate mirror-model retry | Zero on quiet pages | Conditional correctness logic, not a fixed quiet-page cost |
| Post-timeout browser probe | `delivery.rs:22-39`, `Browser.getVersion` capped at 250 ms at line 35; also called from `settlement.rs:130-132` | No equivalent normal-path probe in legacy action settle | Zero unless a read/page-turn timed out | Conditional failure handling, not a normal-action cost |
| Popup load wait | `settlement.rs:67-75`, load capped at 3 s; invoked only for a click that closed its own tab after opening another (`methods.rs:182-189`) | Legacy/session popup handoff also waits for an opened tab to load (bounded) | Zero on ordinary quiet actions | Conditional popup correctness, not the benchmark gap |
| Verification | `verify.rs` performs legacy comparison only when mirror recording verification is enabled | Not part of legacy normal settle | Zero in normal operation | Not a fixed action cost |

### Why the 60 ms window exists

`git log -S LATE_NAVIGATION` led to `1957acb` (`Fix MirrorEngine round-one review findings`). The covering live test is `crates/tabref-page/tests/live_mirror_engine/round_one.rs:132`: a click handler starts `setTimeout(() => location.href='/next', 30)`. There is no navigation/request signal immediately after the first page turn in that case, so removing or blindly shortening the requested 60 ms window can lose that navigation. The safe fast path is explicit evidence from the caller: `follow_late_navigation: false`, which legacy already uses for direct 0.3 actions and final batch actions. When the caller does request late-follow, the full window remains.

### Implementation so far

- `methods.rs` now honors `ActOptions` instead of discarding them, passes the same options into the legacy actor, and uses legacy's late-follow action gate (`click` count 1/2 and `press`).
- `settlement.rs` now treats `SettleWait::QuietUntil(until)` as network-ready at `until`; `Network` remains capped at the configured network cap.
- New unit tests in `settlement_action_tests.rs` use scripted/fake CDP transports, no Chrome:
  - quiet page press with `follow_late_navigation: false` settles in less than 50 ms;
  - a navigation injected 20 ms after the page turn is still followed and settles quietly.

Focused result: `cargo test --locked -p tabref-page engine::mirror::settlement::action_tests -- --nocapture` passed, 2/2 tests.

## Checkpoint 3: verification

### Invert-check

Scratch setup: detached worktree of `origin/feat/mirror-0.3`, with only `settlement_action_tests.rs` and its module registration copied in; no production fix. Command:

```sh
cargo test --locked -p tabref-page engine::mirror::settlement::action_tests::a_quiet_page_action_does_not_pay_the_late_navigation_window_when_unrequested -- --nocapture
```

Exit 101. Failing tail:

```text
thread 'engine::mirror::settlement::action_tests::a_quiet_page_action_does_not_pay_the_late_navigation_window_when_unrequested' panicked at crates/tabref-page/src/engine/mirror/settlement_action_tests.rs:69:5:
quiet settle paid 60 ms
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test engine::mirror::settlement::action_tests::a_quiet_page_action_does_not_pay_the_late_navigation_window_when_unrequested ... FAILED

failures:

failures:
    engine::mirror::settlement::action_tests::a_quiet_page_action_does_not_pay_the_late_navigation_window_when_unrequested

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 607 filtered out; finished in 0.06s
```

### Gates run on this branch (no live Chrome, no TABREF_LIVE)

- `cargo fmt --all -- --check`: passed (`fmt: ok`).
- `bash scripts/check-rust-file-size.sh`: passed (`file-size: ok`).
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: passed, tail `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 24.92s`.
- `cargo test --locked --workspace`: passed, exit 0; final doc-test tails all passed, including tabref-page integration/unit suites.

### Live checks for the coordinator

Run on a machine where Chrome is allowed, with `TABREF_LIVE=1` and `TABREF_ENGINE=mirror` where the harness supports it:

```sh
cargo test --locked -p tabref-page --test live_mirror_engine
cargo test --locked -p tabref --test live_v03_commands
cargo test --locked -p tabref --test live_action_reuse -- --test-threads=1
TABREF_NO_DAEMON=1 cargo test --locked -p tabref --test live_action_reuse -- --test-threads=1
for suite in crates/tabref-page/tests/conformance*.rs; do name=${suite##*/}; cargo test --locked -p tabref-page --features fault-inject --test "${name%.rs}"; done
```

The especially relevant live test is `click_follows_a_navigation_scheduled_thirty_milliseconds_later` in `live_mirror_engine/round_one.rs`; it uses default `ActOptions` (late-follow enabled), so the 60 ms window must remain for that case.

### Risks and remaining work

- The fake-CDP fixture models a page with no mirror frames, so it isolates settle timing without browser/model noise. It proves the regression and late-event state machine but is not a substitute for the live mirror engine suite.
- The network readiness correction is deliberately small: quiet-window deadlines are honored, while in-flight requests still use the configured network cap as a backstop.
- No legacy production behavior or `--format 0.2` output was changed.

## Checkpoint 4: updated base and final gates

`origin/feat/mirror-0.3` advanced during the run to `bfa1163` (`ci: make the mirror engine leg required`, plus a test-only ref-book isolation commit). It was merged locally into this branch; there were no conflicts and no overlap with the owned mirror files.

Final gate results after that merge:

- `cargo fmt --all -- --check`: exit 0, no output.
- `bash scripts/check-rust-file-size.sh`: exit 0, no output.
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: exit 0, tail:

```text
    Checking tabref v0.2.1 (/home/boxd/work/repo/crates/tabref)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.83s
```

- `cargo test --locked --workspace`: exit 0, tail includes all doc-tests passing; no failures in any suite.

No `gshost1-radoub[bot]` commits were present on the branch before the final push.
