# Worker report: mirror delta insertion

## 2026-12-03 initial checkpoint

- Branch: `fix/mirror-delta-insertion`, base `feat/mirror-0.3` at `d110c293`.
- Task scope: classify inserted rows by insertion semantics, not document position; make rows-below match legacy exactly; add offline regressions for CMS combobox differences A and B.
- Environment: `TMPDIR=~/tmp`; no live Chrome or `TABREF_LIVE` tests will be run on this VM.
- Current state: repository inspection is starting; no product code changed yet.
