"""MailMaster/网易邮箱大师本地数据导入 mailbox 存储。"""

import argparse
import sqlite3
import sys
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from mailmaster_common import (
    ENV_PATH, ImportResult, ImportStats, default_config_dir, default_mailmaster_data_path,
    deterministic_id, email_domain, is_temp_email, parse_address,
    parse_recipients, read_only_accounts, skips_credentials,
    special_use, temp_email_addresses
)
from mailmaster_db import (
    SCHEMA_SQL, account_auth_type, account_email, account_protocol,
    body_map, index_imported_message, iter_account_dirs, mail_rows, migrate_target
)

def import_account(
    target: sqlite3.Connection,
    blobs_dir: Path,
    account_dir: Path,
    limit: int,
    apply: bool,
    accounts_only: bool,
) -> ImportResult:
    mail_conn = sqlite3.connect(f"file:{account_dir / 'mail.db'}?mode=ro", uri=True)
    content_conn: sqlite3.Connection | None = None
    try:
        email = account_email(account_dir, mail_conn)
        account_id = deterministic_id("account", email)
        identity_id = deterministic_id("identity", email)
        if apply:
            target.execute(
                """
                INSERT INTO accounts (id, email, display_name, protocol, auth_type, status)
                VALUES (?, ?, ?, ?, ?, 'NeedsAuth')
                ON CONFLICT(id) DO UPDATE SET
                    email = excluded.email,
                    display_name = excluded.display_name,
                    protocol = excluded.protocol,
                    auth_type = excluded.auth_type
                """,
                (account_id, email, email, account_protocol(email), account_auth_type(email)),
            )
            target.execute(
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
                (identity_id, account_id, email, email),
            )
        if accounts_only:
            return ImportResult(
                stats=ImportStats(accounts=1),
                email=email,
            )

        content_conn = sqlite3.connect(f"file:{account_dir / 'content.db'}?mode=ro", uri=True)
        content_conn.text_factory = bytes
        rows = mail_rows(mail_conn, limit)
        bodies = body_map(content_conn, {row[0] for row in rows})
        mailbox_paths = sorted({row[1] or "INBOX" for row in rows})
        folders = {
            path: deterministic_id("folder", email, path)
            for path in mailbox_paths
        }
        if not apply:
            body_count = sum(1 for body in bodies.values() if body)
            return ImportResult(
                stats=ImportStats(accounts=1, folders=len(folders), messages=len(rows), bodies=body_count),
                email=email,
            )

        for path, folder_id in folders.items():
            target.execute(
                """
                INSERT OR IGNORE INTO folders (
                    id, account_id, name, path, special_use, subscribed
                )
                VALUES (?, ?, ?, ?, ?, 1)
                """,
                (folder_id, account_id, path, path, special_use(path)),
            )

        body_count = 0
        version = target.execute("SELECT max(version) FROM schema_migrations").fetchone()[0]
        for row in rows:
            local_id, mailbox, subject, summary, froms, tos, unread, starred, has_attachments = row
            folder_id = folders[mailbox or "INBOX"]
            message_id = deterministic_id("message", email, local_id)
            from_name, from_address = parse_address(froms)
            recipients = parse_recipients(tos)
            body = bodies.get(local_id, "")
            body_ref = None
            if body:
                body_path = blobs_dir / "messages" / message_id / "body.emlpart"
                body_path.parent.mkdir(parents=True, exist_ok=True)
                body_path.write_text(body, encoding="utf-8", errors="ignore")
                body_ref = body_path.relative_to(blobs_dir).as_posix()
                body_count += 1

            target.execute(
                """
                INSERT OR IGNORE INTO messages (
                    id, account_id, folder_id, from_display_name, from_address,
                    subject, snippet, seen, flagged, has_attachment, body_ref
                )
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                """,
                (
                    message_id,
                    account_id,
                    folder_id,
                    from_name,
                    from_address,
                    subject or "",
                    summary or "",
                    0 if unread else 1,
                    1 if starred else 0,
                    1 if has_attachments else 0,
                    body_ref,
                ),
            )
            index_imported_message(
                target, version,
                (message_id, subject or "", body, " ".join(filter(None, (from_name, from_address))), recipients),
            )
        return ImportResult(
            stats=ImportStats(accounts=1, folders=len(folders), messages=len(rows), bodies=body_count),
            email=email,
        )
    finally:
        mail_conn.close()
        if content_conn is not None:
            content_conn.close()


def add_stats(left: ImportStats, right: ImportStats) -> ImportStats:
    return ImportStats(
        accounts=left.accounts + right.accounts,
        folders=left.folders + right.folders,
        messages=left.messages + right.messages,
        bodies=left.bodies + right.bodies,
    )


def default_settings() -> dict:
    return {
        "llm": {
            "base_url": None,
            "model": None,
            "max_tokens": 512,
            "temperature": "0.3",
            "timeout_secs": 30,
            "summarize_max_input_chars": 6000,
            "enabled": False,
        },
        "oauth": {
            "google_client_id": None,
            "microsoft_client_id": None,
        },
        "temp_mail": {
            "worker_domain": None,
            "email_domain": None,
            "poll_interval_secs": 10,
        },
        "default_proxy": None,
        "account_policies": {},
    }


def load_settings(config_dir: Path) -> dict:
    settings_file = config_dir / "settings.json"
    if not settings_file.exists():
        return default_settings()
    with settings_file.open("r", encoding="utf-8") as file:
        settings = json.load(file)
    defaults = default_settings()
    for key, value in defaults.items():
        settings.setdefault(key, value)
    if not isinstance(settings.get("account_policies"), dict):
        settings["account_policies"] = {}
    return settings


def account_policy(email: str) -> dict:
    lowered = email.lower()
    read_only = lowered in read_only_accounts()
    temporary = is_temp_email(lowered)
    skip_credentials = skips_credentials(lowered)
    if read_only:
        note = "公司邮箱，只读导入；允许读取测试，仅允许自发自收测试，禁止对外发送、删除、标记和服务端写操作。"
    elif temporary:
        note = "Cloudflare 临时邮箱，通过 HTTP API 接入，不录入 IMAP/SMTP 凭据。"
    elif skip_credentials:
        note = "该域名账号不录入凭据；仅保留本地离线数据。"
    else:
        note = "可用于读取和写入自动化测试；凭据需另行通过 keyring 配置。"
    return {
        "allow_automated_tests": not read_only and not skip_credentials,
        "allow_read_tests": not skip_credentials or temporary,
        "allow_write_tests": not read_only and not skip_credentials,
        "allow_self_send_tests": not skip_credentials or read_only,
        "read_only": read_only,
        "temporary": temporary,
        "skip_credentials": skip_credentials or temporary,
        "note": note,
    }


def save_account_policies(config_dir: Path, emails: list[str]) -> None:
    settings = load_settings(config_dir)
    policies = settings.setdefault("account_policies", {})
    for email in emails:
        policies[email] = account_policy(email)
    settings_file = config_dir / "settings.json"
    settings_file.write_text(
        json.dumps(settings, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )


def main() -> None:
    parser = argparse.ArgumentParser(description="从网易邮箱大师本地数据只读导入测试邮件 fixture")
    parser.add_argument("--mailmaster-data", type=Path, default=default_mailmaster_data_path())
    parser.add_argument("--config-dir", type=Path, default=default_config_dir())
    parser.add_argument("--account", action="append", help="只导入指定账号，可重复传入")
    parser.add_argument("--limit-per-account", type=int, default=200)
    parser.add_argument("--accounts-only", action="store_true", help="只导入账号与 settings 账号策略")
    parser.add_argument("--apply", action="store_true", help="实际写入 ~/.config/mailbox；默认只预览")
    args = parser.parse_args()

    if args.limit_per_account <= 0:
        raise SystemExit("--limit-per-account 必须大于 0")
    if not args.mailmaster_data.exists():
        raise SystemExit(f"MailMaster 数据目录不存在：{args.mailmaster_data}")

    selected = set(args.account) if args.account else None
    target_db = args.config_dir / "mailbox.sqlite"
    blobs_dir = args.config_dir / "blobs"
    total = ImportStats()
    imported_emails: list[str] = []

    if args.apply:
        args.config_dir.mkdir(parents=True, exist_ok=True)
        blobs_dir.mkdir(parents=True, exist_ok=True)
        target = sqlite3.connect(target_db)
        try:
            migrate_target(target)
            with target:
                for account_dir in iter_account_dirs(args.mailmaster_data, selected):
                    result = import_account(
                        target,
                        blobs_dir,
                        account_dir,
                        args.limit_per_account,
                        True,
                        args.accounts_only,
                    )
                    total = add_stats(total, result.stats)
                    imported_emails.append(result.email)
                target.execute("INSERT INTO search_index(search_index) VALUES('optimize')")
            save_account_policies(args.config_dir, imported_emails)
        finally:
            target.close()
    else:
        target = sqlite3.connect(":memory:")
        try:
            migrate_target(target)
            for account_dir in iter_account_dirs(args.mailmaster_data, selected):
                result = import_account(
                    target,
                    blobs_dir,
                    account_dir,
                    args.limit_per_account,
                    False,
                    args.accounts_only,
                )
                total = add_stats(total, result.stats)
                imported_emails.append(result.email)
        finally:
            target.close()

    mode = "已写入" if args.apply else "预览"
    print(
        f"{mode}: accounts={total.accounts}, folders={total.folders}, "
        f"messages={total.messages}, bodies={total.bodies}, target={target_db}"
    )
    if imported_emails:
        print("账号策略:")
        for email in imported_emails:
            policy = account_policy(email)
            print(
                f"- {email}: read_only={policy['read_only']}, "
                f"allow_automated_tests={policy['allow_automated_tests']}, "
                f"allow_read_tests={policy['allow_read_tests']}, "
                f"allow_write_tests={policy['allow_write_tests']}, "
                f"allow_self_send_tests={policy['allow_self_send_tests']}, "
                f"skip_credentials={policy['skip_credentials']}, "
                f"temporary={policy['temporary']}"
            )


if __name__ == "__main__":
    main()
