"""协议账户连通性探针：IMAP/SMTP/EWS/临时邮箱真实收发验证。"""

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from probe_common import (
    Account, TempAddress, account_flags, default_config_dir,
    email_domain, exchange_config, find_account, load_accounts,
    load_temp_addresses, login_username, server_config
)
from probe_probes import (
    probe_exchange, probe_imap, probe_smtp, probe_temp_address,
    send_self_exchange, send_self_smtp
)

def command_list(args) -> None:
    print("IMAP/SMTP accounts:")
    for account in load_accounts(args.config_dir):
        config = server_config(account)
        exchange = exchange_config(account)
        config_text = (
            f"imap={config.imap_host}:{config.imap_port}, smtp={config.smtp_host}:{config.smtp_port}"
            if config
            else "server_config=missing"
        )
        if account.protocol == "Exchange":
            config_text = (
                f"exchange={exchange.host}:{exchange.port}"
                if exchange
                else "exchange_config=missing"
            )
        username_text = "custom" if login_username(account) != account.email else "email"
        print(
            f"- {account.email}: protocol={account.protocol}, auth_type={account.auth_type}, "
            f"login_username={username_text}, flags=[{account_flags(account)}], {config_text}"
        )
    print("Cloudflare temp-email addresses:")
    addresses = load_temp_addresses(args.config_dir)
    if not addresses:
        print("- none; set MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES or run cloudflare_temp_email.py sync-addresses")
        return
    for address in addresses:
        print(
            f"- {address.address}: api={temp_email_base_url(args.config_dir) or 'missing'}, "
            f"domain={temp_email_domain(args.config_dir) or 'missing'}"
        )


def should_probe_account(account: Account) -> bool:
    return account.allow_read_tests and not account.skip_credentials and account.protocol == "ImapSmtp"


def command_probe(args) -> None:
    accounts = [find_account(args.config_dir, args.account)] if args.account else load_accounts(args.config_dir)
    failed = False
    for account in accounts:
        if args.all_readable and not should_probe_account(account):
            continue
        print(f"[{account.email}]")
        if account.auth_type == "OAuth2":
            print("  SKIP oauth2: OAuth2 probe 尚未实现")
            continue
        config = server_config(account)
        if config is None:
            print("  SKIP server config missing; use MAILBOX_ACCOUNT_<EMAIL>_* env overrides")
            continue
        imap_ok, imap_detail = probe_imap(account, config, args.timeout_secs)
        print(f"  IMAP {'OK' if imap_ok else 'FAIL'}: {imap_detail}")
        if not imap_ok:
            failed = True
        if args.smtp or (args.all_readable and account.allow_write_tests):
            smtp_ok, smtp_detail = probe_smtp(account, config, args.timeout_secs)
            print(f"  SMTP {'OK' if smtp_ok else 'SKIP/FAIL'}: {smtp_detail}")
            if not smtp_ok and account.allow_write_tests:
                failed = True
        if args.send_self:
            if not account.allow_self_send_tests:
                print("  SEND_SELF SKIP: account policy does not allow send tests")
            else:
                send_ok, send_detail = send_self_smtp(account, config, args.timeout_secs)
                print(f"  SEND_SELF {'OK' if send_ok else 'FAIL'}: {send_detail}")
                if not send_ok:
                    failed = True
    if failed:
        raise SystemExit(1)


def command_probe_exchange(args) -> None:
    account = find_account(args.config_dir, args.account)
    if account.protocol != "Exchange":
        raise SystemExit(f"{account.email} is not Exchange")
    config = exchange_config(account)
    if config is None:
        raise SystemExit("Exchange config missing")
    print(f"[{account.email}]")
    ok, detail = probe_exchange(account, config, args.timeout_secs)
    print(f"  EWS {'OK' if ok else 'FAIL'}: {detail}")
    if not ok:
        raise SystemExit(1)
    if args.send_self:
        send_ok, send_detail = send_self_exchange(account, config, args.timeout_secs)
        print(f"  EWS_SEND_SELF {'OK' if send_ok else 'FAIL'}: {send_detail}")
        if not send_ok:
            raise SystemExit(1)


def command_probe_temp(args) -> None:
    addresses = [TempAddress(args.address.lower())] if args.address else load_temp_addresses(args.config_dir)
    if not addresses:
        raise SystemExit("没有临时邮箱地址；先配置 MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES 或 sync-addresses")
    failed = False
    for address in addresses:
        print(f"[{address.address}]")
        ok, detail = probe_temp_address(args.config_dir, address, args.timeout_secs, args.password)
        print(f"  TEMP_HTTP {'OK' if ok else 'FAIL'}: {detail}")
        if not ok:
            failed = True
    if failed:
        raise SystemExit(1)


def main() -> None:
    parser = argparse.ArgumentParser(description="用 keyring 中的授权码做真实账号只读协议探测")
    parser.add_argument("--config-dir", type=Path, default=default_config_dir())
    subparsers = parser.add_subparsers(dest="command", required=True)

    list_parser = subparsers.add_parser("list", help="列出账号和推导出的服务器配置")
    list_parser.set_defaults(func=command_list)

    probe_parser = subparsers.add_parser("probe", help="探测 IMAP 只读登录，可选 SMTP 登录")
    probe_parser.add_argument("--account")
    probe_parser.add_argument("--all-readable", action="store_true")
    probe_parser.add_argument("--smtp", action="store_true")
    probe_parser.add_argument("--send-self", action="store_true")
    probe_parser.add_argument("--timeout-secs", type=int, default=20)
    probe_parser.set_defaults(func=command_probe)

    exchange_parser = subparsers.add_parser("probe-exchange", help="探测 Exchange EWS，可选自发自收")
    exchange_parser.add_argument("--account", required=True)
    exchange_parser.add_argument("--send-self", action="store_true")
    exchange_parser.add_argument("--timeout-secs", type=int, default=20)
    exchange_parser.set_defaults(func=command_probe_exchange)

    temp_parser = subparsers.add_parser("probe-temp", help="探测 Cloudflare 临时邮箱 HTTP 读取")
    temp_parser.add_argument("--address")
    temp_parser.add_argument("--password")
    temp_parser.add_argument("--timeout-secs", type=int, default=20)
    temp_parser.set_defaults(func=command_probe_temp)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
