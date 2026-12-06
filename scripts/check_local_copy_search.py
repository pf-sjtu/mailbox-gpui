"""验证真实库隔离副本的本地复制和全文检索，不连接邮件服务。"""

from contextlib import closing
from hashlib import file_digest
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import perf_counter

from release_identity import write_json


ROOT = Path(__file__).resolve().parents[1]
TEST = "tests::real_copy_search::local_copy_search_survives_reopen_on_real_snapshot"

INDEX_CONTENT = """
    SELECT f.subject, f.body, f.sender, f.recipients, f.attachment_name
    FROM search_message_rows AS idx JOIN search_index AS f ON f.rowid = idx.fts_rowid
    WHERE idx.message_id = ? ORDER BY idx.fts_rowid
"""


def fingerprint(path):
    if not path.is_file():
        return None
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def choose_source(connection, policies):
    rows = connection.execute("""
        SELECT m.id, a.email, m.snippet, f.subject, f.sender,
               substr(f.body, 1, 8192), f.recipients, f.attachment_name
        FROM messages AS m JOIN accounts AS a ON a.id = m.account_id
        JOIN search_message_rows AS idx ON idx.message_id = m.id
        JOIN search_index AS f ON f.rowid = idx.fts_rowid
        WHERE lower(a.status) = 'active' AND length(f.body) > 100
          AND length(f.recipients) > 4
        ORDER BY (length(f.attachment_name) > 0) DESC, m.rowid DESC LIMIT 512
    """)
    for message, email, snippet, subject, sender, body, recipients, attachments in rows:
        policy = policies.get(email.lower(), policies.get(email, {}))
        if policy.get("read_only") and not policy.get("allow_write_tests"):
            continue
        visible_text = " ".join(value or "" for value in (snippet, subject, sender, recipients, attachments))
        visible_words = set(re.findall(r"[A-Za-z0-9]+", visible_text.lower()))
        body_term = next((word for word in re.findall(r"\b[a-z]{8,32}\b", body.lower())
                          if word not in visible_words), None)
        recipient_term = re.search(r"\b[A-Za-z0-9]{4,32}\b", recipients)
        attachment_term = re.search(r"\b[A-Za-z0-9]{4,32}\b", attachments or "")
        if body_term and recipient_term:
            return dict(source=message, body_term=body_term,
                        recipient_term=recipient_term[0],
                        attachment_term=attachment_term[0] if attachment_term else None)
    raise RuntimeError("未找到有正文和收件人索引且允许本地复制的样本")


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    source = Path.home() / ".config/mailbox"
    watched = [source / name for name in ("settings.json", "mailbox.sqlite", "mailbox.sqlite-wal")]
    before = [fingerprint(path) for path in watched]
    assert before[0] and before[1], "缺少原始资料"
    started = perf_counter()
    scratch = ROOT / "tmp"
    scratch.mkdir(exist_ok=True)
    with TemporaryDirectory(prefix="mailbox-copy-search-", dir=scratch) as folder:
        work = Path(folder)
        destination = work / "mailbox.sqlite"
        settings = json.loads(watched[0].read_text(encoding="utf-8"))
        policies = settings.get("account_policies", {})
        (work / "account-policies.json").write_text(json.dumps(policies), encoding="utf-8")
        with closing(sqlite3.connect(watched[1].as_uri() + "?mode=ro", uri=True)) as reader, \
             closing(sqlite3.connect(destination)) as database:
            reader.backup(database)
            schema = database.execute("SELECT max(version) FROM schema_migrations").fetchone()[0]
            attachment_rows = database.execute("SELECT count(*) FROM search_index WHERE length(attachment_name) > 0").fetchone()[0]
            fixture = choose_source(database, policies)
            original_index = database.execute(INDEX_CONTENT, (fixture["source"],)).fetchall()
            queue_before = database.execute("SELECT count(*) FROM outbox_operations").fetchone()[0]
        (work / "copy-search-input.json").write_text(json.dumps(fixture), encoding="utf-8")
        with (work / "test.log").open("w", encoding="utf-8") as log:
            result = subprocess.run(
                ["cargo", "test", "-p", "mailbox-app", "--bin", "mailbox-app", TEST,
                 "--", "--ignored", "--exact"],
                cwd=ROOT,
                env={**os.environ, "MAILBOX_COPY_SEARCH_FIXTURE": str(work)},
                stdout=log,
                stderr=subprocess.STDOUT,
                timeout=600,
                check=False,
            )
        log_lines = (work / "test.log").read_text(encoding="utf-8", errors="replace").splitlines()
        log_tail = [line for line in log_lines if "LNK4099" not in line][-25:]
        print("\n".join(log_tail))
        result.check_returncode()
        copied = (work / "receipt-id.txt").read_text(encoding="utf-8")
        with closing(sqlite3.connect(destination.as_uri() + "?mode=ro", uri=True)) as database:
            assert original_index and database.execute(INDEX_CONTENT, (copied,)).fetchall() == original_index
            assert database.execute(INDEX_CONTENT, (fixture["source"],)).fetchall() == original_index
            assert database.execute("SELECT count(*) FROM outbox_operations").fetchone()[0] == queue_before
    assert [fingerprint(path) for path in watched] == before, "本机原始资料摘要在观测期间变化"
    fields = ["body", "recipients"]
    if fixture["attachment_term"]:
        fields.append("attachment_name")
    receipt = {
        "source_schema": schema,
        "reopened_scoped_hits": fields,
        "source_attachment_index_rows": attachment_rows,
        "index_fields_match": True,
        "source_envelope_unchanged": True,
        "outbox_count_unchanged": True,
        "original_database_and_settings_unchanged": True,
        "elapsed_ms": round((perf_counter() - started) * 1000),
    }
    artifact = ROOT / "artifacts/reliability/real-local-copy-search.json"
    artifact.parent.mkdir(parents=True, exist_ok=True)
    write_json(artifact, receipt)
    print(json.dumps(receipt, ensure_ascii=True))


if __name__ == "__main__":
    main()
