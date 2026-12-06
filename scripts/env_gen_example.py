from __future__ import annotations

from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE_PATH = ROOT / ".env.example"


def main() -> None:
    if not EXAMPLE_PATH.exists():
        raise SystemExit(".env.example 不存在")
    print(EXAMPLE_PATH.read_text(encoding="utf-8"))


if __name__ == "__main__":
    main()
