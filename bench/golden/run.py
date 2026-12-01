#!/usr/bin/env python3
import json
import os
import re
import shlex
import signal
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPT = HERE / "script-0.2.txt"
REF_USE = re.compile(r"\{ref:([^{}]+)\}")
SNAPSHOT_PREFIX = r"@s[A-Za-z0-9_-]{2,63}:"
REF = rf"(?:{SNAPSHOT_PREFIX})?e[0-9]+"
PATH_USE = re.compile(r"(?<![\w-])(URL|TMP|FIXTURES)(?=/|$)")
GLOBAL_VALUE_OPTIONS = {"--cdp", "--tab", "--timeout", "--dialog"}
TARGET_ID = rb"(?:[0-9A-Fa-f]{32}|[0-9A-Fa-f]{8})"
JSON_TOKEN = re.compile(rb'"(?:[^"\\]|\\.)*"|[{}\[\]:,]|[^\s"{}\[\]:,]+')
SNAPSHOT_PATHS = {(b'"data"', b'"snapshot_id"'), (b'"data"', b'"page"', b'"snapshot_id"')}


def sections():
    name = None
    commands = []
    seen = set()
    excluded = False
    for number, line in enumerate(SCRIPT.read_text(encoding="utf-8").splitlines(), 1):
        line = line.strip()
        if not line or line.startswith("##"):
            continue
        if line.startswith("# "):
            if name is not None and not excluded:
                yield name, commands
            name = line[2:]
            if not re.fullmatch(r"[a-z0-9-]+", name) or name in seen:
                raise ValueError(f"{SCRIPT}:{number}: invalid or duplicate section {name!r}")
            seen.add(name)
            commands = []
            excluded = False
        elif line.startswith("#! excluded: ") and name is not None and not commands:
            excluded = True
        elif name is None:
            raise ValueError(f"{SCRIPT}:{number}: command outside a section")
        else:
            commands.append((number, shlex.split(line)))
    if name is not None and not excluded:
        yield name, commands


def resolve_ref(label, previous):
    pattern = rf"\[({REF}) {re.escape(label)}(?=\]| \()"
    for stdout in reversed(previous):
        matches = set(re.findall(pattern, stdout.decode("utf-8")))
        if len(matches) == 1:
            return matches.pop()
        if matches:
            raise ValueError(f"ambiguous ref: {label}")
    raise ValueError(f"ref not found: {label}")


def normalize(data, port, root):
    data = re.sub(SNAPSHOT_PREFIX.encode(), b"", data)
    data = re.sub(rb"\b[0-9]+ ?ms\b", b"Nms", data)
    data = re.sub(rb'((?<![\w.])127\.0\.0\.1:|"port":|\bport )' + port + rb"(?![0-9])", rb"\g<1>PORT", data)
    return data.replace(os.fsencode(root), b"TMP")


def command_args(args):
    pending = iter(args)
    for arg in pending:
        if arg in GLOBAL_VALUE_OPTIONS:
            next(pending, None)
        elif arg == "--":
            return list(pending)
        elif not arg.startswith("-"):
            return [arg, *pending]
    return []


def json_leaves(tokens, path=(), token=None):
    token = next(tokens) if token is None else token
    if token[0] == b"{":
        while (key := next(tokens))[0] != b"}":
            next(tokens)
            yield from json_leaves(tokens, (*path, key[0]))
            if next(tokens)[0] == b"}":
                break
    elif token[0] == b"[":
        while (item := next(tokens))[0] != b"]":
            yield from json_leaves(tokens, (*path, None), item)
            if next(tokens)[0] == b"]":
                break
    else:
        yield path, token


def normalize_json_ids(data):
    start = 0
    output = bytearray()
    for path, token in json_leaves(JSON_TOKEN.finditer(data)):
        if path in SNAPSHOT_PATHS and token[0].startswith(b'"'):
            replacement = b'"SNAP"'
        elif path[:1] == (b'"data"',) and path[-3:] == (b'"dialogs"', None, b'"tab"') and re.fullmatch(
            rb'"' + TARGET_ID + rb'"', token[0]
        ):
            replacement = b'"TARGET"'
        else:
            continue
        output.extend(data[start:token.start()])
        output.extend(replacement)
        start = token.end()
    output.extend(data[start:])
    return bytes(output)


def normalize_receipt(data, args, exit_code, is_stdout):
    is_json = "--json" in args
    if is_json and is_stdout and data.startswith(b"{"):
        data = normalize_json_ids(data)
    data = re.sub(rb'("(?:elapsed_ms|waited_ms|backend_node_id)":)[0-9]+', rb"\g<1>N", data)
    if exit_code or not is_stdout:
        return data
    command = command_args(args)
    if command[:1] == ["close"] and "--browser" in command[1:]:
        if is_json:
            return re.sub(rb'("(?:pid|stopped_daemon)":)[0-9]+', rb"\g<1>PID", data)
        return re.sub(rb"^(.*?'open --launch' started \(pid )[0-9]+(?=\))", rb"\g<1>PID", data)
    if command[:1] in (["tabs"], ["close"]):
        if is_json:
            keys = rb"id|closed" if command[0] == "close" else rb"id"
            return re.sub(rb'("(?:' + keys + rb')":")' + TARGET_ID + rb'(?=")', rb"\g<1>TARGET", data)
        data = re.sub(rb"^([ *]\[[0-9]+\] .* id=)" + TARGET_ID + rb"$", rb"\g<1>TARGET", data, flags=re.M)
        if command[0] == "close":
            data = re.sub(rb"^(closed id=)" + TARGET_ID + rb"(?=[;,])", rb"\g<1>TARGET", data)
            data = re.sub(rb"^(closed id=TARGET; [0-9]+ tabs? left, current \[[0-9]+\] id=)"
                          + TARGET_ID + rb"(?=[:;\n]|$)", rb"\g<1>TARGET", data)
    return data


def invoke(binary, args, env):
    return subprocess.run(
        [binary, *args], env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=45
    )


def cdp_endpoint(args):
    pending = iter(args)
    for arg in pending:
        if arg == "--":
            break
        if arg == "--cdp":
            return next(pending, None)
        if arg.startswith("--cdp="):
            return arg.partition("=")[2]
        if arg in GLOBAL_VALUE_OPTIONS:
            next(pending, None)
    return None


def cleanup(binary, extra, env, endpoints):
    for args in (["close", "--browser"], ["daemon", "stop"]):
        try:
            invoke(binary, [*extra, *args], env)
        except subprocess.TimeoutExpired:
            print(f"cleanup timed out: tabref {shlex.join(args)}", file=sys.stderr)
    failures = []
    for endpoint in sorted(endpoints):
        args = ["--cdp", endpoint, "--json", "daemon"]
        try:
            invoke(binary, [*args, "stop"], env)
            status = invoke(binary, [*args, "status"], env)
            if status.returncode or json.loads(status.stdout).get("data", {}).get("running") is not False:
                raise ValueError((status.stdout + status.stderr).decode("utf-8").strip())
        except (ValueError, subprocess.TimeoutExpired) as error:
            failures.append(f"cleanup could not confirm daemon stopped for --cdp {endpoint}: {error}")
    if failures:
        raise ValueError("\n".join(failures))


def run_section(binary, extra, commands, port, chrome_temp):
    if not commands:
        raise ValueError("empty section")
    previous = []
    output = bytearray()
    endpoints = set()
    with tempfile.TemporaryDirectory(prefix="tabref-golden-") as temp:
        root = Path(temp).resolve()
        env = os.environ.copy()
        for name in ("TABREF_CDP", "TABREF_NO_DAEMON", "TABREF_REFS"):
            env.pop(name, None)
        env.update(TABREF_HOME=str(root / "state"), HOME=str(root), TMPDIR=chrome_temp)
        paths = {"URL": f"http://127.0.0.1:{port.decode()}", "TMP": str(root)}
        paths["FIXTURES"] = str(root / "fixtures")
        (root / "fixtures").symlink_to(HERE / "fixtures", target_is_directory=True)
        try:
            for number, args in commands:
                try:
                    args = [REF_USE.sub(lambda m: resolve_ref(m[1], previous), arg) for arg in args]
                    args = [PATH_USE.sub(lambda m: paths[m[1]], arg) for arg in args]
                    if "--launch" in args:
                        args.extend(["--profile", str(root / "profile")])
                    if endpoint := cdp_endpoint([*extra, *args]):
                        endpoints.add(endpoint)
                    result = invoke(binary, [*extra, *args], env)
                except (ValueError, subprocess.TimeoutExpired) as error:
                    raise ValueError(f"{SCRIPT}:{number}: {error}") from error
                if "--launch" in args and result.returncode:
                    raise ValueError(f"{SCRIPT}:{number}: browser launch failed\n"
                                     + (result.stdout + result.stderr).decode("utf-8"))
                previous.append(result.stdout)
                if output:
                    output.extend(b"\n")
                output.extend(f"$ tabref {shlex.join(args)}\n".encode())
                for label, content in (("stdout", result.stdout), ("stderr", result.stderr)):
                    output.extend(f"{label}:\n".encode())
                    content = normalize_receipt(content, args, result.returncode, label == "stdout")
                    output.extend(content)
                    if content and not content.endswith(b"\n"):
                        output.extend(b"\n")
                output.extend(f"exit: {result.returncode}\n".encode())
        finally:
            cleanup(binary, extra, env, endpoints)
        return normalize(output, port, root)


def terminate(_signal_number, _frame):
    raise SystemExit(143)


def check_chrome_socket_path(temp):
    limit = {"linux": 107, "darwin": 103}.get(sys.platform)
    if limit is None:
        return
    socket = os.path.join(temp, "com.google.Chrome.XXXXXX", "SingletonSocket")
    if len(os.fsencode(socket)) > limit:
        raise ValueError(f"TMPDIR {temp!r} is too long for Chrome's Unix socket "
                         f"({limit} bytes maximum); use a shorter TMPDIR")


def capture(binary, output, extra, chrome_temp):
    output.mkdir(parents=True, exist_ok=True)
    with subprocess.Popen([sys.executable, "-I", HERE / "serve.py"], stdout=subprocess.PIPE) as server:
        try:
            port = server.stdout.readline().strip()
            if not port.isdigit():
                raise ValueError("fixture server did not report a port")
            if len(port) != 5 or not 10000 <= int(port) <= 65535:
                raise ValueError(f"fixture server reported port {port.decode()}; expected five digits (10000–65535)")
            for name, commands in sections():
                transcript = run_section(binary, extra, commands, port, chrome_temp)
                (output / f"{name}.txt").write_bytes(transcript)
        finally:
            if server.poll() is None:
                server.terminate()
            try:
                server.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server.kill()


def main():
    signal.signal(signal.SIGTERM, terminate)
    binary, output = map(lambda arg: Path(arg).resolve(), sys.argv[1:])
    extra = shlex.split(os.environ.get("GOLDEN_EXTRA_ARGS", ""))
    with tempfile.TemporaryDirectory(prefix="c", dir=os.environ.get("TMPDIR") or None) as temp:
        chrome_temp = os.path.abspath(temp)
        check_chrome_socket_path(chrome_temp)
        capture(binary, output, extra, chrome_temp)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(str(error))
