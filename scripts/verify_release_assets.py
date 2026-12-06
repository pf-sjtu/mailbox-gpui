"""核对 Windows GPUI 应用及 Agent 控制台程序，输出无配置与邮件内容的回执。"""
import argparse
import hashlib
import json
import struct
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
root = Path(__file__).resolve().parents[1]
PE_MACHINES = {"arm64": 0xAA64, "x64": 0x8664}


def pe_identity(exe: Path, expected_machine: int, expected_subsystem: int) -> dict:
    binary = exe.read_bytes()
    pe_offset = struct.unpack_from("<I", binary, 0x3C)[0]
    if binary[pe_offset : pe_offset + 4] != b"PE\x00\x00":
        raise SystemExit(f"Invalid PE signature: {exe}")
    machine = struct.unpack_from("<H", binary, pe_offset + 4)[0]
    opt_offset = pe_offset + 24
    opt_magic = struct.unpack_from("<H", binary, opt_offset)[0]
    subsystem = struct.unpack_from("<H", binary, opt_offset + 68)[0] if opt_magic in (0x10B, 0x20B) else 0
    if machine != expected_machine or subsystem != expected_subsystem:
        raise SystemExit(f"Invalid PE machine or subsystem: {exe} (0x{machine:04X}, {subsystem})")
    return {
        "path": str(exe),
        "binary_sha256": hashlib.sha256(binary).hexdigest(),
        "binary_bytes": len(binary),
        "pe_machine": f"0x{machine:04X}",
        "pe_subsystem": subsystem,
    }


parser = argparse.ArgumentParser()
parser.add_argument("--arch", choices=PE_MACHINES, default="arm64")
parser.add_argument("--release-dir", type=Path, default=root / "target/release")
parser.add_argument("--out", type=Path, default=root / "artifacts/reliability/release-assets.json")
args = parser.parse_args()
app = args.release_dir / "mailbox-app.exe"
agent = args.release_dir / "mailbox-agent.exe"
app_identity = pe_identity(app, PE_MACHINES[args.arch], 2)
agent_identity = pe_identity(agent, PE_MACHINES[args.arch], 3)
app_test = subprocess.run([str(app), "--self-test"], cwd=root, capture_output=True, timeout=60)
agent_test = subprocess.run([str(agent), "--version"], cwd=root, capture_output=True, timeout=10)
version = None
if agent_test.returncode == 0:
    try:
        result = json.loads(agent_test.stdout.decode("utf-8"))
        if result["name"] == "mailbox-agent" and isinstance(result["version"], str):
            version = result["version"]
    except (UnicodeError, ValueError, KeyError, TypeError):
        pass
report = {
    "as_of": datetime.now(timezone.utc).isoformat(),
    "frontend_kind": "gpui-native",
    **app_identity,
    "self_test_exit_code": app_test.returncode,
    "agent_cli": dict(agent_identity, version=version, version_exit_code=agent_test.returncode),
    "passed": app_test.returncode == 0 and version is not None,
}
destination = args.out
destination.parent.mkdir(parents=True, exist_ok=True)
destination.write_text(json.dumps(report, ensure_ascii=True, indent=2), encoding="utf-8")
print(json.dumps(report, ensure_ascii=True))
sys.exit(0 if report["passed"] else 1)
