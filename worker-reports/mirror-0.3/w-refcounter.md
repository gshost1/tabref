# v0.3 ref counter invariant worker report

Branch: `fix/ref-counter-invariant`
Base: `feat/mirror-0.3` (branched at `bfa1163510d7660e6c1d598415b35fa2a47c2901`; merged forward through `a699d6c`)

## Status

- Workspace prepared with `TMPDIR=/home/boxd/tmp`; no live Chrome will be run on this VM.
- Read the base `counter.rs`, `ref_book.rs`, `ref_book_tests.rs`, CI gates, and the rejected `fix/refbook-index-flake` test material.
- Implementation checkpoint complete: unified allocation/save validation, book-backed recovery, domain cap, read-only index loading, and the new recovery/concurrency tests are in place.
- Focused result: `cargo test --locked -p tabref --bin tabref ref_book -- --nocapture` passed 29/29.
- `cargo fmt --all -- --check` passed; `bash scripts/check-rust-file-size.sh` passed.

## Plan checkpoints

1. Build the section 4A scratch repro tests against the unmodified base and record the invert-check failures verbatim.
2. Split the ref-book counter implementation into `ref_book_counter.rs` and implement the design's domain cap, validation gate, book-backed recovery, read-only index loading, and causal persistence order.
3. Move/add recovery and concurrency tests within the 400-line/no-inline-comment source-shape rules.
4. Run fmt, source-shape, clippy, workspace tests, and the 50x `ref_book` loop.

## Invert check

Scratch worktree: detached `origin/feat/mirror-0.3` (`bfa1163510d7660e6c1d598415b35fa2a47c2901`) plus only the new/refactored test files. Each test was run as `cargo test --locked -p tabref --bin tabref <name> -- --nocapture`.

- `low_counter_rebuilds_from_books_and_never_reuses_other_tab_refs`: FAILED, exit 101. Verbatim failure:
  ```text
  thread 'view::v03::ref_book_tests::recovery::low_counter_rebuilds_from_books_and_never_reuses_other_tab_refs' panicked at crates/tabref/src/view/v03/ref_book_recovery_tests.rs:40:9:
  assertion `left == right` failed
    left: Some(2)
   right: Some(4)
  ```
- `zero_counter_rebuilds_from_books_and_never_reuses_refs`: FAILED, exit 101. Verbatim failure:
  ```text
  thread 'view::v03::ref_book_tests::recovery::zero_counter_rebuilds_from_books_and_never_reuses_refs' panicked at crates/tabref/src/view/v03/ref_book_recovery_tests.rs:61:5:
  assertion `left == right` failed
    left: Some(1)
   right: Some(2)
  ```
- `huge_index_number_is_discarded_without_poisoning_counter`: PASSED on the base, exit 0. The base already filters index entries above the current counter and never trusted them for recovery because it had no recovery path.
- `huge_book_next_and_entries_never_poison_counter`: FAILED, exit 101. Verbatim failure:
  ```text
  thread 'view::v03::ref_book_tests::recovery::huge_book_next_and_entries_never_poison_counter' panicked at crates/tabref/src/view/v03/ref_book_recovery_tests.rs:113:9:
  assertion `left == right` failed
    left: Some(1)
   right: Some(2)
  ```
- `lost_index_rebuilds_all_tabs_on_save_and_allocation`: FAILED, exit 101. Verbatim failure:
  ```text
  thread 'view::v03::ref_book_tests::recovery::lost_index_rebuilds_all_tabs_on_save_and_allocation' panicked at crates/tabref/src/view/v03/ref_book_recovery_tests.rs:145:9:
  assertion `left == right` failed
    left: Err(StaleRef)
   right: Ok(("b", NodeId(43)))
  ```

## Gate results

- `cargo fmt --all -- --check`: passed (`fmt ok`).
- `bash scripts/check-rust-file-size.sh`: passed, exit 0.
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: passed. Tail:
  ```text
      Checking tabref-page v0.2.1 (/home/boxd/work/repo/crates/tabref-page)
      Checking tabref v0.2.1 (/home/boxd/work/repo/crates/tabref)
      Finished `dev` profile [unoptimized + debuginfo] target(s) in 9.50s
  ```
- `cargo test --locked --workspace`: passed, exit 0. Final tail:
  ```text
     Doc-tests tabref_page

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
  ```
- Focused suite: `cargo test --locked -p tabref --bin tabref ref_book -- --nocapture` passed 29/29.
- Required loop (`for i in $(seq 50); do cargo test --locked -p tabref --bin tabref ref_book -q || break; done`): 50/50 iterations passed. Final tail:
  ```text
  iteration 50

running 29 tests
.............................
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 503 filtered out; finished in 0.19s
  ```

## Post-merge verification

After `feat/mirror-0.3` advanced to `a699d6c`, the base was merged locally with no conflicts. The gates above were rerun on the merged tree: fmt exit 0, source-shape exit 0, clippy exit 0, workspace tests exit 0, and the focused 50x loop again passed 50/50.

## Deviations from the design

- To satisfy the hard 400-line-per-file gate without suppressing rustfmt, the generic ref state-file IO helpers (`read_book_state`, `write_book_state`, their `BOOK_IO` test instrumentation) and the small `tab_key` filename encoder are physically in `counter.rs` and re-exported through `counter::book`. The `counter::book` API and all design behavior are unchanged. `counter.rs` is 123 lines and `ref_book_counter.rs` is 392 lines; the tiny `parse_number` decoder is grouped with `tab_key` in the same re-exported codec/IO block.

## Round 2

- Started round 2 from reviewed head `7558636c`; workspace was clean and `TMPDIR=/home/boxd/tmp` is in use.
- Confirmed the three review findings by static inspection: legacy allocation has no exhaustion gate, `stored_next_number` rejects the terminal watermark `MAX_REF_NUMBER + 1`, and `TabRefs::from_rows` uses the book's mutable `next` as the entry-validity upper bound.
- Next step: add focused regression tests, invert-check them against `7558636c`, then implement the fixes.
- Added the three round-2 regression tests in `ref_book_tests.rs` and `ref_book_recovery_tests.rs`, then invert-checked them in a scratch worktree detached at `7558636c` with only those test files copied over. All three failed as required:
  - `legacy_allocate_stops_at_the_domain_cap`: exit 101. Verbatim failure:
    ```text
    thread 'view::v03::ref_book_tests::legacy_allocate_stops_at_the_domain_cap' panicked at crates/tabref/src/view/v03/ref_book_tests.rs:97:26:
    called `Result::unwrap_err()` on an `Ok` value: (10000000, 10000001)
    ```
  - `terminal_counter_is_a_fast_path_and_v03_allocation_fails_cleanly`: exit 101. Verbatim failure:
    ```text
    thread 'view::v03::ref_book_tests::recovery::terminal_counter_is_a_fast_path_and_v03_allocation_fails_cleanly' panicked at crates/tabref/src/view/v03/ref_book_recovery_tests.rs:91:5:
    assertion `left == right` failed
      left: (3, 1)
     right: (2, 0)
    ```
  - `low_book_next_does_not_erase_entries_or_lower_the_recovery_floor`: exit 101. Verbatim failure:
    ```text
    thread 'view::v03::ref_book_tests::recovery::low_book_next_does_not_erase_entries_or_lower_the_recovery_floor' panicked at crates/tabref/src/view/v03/ref_book_recovery_tests.rs:114:9:
    assertion `left == right` failed
      left: Err(StaleRef)
     right: Ok(NodeId(42))
    ```
- Next step: implement terminal-watermark validation, legacy exhaustion errors, and fixed-domain entry filtering/repair.
- Implemented the round-2 fixes:
  - legacy `counter::allocate` returns a `ref_counter_exhausted` error before invoking `reserve` at an exhausted watermark, and returns the same error without writing `refs-next` when a multi-control reservation crosses `MAX_REF_NUMBER`;
  - positive stored watermarks are monotonic: `MAX_REF_NUMBER + 1` is the valid terminal watermark. Round 2 initially treated pre-existing values above it as exhausted rather than corrupt; that above-cap rule was superseded by the round-3 corrupt-input policy below;
  - terminal watermarks use the validated-index fast path, while v0.3 allocation still returns `None` at exhaustion;
  - book entries are filtered only by the fixed domain `1..=MAX_REF_NUMBER`; a valid low `next` is repaired to at least the entry floor and invalid `next` metadata is repaired to that floor, with the book marked dirty;
  - legacy leading-array books now use the fixed domain bound rather than the session counter.
- Updated older tests that had encoded downward reset of a huge counter or session-counter filtering of legacy arrays. Focused result after the fix: `cargo test --locked -p tabref --bin tabref ref_book -q` passed 33/33.

### Known limit

A low counter together with a stale but structurally clean index remains a known two-fault limit: the validated-index fast path cannot prove that the index still matches every book without scanning all books on each allocation, so a live ref can still be reissued in that combined corruption scenario. This is outside round-2 scope by coordinator decision; no code change was made for it.

Round-3 current policy: only `1..=MAX_REF_NUMBER + 1` is valid stored counter state. `MAX_REF_NUMBER + 1` is the terminal watermark; anything above it is corrupt input, never an exhaustion watermark, and allocation validation rebuilds from books instead of preserving it. Read-only counter access treats it as absent. This correction does not close the two-fault stale-index limit above.
- Refined the watermark implementation so `stored_next_number` itself validates only the invariant range `1..=MAX_REF_NUMBER + 1`; round 2 temporarily used a separate positive-watermark path carrying older above-cap values forward solely as exhausted monotonic watermarks. That separate path was removed in round 3. Added a no-op-save regression proving that low-`next` repair marks the book dirty even when entries, order, and tokens are unchanged. Focused result: `cargo test --locked -p tabref --bin tabref ref_book -q` passed 34/34.
- Final no-live gate results on the round-2 implementation:
  - `cargo fmt --all -- --check`: exit 0, empty output.
  - `bash scripts/check-rust-file-size.sh`: exit 0, empty output.
  - `cargo clippy --locked --workspace --all-targets -- -D warnings`: exit 0. Tail:
    ```text
        Checking tabref v0.2.1 (/home/boxd/work/repo/crates/tabref)
        Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.94s
    ```
  - `cargo test --locked --workspace`: exit 0. Tail:
    ```text
       Doc-tests tabref_page

    running 0 tests

    test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
    ```
  - `for i in $(seq 50); do cargo test --locked -p tabref --bin tabref ref_book -q || break; done`: 50/50 iterations passed. Iteration 50 tail:
    ```text
    running 34 tests
    ..................................
    test result: ok. 34 passed; 0 failed; 0 ignored; 0 measured; 503 filtered out; finished in 0.20s
    ```
- No live Chrome was installed or run on this VM. Coordinator-run live checks remain those listed in the round-1 report.

## Round 3

- Started round 3 from reviewed head `bf209117`; workspace was clean and `TMPDIR=/home/boxd/tmp` is in use. No live Chrome will be installed or run on this VM.
- Coordinator correction confirmed by static inspection: treating any stored value above `MAX_REF_NUMBER + 1` as exhausted re-opens the garbage-counter allocation hole. The round-3 policy is that only `1..=MAX_REF_NUMBER + 1` is valid stored counter state; above-cap input is corrupt and must be rebuilt from books, while `MAX_REF_NUMBER + 1` remains the valid terminal watermark.
- Next step: add the required corrupt-counter allocation/preview regressions and the legacy-array repair regression, invert-check them against `bf209117`, then implement the recovery and persistence fixes.
- Added the round-3 regression contract by replacing the above-cap exhaustion test and tightening the legacy-array persisted-`next` assertion. Formal invert check used a scratch worktree detached at `bf209117` with only `ref_book_recovery_tests.rs` copied over; all four checks failed as required:
  - `counter_above_the_domain_cap_is_corrupt_and_rebuilds_from_books`: exit 101. Verbatim failure:
    ```text
    thread 'view::v03::ref_book_tests::recovery::counter_above_the_domain_cap_is_corrupt_and_rebuilds_from_books' panicked at crates/tabref/src/view/v03/ref_book_tests.rs:234:9:
    assertion failed: numbers.number(control.id).is_some()
    ```
  - `legacy_allocate_recovers_from_low_or_corrupt_counter_with_v03_books`: exit 101. Verbatim failure:
    ```text
    thread 'view::v03::ref_book_tests::recovery::legacy_allocate_recovers_from_low_or_corrupt_counter_with_v03_books' panicked at crates/tabref/src/view/v03/ref_book_recovery_tests.rs:363:10:
    called `Result::unwrap()` on an `Err` value: AppError { code: Internal, message: "ref counter exhausted: all 10000000 refs have been allocated", suggestion: None, platform_detail: None, details: Some(Object {"kind": String("ref_counter_exhausted")}), disposition: NotDelivered }
    ```
  - `preview_treats_a_counter_above_the_cap_as_corrupt`: exit 101. Verbatim failure:
    ```text
    thread 'view::v03::ref_book_tests::recovery::preview_treats_a_counter_above_the_cap_as_corrupt' panicked at crates/tabref/src/view/v03/ref_book_recovery_tests.rs:377:5:
    assertion `left == right` failed
      left: None
     right: Some(1)
    ```
  - `low_book_next_does_not_erase_entries_or_lower_the_recovery_floor`: exit 101. Verbatim failure:
    ```text
    thread 'view::v03::ref_book_tests::recovery::low_book_next_does_not_erase_entries_or_lower_the_recovery_floor' panicked at crates/tabref/src/view/v03/ref_book_recovery_tests.rs:119:9:
    assertion `left == right` failed
      left: Number(10000001)
     right: Number(4)
    ```
- Next step: implement corrupt-counter recovery, valid-terminal preservation, and legacy-array `next` repair.
- The updated legacy-domain-cap test was also invert-checked at `bf209117`; it failed as required, exit 101. Verbatim failure:
  ```text
  thread 'view::v03::ref_book_tests::legacy_allocate_stops_at_the_domain_cap_and_recovers_corrupt_counters' panicked at crates/tabref/src/view/v03/ref_book_tests.rs:118:81:
  called `Result::unwrap()` on an `Err` value: AppError { code: Internal, message: "ref counter exhausted: all 10000000 refs have been allocated", suggestion: None, platform_detail: None, details: Some(Object {"kind": String("ref_counter_exhausted")}), disposition: NotDelivered }
  ```
- Implemented the round-3 invariant: `refs-next` is valid only in `1..=MAX_REF_NUMBER + 1`; above-cap values are no longer carried forward as exhaustion watermarks, validation rebuilds from books, and read-only `next_number` treats invalid stored input as absent. `MAX_REF_NUMBER + 1` remains the valid terminal watermark and still uses the validated fast path/fails allocation cleanly. Legacy leading-array books now enter repair with missing/invalid `next` metadata rather than a synthetic terminal value, so healing persists `entry_floor()` (`4` in the regression) rather than `10000001`.
- Focused implementation result: all five relevant tests passed, including the three required corrupt-counter tests, the legacy-array repair test, and `terminal_counter_is_a_fast_path_and_v03_allocation_fails_cleanly`. `cargo test --locked -p tabref --bin tabref ref_book -q` passed 34/34. Early gates: fmt exit 0, source-shape exit 0, clippy exit 0, workspace tests exit 0.
- NIT 2 decision: no small exact coalescing change is safe. Carrying the rebuilt index across allocation/save without rereading would lose correct concurrent index updates because the counter lock is dropped between those phases; using the explicitly corruptible `refs-next` value as a generation token would weaken the corruption model, and holding the counter lock across rendering would broaden the critical section and interact with reentrant numbering. The recovery path therefore keeps allocation-time healing plus save-time revalidation. Its actual book-IO budget is `N_books + 3` reads and `3` writes for recovery + allocate + save (`5,3` for two pre-existing books), rather than the design's ideal `(2 + N_books, 2)`.
- Final no-live gate results on the round-3 implementation:
  - `cargo fmt --all -- --check`: exit 0, empty output.
  - `bash scripts/check-rust-file-size.sh`: exit 0, empty output.
  - `cargo clippy --locked --workspace --all-targets -- -D warnings`: exit 0. Tail:
    ```text
        Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.08s
    ```
  - `env -u TABREF_LIVE cargo test --locked --workspace`: exit 0. Tail:
    ```text
       Doc-tests tabref_page

    running 0 tests

    test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
    ```
  - `for i in $(seq 1 50); do cargo test --locked -p tabref --bin tabref ref_book -q || exit 1; done`: 50/50 iterations passed. Final tail:
    ```text
    iteration 50

    running 34 tests
    ..................................
    test result: ok. 34 passed; 0 failed; 0 ignored; 0 measured; 503 filtered out; finished in 0.18s
    ```
- No live Chrome was installed or run on this VM. The coordinator still needs to run the CI live suites listed in `.github/workflows/ci.yml` on the laptop.

## Round 4

- Started round 4 after merging `origin/feat/mirror-0.3` (now including #241, base head `d110c29`) into `fix/ref-counter-invariant`; the merge was clean and produced local merge commit `0609b11`. No live Chrome will be installed or run on this VM.
- Scope is exactly the two r3 MUST-FIX items: recovery must include readable legacy snapshot refmaps in its floor and fail closed when legacy state cannot be read, and corrupt-counter preview numbering must never collide with refs already present in the book/delta. The accepted two-fault stale-index limit remains documented and unfixed for 0.3.
- Next step: inspect `counter.rs`, `ref_book.rs`, and `reply/delta.rs`; add the two regression contracts; invert-check them on `600a7b32`; then implement only the scoped recovery-path and preview-numbering changes.
- Added round-4 regression coverage in `ref_book_legacy_recovery_tests.rs` and delta `collision_tests.rs`. On the pre-fix branch the three recovery tests fail with allocation `1` rather than floor `3`/fail-closed, and the delta regression reproduces the review exactly: `~ [e2 button Save (focused)]` and `+ [e2 button New]` instead of `~ [e1 ...]`/`+ [e2 ...]`.
- Formal invert check in a scratch worktree detached at `600a7b32` failed as required. `legacy_recovery`: exit 101, all 3 tests failed; key verbatim failures were `left: 1` / `right: 3` for both floor tests and `called Result::unwrap_err() on an Ok value: 1` for the unreadable-refmap test. `collision_tests`: exit 101; verbatim failure:
  ```text
  assertion `left == right` failed
    left: ["~ [e2 button Save (focused)]", "+ [e2 button New]"]
   right: ["~ [e1 button Save (focused)]", "+ [e2 button New]"]
  ```
  The scratch worktree was removed after the check.
- Next step: implement only the recovery-floor scan and the safe preview seeding/collision guard.
- Implemented the round-4 fixes. Counter recovery still returns through the validated fast path without scanning legacy state; once recovery is required it floors the rebuilt watermark from readable v0.3 books, valid index entries (unbounded only when the stored counter is absent/invalid), and every legacy `snapshots/<id>/refmap.json` vector length. Missing, unreadable, oversized, or unparseable legacy refmap state returns the existing `ref_counter_exhausted`-style error before any counter write. Preview books are seeded above known delta refs, in-memory refs, and the current tab's book entries; absent/invalid counters are validated/recovered before preview allocation, memory collisions are skipped, and `MAX_REF_NUMBER + 1` prints no new ref. Rewinding now restores the actual assigned number so skipped non-contiguous preview numbers remain correct.
- Validation so far: the three legacy recovery regressions pass, the delta collision regression passes, `cargo test --locked -p tabref --bin tabref ref_book -q` passes 37/37, `cargo test --locked -p tabref --bin tabref -q` passes 541/541, `cargo fmt --all -- --check` exits 0, and `bash scripts/check-rust-file-size.sh` exits 0. No live Chrome was installed or run.
- Next step: run clippy, the full workspace tests, both golden suites, and the 50x `ref_book` gate.
- Final round-4 no-live gate results after the clippy signature cleanup:
  - `cargo fmt --all -- --check`: exit 0, empty output.
  - `bash scripts/check-rust-file-size.sh`: exit 0, empty output.
  - `cargo clippy --locked --workspace --all-targets -- -D warnings`: exit 0. Tail:
    ```text
        Checking tabref-page v0.2.1 (/home/boxd/work/repo/crates/tabref-page)
        Checking tabref v0.2.1 (/home/boxd/work/repo/crates/tabref)
        Finished `dev` profile [unoptimized + debuginfo] target(s) in 13.58s
    ```
  - `env -u TABREF_LIVE cargo test --locked --workspace`: exit 0. Main binary passed 541/541; final tail:
    ```text
       Doc-tests tabref_page

    running 0 tests

    test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
    ```
  - `env -u TABREF_LIVE cargo test --locked -p tabref --test golden_replay --test golden_reply`: exit 0. Result lines: golden_replay 92/92 passed; golden_reply 89/89 passed.
  - `for i in $(seq 1 50); do cargo test --locked -p tabref --bin tabref ref_book -q || exit 1; done`: 50/50 iterations passed. Final tail:
    ```text
    iteration 50

    running 37 tests
    .....................................
    test result: ok. 37 passed; 0 failed; 0 ignored; 0 measured; 504 filtered out; finished in 0.21s
    ```
- No live Chrome was installed or run on this VM. The coordinator still needs to run the laptop live suites listed in `.github/workflows/ci.yml`.
- Known limit accepted for 0.3 and intentionally unfixed: a low counter together with a stale-but-clean index remains a two-independent-fault case in which a live ref can still be reissued.
