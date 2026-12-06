"""运行工程验收并保留精简控制台和完整构建证据，不访问凭据或发送邮件。"""
import argparse
import hashlib
import json
import os
import subprocess
import sys
import time
import uuid
from datetime import datetime, timezone
from pathlib import Path
from release_identity import source_hash, write_json
from stop_release_app import stop_running

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("stage", choices=["rust", "frontend", "release"])
parser.add_argument("--target-dir", type=Path, help="Release 的独立产物目录")
args = parser.parse_args()
if args.target_dir is not None and args.stage != "release":
    parser.error("--target-dir requires the release stage")
commands = {
    "rust": [
        ["cargo", "fmt", "--all", "--check"],
        ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
        ["cargo", "test", "--workspace", "--no-fail-fast"],
    ],
    "frontend": [
        ["cargo", "clippy", "-p", "mailbox-gpui", "--all-targets", "--", "-D", "warnings"],
        ["cargo", "test", "-p", "mailbox-gpui", "--no-fail-fast"],
    ],
    "release": [
        ["cargo", "build", "--release", "-p", "mailbox-gpui", "--bin", "mailbox-app",
         "-p", "mailbox-agent", "--bin", "mailbox-agent"],
    ],
}[args.stage]

env = os.environ.copy()
target_dir = (root / (args.target_dir or Path(env.get("CARGO_TARGET_DIR", "target")))).resolve()
if args.stage == "release":
    env["CARGO_TARGET_DIR"] = str(target_dir)
    for process in stop_running(target_dir / "release"):
        print(f"STOPPED pid={process['pid']} {process['path']}", flush=True)
if not env.get("PERL") and Path(r"C:\msys64\clangarm64\bin\perl.exe").is_file():
    env["PERL"] = r"C:\msys64\clangarm64\bin\perl.exe"
env.setdefault("CARGO_INCREMENTAL", "0")
env.setdefault("CARGO_PROFILE_TEST_DEBUG", "0")

out = (
    target_dir / "verification"
    if args.stage == "release" and target_dir != root / "target"
    else root / "artifacts" / "reliability"
)
out.mkdir(parents=True, exist_ok=True)
records = []
for index, command in enumerate(commands):
    label = " ".join(command)
    print(f"START {label}", flush=True)
    receipt_path = out / f"{args.stage}-receipt.json"
    build_record = {}
    before_sources = None
    if args.stage == "release":
        build_record = {"build_id": uuid.uuid4().hex, "status": "building"}
        write_json(receipt_path, [{"command": command, **build_record}])
        before_sources = source_hash(root)
    start_time = time.perf_counter()
    log = out / f"{args.stage}-{index}.log"
    with log.open("wb") as transcript:
        completed = subprocess.run(command, cwd=root, env=env, stdout=transcript, stderr=subprocess.STDOUT)
    elapsed_ms = round((time.perf_counter() - start_time) * 1_000)
    summaries = [
        line
        for line in log.read_text(encoding="utf-8", errors="replace").splitlines()
        if any(
            term in line
            for term in ["test result:", "Finished", "error[E", "error:", "FAIL", "failed"]
        )
        and len(line) < 600
    ]
    for line in summaries[-30:]:
        print(line, flush=True)
    record = {
        "command": command,
        "exit_code": completed.returncode,
        "elapsed_ms": elapsed_ms,
        "log": str(log),
        "as_of": datetime.now(timezone.utc).isoformat(),
        **build_record,
    }
    if build_record:
        record["status"] = "failed" if completed.returncode else "checking"
    records.append(record)
    write_json(receipt_path, records)
    print(f"EXIT {completed.returncode}: {label}", flush=True)
    if completed.returncode:
        sys.exit(completed.returncode)
    if args.stage == "release":
        after_sources = source_hash(root)
        if after_sources != before_sources:
            raise SystemExit("Source changed during build; release identity not verified")
        release_dir = target_dir / "release"
        executable = release_dir / "mailbox-app.exe"
        subprocess.run(
            [sys.executable, str(root / "scripts/verify_release_assets.py"),
             "--release-dir", str(release_dir), "--out", str(out / "release-assets.json")],
            cwd=root,
            check=True,
        )
        subprocess.run(
            [sys.executable, str(root / "scripts/collect_build_sizes.py"),
             "--verified-binary", str(executable), "--out", str(out / "build-sizes.json")],
            cwd=root,
            check=True,
        )
        commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
        release_assets = json.loads((out / "release-assets.json").read_text(encoding="utf-8"))
        manifest = {
            "build_id": record["build_id"],
            "frontend_kind": "gpui-native",
            "binary_sha256": hashlib.sha256(executable.read_bytes()).hexdigest(),
            "source_sha256": after_sources,
            "agent_cli": release_assets["agent_cli"],
            "commit": commit,
            "capabilities": [
                "--self-test",
                "--diagnostic-sync",
                "--diagnostic-receipt",
                "--diagnostic-toast",
                "--diagnostic-existing-oauth-only",
                "--diagnostic-importance",
                "--diagnostic-reader",
                "--observe-runtime",
                "--storage-backup-recover-legacy-identities",
                "--storage-encryption-prepare",
                "--storage-encryption-restore",
                "--storage-encryption-switch",
            ],
            "as_of": datetime.now(timezone.utc).isoformat(),
        }
        write_json(out / "release-manifest.json", manifest)
        record["status"] = "verified"
        write_json(receipt_path, records)
