# w-refbook-flake checkpoint report

## Checkpoint 1: setup and initial analysis

- Branch: `fix/refbook-index-flake`, initially exactly at `origin/feat/mirror-0.3` (`1247a79f05b62d6a13f01c8976f6bc7208248aa7`).
- Owned implementation files under inspection: `crates/tabref/src/view/v03/ref_book.rs`, `crates/tabref/src/view/v03/ref_book_tests.rs`, `crates/tabref/src/view/v03/counter.rs`.
- The caller-state store has mtime-keyed state reuse, but the ref-book index and per-tab books are read directly through `read_book_bytes`; no evidence yet that the caller-state cache is on this path.
- Atomic renames are used for book/index/counter writes. Readers open the final path and read from that descriptor, so a same-thread rename visibility problem is not apparent.
- Important dependency found: `RefIndex::load` validates index numbers against the global `refs-next` counter (`n < next`). Per-tab books now carry their own `next`, but index validation still depends on the global counter file.
- Important test isolation risk found: `ref_book_tests.rs` names every temporary state directory `tabref-v03-<pid>-<SystemTime nanos>`. There is no process-local atomic discriminator, so simultaneous or rapid `State::new()` calls can collide on platforms with coarse clock granularity. One existing test intentionally removes `refs-next`; if it shares a directory with the flaky test, the index can be rewritten correctly and then still be sanitized to empty because number 1 is not below the missing counter's default value of 1. This matches the observed `Err(StaleRef)` exactly.
- Next: prove the missing-counter mechanism deterministically, assess whether collision alone explains the macOS-only scheduling dependency, and fix both the production invariant and test isolation if both are implicated.

## Checkpoint 2: deterministic reproduction

- Baseline on Linux: `cargo test --locked -p tabref v03::ref_book_tests::garbage_and_oversized_indices_recover_on_the_next_book_save -- --nocapture` passes.
- Added focused regression `saving_a_changed_book_repairs_the_counter_its_index_needs` in `crates/tabref/src/view/v03/ref_book_recovery_tests.rs`. It follows the flaky test exactly, except it deterministically removes `refs-next` after damaging the index and before the rename-only print.
- Before any implementation fix it fails with the exact CI shape: left `Err(StaleRef)`, right `Ok(("a", NodeId(42)))`.
- Mechanism: the rename-only print reuses ref 1, so `Numbering::finish` has no new allocation and does not rewrite `refs-next`; `TabRefs::save` still rewrites the damaged index, but subsequent `RefIndex::load` calls validate `1 < next_number()`. With `refs-next` missing, `next_number()` defaults to 1, so the legitimate entry is discarded and the owner lookup becomes stale.
- The CI trigger hypothesis is test-state collision, not APFS rename visibility: test directories are named only with pid plus wall-clock nanoseconds. macOS has much coarser practical clock resolution than Linux, and these tests start concurrently with no sleeps. A collision with `reopening_an_unchanged_book_does_not_open_the_counter_or_its_lock` is especially damaging because that test intentionally deletes `refs-next`.

## Checkpoint 3: fix and stress evidence

- First-attempt CI logs remain available. The failure was in the `golden_reply` test binary, which includes `../src/view/v03/mod.rs`; that explains the `tests/../src` path in the panic.
- In that same binary, `reopening_an_unchanged_book_does_not_open_the_counter_or_its_lock` finished at `2026-12-02T07:42:02.936356Z`; `garbage_and_oversized_indices_recover_on_the_next_book_save` failed at `07:42:02.937002Z`. They were executing concurrently. The former is the only ref-book test that intentionally deletes `refs-next`.
- The Windows first-attempt failure was in unrelated live download tests, not the ref-book unit/golden tests, so it does not contradict the macOS-only pattern.
- macOS realtime clock resolution is effectively microseconds even when represented as nanoseconds; Linux measurements here showed adjacent `SystemTime::now()` calls advancing by tens of nanoseconds. This makes same-tick temporary directory names a macOS-plausible, sleep-free race among the parallel tests.
- Implementation fix: `TabRefs::save` now repairs the shared counter to at least the book's own `next` while holding the numbering lock and before loading/sanitizing the index. This preserves the invariant that every persisted book entry is below the global counter used for index validation.
- Test isolation fix: `State::new()` now includes a process-local atomic sequence in addition to pid and wall time.
- The recovery tests were moved into the owned sibling `ref_book_recovery_tests.rs` so the original file remains below the 400-line source-shape cap.
- Verification so far: all 14 ref-book tests pass. Direct test-binary stress: 200 parallel ref-book iterations passed in 35s, followed by 200 deterministic counter-loss regression iterations passed.

## Checkpoint 4: final verification

- Root-cause conclusion: the immediate correctness bug was the missing counter invariant. A book file can validly contain refs when `refs-next` is absent or lower than the book's own `next`; a rename-only print does not allocate, so before the fix nothing restored the counter before the index was sanitized. The index could be rewritten correctly and then read back as empty because `valid_number` requires every ref to be below the missing counter's default value of 1.
- The CI-only trigger was test isolation, not APFS mtime granularity, the caller-state mtime/length stamp, atomic rename ordering, or `HashMap` ordering. Ref-book files are read directly from their opened descriptors; the index uses `BTreeMap` and per-tab write order is explicit. The plausible macOS-specific part is the coarse realtime clock plus parallel tests using clock-only temporary names.
- Fixes are therefore two-layered: repair the production counter invariant whenever a changed book is saved, and make the test state paths unique with an atomic sequence.
- Required gates: `cargo fmt --all -- --check` exit 0; `bash scripts/check-rust-file-size.sh` exit 0; `cargo clippy --locked --workspace --all-targets -- -D warnings` exit 0; `cargo test --locked --workspace` exit 0.
- Live gates for the touched 0.3 view/ref path: `TABREF_LIVE=1 TABREF_CHROME_ARGS="--no-sandbox" cargo test --locked -p tabref --test live_v03_commands --test live_view` exit 0. Results: `live_v03_commands` 27 passed/0 failed in 33.56s; `live_view` 1 passed/0 failed in 1.30s.

## Round 2 checkpoint 1: invariant analysis

- Review target: `fix/refbook-index-flake` at `09457141`, base `feat/mirror-0.3`.
- The round-1 fix is insufficient as reported: `TabRefs::save` raises `refs-next` only to the saving tab's own `next`, so a lost counter can still be below numbers held by other tabs when `RefIndex::load` sanitizes the raw index.
- Fresh allocation is a second part of the same invariant: allocation currently trusts `refs-next` before any book/index evidence is consulted, so deleting that counter can make a new tab reissue `e1`/`e2` before the save path has any chance to repair state.
- Design direction: treat the raw index plus all per-tab books as recovery evidence and restore the shared high-water mark while holding the numbering lock. Use that scan only when persisted counter state is absent/unreadable or contradicted by evidence already being loaded; the normal command path should keep the existing one-tab-book read/write behavior.
- Extra IO expected: on a detected recovery path only, one read of the raw index plus one read per existing per-tab book, followed by one counter write; no added reads or writes on the normal path.

## Round 2 checkpoint 2: invariant fix implemented

- Added the reviewer's cross-tab repro as `saving_one_tab_does_not_drop_another_tabs_index_entries_after_counter_loss`; before the fix it failed with `Err(StaleRef)` for `e2`, and it now passes.
- Added `fresh_allocation_after_counter_loss_never_reuses_book_refs`; before the fix tab `c` reissued `e1`. The test now covers both an intact index and a removed index, proving that recovery uses per-tab books as well as index evidence. It passes and asserts the recovered counter is 4.
- Chosen design: a hybrid of the offered first and third options. Index loading computes the high-water mark implied by the raw index before sanitizing, so a low counter cannot discard raw entries; when that evidence contradicts the counter, the counter is rebuilt from all hex-encoded per-tab books plus the raw index while serialized by the numbering lock. Allocation performs the same recovery when the counter file is missing, malformed, one, or contradicted by the already loaded current-tab book.
- Reason for the hybrid: raising only from the raw index does not protect allocation when the index itself is missing or incomplete, while scanning all books on every load/allocation would break the #216 IO budget. Book scans are therefore limited to detected recovery states.
- Extra IO: normal commands have no extra book/index file reads or writes (the pre-existing exact BOOK_IO assertions still pass). Recovery costs one directory listing, at most one raw-index read, one read per per-tab book present, and one counter write; when recovery is discovered during an index load, the already-read raw index is not read again.
- Implementation shape: the existing `counter::book` implementation moved mechanically to `ref_book_counter.rs` through a `#[path]` submodule because the recovery logic otherwise exceeded the 400-line file cap. The module path and owned-file scope remain unchanged.
- Verification so far: all 16 `ref_book` unit tests pass; `cargo fmt --all -- --check` passes; `bash scripts/check-rust-file-size.sh` passes; `cargo clippy --locked --workspace --all-targets -- -D warnings` passes.

## Round 2 checkpoint 3: missing-index recovery edge

- Merged `origin/feat/mirror-0.3` locally; the base had advanced only in bench/skill files with no overlap in owned files.
- Full `cargo test --locked --workspace` passed on that merged tree before the final edge-case tightening.
- Tightened the save path: when the counter is absent, malformed, or below the saving book's own `next`, the save now rebuilds it from all books plus any raw index before writing the book. This covers states where the index is absent or malformed and therefore cannot supply cross-tab evidence itself.
- Added `saving_without_an_index_restores_the_counter_from_all_books`, which removes both `refs-next` and `refs-v03-index`, performs a rename-only save, verifies the counter recovers to 3, and verifies a later allocation in a third tab receives `e3` rather than reusing `e1`/`e2`.
- All 17 ref-book tests pass after the tightening, including the unchanged exact BOOK_IO budget test.

## Round 2 final verification

- `cargo fmt --all -- --check`: passed (`FMT_AND_SHAPE_OK`).
- `bash scripts/check-rust-file-size.sh`: passed (`FMT_AND_SHAPE_OK`); largest touched implementation file is `ref_book_counter.rs` at 389 lines.
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: passed, tail `Finished dev profile [unoptimized + debuginfo] target(s) in 6.98s`; `CLIPPY_EXIT=0`.
- `cargo test --locked --workspace`: passed; main binary ran 520 tests and all workspace suites reported ok. `WORKSPACE_TEST_EXIT=0`.
- `live_v03_commands` and `live_view` were intentionally not run on this worker VM because round-2 instructions forbid live Chrome here; the coordinator owns those suites.
- Design IO result: the unchanged exact budget test passes at `(2, 2)` for a first print and `(1, 0)` for an unchanged print. Additional file reads happen only on detected recovery: a directory listing, at most one raw-index read, one read per existing per-tab book, and a counter write.
