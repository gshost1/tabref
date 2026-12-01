# W1c: three LegacyEngine parity gaps

## Capture setup

- Direct CLI: 0.2 path built from `feat/mirror-0.3` at `5cc2d449d31859cefeb18b90d98452632c9f47d5`.
- Engine driver: linked against `tabref-core`, `tabref-cdp`, and `tabref-page` built on `feat/engine-calls-2` at `5f5ff9b6435ad68cca4e320f2797f5f890d82421`. Those crates match the branch's E1f merge `9b39bbb0e8427299ec6ee724eafba3cf28fa238b`.
- Each comparison used fresh headless Chrome (`--headless --no-sandbox --remote-debugging-port=0`, fresh profile) with the fixture loaded as a `data:text/html,` URL. Both sides connected to the same browser through a local CDP recording proxy at `$WS`. `TABREF_NO_DAEMON=1`, `TABREF_HOME=$STATE` (fresh per pair); `TABREF_ENGINE`, `TABREF_REFS`, and `TABREF_CDP` unset. The driver uses no daemon.
- Before recording, `tabref --cdp "$WS" see` wrote the RefMap; `$SNAPSHOT` is its ID. Setup JavaScript was run before each side and is outside the trace. The state directory, snapshot ID, and WebSocket URL are placeholders in the commands below. The ephemeral numbers and popup IDs in the receipts are from the capture.
- `legacy-driver` below names the raw engine probe, **not** a tabref CLI renderer. Its arguments are WebSocket URL, RefStore directory, short ref, action selector, and action timeout in ms. It attaches to the opener with Page and lifecycle events enabled, adopts that session in `LegacyEngine`, binds the selected snapshot entry, and calls `Engine::act` with `Target::Id`, default engine config, no download folder, and `ActOptions { follow_late_navigation: false }`. It prints the raw report fields and any error to stderr. For popup handoff it then attaches to the reported popup ID on the same connection to model the surface taking over. The traces include that handoff and list **every outgoing CDP method, in order**, excluding setup/cleanup and incoming events.

## 1. Popup handoff: ref click and fill

**Popup-only parity was demonstrated in W1d for adopted sessions without a download directory.** The
actual 0.2 CLI adapter, unlike the raw driver below, matches the ordered trace,
attachment counts, and receipts for click and fill in both daemon modes.
W1e also preserves opener navigation parity; see section 4.

Page HTML (loaded as one line):

```html
<label>Field <input value=stored></label><label>Choice <select><option>First</option><option>Second</option></select></label><label>Flag <input type=checkbox></label><button>Button</button><div id=box style="height:40px;overflow:auto"><button id=anchor>Anchor</button><div style="height:8000px"></div></div>
```

Before each side, restore the input to `stored`, select the first option, clear the checkbox, blur the active element, reset `box.scrollTop` to 0, and delete any `box.scrollBy` override. Install the following capturing handler via `tabref --cdp "$WS" js`, with EVENT/SELECTOR set to `click`/`button` for click and `input`/`input` for fill (replace any previous handler first). Close the direct CLI's popup before the engine run.

```js
window.testHandler && document.removeEventListener(window.testEvent, window.testHandler, true);
window.testEvent = 'EVENT';
window.testHandler = e => {
  if (e.target.matches('SELECTOR')) {
    document.removeEventListener(window.testEvent, window.testHandler, true);
    window.open('about:blank', '_blank');
  }
};
document.addEventListener(window.testEvent, window.testHandler, true);
true
```

The direct CLI makes the popup current and snapshots it. The engine reports its ID but does not hand back its session. The driver's handoff adds a third `Target.attachToTarget` (the popup again); the direct CLI issues two (opener and popup). Neither sends an explicit detach in these traces.

### Click

```sh
tabref --cdp "$WS" --timeout 5000 click e6
W1B_SNAPSHOT="$SNAPSHOT" legacy-driver "$WS" "$STATE" e6 click 5000
```

**Direct 0.2 — exit 0**

stdout:

```text
warning: port 42613 is held by "node" (pid 1634600), not by a Chrome of this user; tabref attached only because --cdp names it
clicked e6 button "Button"
opened a new tab, now the current tab
page "about:blank" about:blank
-- 0 lines, 0 chars, all shown
```

stderr: empty.

CDP methods:

```text
Target.getTargets
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Page.getFrameTree
Accessibility.getPartialAXTree
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Browser.setDownloadBehavior
Network.enable
Page.getFrameTree
Runtime.evaluate
Target.setDiscoverTargets
Page.getFrameTree
DOM.scrollIntoViewIfNeeded
Page.getLayoutMetrics
DOM.getContentQuads
DOM.getNodeForLocation
Input.dispatchMouseEvent
Input.dispatchMouseEvent
Runtime.evaluate
Network.disable
Runtime.evaluate
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Runtime.evaluate
Target.setAutoAttach
Page.getFrameTree
DOMSnapshot.captureSnapshot
Accessibility.getFullAXTree
Target.setAutoAttach
Target.getTargetInfo
Page.getLayoutMetrics
```

**Engine driver — exit 0**

stdout: empty.

stderr:

```text
probe new_tab=Some("2F55A8A8B02B1CD96958E66129D6C75C") point=Some((418.9453125, 19.5)) scroll_head=None
surface attach to recovered popup 2F55A8A8B02B1CD96958E66129D6C75C
```

CDP methods:

```text
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Page.getFrameTree
Accessibility.getPartialAXTree
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Browser.setDownloadBehavior
Network.enable
Page.getFrameTree
Runtime.evaluate
Target.setDiscoverTargets
Page.getFrameTree
DOM.scrollIntoViewIfNeeded
Page.getLayoutMetrics
DOM.getContentQuads
DOM.getNodeForLocation
Input.dispatchMouseEvent
Input.dispatchMouseEvent
Runtime.evaluate
Network.disable
Runtime.evaluate
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Runtime.evaluate
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
```

### Fill

```sh
tabref --cdp "$WS" --timeout 5000 fill e1 new
W1B_SNAPSHOT="$SNAPSHOT" legacy-driver "$WS" "$STATE" e1 fill 5000
```

**Direct 0.2 — exit 0**

stdout:

```text
warning: port 36393 is held by "node" (pid 1634771), not by a Chrome of this user; tabref attached only because --cdp names it
filled e1 textfield "Field" "stored" -> "new"
opened a new tab, now the current tab
page "about:blank" about:blank
-- 0 lines, 0 chars, all shown
```

stderr: empty.

CDP methods:

```text
Target.getTargets
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Page.getFrameTree
Accessibility.getPartialAXTree
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Browser.setDownloadBehavior
Network.enable
Page.getFrameTree
Runtime.evaluate
Target.setDiscoverTargets
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Input.insertText
Runtime.callFunctionOn
Runtime.releaseObject
Runtime.evaluate
Network.disable
Runtime.evaluate
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Runtime.evaluate
Target.setAutoAttach
Page.getFrameTree
DOMSnapshot.captureSnapshot
Accessibility.getFullAXTree
Target.setAutoAttach
Target.getTargetInfo
Page.getLayoutMetrics
```

**Engine driver — exit 0**

stdout: empty.

stderr:

```text
probe new_tab=Some("8D59FB7240536E34BBDBEE27EA9A9921") point=None scroll_head=None
surface attach to recovered popup 8D59FB7240536E34BBDBEE27EA9A9921
```

CDP methods:

```text
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Page.getFrameTree
Accessibility.getPartialAXTree
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Browser.setDownloadBehavior
Network.enable
Page.getFrameTree
Runtime.evaluate
Target.setDiscoverTargets
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Input.insertText
Runtime.callFunctionOn
Runtime.releaseObject
Runtime.evaluate
Network.disable
Runtime.evaluate
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Runtime.evaluate
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
```

## 2. Scroll into view: delivery status and hint

**Resolved in W1d for adopted main-target refs.** The CLI renders the legacy
error and hint for a node without a rendered box; both daemon modes match
the direct receipt and CDP trace.

Same page HTML as section 1, with this replacement for the anchor (no popup handler):

```html
<button id=anchor aria-label=Anchor style="display:contents"></button>
```

The accessibility snapshot names the anchor, but its lack of a rendered box makes `DOM.scrollIntoViewIfNeeded` fail. The direct CLI suggests refreshing the snapshot; the engine marks the action delivered and warns against repeating it.

### Receipts and traces

```sh
tabref --cdp "$WS" --timeout 1000 scroll e7
W1B_SNAPSHOT="$SNAPSHOT" legacy-driver "$WS" "$STATE" e7 into 1000
```

**Direct 0.2 — exit 1**

stdout: empty.

stderr:

```text
warning: port 45787 is held by "node" (pid 1634947), not by a Chrome of this user; tabref attached only because --cdp names it
error ACTION_FAILED (cdp_node_not_rendered): DOM node 21 has no rendered box to act on
detail: Node does not have a layout object
hint: The element may be hidden or detached from layout; refresh the snapshot
```

CDP methods:

```text
Target.getTargets
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Page.getFrameTree
Accessibility.getPartialAXTree
Page.getFrameTree
DOM.scrollIntoViewIfNeeded
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
```

**Engine driver — exit 1**

stdout: empty.

stderr:

```text
probe new_tab=None point=None scroll_head=None
error ACTION_FAILED (cdp_node_not_rendered): the action was delivered, but DOM node 21 has no rendered box to act on
detail: Node does not have a layout object
hint: Do not repeat it; run tabref snap or tabref tabs to see where it led
```

CDP methods:

```text
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Page.getFrameTree
Accessibility.getPartialAXTree
Page.getFrameTree
DOM.scrollIntoViewIfNeeded
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
```

## 3. Scroll until: cap versus end of scroll

**Resolved for page and eligible main-target ref loops.** E1h fixed the cap
receipt. E1k (#218) isolated the live trace differences to deadline timing;
the scripted tests now compare the CLI route against direct 0.2 for both
normal stop modes and the removed-anchor time cap.

In the original live probes, on a normal
element-container run, the experimental adapter printed the same receipt
but omitted one `Page.getFrameTree → DOM.resolveNode →
Runtime.callFunctionOn → Runtime.releaseObject` group before
`Network.disable`. The same difference occurred for `--to-end`.
In the removed-anchor cap probe the candidate instead added
`Runtime.callFunctionOn → Runtime.releaseObject → Page.getFrameTree →
DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject` before
`Network.disable`, with the same receipt.

Use the page HTML in section 1 unchanged (no popup handler). Before each side, reinsert the anchor if the previous run removed it, reset `box.scrollTop` to 0, and install the following override via `tabref --cdp "$WS" js`:

```js
window.savedAnchor = document.getElementById('anchor');
box.scrollBy = function (...opts) {
  HTMLElement.prototype.scrollBy.apply(this, opts);
  savedAnchor.remove();
};
true
```

The driver passes `ScrollTo::Until { text: "Never present", dx: 0., dy: 600. }`. After two steps with no match, the direct CLI reports a time cap; the raw engine result says `capped: false, end_confirmed: true`. Both exit zero. The lists below are the calls from this capture, including repeated loop and polling calls.

### Receipts and traces

```sh
tabref --cdp "$WS" --timeout 350 scroll down e7 --until 'Never present'
W1B_SNAPSHOT="$SNAPSHOT" legacy-driver "$WS" "$STATE" e7 until 350
```

**Direct 0.2 — exit 0**

stdout:

```text
warning: port 36801 is held by "node" (pid 1635124), not by a Chrome of this user; tabref attached only because --cdp names it
"Never present" is not on the page after 2 scrolls; stopped at the time cap (8 s or session deadline); more may load
```

stderr: empty.

CDP methods:

```text
Target.getTargets
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Page.getFrameTree
Accessibility.getPartialAXTree
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Network.enable
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
Network.disable
```

**Engine driver — exit 0**

stdout: empty.

stderr:

```text
probe new_tab=None point=None scroll_head=Some(LegacyScrollHead { steps: 2, found: false, capped: false, end_confirmed: true })
```

CDP methods:

```text
Target.attachToTarget
Runtime.runIfWaitingForDebugger
Page.enable
Page.setLifecycleEventsEnabled
Page.getFrameTree
Accessibility.getPartialAXTree
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Network.enable
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Page.getFrameTree
DOM.resolveNode
Runtime.callFunctionOn
Runtime.releaseObject
Network.disable
```

## 4. Watched actions: duplicate navigation lookup

**Resolved by E1i (#213):** the 0.2 adapter sets `ActOptions.report_navigation_event: false`.
The direct fixtures exercise same-document click navigation and popup click/fill
in both daemon modes, including their ordered CDP calls and attachment counts.

**Original engine ask:** expose a public option to suppress engine navigation event
reporting *and the CDP read used only to build that event*. Preserve
`LegacyReport.settle`, `page`, `new_tab`, and `late` (including the page
read used for a followed late navigation). The 0.2 surface renders navigation
from these receipt fields and does not consume `ActionOutcome.events`.
Ignoring the navigation event already prevents a duplicate line, but cannot
undo the extra browser call made before the outcome is returned.

Repro: use the page HTML and reset procedure in section 1. Instead of opening
a popup, the capturing handler removes itself and calls
`history.pushState(null, '', '#moved')`. The event/selector pairs are
click/button, dblclick/button, mousemove/button, keydown/input, input/input
(type and fill), change/select, change/input[type=checkbox], and focus/input.
Use `--cdp "$WS" --timeout 5000`, a fresh no-daemon connection, and the same
snapshot for both commands. Left: direct 0.2 build from `25a02fb4`. Right:
`a3f2be6` CLI with the W1d adapter and the untouched base engine. Run
`click e6`, `double-click e6`, `hover e6`, `press Enter e1`,
`type e1 new`, `fill e1 new`, `select e2 Second`, `check e5`,
and `focus e1` with the respective handler.

In every pair, both exit **0** and produce empty stderr. Stdout is byte-identical:
the shared proxy-owner warning, then the command-specific line below, then
`-> <page-url>#moved` (where `<page-url>` is section 1's data URL), each with a
newline. Both traces have one explicit attach and no explicit detach. From the
engine code, the extra lookup feeds one internal `Event::Navigated`
(the event URL has its fragment stripped by `redact_url`); the direct path
does not produce that engine event. The event is not printed by the candidate
CLI. The browser transition and method lists, not the internal event payload,
were measured in this probe. Non-final batch click, double-click and press
with the same handler also reproduced the one-lookup delta without a receipt
delta. The same-document case does not require late follow, so limiting the
fallback to non-final batch steps would leave a regression in single commands.

### `click`

`clicked e6 button "Button"`

Direct: Target.getTargets → Target.attachToTarget → Runtime.runIfWaitingForDebugger → Page.enable → Page.setLifecycleEventsEnabled → Page.getFrameTree → Accessibility.getPartialAXTree → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Browser.setDownloadBehavior → Network.enable → Page.getFrameTree → Runtime.evaluate → Target.setDiscoverTargets → Page.getFrameTree → DOM.scrollIntoViewIfNeeded → Page.getLayoutMetrics → DOM.getContentQuads → DOM.getNodeForLocation → Input.dispatchMouseEvent → Input.dispatchMouseEvent → Runtime.evaluate → Runtime.evaluate → Runtime.evaluate → Network.disable → Runtime.evaluate → Target.setAutoAttach → Page.getFrameTree → DOMSnapshot.captureSnapshot → Accessibility.getFullAXTree → Target.setAutoAttach → Target.getTargetInfo

Engine-backed CLI: same list with `Target.getTargetInfo` inserted after call 28 (`Runtime.evaluate`) and before call 29 (`Target.setAutoAttach`).

### `double-click`

`double-clicked e6 button "Button"`

Direct: Target.getTargets → Target.attachToTarget → Runtime.runIfWaitingForDebugger → Page.enable → Page.setLifecycleEventsEnabled → Page.getFrameTree → Accessibility.getPartialAXTree → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Browser.setDownloadBehavior → Network.enable → Page.getFrameTree → Runtime.evaluate → Target.setDiscoverTargets → Page.getFrameTree → DOM.scrollIntoViewIfNeeded → Page.getLayoutMetrics → DOM.getContentQuads → DOM.getNodeForLocation → Input.dispatchMouseEvent → Input.dispatchMouseEvent → Input.dispatchMouseEvent → Input.dispatchMouseEvent → Runtime.evaluate → Runtime.evaluate → Runtime.evaluate → Network.disable → Runtime.evaluate → Target.setAutoAttach → Page.getFrameTree → DOMSnapshot.captureSnapshot → Accessibility.getFullAXTree → Target.setAutoAttach → Target.getTargetInfo

Engine-backed CLI: same list with `Target.getTargetInfo` inserted after call 30 (`Runtime.evaluate`) and before call 31 (`Target.setAutoAttach`).

### `hover`

`hovered e6 button "Button"`

Direct: Target.getTargets → Target.attachToTarget → Runtime.runIfWaitingForDebugger → Page.enable → Page.setLifecycleEventsEnabled → Page.getFrameTree → Accessibility.getPartialAXTree → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Browser.setDownloadBehavior → Network.enable → Page.getFrameTree → Runtime.evaluate → Target.setDiscoverTargets → Page.getFrameTree → DOM.scrollIntoViewIfNeeded → Page.getLayoutMetrics → DOM.getContentQuads → DOM.getNodeForLocation → Input.dispatchMouseEvent → Runtime.evaluate → Runtime.evaluate → Runtime.evaluate → Network.disable → Runtime.evaluate → Target.setAutoAttach → Page.getFrameTree → DOMSnapshot.captureSnapshot → Accessibility.getFullAXTree → Target.setAutoAttach → Target.getTargetInfo

Engine-backed CLI: same list with `Target.getTargetInfo` inserted after call 27 (`Runtime.evaluate`) and before call 28 (`Target.setAutoAttach`).

### `press`

`pressed Enter in e1 textfield "Field"`

Direct: Target.getTargets → Target.attachToTarget → Runtime.runIfWaitingForDebugger → Page.enable → Page.setLifecycleEventsEnabled → Page.getFrameTree → Accessibility.getPartialAXTree → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Page.getFrameTree → DOM.focus → Browser.setDownloadBehavior → Network.enable → Page.getFrameTree → Runtime.evaluate → Target.setDiscoverTargets → Input.dispatchKeyEvent → Input.dispatchKeyEvent → Input.dispatchKeyEvent → Runtime.evaluate → Runtime.evaluate → Runtime.evaluate → Network.disable → Runtime.evaluate → Target.setAutoAttach → Page.getFrameTree → DOMSnapshot.captureSnapshot → Accessibility.getFullAXTree → Target.setAutoAttach → Target.getTargetInfo

Engine-backed CLI: same list with `Target.getTargetInfo` inserted after call 26 (`Runtime.evaluate`) and before call 27 (`Target.setAutoAttach`).

### `type`

`typed e1 textfield "Field" "stored" -> "storednew"`

Direct: Target.getTargets → Target.attachToTarget → Runtime.runIfWaitingForDebugger → Page.enable → Page.setLifecycleEventsEnabled → Page.getFrameTree → Accessibility.getPartialAXTree → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Browser.setDownloadBehavior → Network.enable → Page.getFrameTree → Runtime.evaluate → Target.setDiscoverTargets → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Input.insertText → Runtime.callFunctionOn → Runtime.releaseObject → Runtime.evaluate → Runtime.evaluate → Runtime.evaluate → Network.disable → Runtime.evaluate → Target.setAutoAttach → Page.getFrameTree → DOMSnapshot.captureSnapshot → Accessibility.getFullAXTree → Target.setAutoAttach → Target.getTargetInfo

Engine-backed CLI: same list with `Target.getTargetInfo` inserted after call 27 (`Runtime.evaluate`) and before call 28 (`Target.setAutoAttach`).

### `fill`

`filled e1 textfield "Field" "stored" -> "new"`

Direct: Target.getTargets → Target.attachToTarget → Runtime.runIfWaitingForDebugger → Page.enable → Page.setLifecycleEventsEnabled → Page.getFrameTree → Accessibility.getPartialAXTree → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Browser.setDownloadBehavior → Network.enable → Page.getFrameTree → Runtime.evaluate → Target.setDiscoverTargets → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Input.insertText → Runtime.callFunctionOn → Runtime.releaseObject → Runtime.evaluate → Runtime.evaluate → Runtime.evaluate → Network.disable → Runtime.evaluate → Target.setAutoAttach → Page.getFrameTree → DOMSnapshot.captureSnapshot → Accessibility.getFullAXTree → Target.setAutoAttach → Target.getTargetInfo

Engine-backed CLI: same list with `Target.getTargetInfo` inserted after call 27 (`Runtime.evaluate`) and before call 28 (`Target.setAutoAttach`).

### `select`

`selected e2 combobox "Choice" "First" -> "Second"`

Direct: Target.getTargets → Target.attachToTarget → Runtime.runIfWaitingForDebugger → Page.enable → Page.setLifecycleEventsEnabled → Page.getFrameTree → Accessibility.getPartialAXTree → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Browser.setDownloadBehavior → Network.enable → Page.getFrameTree → Runtime.evaluate → Target.setDiscoverTargets → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Runtime.evaluate → Runtime.evaluate → Runtime.evaluate → Network.disable → Runtime.evaluate → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Target.setAutoAttach → Page.getFrameTree → DOMSnapshot.captureSnapshot → Accessibility.getFullAXTree → Target.setAutoAttach → Target.getTargetInfo

Engine-backed CLI: same list with `Target.getTargetInfo` inserted after call 29 (`Runtime.evaluate`) and before call 30 (`Page.getFrameTree`).

### `check`

`checked e5 checkbox "Flag"`

Direct: Target.getTargets → Target.attachToTarget → Runtime.runIfWaitingForDebugger → Page.enable → Page.setLifecycleEventsEnabled → Page.getFrameTree → Accessibility.getPartialAXTree → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Browser.setDownloadBehavior → Network.enable → Page.getFrameTree → Runtime.evaluate → Target.setDiscoverTargets → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → DOM.scrollIntoViewIfNeeded → Page.getLayoutMetrics → DOM.getContentQuads → DOM.getNodeForLocation → Input.dispatchMouseEvent → Input.dispatchMouseEvent → Runtime.callFunctionOn → Runtime.releaseObject → Runtime.evaluate → Runtime.evaluate → Runtime.evaluate → Network.disable → Runtime.evaluate → Target.setAutoAttach → Page.getFrameTree → DOMSnapshot.captureSnapshot → Accessibility.getFullAXTree → Target.setAutoAttach → Target.getTargetInfo

Engine-backed CLI: same list with `Target.getTargetInfo` inserted after call 36 (`Runtime.evaluate`) and before call 37 (`Target.setAutoAttach`).

### `focus`

`focused e1 textfield "Field"`

Direct: Target.getTargets → Target.attachToTarget → Runtime.runIfWaitingForDebugger → Page.enable → Page.setLifecycleEventsEnabled → Page.getFrameTree → Accessibility.getPartialAXTree → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Page.getFrameTree → DOM.describeNode → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Runtime.evaluate → Browser.setDownloadBehavior → Network.enable → Page.getFrameTree → Runtime.evaluate → Target.setDiscoverTargets → Page.getFrameTree → DOM.focus → Runtime.releaseObjectGroup → Runtime.evaluate → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Runtime.releaseObject → Runtime.evaluate → Runtime.evaluate → Runtime.evaluate → Network.disable → Runtime.evaluate → Page.getFrameTree → DOM.resolveNode → Runtime.callFunctionOn → Runtime.releaseObject → Runtime.releaseObjectGroup → Target.setAutoAttach → Page.getFrameTree → DOMSnapshot.captureSnapshot → Accessibility.getFullAXTree → Target.setAutoAttach → Target.getTargetInfo

Engine-backed CLI: same list with `Target.getTargetInfo` inserted after call 41 (`Runtime.evaluate`) and before call 42 (`Page.getFrameTree`).
