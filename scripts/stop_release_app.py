"""构建 Release 前退出从该产物目录运行的 Mailbox，避免 exe 被占用。

只按可执行文件完整路径定位进程并按 PID 结束，不按进程名匹配，不影响其他位置的副本。
"""
import json
import os
import subprocess
import sys
from pathlib import Path

_QUERY = r"""
$dir = $env:MAILBOX_RELEASE_DIR.TrimEnd('\') + '\'
Get-CimInstance Win32_Process |
  Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($dir, [StringComparison]::OrdinalIgnoreCase) } |
  ForEach-Object { [pscustomobject]@{ pid = $_.ProcessId; path = $_.ExecutablePath } } |
  ConvertTo-Json -Compress
"""


def running_in(release_dir: Path) -> list[dict]:
    """返回从 release_dir 运行的进程（pid、path）。"""
    if sys.platform != "win32":
        return []
    completed = subprocess.run(
        ["powershell", "-NoProfile", "-Command", _QUERY],
        capture_output=True, text=True, check=True,
        env={**os.environ, "MAILBOX_RELEASE_DIR": str(release_dir.resolve())},
    )
    text = completed.stdout.strip()
    if not text:
        return []
    data = json.loads(text)
    return data if isinstance(data, list) else [data]


def stop_running(release_dir: Path) -> list[dict]:
    """按 PID 结束从 release_dir 运行的进程，返回被结束的进程。"""
    processes = running_in(release_dir)
    for process in processes:
        subprocess.run(
            ["powershell", "-NoProfile", "-Command",
             f"Stop-Process -Id {int(process['pid'])} -Force -ErrorAction SilentlyContinue; "
             f"Wait-Process -Id {int(process['pid'])} -Timeout 15 -ErrorAction SilentlyContinue"],
            check=False,
        )
    return processes


if __name__ == "__main__":
    target = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "target" / "release"
    stopped = stop_running(target)
    print(json.dumps({"stopped": stopped}, ensure_ascii=False))
