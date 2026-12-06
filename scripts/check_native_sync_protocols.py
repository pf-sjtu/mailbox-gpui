"""验证正式程序的收信诊断覆盖 POP3 和 JMAP，且不会误报成功。"""

from contextlib import closing
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
from uuid import uuid4

from release_identity import verify_release, write_json


def diagnose(exe: Path, home: Path, name: str, account: str | None = None) -> dict:
    receipt = home / f"{name}.json"
    args = [str(exe), "--diagnostic-sync", "--diagnostic-existing-oauth-only",
            f"--diagnostic-receipt={receipt}"]
    if account:
        args.append(f"--account={account}")
    run = subprocess.run(
        args, cwd=home, env={**os.environ, "USERPROFILE": str(home), "HOME": str(home)},
        capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW, timeout=30, check=False,
    )
    if run.returncode or not receipt.is_file():
        raise RuntimeError(f"诊断未生成回执，退出码 {run.returncode}")
    result = json.loads(receipt.read_text(encoding="utf-8"))
    if result["remoteWrites"] is not False or result["oauthRefreshDisabled"] is not True:
        raise RuntimeError("诊断未确认远端只读和禁用凭据续期")
    return result


def seed(profile: Path, accounts: dict[str, str]) -> None:
    with closing(sqlite3.connect(profile / "mailbox.sqlite")) as store, store:
        store.executemany("""
            INSERT INTO accounts (id, email, display_name, protocol, auth_type, status)
            VALUES (?, ?, ?, ?, 'Password', 'needs_auth')
        """, [(account, f"{protocol}@example.invalid", protocol, protocol)
              for protocol, account in accounts.items()])
        store.execute("""
            INSERT INTO account_server_configs (
                account_id, source, domain, incoming_host, incoming_port, incoming_security,
                outgoing_host, outgoing_port, outgoing_security, auth_hint
            ) VALUES (?, 'manual', 'example.invalid', '127.0.0.1', 995, 'ssl',
                      '127.0.0.1', 465, 'ssl', 'password')
        """, (accounts["Pop3Smtp"],))


def check(result: dict, accounts: dict[str, str], errors: dict[str, str]) -> dict:
    expected = sorted((account, protocol, errors[protocol]) for protocol, account in accounts.items())
    records = result["results"]
    actual = sorted((row["accountId"], row["protocol"], row["errorCode"]) for row in records)
    return {
        "expected": sorted(accounts),
        "recorded": [{key: row[key] for key in ("protocol", "status", "errorCode")} for row in records],
        "passed": actual == expected and all(
            row["status"] == "failed" and row["inserted"] == 0 for row in records
        ),
    }


def main() -> int:
    root = Path(__file__).resolve().parents[1]
    executable = root / "target/release/mailbox-app.exe"
    manifest = verify_release(root, executable, "--diagnostic-sync")
    scratch = root / "tmp"
    scratch.mkdir(exist_ok=True)
    accounts = {protocol: str(uuid4()) for protocol in ("Pop3Smtp", "Jmap")}
    errors = {"Pop3Smtp": "IMAP_CREDENTIAL_MISSING", "Jmap": "JMAP_SERVER_CONFIG_MISSING"}
    with TemporaryDirectory(prefix="diagnostic-protocols-", dir=scratch) as folder:
        home = Path(folder)
        assert diagnose(executable, home, "initialize")["results"] == []
        profile = home / ".config/mailbox"
        seed(profile, accounts)
        cases = {"all": check(diagnose(executable, home, "all"), accounts, errors)}
        for protocol, account in accounts.items():
            cases[protocol] = check(
                diagnose(executable, home, protocol, account), {protocol: account}, errors
            )
        with closing(sqlite3.connect((profile / "mailbox.sqlite").as_uri() + "?mode=ro", uri=True)) as store:
            statuses = dict(store.execute("SELECT id,status FROM accounts"))
        status_unchanged = statuses == dict.fromkeys(accounts.values(), "needs_auth")
    passed = status_unchanged and all(case["passed"] for case in cases.values())
    receipt = {"as_of": datetime.now(timezone.utc).isoformat(), "build_id": manifest["build_id"],
               "cases": cases, "status_unchanged": status_unchanged, "passed": passed}
    write_json(root / f"artifacts/reliability/diagnostic-protocols-{manifest['build_id'][:8]}.json", receipt)
    print(json.dumps(receipt, ensure_ascii=True))
    return 0 if passed else 1


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main())
