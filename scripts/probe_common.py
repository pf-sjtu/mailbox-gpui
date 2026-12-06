import json
import os
import sqlite3
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import quote
from uuid import NAMESPACE_URL, uuid5

from credential_config import read_secret, target_name



APP_NAME = "mailbox"

ROOT = Path(__file__).resolve().parents[1]
ENV_PATH = ROOT / ".env"
PROVIDER_CATALOG_PATH = ROOT / "crates" / "core" / "providers" / "mail_providers.json"


@dataclass(frozen=True)
class Account:
    account_id: str
    email: str
    protocol: str
    auth_type: str
    read_only: bool
    allow_read_tests: bool
    allow_write_tests: bool
    allow_self_send_tests: bool
    skip_credentials: bool


@dataclass(frozen=True)
class TempAddress:
    address: str


@dataclass(frozen=True)
class ServerConfig:
    imap_host: str
    imap_port: int
    imap_security: str
    smtp_host: str
    smtp_port: int
    smtp_security: str


@dataclass(frozen=True)
class ExchangeConfig:
    host: str
    port: int


@dataclass(frozen=True)
class HttpResult:
    status: int
    headers: dict[str, str]
    body: str


def default_config_dir() -> Path:
    return Path.home() / ".config" / APP_NAME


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


def env_csv(key: str) -> list[str]:
    return [item.strip().lower() for item in env_value(key).split(",") if item.strip()]


def load_settings(config_dir: Path) -> dict:
    settings_file = config_dir / "settings.json"
    if not settings_file.exists():
        return {}
    with settings_file.open("r", encoding="utf-8") as file:
        settings = json.load(file)
    return settings if isinstance(settings, dict) else {}


def settings_value(config_dir: Path, section: str, key: str) -> str:
    value = load_settings(config_dir).get(section, {}).get(key)
    return value.strip() if isinstance(value, str) else ""


def normalize_http_base_url(value: str) -> str:
    value = value.strip().rstrip("/")
    if not value:
        return ""
    if value.startswith(("http://", "https://")):
        return value
    return f"https://{value}"


def temp_email_base_url(config_dir: Path) -> str:
    configured = settings_value(config_dir, "temp_mail", "worker_domain")
    return normalize_http_base_url(configured or env_value("MAILBOX_TEMP_EMAIL_BASE_URL"))


def temp_email_domain(config_dir: Path) -> str:
    configured = settings_value(config_dir, "temp_mail", "email_domain")
    return (configured or env_value("MAILBOX_TEMP_EMAIL_DOMAIN")).strip().lower()


def safe_env_part(email: str) -> str:
    return "".join(ch.upper() if ch.isalnum() else "_" for ch in email)


def account_env_prefix(account: Account) -> str:
    return f"MAILBOX_ACCOUNT_{safe_env_part(account.email)}"


def login_username(account: Account) -> str:
    return env_value(f"{account_env_prefix(account)}_USERNAME", account.email)


def email_domain(email: str) -> str:
    return email.rsplit("@", 1)[1].lower() if "@" in email else ""


def deterministic_id(kind: str, *parts: object) -> str:
    joined = "/".join(str(part) for part in parts)
    return str(uuid5(NAMESPACE_URL, f"mailbox:cloudflare-temp-email:{kind}:{joined}"))


def load_policies(config_dir: Path) -> dict:
    settings = load_settings(config_dir)
    policies = settings.get("account_policies", {})
    return policies if isinstance(policies, dict) else {}


def load_provider_presets() -> dict[str, ServerConfig]:
    if not PROVIDER_CATALOG_PATH.exists():
        return {}
    with PROVIDER_CATALOG_PATH.open("r", encoding="utf-8") as file:
        rows = json.load(file)
    presets: dict[str, ServerConfig] = {}
    for row in rows:
        incoming = row.get("incoming", {})
        outgoing = row.get("outgoing", {})
        domain = str(row.get("domain", "")).lower()
        if not domain:
            continue
        presets[domain] = ServerConfig(
            str(incoming.get("host", "")),
            int(incoming.get("port", 0)),
            str(incoming.get("security", "ssl")).lower(),
            str(outgoing.get("host", "")),
            int(outgoing.get("port", 0)),
            str(outgoing.get("security", "ssl")).lower(),
        )
    return presets


def load_accounts(config_dir: Path) -> list[Account]:
    db_path = config_dir / "mailbox.sqlite"
    if not db_path.exists():
        raise SystemExit(f"数据库不存在：{db_path}")
    policies = load_policies(config_dir)
    conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    try:
        rows = conn.execute(
            "SELECT id, email, protocol, auth_type FROM accounts ORDER BY email"
        ).fetchall()
    finally:
        conn.close()
    accounts = []
    for account_id, email, protocol, auth_type in rows:
        policy = policies.get(email, {})
        accounts.append(
            Account(
                account_id=account_id,
                email=email,
                protocol=protocol,
                auth_type=auth_type,
                read_only=bool(policy.get("read_only", False)),
                allow_read_tests=bool(policy.get("allow_read_tests", policy.get("allow_automated_tests", False))),
                allow_write_tests=bool(policy.get("allow_write_tests", policy.get("allow_automated_tests", False))),
                allow_self_send_tests=bool(policy.get("allow_self_send_tests", False)),
                skip_credentials=bool(policy.get("skip_credentials", False)),
            )
        )
    return accounts


def load_temp_addresses(config_dir: Path) -> list[TempAddress]:
    addresses = set(env_csv("MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES"))
    db_path = config_dir / "mailbox.sqlite"
    if db_path.exists():
        conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
        try:
            rows = conn.execute(
                "SELECT email FROM accounts WHERE protocol = 'TempEmail' ORDER BY email"
            ).fetchall()
        finally:
            conn.close()
        addresses.update(str(row[0]).lower() for row in rows)
    return [TempAddress(address) for address in sorted(addresses)]


def find_account(config_dir: Path, email: str) -> Account:
    for account in load_accounts(config_dir):
        if account.email == email:
            return account
    raise SystemExit(f"未找到账号：{email}")


def server_config(account: Account) -> ServerConfig | None:
    prefix = account_env_prefix(account)
    imap_host = env_value(f"{prefix}_IMAP_HOST")
    imap_port = env_value(f"{prefix}_IMAP_PORT")
    smtp_host = env_value(f"{prefix}_SMTP_HOST")
    smtp_port = env_value(f"{prefix}_SMTP_PORT")
    imap_security = env_value(f"{prefix}_IMAP_SECURITY", "ssl").strip().lower()
    smtp_security = env_value(f"{prefix}_SMTP_SECURITY", "ssl").strip().lower()
    if imap_host and imap_port and smtp_host and smtp_port:
        return ServerConfig(imap_host, int(imap_port), imap_security, smtp_host, int(smtp_port), smtp_security)
    return load_provider_presets().get(email_domain(account.email))


def exchange_config(account: Account) -> ExchangeConfig | None:
    prefix = account_env_prefix(account)
    host = env_value(f"{prefix}_EXCHANGE_HOST")
    port = env_value(f"{prefix}_EXCHANGE_PORT")
    if host and port:
        return ExchangeConfig(host, int(port))
    return None


def account_flags(account: Account) -> str:
    flags = []
    if account.read_only:
        flags.append("read_only")
    if account.allow_read_tests:
        flags.append("read_tests")
    if account.allow_write_tests:
        flags.append("write_tests")
    if account.allow_self_send_tests:
        flags.append("self_send_tests")
    if account.skip_credentials:
        flags.append("skip_credentials")
    return ", ".join(flags) if flags else "-"

