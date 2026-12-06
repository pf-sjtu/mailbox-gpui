"""Build and measure the workspace Debug probe with Windows process counters."""

import argparse
import ctypes
from ctypes import wintypes
from datetime import datetime
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


class ProcessMemory(ctypes.Structure):
    _fields_ = [
        ("cb", wintypes.DWORD), ("faults", wintypes.DWORD),
        *[(name, ctypes.c_size_t) for name in (
            "peak_working_set", "working_set", "peak_paged_pool", "paged_pool",
            "peak_nonpaged_pool", "nonpaged_pool", "pagefile", "peak_commit", "private_commit",
        )],
    ]


def memory(pid):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.K32GetProcessMemoryInfo.argtypes = [
        wintypes.HANDLE, ctypes.POINTER(ProcessMemory), wintypes.DWORD,
    ]
    handle = kernel.OpenProcess(0x1000, False, pid)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        result = ProcessMemory()
        result.cb = ctypes.sizeof(result)
        if not kernel.K32GetProcessMemoryInfo(handle, ctypes.byref(result), result.cb):
            raise ctypes.WinError(ctypes.get_last_error())
        return result
    finally:
        kernel.CloseHandle(handle)


def phase(binary, env, path, kind, phase_name):
    return subprocess.Popen(
        [binary, "--exact", "round13_vacuum_probe", "--nocapture", "--test-threads=1"],
        env={**env, "MAILBOX_R13_PROBE_PATH": str(path), "MAILBOX_R13_PROBE_KIND": kind,
             "MAILBOX_R13_PROBE_PHASE": phase_name},
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        encoding="utf-8", errors="replace", creationflags=subprocess.CREATE_NO_WINDOW,
    )


def measure(binary, env, path, kind):
    with phase(binary, env, path, kind, "generate") as process:
        output, _ = process.communicate(timeout=120)
        if process.returncode:
            raise RuntimeError(output)
    with phase(binary, env, path, kind, "measure") as process:
        seen = []
        for line in process.stdout:
            line = line.strip()
            if line.startswith("READY"):
                counters = memory(process.pid)
                seen.append(f"{line} start_private_commit={counters.private_commit}")
            elif line.startswith("DONE"):
                counters = memory(process.pid)
                seen.append(f"{line} peak_commit={counters.peak_commit} "
                            f"return_private_commit={counters.private_commit} "
                            f"peak_working_set={counters.peak_working_set}")
            elif line.startswith("CHECK"):
                seen.append(line)
            elif line:
                print(line, file=sys.stderr)
            if line.startswith(("READY", "DONE")):
                process.stdin.write("\n")
                process.stdin.flush()
        if process.wait() or len(seen) != 3:
            raise RuntimeError(f"Incomplete {kind} probe: {seen}")
        print(f"{kind}\n" + "\n".join(seen), flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("label")
    parser.add_argument("--repeat", type=int, default=1)
    args = parser.parse_args()
    evidence = Path(__file__).resolve().parent
    repo = evidence.parents[4]
    os.chdir(repo)
    profile = Path(os.environ["USERPROFILE"])
    env = {**os.environ, "PERL": "C:/msys64/clangarm64/bin/perl.exe", "CARGO_INCREMENTAL": "0",
           "CARGO_PROFILE_TEST_DEBUG": "0", "CARGO_HOME": os.environ.get("CARGO_HOME", str(profile / ".cargo")),
           "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", str(profile / ".rustup"))}
    temp_root = repo / ".tmp"
    temp_root.mkdir(exist_ok=True)
    test_source = repo / "crates/storage/tests/round13_vacuum_probe.rs"
    with tempfile.TemporaryDirectory(prefix="mailbox-r13-probe-", dir=temp_root) as temp:
        sandbox = Path(temp)
        profile = sandbox / "profile"
        for key, directory in {"USERPROFILE": profile, "HOME": profile, "APPDATA": profile / "Roaming",
                               "LOCALAPPDATA": profile / "Local", "TMP": sandbox, "TEMP": sandbox}.items():
            directory.mkdir(exist_ok=True, parents=True)
            env[key] = str(directory)
        with test_source.open("xb") as output, (evidence / "vacuum_probe.rs").open("rb") as source:
            shutil.copyfileobj(source, output)
        try:
            build = subprocess.run(
                ["cargo", "test", "-p", "mailbox-storage", "--features", "sqlcipher,test-secret-store",
                 "--test", "round13_vacuum_probe", "--no-run", "--message-format=json"],
                env=env, encoding="utf-8", errors="replace", stdout=subprocess.PIPE, check=True,
                timeout=300,
            )
            artifacts = [json.loads(line) for line in build.stdout.splitlines() if line.startswith("{")]
            binary = next(item["executable"] for item in artifacts if item.get("reason") == "compiler-artifact"
                          and item.get("executable") and item["target"]["name"] == "round13_vacuum_probe")
            print(f"{datetime.now().astimezone().isoformat(timespec='seconds')} {args.label}", flush=True)
            for attempt in range(args.repeat):
                print(f"trial={attempt + 1}", flush=True)
                for kind in ("plain", "cipher"):
                    folder = sandbox / f"{kind}-{attempt}"
                    folder.mkdir()
                    measure(binary, env, folder / "probe.sqlite", kind)
            root_extras = sorted(path.name for path in sandbox.iterdir()
                                 if path.name != "profile" and not path.name.startswith(("plain-", "cipher-")))
            assert not root_extras, root_extras
        finally:
            test_source.unlink()


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    main()
