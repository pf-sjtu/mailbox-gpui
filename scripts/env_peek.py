from __future__ import annotations

from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ENV_PATH = ROOT / ".env"
MASK_KEYS = ("KEY", "SECRET", "PASSWORD", "TOKEN")


def mask(key: str, value: str) -> str:
    if any(part in key.upper() for part in MASK_KEYS):
        if len(value) <= 8:
            return "****"
        return f"{value[:4]}...{value[-4:]}"
    return value


def main() -> None:
    if not ENV_PATH.exists():
        print(".env 不存在")
        return

    for line in ENV_PATH.read_text(encoding="utf-8").splitlines():
        if not line or line.lstrip().startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        print(f"{key}={mask(key, value)}")


if __name__ == "__main__":
    main()
