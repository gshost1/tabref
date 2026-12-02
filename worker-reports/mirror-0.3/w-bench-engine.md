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
