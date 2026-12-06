from __future__ import annotations

import argparse
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ENV_PATH = ROOT / ".env"


def main() -> None:
    parser = argparse.ArgumentParser(description="更新 .env 中的单个变量")
    parser.add_argument("key")
    parser.add_argument("value")
    args = parser.parse_args()

    lines = ENV_PATH.read_text(encoding="utf-8").splitlines() if ENV_PATH.exists() else []
    prefix = f"{args.key}="
    for index, line in enumerate(lines):
        if line.startswith(prefix):
            lines[index] = f"{args.key}={args.value}"
            break
    else:
        lines.append(f"{args.key}={args.value}")

    ENV_PATH.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"updated {args.key}")


if __name__ == "__main__":
    main()
