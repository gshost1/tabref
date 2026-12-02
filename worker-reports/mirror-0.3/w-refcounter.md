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

Pending.

## Gate results

Pending.

## Deviations from the design

None yet.
