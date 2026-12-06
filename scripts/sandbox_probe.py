from __future__ import annotations

import os
import socket
import sys
from dataclasses import dataclass
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
ENV_PATH = ROOT / ".env"


@dataclass(frozen=True)
class Endpoint:
    name: str
    host: str
    port: int


def parse_env_file(path: Path = ENV_PATH) -> dict[str, str]:
    values: dict[str, str] = {}
    if path.exists():
        for line in path.read_text(encoding="utf-8").splitlines():
            stripped = line.strip()
            if not stripped or stripped.startswith("#") or "=" not in stripped:
                continue
            key, value = stripped.split("=", 1)
            values[key] = value
    return values


def env_value(key: str, default: str = "") -> str:
    return os.environ.get(key) or parse_env_file().get(key, default)


def env_int(key: str, default: int) -> int:
    value = env_value(key).strip()
    if not value:
        return default
    try:
        return int(value)
    except ValueError as exc:
        raise SystemExit(f"{key} 必须是整数，当前值为 {value!r}") from exc


def load_endpoints() -> list[Endpoint]:
    return [
        Endpoint(
            "imap",
            env_value("MAILBOX_SANDBOX_IMAP_HOST", "127.0.0.1"),
            env_int("MAILBOX_SANDBOX_IMAP_PORT", 3143),
        ),
        Endpoint(
            "smtp",
            env_value("MAILBOX_SANDBOX_SMTP_HOST", "127.0.0.1"),
            env_int("MAILBOX_SANDBOX_SMTP_PORT", 3025),
        ),
    ]


def probe(endpoint: Endpoint, timeout_secs: int) -> str:
    with socket.create_connection((endpoint.host, endpoint.port), timeout=timeout_secs) as sock:
        sock.settimeout(timeout_secs)
        banner = sock.recv(512).decode("utf-8", errors="replace").strip()
        return banner


def main() -> int:
    timeout_secs = env_int("MAILBOX_SANDBOX_TIMEOUT_SECS", 5)
    failures: list[str] = []
    for endpoint in load_endpoints():
        try:
            banner = probe(endpoint, timeout_secs)
        except OSError as exc:
            failures.append(f"{endpoint.name} {endpoint.host}:{endpoint.port} 连接失败：{exc}")
            continue
        print(f"{endpoint.name} {endpoint.host}:{endpoint.port} banner={banner!r}")

    if failures:
        print("\n".join(failures), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
