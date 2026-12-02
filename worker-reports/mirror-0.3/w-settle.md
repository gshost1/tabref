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
