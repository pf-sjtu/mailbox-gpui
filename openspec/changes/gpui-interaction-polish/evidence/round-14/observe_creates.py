"""Collect Windows filename and directory creation events, including delete-on-close files."""

from contextlib import contextmanager
import threading

import pywintypes
import win32con
import win32event
import win32file


START = ".r14-watch-start"
END = ".r14-watch-end"


@contextmanager
def observe_creates(root):
    ready = threading.Event()
    started = threading.Event()
    finished = threading.Event()
    stop = win32event.CreateEvent(None, True, False, None)
    events = []
    failures = []

    def watch():
        try:
            directory = win32file.CreateFile(
                str(root), 1, 7, None, win32con.OPEN_EXISTING,
                win32con.FILE_FLAG_BACKUP_SEMANTICS | win32con.FILE_FLAG_OVERLAPPED, None,
            )
            try:
                buffer = win32file.AllocateReadBuffer(64 * 1024)
                overlap = pywintypes.OVERLAPPED()
                overlap.hEvent = win32event.CreateEvent(None, True, False, None)
                while True:
                    win32event.ResetEvent(overlap.hEvent)
                    win32file.ReadDirectoryChangesW(
                        directory, buffer, True,
                        win32con.FILE_NOTIFY_CHANGE_FILE_NAME | win32con.FILE_NOTIFY_CHANGE_DIR_NAME,
                        overlap,
                    )
                    ready.set()
                    result = win32event.WaitForMultipleObjects(
                        [overlap.hEvent, stop], False, win32event.INFINITE
                    )
                    if result == win32event.WAIT_OBJECT_0 + 1:
                        win32file.CancelIo(directory)
                        try:
                            win32file.GetOverlappedResult(directory, overlap, True)
                        except pywintypes.error as error:
                            if error.winerror != 995:  # ERROR_OPERATION_ABORTED
                                raise
                        return
                    assert result == win32event.WAIT_OBJECT_0, result
                    size = win32file.GetOverlappedResult(directory, overlap, False)
                    assert size, "Windows directory event buffer overflowed"
                    for action, name in win32file.FILE_NOTIFY_INFORMATION(buffer, size):
                        if action not in (1, 5):  # ADDED or RENAMED_NEW_NAME
                            continue
                        if name == START:
                            started.set()
                        elif name == END:
                            finished.set()
                            return
                        elif started.is_set():
                            events.append(name)
            finally:
                directory.Close()
        except Exception as error:
            failures.append(error)
            ready.set()
            started.set()
            finished.set()

    worker = threading.Thread(target=watch, daemon=True)
    worker.start()
    try:
        assert ready.wait(10) and not failures, failures
        (root / START).touch(exist_ok=False)
        (root / START).unlink()
        assert started.wait(10) and not failures, failures
        yield events
        (root / END).touch(exist_ok=False)
        (root / END).unlink()
        assert finished.wait(10) and not failures, failures
    finally:
        win32event.SetEvent(stop)
        worker.join(10)
        assert not worker.is_alive(), "directory watcher did not terminate"
        stop.Close()
