"""项目磁盘占用守卫。

子命令：
  scan [--notify]  统计 target/ 与 .tmp/ 占用（超限即提前停止计数），写状态文件；
                   --notify 时超限弹 Windows 通知（30 分钟内不重复）。
  hook --event session|post
                   供 Claude Code 钩子调用：只读状态文件和 C 盘剩余空间（毫秒级），
                   超限时输出警告。post 事件以退出码 2 把警告送回代理。
  install          注册每 10 分钟运行一次的计划任务（pythonw，无窗口）。
  uninstall        删除计划任务。

阈值可用环境变量覆盖：MAILBOX_DISK_LIMIT_GB（默认 60）、
MAILBOX_DISK_FREE_MIN_GB（默认 40）、MAILBOX_DISK_TARGET_DIRS_MAX（默认 3，不含 release）。
只用标准库。
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GB = 1024**3
TASK_NAME = r"Mailbox\DiskGuard"
STATE_DIR = Path(os.environ.get("LOCALAPPDATA", Path.home())) / "mailbox-disk-guard"
STATUS = STATE_DIR / "status.json"
STALE_SECONDS = 15 * 60
NOTIFY_GAP_SECONDS = 30 * 60
HOOK_GAP_SECONDS = 2 * 60


def limits() -> dict[str, float]:
    def num(name: str, default: float) -> float:
        try:
            return float(os.environ.get(name, default))
        except ValueError:
            return default

    return {
        "project_gb": num("MAILBOX_DISK_LIMIT_GB", 60),
        "free_min_gb": num("MAILBOX_DISK_FREE_MIN_GB", 40),
        "target_dirs_max": num("MAILBOX_DISK_TARGET_DIRS_MAX", 3),
    }


def tree_bytes(path: Path, budget: int) -> tuple[int, bool]:
    """累计目录字节数；超过 budget 立即返回 (已计数, True)，避免扫完海量小文件。"""
    total, stack = 0, [path]
    while stack:
        current = stack.pop()
        try:
            with os.scandir(current) as entries:
                for entry in entries:
                    try:
                        if entry.is_symlink():
                            continue
                        if entry.is_dir(follow_symlinks=False):
                            stack.append(Path(entry.path))
                        else:
                            # Windows 上 scandir 的 stat 来自目录枚举缓存，不额外打开文件
                            total += entry.stat(follow_symlinks=False).st_size
                    except OSError:
                        continue
        except OSError:
            continue
        if total > budget:
            return total, True
    return total, False


def extra_target_dirs() -> list[str]:
    target = ROOT / "target"
    if not target.is_dir():
        return []
    return sorted(p.name for p in target.iterdir() if p.is_dir() and p.name != "release")


def drive_free_gb() -> float:
    return shutil.disk_usage(ROOT).free / GB


def evaluate(project_gb: float | None, truncated: bool) -> dict:
    lim = limits()
    dirs = extra_target_dirs()
    free = drive_free_gb()
    reasons = []
    if project_gb is not None and project_gb > lim["project_gb"]:
        shown = f">{project_gb:.0f}" if truncated else f"{project_gb:.1f}"
        reasons.append(f"项目 target/+.tmp/ 占用 {shown} GB，上限 {lim['project_gb']:.0f} GB")
    if free < lim["free_min_gb"]:
        reasons.append(f"C 盘仅剩 {free:.1f} GB，下限 {lim['free_min_gb']:.0f} GB")
    if len(dirs) > lim["target_dirs_max"]:
        reasons.append(
            f"target/ 下有 {len(dirs)} 个非 release 输出目录（上限 {lim['target_dirs_max']:.0f}）：{', '.join(dirs)}"
        )
    return {
        "time": time.strftime("%Y-%m-%d %H:%M:%S %z"),
        "epoch": time.time(),
        "project_gb": None if project_gb is None else round(project_gb, 1),
        "truncated": truncated,
        "free_gb": round(free, 1),
        "target_dirs": dirs,
        "over": bool(reasons),
        "reasons": reasons,
    }


def read_json(path: Path) -> dict:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def write_json(path: Path, data: dict) -> None:
    STATE_DIR.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")


def toast(title: str, body: str) -> None:
    # WinRT 通知只在 Windows PowerShell 5.1 中可直接加载；CREATE_NO_WINDOW 防止闪窗抢焦点
    script = (
        "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType=WindowsRuntime] > $null;"
        "$x=[Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02);"
        "$t=$x.GetElementsByTagName('text');"
        f"$t.Item(0).AppendChild($x.CreateTextNode('{title}')) > $null;"
        f"$t.Item(1).AppendChild($x.CreateTextNode('{body}')) > $null;"
        "[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Microsoft.Windows.Shell.RunDialog')"
        ".Show([Windows.UI.Notifications.ToastNotification]::new($x))"
    )
    subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script],
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        timeout=30,
        check=False,
    )


def cmd_scan(notify: bool) -> int:
    budget = int(limits()["project_gb"] * GB)
    total, truncated = 0, False
    for sub in ("target", ".tmp"):
        used, cut = tree_bytes(ROOT / sub, budget - total)
        total += used
        if cut:
            truncated = True
            break
    status = evaluate(total / GB, truncated)
    previous = read_json(STATUS)
    status["last_notify"] = previous.get("last_notify", 0)
    if notify and status["over"] and time.time() - status["last_notify"] > NOTIFY_GAP_SECONDS:
        toast("Mailbox 项目磁盘超限", "；".join(status["reasons"]).replace("'", "’")[:220])
        status["last_notify"] = time.time()
    write_json(STATUS, status)
    print(json.dumps(status, ensure_ascii=False, indent=2))
    return 1 if status["over"] else 0


def cmd_hook(event: str) -> int:
    saved = read_json(STATUS)
    fresh = saved and time.time() - saved.get("epoch", 0) < STALE_SECONDS
    status = evaluate(saved.get("project_gb") if fresh else None, bool(saved.get("truncated")))
    if not status["over"]:
        return 0
    marker = STATE_DIR / "last_hook_warn"
    if event == "post":
        try:
            if time.time() - marker.stat().st_mtime < HOOK_GAP_SECONDS:
                return 0
        except OSError:
            pass
        STATE_DIR.mkdir(parents=True, exist_ok=True)
        marker.touch()
    message = (
        "【磁盘超限】" + "；".join(status["reasons"]) + "。按 AGENTS.md「磁盘配额」立即停下当前工作先释放空间："
        "删除 target/ 下非 release 目录（先确认无构建进程在写）、覆盖率 profile 和 .tmp/ 中可再生的构建与测试缓存，"
        "然后运行 python scripts/disk_guard.py scan 确认恢复。"
    )
    if event == "post":
        print(message, file=sys.stderr)
        return 2
    print(message)
    return 0


def pythonw() -> str:
    candidate = Path(sys.executable).with_name("pythonw.exe")
    return str(candidate if candidate.exists() else Path(sys.executable))


def cmd_install() -> int:
    action = f'"{pythonw()}" "{Path(__file__).resolve()}" scan --notify'
    result = subprocess.run(
        ["schtasks", "/Create", "/F", "/SC", "MINUTE", "/MO", "10", "/TN", TASK_NAME, "/TR", action],
        check=False,
    )
    return result.returncode


def cmd_uninstall() -> int:
    return subprocess.run(["schtasks", "/Delete", "/F", "/TN", TASK_NAME], check=False).returncode


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    scan = sub.add_parser("scan")
    scan.add_argument("--notify", action="store_true")
    hook = sub.add_parser("hook")
    hook.add_argument("--event", choices=["session", "post"], default="post")
    sub.add_parser("install")
    sub.add_parser("uninstall")
    args = parser.parse_args()
    if args.command == "scan":
        return cmd_scan(args.notify)
    if args.command == "hook":
        return cmd_hook(args.event)
    if args.command == "install":
        return cmd_install()
    return cmd_uninstall()


if __name__ == "__main__":
    sys.exit(main())
