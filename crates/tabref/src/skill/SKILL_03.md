# tabref: drive Chrome from the shell

- `tabref open URL` opens a page and prints its view. If no browser is connected, add `--launch`.
- `tabref see` prints the whole view; `tabref see T` shows a part of it. Use `tabref see --find TEXT` to find text.
- `tabref do STEP` runs one action. Pass multiple steps on stdin, one per line.
- `tabref js "EXPR"` evaluates JavaScript in the page and prints the value.
- `tabref tabs` lists tabs; `tabref tabs N` switches, and `tabref tabs --close N` closes one.

Use a printed control ref like `e4` or a visible name like `"Save"` as T.
Refs look like eN and stay with the same control within a session while it is known.

    tabref do <<'EOF'
    fill "Name" Ada
    click "Save"
    EOF

Read the action receipt and the changes below it before looking again.
`no visible page change` means there is no delta. `page changed: full view` means a full
view replaced the delta; `first look: full view` means this is your first look at the document.
Use `tabref see` when you need the whole view.

Pin facts with `tabref do 'note "order 4411"'` so they survive navigation, and clear them with
`tabref do 'note --clear'`. Pinned facts appear on the notes line.
Failures print `error <code>: <message>` and a `hint: <one suggestion>` when available.
Use `--format 0.2` for the old output.
