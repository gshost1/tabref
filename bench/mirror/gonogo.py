#!/usr/bin/env python3
"""Model-free mirror go/no-go on local fixtures.

Usage: python3 -I bench/mirror/gonogo.py [--bin PATH] [--baseline-bin PATH]
                                       [--mirror-engine legacy|mirror] [--smoke]

The legacy (timing baseline) and mirror (candidate) arms run the --bin binary with --format 0.3, since
0.2 commands always use LegacyEngine; the v0.2.1 arm (token baseline) runs its own 0.2 format.
"""
import argparse
import contextlib
import datetime
import difflib
import hashlib
import importlib.util
import json
import os
import re
import shlex
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from dataclasses import dataclass, field
from http.server import ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
BENCH = HERE.parent
REPO = BENCH.parent
SEED = 610007
WARMUPS = 3
# The after-open pair is timed right after its browsers launch: plain `see` calls per arm before any warmup sample.
OPEN_SEE_WARMUPS = 3
SAMPLES = 15
TAG_COMMIT = "3cb74a64fa9fcbd494cec3ce940738938fa08634"
# Format 0.2 commands always run LegacyEngine; the candidate binary's arms use 0.3 so TABREF_ENGINE takes effect.
FORMAT_ARGS = {"0.2": (), "0.3": ("--format", "0.3")}
CALLER = "gonogo-agent"
HTTP = urllib.request.build_opener(urllib.request.ProxyHandler({}))
MUTATE = """(() => {
  let marker = document.getElementById('gonogo-sample');
  if (!marker) {
    marker = document.createElement('p');
    marker.id = 'gonogo-sample';
    (document.querySelector('main') || document.body).prepend(marker);
  }
  marker.textContent = marker.textContent === 'Sample A' ? 'Sample B' : 'Sample A';
  return marker.textContent;
})()"""


def action(step, expect=None, *waits, pause=0):
    return ("do", step), expect, waits, pause


def js(expression, expect=None, *waits):
    return ("js", expression), expect, waits, 0


def wait_text(text):
    return ("do", f"wait text {json.dumps(text)}")


def wait_composer(text):
    return ("js", """(async () => {
      const until = performance.now() + 5000;
      while (performance.now() < until) {
        const body = document.querySelector('iframe[title="Reply composer"]')?.contentDocument?.body;
        if (body?.innerText.includes(%s)) return true;
        await new Promise(resolve => setTimeout(resolve, 25));
      }
      throw new Error('Composer did not settle');
    })()""" % json.dumps(text))


PAGE_NODES = """(() => {
  const count = { nodes: 0, elements: 0, frames: 0 };
  const visit = node => {
    count.nodes++;
    if (node.nodeType === Node.ELEMENT_NODE) {
      count.elements++;
      if (node.shadowRoot) visit(node.shadowRoot);
      if (node.localName === 'iframe' || node.localName === 'frame') {
        let inner = null;
        try { inner = node.contentDocument; } catch (_) {}
        if (inner) { count.frames++; visit(inner); }
      }
    }
    for (let child = node.firstChild; child; child = child.nextSibling) visit(child);
  };
  visit(document);
  return ['gonogo-nodes', count.nodes, count.elements, count.frames].join(' ');
})()"""
STATUS_DIALOG = (
    "(() => { const dialog = document.createElement('dialog');"
    " dialog.innerHTML = '<h2>Ticket status confirmation</h2>"
    "<form method=dialog><button>Dismiss status dialog</button></form>';"
    " document.body.append(dialog); dialog.showModal(); return true; })()"
)
PAGES = {
    "ops/shipments": ("/ops/shipments", (
        action('select "Status" "In transit"'),
        action('click "Weight"'),
        action('click "Next"', "Page 2"),
        action('fill "Filter shipments" "delivered"', "0 shipments"),
    )),
    "desk": ("/desk/", (
        js("document.querySelector('main table a').click()", "Public reply",
           wait_text("Respond"), wait_composer("Public reply")),
        action('fill "Message" "Please review the mirror gate."'),
        action('select "Status" "Solved"'),
        action('click "Submit"', "Update sent. Status: Solved.", wait_composer("Update sent. Status: Solved.")),
        js(STATUS_DIALOG, "Ticket status confirmation"),
        action('click "Dismiss status dialog"'),
    )),
    "cms": ("/cms/", (
        js("document.querySelector('main table a').click()", "Save post", wait_text("Save post")),
        action('fill "Title" "Mirror gate post"'),
        action('fill "Slug" "mirror-gate-post"'),
        action('click "Save post"', "Post saved.", wait_text("Post saved.")),
    )),
    "ticker": ("/__mirror_ticker", (
        action('click "Start ticker"\nwait text "Ticker tick 3"', "Ticker tick 3"),
        action('click "Start long poll"', "Poll pending"),
        action('click "Schedule late change"', "Late change applied", pause=1),
        action('click "Release long poll"\nwait text "Poll completed"', "Poll completed"),
    )),
}
OPEN_READY = {"ops/shipments": "140 shipments", "desk": "64 tickets", "cms": "18 posts", "ticker": "Ticker idle"}


@contextlib.contextmanager
def web_server():
    spec = importlib.util.spec_from_file_location("mirror_dev_server", BENCH / "dev/web/server.py")
    dev = importlib.util.module_from_spec(spec)
    old_path = sys.path[:]
    old_bytecode = sys.dont_write_bytecode
    try:
        sys.dont_write_bytecode = True
        spec.loader.exec_module(dev)
    finally:
        sys.dont_write_bytecode = old_bytecode
        sys.path[:] = old_path
    poll_released = threading.Event()

    class Handler(dev.Handler):
        def do_GET(self):
            if self.path == "/__mirror_ticker":
                poll_released.clear()
                return self.send(200, (HERE / "ticker.html").read_bytes())
            if self.path == "/__mirror_poll":
                poll_released.wait()
                try:
                    self.send(200, "released", "text/plain")
                except (BrokenPipeError, ConnectionResetError):
                    pass
                return
            if self.path == "/__mirror_release":
                poll_released.set()
                return self.send(200, "released", "text/plain")
            return super().do_GET()

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        worker = threading.Thread(target=server.serve_forever)
        worker.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}"
        finally:
            poll_released.set()
            server.shutdown()
            worker.join()


def executable(path, label):
    path = Path(path).expanduser().resolve()
    if not path.is_file() or not os.access(path, os.X_OK):
        raise ValueError(f"{label} binary not found or not executable: {path}")
    return path


def baseline_binary(path):
    if path is not None:
        return executable(path, "v0.2.1 baseline")
    commit = subprocess.check_output(
        ["git", "rev-parse", "--verify", "v0.2.1^{commit}"], cwd=REPO, text=True
    ).strip()
    if commit != TAG_COMMIT:
        raise ValueError(f"v0.2.1 must point to {TAG_COMMIT}, found {commit}")
    worktree = REPO / "target/golden-v0.2.1"
    if not (worktree / ".git").exists():
        worktree.parent.mkdir(exist_ok=True)
        subprocess.run(["git", "worktree", "add", "--detach", worktree, commit], cwd=REPO, check=True)
    if (
        subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=worktree, text=True).strip() != commit
        or subprocess.check_output(["git", "status", "--porcelain", "--untracked-files=all"], cwd=worktree)
    ):
        raise ValueError(f"{worktree} must be an unmodified v0.2.1 worktree")
    target = worktree / "target"
    subprocess.run(["cargo", "build", "--locked", "-p", "tabref", "--target-dir", target], cwd=worktree, check=True)
    return executable(target / "debug/tabref", "v0.2.1 baseline")


def binary_sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def command(binary, args, env=None, check=True):
    started = time.perf_counter_ns()
    with subprocess.Popen(
        [binary, *args], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        start_new_session=True,
    ) as child:
        try:
            out, err = child.communicate(timeout=40)
        except KeyboardInterrupt:
            try:
                child.communicate(timeout=40)
            except subprocess.TimeoutExpired:
                child.kill()
                child.communicate()
            raise
        except subprocess.TimeoutExpired:
            child.kill()
            child.communicate()
            raise
    elapsed = (time.perf_counter_ns() - started) / 1_000_000
    out, err = out.decode("utf-8"), err.decode("utf-8")
    if check and child.returncode:
        raise ValueError(f"tabref {shlex.join(args)} (exit {child.returncode})\n{out}{err}")
    return out, err, elapsed, child.returncode


@contextlib.contextmanager
def browser(binary, temp, engine, record, baseline, *, verify=False):
    env = os.environ.copy()
    for name in ("TABREF_CDP", "TABREF_NO_DAEMON", "TABREF_REFS", "TABREF_MIRROR_VERIFY", "TABREF_ENGINE_RECORD",
                 "TABREF_DAEMON", "TABREF_DAEMON_CDP", "TABREF_DAEMON_IDLE_MS", "TABREF_CALLER"):
        env.pop(name, None)
    temp.mkdir()
    env.update(HOME=str(temp), TABREF_HOME=str(temp / "state"), TMPDIR=str(temp.parent),
               XDG_CONFIG_HOME=str(temp / "config"), XDG_CACHE_HOME=str(temp / "cache"),
               XDG_RUNTIME_DIR=str(temp.parent / "rt"), TABREF_ENGINE=engine)
    env["TABREF_CHROME_ARGS"] = (
        env.get("TABREF_CHROME_ARGS", "")
        + " --disable-background-networking --proxy-server=http://127.0.0.1:9"
    )
    if record is not None:
        record.mkdir()
        env["TABREF_ENGINE_RECORD"] = str(record)
    if verify:
        env["TABREF_MIRROR_VERIFY"] = str(temp / "verify.jsonl")
    if not baseline:
        # command() starts each call in a new session, and 0.3 keys a caller's view on the session unless
        # TABREF_CALLER is set: without it every 0.3 reply is a first look with a full view (contract §157).
        env["TABREF_CALLER"] = CALLER
    try:
        yield env
    finally:
        original = sys.exc_info()[1]
        previous = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
        try:
            failures = []
            quit_browser = ["close", "--browser"] if baseline else ["tabs", "--quit"]
            for args in (quit_browser, ["daemon", "stop"]):
                try:
                    out, err, _, code = command(binary, args, env, check=False)
                    if code:
                        if args != quit_browser or "(no_launched_browser)" not in err:
                            failures.append(f"tabref {shlex.join(args)} (exit {code})\n{out}{err}")
                except (OSError, subprocess.SubprocessError) as error:
                    failures.append(f"tabref {shlex.join(args)}: {error}")
            try:
                status, _, _, _ = command(binary, ("--json", "daemon", "status"), env)
                if json.loads(status).get("data", {}).get("running") is not False:
                    failures.append(f"daemon still running: {status}")
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                failures.append(str(error))
            if failures:
                message = "cleanup failed:\n" + "\n".join(failures)
                if original is not None:
                    print(message, file=sys.stderr)
                else:
                    raise ValueError(message)
        finally:
            for sig, handler in previous.items():
                signal.signal(sig, handler)


def normalize(view):
    view = re.sub(r" · refs eN = @s[A-Za-z0-9_-]{2,63}:eN$", "", view, flags=re.M)
    view = re.sub(r"\[(@s[A-Za-z0-9_-]{2,63}:)?e\d+ ", "[", view)
    view = re.sub(r"@s[A-Za-z0-9_-]{2,63}:(e\d+\b)?", "REF", view)
    view = re.sub(r"(?<=127\.0\.0\.1:)\d+\b", "PORT", view)
    view = re.sub(r"(?<= id=)[a-fA-F0-9]{32}\b", "ID", view)
    view = re.sub(r"(\b(?:elapsed|waited|took) )\d+(?:\.\d+)? ?ms\b", r"\g<1>Nms", view)
    return view


def view_misses(legacy, mirror):
    if legacy.keys() != mirror.keys():
        raise ValueError("arms returned different step lists")
    misses = []
    for step, left in legacy.items():
        right = mirror[step]
        if left != right:
            lines = list(difflib.unified_diff(
                left.split("\n"), right.split("\n"), fromfile="legacy", tofile="mirror", lineterm=""
            ))
            misses.append({"step": step, "diff": lines})
    return misses


@dataclass
class VerifyStep:
    label: str
    before: int
    after: int
    required: bool
    look: bool = False


def verify_line_count(path):
    try:
        with path.open("rb") as stream:
            return sum(1 for _ in stream)
    except FileNotFoundError:
        return 0


def read_mirror_verify(path, *, engine, steps=()):
    try:
        stream = path.open("rb")
    except FileNotFoundError:
        stream = contextlib.nullcontext(())

    def invalid_constant(value):
        raise ValueError(f"invalid JSON constant: {value}")

    result = {"lines": 0, "per_step": [{"label": s.label, "lines": s.after - s.before} for s in steps],
              "missed_total": 0, "missed": [],
              "extra_total": 0, "shadow_gaps_total": 0, "unchecked_total": 0}
    types = {"tab": str, "version": int, "missed": list, "extra": list, "shadow_gaps": int}
    optional = {"unchecked": int}
    with stream as records:
        for line, raw in enumerate(records, 1):
            try:
                entry = json.loads(raw.decode("utf-8"), parse_constant=invalid_constant)
                if not isinstance(entry, dict):
                    raise ValueError("expected a JSON object")
                for key, kind in types.items():
                    if key not in entry:
                        raise ValueError(f"missing key {key!r}")
                    if type(entry[key]) is not kind or (kind is int and entry[key] < 0):
                        raise ValueError(f"invalid value for {key!r}")
                for key, kind in optional.items():
                    if key in entry and (type(entry[key]) is not kind or entry[key] < 0):
                        raise ValueError(f"invalid value for {key!r}")
                if len(entry["extra"]) > len(entry["missed"]):
                    raise ValueError("'extra' cannot contain more entries than 'missed'")
            except ValueError as error:
                raise ValueError(f"{path}:{line}: invalid mirror verifier record: {error}") from error
            result["lines"] += 1
            result["missed_total"] += len(entry["missed"])
            result["extra_total"] += len(entry["extra"])
            result["shadow_gaps_total"] += entry["shadow_gaps"]
            result["unchecked_total"] += entry.get("unchecked", 0)
            label = next((s.label for s in steps if s.before < line <= s.after), "outside measured commands")
            result["missed"].extend(
                {"step": label, "line": line, "tab": entry["tab"], "version": entry["version"], "change": change}
                for change in entry["missed"][:20 - len(result["missed"])]
            )
    if not result["lines"]:
        if engine != "mirror":
            return None
        result["reason"] = "verifier missing"
    else:
        for step in steps:
            if step.required and step.before == step.after:
                result.update(reason="incomplete", missing_step=step.label)
                break
    return result


def verify_failure_detail(verify):
    reason = verify and verify.get("reason")
    if reason == "incomplete":
        return f" (incomplete: no verifier line for {verify['missing_step']})"
    return f" ({reason})" if reason else ""


def save_records(record, destination):
    if record is not None and any(path.is_file() for path in record.rglob("*")):
        shutil.copytree(record, destination)


@dataclass
class Arm:
    views: dict
    tokens: float
    engine: str = "unreported"
    pid: int | None = None
    settle_tokens: float = 0
    verify_steps: tuple = ()
    script_lines: int = 0
    format: str = "0.3"
    nodes: dict | None = None
    engine_problems: list = field(default_factory=list)
    designed_tokens: float | None = None
    designed_skips: tuple = ()

    @property
    def tokens_as_designed(self):
        """Tokens when the agent uses the format as designed: 0.2 looks again after every action, 0.3 reads the
        change in the action reply and looks only where the reply cannot carry it."""
        return self.tokens if self.designed_tokens is None else self.designed_tokens


def engine_problems(name, engine, verify_path, steps=()):
    """Why an arm's commands did not all go through the engine the arm asked for (empty when they did).

    MirrorEngine writes a verifier line after every settle that ends a look (contract §10.4b) and
    LegacyEngine never writes one, so the verifier file tells which engine served the commands even
    when `daemon status` reports the requested one.
    """
    if verify_path is None:
        return []
    lines = verify_line_count(verify_path)
    if engine != "mirror":
        return [f"{name}: requested {engine} but MirrorEngine wrote {lines} verifier lines"] if lines else []
    return [f"{name}: {step.label} wrote no mirror verifier line; the command did not run through MirrorEngine"
            for step in steps if step.look and step.before == step.after]


def timed_arm_problems(name, timed, verified):
    """The timed mirror arm runs without the verifier (and as designed, so with fewer looks): every view it took must
    match the verified arm's."""
    differing = [step for step in timed.views if verified.views.get(step) != timed.views[step]]
    if not differing and {"open", "initial snap"} <= timed.views.keys():
        return []
    first = differing[0] if differing else "the step list"
    return [f"{name}: scripted views differ from the verified mirror arm's (first at {first}); "
            "the timed arm may not have run the same engine"]


def page_nodes(binary, env, form):
    out, err, _, _ = command(binary, (*FORMAT_ARGS[form], "js", PAGE_NODES), env)
    found = re.findall(r"\bgonogo-nodes (\d+) (\d+) (\d+)\b", out)
    if len(found) != 1:
        raise ValueError(f"page node count: expected one count in the js output\n{out}{err}")
    return dict(zip(("nodes", "elements", "frames"), map(int, found[0])))


def daemon_status(binary, env, requested, arm, *, baseline=False):
    raw, _, _, _ = command(binary, ("--json", "daemon", "status"), env)
    data = json.loads(raw).get("data", {})
    if data.get("running") is not True:
        raise ValueError(f"{arm}: expected a running tabref daemon")
    engine = data.get("engine")
    if engine is None:
        if baseline:
            return "unreported", data.get("pid")
        raise ValueError(f"{arm}: daemon status did not report data.engine")
    if requested == "mirror" and engine != "mirror":
        raise ValueError(f"{arm}: mirror engine not available on this binary")
    if engine != requested:
        raise ValueError(f"{arm}: requested {requested} but daemon reports {engine}")
    return engine, data.get("pid")


def check_daemon(binary, env, requested, name, arm, *, baseline=False):
    if daemon_status(binary, env, requested, name, baseline=baseline) != (arm.engine, arm.pid):
        raise ValueError(f"{name}: tabref daemon changed during the arm")


@contextlib.contextmanager
def run_arm(binary, root, origin, page, name, engine, *, records=None, baseline=False, count_nodes=False,
            verify=None, as_designed=False, script=True):
    """Runs the page's script on one arm. Every step is followed by a look, except in an `as_designed` run, which
    skips the looks the format makes unnecessary (see needs_look). Without `script` it stops at the initial look."""
    route, steps = PAGES[page]
    steps = steps if script else ()
    temp = root / f"{page.replace('/', '-')}-{name}"
    record = temp / "record" if records is not None else None
    tokens = settle_tokens = designed_tokens = 0
    designed_skips = []
    views = {}
    snap = "snap" if baseline else "see"
    form = "0.2" if baseline else "0.3"

    with HTTP.open(f"{origin}/__reset?seed={SEED}", timeout=5) as response:
        response.read()
    verify = not baseline if verify is None else verify
    with browser(binary, temp, engine, record, baseline, verify=verify) as env:
        verify_path = Path(env["TABREF_MIRROR_VERIFY"]) if "TABREF_MIRROR_VERIFY" in env else None
        verify_steps = []

        def run(label, *args, settle=False, designed=True):
            nonlocal tokens, settle_tokens, designed_tokens
            if verify_path is not None:
                before = verify_line_count(verify_path)
            out, err, _, _ = command(binary, (*FORMAT_ARGS[form], *args), env)
            if verify_path is not None:
                required = args[0] in ("open", "see", "snap", "do", "wait", "expect")
                look = args[0] in ("see", "snap")
                verify_steps.append(VerifyStep(label, before, verify_line_count(verify_path), required, look))
            cost = (len(out) + len(err)) / 4
            if settle:
                settle_tokens += cost
            else:
                tokens += cost
                if designed:
                    designed_tokens += cost
                else:
                    designed_skips.append(label)
            return out

        def view(label, raw, index):
            views[label] = normalize(raw)
            if records is not None:
                save_records(record, records / page / name / f"{index:02d}")

        view("open", run("open", "open", "--launch", "--profile", str(temp / "profile"), origin + route), 0)
        actual_engine, pid = daemon_status(binary, env, engine, f"{page} {name}", baseline=baseline)
        run("open-ready wait", *wait_text(OPEN_READY[page]), settle=True)
        view("initial snap", run("initial snap", snap), 1)
        nodes = {"after_open": page_nodes(binary, env, form)} if count_nodes else None
        for index, (args, expect, waits, pause) in enumerate(steps, 2):
            label = f"{index - 1}: {shlex.join(args)}"
            reply = run(label, *args)
            if pause:
                time.sleep(pause)
            for wait_index, wait in enumerate(waits, 1):
                run(f"{label} wait {wait_index}", *wait, settle=True)
            look = baseline or needs_look(args, reply, expect, waits, pause)
            if as_designed and not look:
                designed_skips.append(f"{label} view")
                continue
            snapshot = run(f"{label} view", snap, designed=look)
            if (name == "legacy" or baseline) and expect is not None and expect not in snapshot:
                raise ValueError(f"{page} {label}: expected {expect!r} in snap\n{snapshot}")
            view(label, snapshot, index)
        script_lines = verify_line_count(verify_path) if verify_path is not None else 0
        problems = engine_problems(f"{page} {name}", actual_engine, verify_path, verify_steps)
        arm = Arm(views, tokens, actual_engine, pid, settle_tokens, tuple(verify_steps), script_lines, form, nodes,
                  problems, designed_tokens, tuple(designed_skips))
        yield arm, env
        check_daemon(binary, env, engine, f"{page} {name}", arm, baseline=baseline)


def needs_look(args, reply, expect, waits, pause):
    """Whether a 0.3 agent has to look after this step: a `do` reply carries the change, but a `js` reply carries no
    view, a deliberately late change (pause) lands after the reply, and text the script reads next must be in the reply
    or proven by a held `wait text` for it."""
    if args[0] != "do" or pause:
        return True
    return expect is not None and not reply_shows(reply, expect) and wait_text(expect) not in waits


def reply_shows(reply, expect):
    """Whether the reply shows `expect` as current text: a whole match (not "0 shipments" inside "140 shipments"),
    and not only on the old side of a `~ old -> new` change line."""
    current = "\n".join(
        line.split(" -> ", 1)[1] if line.lstrip().startswith("~") and " -> " in line else line
        for line in reply.splitlines()
    )
    return re.search(r"(?<!\w)" + re.escape(expect) + r"(?!\w)", current) is not None


def sample_stats(samples):
    q1, _, q3 = statistics.quantiles(samples, method="inclusive")
    return {"median_ms": statistics.median(samples), "iqr_ms": q3 - q1, "samples_ms": samples}


def runtime_directory(root):
    runtime = root / "rt"
    if len(os.fsencode(runtime)) > 64:
        raise ValueError(f"daemon runtime directory exceeds 64 bytes: {runtime}; set a shorter TMPDIR")
    runtime.mkdir(mode=0o700)


def measure_views(binary, legacy_env, mirror_env, point="after_script", see_warmups=0):
    timings = {}
    arms = (("legacy", legacy_env), ("mirror", mirror_env))
    changed_views = {name: {} for name, _ in arms}
    for index in range(see_warmups):
        for _, env in (arms if index % 2 == 0 else reversed(arms)):
            command(binary, (*FORMAT_ARGS["0.3"], "see"), env)
    for mode in ("a_unchanged", "a_changed"):
        samples = {name: [] for name, _ in arms}
        for index in range(WARMUPS + SAMPLES):
            for name, env in (arms if index % 2 == 0 else reversed(arms)):
                if mode == "a_changed":
                    command(binary, (*FORMAT_ARGS["0.3"], "js", MUTATE), env)
                out, _, elapsed, _ = command(binary, (*FORMAT_ARGS["0.3"], "see"), env)
                if index >= WARMUPS:
                    samples[name].append(elapsed)
                    if mode == "a_changed":
                        label = f"a_changed sample {index - WARMUPS + 1}"
                        label = label if point == "after_script" else f"{point} {label}"
                        changed_views[name][label] = normalize(out)
        stats = {name: sample_stats(values) for name, values in samples.items()}
        stats["ratio"] = stats["legacy"]["median_ms"] / stats["mirror"]["median_ms"]
        timings[mode] = stats
    return timings, view_misses(changed_views["legacy"], changed_views["mirror"])


def arm_report(arm):
    return {"engine": arm.engine, "format": arm.format}


def arms_line(result):
    return ", ".join(f"{name} {arm['engine']} engine in {arm['format']}" for name, arm in result["arms"].items())


def tokens_line(reading):
    return ", ".join(f"{name} {value:.2f}" for name, value in reading.items())


def nodes_line(nodes):
    return f"{nodes['nodes']} nodes, {nodes['elements']} elements, {nodes['frames']} same-origin frames"


def row(page, legacy, mirror, baseline, verifier, smoke, timings=None, timed_misses=(), timed=None,
        open_arms=(), open_timings=None):
    """`timings` are taken after the script, `open_timings` on the page as opened (open_arms: legacy, mirror).
    (a) is gated on the page as opened, the full page; the after-script ratio is reported, not gated."""
    diagnostic = page == "ticker"
    misses = view_misses(legacy.views, mirror.views)
    misses.extend(timed_misses)
    open_timings = open_timings or {}
    open_changed = open_timings.get("a_changed")
    open_ratio = open_changed["ratio"] if open_changed else None
    checked_arms = (legacy, mirror, timed, *open_arms)
    timings = timings or {}
    changed = timings.get("a_changed")
    ratio = changed["ratio"] if changed else None
    token_arms = {"legacy": legacy, "legacy_repeat" if smoke else "mirror": mirror,
                  **({"v0.2.1": baseline} if baseline else {})}
    # The as-designed mirror reading comes from the run that skipped its looks (mirror-timed) when there is one.
    designed_arms = {**token_arms, **({"mirror": timed} if timed else {})}

    def tokens_verdict(arms, reading):
        if diagnostic or baseline is None:
            return "not measured"
        return "pass" if reading(arms["mirror"]) <= reading(baseline) else "fail"

    c2 = "not measured" if verifier is None else (
        "fail" if verifier.get("reason") or verifier["missed_total"] else "pass"
    )
    return {
        "page": page, "diagnostic": diagnostic,
        "arms": {
            "legacy": arm_report(legacy),
            "legacy_repeat" if smoke else "mirror": arm_report(mirror),
            **({"mirror_timed": arm_report(timed)} if timed else {}),
            **({"legacy_open": arm_report(open_arms[0]), "mirror_open": arm_report(open_arms[1])} if open_arms else {}),
            **({"v0.2.1": arm_report(baseline)} if baseline else {}),
        },
        "nodes": legacy.nodes,
        "engine_check": [problem for arm in checked_arms if arm for problem in arm.engine_problems],
        "a_gate_point": "after_open",
        # Timings: a_changed/a_unchanged are after the script; verdict.a_changed is the after-open one (a_gate_point).
        "a_changed": changed, "a_unchanged": timings.get("a_unchanged"),
        "after_open": {"a_changed": open_changed, "a_unchanged": open_timings.get("a_unchanged")},
        "tokens": {
            "as_designed": {name: arm.tokens_as_designed for name, arm in designed_arms.items()},
            "look_after_every_action": {name: arm.tokens for name, arm in token_arms.items()},
        },
        "as_designed_skipped_views": list((timed or mirror).designed_skips),
        "as_designed_mirror_run": None if smoke else ("mirror_timed" if timed else "mirror (inferred)"),
        "settle_tokens": {
            "legacy": legacy.settle_tokens,
            "legacy_repeat" if smoke else "mirror": mirror.settle_tokens,
            **({"v0.2.1": baseline.settle_tokens} if baseline else {}),
        },
        "misses": misses, "verify": verifier,
        "verdict": {
            "a_changed": "not measured" if open_ratio is None else ("pass" if open_ratio >= 5 else "fail"),
            "a_changed_after_script": "not measured" if ratio is None else ("pass" if ratio >= 5 else "fail"),
            "b": tokens_verdict(designed_arms, lambda arm: arm.tokens_as_designed),
            "b_look_after_every_action": tokens_verdict(token_arms, lambda arm: arm.tokens),
            "c1": "fail" if misses else "pass",
            "c2": c2,
            "engine": "fail" if any(arm.engine_problems for arm in checked_arms if arm) else "pass",
        },
    }


def handle_termination(_signum, _frame):
    raise KeyboardInterrupt


def main():
    signal.signal(signal.SIGTERM, handle_termination)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path)
    parser.add_argument("--baseline-bin", type=Path)
    parser.add_argument("--mirror-engine", choices=("legacy", "mirror"), default="legacy")
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    binary = executable(
        args.bin or os.environ.get("TABREF_BIN") or REPO / "target/debug/tabref",
        "tabref (--bin or TABREF_BIN)",
    )
    baseline = None if args.smoke else baseline_binary(args.baseline_bin)
    binary_hash = binary_sha256(binary)
    baseline_hash = binary_sha256(baseline) if baseline is not None else None
    if binary_hash == baseline_hash:
        raise ValueError("tabref and v0.2.1 baseline binaries have identical SHA-256; supply a distinct baseline")
    baseline_source = None
    if baseline is not None:
        baseline_source = "unverified (--baseline-bin)" if args.baseline_bin is not None else f"v0.2.1 ({TAG_COMMIT})"
        if args.baseline_bin is not None:
            print(f"Baseline provenance: {baseline_source}", flush=True)
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
    out = Path(os.environ.get("BENCH_RUNS") or BENCH / "runs") / "mirror" / f"{stamp}.json"
    records = out.with_suffix(".records") if os.environ.get("TABREF_ENGINE_RECORD") else None
    pages = ("ops/shipments",) if args.smoke else tuple(PAGES)
    floor = None if args.smoke else statistics.median(command(binary, ("--version",))[2] for _ in range(SAMPLES))
    if floor is not None:
        print(f"Process spawn floor (tabref --version): {floor:.3f} ms", flush=True)
    rows = []
    with tempfile.TemporaryDirectory(prefix="mir-") as temp, contextlib.ExitStack() as run_stack:
        root = Path(temp).resolve()
        runtime_directory(root)
        origin = run_stack.enter_context(web_server())
        for page in pages:
            measure = not args.smoke and page != "ticker"
            open_arms, open_timings, open_misses = (), None, []
            if measure:
                # `see` after a change on the page as opened (the scripted end state can be much smaller), timed
                # before the scripted arms so that only two browsers run while timing.
                with contextlib.ExitStack() as open_stack:
                    open_arms = tuple(open_stack.enter_context(run_arm(
                        binary, root, origin, page, name, engine, script=False, verify=verify,
                    )) for name, engine, verify in (("legacy-open", "legacy", True),
                                                    ("mirror-open", args.mirror_engine, False)))
                    (legacy_open, legacy_open_env), (mirror_open, mirror_open_env) = open_arms
                    open_timings, open_misses = measure_views(binary, legacy_open_env, mirror_open_env, "after_open",
                                                             see_warmups=OPEN_SEE_WARMUPS)
                    legacy_open.engine_problems += [] if legacy_open.engine_problems else engine_problems(
                        f"{page} legacy-open (timed)", "legacy", Path(legacy_open_env["TABREF_MIRROR_VERIFY"]),
                    )
                    check_daemon(binary, legacy_open_env, "legacy", f"{page} legacy-open", legacy_open)
                    check_daemon(binary, mirror_open_env, args.mirror_engine, f"{page} mirror-open", mirror_open)
                open_arms = (legacy_open, mirror_open)
                median = open_timings["a_changed"]["legacy"]["median_ms"]
                note = "below" if median / 5 < floor else "at or above"
                print(f"{page}: after open (gates a), legacy changed snap median {median:.3f} ms; "
                      f"5x requires <= {median / 5:.3f} ms ({note} spawn floor); "
                      f"ratio {open_timings['a_changed']['ratio']:.3f}", flush=True)
            with contextlib.ExitStack() as stack:
                def arm(name, engine, **kwargs):
                    return stack.enter_context(run_arm(
                        binary, root, origin, page, name, engine, records=records, **kwargs
                    ))

                legacy, legacy_env = arm("legacy", "legacy", count_nodes=True)
                legacy.nodes["after_script"] = page_nodes(binary, legacy_env, legacy.format)
                print(f"{page}: page size at the timing points (legacy arm): after open "
                      f"{nodes_line(legacy.nodes['after_open'])}; after the script "
                      f"{nodes_line(legacy.nodes['after_script'])}", flush=True)
                if args.smoke:
                    repeat, _ = arm("legacy-repeat", "legacy")
                    result = row(page, legacy, repeat, None, None, True)
                else:
                    # The verified mirror arm gives views, tokens and (c); the verifier rebuilds a legacy outline
                    # after every look, so it is closed before timing and a mirror arm without it is timed.
                    with run_arm(binary, root, origin, page, "mirror", args.mirror_engine,
                                 records=records) as (mirror, mirror_env):
                        verifier = read_mirror_verify(
                            Path(mirror_env["TABREF_MIRROR_VERIFY"]), engine=mirror.engine, steps=mirror.verify_steps,
                        )
                    timed = timings = None
                    timed_misses = ()
                    if measure:
                        # No verifier and no engine records here: both write files inside the timed looks.
                        # It also runs the script as designed, so (b)'s mirror reading is a real run, not an inference.
                        timed, timed_env = stack.enter_context(run_arm(
                            binary, root, origin, page, "mirror-timed", args.mirror_engine, verify=False,
                            as_designed=True,
                        ))
                        timed.engine_problems += timed_arm_problems(f"{page} mirror-timed", timed, mirror)
                        open_arms[1].engine_problems += timed_arm_problems(f"{page} mirror-open", open_arms[1], mirror)
                        timings, timed_misses = measure_views(binary, legacy_env, timed_env)
                        if not legacy.engine_problems:
                            legacy.engine_problems += engine_problems(
                                f"{page} legacy (timed)", legacy.engine, Path(legacy_env["TABREF_MIRROR_VERIFY"]),
                            )
                        check_daemon(binary, legacy_env, "legacy", f"{page} legacy", legacy)
                        check_daemon(binary, timed_env, args.mirror_engine, f"{page} mirror-timed", timed)
                    if timings:
                        median = timings["a_changed"]["legacy"]["median_ms"]
                        target = median / 5
                        note = "below" if target < floor else "at or above"
                        print(f"{page}: after the script (reported, not gated), legacy changed snap median "
                              f"{median:.3f} ms; 5x requires <= {target:.3f} ms ({note} spawn floor); "
                              f"ratio {timings['a_changed']['ratio']:.3f}", flush=True)
                    with run_arm(baseline, root, origin, page, "v0.2.1", "legacy", baseline=True) as (old, _):
                        pass
                    result = row(page, legacy, mirror, old, verifier, False, timings, [*open_misses, *timed_misses],
                                 timed, open_arms, open_timings)
            rows.append(result)
            print(f"{page}: arms {arms_line(result)}", flush=True)
            readings = result["tokens"]
            print(f"{page}: tokens as designed {tokens_line(readings['as_designed'])} (b {result['verdict']['b']}); "
                  f"look after every action {tokens_line(readings['look_after_every_action'])} "
                  f"(diagnostic {result['verdict']['b_look_after_every_action']})", flush=True)
            for problem in result["engine_check"]:
                print(f"ENGINE CHECK FAILED {problem}", flush=True)
            for miss in result["misses"]:
                print(f"{page} {miss['step']}\n" + "\n".join(miss["diff"]), flush=True)
            suffix = " (two legacy runs)" if args.smoke else ""
            detail = verify_failure_detail(result["verify"])
            print(f"{page}: c1 {len(result['misses'])} misses{suffix}; c2 {result['verdict']['c2']}{detail}", flush=True)
            if result["verify"] is not None:
                print(f"{page}: verify shadow_gaps {result['verify']['shadow_gaps_total']}, "
                      f"unchecked {result['verify']['unchecked_total']} (reported, not gated)", flush=True)
    summary = {
        "seed": SEED, "smoke": args.smoke, "mirror_engine": None if args.smoke else args.mirror_engine,
        "legacy_vs_legacy": not args.smoke and args.mirror_engine == "legacy",
        "binary_sha256": binary_hash, "baseline_sha256": baseline_hash, "baseline_source": baseline_source,
        "spawn_floor_ms": floor, "warmups": None if args.smoke else WARMUPS,
        "after_open_see_warmups": None if args.smoke else OPEN_SEE_WARMUPS, "a_gate_point": "after_open",
        "samples": None if args.smoke else SAMPLES,
        "unchecked_total": sum(r["verify"]["unchecked_total"] for r in rows if r["verify"] is not None),
        "rows": rows, "misses": [{"page": r["page"], **m} for r in rows if not r["diagnostic"] for m in r["misses"]],
    }
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out}")
    if any(r["engine_check"] for r in rows):
        print("Engine check failed: an arm did not run the engine it asked for (see engine_check)", file=sys.stderr)
        return 1
    return int(args.smoke and any(r["misses"] for r in rows))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
    except KeyboardInterrupt:
        sys.exit(130)
