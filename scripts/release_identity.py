"""在启动原生诊断前核对当前源码与最近一次已验收的产物。"""

import argparse
import hashlib
import json
import sys
import tempfile
from pathlib import Path


def source_hash(root: Path) -> str:
    inputs = ("Cargo.toml", "Cargo.lock", "skills/mailbox/SKILL.md")
    files = [root / name for name in inputs if (root / name).is_file()]
    for directory in ("crates", ".cargo"):
        target_dir = root / directory
        if not target_dir.is_dir():
            continue
        files.extend(
            path for path in target_dir.rglob("*")
            if path.is_file() and "gen" not in path.relative_to(root).parts
        )
    digest = hashlib.sha256()
    for path in sorted(set(files)):
        digest.update(path.relative_to(root).as_posix().encode())
        digest.update(hashlib.sha256(path.read_bytes()).digest())
    return digest.hexdigest()


def write_json(path: Path, value) -> None:
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False, mode="w", encoding="utf-8") as stream:
        pending = Path(stream.name)
        json.dump(value, stream, indent=2, ensure_ascii=True)
    try:
        pending.replace(path)
    finally:
        pending.unlink(missing_ok=True)


def verify_release(root: Path, exe: Path, required: str) -> dict:
    artifacts = root / "artifacts/reliability"
    try:
        manifest = json.loads((artifacts / "release-manifest.json").read_text(encoding="utf-8"))
        builds = json.loads((artifacts / "release-receipt.json").read_text(encoding="utf-8"))
        latest = builds[-1]
        if (
            not manifest.get("build_id")
            or latest.get("build_id") != manifest["build_id"]
            or latest.get("status") != "verified"
            or latest.get("exit_code") != 0
        ):
            raise ValueError("latest release build is not verified")
        if manifest.get("source_sha256") != source_hash(root):
            raise ValueError("release does not match current source")
        if manifest.get("binary_sha256") != hashlib.sha256(exe.read_bytes()).hexdigest():
            raise ValueError("release binary does not match its manifest")
        if required not in manifest.get("capabilities", []):
            raise ValueError(f"release does not support {required}")
    except (OSError, AttributeError, TypeError, IndexError, KeyError, json.JSONDecodeError) as error:
        raise ValueError("release identity is missing or unreadable") from error
    return manifest


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--require", required=True)
    args = parser.parse_args()
    try:
        result = verify_release(Path(__file__).resolve().parents[1], args.exe, args.require)
    except ValueError as error:
        raise SystemExit(f"Refusing unverified binary: {error}") from error
    print(json.dumps(result, ensure_ascii=True))
