# tabref: rare commands

Downloads: an action or `open` that downloads prints the saved file's path. `tabref wait --download` waits
for one still running; `open --download-dir DIR URL` picks the folder (default for a browser tabref launched:
its state folder). In your own Chrome, tabref restores Chrome's default download behaviour after each
command; a download that starts after the command goes to Chrome's own folder and is not reported.

Upload checks widget boundaries in page JavaScript. A hostile page can defeat that check, but the files still go to that same page.
Use `tabref upload 'css=input#avatar' FILE` to target one file input in the main document directly.

JavaScript dialogs are accepted and reported; `--dialog dismiss` (or `accept=TEXT` for a prompt) answers the
first confirm, prompt or leave-page dialog of the whole command, `do` included; not reliable while another
tabref command runs at the same time. Without the daemon (always on Windows), a dialog that opens after a
command ends blocks the page until it is answered in the browser.

Browsers: `tabref open URL --launch` starts tabref's own Chrome when none is connected; add
`--profile DIR` to keep logins between runs (a profile of tabref's own, never yours). `tabref close --browser`
quits the browser `--launch` started (never one tabref did not start).
Only when the user asks for their own browser: `tabref connect --user-chrome` (opt-in; it drives their
logged-in Chrome and its sessions); `tabref connect --off` stops. Their browser asks them "Allow remote
debugging?" for tabref's connection; until it is answered commands fail with `cdp_approval_pending`. Do not
retry in a loop: have the prompt answered (the user, or a desktop tool), then run one command; tabref keeps
that one connection, so later commands ask nothing (and run one at a time there).
Connection warnings go to stderr in text mode; in JSON they stay in `data.warnings` or `error.details.warnings`.

Apps built on Chrome (Electron, reached with `--cdp PORT`): `open URL`, `open --new-tab URL` and `close` are refused,
as the windows are the app; read and act with snap, click and fill (js to read).

A slice of a long view: `tabref snap --from 1 --to 40` prints lines 1-40 (`read` takes both too).
Long tables: `tabref snap --rows 21-40` picks data rows by position, labelled `#N`, not by the table's own numbers.

Screenshots: `tabref screenshot --out FILE` saves a PNG of the page (`tabref screenshot T` of element T) and prints its path.

Waits: `tabref wait --text X`, `--gone X`, `--url TEXT` (the address contains it), `--idle`,
`--ref T --state enabled|visible|hidden|gone|value=X`. Every command takes `--timeout MS`
and `--json` (the `{version, ok, command, data|error}` envelope). Each command's options: `--help` after it.

`tabref snap --json` and `tabref open --json URL` when it returns a snapshot include `data.origin`:
compare its `target_id`, `frame_id`, and `loader_id` to identify the captured document.
The URL can change without replacing the document, and is redacted. `origin` is `null` without a loader ID.

Tabs: `tabref tabs`, `tabref tab N`, `tabref open --new-tab URL`, `tabref close [N]` (prints the count left; `--list` lists them). `tabref js "EXPR"` returns a page value as JSON.

More actions: `focus T`, `double-click T`, `press KEY [T]` (the key in T). `tabref read` prints the main text.
If fixed or sticky page elements block a click or hover, tabref tries to scroll clear and checks the target again before sending input.
Dates and times take plain values (`2027-07-31`, `14:30`). Single commands take the same target words, value last:
`tabref fill "Email" in "Billing" a@b.c`.
