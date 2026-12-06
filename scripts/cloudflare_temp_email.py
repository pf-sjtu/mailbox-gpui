"""Cloudflare 临时邮箱服务管理：地址注册、邮件查询、Admin API。"""

import argparse
import getpass
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from cf_temp_common import (
    address_body, address_login, admin_password, base_url,
    default_config_dir, deterministic_id, email_domain, existing_addresses,
    print_json, random_prefix, request_json, target_name, write_secret
)

def command_config(_args) -> None:
    print_json(
        {
            "base_url": base_url(),
            "email_domain": email_domain(),
            "existing_addresses": existing_addresses(),
            "admin_password": "set" if env_value("MAILBOX_TEMP_EMAIL_ADMIN_PASSWORD").strip() else "missing",
        }
    )


def command_settings(_args) -> None:
    print_json(request_json("GET", "/open_api/settings"))


def command_new_address(args) -> None:
    address = args.address or f"{args.prefix or random_prefix()}@{email_domain()}"
    password = args.password
    if password is None and not args.no_password:
        password = getpass.getpass(f"{address} password (empty for no password): ") or None
    result = request_json("POST", "/api/new_address", address_body(address, password))
    output = {"address": result.get("address", address), "jwt": "set" if result.get("jwt") else "missing"}
    if result.get("jwt"):
        account_id = deterministic_id("account", output["address"])
        write_secret(target_name(account_id, "temp_email_jwt"), output["address"], result["jwt"])
    if args.show_jwt and result.get("jwt"):
        output["jwt"] = result["jwt"]
    if args.register_local:
        register_local_address(args.config_dir, output["address"])
        output["registered_local"] = True
    print_json(output)


def load_settings(config_dir: Path) -> dict:
    settings_file = config_dir / "settings.json"
    if not settings_file.exists():
        return {"account_policies": {}}
    with settings_file.open("r", encoding="utf-8") as file:
        settings = json.load(file)
    if not isinstance(settings.get("account_policies"), dict):
        settings["account_policies"] = {}
    return settings


def save_temp_policy(config_dir: Path, address: str) -> None:
    settings = load_settings(config_dir)
    settings.setdefault("account_policies", {})[address] = {
        "allow_automated_tests": True,
        "allow_read_tests": True,
        "allow_write_tests": False,
        "allow_self_send_tests": False,
        "read_only": False,
        "temporary": True,
        "skip_credentials": True,
        "note": "Cloudflare 临时邮箱，通过 HTTP API 接入，不录入 IMAP/SMTP 凭据。",
    }
    config_dir.mkdir(parents=True, exist_ok=True)
    (config_dir / "settings.json").write_text(
        json.dumps(settings, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )


def register_local_address(config_dir: Path, address: str) -> None:
    import sqlite3

    config_dir.mkdir(parents=True, exist_ok=True)
    conn = sqlite3.connect(config_dir / "mailbox.sqlite")
    try:
        conn.executescript(SCHEMA_SQL)
        account_id = deterministic_id("account", address)
        identity_id = deterministic_id("identity", address)
        with conn:
            conn.execute(
                """
                INSERT INTO accounts (id, email, display_name, protocol, auth_type, status)
                VALUES (?, ?, ?, 'TempEmail', 'AppPassword', 'NeedsAuth')
                ON CONFLICT(id) DO UPDATE SET
                    email = excluded.email,
                    display_name = excluded.display_name,
                    protocol = excluded.protocol,
                    auth_type = excluded.auth_type
                """,
                (account_id, address, address),
            )
            conn.execute(
                """
                INSERT INTO identities (
                    id, account_id, display_name, reply_to_address, is_default
                )
                VALUES (?, ?, ?, ?, 1)
                ON CONFLICT(id) DO UPDATE SET
                    display_name = excluded.display_name,
                    reply_to_address = excluded.reply_to_address,
                    is_default = excluded.is_default
                """,
                (identity_id, account_id, address, address),
            )
        save_temp_policy(config_dir, address)
    finally:
        conn.close()


def unregister_local_address(config_dir: Path, address: str) -> None:
    import sqlite3

    account_id = deterministic_id("account", address)
    db_path = config_dir / "mailbox.sqlite"
    if db_path.exists():
        conn = sqlite3.connect(db_path)
        try:
            with conn:
                conn.execute("DELETE FROM accounts WHERE id = ?", (account_id,))
        finally:
            conn.close()
    settings = load_settings(config_dir)
    settings.setdefault("account_policies", {}).pop(address, None)
    config_dir.mkdir(parents=True, exist_ok=True)
    (config_dir / "settings.json").write_text(
        json.dumps(settings, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )


def command_unregister_local(args) -> None:
    unregister_local_address(args.config_dir, args.address.lower())
    print(f"unregistered {args.address.lower()}")


def command_sync_addresses(args) -> None:
    addresses = existing_addresses()
    if not addresses:
        raise SystemExit("MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES 为空，未导入本地临时邮箱账号")
    for address in addresses:
        if address.rsplit("@", 1)[-1] != email_domain():
            raise SystemExit(f"{address} 不属于 MAILBOX_TEMP_EMAIL_DOMAIN={email_domain()}")
        register_local_address(args.config_dir, address)
        print(f"synced {address}")


def command_mails(args) -> None:
    password = args.password
    if password is None and not args.no_password:
        password = getpass.getpass(f"{args.address} password (empty for no password): ") or None
    jwt = address_login(args.address, password)
    print_json(request_json("GET", "/api/mails?limit=50&offset=0", headers={"Authorization": f"Bearer {jwt}"}))


def command_mail(args) -> None:
    password = args.password
    if password is None and not args.no_password:
        password = getpass.getpass(f"{args.address} password (empty for no password): ") or None
    jwt = address_login(args.address, password)
    mail_id = quote(args.mail_id, safe="")
    print_json(request_json("GET", f"/api/mail/{mail_id}", headers={"Authorization": f"Bearer {jwt}"}))


def command_admin_users(_args) -> None:
    print_json(request_json("GET", "/admin/users?limit=50&offset=0", headers={"x-admin-auth": admin_password()}))


def command_admin_addresses(args) -> None:
    path = (
        "/admin/address"
        f"?limit={args.limit}&offset={args.offset}"
        "&sort_by=updated_at&sort_order=descend"
    )
    if args.query:
        path += f"&query={quote(args.query, safe='')}"
    print_json(request_json("GET", path, headers={"x-admin-auth": admin_password()}))


def command_admin_mails(args) -> None:
    path = f"/admin/mails?limit={args.limit}&offset={args.offset}"
    if args.address:
        path += f"&address={quote(args.address, safe='')}"
    payload = request_json("GET", path, headers={"x-admin-auth": admin_password()})
    if not args.full:
        for item in payload.get("results", []):
            item.pop("raw", None)
            item.pop("metadata", None)
    print_json(payload)


def main() -> None:
    parser = argparse.ArgumentParser(description="调用 cloudflare_temp_email HTTP API")
    subparsers = parser.add_subparsers(dest="command", required=True)

    config_parser = subparsers.add_parser("config", help="显示 .env 中的临时邮箱配置")
    config_parser.set_defaults(func=command_config)

    settings_parser = subparsers.add_parser("settings", help="GET /open_api/settings")
    settings_parser.set_defaults(func=command_settings)

    new_parser = subparsers.add_parser("new-address", help="POST /api/new_address")
    new_parser.add_argument("--address")
    new_parser.add_argument("--prefix")
    new_parser.add_argument("--password")
    new_parser.add_argument("--no-password", action="store_true")
    new_parser.add_argument("--show-jwt", action="store_true")
    new_parser.add_argument("--register-local", action="store_true")
    new_parser.add_argument("--config-dir", type=Path, default=default_config_dir())
    new_parser.set_defaults(func=command_new_address)

    sync_parser = subparsers.add_parser("sync-addresses", help="从 .env 的已有临时邮箱地址同步到本地 DB")
    sync_parser.add_argument("--config-dir", type=Path, default=default_config_dir())
    sync_parser.set_defaults(func=command_sync_addresses)

    unregister_parser = subparsers.add_parser("unregister-local", help="从本地 DB/settings 移除临时邮箱地址")
    unregister_parser.add_argument("--address", required=True)
    unregister_parser.add_argument("--config-dir", type=Path, default=default_config_dir())
    unregister_parser.set_defaults(func=command_unregister_local)

    mails_parser = subparsers.add_parser("mails", help="地址登录后 GET /api/mails")
    mails_parser.add_argument("--address", required=True)
    mails_parser.add_argument("--password")
    mails_parser.add_argument("--no-password", action="store_true")
    mails_parser.set_defaults(func=command_mails)

    mail_parser = subparsers.add_parser("mail", help="地址登录后 GET /api/mail/:id")
    mail_parser.add_argument("--address", required=True)
    mail_parser.add_argument("--mail-id", required=True)
    mail_parser.add_argument("--password")
    mail_parser.add_argument("--no-password", action="store_true")
    mail_parser.set_defaults(func=command_mail)

    users_parser = subparsers.add_parser("admin-users", help="Admin GET /admin/users")
    users_parser.set_defaults(func=command_admin_users)

    addresses_parser = subparsers.add_parser("admin-addresses", help="Admin GET /admin/address")
    addresses_parser.add_argument("--limit", type=int, default=50)
    addresses_parser.add_argument("--offset", type=int, default=0)
    addresses_parser.add_argument("--query")
    addresses_parser.set_defaults(func=command_admin_addresses)

    admin_mails_parser = subparsers.add_parser("admin-mails", help="Admin GET /admin/mails")
    admin_mails_parser.add_argument("--limit", type=int, default=50)
    admin_mails_parser.add_argument("--offset", type=int, default=0)
    admin_mails_parser.add_argument("--address")
    admin_mails_parser.add_argument("--full", action="store_true", help="输出 raw/metadata，默认隐藏大正文")
    admin_mails_parser.set_defaults(func=command_admin_mails)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
