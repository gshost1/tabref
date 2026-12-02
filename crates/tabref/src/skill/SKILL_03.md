# tabref: drive Chrome from the shell

- `tabref open URL` opens a page and prints its view. If no browser is connected, add `--launch`.
- `tabref see` prints the current view; `tabref see T` shows a part of it. Use `tabref see --find TEXT` to find text, hidden text too.
- The `do` command runs one action, as in `tabref do 'click "Save"'`. Pass multiple steps on stdin, one per line.
- `tabref js "EXPR"` evaluates JavaScript in the page and prints the value.
- `tabref tabs` lists tabs; `tabref tabs N` switches, and `tabref tabs --close N` closes one.
- `tabref skill more` prints rare setup, download, dialog, screenshot, browser, and tab details.

T is a printed ref like `e4`, a visible name like `"Save"`, or a role word and a name: `button "Save"`. Either name form can add `nth N`, `in "<text>"`, or `after "<text>"`.
For `locate_ambiguous`, follow `hint: add nth N or in "<text near it>"`.
Steps: `click T`, `double-click T`, `fill T VALUE` (replaces), `type T TEXT` (appends), `select T LABEL`, `check T`, `uncheck T`, `press KEY [T]`, `focus T`, `hover T`, `scroll down|T`, and `upload T FILE`; “wait …” and “note …” are steps (`wait --text X`, `note "fact"`).
A step can also be `open URL`, `see`, or `js "EXPR"`.

    tabref do <<'EOF'
    fill "Name" Ada
    fill "Email" a@b.c
    check "I agree"
    click "Submit"
    EOF

A batch stops at the failed step. It prints the reply of each step that ran, then the failed step's error, then `1 step after it did not run` for one step left or `<N> steps after it did not run` for more.
A cut footer or marker names the continuation: use `tabref see --rows A-B` for rows, `tabref see --all` for the larger budget, or `tabref see --full` for whole lines.
Read the action receipt and the changes below it before looking again. Receipts and change lines leave `options:` out; views show them when read.
Refs stay with the same control within a session while the engine holds it; a new session starts at `e1`. Related form controls can share one line; read it all before choosing a ref. An untitled page prints `page (untitled) <url>`.
`no visible page change` means nothing visible changed in the checked parts. `first look: full view` means this caller's first look at the document. `page changed: full view` means the page navigated or the old document is gone.
A long delta is still a delta: at most 12 change lines or 800 characters print, then a summary such as `… 182 more changes (150 text, 30 added, 2 removed): tabref see`. `too many changes: full view` only means the engine reported overflow.
`sent click [e12 button Pay], result unknown (<code>): tabref see before you retry` means delivery is uncertain; never blindly retry. Run `tabref see` and use what the page shows before deciding.

Pin facts with `tabref do 'note "order 4411"'`; they are kept for your caller across navigation until the session ends. Clear them with `tabref do 'note --clear'`. Non-empty notes print on the notes line.
Failures print `error <code>: <message>` and `hint: <one suggestion>` when available. For `stale_ref`, or MirrorEngine's `cdp_node_gone` for a removed ref, take the fresh control the error prints, or run `tabref see`.
Use `--format 0.2` for the old output.
