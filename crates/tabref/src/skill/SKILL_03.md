# tabref: drive Chrome from the shell

- `tabref open URL` opens a page and prints its view. If no browser is connected, add `--launch`.
- `tabref see` prints the current view; `tabref see T` shows a part of it. Use `tabref see --find TEXT` to find text.
- `tabref do STEP` runs one action. Pass multiple steps on stdin, one per line.
- `tabref js "EXPR"` evaluates JavaScript in the page and prints the value.
- `tabref tabs` lists tabs; `tabref tabs N` switches, and `tabref tabs --close N` closes one.

Use a printed control ref like `e4` or a visible name like `"Save"` as T.
Refs look like `eN` and stay with the same control within a session while the engine holds it; a new session starts at `e1`.
Related form controls can share one line; read it all before choosing a ref. An untitled page prints `page (untitled) <url>`.

    tabref do <<'EOF'
    fill "Name" Ada
    click "Save"
    EOF

Read the action receipt and the changes below it before looking again. Receipts and change lines leave `options:` out; views show them.
`no visible page change` means nothing visible changed in the checked parts. `first look: full view` means this caller's first look at the document. `page changed: full view` means the page navigated or the old document is gone.
A long delta is still a delta: at most 12 change lines or 800 characters print, then a summary such as `… 182 more changes (150 text, 30 added, 2 removed): tabref see`. `too many changes: full view` only means the engine reported overflow.
Use `tabref see` when you need the whole view.

Pin facts with `tabref do 'note "order 4411"'`; they are kept for your caller across navigation until the session ends. Clear them with `tabref do 'note --clear'`. Non-empty notes print on the notes line.
Failures print `error <code>: <message>` and `hint: <one suggestion>` when available. For `stale_ref`, or MirrorEngine's `cdp_node_gone` for a removed ref, take the fresh control the error prints, or run `tabref see`.
Use `--format 0.2` for the old output.
