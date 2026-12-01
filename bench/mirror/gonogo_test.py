"""Unit tests for the clean-view and gate contracts."""
import importlib.util
import sys
import unittest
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
        legacy = gonogo.Arm({"open": "Same"}, 10, 12, None)
        mirror = gonogo.Arm({"open": "Same"}, 2, 10, None)
        baseline = gonogo.Arm({}, None, 10, None)
        result = gonogo.row("desk", legacy, mirror, baseline, None, False)
        self.assertEqual(result["verdict"], {"a": "pass", "b": "pass", "c1": "pass", "c2": "not measured"})
        mirror.median_ms = 2.01
        mirror.tokens = 10.25
        result = gonogo.row("desk", legacy, mirror, baseline, None, False)
        self.assertEqual(result["verdict"], {"a": "fail", "b": "fail", "c1": "pass", "c2": "not measured"})


if __name__ == "__main__":
    unittest.main()
