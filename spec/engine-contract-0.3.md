# Engine ⇄ surface contract, tabref 0.3

Status: DRAFT v1 (2026-11-30). Owner: the 0.3 orchestrator. Changes go through the orchestrator
only; each change bumps `CONTRACT_VERSION` and is announced to both leads.

## 1. The seam

- **Engine** (`tabref-page`, the daemon's page side): reads pages, keeps the page model, acts, waits,
  records events. Never prints a line of output and never assigns a ref (`e4`).
- **Surface** (`tabref` crate: CLI, view, output, daemon protocol): turns models, changes and events
  into text or JSON, assigns refs, applies budgets and cuts, owns `--format 0.2`.
- **Contract types** live in a new `tabref-core::contract` module (both crates depend on core).
  `Locator`, `Word`, `ScopeKind` move from `tabref-page::locate` to core unchanged.
- One trait, `Engine`, with two implementations: `LegacyEngine` (an adapter over today's code,
  built first so the surface lead works against it from day 1) and `MirrorEngine` (the new one).
  Selected by `TABREF_ENGINE=legacy|mirror` (default `legacy` until the gates pass, then `mirror`,
  then the legacy one is deleted).
- Every contract type is `serde` (Serialize + Deserialize): it crosses the daemon socket, and the
  surface is tested by replaying recorded JSON, without a browser.

## 2. Identity

- `NodeId(u64)`: one per element per tab, assigned by the engine, unique and never reused for the
  life of the tab's engine state, unchanged while the element stays in the document. A replaced
  document gets new ids.
- `StableKey(String)`: a key meant to match the same element across visits and reloads:
  origin + path pattern + role + accessible name + structural path (landmark/heading/row anchors,
  not indexes alone). May collide; the engine marks a colliding key `ambiguous` instead of guessing.
  Used by 0.4 flows; the surface may show it only in `--json`.
- Refs: the surface maps `NodeId` → `eN`. 0.3 rule: first seen gets the next number, kept for the
  tab's session (a ref the agent saw keeps meaning the same element). `--format 0.2` reproduces
  0.2's numbering exactly (the format spec pins it).

## 3. Page model (what the engine holds and returns)

```
PageModel { tab: TabId, version: u64, url, title, body: Block, dialogs: Vec<Block>,
            frames: FrameStats, truncated: Option<Truncation> }
Block     { id: NodeId, kind: BlockKind, items: Vec<Item>, key: Option<String>, label: Option<String> }
Item      = Text(String) | Control(Control) | Break | Block(Block)
Control   { id: NodeId, stable: StableKey, role, name, href, value, states: Vec<String>,
            options: Vec<SelectOption>, clickable: bool }
```

- These are today's `PageOutline`/`Block`/`Item`/`Control` with `ref_text` replaced by `id` +
  `stable`, and an `id` on blocks (needed for `--root`, sections and deltas).
- `version` increases by one per applied batch of changes. It is the cursor for §4.
- Hidden text is not in the model; `search` (§6) covers it.
- `truncated`: the engine may cap a model (node budget per frame, as today) and says how much it
  left out. Budgets and cut markers for printing are the surface's job, never the engine's.

## 4. Changes ("what changed since you last looked")

```
ChangeSet { from: u64, to: u64, navigated: bool, records: Vec<Change>, overflow: bool }
Change    = Added { parent: NodeId, after: Option<NodeId>, item: Item }
          | Removed { id: NodeId }
          | Text { id: NodeId, old: String, new: String }
          | Value { id: NodeId, old: Option<String>, new: Option<String> }
          | States { id: NodeId, added: Vec<String>, removed: Vec<String> }
          | Moved { id: NodeId, parent: NodeId, after: Option<NodeId> }
          | Title { old: String, new: String }
          | Url { old: String, new: String }
```

- `changes_since(tab, version)` returns the ChangeSet from that version to now, or `Gone` when the
  engine no longer holds it (document replaced, or history past the cap), in which case the surface
  prints the full view.
- `navigated: true` means a new document: records are empty and the surface prints the full view.
- `overflow: true` means more records than the cap (default 2,000): the surface prints the full view.
- The engine applies records to its own model in order; `model(v_from) + records == model(v_to)`
  holds exactly (conformance test).
- Per-caller "last looked" versions are kept by the surface (daemon side), not the engine.
- Output rules the surface must keep (agreed with agent-data-gen): a delta never replaces the view.
  First look at a document = full view. A reply = receipt + delta, the full view one command away.
  A pinnable notes line exists; its exact text lives in the format spec.

## 5. Actions

```
act(tab, Target, Action, Deadline) -> ActionOutcome
Target  = Id(NodeId) | Locate(Locator)
Action  = Click { count: u8 } | Fill { text } | Type { text } | Select { option: String }
        | SetChecked(bool) | Press { key, in_target: bool } | Focus | Hover
        | Scroll(ScrollTo) | Upload { files: Vec<PathBuf> }
ActionOutcome { target: NodeId, delivery: Delivery, settle: Settle, changes: ChangeSet,
                events: Vec<Event>, readback: Option<Readback> }
Delivery = Delivered | NotDelivered { code } | Uncertain { code }
Settle   = Quiet { ms } | Capped { ms } | Navigated { ms }
```

- Before delivery the engine refuses with today's stable codes (`locate_not_found`,
  `locate_ambiguous`, `element_disabled`, `cdp_not_editable`, `cdp_node_gone`,
  `cdp_option_ambiguous`, ...). New codes only through the orchestrator.
- Once input was sent, the outcome is never `NotDelivered` (PR #118/#120 rule: a sent action is
  never reported safe to retry). An error after delivery is `Uncertain`.
- `readback`: the value a fill/type/select left in the field, as today.
- Real input stays CDP `Input.*` events. The in-page script only observes; it never clicks.

## 6. Queries

- `model(tab) -> PageModel` (a memory read in the mirror engine).
- `search(tab, text, role) -> Vec<Hit { id: Option<NodeId>, text, hidden: bool }>`: whole page,
  hidden text included.
- `main_text(tab, scope) -> String`: main content / section / one element, for `read`.
- `eval(tab, expr) -> Json`; `screenshot(tab, Option<NodeId>) -> Png`.
- `tabs() -> Vec<TabInfo>`, `open(url, new_tab)`, `close(tab)`.

## 7. Settle

- Quiet = no model change and no in-flight request for `quiet_ms` (default 500), ignoring
  websockets, event streams and requests open longer than 10 s (long polls).
- Hard cap per action: `min(8 s, time left in the command's deadline)`. At the cap the outcome is
  `Capped`; the surface prints the fixed line `settle: cap 8s, still changing` (text pinned in the
  format spec).
- `wait` conditions (text, gone, url, idle, element state, download) are evaluated by the engine
  against its model and event log, bounded by the command's deadline.

## 8. Event log

```
events_since(tab, cursor) -> (Vec<Event>, cursor)
Event = Navigated { url } | Dialog { kind, message, answer } | Download { id, state, path, bytes }
      | Console { level, text } | Exception { text, source } | Request { id, method, url,
        status, bytes, ms }
```

- One ring buffer per tab in the daemon (default 1,000 events; requests capped separately at 500).
  Every `ActionOutcome.events` is the slice the action produced.
- Dialog answering and download folders keep today's options; the policy moves here, unchanged.
- Secrets: request URLs are stored with query values of known secret names redacted
  (`token`, `access_token`, `code`, `password`, `key`, `sig`, ...).

## 9. Ownership (who may edit what)

| Area | Owns |
|---|---|
| Engine lead | `tabref-page/**`, the in-page script, `tabref-cdp/**`, the engine half of the daemon |
| Surface lead | `tabref/src/{cli,commands,view,output,skill}/**`, the daemon protocol, `spec/format-*.md`, golden CLI tests |
| Gates lead | `bench/**`, `.github/**`, `scripts/**`, live test harness files it is assigned |
| Orchestrator | `tabref-core/src/contract/**`, this file, `Cargo.toml` files, merges into `feat/mirror-0.3` |

A change outside your area: ask the orchestrator; do not make it.

## 10. Gates for this contract

1. Both leads review this draft before any Devin session starts; agent-data-gen checks §4's output rules.
2. `tabref-core::contract` lands first (types + serde + the `Engine` trait, no behaviour).
3. `LegacyEngine` adapter lands second; the golden CLI set passes through it byte-identical to 0.2.1.
4. Conformance tests: model + changes == next model, on recorded streams.
5. `MirrorEngine` replaces legacy only when the golden set and the dev bench match or beat legacy.
