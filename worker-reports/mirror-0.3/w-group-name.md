# w-group-name checkpoint report

## 2026-12-03 initial
- Branch: `fix/mirror-container-group-name`, base `feat/mirror-0.3` at `d110c293`.
- Task: fix regression from #241 where a label-wrapped group control lost fallback group name `Category` in mirror projection.
- Constraints observed: no live Chrome on this VM; no benchmarks; no legacy changes; owned mirror files/tests only.
- Next: compare `engine/mirror/project.rs`, `engine/mirror/container.rs`, `engine/mirror/dom_control.rs` against legacy outline container/control naming behavior; add an offline regression through the mirror projection seam and invert-check it on `d110c293` before fixing.

## 2026-12-03 offline inversion
- Added `project_group_tests.rs`, projecting the live fixture shape through `Projection::project` with the forwarding label as a mirror `group` control and the nested textarea/select present.
- Invert result on the unfixed #241 logic: `cargo test --locked -p tabref-page container_group_label_keeps_its_fallback_name -- --nocapture` fails as expected with `left: Some("")` / `right: Some("Category")` at `project_group_tests.rs:126`.
- Static comparison so far: legacy only container-checks a control produced by `control_of`; the mirror-only forwarding-label group has no exact legacy DOM-control counterpart. Its `Category` name is mirror fallback text that already skips control contents and hidden/script/style text, but #241 clears it solely because the same nested controls make the label a container.

## 2026-12-03 narrow fix
- Root cause: `project.rs` treated the mirror fallback-derived forwarding-label group name as a redundant container-control AX name. The `<label>` is a container because its shown nested `textarea`/`select` are structural under the ported legacy container scan, so #241 cleared the fallback `Category` name even though that fallback had already excluded control contents, script/style text, and hidden text.
- Fix direction applied in `project.rs`: keep walking/projecting container children unchanged, but skip the container name-clearing step only when the control is a `<label>` whose mirror AX role is `group` and whose AX name is absent, which is exactly the case where `block_kind::control_name` derives the mirror fallback group name.
- Fixed-seam check: `cargo test --locked -p tabref-page container_group_label_keeps_its_fallback_name -- --nocapture` passes.
- #241 offline projection seam check: `cargo test --locked -p tabref-page engine::mirror::project:: --lib` passes all 11 tests, including both listbox unhide regressions that require empty listbox names followed by projected options.

## 2026-12-03 gates and exact-base inversion
- Exact-base inversion: in a disposable `git archive d110c293` source copy plus only the new offline test/module hook, `CARGO_TARGET_DIR=~/tmp/invert-target timeout 20m cargo test --locked -p tabref-page container_group_label_keeps_its_fallback_name -- --nocapture` exited nonzero as required. Failure tail: assertion at `project_group_tests.rs:126`, `left: Some("")`, `right: Some("Category")`, `test result: FAILED. 0 passed; 1 failed`.
- `cargo fmt --all -- --check`: pass, no output.
- `bash scripts/check-rust-file-size.sh`: pass, no output.
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: pass; tail ends `Checking tabref v0.2.1 (...)`, `Finished dev profile ... in 29.92s`.
- `cargo test --locked --workspace`: pass. Relevant tail: `container_group_label_keeps_its_fallback_name ... ok`; both #241 offline tests `removing_hidden_reprojects_listbox_options ... ok` and `removing_a_display_none_class_reprojects_listbox_options ... ok`; tabref-page lib result `618 passed; 0 failed; 1 ignored`; conformance result `30 passed; 0 failed`; live-named harnesses pass through their non-live early-return paths on this VM, including `live_mirror_engine` `57 passed; 0 failed; 1 ignored`; doc-tests pass.
- Coordinator laptop live checks still needed because live Chrome is forbidden here: `TABREF_LIVE=1 cargo test --locked -p tabref-page --test live_mirror_engine review::visibility::fallback_group_name_skips_control_contents_and_hidden_text -- --exact --nocapture` plus the mirror/legacy conformance commands already listed in the workflow.
