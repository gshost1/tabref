"""Tests for the paid dev bench's tabref engine and output-format arms. No Chrome, no network, no model."""
import argparse
import contextlib
import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

BENCH = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(BENCH / "harness"))
sys.path.insert(0, str(BENCH / "heldout"))
import core  # noqa: E402


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


run_web = load("run_web", BENCH / "harness" / "run_web.py")
bench_report = load("bench_report_engine_arms", BENCH / "report.py")


class ArgumentTests(unittest.TestCase):
    def test_defaults_preserve_todays_behavior(self):
        a = run_web.parse_args([])
        self.assertIsNone(a.tabref_engine)
        self.assertEqual(a.tabref_format, "0.2")
        self.assertEqual(run_web.tabref_arm_env(a), {})
        self.assertEqual(run_web.tabref_row_fields(a), {"tabref_engine": "legacy", "tabref_format": "0.2"})

    def test_engine_and_format_choices_parse(self):
        a = run_web.parse_args(["--tabref-engine", "mirror", "--tabref-format", "0.3"])
        self.assertEqual(a.tabref_engine, "mirror")
        self.assertEqual(a.tabref_format, "0.3")
        self.assertEqual(run_web.tabref_row_fields(a), {"tabref_engine": "mirror", "tabref_format": "0.3"})

    def test_invalid_values_are_rejected(self):
        for args in (["--tabref-engine", "other"], ["--tabref-format", "0.4"], ["--tabref-engine", "mirror"],
                     ["--tabref-engine", "mirror", "--tabref-format", "0.2"]):
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                run_web.parse_args(args)

    def test_engine_and_format_env_apply_only_to_the_tabref_arm(self):
        a = run_web.parse_args(["--tabref-engine", "mirror", "--tabref-format", "0.3"])
        env = {"PATH": "x"}
        run_web.apply_tabref_arm_env(env, "tabref", a)
        self.assertEqual(env["TABREF_ENGINE"], "mirror")
        self.assertEqual(env["HO_TABREF_FORMAT"], "0.3")
        other = {"PATH": "x"}
        run_web.apply_tabref_arm_env(other, "ab", a)
        self.assertNotIn("TABREF_ENGINE", other)
        self.assertNotIn("HO_TABREF_FORMAT", other)

    def test_legacy_engine_is_explicit_in_env_but_format_02_injects_nothing(self):
        a = run_web.parse_args(["--tabref-engine", "legacy", "--tabref-format", "0.2"])
        self.assertEqual(run_web.tabref_arm_env(a), {"TABREF_ENGINE": "legacy"})

    def test_clean_base_env_does_not_inherit_engine_or_format_settings(self):
        with tempfile.TemporaryDirectory() as home, \
                mock.patch.dict(os.environ, {"TABREF_ENGINE": "mirror", "HO_TABREF_FORMAT": "0.3"}):
            env = core.base_env(home)
        self.assertNotIn("TABREF_ENGINE", env)
        self.assertNotIn("HO_TABREF_FORMAT", env)

    def test_tabref_env_is_added_after_warmup_and_before_the_model_process(self):
        import inspect
        source = inspect.getsource(run_web.Runner.run_one)
        self.assertLess(source.index("warmup.warm_up"), source.index("apply_tabref_arm_env"))
        self.assertLess(source.index("apply_tabref_arm_env"), source.index("subprocess.Popen"))
        self.assertIn("base_row.update(tabref_row_fields(a))", source)


class WrapperTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.real = root / "real-tabref"
        self.real.write_text("#!/bin/bash\n"
                             "printf '%s\\n' \"$@\" > \"$FAKE_ARGS\"\n"
                             "cat > \"$FAKE_STDIN\"\n"
                             "printf 'fake binary ok\\n'\n")
        self.real.chmod(0o755)
        self.args_file = root / "args"
        self.stdin_file = root / "stdin"
        self.log = root / "tool.log"
        self.arm_home = root / "arm-home"
        self.arm_home.mkdir()

    def tearDown(self):
        self.tmp.cleanup()

    def invoke(self, *args, stdin="", ho_format=None):
        env = dict(os.environ, TABREF_BIN=str(self.real), HO_CDP_PORT="4242", HO_ARM_HOME=str(self.arm_home),
                   HO_RUNS=str(Path(self.tmp.name) / "runs"), HO_WRAP=str(core.WRAP), AD_LOG=str(self.log),
                   FAKE_ARGS=str(self.args_file), FAKE_STDIN=str(self.stdin_file), TMPDIR=self.tmp.name)
        if ho_format is not None:
            env["HO_TABREF_FORMAT"] = ho_format
        else:
            env.pop("HO_TABREF_FORMAT", None)
        return subprocess.run([str(core.BIN / "tabref" / "tabref"), *args], input=stdin, capture_output=True,
                              text=True, env=env, timeout=20)

    def read_args(self):
        return self.args_file.read_text().splitlines()

    def test_format_03_is_a_global_flag_before_every_command_shape(self):
        cases = [(("skill",), ""), (("open", "http://127.0.0.1:8794/x"), ""),
                 (("do",), "click \"Save\"\nwait text \"Done\"\n"), (("--help",), "")]
        for argv, stdin in cases:
            with self.subTest(argv=argv):
                p = self.invoke(*argv, stdin=stdin, ho_format="0.3")
                self.assertEqual(p.returncode, 0, p.stderr)
                self.assertEqual(p.stdout, "fake binary ok\n")
                self.assertEqual(self.read_args(), ["--format", "0.3", *argv])
                self.assertEqual(self.stdin_file.read_text(), stdin)
        self.assertTrue(self.log.read_text().strip())

    def test_format_02_and_unset_format_do_not_inject_a_flag(self):
        for ho_format in (None, "0.2"):
            with self.subTest(ho_format=ho_format):
                p = self.invoke("skill", ho_format=ho_format)
                self.assertEqual(p.returncode, 0, p.stderr)
                self.assertEqual(self.read_args(), ["skill"])

    def test_a_caller_given_format_is_not_doubled(self):
        for args in (("--format", "0.2", "--help"), ("skill", "--format=0.2"), ("--format", "0.3", "skill")):
            with self.subTest(args=args):
                p = self.invoke(*args, ho_format="0.3")
                self.assertEqual(p.returncode, 0, p.stderr)
                self.assertEqual(self.read_args(), list(args))

    def test_connect_is_still_refused_when_the_caller_passes_format(self):
        for args in (("--format", "0.2", "connect", "--user-chrome"), ("--format=0.2", "connect", "--user-chrome")):
            with self.subTest(args=args):
                p = self.invoke(*args, ho_format="0.3")
                self.assertEqual(p.returncode, 64)
                self.assertIn("connect is disabled", p.stderr)


class RunOneIntegrationTests(unittest.TestCase):
    def test_tabref_run_row_and_model_environment_carry_the_chosen_arm_config(self):
        class Mod:
            @staticmethod
            def web_seed(tid, rnd):
                return 7

            @staticmethod
            def web_expectations(tid):
                return {"expected": tid}

            @staticmethod
            def verify_web(task, ctx, answer, state):
                return True, "ok"

        class FakeProc:
            def communicate(self, timeout=None):
                final = {"type": "result", "result": "answer", "num_turns": 1, "total_cost_usd": 0.01,
                         "usage": {"input_tokens": 3, "output_tokens": 2}}
                return json.dumps(final) + "\n", ""

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            a = argparse.Namespace(tabref_engine="mirror", tabref_format="0.3", model="m", host="testhost",
                                   base="http://127.0.0.1:8794", timeout=5, budget=5.0, spent_rerun=None,
                                   fresh_pass_id=None, chrome="chrome-test-bin")
            ts = types.SimpleNamespace(name="dev", sealed=False, tasks={"dw1": {"prompt": "prompt {base}"}}, mod=Mod)
            runner = run_web.Runner.__new__(run_web.Runner)
            runner.a, runner.ts, runner.key, runner.vault = a, ts, "key", None
            runner.site = types.SimpleNamespace(reset=mock.Mock(return_value={}), state=mock.Mock(return_value={}))
            runner.display = types.SimpleNamespace(mode="headless", env={})
            runner.runs, runner.web = root, root / "web-dev"
            runner.home = runner.web / "home"
            runner.home.mkdir(parents=True)
            runner.spent, runner.max_cost = 0.0, 0.0
            runner.versions = {"claude": "claude-test", "chrome": "chrome-test", "tabref": "tabref-test"}
            runner.tabref = root / "tabref"
            runner.say = lambda *args, **kwargs: None
            arm_env = {"AGENT_DESKTOP_HOME": str(root / "ad-home"), "HO_ARM_HOME": str(root / "arm-home"),
                       "HO_CDP_PORT": "", "TABREF_BIN": str(root / "tabref"), "PATH": "/usr/bin:/bin"}
            captured = {}

            def popen(cmd, **kwargs):
                captured["cmd"] = cmd
                captured["env"] = kwargs["env"]
                return FakeProc()

            warm = {"warmup": "test", "warmup_s": 0.01, "warmup_reached": True, "warmup_tab_left": False}
            patches = (mock.patch.object(run_web.core, "arm_env", return_value=arm_env),
                       mock.patch.object(run_web.core, "launch_chrome", return_value=mock.Mock(pid=123)),
                       mock.patch.object(run_web.core, "stop_chrome", return_value=True),
                       mock.patch.object(run_web.core, "stop_arm_daemons"),
                       mock.patch.object(run_web.core, "profile_processes", return_value=[]),
                       mock.patch.object(run_web.core, "claude_bin", return_value=root / "claude"),
                       mock.patch.object(run_web.core, "ad_bin", return_value=root / "agent-desktop"),
                       mock.patch.object(run_web.core, "tool_log_totals", return_value=(2, 1.5)),
                       mock.patch.object(run_web.core, "host_label", return_value="vm"),
                       mock.patch.object(run_web, "bench_dialogs", return_value=[]),
                       mock.patch.object(run_web.warmup, "warm_up", return_value=warm),
                       mock.patch.object(run_web.subprocess, "Popen", side_effect=popen))
            with patches[0], patches[1], patches[2], patches[3], patches[4], patches[5], patches[6], patches[7], \
                    patches[8], patches[9], patches[10], patches[11]:
                runner.run_one("tabref", "dw1", 0)
            self.assertEqual(captured["env"]["TABREF_ENGINE"], "mirror")
            self.assertEqual(captured["env"]["HO_TABREF_FORMAT"], "0.3")
            row = json.loads((root / "results-web.jsonl").read_text().splitlines()[0])
            self.assertEqual(row["arm"], "tabref")
            self.assertEqual(row["tabref_engine"], "mirror")
            self.assertEqual(row["tabref_format"], "0.3")
            self.assertTrue(row["success"])


class ReportGroupingTests(unittest.TestCase):
    def raw(self, engine, form, wall, host="vm"):
        return {"suite": "web", "arm": "tabref", "task": "hw1", "model": "m", "success": True, "cli_s": 1,
                "wall_s": wall, "input_total": 100, "output_tokens": 0, "num_turns": 3, "verify": "x",
                "host": host, "valid": True, "cost_usd_list": 0.1,
                "tabref_engine": engine, "tabref_format": form}

    def write(self, rows):
        f = tempfile.NamedTemporaryFile("w", suffix=".jsonl", delete=False)
        f.write("".join(json.dumps(r) + "\n" for r in rows))
        f.close()
        self.addCleanup(lambda: Path(f.name).unlink(missing_ok=True))
        return f.name

    def test_load_splits_tabref_rows_by_engine_and_format(self):
        path = self.write([self.raw("legacy", "0.2", 10), self.raw("mirror", "0.3", 20)])
        rows, hosts, skipped = bench_report.load_by_taskset([path], None, {"tabref"})
        got = {r["arm"]: r for r in rows["heldout"]}
        self.assertEqual(sorted(got), ["tabref legacy/0.2", "tabref mirror/0.3"])
        self.assertEqual(got["tabref mirror/0.3"]["tabref_engine"], "mirror")
        self.assertEqual(got["tabref mirror/0.3"]["tabref_format"], "0.3")
        self.assertEqual(hosts["heldout"]["tabref mirror/0.3"], {"vm"})
        self.assertEqual(skipped["heldout"], 0)

    def test_models_report_ranks_the_split_groups_and_hosts(self):
        path = self.write([self.raw("legacy", "0.2", 10), self.raw("mirror", "0.3", 20)])
        text = "\n".join(bench_report.models(argparse.Namespace(results=[path], baseline=False, model=None, arms=None)))
        self.assertIn("| 1 | tabref legacy/0.2 | vm | 1/1 |", text)
        self.assertIn("| 2 | tabref mirror/0.3 | vm | 1/1 |", text)
        self.assertIn("Where tabref legacy/0.2 loses", text)

    def test_rows_without_the_new_fields_are_the_legacy_02_default(self):
        row = self.raw("mirror", "0.3", 10)
        row.pop("tabref_engine")
        row.pop("tabref_format")
        path = self.write([row])
        rows, _, _ = bench_report.load_by_taskset([path], None, {"tabref"})
        self.assertEqual(rows["heldout"][0]["arm"], "tabref legacy/0.2")


class BoxdPassThroughTests(unittest.TestCase):
    def test_models_mode_passes_run_web_args_and_copies_tabref_bin(self):
        text = (BENCH / "vm" / "boxd.sh").read_text()
        self.assertIn("python3 -I harness/run_web.py --display xvfb --chrome $chrome --host vm $args", text)
        self.assertIn('boxd machine cp "$TABREF_BIN" "$name:/tmp/tabref"', text)
        self.assertIn('tabref_env="TABREF_BIN=/home/bench/tabref"', text)


if __name__ == "__main__":
    unittest.main()
