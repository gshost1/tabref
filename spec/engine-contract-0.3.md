# Engine ⇄ surface contract, tabref 0.3

Status: v3 (2026-11-30), folds in the engine, surface and gates lead reviews
(`worker-reports/mirror-0.3/lead-{engine,surface,gates}.md`) and agent-data-gen's §4 review
(`agent-data-gen-section4.md`); finding ids in brackets (E- engine, B/N surface, G- gates, ADG-).
Owner: the 0.3 orchestrator. Changes go through the orchestrator only; each change bumps
`CONTRACT_VERSION` and is announced to all three leads.

## 1. The seam

- **Engine** (`tabref-page`, `tabref-cdp`, the daemon's engine state): reads pages, keeps the page
  model, acts, waits, records events. Never prints, never assigns a ref (`e4`), never returns
  user-facing text: it returns codes and details only [N6].
- **Surface** (`tabref` crate: CLI, view, output, daemon protocol): turns models, changes and events
  into text or JSON, assigns refs, applies budgets and cuts, owns every message string and
  `--format 0.2`. Message and suggestion text per code lives in `spec/format-*.md`.
- **Contract types** live in `tabref-core::contract` (both crates depend on core). `Locator`, `Word`,
  `ScopeKind`, `SkippedFrame`, `FrameSkipReason`, `FrameStats`, `BlockKind`, `Deadline` move to core
  unchanged [E-F6].
- `tabref-core::contract` also holds one pure `fn apply(&PageModel, &ChangeSet) -> Result<PageModel,
  ApplyError>`, the single reading of records shared by engine, surface and tests [G-F1].
- One trait, `Engine`, two implementations: `LegacyEngine` (adapter over 0.2 code, built first) and
  `MirrorEngine`. Trait calls are in-process; only their results cross the daemon socket, so results
  are `serde`, arguments need not be (`Deadline` is not) [E-F20].
- Selection: `TABREF_ENGINE=legacy|mirror`. The daemon picks the engine at start and reports it in
  `daemon status`; a client asking for a different engine restarts the daemon [E-F19].
  No daemon (Windows, `TABREF_NO_DAEMON`, daemon can't start): always `LegacyEngine`, full view on
  every look [N7].
- Default stays `legacy` until §10.5 passes; the flip happens in the PR that passes it. LegacyEngine
  stays in 0.3 for `--format 0.2` and as fallback, and is deleted in 0.4 [G-F15].
- `EngineConfig { settle: SettleConfig, record_cap, history_versions, event_cap, request_cap,
  node_budget_per_frame }` is passed at construction; defaults below; tests use small values [G-F3].
- Recording hook: `TABREF_ENGINE_RECORD=<dir>` makes an engine write `model-<v>.json`,
  `changes-<from>-<to>.json` and `events.jsonl` for every version. "Recorded streams" in §10 are such
  directories, committed under `crates/tabref-page/tests/conformance/streams/` [G-F7].

## 2. Identity

- `NodeId(u64)` names a **model node** (block, control, text run, break), not an element. One element
  backs at most one Block and one Control; when it backs both, each has its own id, and `Target::Id`
  of either acts on the element [E-F3].
- Ids are never reused: not within an engine instance, not across instances [E-F4].
  - MirrorEngine: high 24 bits = random salt per engine instance, low 40 bits = counter.
  - LegacyEngine: id = 64-bit hash of the element token (`target:frame:loader:backendNodeId`) plus
    node kind; stable across processes, changes with the document.
  - An id the engine does not hold is refused before delivery with `stale_ref`.
  - A re-inserted DOM node gets a new id. An id seen in `Removed` never appears again [G-F8].
- `StableKey { key: String, ambiguous: bool }`: `sk1:` + origin + path pattern (numeric, uuid and hex
  segments → `*`) + role + accessible name + structural anchors (landmark/heading/row). Controls
  always; `Block.stable: Option<StableKey>` for landmarks, headings and dialogs. Used by 0.4 flows;
  the surface shows it only in `--json` [E-F12].
- **Refs** (surface): one counter per tabref session that only grows and is kept on disk, as 0.2's
  `NEXT_NUMBER`. A number is never given to two elements, in any tab or across daemon restarts.
  0.3 format: a node gets its number the first time it is **printed** (print order), so printed refs
  stay dense; nodes never printed never use a number. `--format 0.2`: new nodes are numbered in
  `PageModel.ref_order` order, as 0.2. Both rules draw from the same counter. (Shared with deskref 2.0.)
  A ref the surface no longer maps fails with `stale_ref`; a ref from another tab with
  `ref_other_tab` [B2]. Keeping `StableKey → eN` on disk across restarts is allowed later, not
  required.
- `--format 0.2` is byte-identical to 0.2.1 under LegacyEngine. Under MirrorEngine it follows the
  same numbering rule; mirror's `ref_order` differs from 0.2's only around `aria-owns`, and the
  golden comparer for mirror renames refs by first appearance before comparing [B1, E-F5, G-F4].

## 3. Page model

```
PageModel { tab: TabId, version: u64, url, title, body: Block, dialogs: Block,
            ref_order: Vec<RefNode>, frames: Frames, truncated: Option<Truncation> }
Block     { id: NodeId, kind: BlockKind, items: Vec<Item>, key: Option<String>,
            label: Option<String>, stable: Option<StableKey>, rows_below: Option<u32> }
Item      = Text { id: NodeId, text: String } | Control(Control) | Break { id: NodeId } | Block(Block)
Control   { id: NodeId, stable: StableKey, role, name, href, value, states: Vec<String>,
            options: Vec<SelectOption>, clickable: bool, addressable: bool }
RefNode   { id: NodeId, role: String, name: Option<String> }
Frames    { stats: FrameStats, skipped: Vec<SkippedFrame> }
Truncation{ frames: Vec<{ frame: String, nodes_left: u32 }> }
```

- `dialogs` is a synthetic container Block (kind `BlockKind::Dialogs`, its own NodeId) whose items are the dialog
  blocks, so a dialog opening is `Added { parent: dialogs.id }` and an element lifted into an overlay
  is `Moved` [B8, E-F2].
- MirrorEngine keeps `Control.states` in canonical `STATE_ORDER`; LegacyEngine keeps 0.2's order (it never produces ChangeSets, so `apply` never sees its models).
- Text run ids anchor on the run's first DOM text node; a run that splits or merges is
  `Removed` + `Added` [E-F1].
- `ref_order`: every ref-able node in 0.2's order (accessibility pre-order, OOPIFs grafted at their
  owner), including nodes the outline never prints; `ref_count` in `--json` is its length [E-F5].
  MirrorEngine reads the full AX tree once per document (first view) and orders later additions by
  DOM order.
- `addressable`: the surface prints a ref only when true. Legacy: "had a 0.2 ref". Mirror: "act()
  can target it" [N2].
- `rows_below`: for a scrollable list or table, how many of its items lie past the scroll position
  when the engine can count them (rendered but off-screen); `None` when unknown (virtualized lists).
  The surface's "N more rows below" line uses it.
- `BlockKind::AlertDialog` (role `alertdialog`) is MirrorEngine's; LegacyEngine keeps mapping it to
  `Dialog`, as 0.2 does.
- Hidden text is not in the model; `search` (§6) covers it.
- `truncated`: MirrorEngine caps at `node_budget_per_frame` (default 20,000 model nodes) and says what
  it left out. LegacyEngine keeps its time budgets and reports what it can [E-F14]. Print budgets
  and cut markers belong to the surface.
- Equality is the derived `PartialEq`, `version` included.

### Shared look

`Engine::look_shared` takes the same arguments as `look` (§6) and returns
`SharedLook { model: Arc<PageModel>, since: Option<Since> }`. The engine can retain and reuse the
same full-page model allocation across unchanged calls. Scoped results are not cached. Callers
must not mutate the shared model; make a private copy before editing a view. For the same tab,
scope, and model version, `look_shared` and `look` return equal models. The default implementation
wraps `look` without caching it.

## 4. Changes

```
Since     = Changes(ChangeSet) | Gone
ChangeSet { from: u64, to: u64, navigated: bool, overflow: bool, coverage: Coverage,
            churn: Vec<NodeId>, records: Vec<Change> }
Coverage  { unread_frames: u32, unchecked_elements: u32 }
Change    = Added    { parent: NodeId, after: Option<NodeId>, item: Item }
          | Removed  { id: NodeId, item: Item }              // the item at removal [B5]
          | Moved    { id: NodeId, parent: NodeId, after: Option<NodeId> }
          | Text     { id: NodeId, old: String, new: String }
          | Value    { id: NodeId, old: Option<String>, new: Option<String> }
          | States   { id: NodeId, added: Vec<String>, removed: Vec<String> }
          | Replaced { id: NodeId, item: Item }              // Text or Control, any other field [B4]
          | BlockMeta{ id: NodeId, kind: BlockKind, key: Option<String>, label: Option<String>, rows_below: Option<u32>,
                       stable: Option<StableKey> }
          | Meta     { frames: Frames, truncated: Option<Truncation>, ref_order: Vec<RefNode> }
          | Title    { old: String, new: String }
          | Url      { old: String, new: String }
```

- **Reading records:** `after: None` = first child. `Added` carries only nodes new to the model; an
  `Added` Block carries its subtree and no separate records follow for its children. A node already
  in the model enters a new parent only by `Moved` [E-F2]. `Replaced` never targets a Block
  (use `BlockMeta`). Compare `Removed.item` with the item at the moment of removal in `apply`.
  `Meta` appears at most once per set, last.
- **Invariant:** for every ChangeSet with `navigated == false && overflow == false`,
  `apply(model(from), set) == model(to)` [G-F1].
- **Net change:** `changes_since` returns the net change over the range: at most one
  Text/Value/States/Replaced per id (first old, last new); a node added and removed inside the range
  is left out. `overflow: true` (records empty) when the net set for the range exceeds `record_cap`
  (default 2,000) [B7].
  A `Removed` block takes its whole subtree; a set never also removes a node inside it (`NestedRemoval`),
  unless that node, or a node between it and the block, leaves the block by a `Moved` in the same set.
- **Versions** only grow for the life of the engine instance, across navigations. `version` bumps once
  per applied batch; a no-op batch (same text written back) bumps nothing [G-C7, N7].
- **Gone vs navigated:** a version from an earlier document of the tab → `Changes { navigated: true,
  records: [] }`. `Gone` only for a version this instance never issued (salt mismatch, restart) or one
  older than history (`history_versions`, default 64; history is bounded by versions only, so a range
  inside history with too many net records is `overflow`, not `Gone`) [G-F2, E-F13].
  With current version c, `changes_since(v)` answers for c - history_versions <= v <= c (v == c gives an empty set) and returns `Gone` for v < c - history_versions; with the default 64, c - 64 is the oldest answerable version.
- **Order is fixed** so recordings replay byte for byte: dependencies first (a `Moved` out of a block
  precedes its `Removed`; a parent's `Added` precedes anything placed in it; a record placed `after` an
  anchor that is itself removed precedes that `Removed`; an anchor that survives creates no tie to it). Independent records sort
  by the affected node's document order (body before dialogs), using the old model (`from`) for
  `Removed` and the new model (`to`) for other nodes; ties by variant order above. `Title`, `Url` are
  first and `Meta` last [ADG-8].
- **Background churn:** `ChangeSet.churn: Vec<NodeId>` lists ids that changed in at least 2 of the last
  8 versions before the range began (tickers, clocks). The surface prints the action's own changes
  first and folds churn ids into one line [ADG-5].
- `coverage` counts what was not watched (cross-origin or unread frames, elements not yet checked);
  the surface never prints "no change" while coverage is non-zero without saying so [B9].
- **LegacyEngine** returns `Gone` from `changes_since` and, in action outcomes, `overflow: true` with
  empty records plus `legacy: Some(LegacyReport)` (§5) [E-F8].
- Per-caller cursors are the surface's (daemon side), keyed by (caller, tab).
  `WireRequest.caller: Option<String>` = `TABREF_CALLER` if set, else the client's controlling tty, else one
  default caller per tabref session (never a process or session id: agent harnesses start each command in a
  new process session, which made every command a first look). Parallel agents sharing one tabref session set
  `TABREF_CALLER`. A cursor unused for more than 10 minutes, or whose tab or document no longer matches, gives a
  first look (full view) instead of a delta, so an agent that inherits a reused tty or the default caller never
  gets a delta against a page it did not see. Caller state is stored per caller and bounded (cursors for at most 16 tabs per caller, at
  most 32 callers, least recently used evicted), so a command reads and writes only its own caller's state. A
  cursor moves to `to` only when that view or delta went out in a successful reply [N7].
- Output rules agreed with agent-data-gen: a delta never replaces the view; first look at a document
  = full view; a reply = receipt + delta with the full view one command away; a pinnable notes line
  exists. Exact text, delta caps and the "delta ≥ 60% of view → full view" rule live in the format
  spec [N8]. The format spec (surface lead, reviewed by agent-data-gen) also pins: the printed-delta
  cap and its summary line, labels on removed/changed items, the fixed "why a full view" lines, the
  empty-delta line `no visible page change`, the receipt line, the notes line (pinning command, size,
  position, survives navigation), one-line reorders, and a marker for changes in a cut region
  (agent-data-gen review items 1-4, 6, 7, 9, 10).

## 5. Actions

```
act(tab, Target, Action, ActOptions, Deadline) -> Result<ActionOutcome, Refusal>
ActOptions { follow_late_navigation: bool, report_navigation_event: bool } // both default to true
Target   = Id(NodeId) | Locate(Locator) | Page | Css(String) | Block(String)
Action   = Click { count: u8 /* 1..=3 */ } | Fill { text } | Type { text } | Append { text }
         | Select { option: String } | SetChecked(bool) | Press { key, in_target: bool }
         | Focus | Hover | Scroll(ScrollTo) | Upload { files: Vec<PathBuf> }
ScrollTo = Into(NodeId) | By { dx: f64, dy: f64 } | Until { text: String, dx: f64, dy: f64 }
         | End { dx: f64, dy: f64 }
Refusal  { code: RefusalCode, details: serde_json::Value, candidates: Vec<NodeId>,
           legacy: Option<AppError> }
ActionOutcome { target: NodeId, delivery: Delivery, settle: Settle, changes: Since,
                events: Vec<Event>, readback: Option<Readback>, legacy: Option<LegacyReport> }
Delivery = Delivered { verified: bool } | Uncertain { code: UncertainCode, details: serde_json::Value }
Readback = Field { value: Option<String> } | Selected { label, value }
         | Files { names: Vec<String>, via: String }
         | Scroll { moved_px: i32, at_end: bool, site: String } | Focus { focused: bool }
LegacyReport { page: Option<PageChanges>, settle: SettleOutcome, readback: Option<LegacyReadback>,
               error: Option<AppError>, url_before: String, point: Option<(f64, f64)>,
               checked: Option<LegacyChecked>, scroll_head: Option<LegacyScrollHead>,
               focus_background: bool, known: Vec<String>, late: Option<LegacyLate>,
               new_tab: Option<TabId> }
LegacyLate = Followed { url: String, title: String } | Failed { error: AppError }
LegacyChecked { state: String, already: bool }
LegacyScrollHead { steps: u32, found: bool, capped: bool, end_confirmed: bool }
LegacyReadback = Fill(FillOutcome) | Append(AppendOutcome) | Select(SelectOutcome)
               | Upload(UploadOutcome) | Scroll(ScrollOutcome) | Focus { kept: bool }
```

- `Target::Page`: no element (0.2 `press <key>` without a target, page-level scroll). `Target::Css(sel)`:
  0.2 `upload --selector`, accepted only by `Upload`. An action given a target kind it doesn't accept is
  refused with `target_kind`. `ScrollTo::Until`/`End`: the sign of `dx`/`dy` is the direction, the size
  the per-step pixels (0.2 `scroll --until` / `--to-end`).
- `Target::Block(label)` names a block (a list, table or region without a ref) by its label, for
  `scroll ... in "<label>"`. The engine resolves it to the one scrollable block with that exact label
  (`locate_not_found` if none, `locate_ambiguous` with candidates if several). Only `Scroll` accepts it;
  other actions refuse it with `target_kind`.
- `Err(Refusal)` = nothing was sent. `RefusalCode` and `UncertainCode` are closed enums in core;
  today's codes (`locate_not_found`, `locate_ambiguous`, `element_disabled`, `cdp_not_editable`,
  `cdp_node_gone`, `cdp_option_ambiguous`, ...) plus `stale_ref` and `deadline_before_send`. New
  variants only through the orchestrator [E-F9, B9, G-F8].
- There is no NotDelivered inside an outcome: once input was sent, the result is `Ok` with
  `Delivered` or `Uncertain` (PR #118/#120 rule holds by type). A transport drop mid-settle returns
  `Uncertain` with the settle and changes seen so far.
- LegacyEngine retains the original `AppError` in `Refusal.legacy` for a refusal and in
  `LegacyReport.error` for an error after delivery. MirrorEngine leaves these fields `None`.
  `{subject}` = the ref label, `{ref}` = the ref as 0.2 prints it, e.g. `@s1:e4`.
  The surface replaces these in `Refusal.legacy` and `LegacyReport.error` messages for `Target::Id`.
  `{fresh}` marks where 0.2 appends its fresh-candidate text. The surface replaces it by running
  0.2's `with_fresh_candidate` logic: no candidate gives `; the page no longer shows <role> "<name>"`
  (using 0.2's name formatting), one gives `; fresh: <line> (retry with it)`, and several give
  `; fresh candidates: a; b; c` (up to three shown). Whenever it appends text, it clears the
  suggestion and adds `details.fresh` and `details.stale_ref` to existing details.
  If capture fails, `{fresh}` becomes empty and the suggestion and details stay unchanged.
  Substitute all placeholders in one pass (or substitute `{subject}` last), since the ref label
  can contain literal `{fresh}` or `{ref}` from the page.
  Locator subjects use 0.2's quoted text form. Late follow failures are reported in `late`, not
  `error`, and do not change delivery verification.
  `new_tab` identifies a popup that attached; the surface persists the tab switch and owns
  download processing from the buffered browser events.
  An unreadable page is `LegacyReport.page: None`, distinct from a readable page with no changes.
  `AppError` uses the existing daemon wire shape. `LegacyReport`, `LegacyReadback`, and the
  legacy readback outcome types live in `contract::legacy`; the legacy fields and types are
  deleted in 0.4.
- Stated so they can be tested [G-F8]: `changes.from` = version just before dispatch, `to` = version at
  settle end; `readback` is `Some` for Fill/Type/Append/Select/Upload/Scroll/Focus;
  `events` = events stamped in [dispatch start, settle end]; a `Target::Id` this engine instance issued
  and then saw removed = `cdp_node_gone`; one it never issued (another instance, a restart) = `stale_ref`.
  Both are refusals before any input.
- Real input stays CDP `Input.*`. The in-page script only observes; it never clicks. One exception,
  for both engines: `Select` sets the option in the page and fires one synthetic `input` and one
  `change`, as 0.2 does. CDP has no trusted choose-option input, and stepping with arrow keys fires
  `change` once per step (jump menus navigate to the wrong option; dependent selects refetch N times).
- `tabref-page` gets a cargo feature `fault-inject` with points `after_dispatch:{close_tab, detach,
  navigate, drop_socket}` read from `TABREF_FAULT`, so the never-NotDelivered rule is testable.

## 6. Queries

- Every `Engine` call except `act` and `resolve` returns `Result<T, AppError>`, using 0.2's existing
  `tabref-core::AppError` type and codes unchanged so `--format 0.2` error lines stay byte-identical.
  This includes `changes_since` (§4) and `events_since` (§8). `act` still returns
  `Result<ActionOutcome, Refusal>`; a transport error before input was sent is a `Refusal` using
  the matching existing code.
- `resolve(tab, target, action: Option<&Action>, deadline) -> Result<NodeId, Refusal>`: no input or settle.
  With `Some(action)`, it uses the same intent and target-resolution refusals as `act` for that action,
  except act-only checks. act-only: target-kind checks per action (Css outside Upload, Block outside Scroll, Page combinations), element-kind checks that need a page read (select on a non-select, check on a non-checkbox, upload on a non-file input), actionability, editability, option availability, file validation.
  With `None`, it uses 0.2's read intent (`snap eN` / `read`).
  `resolve(None)` accepts `Target::Block` (the one block with that exact label).
- `look(tab, root: Option<NodeId>, since: Option<u64>, deadline: Deadline) -> Result<Look, AppError>`.
  `Look { model: PageModel, since: Option<Since> }`: model and changes from the same version
  (`model.version == changes.to`) [B6].
  `root` scopes the model to one node (0.2 `snap eN` / `--root`); MirrorEngine may return the
  subtree, and the format spec says whether that diff from 0.2 is accepted [E-F7].
- `search(tab, text, role, deadline: Deadline) -> Result<Vec<Hit>, AppError>`, whole page, hidden included.
  `Hit { hits: usize, section: Vec<String>, line: String, control: Option<Control>, hidden: bool,
  expander: Option<Control> }` (0.2's TextMatch with ids) [N1, E-F10].
- `read_element(tab, NodeId, deadline: Deadline) -> Result<ElementReading, AppError>`,
  `wait(tab, WaitFor, Deadline) -> Result<WaitOutcome, AppError>`.
  `WaitFor` covers text, gone, url, idle, element state, and download. The element-state condition
  and result reuse `ElementState` and `StateWait`.
  `main_text` is dropped; `read` uses the model's main block, picked by the surface [N3].
- `eval(tab, expr, deadline: Deadline) -> Result<Json, AppError>`;
  `screenshot(tab, Option<NodeId>, deadline: Deadline) -> Result<Screenshot { png: Vec<u8>, device_scale: f64 }, AppError>`.
- `tabs(deadline: Deadline) -> Result<Vec<TabInfo>, AppError>`, with `TabInfo { id, index, url, title }`
  in browser order; the surface applies the saved order.
  `open(url, new_tab, deadline: Deadline) -> Result<OpenOutcome, AppError>`, with
  `OpenOutcome { tab, url, title, settle, events }`; `close(tab) -> Result<(), AppError>`.
  Which tab is current is the surface's, per caller [N4].
- The ~70 remaining direct `tabref_page` uses in the surface (focus watch, page info, bot check,
  capture reuse, downloads, raw DomTree users) are mapped to trait calls in Appendix A, written
  jointly by the engine and surface leads in their first PRs. Until a use is mapped it may keep
  calling `tabref_page` on the legacy path; MirrorEngine becomes default only when Appendix A is
  empty [E-F10].

## 7. Settle

Both engines use these rules; the defaults are 0.2.1's values, so LegacyEngine's output is unchanged
[E-F11, G-F9, G-F10, G-F11].

- After one event-loop turn, if no navigation and no tracked request began, settle ends (`Quiet`).
- Tracked = Document/XHR/Fetch requests from the page's documents to its own site **started after
  dispatch**. Never tracked: websockets, EventSource, requests in flight before dispatch, any request
  open longer than `network_cap_ms`.
- Then: `network_quiet_ms` (50) without a tracked request (phase ≤ `network_cap_ms`, 1,500), then
  `dom_quiet_ms` (30) without a model change (phase ≤ `dom_cap_ms`, 300). Hard cap
  `min(hard_cap_ms (5,000), deadline left)`.
- `Settle { ms: u32, end: SettleEnd, near_empty: bool }`, `SettleEnd = Quiet | Busy | Capped |
  Deadline` [B9, N5]:
  - `Busy`: the DOM phase hit its cap while the model kept changing (tickers, carousels). Not an error.
  - `Capped`: a navigation or tracked request was still open at `hard_cap_ms`.
  - `Deadline`: the command's deadline cut the wait.
  - Navigation is read from `changes` (`navigated`), not from `Settle`. LegacyEngine follows a
    late navigation only when `ActOptions.follow_late_navigation` is true. MirrorEngine ignores
    that option.
  - `near_empty`: the page was still rendering (0.2's "still rendering" note).
- The surface prints fixed lines for `Capped` and `Deadline`, pinned in the format spec; no computed
  number in them. `Quiet` and `Busy` print nothing.
- `wait` conditions (text, gone, url, idle, element state, download) run in the engine against its
  model and event log. `wait --text` matches shown text (the model), as 0.2 [E-F16].

## 8. Event log

```
events_since(tab, cursor) -> EventSlice { events: Vec<Event>, cursor, lost: u64 }
Event = Navigated { url } | TabOpened { tab: TabId, url, opener: Option<TabId> }
      | Dialog { kind, message, answer } | Download { id, state, path, bytes }
      | Console { level, text } | Exception { text, source }
      | Request { id, method, url, status, bytes, ms }
```

- One ring per tab in the daemon (`event_cap` 1,000; requests separately, `request_cap` 500); `lost`
  counts events dropped past the cursor [E-F15]. `TabOpened` covers popups and `target=_blank` [B10].
- Console, Exception and Request are new; LegacyEngine returns them empty. MirrorEngine keeps Network
  enabled while the daemon holds the tab. Without a daemon, events are the action's own slice.
- Dialog answering keeps today's options. Downloads: the engine emits `Download` events only; ledger,
  quarantine and cleanup stay in `commands/download_*` for 0.3 [B11].
- Secrets: `SECRET_QUERY_KEYS` in core is the closed list (`token`, `access_token`, `refresh_token`,
  `id_token`, `code`, `password`, `key`, `api_key`, `client_secret`, `secret`, `sig`, `auth`,
  `session`), matched case-insensitively; values redacted, URL fragment dropped [G-F16, E-F15].

## 9. Ownership

| Area | Owns |
|---|---|
| Engine lead | `tabref-page/**` except the gates' test files, `tabref-cdp/**`, `crates/tabref/src/session/**` except the surface's files below, new `crates/tabref/src/daemon/engine_state*.rs` |
| Surface lead | `crates/tabref/src/{cli,commands,view,output,skill}/**`, `crates/tabref/src/daemon/**` except `engine_state*`, `session/{ref_target,tab_choice,tab_order,command_input,command_scope,kept_session,session_options}*`, `spec/format-*.md`, the golden test runner (`tests/live_view.rs` and successors), `tests/golden/*.txt` |
| Gates lead | `bench/**`, `.github/**`, `scripts/**`, `crates/tabref-page/tests/conformance*` (+ `conformance/**`), `crates/tabref-core/tests/contract_apply*`, `crates/tabref/tests/golden/0.2.1/**` (written only by the capture script), `crates/tabref/tests/{endpoint_owner,launch_profile,user_chrome_stale_port}.rs`, new `crates/tabref/tests/common/port_lock.rs` and its one `mod` line in `tests/common/mod.rs` |
| Orchestrator | `crates/tabref-core/src/contract/**`, this file, `Cargo.toml` files, `daemon/server_state.rs` hooks, merges into `feat/mirror-0.3` |

The engine lead must not edit conformance tests; nobody edits `golden/0.2.1/**` by hand. A change
outside your area: ask the orchestrator; do not make it.

## 10. Gates

1. All three leads reviewed v1 (done); agent-data-gen checks §4's output rules and the format spec.
2. `tabref-core::contract` lands first: types, serde, `apply`, `Engine` trait, `EngineConfig`, closed
   code enums, `SECRET_QUERY_KEYS`. No behaviour.
3. LegacyEngine lands second. **Golden byte-identity:** `--format 0.2` output through LegacyEngine is
   byte-identical to the v0.2.1 binary on `bench/golden/script-0.2.txt` (views, receipts, each refusal
   code, waits, tabs, dialogs, downloads, change reports, empty and no-change pages, cut markers, and
   `--json` of each). Allowed normalizations only: `@sXXXX:` prefixes removed, fixture port → `PORT`,
   temp paths → `TMP`, `\b\d+ ?ms\b` → `Nms`, `"elapsed_ms":\d+` → `"elapsed_ms":N`,
   target ids (8 or 32 hex characters in tabs/close output and `dialogs[].tab`) → `TARGET`, the PID
   printed by `close --browser` → `PID`, `snapshot_id` values → `SNAP`, `"waited_ms":\d+` →
   `"waited_ms":N`, and `"backend_node_id":\d+` → `"backend_node_id":N`. Goldens are captured by running the v0.2.1 tag binary,
   never by blessing new code [G-F5].
4. Conformance suite (offline `apply` tests on recorded streams + live tests per §2-§8) green on both
   engines; rows that don't apply to legacy assert `Gone`, not a wrong set.
   **LegacyEngine exemptions** (it is 0.2.1's behaviour behind the trait, kept byte-identical and
   deleted in 0.4; its rows assert 0.2's behaviour, never skip silently, and MirrorEngine is held to the
   strict rule): version bumps on every look (§4 no-bump rule binds mirror only); a reinserted element
   keeps its id (token hash, §2); an unresolvable id is `stale_ref` as in 0.2, never `cdp_node_gone`
   (§5); Select fires 0.2's synthetic input/change events (§5); settle keeps 0.2.1's constants, ignores
   `EngineConfig.settle`, and reports only what 0.2 knew (`Quiet`, or `Capped` at 0.2's cap; never
   `Busy`) (§7); console and request events are empty (§8); no per-frame node budget (§3); `Scroll` uses 0.2's
   page-script scroll, not a trusted wheel event (§5); there are no fault-inject points, so the
   fault rows (C14) apply to MirrorEngine only and legacy rows say so explicitly. 0.2's "still rendering" maps to
   `near_empty: true`, never to `Busy`.
   4b. **Prototype go/no-go** (George, 2026-11-30), `bench/mirror/gonogo.py`, free, local, laptop
   [G-F13]: on 3 dev pages, (a) `see` right after a page change (legacy can't serve it from its
   capture cache) on the page as opened, the full page (once, before timing there, 3 untimed `see` per arm): legacy median
   CLI wall time ÷ mirror median ≥ 5; the same ratio after the scripted sequence and snaps of an unchanged
   page are reported, not gated; (b) output tokens over the scripted sequence ≤ the v0.2.1 binary; (c) 0 missed changes,
   checked by `TABREF_MIRROR_VERIFY=<file>`: after each settle the engine builds a fresh legacy outline
   and compares it with its model and with `apply`, appending one JSON line per step to `<file>`
   (`{tab, version, missed: [...], extra: [...], shadow_gaps: n, unchecked: n}`); the harness sums
   `missed` and reports `shadow_gaps` and `unchecked` (elements a bounded visibility pass skipped this
   settle; also in `ChangeSet.coverage.unchecked_elements`) separately, never as passes. `missed` lists every difference between the mirror model and the
   fresh legacy outline in either direction (structure, text, states, href; a stale leftover is a
   missed removal); `extra` is only the stale-leftover part of `missed`, never added to it. A line is
   written after every settle that ends a `look`, `act` or `wait` on a mirror tab, and flushed before
   the call returns. `daemon status` reports the running engine. A miss goes to George;
   we don't switch to engine-internal timings.
5. MirrorEngine becomes default when, in order [G-F12]: (a) gate 4 green on both engines;
   (b) 0.2.1 goldens through MirrorEngine identical after ref renaming (§2); (c) free gates:
   go/no-go and `bench/replay` (passes ≥ legacy; tool s and output tokens ≤ legacy × 1.05);
   (d) paid dev bench, started only by the orchestrator, cap $6: dw1-dw7, Sonnet 5.5, 2 runs per task
   per engine; mirror passes ≥ legacy, median output tokens ≤ legacy, median tool s ≤ legacy. A miss
   in (d) reruns only the failing tasks once, inside the cap. Appendix A is empty.
6. Every PR into `feat/mirror-0.3` is green on Linux CI including the live suite once per engine. The
   final PR to main is green on Linux, macOS and Windows [G-F14].

## Appendix A: remaining direct `tabref_page` uses

Written by the engine and surface leads in E1/S1. One row per use: file, call, trait call replacing it.

### Surface (`crates/tabref/src`), 0.2 path

Moved to the trait (W1b #175): page screenshot, `js` / `do js`, `wait --url` / `--text`, upload by ref, field
`read`, element screenshot by ref. The rest:

| File | Call | Replacement | Status |
|---|---|---|---|
| commands/find.rs, find_room.rs | AX/DOM text search, room context | none | **Deliberate 0.2 path.** `--format 0.2 find` keeps `search_text` + the CLI's ref allocation: the engine tree has no ref ids, so `Hit` can't reproduce 0.2's `eN ` prefix or the ` in eN button …` owner ref for AX-only and role-filtered matches. The 0.3 path uses `search` / `Hit`. |
| commands/{click,check,fill,focus,hover,press,select,type_text}.rs, act_target.rs | ref actions (`locate`, `wait_actionable`, verb dispatch) | `act` with `Target::Id` via `bind_snapshot` + `adopt_session` | Pending E1f: `Browser.setDownloadBehavior` after preflight. |
| commands/scroll.rs, scroll_until.rs, do_step.rs | `scroll_and_settle`, `scroll_into_view`, loop | `act(Scroll)` | Pending E1f: loop cap on a step timeout. |
| commands/wait.rs | element conditions (`wait_for_state`) | `wait` with `Target::Id` | Pending E1f: `{subject}` in the Id timeout text. |
| commands/tabs.rs | tab listing | `tabs()`; the surface orders from its saved order (§6) | Pending E1f: command deadline. |
| commands/read.rs, do_read_steps.rs | non-field `read eN` (scoped view), page text | `look(Some(id))` | Open: 0.2's scoped view differs from a field readback. |
| commands/upload.rs | `CSS=` file input | none | Deliberate 0.2 path: no CSS target outside Upload in 0.2's resolution. |
| commands/snap.rs, snapshot_view.rs, outline_source.rs | raw capture, snapshot/ref accounting, outline input | `look` | Open (W1 gap c): `look` lacks the snapshot id, ref count and outline input 0.2 prints. |
| commands/open.rs, open_settle.rs | load watch, load-timeout distinction | `open` | Open (W1 gap e): `cdp_load_timeout` / `load_finished` fold into `SettleEnd`. |
| commands/download*.rs, kept_download.rs | download events, ledger, cancel | none | Deliberate: downloads stay in the connection buffer (§8). |
| commands/dialog_report.rs | buffered dialogs | none | Deliberate: dialogs after settle stay in the connection buffer (#150). |
| commands/redrawn_rows*.rs, action_report*.rs | DomTree helpers on captured trees | none | Local formatting on data already read; no browser call. |
