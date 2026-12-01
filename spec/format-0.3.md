# Output format 0.3

Status: DRAFT 23 (2026-12-01). Owner: the tabref 0.3 surface lead. Reviewers: agent-data-gen (training data),
the deskref 2.0 surface lead (shared core). Changes go through the tabref 0.3 orchestrator.
Source of truth for the types: `spec/engine-contract-0.3.md` (contract v3). Section numbers in brackets
(`[C§4]`) point there.

This file pins every line tabref 0.3 prints in its default text format. `--format 0.2` is pinned by
`spec/format-0.2.md`.

**Two parts.**
- **Part A, the core**, is shared with deskref 2.0. deskref's `spec/format-2.0.md` pins it by commit and adds a
  desktop appendix. Nothing in Part A names a browser, a page, a frame or a URL.
- **Part B, the web section**, holds what only tabref prints: the page header, dialogs and frames, settle
  constants, navigation, browser events and the browser-only error codes.

Part A uses placeholders that each tool fills in its own section:

| Placeholder | tabref (Part B) | deskref 2.0 (its appendix) |
|---|---|---|
| `{tool}` | `tabref` | `deskref` |
| `{see}` | `tabref see` | `deskref snap` |
| `{find TEXT}` | `tabref see --find TEXT` | `deskref find TEXT` |
| `{rows A-}` | `tabref see --rows A-` | `deskref snap --rows A-` |
| `{all}` | `tabref see --all` | its own (appendix) |
| `{full}` | `tabref see --full` | its own (appendix) |
| `{scroll}` | `tabref do scroll` | `deskref scroll` |
| `{cap}` | `5s` (contract §7 `hard_cap_ms`) | `5s` |
| `{subject}` | `page` | `app` |

Every example in this file is a golden (§A15). An example the binary does not print byte for byte is a defect in
one of the two.

---

# Part A: core (shared with deskref 2.0)

## A1. Reply shapes

Every reply is one of these, top to bottom. Blank lines are never printed.

| Reply | Lines |
|---|---|
| View (`{see}`, a first look) | header (Part B / desktop), notes line, modal blocks, body, footer |
| Action | receipt, settle line, events, notes line, then the delta **or** a reason line and the full view |
| Find | match count line, match lines |
| Error | error line, hint line, then the view or delta the error leaves the agent without |

A reply never replaces a view with a delta silently: a delta only follows a receipt, and the full view is always
one `{see}` away.

## A2. Refs

- A ref is `e` + a decimal number: `e5`. No session prefix, no padding.
- One counter per session, across all tabs (deskref: all apps). It only grows and is kept on disk with the session.
  A number is never given to two elements, not across tabs, not across daemon or resident-process restarts.
- A new session starts its counter at `e1`. The ref map is per session, so a ref printed in an earlier session
  fails `stale_ref` and never names an element of the new one. When a session starts and ends is per tool
  (tabref: §B10; deskref: its appendix).
- A node gets its number the first time it is **printed**, in print order. Nodes never printed never take a
  number. So the first view of a session reads `e1`, `e2`, `e3`… with no gaps.
- A node keeps its number for as long as the engine holds it, in every later view and delta.
- A ref is printed only on a control the engine marks `addressable` [C§3]. A control that is not addressable
  prints its token without a ref: `[disclosure More examples (collapsed)]`.
- Blocks never print a ref: landmarks, lists, tables, groups and modal blocks print by kind and label only, and
  never take a number. Every command that takes a ref (`{see} eN`, every verb) takes a control's ref.
- A ref the surface no longer maps fails with `stale_ref`; a ref that belongs to another tab (app) fails with
  `ref_other_tab` (§A11). Neither is ever sent to the engine.

## A3. Control token

```
[eN role name = "value" options: A | B | C (state) (state)]
```

- Order: ref, role word, name, ` = "value"`, ` options: `, then each state in its own parentheses.
- Role words are a small fixed set the engine maps to (deskref's appendix lists its own mapping): `button`,
  `link`, `textbox`, `checkbox`, `radio`, `switch`, `select`, `slider`, `stepper`, `tab`, `menuitem`,
  `disclosure`, `row`, `cell`, `item`. Part B prints links that have an address in its own form (§B3).
- A control with no name prints its role alone: `[e7 button]`.
- Name: as the engine gives it, cut at 80 characters with `…`; `]` and `[` inside a name are escaped as `\]`
  and `\[` so page text cannot close the token.
- Value: double-quoted, one line (newlines print as `⏎`), cut at 80 characters with `…`; `"` and `\` inside it
  print as `\"` and `\\`, and `[`/`]` as `\[`/`\]`. The token prints the same in a view, a delta, a receipt and
  an error. Old values (`was "…"`), delta text and `; asked "…"` follow the same value rules. Password and secure
  fields print `"••••••••"` when they hold a value and `""` when empty.
- Options: only when the engine read them; the first 20, each cut at 40 characters, then `| … N more`. A `|` inside
  an option prints as `\|`.
- States, in this order when several apply: `focused`, `selected`, `checked`, `mixed`, `expanded`, `collapsed`,
  `disabled`, `readonly`, `required`, `invalid`.
- Page text inside delta lines, event lines and error messages follows §A4's bracket rule (`\[`, `\]`).
- Several controls on one line are separated by one space. Controls of at most 40 printed characters each that
  sit next to each other share a line up to 110 printed characters (indent and escapes included).

Examples:

```
[e5 button Save]
[e6 textbox Email = "ada@example.com" (required)]
[e7 select Size = "M" options: S | M | L]
[e8 checkbox Terms (checked)]
[e9 button Economics (collapsed)]
```

## A4. Body: blocks, text, lists, tables

- Text prints as plain lines, in reading order. Headings print with `#` marks by level (`# `, `## `, `### `);
  a level below 1 prints as 1, above 6 as 6.
- Page text never looks like tabref's own lines:
  - `[` and `]` in text, code, labels, titles and table cells print as `\[` and `\]`, so page text can't fake a
    token. Caps and cuts count page characters: text is cut first and escaped after, so an escape is never split.
  - Labels and titles print on one line (whitespace runs, newlines included, become one space).
  - When a line's first characters come from the page (a text or code line, a table row's first cell, a block
    label) and start like a structural line (`#`, `--`, `- `, `…`, `page `, `table `, `list `, `dialog `,
    `alert `, `frame `, `frames:`, `not read:`), they print with a `\` in front: `\-- line 0`, `\# Notes: hi`.
    Nothing else is escaped, and nothing after a printed prefix (`- `, `label: `) is.
- A labelled block prints `label:` and its items indented two spaces. A block with no label prints its kind
  as the label (`header:`, `nav:`, `alert:`, `form:`); a plain group with no label prints no line of its own. A block whose items fit one line prints on
  that line: `footer: [e12 Terms -> /terms]`. Nested blocks indent two more spaces per level.
- A list prints `N items:` then one `- ` line per item; a labelled list prints `list "<label>" N items:`. Lists
  count `items` and tables count `rows`, in every line that counts them (header, cut marker, footer).
- A table prints `table N rows: Col | Col | Col` (labelled: `table "<label>" N rows: Col | Col | Col`), then one
  line per row with ` | ` between cells, indented two spaces. With `--rows`, each row starts with `#N ` (its
  position among data rows).
- Code (`pre`) prints its lines as they are, indented like text, escaped as above.
- Counts agree in number everywhere: `1 item`, `1 row`, `1 line`, `1 match`, `1 more change`, `2 items`.
- Modal blocks (Part B: dialogs; desktop: sheets, alerts, menus) print before the body, because they take input
  first: `<kind> "<label>":` then their items indented two spaces.
- A text item whose text equals the name of the control immediately before or after it, in print order and within
  the same block, does not print (the token already carries it); the same text next to a control in another block
  still prints: `Status [e8 select Status …]` prints `[e8 select Status …]`, and
  `[e35 radio Public reply] Public reply` prints `[e35 radio Public reply]`.
- Form items share a line: a run of consecutive items in one block that contains at least one form control
  (`textbox`, `select`, `checkbox`, `radio`, `switch`, `slider`, `stepper`), made of those controls, buttons and text
  items of at most 40 printed characters each (controls included), prints on one line up to 110 printed characters (indent and escapes included),
  controls separated by one space and a text item from its neighbours by ` · `:
  `Type · [e35 radio Public reply (checked)] [e36 radio Internal note]`. Prose is never split or joined this way: a
  run with no form control (text, links, buttons) keeps its usual layout, and headings, longer text, code, lists,
  tables and nested blocks start their own line.

## A5. Footer, budgets and cut markers

The last line of every view is the footer.

```
-- 10 lines, 690 chars, all shown
-- 24 lines, 1.5k chars; cut: 10 rows; more: {rows 21-} | {find <text>}
```

- `N lines` counts printed body lines; `N chars` counts the printed body lines' characters (indent, escapes and
  each line's newline included; caps and cuts still count page characters, §A4). Characters print exact under 1,000 (`690 chars`), else with one decimal and
  `k` (`1.5k chars`).
- `all shown`, or `cut: ` and what was left out, then `more: ` and the commands that show it, joined by ` | `.
  What was left out is a list joined by `, ` of: `N rows`, `N items`, `N lines` (code lines and the view budget),
  `N paragraphs` (paragraphs shortened). `more:` never names the command that printed this view (under `{all}`
  it does not offer `{all}`).
- A cut inside the body prints a marker line where the cut is, naming the command that shows it. The full set:
  - table rows: `… 10 more rows (30 in all): {rows 21-}`; list items: `… 10 more items (30 in all): {rows 21-}`;
  - rows before a `--rows` window: `… 4 rows before these (30 in all): {rows 1-}` (lists: `items`);
  - code lines past the code cap: `… 5 more lines: {full}`;
  - the view budget: `… 12 more lines: {all}` (under `{all}`: `… 12 more lines: {find TEXT}`).
- A paragraph shortened to the paragraph cap ends with `…` and prints no marker line; the footer counts
  it (`cut: 1 paragraph; more: {full}`).
- A single line longer than the whole budget is never dropped: it prints cut at the budget with `…`, wherever it
  falls in the view.
- A scrollable list or table whose further rows are not loaded yet (the engine reports rows past the scroll
  position [C§3 `Block.rows_below`], not a print cut) prints a marker naming the scroll command. A block with a
  label is named by its label as the scope (§A14): `… 40 more rows below: {scroll} down in "Files"`. A block with
  no label is named by the last addressable control printed inside it (scroll takes the container that holds
  it): `… 40 more items below: {scroll} down e57`. With neither, the marker names no command:
  `… 40 more rows below`.
- The print budget is the surface's (contract §3); the engine's own read limit is `truncated` and prints per
  Part B / the desktop appendix.

## A6. When a reply carries the full view

A reply carries the full view, instead of a delta, in exactly these cases. Each has a fixed reason line, printed
on its own line just before the view, so a model can learn why:

| Case | Reason line |
|---|---|
| First look by this caller at this document (or tab / app) | `first look: full view` |
| The {subject} navigated to a new document [C§4 `navigated`], or `Gone` [C§4] | `page changed: full view` |
| `overflow` [C§4] | `too many changes: full view` |
| An action opened a modal block (dialog; desktop: window, sheet, menu) | `opened <kind> "<label>":` then that block in full (not the whole view) |

- `first look` does not print for a plain `{see}`: `{see}` always prints the full view, so it needs no reason.
  It prints when an action reply is this caller's first look (e.g. the first action after switching tabs).
- An opened modal block is a first look at that block: it prints whole, with every control and ref, under
  `opened dialog "Sign in":`, and the rest of the delta follows it.
- A full view resets this caller's cursor to the view's version [C§4].
- When the page can't be read after a delivered action, the reply keeps its receipt and prints
  `page changed: view unavailable` instead of a delta or view; the cursor does not move.

## A7. Action reply

```
ok click [e12 button Add to cart (disabled)]
~ in "Cart": "Cart (0)" -> "Cart (1)"
+ alert: Added to cart. [e231 View cart -> /cart]
```

### A7.1 Receipt (first line, always)

`ok <verb> <target>[ <readback>]` where `<target>` is the control token as printed after the action
(states included, `options:` left out: the receipt names the control and what it now holds, not its choices). The target's own `Value` and `States` records print no delta line, since the receipt
already shows them. The receipt states what was sent and read back; what came of it is the first effect line, and
history tools keep both as the digest (§A7.6).

| Outcome [C§5] | Receipt |
|---|---|
| Delivered | `ok click [e12 button Add to cart (disabled)]` (the click disabled it) |
| Delivered, Field readback | `ok fill [e3 textbox Email = "ada@example.com"]` (value read back, inside the token) |
| Delivered, Selected readback | `ok select [e7 select Size = "M"]` |
| Delivered, check/uncheck | `ok check [e8 checkbox Terms (checked)]` |
| Delivered, press | `ok press Enter in [e3 textbox Search]`; with no target `ok press Escape` |
| Delivered, Scroll readback | `ok scroll down: moved 640px` / `ok scroll down: moved 120px, at end` / `ok scroll down: did not move, at end` |
| Delivered, Focus readback false | `ok focus [e3 textbox Search]; focus did not stay` |
| Delivered, Files readback | `ok upload [e4 button Choose file] = report.pdf, notes.txt` |
| `wait` met | `ok wait` + the step's arguments as given: `ok wait --text "Saved"` |
| Uncertain | `sent click [e12 button Pay], result unknown (<code>): {see} before you retry` |
| Refused | no receipt; the error line (§A11) |

- A readback that differs from what was asked prints both: `ok fill [e3 textbox Price = "62.00"]; asked "62"`.
  `fill` compares the whole value; `type` and `append` compare only the end of the value with the typed text. No
readback (the engine read no value) prints no `; asked`.
  A password or secure field never prints `; asked` (its value prints `"••••••••"`, §A3).
- `verified` [C§5 `Delivered { verified }`] adds nothing to the text; it is in `--json`.

### A7.2 Settle line (second line, only when the wait was cut)

| `SettleEnd` [C§7] | Line |
|---|---|
| `Quiet`, `Busy` | nothing |
| `Capped` | `settle: cap {cap}, still changing` |
| `Deadline` | `settle: deadline, still changing` |

Both lines are fixed text: no measured number ever prints in them. `{cap}` is a per-tool constant.

### A7.3 Events

Events the action set off print next, one line each (Part B / desktop appendix list them). Per-kind caps
(Part B) apply first, and their `… N more <kind>` lines count toward a total of 5 event lines; past those 5, one
line `… N more events` counts every event not yet printed or counted.

### A7.4 Notes line

See §A10. Printed after events, before the delta.

### A7.5 Delta

The changes from this caller's cursor to settle end, printed by §A8 and capped by §A9. Usually the cursor is
the version just before dispatch [C§5]; when the {subject} changed since this caller last looked (another caller,
the page on its own), the delta starts at the cursor, so nothing is skipped, and a document change in between
gives `page changed: full view` (§A6). When nothing
visible changed, exactly one line:

```
no visible page change
```

When parts were not watched [C§4 `coverage`], that line is never printed alone; it becomes
`no visible page change; not checked: <what>` (Part B names `<what>`).

### A7.6 History digest

History tools that keep one line per action copy the **digest**, never the bare receipt: the receipt, `; `, and
the reply's first effect line. The first effect line is the first line after the receipt that is not a settle,
event or notes line:

| Reply | First effect line | Digest |
|---|---|---|
| Navigated (§B6) | `-> /cart "Cart"` | `ok click [e9 View cart -> /cart]; -> /cart "Cart"` |
| Delta | its first line | `ok click [e12 button Add to cart (disabled)]; ~ in "Cart": "Cart (0)" -> "Cart (1)"` |
| Opened a modal block | `opened dialog "Sign in":` | `ok click [e4 button Sign in]; opened dialog "Sign in":` |
| Nothing changed | `no visible page change` (with its `; not checked: …`) | `ok click [e5 button Save]; no visible page change` |
| Full view for a reason (§A6) | the reason line | `ok click [e3 button Load all]; too many changes: full view` |
| No effect line (`note`, a `wait` that met its text at once) | none | the receipt alone |
| Error | none | the error line alone |

The digest is the same text the reply printed, so it needs no extra rendering; `--json` carries it as
`"digest"` (§A13), for error replies too.

## A8. Delta lines

One line per change. Order: the action's own changes first, in the engine's fixed record order [C§4]; the
background churn line last.

| Change [C§4] | Line |
|---|---|
| `Added` control or text | `+ [e44 button Export]`, `+ Added to cart.` |
| `Added`, parent is not the body root | `+ in "<block label>": <item>` |
| `Added` block (not modal) | `+ <kind> "<label>":` then its items indented two spaces, under the same caps as a view |
| `Added` modal block | `opened <kind> "<label>":` + the block in full (§A6) |
| `Removed` control | `- [e7 button Delete]` (the item as it was, label included) |
| `Removed` text | `- "Old draft"` |
| `Removed` modal block | `closed <kind> "<label>"` |
| `Text` | `~ "3 items" -> "4 items"`; inside a labelled block `~ in "Cart": "3 items" -> "4 items"` |
| `Value` | `~ [e9 textbox Name = "ab"] was "a"` |
| `States` | `~ [e5 checkbox Bold (checked)]` (the control with its new states) |
| `Replaced` control | `~ [e5 button Following] was [e5 button Follow]` |
| `BlockMeta` | `~ <kind> "<new label>" was "<old label>"` |
| Many `Moved` in one block (a sort) | `~ <kind> "<label>" reordered: <N> of <M> items moved; now first: A, B, C` (one line; A, B, C are the block's first 3 items after the move, each as a delta prints it: a control as its token, text or a row quoted with cells joined by ` \| `, each cut at 40 characters with `…`) |
| One `Moved` | `~ moved [e5 button Remove] to "<new block label>"` |
| `Title` | `~ title "Cart" -> "Cart (1)"` |
| `Url` | Part B (`-> /cart?step=2`) |
| `Meta` | nothing in text (frames and truncation lines come from Part B when they change what is shown) |
| `churn` [C§4] | `~ also changing on its own: N places (not listed)` |

- Text in delta lines is quoted and cut at 80 characters with `…`, like a value (cut first, then quoted, so the
  closing `"` always prints).
- Control tokens in delta lines leave out `options:`, as receipts do (§A7.1): `~ [e9 select Size = "L"] was "M"`.
  The options print in the view.
- An opened modal block (§A6) prints first, in full, outside the cap; the rest of the delta follows in record
  order under §A9.
- A Removed + Added pair with equal content in the same parent is a move, not two lines.
- Repeated equal lines fold into one with ` ×N`: `+ Required ×2`.
- `Replaced` and `BlockMeta` take their old side (` was …`) from the model at the delta's start. When the reply
  does not have that model (the delta starts at an older cursor, §A7.5, or no model was read before the action),
  they print the new side only: `~ [e5 button Following]`, `~ <kind> "<new label>"`. A record is never dropped
  for want of its old side. A `BlockMeta` whose label did not change prints no line.
- Changes inside a part the view does not show (a cut region, rows outside the printed window) print no line
  each; they print one marker: `… 3 changes in parts not shown: <command that shows them>`. When they fall in
  more than one such part, the command is `{see}`.

## A9. Delta cap

- At most **12 change lines** or **800 characters** of them, whichever comes first, in the order of §A8 (the
  action's own changes first, background churn last). Every printed row of a change counts: a `+`, `-` or `~`
  line, and each indented item row under an added block (`+ <kind> "<label>":`). The 800 characters count each
  row plus its newline.
- Outside the cap (never counted, never cut): an opened modal block printed in full (§A6) and a `closed <kind>`
  line, the reorder line with its first 3 items, navigation, URL (`~ -> /path`) and new-tab lines (Part B), the
  churn line (`~ also changing on its own: …`, always printed, last), `no visible page change`
  (with its suffix), and the full view under `page changed: full view` or `first look: full view` (a view, not a
  delta).
- Past the cap: one summary line, fixed text with counts, then nothing more:
  `… 182 more changes (150 text, 30 added, 2 removed): {see}`
  The counts list only non-zero kinds, in this order: `text`, `added`, `removed`, `changed` (Value, States,
  Replaced, BlockMeta), `moved`. They cover every change left unprinted, including the ones a cut-off
  `… N changes in parts not shown` line would have counted; `churn` places are not changes and are not counted.
- There is no switch to a full view because a delta is long: past the cap the summary line points at `{see}`,
  which is one command away. Only `overflow` [C§4] prints `too many changes: full view` (§A6).

## A10. Notes line

A short list of facts the agent pins so they survive navigation and full views.

- Pin: `{tool} do note "TEXT"` (a `do` step; deskref: its own verb or step, same text). Clear all:
  `{tool} do note --clear`.
- Kept per caller [C§4 cursors], across tabs (apps), documents and navigation, until cleared or the session ends.
- Size: at most 5 notes of at most 80 characters each (longer text is refused with `note_too_long`). A sixth note
  evicts the oldest, and the receipt says which: `ok note (5 of 5); dropped "order 4411"`.
- Printed only when non-empty, as one line, notes joined by ` · ` in pin order:
  `notes: order 4411 · total $62.00 · ship to Lyon`
- Position: in a view, right after the header (before modal blocks); in an action reply, right after the
  receipt, settle and event lines (before the delta or the reason line). Errors print it after the hint. It
  prints once per reply: a full view inside an action or error reply does not repeat it.
- The `note` step's own receipt is `ok note (N of 5)`; with an eviction, `ok note (5 of 5); dropped "<oldest>"`.

## A11. Errors

```
error <code>: <message>
hint: <one suggestion>
```

- `<code>` is snake_case: an engine code from the closed sets in core [C§5], or one of the few surface codes
  marked (surface) below, which the surface raises itself and which are not engine refusals. The line has no other
  class or prefix.
- One code set for both tools: shared rows use tabref's names (the ones `--format 0.2` pins), and deskref prints
  the same names for them. Each tool adds only its own codes in its section (deskref: `ref_other_app` in place
  of `ref_other_tab`).
- `hint:` prints only when the table gives one. A `detail:` line never prints in text; details are in `--json`.
- After an error that leaves the agent without a current picture (`stale_ref`, `locate_not_found` with nothing
  close, `ref_other_tab`), the reply adds the delta since this caller's cursor, or the full view under the §A6
  rules.
- A refused command moves no cursor [C§4].
- A `do` with several steps prints, in order, the reply of each step that ran, then the failed step's error reply,
  then, when steps were left, one line `1 step after it did not run` / `<N> steps after it did not run`. `--json`
  carries the same error with `"failed_step"` (1-based) and `"steps_done"` (the data of the steps that ran) in
  `error.details`.
- A list of matching candidates (`locate_ambiguous`) prints at most 3 tokens, then `, … <N> more`
  (`, … 1 more`); `--json` keeps the full list.

Core codes (both tools print these lines; Part B / the desktop appendix add only their own codes):

| Code | Line(s) |
|---|---|
| `locate_not_found` | `error locate_not_found: no control matches button "Sav"; closest: [e5 button Save], [e9 button Save draft]` / with nothing close: `error locate_not_found: no control matches "Sav"` + the delta or view / a block (§A14): `error locate_not_found: no scrollable block is labelled "Files"` |
| `locate_ambiguous` | `error locate_ambiguous: 3 controls match "Edit": [e21 Edit], [e26 Edit], [e31 Edit]` + `hint: add nth N or in "<text near it>"` / blocks (§A14): `error locate_ambiguous: 2 blocks are labelled "Files": [list Files], [table Files]` + `hint: {scroll} down <ref of a control inside it>` |
| `locate_nth_out_of_range` | `error locate_nth_out_of_range: "Edit" nth 5 asks past the 3 matches` |
| `target_kind` | `error target_kind: click takes a control, not a block` (`<verb> takes a control, not <a block / the page / a selector>`); when the refusal names what the verb expects: `error target_kind: select takes a select, not a button` (`<verb> takes <expected>, not <target kind>`: select on a non-select, check on a non-checkbox, upload on a non-file input). A refusal while resolving `{see} T` names the verb `see`. |
| `locate_scope_not_found` | `error locate_scope_not_found: no text "Order 4411" to look near` |
| `stale_ref` | `error stale_ref: e12 is gone (was [e12 button Save])` (the `(was …)` token is the identity last printed for that ref: role and name, no states or value) + `hint: fresh: [e40 button Save]` when one control has the same stable key, else the delta or view |
| `ref_other_tab` | `error ref_other_tab: e12 belongs to tab 2, not the current tab` + `hint: {tool} tabs 2` (deskref: app) |
| `ref_malformed` (surface) | `error ref_malformed: "e1x" is not a ref; refs look like e12` |
| `element_disabled` | `error element_disabled: [e5 button Save (disabled)] is disabled` |
| `element_hidden` | `error element_hidden: [e5 button Save] is not visible` + `hint: {tool} do scroll e5` |
| `element_readonly` | `error element_readonly: [e3 textbox Total (readonly)] is read-only` |
| `element_zero_size` | `error element_zero_size: [e5 button Save] has no size on screen` |
| `element_not_pressable` | `error element_not_pressable: [e5 item Row] takes no input` |
| `option_unavailable` | `error option_unavailable: [e7 select Size] has no option "XL"; options: S \| M \| L` (option names escaped as in §A3) |
| `option_ambiguous` | `error option_ambiguous: 2 options of [e7 select Size] match "M": M, M/L` |
| `not_editable` | `error not_editable: [e5 button Save] takes no text` |
| `deadline_before_send` | `error deadline_before_send: the time limit ran out before anything was sent` + `hint: raise --timeout` |
| `wait_timeout` (surface) | `error wait_timeout: "Saved" did not appear in 10s` + the delta since the wait began (the time the wait was given, never the time measured: whole seconds `10s`, else one decimal `2.5s`) |
| `note_too_long` (surface) | `error note_too_long: a note holds at most 80 characters` |
| `usage` (surface) | `error usage: <clap's first line>` + `hint: {tool} --help` |

- Messages name controls by their token (§A3), never by a bare ref, so a model can act on them.
- Every refusal says nothing was sent by its code alone (contract §5: a Refusal means nothing was sent); no extra
  line is printed for that.

## A12. Find

```
5 matches for "econ." (4 hidden)
- Category guide > Economics | econ.EM (Econometrics) (hidden; expand [e175 button Economics (collapsed)])
- Category guide > Archive | See econ.EM for methods.
```

- First line: `N matches for "<text>"`, then ` (K hidden)` when some are hidden. No match:
  `no match for "<text>"` (not an error).
- One line per hit [C§6 `Hit`]: `- ` + the section path joined by ` > ` + ` | ` + the line (no section: `- ` + the
  line); a hit on a control
  prints its token as the line. Hidden hits end with `(hidden)` or `(hidden; expand <token>)`.
- At most 20 lines, then `… N more matches: {find "<longer text>"}`.

## A13. `--json`

Top-level keys print in this order:
`{"version": "<the tool's format version>", "ok": true, "command": "<command>", "text": "<the text reply>",
"data": {…}}`, or `"ok": false` with `"error": {"code", "message", "hint", "details"}`. tabref prints
`"version": "0.3"`; deskref its own. `data` holds the contract values with refs added:
`view` (PageModel / AppModel), `outcome` (ActionOutcome), `changes`, `events`, `notes`. An action reply also
carries `"digest"` (§A7.6) at the top level, next to `"text"`. Password and secure values are masked in `data`
exactly as in text (`"••••••••"`, or `""` when empty): in the view, readbacks and `Value` records. `StableKey`, `verified`,
`coverage` and refusal `details` appear only here.

## A14. Targets

`T` in any command is one of:

- a ref: `e5`;
- a quoted name the view shows: `"Save"`;
- a role word and a name: `button "Save"`;
- either of the last two followed by `nth N` (the Nth match in page order), `in "<text>"` (inside the block or row
  that holds the text) or `after "<text>"` (the first match after the text).
- for `{scroll}` only, `in "<label>"` alone (no name): the one scrollable block (list, table or region) whose label
  is exactly `<label>` is the container to scroll: `{scroll} down in "Files"` (tabref: contract §5
  `Target::Block(label)`). No such block fails `locate_not_found`; several fail `locate_ambiguous` listing them as
  block tokens, which never carry a ref (§A2): `[list Files]`, `[table Files]`. Any other verb given a bare
  `in "<label>"` fails `target_kind`.

A name that matches several controls fails `locate_ambiguous` and lists them as tokens (§A11). deskref adds the
menu-path target in its appendix.

## A15. Determinism and goldens

- Given the same contract values and the same session state (counter, cursors, notes), the text is the same byte
  for byte. No clock time, no measured millisecond, no random id ever prints in text.
- Records print in the engine's fixed order [C§4 "Order is fixed"]; the surface never re-sorts except to put the
  action's own changes before churn.
- Goldens: `crates/tabref/tests/golden/0.3/<name>.json` (recorded contract values + the command line + session
  state) and `<name>.txt` (expected stdout), replayed with no browser. Every example in this file is one of them.
  Required set: each reply shape (A1), each full-view reason (A6), each receipt row (A7.1), each settle row
  (A7.2), each delta row (A8), the cap line (A9), the notes line in a view, an action and after navigation
  (A10) and its eviction receipt, each digest row (A7.6), each error row (A11), find with and without hidden hits
  (A12).

---

# Part B: web section (tabref only)

## B1. Commands

The five commands. Old commands stay as hidden aliases through 0.3. They are removed in 0.4 only after
agent-data-gen's students retrained on 0.3 data pass their gate; until then agent-data-gen's harness runs tabref
with `--format 0.2`.

| Command | Does |
|---|---|
| `tabref open URL` | goes to URL, prints the full view |
| `tabref see [T]` | the full view, or the part inside T; `--find TEXT`, `--text [T]`, `--rows A-B`, `--png[=FILE]`, `--all` (navigation, header and footer whole, larger budget), `--full` (every line whole: no paragraph, code, dialog or option cuts) |
| `tabref do STEP` / `tabref do <<'EOF'` | one action, or several steps, one per line; `wait …` and `note …` are steps |
| `tabref js EXPR` | evaluates EXPR in the page, prints the value |
| `tabref tabs [N]` | lists tabs, or switches to tab N; `--close [N]`, `--quit` |

Commands named in printed lines use these forms only (never `snap`, `find`, `read`, `click`…):
`tabref see --rows 21-`, `tabref see --find <text>`, `tabref see --text`, `tabref see --all`, `tabref see --full`,
`tabref tabs 2`, `tabref do scroll e5`.

`tabref see T` / `tabref see --text T` with a plain quoted name (no role word, `nth`, `in` or `after`) names a part
of the page, tried in this order: the block whose label is exactly the name (several fail `locate_ambiguous` with
block tokens); else the section under the heading with that text; else the control, as in §A14. So
`tabref see "Billing"` shows the Billing region even when a button is also named Billing. (Web only: deskref's
`snap` takes no positional label.) `tabref do scroll down "Rows"` (also with `--until`) uses the same order for a plain name:
the scrollable block labelled exactly `Rows` first, else the control.

## B2. Page header

```
page "gleam | Word Book" http://127.0.0.1:PORT/definitions
```

`page "<title>" <url>`; secret query values redacted [C§8], fragment dropped. A title that is empty, or equals the
page URL (raw or percent-decoded: browsers show the URL when a page has none), is untitled and prints
`(untitled)` unquoted wherever a title prints: `page (untitled) <url>`, `-> /path (untitled)`,
`-> new tab 3 (untitled), now the current tab`, and in `tabref tabs` `[3] (untitled) <url> id=…`.

## B3. Links

A link (role `link`) with an address prints with no role word and `-> <short href>`: `[e7 glint -> /w/glint]`.
Another role with an address keeps its role word: `[e8 button Docs -> /docs]`. Same-site
addresses print as a path; others as `host/path`; the whole address is cut at 120 characters with `…`. The
`#fragment` is dropped (it can hold tokens), except on a link to this same document (its address without the
fragment equals the page's), which prints only the fragment: `-> #section`. A clickable with
no role and no href prints its name alone: `[e5 gleam]`.

## B4. Dialogs and frames

- Page dialogs (`role=dialog`/`alertdialog` blocks under `dialogs` [C§3]) are the web's modal blocks (§A4):
  `dialog "Privacy choices":` / `alert "Session expired":` (`BlockKind::AlertDialog`; MirrorEngine only.
  LegacyEngine maps alertdialog to Dialog, so under it every page dialog prints `dialog`).
- An in-page frame that was read prints inline as `frame: <items>` (one line) or `frame "<title>":` + items.
- Frames not read print one line before the footer:
  `frames: 2 not shown: 1 cross-origin (ads, widgets), 1 tiny or hidden`. The parts, in this order, each only
  when non-zero: `N cross-origin (ads, widgets)`, `N tiny or hidden` (contract `Hidden`, `ZeroSize`, `Tiny`,
  `Offscreen`), `N empty` (`Empty`), `N not read in time` (`TimedOut`, `Unreadable`).
- Engine truncation [C§3 `truncated`] prints one line before the footer:
  `not read: 1,240 nodes past the engine budget; tabref see --find <text> reads one part`. A block the engine left
  out was never printed, so it never has a ref; the line never names one.
- Coverage [C§4] in `no visible page change; not checked: <what>`: `<what>` is `1 frame from another site`,
  `2 frames from other sites`, `1 element`, `3 elements` (elements whose visibility this settle did not re-check
  [C§4 `unchecked_elements`]; a quiet page converges to none), joined by `, `.

## B5. Settle (constants for §A7.2)

`{cap}` = `5s` (contract §7 `hard_cap_ms` 5,000). Lines:

```
settle: cap 5s, still changing
settle: deadline, still changing
```

`near_empty` [C§7] adds, after the settle line position:
`note: the page was still rendering; tabref do wait --text <words you expect>, then tabref see`

## B6. Navigation and tabs in action replies

- A navigation the action caused: after the receipt, `-> <short url> "<title>"` (`; page reloaded` when the URL
  is the same), then `page changed: full view` and the view.
- A new tab (`TabOpened` [C§8]): `-> new tab 3 "<title>", now the current tab`, then that tab's view under
  `first look: full view`.
- The action closed its own tab: after the receipt, `page changed: tab closed` and no view; the next `{see}` shows
  the current tab.
- `Url` record without a new document (pushState): `~ -> /cart?step=2`; when only the fragment changed,
  `~ -> #section`.

## B7. Browser events (§A7.3)

| Event [C§8] | Line |
|---|---|
| `Dialog` (JS alert/confirm/prompt) | `dialog confirm "Sure?" dismissed` / `dialog alert "Hi" accepted` / `dialog prompt "Name?" answered "Ada"`; repeats fold with ` ×N` |
| `Download` | `download report.pdf 1.2 MB saved: <path>` / `download report.pdf canceled (over 500 MB)` (0.2.1's download lines otherwise) |
| `Exception` | `page error: TypeError: x is undefined (app.js:12)`, cut at 160 characters, at most 3, then `… N more page errors` |
| `Console` (error level only) | `console error: Failed to load resource`, cut at 160 characters, at most 3 of its own (counted apart from page errors), then `… N more console errors` |
| `Request` | never in text; `--json` only |

## B8. Web error codes

These print `error <code>: <message>` with 0.2.1's message text, command names rewritten as in §B1, and the
`hint:` 0.2.1 printed as its suggestion. Codes: the `cdp_*`, `download_*`, `dialog_unused`, `tab_busy`,
`page_left` sets in core (`RefusalCode`, `UncertainCode` and the connection errors). Lines that differ from 0.2.1
beyond command names. In the 0.3 format three engine codes print as the core's tool-neutral codes (§A11):
`cdp_option_unavailable` → `option_unavailable`, `cdp_option_ambiguous` → `option_ambiguous`, `cdp_not_editable` →
`not_editable` (text and `--json` `error.code`; the engine code stays in `error.details.engine_code`).
`--format 0.2` keeps the `cdp_*` codes and 0.2.1's lines.


| Code | Line |
|---|---|
| `cdp_click_intercepted` | `error cdp_click_intercepted: another element covers [e5 button Save]: [e88 button Accept all]` + `hint: close it first: tabref do click e88` |
| `cdp_node_gone` | for a ref target (`e12`): the §A11 `stale_ref` line and rules with this code, `error cdp_node_gone: e12 is gone (was [e12 button Save])` (MirrorEngine uses this code for a ref whose element it saw removed; LegacyEngine mostly says `stale_ref`, which keeps its own code); for a locator target: `error cdp_node_gone: [e5 button Save] left the page before input was sent` + the delta |
| `tab_busy` | `error tab_busy: another command is acting in this tab` + `hint: retry after it ends` |

## B9. Root views

`tabref see eN` prints only the control eN and what it holds, with the page header and a footer (blocks have
no ref, §A2). Under
MirrorEngine the subtree comes from the model and may differ from 0.2's `snap --root` in what the AX tree would
have grouped differently; that difference is accepted for the 0.3 format (contract §6). `--format 0.2` keeps
0.2.1's output (LegacyEngine).

## B10. Sessions (for §A2)

A tabref session is one browser instance tabref drives. It starts with the first command that reaches that browser
(launched or connected) and ends when that browser exits, when `tabref tabs --quit` closes it, or when a command
connects tabref to another browser. Daemon restarts and idle exits do not end it: the counter and ref map live on
disk, keyed by the browser instance. The next session starts at `e1`; refs and notes from the ended session are
gone (an old ref fails `stale_ref`).

---

# Part C: open points

Settled with deskref 2.0 (orchestrator, 2026-11-30; deskref's `spec/format-2.0.md` defers to Part A):
`no visible page change`, `page changed: full view`, snake_case codes with tabref's names for shared rows
(§A11), `ref_other_tab` in the core and `ref_other_app` in deskref's appendix, bracketed tokens, the delta cap (now 12 lines / 800 characters with no 60% switch, DRAFT 21, deskref told), `verified` in `--json` only, notes through `do note`, tool-neutral
`option_unavailable` / `option_ambiguous` / `not_editable` (§A11, §B8), the scroll marker for a block with no ref
(§A5, §A14; tabref resolves it through contract §5 `Target::Block(label)`, merged 2026-11-30 in #145).

Settled with agent-data-gen (their review of DRAFT 2, orchestrator decisions 2026-12-01): the history digest
(§A7.6); a new session starts at `e1` and §B10 says when a session ends; the note-eviction receipt (§A10); the
reorder line names the first 3 items (§A8); error lines change as §A11 pins them (agent-data-gen converts its
history rows with a script); alias removal in 0.4 waits on students retrained on 0.3 data, whose harness uses
`--format 0.2` until then (§B1). Accepted as written: `no visible page change` with its `; not checked:` suffix,
the reason lines, the cut markers, no milliseconds in text.

Settled by contract PR #151 (merged 2026-12-01): `Block.rows_below: Option<u32>` (also on `BlockMeta`) feeds the
unloaded-rows marker (§A5), and `BlockKind::AlertDialog` feeds `alert "<label>":` (§B4, MirrorEngine only).

Still open:

1. The 12-line / 800-character delta cap (replacing 30 lines / 2,000 characters and the 60% full-view switch,
   agreed with agent-data-gen with the §A9 conditions) is checked on agent-data-gen's dev rows before freezing;
   it may move with agent-data-gen's yes.
