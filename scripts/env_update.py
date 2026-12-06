from __future__ import annotations

from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE_PATH = ROOT / ".env.example"
ENV_PATH = ROOT / ".env"


def parse_keys(text: str) -> list[tuple[str, str]]:
    entries: list[tuple[str, str]] = []
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#") or "=" not in stripped:
            continue
        key, value = stripped.split("=", 1)
        entries.append((key, value))
    return entries


def main() -> None:
    example_entries = parse_keys(EXAMPLE_PATH.read_text(encoding="utf-8"))
    existing = dict(parse_keys(ENV_PATH.read_text(encoding="utf-8") if ENV_PATH.exists() else ""))
    example_keys = {key for key, _ in example_entries}

    lines = [
        "# 由 scripts/env_update.py 根据 .env.example 生成；真实值可用 env_config.py 更新。",
    ]
    for key, default in example_entries:
        lines.append(f"{key}={existing.get(key, default)}")
    extra_entries = [(key, value) for key, value in existing.items() if key not in example_keys]
    if extra_entries:
        lines.append("")
        lines.append("# 额外本地变量；env_update.py 会保留这些键。")
        for key, value in extra_entries:
            lines.append(f"{key}={value}")
    ENV_PATH.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"updated {ENV_PATH}")


if __name__ == "__main__":
    main()
