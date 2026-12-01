# Output format 0.2 (`--format 0.2`)

Status: DRAFT 2 (2026-12-01). Owner: the tabref 0.3 surface lead. Source of truth for the types:
`spec/engine-contract-0.3.md` (contract v2), §2 and §10.3.

`--format 0.2` keeps tabref 0.2.1's text and `--json` output for tools and training data built on it. It exists
through 0.3 and is dropped with LegacyEngine in 0.4.

## 1. What is normative

**The v0.2.1 binary is the spec.** `tabref --format 0.2 <command>` prints, byte for byte, what the v0.2.1 tag
binary prints for the same command on the same page, after only these normalizations (contract §10.3):

- `@sXXXX:` session prefixes on refs removed;
- the fixture server port → `PORT`;
- temp paths → `TMP`;
- `\b\d+ms\b` → `Nms`.

The goldens under `crates/tabref/tests/golden/0.2.1/` are captured by running the v0.2.1 binary on
`bench/golden/script-0.2.txt` (gates lead; never blessed from new code). Where this file and a golden differ, the
golden wins and this file is fixed.

**One deliberate difference (security fix, #166):** a password or other secret field's value prints as
`"••••••••"` (`""` when empty) everywhere 0.2.1 printed the value: `snap`, action receipts, `read`, wait details,
`find` and `--json`. 0.2.1 printed it in plain text. The masking point is `tabref_page::secret_value` (the 0.3
format uses the same string). Goldens whose fixture has a secret field take those lines from the fixed build, not
from v0.2.1; every other line still comes from v0.2.1.

## 2. Engines

- `--format 0.2` always runs on **LegacyEngine** in 0.3, whatever `TABREF_ENGINE` says (orchestrator decision B1).
  It is byte-identical there.
- MirrorEngine is compared against the same goldens only for gate 5b, after renaming refs by first appearance
  (contract §2); that comparison is a gate, not a user-facing mode.

## 3. Refs

- Numbered as 0.2 numbers them: new nodes take numbers in `PageModel.ref_order` order (accessibility pre-order,
  out-of-process frames grafted at their owner), including nodes the view never prints. So a page's first
  printed ref may be `e21` (see `golden/table-open.txt`).
- The counter is the one session counter of contract §2, shared with the 0.3 format: a session that mixes
  `--format 0.2` and 0.3 commands never gives one number to two elements.
- The `@sXXXX:` long form prints where 0.2.1 printed it.

## 4. Reader's summary (informative)

For people reading goldens; the binary decides.

| Reply | 0.2.1 form |
|---|---|
| View header | `page "<title>" <url>` |
| Blocks | `label:` + items indented two spaces; `dialog "<label>":` blocks first; `frame:` lines; `frames: N not shown: …` |
| Controls | `[eN role name = "value" options: … (state)]`; links `[eN name -> /path]` |
| Footer | `-- N lines, X chars, all shown` or `-- …; cut: …; more: tabref snap --rows 21- \| tabref find <text>` |
| Single action | `clicked "Save"` (past tense + summary), then change lines (`+ …`, `- …`, `~ …`), new controls, `(no visible change)` suffixes, dialog and download lines, or a view of the new page |
| `do` step | `ok <verb> <summary>`, first change on the same line after `; `, full block on the last step |
| Find | `N matches for "<text>" (K hidden)` + `- section > path \| line (hidden; expand [eN …])` |
| Read | header, main block as text, controls without refs, footer |
| Error | `error <CLASS> (<kind>): <message>`, then `detail: …`, then `hint: …` |
| Settle note | `note: the page was still rendering; tabref wait --text <words you expect>, then tabref snap` |

Command names in printed suggestions are 0.2's (`tabref snap`, `tabref find`, `tabref tab N`).

## 5. What 0.3 changes (for migration)

| Area | 0.2 | 0.3 (`spec/format-0.3.md`) |
|---|---|---|
| Refs | numbered in `ref_order`, gaps for unprinted nodes | numbered at first print, dense |
| Action reply | past-tense first line, change report | `ok <verb> <token>` receipt + delta (§A7, §A8) |
| No change | ` (no visible change)` suffix | `no visible page change` line |
| Full view after an action | when the page navigated | fixed reason lines (§A6) |
| Errors | `error CLASS (kind): …` + `detail:` + `hint:` | `error <snake_case code>: …` + `hint:`; details in `--json` only |
| Commands in hints | `snap`, `find`, `read`, `tab` | `see`, `see --find`, `see --text`, `tabs` |
| Notes line, settle lines, churn line, delta cap | none | §A10, §A7.2, §A8, §A9 |
| `--json` | `{version, ok, command, data\|error}` | `{version: "0.3", ok, command, text, data\|error}`, error has `hint` |
