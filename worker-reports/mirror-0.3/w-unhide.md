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
- Pending.

## Gate log
- Pending.

## Coordinator live checks
- Pending.
