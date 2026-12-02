# w-unhide: mirror misses children after visibility unhide

## Status
- Branch: `fix/mirror-unhidden-subtree`, created from `origin/feat/mirror-0.3` at `a699d6cdf78a508583760d702dca4d6157b49f7b`.
- Environment: no live Chrome on this VM; investigation will use static reading and offline/unit seams only.
- Initial checkpoint: repository orientation complete; root-cause trace starting.

## Plan
1. Trace observer visibility gating and mutation invalidation.
2. Identify why removing visibility-hiding state does not re-read descendants.
3. Implement a class-level subtree refresh for visibility-affecting attribute/style changes.
4. Add offline regression coverage and invert-check it against `origin/feat/mirror-0.3`.
5. Add live conformance rows for coordinator/CI execution.
6. Run required non-live gates and report exact outputs.

## Findings
- Cause: mirror mutation replay already classifies visibility-affecting mutations for subtree refresh (`crates/tabref-page/src/engine/mirror/replay.rs:78-90`), and refresh expansion already visits descendants (`crates/tabref-page/src/engine/mirror/processing.rs:313-320`).
- The reproduced dropout is in projection: `crates/tabref-page/src/engine/mirror/project.rs:267-271` returns immediately for every control, so a container control such as `<ul role=listbox>` never projects its `<li role=option>` children. Legacy keeps container controls and clears their names (`crates/tabref-page/src/outline/outline_builder.rs:186-242`), which also explains the legacy `[e19 select]` versus mirror `[e19 select Categories]` difference.
- Fix direction: port legacy container-control semantics to mirror projection and keep the existing class-level visibility mutation invalidation covered by offline hidden/class mutation tests.

## Progress
- Added offline projection regressions for removing `hidden` and removing a `display:none` class. Both failed before the fix with only `("listbox", "Categories")` projected.
- Added mirror container-control projection parity with legacy: container controls keep walking children and print with an empty control name, so listbox options appear.
- Added live conformance rows `c28_removing_hidden_from_a_listbox_shows_its_options` and `c29_removing_a_display_none_class_shows_listbox_options`; here they compile and pass in non-live mode without Chrome.
- Invert-check: clean `origin/feat/mirror-0.3` plus only the new offline tests exits 101; both tests fail with left `[("listbox", "Categories")]` versus right `[("listbox", ""), ("option", "Announcements"), ("option", "Engineering")]`.

## Gate log
- `cargo test --locked -p tabref-page engine::mirror::project::tests --lib`: 2 passed after the fix.
- `cargo test --locked -p tabref-page --test conformance c28_removing_hidden_from_a_listbox_shows_its_options`: passed in non-live mode.
- `cargo test --locked -p tabref-page --test conformance c29_removing_a_display_none_class_shows_listbox_options`: passed in non-live mode.
- `cargo fmt --all -- --check`: exit 0, no output.
- `bash scripts/check-rust-file-size.sh`: exit 0, no output.
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: exit 0; tail ends `Checking tabref v0.2.1 (...)`, `Finished dev profile`.
- `cargo test --locked --workspace`: exit 0; tails include `test changes::c28_removing_hidden_from_a_listbox_shows_its_options ... ok`, `test changes::c29_removing_a_display_none_class_shows_listbox_options ... ok`, `test result: ok. 30 passed`, later workspace test tails all passing, and doc-tests passing.

## Coordinator live checks
Run on the laptop (never on this VM):

```sh
TABREF_LIVE=1 TABREF_ENGINE=legacy cargo test --locked -p tabref-page --features fault-inject --test conformance
TABREF_LIVE=1 TABREF_ENGINE=mirror cargo test --locked -p tabref-page --features fault-inject --test conformance
```

The new rows are `changes::c28_removing_hidden_from_a_listbox_shows_its_options` and `changes::c29_removing_a_display_none_class_shows_listbox_options`. They should agree on both engines: the unhidden listbox prints as an empty-named `listbox` control followed by its two `option` controls, and mirror replay applies before/after exactly.

## Remaining risk
- Live Chrome/CDP behavior was not run here by instruction. The main residual risk is accessibility-tree timing or role details that the offline scripted seam cannot observe.
- The empty printed listbox name intentionally matches the legacy reader's container-control behavior; the accessibility name remains in ref ordering because refs are read from AX separately.

## Coordinator live checks
- Pending.

## Round 2

### Status
- Starting head: `3a6e66de` on `fix/mirror-unhidden-subtree`; base is `origin/feat/mirror-0.3` at `a699d6c`.
- No live Chrome will be run on this VM. Round 2 uses static traces and offline tests only.
- Initial focus: Max MUST-FIX items in `container.rs`, then the coordinator's live findings for action-output delta classification and rows-below truncation.

### Round 2 plan
1. Carry rendered state down container scanning so `display:none`, `content-visibility:hidden`, and missing layout suppress descendants structurally, while `visibility:hidden` remains overridable like legacy layout.
2. Add regression coverage for structure and text inside unrendered subtrees.
3. Port legacy `<summary>` heading detection to semantic role headings, including first-token case normalization, with a non-vacuous sibling test.
4. Trace the action delta path that classifies the opened combobox listbox as a hidden-part change and compare it with legacy's full-view decision.
5. Trace mirror rows-below accounting after the 18 visible options and match legacy's no-extra-row behavior.
6. Strengthen c28/c29 delta assertions to exact added records.
7. Invert-check new offline tests on `3a6e66de`, run non-live gates, and provide laptop-only live checks.

### Round 2 progress
- Repository state verified clean at the requested head; investigation starting.
- Implemented carried rendered state in `container.rs`: `display:none`, `content-visibility:hidden`, and missing mirror layout facts suppress the whole descendant scan; `visibility` remains per-element so descendants can override it. Long-text container detection now uses the same visibility walk.
- Implemented `<summary>` semantic heading detection in `container.rs`: first role token, ASCII case-normalized, with tag headings retained.
- Added offline projection regressions for hidden structure, hidden long text, `content-visibility:hidden`, missing layout facts, visibility override, and summary role headings. `cargo test --locked -p tabref-page engine::mirror::project::tests --lib`: 8 passed.
- Strengthening c28/c29 assertions to verify the exact added listbox subtree rather than only non-empty records.
- Finding 3 cause reproduced offline: a transparent anonymous wrapper is not itself printed, so `cut_regions` records it as a one-node cut; the delta classifier then treated an addition to that wrapper as hidden. The regression initially produced exactly `… 1 change in parts not shown: tabref see --all`.
- Finding 3 fix in `crates/tabref/src/view/v03/reply/delta/records.rs`: `Added` records are classified by the added item's document position, not by whether their transparent parent wrapper had a printed row. Offline regression passes.
- Finding 4 cause: mirror row refresh scans every DOM `<ul>`/`<ol>`/`<dl>`/`<table>`, including ARIA listbox popups. The combobox popup therefore gets a rows-below count even though legacy does not report one for that control-popup surface.
- Finding 4 fix in `crates/tabref-page/src/engine/mirror/rows.rs`: exclude first-token role `listbox` (case-normalized) from mirror row collections; offline seam test passes.
- Invert-check on detached `3a6e66de` with only the new offline tests copied in:
  - `cargo test --locked -p tabref-page engine::mirror::project::tests --lib` exited 101. Five intended regressions failed: hidden structure, hidden long text, content-visibility, missing layout, and summary role heading. The visibility-override and first-token negative guards passed, as expected.
  - `cargo test --locked -p tabref an_added_child_of_a_transparent_wrapper` exited 101 and produced exactly `… 1 change in parts not shown: tabref see --all`, matching the coordinator's mirror symptom.
  - The listbox rows guard has no equivalent pre-fix offline seam because the helper/filter itself is the new seam; it is covered on the fixed branch by `engine::mirror::rows::tests::listbox_popups_are_not_row_collections` and needs the live coordinator check below.
- Fixed-branch targeted results:
  - `cargo test --locked -p tabref-page engine::mirror::project::tests --lib`: 9 passed.
  - `cargo test --locked -p tabref-page engine::mirror::rows::tests --lib`: 1 passed.
  - `cargo test --locked -p tabref an_added_child_of_a_transparent_wrapper`: passed.
  - c28/c29 were compile-checked through the non-live conformance harness only; those non-live passes are not evidence because the tests return without `TABREF_LIVE`.
- Final non-live gates:
  - `cargo fmt --all -- --check`: pass, no output.
  - `bash scripts/check-rust-file-size.sh`: pass, no output.
  - `cargo clippy --locked --workspace --all-targets -- -D warnings`: pass (`Finished dev profile`).
  - `cargo test --locked --workspace`: pass; tail includes 57 passed in `live_mirror_engine`, 5 passed in `live_page`, 2 passed in `live_upload`, 6 passed in `live_upload_bounds`, and doc-tests pass. These live-named harnesses ran their non-live early-return paths on this VM.
- Coordinator live checks still needed on the laptop (no Chrome was run here):
  1. `TABREF_LIVE=1 TABREF_ENGINE=legacy cargo test --locked -p tabref-page --features fault-inject --test conformance`
  2. `TABREF_LIVE=1 TABREF_ENGINE=mirror cargo test --locked -p tabref-page --features fault-inject --test conformance`
  3. Release-build bench CMS reproduction on `/cms/posts/<id>/edit` with `--format 0.3` and `TABREF_ENGINE=mirror`: click the Category combobox; expected action output prints the opened options rather than `parts not shown`, and `see` must not print a rows-below line after the 18 already-listed options. Capture `worker-reports/mirror-0.3/boxd/local-241-live.log`.
