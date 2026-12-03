# w-group-name checkpoint report

## 2026-12-03 initial
- Branch: `fix/mirror-container-group-name`, base `feat/mirror-0.3` at `d110c293`.
- Task: fix regression from #241 where a label-wrapped group control lost fallback group name `Category` in mirror projection.
- Constraints observed: no live Chrome on this VM; no benchmarks; no legacy changes; owned mirror files/tests only.
- Next: compare `engine/mirror/project.rs`, `engine/mirror/container.rs`, `engine/mirror/dom_control.rs` against legacy outline container/control naming behavior; add an offline regression through the mirror projection seam and invert-check it on `d110c293` before fixing.
