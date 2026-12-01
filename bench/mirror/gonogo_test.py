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


def verb_args(args):
    """The command without the candidate arms' leading `--format 0.3`."""
    args = tuple(args)
    return args[2:] if args[:2] == gonogo.FORMAT_ARGS["0.3"] else args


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
        # (a) is gated after open; with no after-open timing the gate is not measured, whatever the script point says.
        self.assertEqual(result["verdict"], {"a_changed": "not measured", "a_changed_after_script": "pass", "b": "pass",
                                             "b_look_after_every_action": "pass", "c1": "pass", "c2": "not measured",
                                             "engine": "pass"})
        self.assertEqual(result["a_gate_point"], "after_open")
        opened = {"a_changed": {"ratio": 4.99}, "a_unchanged": {"ratio": 1}}
        result = gonogo.row("desk", legacy, mirror, baseline, None, False, timings, open_timings=opened)
        self.assertEqual((result["verdict"]["a_changed"], result["verdict"]["a_changed_after_script"]), ("fail", "pass"))
        self.assertEqual(result["after_open"], opened)
        opened["a_changed"]["ratio"] = 5
        timings["a_changed"]["ratio"] = 4.99
        result = gonogo.row("desk", legacy, mirror, baseline, None, False, timings, open_timings=opened)
        self.assertEqual((result["verdict"]["a_changed"], result["verdict"]["a_changed_after_script"]), ("pass", "fail"))
        mirror.tokens = 10.25
        result = gonogo.row("desk", legacy, mirror, baseline, None, False, timings)
        self.assertEqual(result["verdict"], {"a_changed": "not measured", "a_changed_after_script": "fail", "b": "fail",
                                             "b_look_after_every_action": "fail", "c1": "pass", "c2": "not measured",
                                             "engine": "pass"})
        mirror.designed_tokens = 7
        result = gonogo.row("desk", legacy, mirror, baseline, None, False, timings)
        self.assertEqual((result["verdict"]["b"], result["verdict"]["b_look_after_every_action"]), ("pass", "fail"))
        self.assertEqual(result["tokens"], {
            "as_designed": {"legacy": 12, "mirror": 7, "v0.2.1": 10},
            "look_after_every_action": {"legacy": 12, "mirror": 10.25, "v0.2.1": 10},
        })
        baseline.designed_tokens = 6
        self.assertEqual(gonogo.row("desk", legacy, mirror, baseline, None, False, timings)["verdict"]["b"], "fail")

    def test_sample_stats(self):
        samples = list(range(1, 16))
        self.assertEqual(gonogo.sample_stats(samples), {"median_ms": 8, "iqr_ms": 7, "samples_ms": samples})

    def test_changed_samples_report_stale_view_by_timed_index(self):
        mutations = {"legacy": 0, "mirror": 0}

        def command(_binary, args, arm):
            self.assertEqual(tuple(args[:2]), gonogo.FORMAT_ARGS["0.3"], args)
            args = verb_args(args)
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
        mutations.update(legacy=0, mirror=0)
        with patch.object(gonogo, "command", side_effect=command):
            _, opened = gonogo.measure_views("bin", "legacy", "mirror", "after_open")
        self.assertEqual([miss["step"] for miss in opened], ["after_open a_changed sample 2"])
        arm = gonogo.Arm({"initial snap": "Same"}, 10)
        row = gonogo.row("desk", arm, arm, arm, None, False, timings, misses)
        self.assertEqual(row["verdict"]["c1"], "fail")
        self.assertEqual(row["misses"], misses)

    def test_after_open_warmup_sees_run_before_any_mutation_and_are_not_timed(self):
        calls = []

        def command(_binary, args, arm):
            calls.append((arm, verb_args(args)[0]))
            # The warmup sees take a sentinel time that must not reach any sample list.
            return "[e1 button] Same", "", 999 if len(calls) <= 2 * gonogo.OPEN_SEE_WARMUPS else 1, 0

        with patch.object(gonogo, "command", side_effect=command):
            timings, _ = gonogo.measure_views("bin", "legacy", "mirror", "after_open", see_warmups=gonogo.OPEN_SEE_WARMUPS)
        warmups = 2 * gonogo.OPEN_SEE_WARMUPS
        self.assertEqual(calls[:warmups], [("legacy", "see"), ("mirror", "see"), ("mirror", "see"), ("legacy", "see"),
                                           ("legacy", "see"), ("mirror", "see")])
        per_mode = 2 * (gonogo.WARMUPS + gonogo.SAMPLES)
        self.assertEqual(len(calls), warmups + per_mode + 2 * per_mode)  # a_unchanged: see; a_changed: js + see
        self.assertEqual(len(timings["a_changed"]["legacy"]["samples_ms"]), gonogo.SAMPLES)
        self.assertNotIn(999, [value for mode in ("a_unchanged", "a_changed") for name in ("legacy", "mirror")
                               for value in timings[mode][name]["samples_ms"]])
        calls.clear()
        with patch.object(gonogo, "command", side_effect=command):
            gonogo.measure_views("bin", "legacy", "mirror")
        self.assertEqual(len(calls), 3 * 2 * (gonogo.WARMUPS + gonogo.SAMPLES))

    def test_settle_tokens_excluded_from_script_tokens(self):
        for baseline in (False, True):
            with (
                patch.object(gonogo.HTTP, "open"),
                patch.object(gonogo, "browser", return_value=nullcontext({})),
                patch.object(gonogo, "daemon_status", return_value=("legacy", 9)),
                patch.object(gonogo, "command", return_value=(
                    "1234 Public reply Update sent. Status: Solved. Ticket status confirmation", "5678", 1, 0,
                )),
                gonogo.run_arm("bin", Path("/"), "http://127.0.0.1", "desk", "mirror", "legacy",
                               baseline=baseline) as (arm, _),
            ):
                per_call = len("1234 Public reply Update sent. Status: Solved. Ticket status confirmation5678") / 4
                self.assertEqual(arm.tokens, 14 * per_call)
                self.assertEqual(arm.settle_tokens, 4 * per_call)
                if baseline:
                    self.assertEqual((arm.tokens_as_designed, arm.designed_skips), (arm.tokens, ()))
                else:
                    # desk: the views after its four `do` steps are carried by the 0.3 action replies.
                    self.assertEqual(arm.tokens_as_designed, 10 * per_call)
                    self.assertEqual([label.split(":")[0] for label in arm.designed_skips], ["2", "3", "4", "6"])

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
                self.assertEqual(env["TABREF_CALLER"], gonogo.CALLER)

    def test_candidate_arms_keep_one_caller_and_the_baseline_none(self):
        with (
            tempfile.TemporaryDirectory() as directory,
            patch.dict(os.environ, {"TABREF_CALLER": "inherited"}),
            patch.object(gonogo, "command", return_value=('{"data":{"running":false}}', "", 1, 0)),
        ):
            root = Path(directory)
            with gonogo.browser("bin", root / "mirror", "mirror", None, False) as env:
                self.assertEqual(env["TABREF_CALLER"], "gonogo-agent")
            with gonogo.browser("bin", root / "v0.2.1", "legacy", None, True) as env:
                self.assertNotIn("TABREF_CALLER", env)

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
                                      "missed_total": 0, "missed": [],
                                      "extra_total": 0, "shadow_gaps_total": 6, "unchecked_total": 0})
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
            self.assertIn("fail (incomplete: no verifier line for missing action) | 0 | 0 | 6 | 0 |", report)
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

    def test_verifier_unchecked_is_summed_and_never_missed(self):
        base = {"tab": "t1", "version": 1, "missed": [], "extra": [], "shadow_gaps": 1}
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            lines = [dict(base, unchecked=3), dict(base, version=2), dict(base, version=3, unchecked=4)]
            path.write_text("".join(json.dumps(line) + "\n" for line in lines), encoding="utf-8")
            verify = gonogo.read_mirror_verify(path, engine="mirror")
            self.assertEqual((verify["unchecked_total"], verify["missed_total"], verify["shadow_gaps_total"]),
                             (7, 0, 3))
            arm = gonogo.Arm({}, 0)
            self.assertEqual(gonogo.row("desk", arm, arm, arm, verify, False)["verdict"]["c2"], "pass")
            path.write_text(json.dumps(base) + "\n", encoding="utf-8")
            self.assertEqual(gonogo.read_mirror_verify(path, engine="mirror")["unchecked_total"], 0)
            for bad in (-1, True, 1.5, "2"):
                with self.subTest(unchecked=bad):
                    path.write_text(json.dumps(dict(base, unchecked=bad)) + "\n", encoding="utf-8")
                    with self.assertRaisesRegex(ValueError, "verify.jsonl:1:.*invalid value for 'unchecked'"):
                        gonogo.read_mirror_verify(path, engine="mirror")

    def test_report_shows_unchecked_next_to_shadow_gaps(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            record = {"tab": "t1", "version": 1, "missed": [], "extra": [], "shadow_gaps": 2, "unchecked": 5}
            path.write_text(json.dumps(record) + "\n", encoding="utf-8")
            verify = gonogo.read_mirror_verify(path, engine="mirror")
            arm = gonogo.Arm({}, 0)
            row = gonogo.row("desk", arm, arm, arm, verify, False)
            result_path = Path(directory) / "result.json"
            result_path.write_text(json.dumps({"rows": [row], "spawn_floor_ms": None}), encoding="utf-8")
            report = subprocess.check_output(
                [sys.executable, "-I", str(gonogo.BENCH / "report.py"), "mirror", str(result_path)], text=True,
            )
            self.assertIn("Verify shadow gaps | Verify unchecked |", report)
            self.assertIn("| pass | 0 | 0 | 2 | 5 |", report)

    def test_report_shows_both_token_readings(self):
        legacy = gonogo.Arm({}, 12, designed_tokens=9)
        mirror = gonogo.Arm({}, 11, designed_tokens=5)
        baseline = gonogo.Arm({}, 10, format="0.2")
        rows = [gonogo.row("desk", legacy, mirror, baseline, None, False)]
        old = {**rows[0], "tokens_v0_2_1": 10, "tokens_legacy": 12, "tokens_mirror": 11,
               "verdict": {"a_changed": "not measured", "b": "fail", "c1": "pass", "c2": "not measured"}}
        for key in ("tokens", "as_designed_skipped_views", "as_designed_mirror_run"):
            del old[key]
        # #200's rows gated (a) after the script and reported after open.
        script_gated = {**rows[0], "verdict": {**rows[0]["verdict"], "a_changed": "pass", "a_changed_after_open": "fail"}}
        del script_gated["verdict"]["a_changed_after_script"]
        with tempfile.TemporaryDirectory() as directory:
            for row, cells in ((script_gated, "| 0 | after script pass (gated); after open fail (not gated) | pass |"),
                               (rows[0], "| — | — | 10.00 / 9.00 / 5.00 (mirror inferred) | 10.00 / 12.00 / 11.00 (fail) | 0 | after open not measured; after script not measured (not gated) | pass |"),
                               (old, "| — | — | — | 10.00 / 12.00 / 11.00 (fail) | 0 | after script not measured (gated) | — (old run) |")):
                result_path = Path(directory) / "result.json"
                result_path.write_text(json.dumps({"rows": [row], "spawn_floor_ms": None}), encoding="utf-8")
                report = subprocess.check_output(
                    [sys.executable, "-I", str(gonogo.BENCH / "report.py"), "mirror", str(result_path)], text=True,
                )
                self.assertIn("| Tokens as designed v0.2.1 / legacy / mirror | Tokens look after every action", report)
                self.assertIn(cells, report)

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

    def test_verifier_attribution_names_the_incomplete_scripted_step(self):
        action = gonogo.action('click "Submit"')
        click = action[0]
        wait = gonogo.wait_text("Ready")
        scripted_js = gonogo.js("move()", None, wait)
        steps = (scripted_js, action)
        js_label = f"1: {shlex.join(scripted_js[0])}"
        click_label = f"2: {shlex.join(click)}"
        for skipped, missing, js_writes in (
            (click, click_label, False),
            (gonogo.wait_text(gonogo.OPEN_READY["ops/shipments"]), "open-ready wait", False),
            (wait, f"{js_label} wait 1", True),
            (None, None, False),
            (None, None, True),
        ):
            with self.subTest(missing=missing, js_writes=js_writes), tempfile.TemporaryDirectory() as directory:
                path = Path(directory) / "verify.jsonl"
                env = {"TABREF_MIRROR_VERIFY": str(path)}

                def command(_binary, args, arm_env):
                    args = verb_args(args)
                    writes = args[0] in ("open", "do", "see") or (js_writes and args == scripted_js[0])
                    if arm_env is env and writes and args != skipped:
                        record = {"tab": "t1", "version": 1, "missed": [], "extra": [], "shadow_gaps": 0}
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
                    as (arm, _),
                ):
                    verify = gonogo.read_mirror_verify(path, engine=arm.engine, steps=arm.verify_steps)
                self.assertEqual(arm.engine_problems, [])
                if missing is None:
                    self.assertNotIn("reason", verify)
                    self.assertEqual(gonogo.row("ops/shipments", arm, arm, arm, verify, False)["verdict"]["c2"], "pass")
                else:
                    self.assertEqual((verify["reason"], verify["missing_step"]), ("incomplete", missing))
                self.assertEqual(verify["per_step"], [
                    {"label": label, "lines": count} for label, count in (
                        ("open", 1), ("open-ready wait", int(missing != "open-ready wait")),
                        ("initial snap", int(skipped != ("see",))), (js_label, int(js_writes)),
                        (f"{js_label} wait 1", int(skipped != wait)), (f"{js_label} view", int(skipped != ("see",))),
                        (click_label, int(skipped != click)), (f"{click_label} view", int(skipped != ("see",))),
                    )
                ])
                self.assertEqual(arm.script_lines, sum(step["lines"] for step in verify["per_step"]))
                self.assertEqual(verify["lines"], arm.script_lines)

    def test_a_mirror_look_without_a_verifier_line_is_an_engine_problem(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            env = {"TABREF_MIRROR_VERIFY": str(path)}

            def command(_binary, args, arm_env):
                if verb_args(args)[0] in ("open", "do"):
                    with path.open("a", encoding="utf-8") as stream:
                        stream.write(json.dumps({"tab": "t1", "version": 1, "missed": [], "extra": [],
                                                 "shadow_gaps": 0}) + "\n")
                return "", "", 1, 0

            with (
                patch.dict(gonogo.PAGES, {"ops/shipments": ("/fixture", (gonogo.action('click "Submit"'),))}),
                patch.object(gonogo.HTTP, "open"),
                patch.object(gonogo, "browser", return_value=nullcontext(env)),
                patch.object(gonogo, "daemon_status", return_value=("mirror", 9)),
                patch.object(gonogo, "command", side_effect=command),
                gonogo.run_arm("bin", Path(directory), "http://127.0.0.1", "ops/shipments", "mirror", "mirror")
                as (arm, _),
            ):
                self.assertEqual([problem.split(" wrote")[0] for problem in arm.engine_problems], [
                    "ops/shipments mirror: initial snap",
                    """ops/shipments mirror: 1: do 'click "Submit"' view""",
                ])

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

    def test_candidate_arms_run_format_0_3_and_the_baseline_0_2(self):
        for baseline, prefix in ((False, ["--format", "0.3"]), (True, [])):
            calls = []

            def record(binary, args, env=None, check=True):
                calls.append(list(args))
                return "140 shipments Page 2 0 shipments gonogo-nodes 3 2 0", "", 1, 0

            with (
                tempfile.TemporaryDirectory() as directory,
                patch.object(gonogo.HTTP, "open"),
                patch.object(gonogo, "browser", return_value=nullcontext({})),
                patch.object(gonogo, "daemon_status", return_value=("legacy", 9)),
                patch.object(gonogo, "command", side_effect=record),
            ):
                name = "v0.2.1" if baseline else "legacy"
                with gonogo.run_arm("bin", Path(directory), "http://o", "ops/shipments", name, "legacy",
                                    baseline=baseline, count_nodes=True) as (arm, _):
                    self.assertEqual(arm.format, "0.2" if baseline else "0.3")
                    self.assertEqual(arm.nodes, {"after_open": {"nodes": 3, "elements": 2, "frames": 0}})
            self.assertTrue(calls)
            for args in calls:
                self.assertEqual(args[:len(prefix)], prefix, args)
                self.assertNotIn("--format", args[len(prefix):], args)

    def test_report_names_each_arms_engine_and_format(self):
        legacy = gonogo.Arm({}, 1, "legacy", format="0.3", nodes={"after_open": {"nodes": 9, "elements": 4, "frames": 1}})
        mirror = gonogo.Arm({}, 1, "mirror", format="0.3")
        old = gonogo.Arm({}, 1, "unreported", format="0.2")
        result = gonogo.row("cms", legacy, mirror, old, None, False)
        self.assertEqual(result["arms"], {
            "legacy": {"engine": "legacy", "format": "0.3"},
            "mirror": {"engine": "mirror", "format": "0.3"},
            "v0.2.1": {"engine": "unreported", "format": "0.2"},
        })
        self.assertEqual(result["nodes"], {"after_open": {"nodes": 9, "elements": 4, "frames": 1}})
        self.assertEqual(gonogo.arms_line(result),
                         "legacy legacy engine in 0.3, mirror mirror engine in 0.3, v0.2.1 unreported engine in 0.2")
        self.assertEqual(gonogo.nodes_line(result["nodes"]["after_open"]), "9 nodes, 4 elements, 1 same-origin frames")

    def test_page_nodes_reads_one_count_in_the_arms_format(self):
        with patch.object(gonogo, "command", return_value=('"gonogo-nodes 120 45 2"\n', "", 1, 0)) as call:
            self.assertEqual(gonogo.page_nodes("bin", {}, "0.3"), {"nodes": 120, "elements": 45, "frames": 2})
            self.assertEqual(call.call_args.args[1][:3], ("--format", "0.3", "js"))
        for out in ("undefined\n", "gonogo-nodes 1 2 3\ngonogo-nodes 1 2 3\n", "gonogo-nodes 1 x 3\n"):
            with (
                patch.object(gonogo, "command", return_value=(out, "", 1, 0)),
                self.assertRaisesRegex(ValueError, "page node count"),
            ):
                gonogo.page_nodes("bin", {}, "0.3")

    def test_engine_problems_name_an_arm_that_fell_back(self):
        look = gonogo.VerifyStep("initial snap", 0, 1, True, True)
        silent_look = gonogo.VerifyStep("1: view", 1, 1, True, True)
        silent_js = gonogo.VerifyStep("1: js", 1, 1, False, False)
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "verify.jsonl"
            self.assertEqual(gonogo.engine_problems("p legacy", "legacy", path), [])
            self.assertEqual(gonogo.engine_problems("p any", "mirror", None, (silent_look,)), [])
            self.assertEqual(gonogo.engine_problems("p mirror", "mirror", path, (look, silent_look)), [
                "p mirror: 1: view wrote no mirror verifier line; the command did not run through MirrorEngine",
            ])
            path.write_text("{}\n" * 40)
            self.assertEqual(gonogo.engine_problems("p legacy", "legacy", path),
                             ["p legacy: requested legacy but MirrorEngine wrote 40 verifier lines"])
            self.assertEqual(gonogo.engine_problems("p mirror", "mirror", path, (look, silent_js)), [])

    def test_timed_arm_views_must_match_the_verified_arm(self):
        verified = gonogo.Arm({"open": "a", "initial snap": "b", "1: view": "c", "2: view": "d"}, 1, "mirror")
        for views in (dict(verified.views), {"open": "a", "initial snap": "b", "2: view": "d"}):
            self.assertEqual(gonogo.timed_arm_problems("t", gonogo.Arm(views, 1, "mirror"), verified), [])
        for views, first in (({"open": "a", "initial snap": "b", "1: view": "legacy"}, "1: view"),
                             ({"open": "a", "initial snap": "b", "3: view": "e"}, "3: view"),
                             ({"open": "a"}, "the step list")):
            problems = gonogo.timed_arm_problems("t", gonogo.Arm(views, 1, "mirror"), verified)
            self.assertEqual(len(problems), 1)
            self.assertIn(f"(first at {first})", problems[0])

    def test_a_0_3_agent_looks_only_where_the_reply_cannot_carry_what_it_reads(self):
        do, js = ("do", 'click "Submit"'), ("js", "go()")
        self.assertFalse(gonogo.needs_look(do, "ok click\n+ Saved.", "Saved.", (), 0))
        self.assertFalse(gonogo.needs_look(do, "ok click", None, (), 0))
        self.assertFalse(gonogo.needs_look(do, "ok click", "Saved.", (gonogo.wait_text("Saved."),), 0))
        self.assertTrue(gonogo.needs_look(do, "ok click", "Saved.", (), 0))
        self.assertTrue(gonogo.needs_look(do, "ok click", "Saved.", (gonogo.wait_composer("Saved."),), 0))
        self.assertTrue(gonogo.needs_look(do, "ok click\n+ Saved.", "Saved.", (), 1))
        self.assertTrue(gonogo.needs_look(js, "true", None, (), 0))
        for reply in ('~ "140 shipments" -> "31 shipments"', "140 shipments", "Page 20", '  ~ "0 shipments" -> "3 shipments"'):
            self.assertTrue(gonogo.needs_look(do, reply, "0 shipments" if "ship" in reply else "Page 2", (), 0), reply)
        for reply in ('~ "140 shipments" -> "0 shipments"', "page\n  0 shipments\n", "Page 2 of 7", "+ Saved."):
            expect = {"P": "Page 2", "+": "Saved."}.get(reply[0], "0 shipments")
            self.assertFalse(gonogo.needs_look(do, reply, expect, (), 0), reply)

    def test_a_run_without_its_script_stops_at_the_initial_look(self):
        calls = []

        def command(_binary, args, env=None, check=True):
            calls.append(verb_args(args)[0])
            return "ok", "", 1, 0

        with (
            tempfile.TemporaryDirectory() as directory,
            patch.object(gonogo.HTTP, "open"),
            patch.object(gonogo, "browser", return_value=nullcontext({})),
            patch.object(gonogo, "daemon_status", return_value=("mirror", 9)),
            patch.object(gonogo, "command", side_effect=command),
            gonogo.run_arm("bin", Path(directory), "http://o", "desk", "mirror-open", "mirror", script=False)
            as (arm, _),
        ):
            self.assertEqual(list(arm.views), ["open", "initial snap"])
        self.assertEqual(calls, ["open", "do", "see"])

    def test_an_as_designed_run_skips_only_the_looks_it_does_not_need(self):
        steps = (
            gonogo.action('click "Carried"', "Carried"),
            gonogo.action('click "Missing"', "Missing"),
            gonogo.action('click "Late"', None, pause=0.001),
            gonogo.js("go()", None),
        )
        for as_designed in (False, True):
            calls = []

            def command(_binary, args, env=None, check=True):
                args = verb_args(args)
                calls.append(args)
                return ("ok Carried" if args == ("do", 'click "Carried"') else "ok"), "", 1, 0

            with (
                tempfile.TemporaryDirectory() as directory,
                patch.dict(gonogo.PAGES, {"ops/shipments": ("/fixture", steps)}),
                patch.object(gonogo.HTTP, "open"),
                patch.object(gonogo, "browser", return_value=nullcontext({})),
                patch.object(gonogo, "daemon_status", return_value=("mirror", 9)),
                patch.object(gonogo, "command", side_effect=command),
                gonogo.run_arm("bin", Path(directory), "http://o", "ops/shipments", "mirror-timed", "mirror",
                               as_designed=as_designed) as (arm, _),
            ):
                pass
            self.assertEqual(arm.designed_skips, ("""1: do 'click "Carried"' view""",))
            looks = sum(args == ("see",) for args in calls)
            self.assertEqual(looks, 4 if as_designed else 5)
            self.assertEqual("""1: do 'click "Carried"'""" in arm.views, not as_designed)
            self.assertIn("""2: do 'click "Missing"'""", arm.views)
            self.assertEqual(arm.tokens_as_designed, arm.tokens - (0 if as_designed else len("ok") / 4))

    def test_engine_problems_fail_the_row_and_keep_its_data(self):
        legacy = gonogo.Arm({}, 1, "legacy", engine_problems=["p legacy: requested legacy but MirrorEngine wrote 2"])
        mirror = gonogo.Arm({}, 1, "mirror")
        result = gonogo.row("cms", legacy, mirror, mirror, None, False)
        self.assertEqual(result["verdict"]["engine"], "fail")
        self.assertEqual(result["engine_check"], legacy.engine_problems)
        self.assertEqual(result["tokens"]["look_after_every_action"]["legacy"], 1)
        timed = gonogo.Arm({}, 1, "mirror", engine_problems=["t"])
        result = gonogo.row("cms", mirror, mirror, mirror, None, False, timed=timed)
        self.assertEqual((result["verdict"]["engine"], result["engine_check"]), ("fail", ["t"]))
        self.assertEqual(result["arms"]["mirror_timed"], {"engine": "mirror", "format": "0.3"})
        self.assertEqual(gonogo.row("cms", mirror, mirror, mirror, None, False)["verdict"]["engine"], "pass")
        opened = (gonogo.Arm({}, 1, "legacy"), gonogo.Arm({}, 1, "mirror", engine_problems=["o"]))
        result = gonogo.row("cms", mirror, mirror, mirror, None, False, open_arms=opened)
        self.assertEqual((result["verdict"]["engine"], result["engine_check"]), ("fail", ["o"]))
        self.assertEqual((result["arms"]["legacy_open"]["engine"], result["arms"]["mirror_open"]["engine"]),
                         ("legacy", "mirror"))


if __name__ == "__main__":
    unittest.main()
