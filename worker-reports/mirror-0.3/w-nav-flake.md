# w-nav-flake: missing Navigated after mirror click

Branch fix/mirror-click-nav-event off feat/mirror-0.3 (d110c293). Laptop, Opus, single session.

## Log
- Started. Reading settlement.rs, methods.rs, events.rs. c16 is a plain `<a href=/next>` click, c25 a sync `location.href` in onclick, round_one a 30 ms setTimeout nav: two of the three are not "late" navigations, so the late window alone can't explain them.
- Repro (base d110c293, mirror, 8 busy-loop CPU burners, 30 runs each): c16 5/30 fail, c25 1/30, round_one 30 ms 0/30 in isolation.
- Evidence (temporary NAVDBG eprintln tracing in settle/act, not committed): every failure (4 c16 + 1 c25 in the traced 20) has the same shape. The click dispatches, Chrome emits frameScheduledNavigation/frameStartedNavigating, then the first settle `sync` fails with CDP -32000 `Inspected target navigated or closed` from Runtime.evaluate. `read_can_keep_delivery` didn't know that message, so `run_settle` returned `Capped` straight away (settle ~31 ms) before `Page.frameNavigated`: no Navigated event, and `synced.is_err()` made `changes = Gone` (the c16 actions.rs:240 "must report a ChangeSet" panic).
- Not a timing window: LATE_NAVIGATION/TURN_CAP never came into play in the failing runs. Legacy doesn't hit it because it never issues mirror coverage reads during settle.
- Fix: `missing_context` (mirror/uninstall.rs) also matches `Inspected target navigated or closed`, the same meaning as "Execution context was destroyed". Settle then refreshes and keeps waiting for the commit. A real close still fails the next sync via the detached-session/target-gone check. Unit test added in delivery_tests.rs.
- After (same load, 20 runs each): c16 0/20, c25 0/20, round_one 0/20.
