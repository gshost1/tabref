# Offline conformance fixtures

`streams/nested-moves` exercises replay of nested moves, but its order also follows document order. It does not independently test `check_order`'s added-parent or added-anchor, moved-anchor, or nested-move dependency rules.
