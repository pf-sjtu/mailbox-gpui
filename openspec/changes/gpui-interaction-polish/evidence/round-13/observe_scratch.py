"""Observe a scratch page with a separate Windows file handle during VACUUM."""

import argparse
import ctypes
from ctypes import wintypes
from datetime import datetime
import os
from pathlib import Path
import tempfile
import threading

import measure_vacuum


def observe(directory, done, result):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD,
                                  wintypes.LPVOID, wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
    kernel.CreateFileW.restype = wintypes.HANDLE
    kernel.ReadFile.argtypes = [wintypes.HANDLE, wintypes.LPVOID, wintypes.DWORD,
                               ctypes.POINTER(wintypes.DWORD), wintypes.LPVOID]
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    invalid_handle = ctypes.c_void_p(-1).value
    while not done.is_set():
        for path in directory.glob(".mailbox-vacuum-*/scratch-*.sqlite"):
            # GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, OPEN_EXISTING
            handle = kernel.CreateFileW(str(path), 0x80000000, 7, None, 3, 0, None)
            if handle == invalid_handle:
                continue
            try:
                page = ctypes.create_string_buffer(4096)
                count = wintypes.DWORD()
                read = kernel.ReadFile(handle, page, len(page), ctypes.byref(count), None)
                if read and count.value == len(page) and any(page.raw):
                    result.update(file=str(path.relative_to(directory)), sample_bytes=count.value,
                                  sqlite_magic=page.raw.startswith(b"SQLite format 3\x00"))
                    return
            finally:
                kernel.CloseHandle(handle)
        done.wait(0.002)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path, help="Debug test binary emitted by measure_vacuum.py")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    repo = Path(__file__).resolve().parents[5]
    with tempfile.TemporaryDirectory(prefix="mailbox-r13-observe-", dir=repo / ".tmp") as folder:
        sandbox = Path(folder)
        database = sandbox / "database"
        profile = sandbox / "profile"
        database.mkdir()
        profile.mkdir()
        env = {**os.environ, "USERPROFILE": str(profile), "APPDATA": str(profile),
               "LOCALAPPDATA": str(profile), "TEMP": folder, "TMP": folder}
        done = threading.Event()
        result = {}
        watcher = threading.Thread(target=observe, args=(database, done, result), daemon=True)
        watcher.start()
        try:
            measure_vacuum.measure(binary, env, database / "probe.sqlite", "cipher")
        finally:
            done.set()
            watcher.join(timeout=10)
        assert result["sample_bytes"] == 4096 and result["sqlite_magic"] is False, result
        assert not list(database.glob(".mailbox-vacuum-*"))
        print(datetime.now().astimezone().isoformat(timespec="seconds"), result, "scratch_dirs=0")


if __name__ == "__main__":
    main()
