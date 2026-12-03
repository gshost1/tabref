# w-nav-flake: missing Navigated after mirror click

Branch fix/mirror-click-nav-event off feat/mirror-0.3 (d110c293). Laptop, Opus, single session.

## Log
- Started. Reading settlement.rs, methods.rs, events.rs. c16 is a plain `<a href=/next>` click, c25 a sync `location.href` in onclick, round_one a 30 ms setTimeout nav: two of the three are not "late" navigations, so the late window alone can't explain them.
