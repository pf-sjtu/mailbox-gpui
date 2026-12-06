"""Build isolated ARM64 Debug probe and compare VACUUM memory and file creation."""

import argparse
from datetime import datetime
import importlib.util
import json
import os
from pathlib import Path
from queue import Empty, Queue
import shutil
import subprocess
import sys
import tempfile
from threading import Thread

from observe_creates import observe_creates


EVIDENCE = Path(__file__).resolve().parent
REPO = EVIDENCE.parents[4]
PROBE = "round14_vacuum_probe"
spec = importlib.util.spec_from_file_location(
    "round13", EVIDENCE.parent / "round-13" / "measure_vacuum.py"
)
round13 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(round13)


def build(env):
    source = REPO / "crates" / "storage" / "tests" / f"{PROBE}.rs"
    with source.open("xb") as destination:
        try:
            with (EVIDENCE / "vacuum_probe.rs").open("rb") as test:
                shutil.copyfileobj(test, destination)
            destination.flush()
            result = subprocess.run(
                ["cargo", "test", "-p", "mailbox-storage", "--features",
                 "sqlcipher,test-secret-store", "--test", PROBE, "--no-run", "--message-format=json"],
                text=True, encoding="utf-8", errors="replace", stdout=subprocess.PIPE,
                env=env, check=True, timeout=300,
            )
            artifacts = (json.loads(line) for line in result.stdout.splitlines() if line.startswith("{"))
            return next(item["executable"] for item in artifacts
                        if item.get("reason") == "compiler-artifact" and item.get("executable")
                        and item["target"]["name"] == PROBE)
        finally:
            destination.close()
            source.unlink()


def process(binary, env, path, route, phase):
    return subprocess.Popen(
        [binary, "--exact", PROBE, "--nocapture", "--test-threads=1"],
        env={**env, "MAILBOX_R14_PROBE_PATH": str(path), "MAILBOX_R14_PROBE_ROUTE": route,
             "MAILBOX_R14_PROBE_PHASE": phase},
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        encoding="utf-8", errors="replace", creationflags=subprocess.CREATE_NO_WINDOW,
    )


def scan(process, reader_queue, prefix):
    while True:
        try:
            line = reader_queue.get(timeout=120)
        except Empty as error:
            raise RuntimeError(f"timed out waiting for {prefix}") from error
        if line is None:
            raise RuntimeError(f"probe exited before {prefix}: {process.poll()}")
        if line.startswith(prefix):
            return line
        print(line, file=sys.stderr)


def accept(child):
    child.stdin.write("\n")
    child.stdin.flush()


def measure(binary, env, root, route):
    database, temp = root / "db", root / "temp"
    database.mkdir(parents=True)
    temp.mkdir()
    env = {**env, **dict.fromkeys(("TMP", "TEMP", "TMPDIR"), str(temp))}
    path = database / "probe.sqlite"
    with process(binary, env, path, route, "generate") as child:
        try:
            output, _ = child.communicate(timeout=120)
        except subprocess.TimeoutExpired:
            child.kill()
            child.communicate()
            raise
        if child.returncode:
            raise RuntimeError(output)
    with process(binary, env, path, route, "measure") as child:
        lines = Queue()

        def read_output():
            for line in child.stdout:
                if line.strip():
                    lines.put(line.strip())
            lines.put(None)

        Thread(target=read_output, daemon=True).start()
        try:
            ready = scan(child, lines, "READY")
            start = round13.memory(child.pid)
            with observe_creates(root) as creates:
                accept(child)
                done = scan(child, lines, "DONE")
                end = round13.memory(child.pid)
            accept(child)
            check = scan(child, lines, "CHECK")
            if child.wait(timeout=15):
                raise RuntimeError(f"invalid {route} probe exit: {child.returncode}")
        finally:
            if child.poll() is None:
                child.kill()
                child.wait(timeout=10)
    leftovers = [str(path.relative_to(root)) for path in root.rglob("*")
                 if path.parent == temp or path.name.startswith(".mailbox-vacuum-")]
    print(
        f"{route}\n{ready} start_private_commit={start.private_commit}\n"
        f"{done} peak_commit={end.peak_commit} return_private_commit={end.private_commit} "
        f"peak_working_set={end.peak_working_set}\n{check}\n"
        f"CREATE markers=2 events={json.dumps(creates)} leftovers={json.dumps(leftovers)}",
        flush=True,
    )
    assert not leftovers, leftovers
    if route == "plain":
        assert any(name.startswith("db\\.mailbox-vacuum-") and "\\scratch-" in name
                   for name in creates), creates
    else:
        # Main-database WAL and SHM may reopen across transactions. Every other creation fails.
        assert set(creates) <= {"db\\probe.sqlite-wal", "db\\probe.sqlite-shm"}, creates


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--repeat", type=int, default=2)
    parser.add_argument("--routes", nargs="+", default=["plain", "cipher", "cache-2048",
                                                       "cache-512", "none", "incremental"])
    args = parser.parse_args()
    os.chdir(REPO)
    original_profile = Path(os.environ["USERPROFILE"])
    env = {
        **os.environ, "PERL": "C:/msys64/clangarm64/bin/perl.exe", "CARGO_INCREMENTAL": "0",
        "CARGO_PROFILE_TEST_DEBUG": "0",
        "CARGO_HOME": os.environ.get("CARGO_HOME", str(original_profile / ".cargo")),
        "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", str(original_profile / ".rustup")),
    }
    with tempfile.TemporaryDirectory(prefix="mailbox-r14-probe-", dir=REPO / ".tmp") as temp:
        root = Path(temp)
        profile = root / "profile"
        for key, directory in {
            "HOME": profile, "USERPROFILE": profile, "APPDATA": profile / "Roaming",
            "LOCALAPPDATA": profile / "Local", "TMP": profile / "Temp", "TEMP": profile / "Temp",
        }.items():
            directory.mkdir(exist_ok=True, parents=True)
            env[key] = str(directory)
        binary = build(env)
        print(datetime.now().astimezone().isoformat(timespec="seconds"), "ARM64 Debug", flush=True)
        for index in range(args.repeat):
            print(f"trial={index + 1}", flush=True)
            for route in args.routes:
                measure(binary, env, root / f"{route}-{index}", route)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    main()
