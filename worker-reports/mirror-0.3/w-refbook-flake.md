# w-refbook-flake checkpoint report

## Checkpoint 1: setup and initial analysis

- Branch: `fix/refbook-index-flake`, initially exactly at `origin/feat/mirror-0.3` (`1247a79f05b62d6a13f01c8976f6bc7208248aa7`).
- Owned implementation files under inspection: `crates/tabref/src/view/v03/ref_book.rs`, `crates/tabref/src/view/v03/ref_book_tests.rs`, `crates/tabref/src/view/v03/counter.rs`.
- The caller-state store has mtime-keyed state reuse, but the ref-book index and per-tab books are read directly through `read_book_bytes`; no evidence yet that the caller-state cache is on this path.
- Atomic renames are used for book/index/counter writes. Readers open the final path and read from that descriptor, so a same-thread rename visibility problem is not apparent.
- Important dependency found: `RefIndex::load` validates index numbers against the global `refs-next` counter (`n < next`). Per-tab books now carry their own `next`, but index validation still depends on the global counter file.
- Important test isolation risk found: `ref_book_tests.rs` names every temporary state directory `tabref-v03-<pid>-<SystemTime nanos>`. There is no process-local atomic discriminator, so simultaneous or rapid `State::new()` calls can collide on platforms with coarse clock granularity. One existing test intentionally removes `refs-next`; if it shares a directory with the flaky test, the index can be rewritten correctly and then still be sanitized to empty because number 1 is not below the missing counter's default value of 1. This matches the observed `Err(StaleRef)` exactly.
- Next: prove the missing-counter mechanism deterministically, assess whether collision alone explains the macOS-only scheduling dependency, and fix both the production invariant and test isolation if both are implicated.
