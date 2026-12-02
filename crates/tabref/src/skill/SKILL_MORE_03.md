# tabref: rare commands and recovery

Downloads: an action or `tabref open URL` that downloads prints the saved file's path. `tabref do 'wait --download'` waits for one still running; `tabref open --download-dir DIR URL` picks the folder (default for a browser tabref launched: its state folder). In your own Chrome, tabref restores Chrome's default download behaviour after each command; a download that starts after the command goes to Chrome's own folder and is not reported.

Upload checks widget boundaries in page JavaScript. A hostile page can defeat that check, but the files still go to that same page. Use a batch step with `css=` to target one file input in the main document directly:

    tabref do <<'EOF'
    upload css=input#avatar report.pdf
    EOF

JavaScript dialogs are accepted and reported; `--dialog dismiss` (or `accept=TEXT` for a prompt) answers the first confirm, prompt or leave-page dialog of the whole command, `do` included; not reliable while another tabref command runs at the same time. Without the daemon (always on Windows), a dialog that opens after a command ends blocks the page until it is answered in the browser.

Browsers: `tabref open URL --launch` starts tabref's own Chrome when none is connected; add `--profile DIR` to keep logins between runs (a profile of tabref's own, never yours). `tabref tabs --quit` quits the browser `--launch` started (never one tabref did not start).
Only when the user asks for their own browser: `tabref connect --user-chrome` (opt-in; it drives their logged-in Chrome and its sessions); `tabref connect --off` stops. Their browser asks them "Allow remote debugging?" for tabref's connection; until it is answered commands fail with `cdp_approval_pending`. Do not retry in a loop: have the prompt answered (the user, or a desktop tool), then run one command; tabref keeps that one connection, so later commands ask nothing (and run one at a time there).

Apps built on Chrome (Electron, reached with `--cdp PORT`): `tabref open URL`, `tabref open --new-tab URL` and `tabref tabs --close` are refused, as the windows are the app; inspect with `tabref see`, act through `tabref do 'click "Save"'`, and use `tabref js "EXPR"` to read page values.

A slice of a long table or list: `tabref see --rows 21-40` picks data rows by position, labelled `#N`, not by the table's own numbers. Follow printed row continuations such as `tabref see --rows 21-`; use `tabref see --all` for navigation, header and footer whole with a larger budget, or `tabref see --full` for every line whole.
For main text rather than the view, use `tabref see --text`; add rows with `tabref see --text --rows 21-40`, or a section with `tabref see --text --section "Order total"`.

Screenshots: `tabref see --png` saves a PNG of the page and prints its path, `tabref see --png e5` saves element e5, and `tabref see --png=page.png` chooses the file.

Waits are steps: `tabref do 'wait --text "Saved"'`, `tabref do 'wait --gone "Working"'`, `tabref do 'wait --url /orders'`, `tabref do 'wait --idle'`, or `tabref do 'wait --ref e5 --state enabled'`. States are enabled, visible, hidden, gone or value=X. Every command takes `--timeout MS` and `--json` (the `{version, ok, command, data|error}` envelope). Each command's options: `--help` after it.

Tabs: `tabref tabs` lists them, `tabref tabs N` switches, `tabref open --new-tab URL` opens one, `tabref tabs --close N` closes one (prints the count left), and `tabref tabs --close N --list` lists what is left.

More steps: `focus T`, `double-click T`, and `press KEY [T]` (the key in T). `tabref see --text` prints the main text. Dates and times take plain values (`2027-07-31`, `14:30`). Target words keep the value last in a step:

    tabref do <<'EOF'
    fill "Email" in "Billing" a@b.c
    EOF
