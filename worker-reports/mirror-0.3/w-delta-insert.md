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

## 2026-12-03 final verification checkpoint

- Cause A: delta classification used document-position membership in a cut region. A transparent anonymous wrapper is not itself printed, so the newly revealed popup was treated as hidden even when its insertion anchor (the printed combobox) and insertion position were visible.
- Fix A: `Added`/`Moved` records now use insertion semantics: the preceding sibling anchor when present, otherwise the parent and, for list/table parents, the first row in the visible row window. Rows inserted after omitted rows remain hidden and are not numbered.
- Cause B: `rows_below` is a geometric suffix count. The legacy counting rule is `crates/tabref-page/src/engine/rows_below.js`: rows are direct `li`/`dt`/`dd` children or `table.rows`; the function opts out for declared/non-contiguous virtualized sets (`aria-rowcount`/`aria-setsize` and `aria-rowindex`/`aria-posinset`, lines 7-11), then counts visible rows whose tops are at or below the first scrollable ancestor's bottom (lines 12-21). Because the contiguous rows below are the collection suffix, rows already inside the printed row window must not be reported again as unloaded.
- Fix B: v0.3 row rendering subtracts the overlap between that contiguous suffix and the printed row window. The 18-option CMS-shaped fixture prints no extra line; a 30-row fixture with five suffix rows outside the first 20 still prints `… 5 more items below`.
- No mirror engine files were changed.
- Fixed-branch targeted results: insertion tests 3 passed; golden replay 1 passed/all 74 pairs; golden_reply 1 passed.
- Gates: `cargo fmt --all -- --check` exit 0; `bash scripts/check-rust-file-size.sh` exit 0; `cargo clippy --locked --workspace --all-targets -- -D warnings` exit 0; `cargo test --locked --workspace` exit 0. Live-named suites ran only their non-live early-return paths on this VM.

## 2026-12-03 literal base inversion

- Re-ran inversion in a detached worktree exactly at `d110c293`, copying only the new tests/fixtures.
- `cargo test --locked -p tabref addition_tests --bin tabref`: exit 101; 0 passed/3 failed. Tails: CMS shape `["… 1 change in parts not shown: tabref see --all"]`; inside-window insertion `["… 1 change in parts not shown: tabref see --rows 1-"]`; below-window insertion `["+ item: [e21 item Added row 26]"]`.
- `cargo test --locked -p tabref --test golden_replay replay_golden_pairs`: exit 101; the 18-row fixture gained `… 11 more items below: tabref do scroll down in "Categories"`. The positive outside-window fixture already passed on base, as intended for a guard.
