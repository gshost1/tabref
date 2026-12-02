# W bench engine/format arms

Branch: `bench/dev-engine-arms`
Base: `origin/feat/mirror-0.3` at `9440f6b9735513c328cbc39b867b7385a48f1c8d`

## Plan

1. Add `--tabref-engine legacy|mirror` and `--tabref-format 0.2|0.3` to `bench/harness/run_web.py`.
2. Keep defaults byte-compatible with today: no `TABREF_ENGINE` is set when the option is unset, and format `0.2` does not inject any extra CLI flag.
3. For format `0.3`, make the tabref arm's existing PATH wrapper invoke the real binary as `tabref --format 0.3 <subcommand>`; `--format` is global in the Rust CLI, so this position is valid for `skill`, `open`, `do` stdin batches, and `--help`.
4. Set `TABREF_ENGINE` only in the environment used by the tabref arm's model/tool processes, never globally and never for other arms.
5. Record `tabref_engine` and `tabref_format` on every tabref row and make `bench/report.py` split tabref rows by those fields.
6. Verify `bench/vm/boxd.sh models` passes run_web args through and that `TABREF_BIN` copying still works.
7. Add unit tests under `bench/tests`; run `python3 -m pytest bench/tests -q` and `bash -n` on shell scripts.

## Owned files

- `bench/harness/*.py`
- `bench/report.py`
- `bench/vm/boxd.sh`
- `bench/tests/*`
- `worker-reports/mirror-0.3/w-bench-engine.md`

## Notes so far

- No Chrome is installed on this VM, so `run_web.py --smoke --taskset dev` cannot run here; the coordinator must run smoke and the free replay on its own boxd VM.
- No model benchmark will be run here.
- `bench/vm/boxd.sh` currently serializes all mode arguments with `printf '%q '` and appends them to the `run_web.py` command in `models` mode, so the new options should need no pass-through change. `TABREF_BIN` is copied to `/home/bench/tabref` and exported as `/home/bench/tabref` for the bench user; this must remain intact.

## Progress log

- Initialized branch at the required base and inspected `run_web.py`, `core.py`, `arms.py`, the tabref wrapper, `report.py`, `boxd.sh`, and the Rust clap definition.
- Confirmed `--format` is a global clap argument with values `0.2` and `0.3`; injecting it before the subcommand is valid.
- Confirmed the engine parser treats only `TABREF_ENGINE=mirror` as mirror; unset and `legacy` are legacy.

## Checkpoint: implementation pass 1

Implemented:

- `run_web.py` accepts `--tabref-engine legacy|mirror` (unset by default) and `--tabref-format 0.2|0.3` (default `0.2`).
- Tabref rows carry `tabref_engine` and `tabref_format`; an unset engine is recorded as `legacy`, the binary's effective default.
- `TABREF_ENGINE` and `HO_TABREF_FORMAT` are applied only for `arm == "tabref"` and only after Chrome launch/warm-up, immediately before the model process environment is finalized. Other arms receive neither variable.
- The tabref PATH wrapper injects the global flag as `--format 0.3` before the subcommand. This is the position covered by the Rust CLI parser test (`--format=0.3` before `skill`) and clap's separate-value form is `--format 0.3`.
- The wrapper's command scan now skips values of `--format` and `--dialog`, so an explicit global flag cannot hide a later `connect` command from the existing refusal.
- `report.py` splits normalized tabref rows as `tabref <engine>/<format>`; rows from before the new fields are grouped as `tabref legacy/0.2`.
- `boxd.sh` needed no pass-through change: `models` forwards `$args` to `run_web.py`, and the existing `TABREF_BIN` copy/export path is unchanged.

Verification so far:

- `python3 -m pytest bench/tests -q` -> `78 passed, 2 skipped in 13.54s`
- `python3 -m py_compile bench/harness/run_web.py bench/report.py` -> passed
- `bash -n bench/harness/bin/tabref/tabref bench/vm/boxd.sh` -> passed
- `python3 -I bench/harness/run_web.py --help` shows both new options; invalid `--tabref-format 0.4` exits 2.

The unit tests use a fake tabref binary and the real logging wrapper to verify these invocation shapes through the PATH wrapper: `skill`, `open`, `do` with a stdin batch, and `--help`. They also verify no flag is injected for unset/`0.2`, stdin is byte-preserved, and `connect` remains refused even when the caller passes `--format` themselves.

Still open:

- Final review of grouping/report compatibility and diff.
- Final gate run, report update, commit and push.
- No Chrome is installed here, so no `--smoke --taskset dev`; no model pass will be run.

## Final verification pass

Additional integration coverage now exercises `Runner.run_one` with Chrome and the model process mocked: the actual written JSONL row keeps `arm: "tabref"` and carries the chosen `tabref_engine`/`tabref_format`, while the exact environment passed to the model process contains `TABREF_ENGINE=mirror` and `HO_TABREF_FORMAT=0.3`.

Final local gates run on this VM:

- `python3 -m pytest bench/tests -q` -> `81 passed, 2 skipped in 14.89s`
- `python3 -m py_compile bench/harness/run_web.py bench/report.py bench/tests/test_engine_arms.py` -> passed
- `bash -n bench/harness/bin/tabref/tabref bench/vm/boxd.sh` -> passed
- `git diff --check` -> passed

Not run:

- `run_web.py --smoke --taskset dev`: per the task, this VM has no Chrome and the coordinator runs smoke plus the free replay on its own boxd VM.
- Any model pass or model benchmark: no key exists here and model benchmarks are forbidden for this worker.
- Rust gates: no Rust files were touched.

Prompt and warm-up compatibility: neither the prompt paragraph nor warm-up code was edited. The engine/format variables are added only after warm-up and immediately before the model process is started. The only intentional output-surface differences are the extra row fields and, when `--tabref-format 0.3` is selected, the real tabref binary receiving the global `--format 0.3` flag (which changes its guide/output by design).

Base note: `origin/feat/mirror-0.3` advanced from `9440f6b` to `1247a79` during the work. That one commit touches only `crates/tabref/src/daemon/engine_state_slicing.rs`, outside this task and non-overlapping, so no local base merge was needed.
