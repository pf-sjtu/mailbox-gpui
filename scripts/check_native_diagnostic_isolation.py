"""在隔离资料目录验证正式包的诊断不会唤醒已运行的窗口。"""

import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
from uuid import uuid4

from release_identity import verify_release


def check_launch(executable: Path, home: Path, arguments: list[str], expect_wakeup: bool) -> dict:
    import msvcrt

    config = home / ".config" / "mailbox"
    config.mkdir(parents=True)
    token = uuid4().hex
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as server:
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(0.5)
        wakeup_file = config / "runtime.wakeup"
        expected_wakeup_file = f"{server.getsockname()[1]} {token}\n".encode()
        wakeup_file.write_bytes(expected_wakeup_file)
        with (config / "runtime.lock").open("w+b") as lock:
            lock.write(b"0")
            lock.flush()
            lock.seek(0)
            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
            result = subprocess.run(
                [str(executable), *arguments],
                env={**os.environ, "USERPROFILE": str(home)},
                capture_output=True,
                creationflags=subprocess.CREATE_NO_WINDOW,
                timeout=10,
                check=False,
            )
            try:
                connection, _ = server.accept()
            except TimeoutError:
                request = None
            else:
                with connection, connection.makefile("rb") as reader:
                    connection.settimeout(0.5)
                    request = reader.readline(128)
            msvcrt.locking(lock.fileno(), msvcrt.LK_UNLCK, 1)
    expected_request = f"SHOW {token}\n".encode() if expect_wakeup else None
    expected_exit = 0 if expect_wakeup else 2
    return {
        "entry": arguments[0] if arguments else "desktop",
        "exit_code": result.returncode,
        "wakeup": request is not None,
        "passed": result.returncode == expected_exit
        and request == expected_request
        and wakeup_file.read_bytes() == expected_wakeup_file,
    }


def main() -> int:
    root = Path(__file__).resolve().parents[1]
    executable = root / "target" / "release" / "mailbox-app.exe"
    manifest = verify_release(root, executable, "--diagnostic-sync")
    entries = [[], ["--diagnostic-sync"], ["--diagnostic-toast"], ["--diagnostic-deid"]]
    scratch = root / "tmp"
    scratch.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="diagnostic-isolation-", dir=scratch) as work:
        checks = [
            check_launch(executable, Path(work) / str(index), args, not args)
            for index, args in enumerate(entries)
        ]
    receipt = {"build_id": manifest["build_id"], "checks": checks}
    print(json.dumps(receipt, ensure_ascii=True))
    return 0 if all(check["passed"] for check in checks) else 1


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main())
