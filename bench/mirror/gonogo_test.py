"""Unit tests for the clean-view and gate contracts."""
from contextlib import nullcontext
import importlib.util
import json
import os
import shlex
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

spec = importlib.util.spec_from_file_location("gonogo", Path(__file__).with_name("gonogo.py"))
gonogo = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = gonogo
sys.dont_write_bytecode = True
spec.loader.exec_module(gonogo)


class GoNoGoTest(unittest.TestCase):
    def test_normalization_keeps_content_and_structure(self):
        left = 'page "Ticker" http://127.0.0.1:12345/ · refs eN = @sabcdefg:eN\n  [e12 button Retry in 700 ms]'
        right = 'page "Ticker" http://127.0.0.1:67890/\n  [@sabcdefh:e51 button Retry in 700 ms]'
        self.assertEqual(gonogo.normalize(left), gonogo.normalize(right))
        self.assertNotEqual(gonogo.normalize(left), gonogo.normalize(right.replace("700", "800")))
        self.assertNotEqual(gonogo.normalize(left), gonogo.normalize(right.replace("button", "link")))

    def test_difference_is_reported_with_both_lines(self):
        misses = gonogo.view_misses({"1: click": "Before"}, {"1: click": "After"})
        self.assertEqual(len(misses), 1)
        self.assertEqual(misses[0]["step"], "1: click")
        self.assertEqual(misses[0]["diff"][-2:], ["-Before", "+After"])

    def test_gate_thresholds_and_unmeasured_verifier(self):
        legacy = gonogo.Arm({"open": "Same"}, 12)
        mirror = gonogo.Arm({"open": "Same"}, 10)
        baseline = gonogo.Arm({}, 10)
        timings = {"a_changed": {"ratio": 5}, "a_unchanged": {"ratio": 1}}
        result = gonogo.row("desk", legacy, mirror, baseline, None, False, timings)
        self.assertEqual(result["verdict"], {"a_changed": "pass", "b": "pass", "c1": "pass", "c2": "not measured"})
        timings["a_changed"]["ratio"] = 4.99
        mirror.tokens = 10.25
        result = gonogo.row("desk", legacy, mirror, baseline, None, False, timings)
        self.assertEqual(result["verdict"], {"a_changed": "fail", "b": "fail", "c1": "pass", "c2": "not measured"})

    def test_sample_stats(self):
        samples = list(range(1, 16))
        self.assertEqual(gonogo.sample_stats(samples), {"median_ms": 8, "iqr_ms": 7, "samples_ms": samples})

    def test_changed_samples_report_stale_view_by_timed_index(self):
        mutations = {"legacy": 0, "mirror": 0}

        def command(_binary, args, arm):
            if args[0] == "js":
                mutations[arm] += 1
            count = mutations[arm]
            if arm == "mirror" and count == gonogo.WARMUPS + 2:
                count -= 1
            ref = 1 if arm == "legacy" else 12
            return f"[e{ref} button] Sample {count}", "", 1, 0

        with patch.object(gonogo, "command", side_effect=command):
            timings, misses = gonogo.measure_views("bin", "legacy", "mirror")
        self.assertEqual(len(timings["a_changed"]["legacy"]["samples_ms"]), gonogo.SAMPLES)
        self.assertEqual([miss["step"] for miss in misses], ["a_changed sample 2"])
        arm = gonogo.Arm({"initial snap": "Same"}, 10)
        row = gonogo.row("desk", arm, arm, arm, None, False, timings, misses)
        self.assertEqual(row["verdict"]["c1"], "fail")
        self.assertEqual(row["misses"], misses)

    def test_settle_tokens_excluded_from_script_tokens(self):
        with (
            patch.object(gonogo.HTTP, "open"),
            patch.object(gonogo, "browser", return_value=nullcontext({})),
            patch.object(gonogo, "daemon_status", return_value=("legacy", 9)),
            patch.object(gonogo, "command", return_value=("1234", "5678", 1, 0)),
            gonogo.run_arm("bin", Path("/"), "http://127.0.0.1", "desk", "mirror", "legacy") as (arm, _),
        ):
            self.assertEqual(arm.tokens, 28)
            self.assertEqual(arm.settle_tokens, 8)

    def test_runtime_path_over_budget_is_refused(self):
        with self.assertRaisesRegex(ValueError, "set a shorter TMPDIR"):
            gonogo.runtime_directory(Path("/") / ("ü" * 32))

    def test_verifier_absent_and_empty_are_not_measured(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            def check():
                self.assertIsNone(gonogo.read_mirror_verify(path, engine="legacy"))
                verify = gonogo.read_mirror_verify(path, engine="mirror")
                self.assertEqual(verify["reason"], "verifier missing")
                arm = gonogo.Arm({}, 0)
                self.assertEqual(gonogo.row("desk", arm, arm, arm, verify, False)["verdict"]["c2"], "fail")

            check()
            path.touch()
            check()

    def test_browser_verifier_environment_is_arm_local(self):
        with (
            tempfile.TemporaryDirectory() as directory,
            patch.dict(os.environ, {"TABREF_MIRROR_VERIFY": "/inherited.jsonl"}),
            patch.object(gonogo, "command", return_value=('{"data":{"running":false}}', "", 1, 0)),
        ):
            root = Path(directory)
            with gonogo.browser("bin", root / "mirror", "mirror", None, False, verify=True) as env:
                self.assertEqual(env["TABREF_MIRROR_VERIFY"], str(root / "mirror" / "verify.jsonl"))
            with gonogo.browser("bin", root / "legacy", "legacy", None, False, verify=False) as env:
                self.assertNotIn("TABREF_MIRROR_VERIFY", env)

    def test_verifier_totals_and_c2(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            first = {"tab": "t1", "version": 3, "missed": [], "extra": [], "shadow_gaps": 4}
            second = {"tab": "t1", "version": 4, "missed": [], "extra": [], "shadow_gaps": 2}
            lines = json.dumps(first) + "\n" + json.dumps(second) + "\n"
            path.write_text(lines, encoding="utf-8")
            steps = (gonogo.VerifyStep("open", 0, 1, True), gonogo.VerifyStep("action", 1, 2, True))
            verify = gonogo.read_mirror_verify(path, engine="mirror", steps=steps)
            self.assertEqual(verify, {"lines": 2, "per_step": [{"label": "open", "lines": 1},
                                                              {"label": "action", "lines": 1}],
                                      "measure_lines": 0, "missed_total": 0, "missed": [],
                                      "extra_total": 0, "shadow_gaps_total": 6})
            arm = gonogo.Arm({}, 0)
            self.assertEqual(gonogo.row("desk", arm, arm, arm, verify, False)["verdict"]["c2"], "pass")
            incomplete = gonogo.read_mirror_verify(
                path, engine="mirror", steps=(*steps, gonogo.VerifyStep("missing action", 2, 2, True)),
            )
            self.assertEqual((incomplete["reason"], incomplete["missing_step"], incomplete["lines"]),
                             ("incomplete", "missing action", 2))
            row = gonogo.row("desk", arm, arm, arm, incomplete, False)
            self.assertEqual(row["verdict"]["c2"], "fail")
            result_path = Path(directory) / "result.json"
            result_path.write_text(json.dumps({"rows": [row], "spawn_floor_ms": None}), encoding="utf-8")
            report = subprocess.check_output(
                [sys.executable, "-I", str(gonogo.BENCH / "report.py"), "mirror", str(result_path)], text=True,
            )
            self.assertIn("fail (incomplete: no verifier line for missing action) | 0 | 0 | 6 |", report)
            for count in (1, 21):
                second["missed"] = list(range(count))
                second["extra"] = [0]
                path.write_text(json.dumps(first) + "\n" + json.dumps(second) + "\n", encoding="utf-8")
                verify = gonogo.read_mirror_verify(path, engine="mirror", steps=steps)
                self.assertEqual(verify["missed_total"], count)
                self.assertEqual(verify["extra_total"], 1)
                self.assertEqual(verify["missed"], [
                    {"step": "action", "line": 2, "tab": "t1", "version": 4, "change": index}
                    for index in range(min(count, 20))
                ])
                self.assertEqual(gonogo.row("desk", arm, arm, arm, verify, False)["verdict"]["c2"], "fail")

    def test_verifier_rejects_malformed_lines(self):
        valid = '{"tab":"t1","version":1,"missed":[],"extra":[],"shadow_gaps":0}'
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            for line, message in (
                ("{", "Expecting property name"),
                ("[]", "expected a JSON object"),
                (valid.replace(',"extra":[]', ""), "missing key 'extra'"),
                (valid.replace('"version":1', '"version":true'), "invalid value for 'version'"),
                (valid.replace('"version":1', '"version":-1'), "invalid value for 'version'"),
                (valid.replace('"shadow_gaps":0', '"shadow_gaps":-1'), "invalid value for 'shadow_gaps'"),
                (valid.replace('"missed":[]', '"missed":[NaN]'), "invalid JSON constant: NaN"),
                (valid.replace('"missed":[]', '"missed":{}'), "invalid value for 'missed'"),
                (valid.replace('"extra":[]', '"extra":0'), "invalid value for 'extra'"),
                (valid.replace('"extra":[]', '"extra":["leftover"]'), "'extra' cannot contain more entries than 'missed'"),
            ):
                with self.subTest(line=line):
                    path.write_text(valid + "\n" + line + "\n", encoding="utf-8")
                    with self.assertRaisesRegex(ValueError, f"verify.jsonl:2:.*{message}"):
                        gonogo.read_mirror_verify(path, engine="mirror")

    def test_verifier_attribution_keeps_timing_out_of_script_completeness(self):
        click = gonogo.action('click "Submit"')[0]
        scripted_js = gonogo.js("move()", None, gonogo.wait_text("Ready"))
        steps = (scripted_js, gonogo.action(click[1]))
        click_label = f"2: {shlex.join(click)}"
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            env = {"TABREF_MIRROR_VERIFY": str(path)}

            def command(_binary, args, arm_env):
                if arm_env is env and (args[0] == "open" or args == ("js", gonogo.MUTATE)):
                    missed = ["stale"] if args[0] == "js" else []
                    record = {"tab": "t1", "version": 1, "missed": missed, "extra": [], "shadow_gaps": 0}
                    with path.open("a", encoding="utf-8") as stream:
                        stream.write(json.dumps(record) + "\n")
                return "", "", 1, 0

            with (
                patch.dict(gonogo.PAGES, {"ops/shipments": ("/fixture", steps)}),
                patch.object(gonogo.HTTP, "open"),
                patch.object(gonogo, "browser", return_value=nullcontext(env)),
                patch.object(gonogo, "daemon_status", return_value=("mirror", 9)),
                patch.object(gonogo, "command", side_effect=command),
                gonogo.run_arm("bin", Path(directory), "http://127.0.0.1", "ops/shipments", "mirror", "mirror")
                as (arm, mirror_env),
            ):
                self.assertEqual(arm.script_lines, 1)
                gonogo.measure_views("bin", {}, mirror_env)
                verify = gonogo.read_mirror_verify(
                    path, engine=arm.engine, steps=arm.verify_steps, measure_from=arm.script_lines,
                )
            timing_lines = gonogo.WARMUPS + gonogo.SAMPLES
            self.assertEqual((verify["reason"], verify["missing_step"]), ("incomplete", click_label))
            self.assertEqual(verify["per_step"], [
                {"label": label, "lines": count} for label, count in (
                    ("open", 1), ("open-ready wait", 0), ("initial snap", 0),
                    ("1: js 'move()'", 0), ("1: js 'move()' wait 1", 0), ("1: js 'move()' view", 0),
                    (click_label, 0), (f"{click_label} view", 0),
                )
            ])
            self.assertEqual(verify["measure_lines"], timing_lines)
            self.assertEqual(verify["missed_total"], timing_lines)
            self.assertEqual(verify["missed"][0], {
                "step": "measure_views", "line": 2, "tab": "t1", "version": 1, "change": "stale",
            })

    def test_daemon_status_requires_requested_engine_and_running_daemon(self):
        with patch.object(gonogo, "command", return_value=('{"data":{"running":true,"pid":9}}', "", 1, 0)):
            self.assertEqual(gonogo.daemon_status("bin", {}, "legacy", "arm", baseline=True), ("unreported", 9))
            for requested in ("legacy", "mirror"):
                with self.assertRaisesRegex(ValueError, "daemon status did not report data.engine"):
                    gonogo.daemon_status("bin", {}, requested, "arm")
        with patch.object(gonogo, "command",
                          return_value=('{"data":{"running":true,"pid":9,"engine":"legacy"}}', "", 1, 0)):
            self.assertEqual(gonogo.daemon_status("bin", {}, "legacy", "arm"), ("legacy", 9))
            with self.assertRaisesRegex(ValueError, "mirror engine not available on this binary"):
                gonogo.daemon_status("bin", {}, "mirror", "arm")
        with patch.object(gonogo, "command",
                          return_value=('{"data":{"running":true,"pid":9,"engine":"mirror"}}', "", 1, 0)):
            self.assertEqual(gonogo.daemon_status("bin", {}, "mirror", "arm"), ("mirror", 9))
            with self.assertRaisesRegex(ValueError, "requested legacy but daemon reports mirror"):
                gonogo.daemon_status("bin", {}, "legacy", "arm")
        with patch.object(gonogo, "command", return_value=('{"data":{"running":false}}', "", 1, 0)):
            with self.assertRaisesRegex(ValueError, "expected a running tabref daemon"):
                gonogo.daemon_status("bin", {}, "legacy", "arm")
            with self.assertRaisesRegex(ValueError, "expected a running tabref daemon"):
                gonogo.daemon_status("bin", {}, "mirror", "arm")


if __name__ == "__main__":
    unittest.main()
