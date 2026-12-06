import argparse
import atexit
import ctypes
import getpass
import re
import sqlite3
import sys
from contextlib import contextmanager, suppress
from ctypes import wintypes
from dataclasses import dataclass
from functools import cache
from pathlib import Path


APP_NAME = "mailbox"
SERVICE_NAME = "mailbox"
VALID_KINDS = {
    "imap_password",
    "smtp_password",
    "oauth_refresh",
    "oauth_access",
    "db_passphrase",
    "app_lock",
    "llm_api_key",
    "temp_email_jwt",
}

CRED_TYPE_GENERIC = 1
CRED_PERSIST_LOCAL_MACHINE = 2
ERROR_NOT_FOUND = 1168
MAX_CHUNKS = 64
CHUNK_PREFIX = "mailbox-chunked:"
CHUNK_SLOTS = ("", "a/", "b/")
MUTEX_PREFIX = r"Global\Mailbox.CredentialStore.v2."


class FILETIME(ctypes.Structure):
    _fields_ = [
        ("dwLowDateTime", wintypes.DWORD),
        ("dwHighDateTime", wintypes.DWORD),
    ]


class CREDENTIAL(ctypes.Structure):
    _fields_ = [
        ("Flags", wintypes.DWORD),
        ("Type", wintypes.DWORD),
        ("TargetName", wintypes.LPWSTR),
        ("Comment", wintypes.LPWSTR),
        ("LastWritten", FILETIME),
        ("CredentialBlobSize", wintypes.DWORD),
        ("CredentialBlob", ctypes.POINTER(wintypes.BYTE)),
        ("Persist", wintypes.DWORD),
        ("AttributeCount", wintypes.DWORD),
        ("Attributes", wintypes.LPVOID),
        ("TargetAlias", wintypes.LPWSTR),
        ("UserName", wintypes.LPWSTR),
    ]


class TOKEN_USER(ctypes.Structure):
    _fields_ = [("Sid", wintypes.LPVOID), ("Attributes", wintypes.DWORD)]


class SECURITY_ATTRIBUTES(ctypes.Structure):
    _fields_ = [
        ("nLength", wintypes.DWORD),
        ("lpSecurityDescriptor", wintypes.LPVOID),
        ("bInheritHandle", wintypes.BOOL),
    ]


PCREDENTIAL = ctypes.POINTER(CREDENTIAL)
PPCREDENTIAL = ctypes.POINTER(PCREDENTIAL)

if sys.platform == "win32":
    advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)
    advapi32.CredWriteW.argtypes = [PCREDENTIAL, wintypes.DWORD]
    advapi32.CredWriteW.restype = wintypes.BOOL
    advapi32.CredReadW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, PPCREDENTIAL]
    advapi32.CredReadW.restype = wintypes.BOOL
    advapi32.CredDeleteW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD]
    advapi32.CredDeleteW.restype = wintypes.BOOL
    advapi32.CredFree.argtypes = [wintypes.LPVOID]
    advapi32.CredFree.restype = None
    advapi32.OpenProcessToken.argtypes = [
        wintypes.HANDLE, wintypes.DWORD, ctypes.POINTER(wintypes.HANDLE)
    ]
    advapi32.OpenProcessToken.restype = wintypes.BOOL
    advapi32.GetTokenInformation.argtypes = [
        wintypes.HANDLE, ctypes.c_int, wintypes.LPVOID, wintypes.DWORD,
        ctypes.POINTER(wintypes.DWORD),
    ]
    advapi32.GetTokenInformation.restype = wintypes.BOOL
    advapi32.ConvertSidToStringSidW.argtypes = [wintypes.LPVOID, ctypes.POINTER(wintypes.LPWSTR)]
    advapi32.ConvertSidToStringSidW.restype = wintypes.BOOL
    advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW.argtypes = [
        wintypes.LPCWSTR, wintypes.DWORD, ctypes.POINTER(wintypes.LPVOID),
        ctypes.POINTER(wintypes.DWORD),
    ]
    advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW.restype = wintypes.BOOL

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.GetCurrentProcess.argtypes = []
    kernel32.GetCurrentProcess.restype = wintypes.HANDLE
    kernel32.LocalFree.argtypes = [wintypes.HLOCAL]
    kernel32.LocalFree.restype = wintypes.HLOCAL
    kernel32.CreateMutexW.argtypes = [
        ctypes.POINTER(SECURITY_ATTRIBUTES), wintypes.BOOL, wintypes.LPCWSTR
    ]
    kernel32.CreateMutexW.restype = wintypes.HANDLE
    kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel32.WaitForSingleObject.restype = wintypes.DWORD
    kernel32.ReleaseMutex.argtypes = [wintypes.HANDLE]
    kernel32.ReleaseMutex.restype = wintypes.BOOL
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL


@dataclass(frozen=True)
class Account:
    account_id: str
    email: str
    protocol: str
    status: str
    read_only: bool
    allow_automated_tests: bool
    allow_read_tests: bool
    allow_write_tests: bool
    allow_self_send_tests: bool
    temporary: bool
    skip_credentials: bool


def default_config_dir() -> Path:
    return Path.home() / ".config" / APP_NAME


def target_name(account_id: str, kind: str) -> str:
    return f"{SERVICE_NAME}/{account_id}/{kind}"


def windows_error() -> OSError:
    code = ctypes.get_last_error()
    return ctypes.WinError(code)


def _current_user_sid() -> str:
    token_query = 0x0008
    token_user = 1
    insufficient_buffer = 122
    token = wintypes.HANDLE()
    if not advapi32.OpenProcessToken(kernel32.GetCurrentProcess(), token_query, ctypes.byref(token)):
        raise windows_error()
    try:
        needed = wintypes.DWORD()
        if not advapi32.GetTokenInformation(token, token_user, None, 0, ctypes.byref(needed)):
            if ctypes.get_last_error() != insufficient_buffer:
                raise windows_error()
        if needed.value < ctypes.sizeof(TOKEN_USER):
            raise OSError("Invalid Windows TokenUser information")
        user = ctypes.create_string_buffer(needed.value)
        if not advapi32.GetTokenInformation(token, token_user, user, len(user), ctypes.byref(needed)):
            raise windows_error()
        sid = wintypes.LPWSTR()
        if not advapi32.ConvertSidToStringSidW(TOKEN_USER.from_buffer(user).Sid, ctypes.byref(sid)):
            raise windows_error()
        try:
            return sid.value
        finally:
            kernel32.LocalFree(sid)
    finally:
        kernel32.CloseHandle(token)


@cache
def _credential_mutex() -> int:
    if sys.platform != "win32":
        raise OSError("Windows Credential Manager is only available on Windows")
    sid = _current_user_sid()
    descriptor = wintypes.LPVOID()
    sddl = f"D:P(A;;GA;;;{sid})"
    if not advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW(
        sddl, 1, ctypes.byref(descriptor), None
    ):
        raise windows_error()
    try:
        attributes = SECURITY_ATTRIBUTES(ctypes.sizeof(SECURITY_ATTRIBUTES), descriptor, False)
        handle = kernel32.CreateMutexW(ctypes.byref(attributes), False, MUTEX_PREFIX + sid)
        if not handle:
            raise windows_error()
    finally:
        kernel32.LocalFree(descriptor)
    atexit.register(kernel32.CloseHandle, handle)
    return handle


@contextmanager
def _credential_lock():
    handle = _credential_mutex()
    result = kernel32.WaitForSingleObject(handle, 15_000)
    if result == 0x102:  # WAIT_TIMEOUT
        raise TimeoutError("Timed out waiting for the Windows credential store lock")
    if result not in (0, 0x80):  # WAIT_OBJECT_0 / WAIT_ABANDONED
        raise windows_error()
    try:
        yield
    finally:
        kernel32.ReleaseMutex(handle)


def _write_raw(target: str, username: str, secret: str) -> None:
    data = secret.encode("utf-16-le")
    if len(data) > 5 * 512:
        raise ValueError("Windows Credential Manager generic secret must be <= 2560 bytes")
    blob = (wintypes.BYTE * len(data)).from_buffer_copy(data)
    credential = CREDENTIAL(
        Flags=0,
        Type=CRED_TYPE_GENERIC,
        TargetName=target,
        Comment="mailbox credential; secret is stored in Windows Credential Manager",
        CredentialBlobSize=len(data),
        CredentialBlob=ctypes.cast(blob, ctypes.POINTER(wintypes.BYTE)),
        Persist=CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount=0,
        Attributes=None,
        TargetAlias=None,
        UserName=username,
    )
    if not advapi32.CredWriteW(ctypes.byref(credential), 0):
        raise windows_error()


def _read_raw(target: str) -> str | None:
    pointer = PCREDENTIAL()
    if advapi32.CredReadW(target, CRED_TYPE_GENERIC, 0, ctypes.byref(pointer)):
        try:
            credential = pointer.contents
            return ctypes.string_at(
                credential.CredentialBlob, credential.CredentialBlobSize
            ).decode("utf-16-le")
        finally:
            advapi32.CredFree(pointer)
    error = ctypes.get_last_error()
    if error == ERROR_NOT_FOUND:
        return None
    raise ctypes.WinError(error)


def _delete_raw(target: str) -> bool:
    if advapi32.CredDeleteW(target, CRED_TYPE_GENERIC, 0):
        return True
    error = ctypes.get_last_error()
    if error == ERROR_NOT_FOUND:
        return False
    raise ctypes.WinError(error)


def _manifest(value: str | None) -> tuple[int, int] | None:
    if value is None or not value.startswith(CHUNK_PREFIX):
        return None
    if value.startswith(f"{CHUNK_PREFIX}v1:"):
        count_text = value.removeprefix(f"{CHUNK_PREFIX}v1:")
        if not re.fullmatch(r"\+?[0-9]+", count_text) or not (count := int(count_text)):
            return None
        if count <= MAX_CHUNKS:
            return 0, count
    elif not value.startswith(f"{CHUNK_PREFIX}v2:"):
        return None
    else:
        match = re.fullmatch(r"mailbox-chunked:v2:([ab]):([0-9]+)", value)
        if match and 1 <= (count := int(match[2])) <= MAX_CHUNKS:
            return {"a": 1, "b": 2}[match[1]], count
    raise ValueError("Invalid credential chunk manifest")


def read_secret(target: str) -> str | None:
    with _credential_lock():
        value = _read_raw(target)
        manifest = _manifest(value)
        if manifest is None:
            return value
        slot, count = manifest
        parts = []
        for index in range(count):
            part = _read_raw(f"{target}/{CHUNK_SLOTS[slot]}c{index}")
            if part is None:
                raise ValueError(f"Missing credential chunk {index}/{count}")
            parts.append(part)
        return "".join(parts)


def credential_exists(target: str) -> bool:
    with _credential_lock():
        return _read_raw(target) is not None


def _indexed_chunk_counts(target: str) -> list[int]:
    value = _read_raw(f"{target}/chunks")
    if value is None:
        return [0, 0, 0]
    if re.fullmatch(r"[0-9]{1,2}:[0-9]{1,2}:[0-9]{1,2}", value):
        counts = [int(part) for part in value.split(":")]
        if max(counts) <= MAX_CHUNKS:
            return counts
    raise ValueError("Invalid credential chunk cleanup index")


def _write_chunk_counts(target: str, username: str, counts: list[int]) -> None:
    _write_raw(f"{target}/chunks", username, ":".join(map(str, counts)))


def _delete_chunks(target: str, counts: list[int], username: str, keep_slot: int = 0) -> bool:
    removed = False
    for slot, (folder, count) in enumerate(zip(CHUNK_SLOTS, counts)):
        start = int(keep_slot != 0 and slot == keep_slot)
        for index in range(start, count):
            removed = _delete_raw(f"{target}/{folder}c{index}") or removed
    if keep_slot:
        kept = [int(slot == keep_slot) for slot in range(len(CHUNK_SLOTS))]
        if kept != counts:
            _write_chunk_counts(target, username, kept)
        return removed
    return _delete_raw(f"{target}/chunks") or removed


def write_secret(target: str, username: str, secret: str) -> None:
    if len(secret.encode("utf-16-le")) > 2560:
        raise ValueError("Windows Credential Manager generic secret must be <= 2560 bytes")
    with _credential_lock():
        indexed = _indexed_chunk_counts(target)
        counts = indexed.copy()
        active = _manifest(_read_raw(target))
        if active is not None:
            slot, count = active
            counts[slot] = max(counts[slot], count)
        keep_slot = (2 if active and active[0] == 1 else 1) if secret.startswith(CHUNK_PREFIX) else 0
        if keep_slot:
            counts[keep_slot] = max(counts[keep_slot], 1)
        if counts != indexed:
            _write_chunk_counts(target, username, counts)
        if keep_slot:
            folder = CHUNK_SLOTS[keep_slot]
            _write_raw(f"{target}/{folder}c0", username, secret)
            secret = f"{CHUNK_PREFIX}v2:{folder[0]}:1"
        _write_raw(target, username, secret)
        # 主条目已提交。清理失败时保留索引，供后续写入或删除重试。
        if any(counts):
            with suppress(OSError):
                _delete_chunks(target, counts, username, keep_slot)


def delete_secret(target: str) -> bool:
    with _credential_lock():
        try:
            counts = _indexed_chunk_counts(target)
            active = _manifest(_read_raw(target))
            if active is not None:
                slot, count = active
                counts[slot] = max(counts[slot], count)
        except ValueError:
            counts = [MAX_CHUNKS] * len(CHUNK_SLOTS)
        if any(counts[1:]):
            _write_chunk_counts(target, "mailbox", counts)
        removed = _delete_raw(target)
        counts[0] = MAX_CHUNKS  # 兼容旧写入中断后未被索引的历史分片。
        return _delete_chunks(target, counts, "mailbox") or removed


def load_policies(config_dir: Path) -> dict:
    settings_file = config_dir / "settings.json"
    if not settings_file.exists():
        return {}
    import json

    with settings_file.open("r", encoding="utf-8") as file:
        settings = json.load(file)
    policies = settings.get("account_policies", {})
    return policies if isinstance(policies, dict) else {}


def load_accounts(config_dir: Path) -> list[Account]:
    db_path = config_dir / "mailbox.sqlite"
    if not db_path.exists():
        raise SystemExit(f"数据库不存在：{db_path}")
    policies = load_policies(config_dir)
    conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    try:
        rows = conn.execute(
            "SELECT id, email, protocol, status FROM accounts ORDER BY email"
        ).fetchall()
    finally:
        conn.close()
    accounts = []
    for account_id, email, protocol, status in rows:
        policy = policies.get(email, {})
        accounts.append(
            Account(
                account_id=account_id,
                email=email,
                protocol=protocol,
                status=status,
                read_only=bool(policy.get("read_only", False)),
                allow_automated_tests=bool(policy.get("allow_automated_tests", False)),
                allow_read_tests=bool(policy.get("allow_read_tests", policy.get("allow_automated_tests", False))),
                allow_write_tests=bool(policy.get("allow_write_tests", policy.get("allow_automated_tests", False))),
                allow_self_send_tests=bool(policy.get("allow_self_send_tests", False)),
                temporary=bool(policy.get("temporary", False)),
                skip_credentials=bool(policy.get("skip_credentials", False)),
            )
        )
    return accounts


def find_account(config_dir: Path, email: str) -> Account:
    matches = [account for account in load_accounts(config_dir) if account.email == email]
    if not matches:
        raise SystemExit(f"未找到账号：{email}")
    return matches[0]


def validate_kind(kind: str) -> str:
    if kind not in VALID_KINDS:
        raise SystemExit(f"不支持的凭据类型：{kind}")
    return kind


def ensure_writable_account(account: Account, allow_read_only: bool) -> None:
    if account.read_only and not allow_read_only:
        raise SystemExit(
            f"{account.email} 标记为只读。若只想预置凭据，需显式传入 --allow-read-only-account。"
        )


def ensure_delete_allowed(account: Account, allow_read_only: bool) -> None:
    if account.read_only and not allow_read_only:
        raise SystemExit(
            f"{account.email} 标记为只读。删除其凭据需显式传入 --allow-read-only-account。"
        )


def ensure_credential_allowed(account: Account) -> None:
    if account.skip_credentials:
        raise SystemExit(f"{account.email} 已配置 skip_credentials=true，不录入凭据。")


def prompt_secret(label: str, confirm: bool) -> str:
    secret = getpass.getpass(f"{label}: ")
    if not secret:
        raise SystemExit("输入为空，已取消")
    if confirm:
        repeated = getpass.getpass("再次输入确认: ")
        if secret != repeated:
            raise SystemExit("两次输入不一致，已取消")
    return secret


def command_list(args) -> None:
    accounts = load_accounts(args.config_dir)
    kinds = args.kind or ["imap_password", "smtp_password"]
    print("账号凭据状态（只显示是否存在，不显示 secret）：")
    for account in accounts:
        flags = []
        if account.read_only:
            flags.append("read_only")
        if account.temporary:
            flags.append("temporary")
        if account.skip_credentials:
            flags.append("skip_credentials")
        if account.allow_automated_tests:
            flags.append("testable")
        if account.allow_read_tests:
            flags.append("read_tests")
        if account.allow_write_tests:
            flags.append("write_tests")
        if account.allow_self_send_tests:
            flags.append("self_send_tests")
        suffix = f" [{', '.join(flags)}]" if flags else ""
        states = []
        for kind in kinds:
            validate_kind(kind)
            exists = credential_exists(target_name(account.account_id, kind))
            states.append(f"{kind}={'set' if exists else 'missing'}")
        print(f"- {account.email} ({account.protocol}, {account.status}){suffix}: {', '.join(states)}")


def command_set(args) -> None:
    kind = validate_kind(args.kind)
    account = find_account(args.config_dir, args.account)
    ensure_credential_allowed(account)
    secret = prompt_secret(f"{account.email} {kind}", confirm=not args.no_confirm)
    write_secret(target_name(account.account_id, kind), account.email, secret)
    print(f"已写入：{account.email} {kind} -> {target_name(account.account_id, kind)}")


def command_set_mail(args) -> None:
    account = find_account(args.config_dir, args.account)
    ensure_credential_allowed(account)
    if account.temporary:
        raise SystemExit(f"{account.email} 是临时邮箱，不应写入 IMAP/SMTP 授权码")
    secret = prompt_secret(f"{account.email} IMAP/SMTP 授权码", confirm=not args.no_confirm)
    for kind in ("imap_password", "smtp_password"):
        write_secret(target_name(account.account_id, kind), account.email, secret)
        print(f"已写入：{account.email} {kind} -> {target_name(account.account_id, kind)}")


def command_delete(args) -> None:
    kind = validate_kind(args.kind)
    account = find_account(args.config_dir, args.account)
    ensure_delete_allowed(account, args.allow_read_only_account)
    removed = delete_secret(target_name(account.account_id, kind))
    state = "已删除" if removed else "不存在"
    print(f"{state}：{account.email} {kind}")


def command_self_test(args) -> None:
    target = f"{SERVICE_NAME}/self-test/credential_config"
    write_secret(target, "self-test", "temporary-secret")
    if not credential_exists(target):
        raise SystemExit("self-test 写入后未读到凭据")
    if not delete_secret(target):
        raise SystemExit("self-test 删除失败")
    if credential_exists(target):
        raise SystemExit("self-test 删除后仍存在凭据")
    print("self-test 通过")


def main() -> None:
    parser = argparse.ArgumentParser(description="写入或检查 mailbox 的 Windows Credential Manager 凭据")
    parser.add_argument("--config-dir", type=Path, default=default_config_dir())
    subparsers = parser.add_subparsers(dest="command", required=True)

    list_parser = subparsers.add_parser("list", help="列出账号凭据是否已写入")
    list_parser.add_argument("--kind", action="append", help="筛选凭据类型，可重复传入")
    list_parser.set_defaults(func=command_list)

    set_parser = subparsers.add_parser("set", help="为单个账号写入单个凭据")
    set_parser.add_argument("--account", required=True)
    set_parser.add_argument("--kind", required=True)
    set_parser.add_argument("--allow-read-only-account", action="store_true")
    set_parser.add_argument("--no-confirm", action="store_true")
    set_parser.set_defaults(func=command_set)

    set_mail_parser = subparsers.add_parser("set-mail", help="为账号同时写入 IMAP 与 SMTP 授权码")
    set_mail_parser.add_argument("--account", required=True)
    set_mail_parser.add_argument("--allow-read-only-account", action="store_true")
    set_mail_parser.add_argument("--no-confirm", action="store_true")
    set_mail_parser.set_defaults(func=command_set_mail)

    delete_parser = subparsers.add_parser("delete", help="删除单个账号的单个凭据")
    delete_parser.add_argument("--account", required=True)
    delete_parser.add_argument("--kind", required=True)
    delete_parser.add_argument("--allow-read-only-account", action="store_true")
    delete_parser.set_defaults(func=command_delete)

    self_test_parser = subparsers.add_parser("self-test", help="写入并删除临时测试凭据")
    self_test_parser.set_defaults(func=command_self_test)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
