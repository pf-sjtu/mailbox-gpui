import getpass
import json
import os
import secrets
import string
import urllib.error
import urllib.request
from pathlib import Path
from urllib.parse import quote
from uuid import NAMESPACE_URL, uuid5

from credential_config import read_secret, target_name, write_secret


ROOT = Path(__file__).resolve().parents[1]
ENV_PATH = ROOT / ".env"
APP_NAME = "mailbox"


SCHEMA_SQL = """
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS accounts (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL,
    display_name TEXT NOT NULL,
    protocol TEXT NOT NULL,
    auth_type TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS identities (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    reply_to_display_name TEXT,
    reply_to_address TEXT,
    is_default INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE
);
"""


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


def base_url() -> str:
    value = env_value("MAILBOX_TEMP_EMAIL_BASE_URL").strip().rstrip("/")
    if not value:
        raise SystemExit("缺少 MAILBOX_TEMP_EMAIL_BASE_URL")
    return value


def email_domain() -> str:
    value = env_value("MAILBOX_TEMP_EMAIL_DOMAIN").strip()
    if not value:
        raise SystemExit("缺少 MAILBOX_TEMP_EMAIL_DOMAIN")
    return value


def default_config_dir() -> Path:
    return Path.home() / ".config" / APP_NAME


def existing_addresses() -> list[str]:
    return [
        item.strip().lower()
        for item in env_value("MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES").split(",")
        if item.strip()
    ]


def deterministic_id(kind: str, *parts: object) -> str:
    joined = "/".join(str(part) for part in parts)
    return str(uuid5(NAMESPACE_URL, f"mailbox:cloudflare-temp-email:{kind}:{joined}"))


def admin_password() -> str:
    value = env_value("MAILBOX_TEMP_EMAIL_ADMIN_PASSWORD").strip()
    if value:
        return value
    return getpass.getpass("Cloudflare temp email admin password: ")


def request_json(method: str, path: str, body: dict | None = None, headers: dict | None = None) -> dict:
    data = None
    merged_headers = {
        "Accept": "application/json",
        "User-Agent": (
            "Mozilla/5.0 (Windows NT 10.0; Win64; ARM64) "
            "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0 Safari/537.36"
        ),
    }
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        merged_headers["Content-Type"] = "application/json"
    if headers:
        merged_headers.update(headers)
    request = urllib.request.Request(
        f"{base_url()}{path}",
        data=data,
        headers=merged_headers,
        method=method,
    )
    try:
        with urllib.request.urlopen(request, timeout=20) as response:
            text = response.read().decode("utf-8")
    except urllib.error.HTTPError as error:
        text = error.read().decode("utf-8", errors="replace")
        raise SystemExit(f"HTTP {error.code}: {text}") from error
    except urllib.error.URLError as error:
        raise SystemExit(f"网络请求失败：{base_url()}{path}；{error.reason}") from error
    return json.loads(text) if text.strip() else {}


def print_json(value: dict) -> None:
    print(json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True))


def random_prefix(length: int = 10) -> str:
    alphabet = string.ascii_lowercase + string.digits
    return "".join(secrets.choice(alphabet) for _ in range(length))


def address_body(address: str, password: str | None) -> dict[str, str]:
    body = {"address": address}
    if password:
        body["password"] = password
    return body


def address_login(address: str, password: str | None) -> str:
    account_id = deterministic_id("account", address)
    jwt = read_secret(target_name(account_id, "temp_email_jwt"))
    if jwt:
        return jwt
    result = request_json("POST", "/api/address_login", address_body(address, password))
    jwt = result.get("jwt")
    if not jwt:
        raise SystemExit("address_login 响应缺少 jwt 字段")
    return jwt

