"""用匹配当前源码的 release 和内置合成邮件审计重要度。"""

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

from release_identity import verify_release, write_json


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    root = Path(__file__).resolve().parents[1]
    artifacts = root / "artifacts/reliability"
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", type=Path, default=artifacts / "importance-audit.json")
    args = parser.parse_args()

    executable = root / "target/release/mailbox-app.exe"
    capability = "--diagnostic-importance"
    try:
        identity = verify_release(root, executable, capability)
    except ValueError as error:
        parser.error(str(error))
    with tempfile.TemporaryDirectory(dir=artifacts) as directory:
        result_path = Path(directory) / "scores.json"
        try:
            result = subprocess.run(
                [str(executable), capability, f"--diagnostic-receipt={result_path}"],
                cwd=root,
                capture_output=True,
                timeout=480,
                check=False,
            )
        except subprocess.TimeoutExpired:
            print("合成评分诊断超过 480 秒。", file=sys.stderr)
            return 2
        try:
            scores = json.loads(result_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            print("合成评分诊断未生成回执。请确认应用未运行且 AI 可用。", file=sys.stderr)
            return 2

    report = {
        key: identity[key] for key in ("build_id", "source_sha256", "binary_sha256")
    }
    report.update(exit_code=result.returncode, audit=scores)
    args.receipt.parent.mkdir(parents=True, exist_ok=True)
    write_json(args.receipt, report)
    print(json.dumps(scores["totals"], ensure_ascii=True))
    return 0 if result.returncode == 0 and scores.get("complete") is True else 2


if __name__ == "__main__":
    raise SystemExit(main())
