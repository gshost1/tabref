# v0.3 ref counter invariant worker report

Branch: `fix/ref-counter-invariant`
Base: `feat/mirror-0.3` (`bfa1163510d7660e6c1d598415b35fa2a47c2901`)

## Status

- Workspace prepared with `TMPDIR=/home/boxd/tmp`; no live Chrome will be run on this VM.
- Read the base `counter.rs`, `ref_book.rs`, `ref_book_tests.rs`, CI gates, and the rejected `fix/refbook-index-flake` test material.
- Implementation has not started yet.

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

Pending.

## Deviations from the design

None yet.
