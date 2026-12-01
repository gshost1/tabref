"""Unit tests for the clean-view and gate contracts."""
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
        legacy = gonogo.Arm({"open": "Same"}, 12, None)
        mirror = gonogo.Arm({"open": "Same"}, 10, None)
        baseline = gonogo.Arm({}, 10, None)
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


if __name__ == "__main__":
    unittest.main()
