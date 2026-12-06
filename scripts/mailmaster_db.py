import sqlite3
from pathlib import Path


APP_NAME = "mailbox"
SCHEMA_SQL = """
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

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

CREATE UNIQUE INDEX IF NOT EXISTS idx_identities_default
    ON identities(account_id)
    WHERE is_default = 1;

CREATE TABLE IF NOT EXISTS folders (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    name TEXT NOT NULL,
    path TEXT NOT NULL,
    special_use TEXT,
    subscribed INTEGER NOT NULL DEFAULT 1,
    uid_validity INTEGER,
    uid_next INTEGER,
    highest_modseq INTEGER,
    parent_id TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(parent_id) REFERENCES folders(id) ON DELETE SET NULL,
    UNIQUE(account_id, path)
);

CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    folder_id TEXT NOT NULL,
    from_display_name TEXT,
    from_address TEXT NOT NULL,
    subject TEXT NOT NULL,
    snippet TEXT NOT NULL,
    seen INTEGER NOT NULL DEFAULT 0,
    flagged INTEGER NOT NULL DEFAULT 0,
    has_attachment INTEGER NOT NULL DEFAULT 0,
    body_ref TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(account_id) REFERENCES accounts(id) ON DELETE CASCADE,
    FOREIGN KEY(folder_id) REFERENCES folders(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_messages_folder
    ON messages(folder_id, created_at DESC);

CREATE VIRTUAL TABLE IF NOT EXISTS search_index USING fts5(
    message_id UNINDEXED,
    subject,
    body,
    sender,
    recipients,
    attachment_name,
    tokenize = 'unicode61'
);

INSERT OR IGNORE INTO schema_migrations(version) VALUES (1);
"""

def account_email(account_dir: Path, conn: sqlite3.Connection) -> str:
    row = conn.execute("SELECT Value FROM AccountConfig WHERE Key = 'Email'").fetchone()
    if row and row[0]:
        return str(row[0])
    return account_dir.name.rsplit("_", 1)[0]


def account_protocol(email: str) -> str:
    prefix = f"MAILBOX_ACCOUNT_{''.join(ch.upper() if ch.isalnum() else '_' for ch in email)}"
    if env_value(f"{prefix}_EXCHANGE_HOST"):
        return "Exchange"
    if is_temp_email(email):
        return "TempEmail"
    return "ImapSmtp"


def account_auth_type(email: str) -> str:
    if email.lower() in oauth_accounts():
        return "OAuth2"
    return "AppPassword"


def iter_account_dirs(root: Path, selected: set[str] | None):
    for child in sorted(root.iterdir()):
        if not child.is_dir() or child.name == "images" or "_" not in child.name:
            continue
        if not (child / "mail.db").exists():
            continue
        email_hint = child.name.rsplit("_", 1)[0]
        if selected and email_hint not in selected:
            continue
        yield child


def mail_rows(mail_conn: sqlite3.Connection, limit: int):
    sql = """
        SELECT LocalId, Mailbox, Subject, Summary, Froms, Tos, Unread, Starred, HasAttachments
        FROM MailMeta
        WHERE COALESCE(Deleted, 0) = 0
        ORDER BY COALESCE(ReceivedDate, OrigDate, LocalId) DESC, LocalId DESC
        LIMIT ?
    """
    return mail_conn.execute(sql, (limit,)).fetchall()


def body_by_mail_id(content_conn: sqlite3.Connection, mail_id: int) -> str:
    row = content_conn.execute(
        """
        SELECT OrigBody, CompressType
        FROM MailContent
        WHERE MailId = ?
        ORDER BY ContentType DESC
        LIMIT 1
        """,
        (mail_id,),
    ).fetchone()
    if not row:
        return ""
    return decode_body(row[0], row[1])


def body_map(content_conn: sqlite3.Connection, mail_ids: set[int]) -> dict[int, str]:
    if not mail_ids:
        return {}
    bodies: dict[int, str] = {}
    ids = sorted(mail_ids)
    for start in range(0, len(ids), 500):
        chunk = ids[start : start + 500]
        placeholders = ",".join("?" for _ in chunk)
        rows = content_conn.execute(
            f"""
            SELECT MailId, OrigBody, CompressType
            FROM MailContent
            WHERE MailId IN ({placeholders})
            ORDER BY MailId, ContentType DESC
            """,
            chunk,
        ).fetchall()
        for mail_id, raw, compress_type in rows:
            if mail_id in bodies:
                continue
            bodies[mail_id] = decode_body(raw, compress_type)
    return bodies


def migrate_target(conn: sqlite3.Connection) -> None:
    conn.executescript(SCHEMA_SQL)


def index_imported_message(conn: sqlite3.Connection, version: int, fields: tuple) -> None:
    if version < 41:
        conn.execute("DELETE FROM search_index WHERE message_id=?", fields[:1])
        conn.execute(
            "INSERT INTO search_index(message_id,subject,body,sender,recipients,attachment_name)"
            " VALUES (?,?,?,?,?,'')", fields)
        return
    conn.execute("DELETE FROM search_message_rows WHERE message_id=?", fields[:1])
    rowid = conn.execute(
        "INSERT INTO search_message_rows(message_id) VALUES(?) RETURNING fts_rowid",
        fields[:1]).fetchone()[0]
    table = "search_index_legacy" if version >= 54 else "search_index"
    conn.execute(
        f"INSERT INTO {table}(rowid,message_id,subject,body,sender,recipients,attachment_name)"
        " VALUES (?,?,?,?,?,?,'')", (rowid, *fields))
    if version >= 54:
        conn.execute(
            "INSERT INTO startup_repair_progress(kind,cursor,completed)"
            " VALUES('search_positions_v2','',0)"
            " ON CONFLICT(kind) DO UPDATE SET cursor='',completed=0 WHERE completed=1"
        )

