# Snapshot main-frame origin

## Checkpoint 1 — branch setup

Fetched `fix/sticky-click-and-warning-stderr` and created `feat/snap-main-frame-origin` at `283872adb6cca6d0b782c3626a25f588c0936698`.

Author/committer audit (required before every push):

```text
George Shostakovych <106793646+gshost1@users.noreply.github.com>|George Shostakovych <106793646+gshost1@users.noreply.github.com>
```

## Checkpoint 2 — implementation, documentation, and regression coverage

- `tabref-page` now passes the main frame entry from the snapshot reader to its caller. This crate is the existing owner of the frame-tree reply, so passing the entry through here avoids another CDP read. No `tabref-core` or CDP parser changes were needed.
- The saved capture pairs that entry with its page target; the common snapshot view adds `data.origin` to the DOM and accessibility reports alike. No loader yields explicit JSON null. The origin URL uses the existing redaction policy, independently of the older target-info URL field.
- Added the JSON contract to the README, scripted-CDP and report unit tests, and a real Chrome CLI regression for a text-only page, a cut view, `history.pushState`, and cross-document navigation back to the same URL. No new JSON schema file is needed; this repo documents the envelope and command data in Markdown.
- Gate results and real sample to follow in checkpoint 3.

Author/committer audit:

```text
George Shostakovych <106793646+gshost1@users.noreply.github.com>|George Shostakovych <106793646+gshost1@users.noreply.github.com>
```
