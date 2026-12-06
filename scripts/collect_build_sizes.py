"""记录前端、原生程序、可选脱敏运行时及 Cargo 构建目录的逻辑体积。"""

import argparse
import gzip
import json
from datetime import datetime, timezone
from pathlib import Path


def frontend_sizes(dist: Path) -> list[dict]:
    if not (dist / "index.html").is_file():
        return []
    files = []
    for asset in sorted(dist.rglob("*")):
        if not asset.is_file():
            continue
        entry = {"path": asset.relative_to(dist).as_posix(), "bytes": asset.stat().st_size}
        if asset.suffix in {".js", ".css", ".html", ".json", ".svg"}:
            entry["gzip_bytes"] = len(gzip.compress(asset.read_bytes(), compresslevel=6, mtime=0))
        files.append(entry)
    return files


def runtime_sizes(root: Path) -> dict | None:
    if not root.is_dir():
        return None
    totals: dict[str, int] = {}
    for file in root.rglob("*"):
        if not file.is_file():
            continue
        relative = file.relative_to(root)
        group = relative.parts[0].lower() if len(relative.parts) > 1 else "server"
        totals[group] = totals.get(group, 0) + file.stat().st_size
    return dict(sorted(totals.items()))


def cargo_directory_sizes(target: Path) -> dict:
    totals = {}
    for profile in ("debug", "release"):
        for name in ("build", "deps", "incremental"):
            directory = target / profile / name
            if not directory.is_dir():
                continue
            files = 0
            bytes_used = 0
            unavailable = 0
            for artifact in directory.rglob("*"):
                if artifact.is_file():
                    try:
                        size = artifact.stat().st_size
                    except OSError:
                        unavailable += 1
                        continue
                    files += 1
                    bytes_used += size
            totals[f"{profile}/{name}"] = {
                "files": files, "logical_bytes": bytes_used, "unavailable_entries": unavailable,
            }
    return totals


def main() -> None:
    project = Path(__file__).absolute().parents[1]
    parser = argparse.ArgumentParser()
    parser.add_argument("--dist", type=Path, default=project / "dist")
    parser.add_argument("--verified-binary", type=Path)
    parser.add_argument("--deid-dir", type=Path, default=project / "target/release/deid")
    parser.add_argument("--out", type=Path, default=project / "artifacts/reliability/build-sizes.json")
    args = parser.parse_args()
    sizes = frontend_sizes(args.dist)
    binary_size = args.verified_binary.stat().st_size if args.verified_binary else None
    report = {
        "as_of": datetime.now(timezone.utc).isoformat(),
        "frontend_kind": "gpui-native" if not sizes else "web",
        "frontend_bytes": sum(asset["bytes"] for asset in sizes),
        "frontend": sizes,
        "verified_binary_bytes": binary_size,
        "deid_runtime_bytes": runtime_sizes(args.deid_dir),
        "cargo_directories": cargo_directory_sizes(project / "target"),
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"frontend_kind={report['frontend_kind']} frontend_files={len(sizes)} binary_bytes={binary_size}")


if __name__ == "__main__":
    main()
