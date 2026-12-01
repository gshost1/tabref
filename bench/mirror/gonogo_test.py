"""Unit tests for the clean-view and gate contracts."""
from contextlib import nullcontext
import importlib.util
import sys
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

    def test_daemon_status_requires_requested_engine_and_running_daemon(self):
        with patch.object(gonogo, "command", return_value=('{"data":{"running":true,"pid":9}}', "", 1, 0)):
            self.assertEqual(gonogo.daemon_status("bin", {}, "legacy", "arm"), ("unreported", 9))
            with self.assertRaisesRegex(ValueError, "mirror engine not available on this binary"):
                gonogo.daemon_status("bin", {}, "mirror", "arm")
        with patch.object(gonogo, "command", return_value=('{"data":{"running":false}}', "", 1, 0)):
            with self.assertRaisesRegex(ValueError, "expected a running tabref daemon"):
                gonogo.daemon_status("bin", {}, "legacy", "arm")
            with self.assertRaisesRegex(ValueError, "expected a running tabref daemon"):
                gonogo.daemon_status("bin", {}, "mirror", "arm")


if __name__ == "__main__":
    unittest.main()
