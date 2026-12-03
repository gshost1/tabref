# Worker report: mirror delta insertion

## 2026-12-03 initial checkpoint

- Branch: `fix/mirror-delta-insertion`, base `feat/mirror-0.3` at `d110c293`.
- Task scope: classify inserted rows by insertion semantics, not document position; make rows-below match legacy exactly; add offline regressions for CMS combobox differences A and B.
- Environment: `TMPDIR=~/tmp`; no live Chrome or `TABREF_LIVE` tests will be run on this VM.
- Current state: repository inspection is starting; no product code changed yet.

## 2026-12-03 regression and implementation checkpoint

- Added delta regressions for insertion after a printed combobox anchor, insertion inside the printed row window, and insertion below that window.
- Added golden replay regressions for rows-below counts inside and outside the printed row window.
- Invert evidence before the fix on the base implementation:
  - `cargo test --locked -p tabref addition_tests --bin tabref`: exit 101; CMS shape produced exactly `["… 1 change in parts not shown: tabref see --all"]`, below-window insertion incorrectly produced `["+ item: [e21 item Added row 26]"]`, and inside-window insertion was hidden.
  - `cargo test --locked -p tabref --test golden_replay replay_golden_pairs`: exit 101; the 18-row fixture printed `… 11 more items below: tabref do scroll down in "Categories"`, and the 30-row fixture printed the positive rows-below line.
- Implemented insertion-anchor/visible-window classification in `reply/delta/records*`; targeted result is now 3 passed.
- Implemented suffix/window overlap accounting in `view/v03/rows.rs`; golden replay now passes all 74 pairs.
- No mirror engine files changed so far: evidence points to the owned delta classifier and v0.3 row renderer.
