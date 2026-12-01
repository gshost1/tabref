"""Unit tests for the clean-view and gate contracts."""
from contextlib import nullcontext
import importlib.util
import json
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
            self.assertIsNone(gonogo.read_mirror_verify(path, 1))
            path.touch()
            self.assertIsNone(gonogo.read_mirror_verify(path, 1))

    def test_verifier_totals_and_c2(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            first = {"tab": "t1", "version": 3, "missed": [], "extra": ["extra"], "shadow_gaps": 4}
            second = {"tab": "t1", "version": 4, "missed": [], "extra": [], "shadow_gaps": 2}
            lines = json.dumps(first) + "\n" + json.dumps(second) + "\n"
            path.write_text(lines, encoding="utf-8")
            verify = gonogo.read_mirror_verify(path, 2)
            self.assertEqual(verify, {"lines": 2, "expected_lines": 2, "missed_total": 0, "missed": [],
                                      "extra_total": 1, "shadow_gaps_total": 6})
            arm = gonogo.Arm({}, 0)
            self.assertEqual(gonogo.row("desk", arm, arm, arm, verify, False)["verdict"]["c2"], "pass")
            incomplete = gonogo.read_mirror_verify(path, 3)
            self.assertEqual((incomplete["reason"], incomplete["expected_lines"], incomplete["lines"]),
                             ("incomplete", 3, 2))
            row = gonogo.row("desk", arm, arm, arm, incomplete, False)
            self.assertEqual(row["verdict"]["c2"], "fail")
            result_path = Path(directory) / "result.json"
            result_path.write_text(json.dumps({"rows": [row], "spawn_floor_ms": None}), encoding="utf-8")
            report = subprocess.check_output(
                [sys.executable, "-I", str(gonogo.BENCH / "report.py"), "mirror", str(result_path)], text=True,
            )
            self.assertIn("fail (incomplete: expected 3, got 2) | 0 | 1 | 6 |", report)
            for count in (1, 21):
                second["missed"] = list(range(count))
                path.write_text(json.dumps(first) + "\n" + json.dumps(second) + "\n", encoding="utf-8")
                verify = gonogo.read_mirror_verify(path, 2)
                self.assertEqual(verify["missed_total"], count)
                self.assertEqual(verify["missed"], [
                    {"step": 2, "tab": "t1", "version": 4, "change": index}
                    for index in range(min(count, 20))
                ])
                self.assertEqual(gonogo.row("desk", arm, arm, arm, verify, False)["verdict"]["c2"], "fail")

    def test_verifier_rejects_malformed_lines(self):
        valid = '{"tab":"t1","version":1,"missed":[],"extra":[],"shadow_gaps":0}'
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            for line, message in (
                ("{", "Expecting property name"),
                (valid.replace(',"extra":[]', ""), "missing key 'extra'"),
                (valid.replace('"version":1', '"version":true'), "invalid value for 'version'"),
            ):
                with self.subTest(line=line):
                    path.write_text(valid + "\n" + line + "\n", encoding="utf-8")
                    with self.assertRaisesRegex(ValueError, f"verify.jsonl:2:.*{message}"):
                        gonogo.read_mirror_verify(path, 2)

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
