import json
import os

APP_NAME = "mailbox"
from dataclasses import dataclass
from pathlib import Path
from uuid import NAMESPACE_URL, uuid5

@dataclass(frozen=True)
class ImportStats:
    accounts: int = 0
    folders: int = 0
    messages: int = 0
    bodies: int = 0


@dataclass(frozen=True)
class ImportResult:
    stats: ImportStats
    email: str


ROOT = Path(__file__).resolve().parents[1]
ENV_PATH = ROOT / ".env"


def read_profile_data_path() -> Path | None:
    profile = Path.home() / "AppData" / "Local" / "Netease" / "MailMaster" / "profile.ini"
    if not profile.exists():
        return None
    for line in profile.read_text(encoding="utf-8", errors="ignore").splitlines():
        key, _, value = line.partition("=")
        if key == "DataPath" and value.strip():
            return Path(value.strip())
    return None


def default_mailmaster_data_path() -> Path:
    return read_profile_data_path() or (Path.home() / "Documents" / "MailMasterData")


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


def env_csv(key: str) -> set[str]:
    return {
        item.strip().lower()
        for item in env_value(key).split(",")
        if item.strip()
    }


def temp_email_domain() -> str:
    return env_value("MAILBOX_TEMP_EMAIL_DOMAIN").strip().lower()


def temp_email_addresses() -> set[str]:
    return env_csv("MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES")


def read_only_accounts() -> set[str]:
    return env_csv("MAILBOX_READ_ONLY_ACCOUNTS")


def oauth_accounts() -> set[str]:
    return env_csv("MAILBOX_OAUTH_ACCOUNTS")


def skip_credential_domains() -> set[str]:
    return env_csv("MAILBOX_SKIP_CREDENTIAL_DOMAINS")


def email_domain(email: str) -> str:
    return email.rsplit("@", 1)[1].lower() if "@" in email else ""


def is_temp_email(email: str) -> bool:
    lowered = email.lower()
    domain = temp_email_domain()
    return lowered in temp_email_addresses() or bool(domain and email_domain(lowered) == domain)


def skips_credentials(email: str) -> bool:
    return email_domain(email.lower()) in skip_credential_domains()


def deterministic_id(kind: str, *parts: object) -> str:
    joined = "/".join(str(part) for part in parts)
    return str(uuid5(NAMESPACE_URL, f"mailbox:mailmaster:{kind}:{joined}"))


def parse_address(value: str | None) -> tuple[str | None, str]:
    if not value:
        return None, ""
    try:
        parsed = json.loads(value)
    except json.JSONDecodeError:
        return None, value
    if isinstance(parsed, dict):
        return parsed.get("name") or None, parsed.get("mail") or ""
    if isinstance(parsed, str):
        return None, parsed
    return None, ""


def parse_recipients(value: str | None) -> str:
    if not value:
        return ""
    try:
        parsed = json.loads(value)
    except json.JSONDecodeError:
        return value
    if isinstance(parsed, list):
        return " ".join(str(item) for item in parsed)
    return str(parsed)


def special_use(path: str) -> str | None:
    normalized = path.lower()
    if normalized == "inbox":
        return "Inbox"
    if normalized in {"sent", "sent messages", "sent items"}:
        return "Sent"
    if normalized in {"draft", "drafts"}:
        return "Drafts"
    if normalized in {"trash", "deleted", "deleted items"}:
        return "Trash"
    if normalized in {"junk", "spam"}:
        return "Junk"
    if normalized in {"archive", "archives"}:
        return "Archive"
    return None


def decode_body(raw: bytes | str | None, compress_type: int | None) -> str:
    if raw is None:
        return ""
    data = raw.encode("utf-8", errors="ignore") if isinstance(raw, str) else bytes(raw)
    if compress_type == 1:
        try:
            data = zlib.decompress(data)
        except zlib.error:
            return ""
    for encoding in ("utf-8", "gb18030"):
        try:
            return data.decode(encoding, errors="replace")
        except UnicodeDecodeError:
            continue
    return data.decode("utf-8", errors="replace")

