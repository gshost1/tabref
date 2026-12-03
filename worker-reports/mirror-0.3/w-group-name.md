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
