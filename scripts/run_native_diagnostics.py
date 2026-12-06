"""等待 GUI 子系统可执行文件完成诊断，保留二进制身份和脱敏结果。"""
import argparse
import hashlib
import json
import subprocess
import sys
import tempfile
import uuid
from datetime import datetime, timezone
from pathlib import Path
from release_identity import verify_release
sys.stdout.reconfigure(encoding="utf-8", errors="replace")
root=Path(__file__).resolve().parents[1]
parser=argparse.ArgumentParser()
parser.add_argument("--exe",default="target/debug/mailbox-app.exe")
parser.add_argument("--account")
parser.add_argument("--folder")
parser.add_argument("--toast", action="store_true")
parser.add_argument("--existing-oauth-only", action="store_true")
args=parser.parse_args()
if args.toast and args.existing_oauth_only:
    parser.error("--existing-oauth-only requires a sync diagnostic")
exe=(root/args.exe).resolve()
binary=exe.read_bytes()
entry = "--diagnostic-toast" if args.toast else "--diagnostic-sync"
binary_sha256=hashlib.sha256(binary).hexdigest()
manifest={}
if exe != (root/"target/debug/mailbox-app.exe").resolve():
    try:
        manifest=verify_release(root, exe, entry)
    except ValueError as error:
        raise SystemExit(f"Refusing unverified binary: {error}") from error
elif entry.encode() not in binary:
    raise SystemExit("Refusing debug binary without diagnostic entry point")
command=[str(exe),entry]
if args.existing_oauth_only:
    # 优化构建可能把参数比较展开为指令，回执字段名仍作为数据内嵌。
    if b"oauthRefreshDisabled" not in binary:
        raise SystemExit("Refusing binary without existing-OAuth-only diagnostic support")
    command.append("--diagnostic-existing-oauth-only")
if args.account:
    command.append("--account="+str(uuid.UUID(args.account)))
if args.folder:
    command.append("--folder="+str(uuid.UUID(args.folder)))
records=[]
oauth_refresh_disabled = False
allowed={"accountId","stage","at","elapsedMs","errorCode","inserted","protocol","status"}
reconciliation_keys = ("qresync", "verifiedFull", "legacy", "skipped", "failed")


def sanitize_record(record):
    sanitized = {key: value for key, value in record.items() if key in allowed}
    reconciliation = record.get("imapReconciliation")
    if isinstance(reconciliation, dict) and all(
        type(reconciliation.get(key)) is int and reconciliation[key] >= 0
        for key in reconciliation_keys
    ):
        sanitized["imapReconciliation"] = {key: reconciliation[key] for key in reconciliation_keys}
    return sanitized


receipt_dir=root/"artifacts"/"reliability"
receipt_dir.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix="native-run-", dir=receipt_dir) as temporary:
    native_receipt=Path(temporary)/"result.json"
    if not args.toast and ("--diagnostic-receipt" in manifest.get("capabilities", []) or b"--diagnostic-receipt=" in binary):
        command.append(f"--diagnostic-receipt={native_receipt}")
    result=subprocess.run(command,cwd=root,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,encoding="utf-8",errors="replace",timeout=1800)
    for line in result.stdout.splitlines():
        try:
            value=json.loads(line)
            if isinstance(value,dict) and ("accountId" in value or value.get("stage")=="notification_probe"):
                records.append(sanitize_record(value))
        except json.JSONDecodeError:
            pass
    if native_receipt.is_file():
        try:
            payload=json.loads(native_receipt.read_text(encoding="utf-8"))
            if payload.get("remoteWrites") is False:
                oauth_refresh_disabled = payload.get("oauthRefreshDisabled") is True
                records=[record for record in records if "status" not in record]
                records.extend(sanitize_record(record) for record in payload.get("results",[]) if isinstance(record,dict) and "accountId" in record)
        except (OSError, AttributeError, json.JSONDecodeError):
            pass
for record in records:
    print(json.dumps(record,ensure_ascii=True),flush=True)
final_records=[record for record in records if "status" in record]
oauth_mode_confirmed = not args.existing_oauth_only or oauth_refresh_disabled
passed=oauth_mode_confirmed and bool(final_records) and result.returncode==0 and all(record["status"] in ("completed","accepted") for record in final_records)
stamp=datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
out=receipt_dir/f"native-{stamp}.json"
out.write_text(json.dumps({"as_of":stamp,"build_id":manifest.get("build_id"),"source_sha256":manifest.get("source_sha256"),"binary_sha256":binary_sha256,"exit_code":result.returncode,"passed":passed,"oauth_refresh_disabled":oauth_refresh_disabled,"records":records},ensure_ascii=True,indent=2),encoding="utf-8")
print(f"native_exit={result.returncode} accounts_or_probes={len(final_records)} passed={passed} receipt={out.name}")
sys.exit(result.returncode or (0 if passed else 2))
