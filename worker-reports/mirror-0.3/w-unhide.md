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
- Full gates pending.

## Coordinator live checks
- Pending.
