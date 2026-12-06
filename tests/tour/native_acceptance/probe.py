"""在未切换的 Windows 私有桌面上验收 Mailbox ARM64 隔离采集版。"""

import argparse
from collections import Counter
import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
import os
from pathlib import Path
import queue
import struct
import subprocess
import sys
import threading
import time
import traceback
from uuid import uuid4


ROOT = Path(__file__).resolve().parents[3]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "scripts"))
from ui_loop import EXE, WindowsCapture, api, png_bytes, read_signals


USER = c.WinDLL("user32", use_last_error=True)
KERNEL = c.WinDLL("kernel32", use_last_error=True)
SW_SHOWNOACTIVATE = 4
SWP_NOACTIVATE = 0x10
DESKTOP_READOBJECTS = 0x1
SYNCHRONIZE = 0x100000
WAIT_OBJECT_0 = 0
U_PTR = c.c_size_t


class StartupInfo(c.Structure):
    _fields_ = [
        ("cb", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR),
        ("title", w.LPWSTR), ("x", w.DWORD), ("y", w.DWORD), ("width", w.DWORD),
        ("height", w.DWORD), ("cols", w.DWORD), ("rows", w.DWORD), ("fill", w.DWORD),
        ("flags", w.DWORD), ("show", w.WORD), ("reserved_count", w.WORD),
        ("reserved_data", c.c_void_p), ("stdin", w.HANDLE), ("stdout", w.HANDLE),
        ("stderr", w.HANDLE),
    ]


class ProcessInfo(c.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE),
                ("pid", w.DWORD), ("tid", w.DWORD)]


class BasicJobLimits(c.Structure):
    _fields_ = [("process_time", c.c_longlong), ("job_time", c.c_longlong),
                ("flags", w.DWORD), ("min_working_set", U_PTR), ("max_working_set", U_PTR),
                ("active_processes", w.DWORD), ("affinity", U_PTR), ("priority", w.DWORD),
                ("scheduling_class", w.DWORD)]


class ExtendedJobLimits(c.Structure):
    _fields_ = [("basic", BasicJobLimits), ("io", c.c_uint64 * 6),
                ("process_memory", U_PTR), ("job_memory", U_PTR),
                ("peak_process_memory", U_PTR), ("peak_job_memory", U_PTR)]


class MonitorInfo(c.Structure):
    _fields_ = [("size", w.DWORD), ("screen", w.RECT), ("work", w.RECT), ("flags", w.DWORD)]


class LastInputInfo(c.Structure):
    _fields_ = [("size", w.UINT), ("tick", w.DWORD)]


def checked(value):
    if not value:
        raise c.WinError(c.get_last_error())
    return value


def write_json(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def desktop_name(desktop):
    name = c.create_unicode_buffer(256)
    length = w.DWORD()
    get_info = api(USER, "GetUserObjectInformationW", w.BOOL, w.HANDLE, c.c_int,
                   c.c_void_p, w.DWORD, c.POINTER(w.DWORD))
    checked(get_info(desktop, 2, name, c.sizeof(name), c.byref(length)))  # UOI_NAME
    return name.value


def input_desktop_name():
    open_input = api(USER, "OpenInputDesktop", w.HANDLE, w.DWORD, w.BOOL, w.DWORD)
    desktop = checked(open_input(0, False, DESKTOP_READOBJECTS))
    try:
        return desktop_name(desktop)
    finally:
        api(USER, "CloseDesktop", w.BOOL, w.HANDLE)(desktop)


def foreground():
    return api(USER, "GetForegroundWindow", w.HWND)() or 0


def input_state():
    cursor = w.POINT()
    checked(api(USER, "GetCursorPos", w.BOOL, c.POINTER(w.POINT))(c.byref(cursor)))
    last_input = LastInputInfo(size=c.sizeof(LastInputInfo))
    checked(api(USER, "GetLastInputInfo", w.BOOL, c.POINTER(LastInputInfo))(c.byref(last_input)))
    return {"foreground_hwnd": foreground(), "cursor": [cursor.x, cursor.y],
            "last_input_tick": last_input.tick}


def binary_stamp(stat):
    return [stat.st_ino, stat.st_size, stat.st_mtime_ns]


def binary_info(manifest):
    with EXE.open("rb") as executable:
        stamp = binary_stamp(os.fstat(executable.fileno()))
        dos_header = executable.read(64)
        pe = struct.unpack_from("<I", dos_header, 60)[0]
        executable.seek(pe)
        pe_header = executable.read(6)
        machine = struct.unpack_from("<H", pe_header, 4)[0]
        executable.seek(0)
        sha = hashlib.file_digest(executable, "sha256").hexdigest()
    evidence = json.loads(manifest.read_text(encoding="utf-8"))
    if dos_header[:2] != b"MZ" or pe_header[:4] != b"PE\x00\x00" or machine != 0xAA64:
        raise ValueError("采集 exe 不是 ARM64 PE")
    if sha != evidence["binary_sha256"] or not any(
        verified_isolation(scene.get("isolation", {})) for scene in evidence["scenarios"]
    ):
        raise ValueError(f"采集 exe {sha} 缺少同一哈希的隔离回执")
    if binary_stamp(EXE.stat()) != stamp:
        raise ValueError("采集 exe 在身份校验期间被替换")
    return {"path": str(EXE), "sha256": sha, "machine": hex(machine),
            "manifest": str(manifest), "file_stamp": stamp}


def verified_isolation(evidence):
    return (evidence.get("isolated_profile") is True
            and evidence.get("credential_backend") == "memory"
            and evidence.get("memory_secret_operations", 0) > 0
            and evidence.get("network_denied") is True)


def controller(out, manifest, scenarios, uia_only):
    binary = binary_info(manifest)
    return run_private_desktop(
        out,
        lambda desktop: [str(Path(__file__).resolve()), "--worker", desktop,
                         "--out", str(out), "--manifest", str(manifest),
                         "--scenarios", ",".join(scenarios), *(["--uia-only"] if uia_only else [])],
        max(120, 90 * len(scenarios)),
        {"binary": binary},
    )


def current_desktop_name():
    thread_id = api(KERNEL, "GetCurrentThreadId", w.DWORD)()
    return desktop_name(checked(api(USER, "GetThreadDesktop", w.HANDLE, w.DWORD)(thread_id)))


def run_private_desktop(out, worker_args, timeout, evidence=None, *, force_cleanup=True):
    desktop_id = f"MailboxAcceptance-{uuid4().hex}"
    before = input_state()
    interactive_desktop = input_desktop_name()
    receipt = {**(evidence or {}), "private_desktop": desktop_id,
               "input_desktop_before": interactive_desktop, "before": before,
               "samples": 0, "foreground_changes": 0, "cursor_changes": 0,
               "cursor_changes_with_last_input_change": 0}
    create_desktop = api(USER, "CreateDesktopW", w.HANDLE, w.LPCWSTR, w.LPCWSTR,
                         c.c_void_p, w.DWORD, w.DWORD, c.c_void_p)
    close_desktop = api(USER, "CloseDesktop", w.BOOL, w.HANDLE)
    close = api(KERNEL, "CloseHandle", w.BOOL, w.HANDLE)
    # 该 desktop 只供本次进程组，控制器保留在办公桌面读取前台与鼠标。
    desk = checked(create_desktop(desktop_id, None, None, 0, 0x1FF, None))
    job = None
    worker = ProcessInfo()
    try:
        if force_cleanup:
            job = checked(api(KERNEL, "CreateJobObjectW", w.HANDLE, c.c_void_p, w.LPCWSTR)(None, None))
            limits = ExtendedJobLimits()
            limits.basic.flags = 0x2000  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            set_limits = api(KERNEL, "SetInformationJobObject", w.BOOL, w.HANDLE, c.c_int,
                             c.c_void_p, w.DWORD)
            checked(set_limits(job, 9, c.byref(limits), c.sizeof(limits)))
        wait = api(KERNEL, "WaitForSingleObject", w.DWORD, w.HANDLE, w.DWORD)
        start = StartupInfo(cb=c.sizeof(StartupInfo), desktop=desktop_id,
                            flags=1, show=SW_SHOWNOACTIVATE)
        args = [sys.executable, *worker_args(desktop_id)]
        command = c.create_unicode_buffer(subprocess.list2cmdline(args))
        create_process = api(KERNEL, "CreateProcessW", w.BOOL, w.LPCWSTR, w.LPWSTR,
                             c.c_void_p, c.c_void_p, w.BOOL, w.DWORD, c.c_void_p, w.LPCWSTR,
                             c.POINTER(StartupInfo), c.POINTER(ProcessInfo))
        flags = subprocess.CREATE_NO_WINDOW | subprocess.BELOW_NORMAL_PRIORITY_CLASS
        if job:
            flags |= 0x4  # CREATE_SUSPENDED
        checked(create_process(sys.executable, command, None, None, False, flags, None,
                               str(ROOT), c.byref(start), c.byref(worker)))
        if job:
            assign = api(KERNEL, "AssignProcessToJobObject", w.BOOL, w.HANDLE, w.HANDLE)
            resume = api(KERNEL, "ResumeThread", w.DWORD, w.HANDLE)
            checked(assign(job, worker.process))
            if resume(worker.thread) == 0xFFFFFFFF:
                raise c.WinError(c.get_last_error())
        receipt["worker_pid"] = worker.pid
        deadline = time.monotonic() + timeout
        previous = before
        while wait(worker.process, 120) != WAIT_OBJECT_0:
            current = input_state()
            receipt["samples"] += 1
            receipt["foreground_changes"] += current["foreground_hwnd"] != previous["foreground_hwnd"]
            receipt["cursor_changes"] += current["cursor"] != previous["cursor"]
            receipt["cursor_changes_with_last_input_change"] += (
                current["cursor"] != previous["cursor"]
                and current["last_input_tick"] != previous["last_input_tick"])
            previous = current
            if time.monotonic() >= deadline:
                raise TimeoutError("私有桌面验收超时")
        exit_code = w.DWORD()
        checked(api(KERNEL, "GetExitCodeProcess", w.BOOL, w.HANDLE, c.POINTER(w.DWORD))(
            worker.process, c.byref(exit_code)))
        receipt["worker_exit_code"] = exit_code.value
    finally:
        if worker.process:
            if force_cleanup:
                api(KERNEL, "TerminateProcess", w.BOOL, w.HANDLE, w.UINT)(worker.process, 1)
            close(worker.thread)
            close(worker.process)
        if job:
            close(job)
        receipt["private_desktop_closed"] = bool(close_desktop(desk))
        receipt["after"] = input_state()
        receipt["input_desktop_after"] = input_desktop_name()
        write_json(out / "desktop-isolation.json", receipt)
    return receipt["worker_exit_code"]


def rect_tuple(rect):
    return [rect.left, rect.top, rect.right, rect.bottom]


class Probe(WindowsCapture):
    def __init__(self, hwnd, pid, path):
        super().__init__()
        self.hwnd = hwnd
        self.pid = pid
        self.path = path
        self.is_zoomed = api(USER, "IsZoomed", w.BOOL, w.HWND)
        self.is_iconic = api(USER, "IsIconic", w.BOOL, w.HWND)
        self.post = api(USER, "PostMessageW", w.BOOL, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
        self.send = api(USER, "SendMessageTimeoutW", w.LPARAM, w.HWND, w.UINT, w.WPARAM,
                        w.LPARAM, w.UINT, w.UINT, c.POINTER(U_PTR))
        self.show = api(USER, "ShowWindow", w.BOOL, w.HWND, c.c_int)
        self.show(hwnd, SW_SHOWNOACTIVATE)

    def state(self):
        rect, frame = w.RECT(), w.RECT()
        checked(self.get_rect(self.hwnd, c.byref(rect)))
        hr = self.frame_bounds(self.hwnd, 9, c.byref(frame), c.sizeof(frame))
        return {"rect": rect_tuple(rect), "frame": rect_tuple(frame) if hr == 0 else None,
                "maximized": bool(self.is_zoomed(self.hwnd)),
                "minimized": bool(self.is_iconic(self.hwnd)),
                "foreground_is_target": foreground() == self.hwnd}

    def dwm(self):
        result = {}
        for key, attribute in [("immersive_dark_mode", 20), ("caption_color", 35), ("text_color", 36)]:
            value = w.DWORD(0xFFFFFFFF)
            hr = self.frame_bounds(self.hwnd, attribute, c.byref(value), c.sizeof(value))
            result[key] = {"hresult": f"0x{hr & 0xFFFFFFFF:08X}",
                           "value": value.value if hr == 0 else None}
            if hr == 0 and attribute != 20 and value.value <= 0xFFFFFF:
                result[key]["rgb"] = "#" + value.value.to_bytes(4, "little")[:3].hex()
        return result

    def picture(self, name):
        state = self.state()
        l, t, r, b = state["frame"] or state["rect"]
        a, d, e, f = state["rect"]
        width, height = min(r, e) - max(l, a), min(b, f) - max(t, d)
        if state["minimized"] or width < 100 or height < 100:
            return {"state": state, "reason": "最小化或无可截图窗口区域"}
        try:
            pixels, captured_size = self.capture(self.hwnd, width, height)
        except (OSError, RuntimeError) as error:
            return {"state": state, "error": str(error)}

        def pixel(x, y):
            offset = (y * width + x) * 4
            return "#" + pixels[offset:offset + 3][::-1].hex()

        palette = Counter(pixels[i:i + 3] for i in range(0, len(pixels), 53 * 4))
        content = Counter(pixel(x, y) for y in range(70, height, 11) for x in range(7, width, 11))
        image = png_bytes(pixels, width, height)
        filename = self.path / f"{name}.png"
        filename.write_bytes(image)
        return {"file": filename.name, "sha256": hashlib.sha256(image).hexdigest(),
                "size": captured_size, "state": state, "distinct_colors": len(palette),
                "distinct_client_colors": len(content), "rendered_client": len(content) >= 16,
                "caption_sample": pixel(width // 3, 11), "toolbar_sample": pixel(width // 4, 47),
                "dwm": self.dwm()}

    def uia(self, action="Tree", name=""):
        powershell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
        args = [str(powershell), "-NoProfile", "-NonInteractive", "-File",
                str(Path(__file__).with_name("uia.ps1")), "-Window", str(self.hwnd),
                "-TargetPid", str(self.pid), "-Action", action]
        if name:
            args.extend(["-Name", name])
        try:
            result = subprocess.run(args, capture_output=True, encoding="utf-8", errors="replace",
                                    timeout=18, creationflags=subprocess.CREATE_NO_WINDOW, check=True)
            return json.loads(result.stdout)
        except subprocess.CalledProcessError as error:
            return {"error": error.stderr.strip()[-1800:] or f"PowerShell {error.returncode}"}
        except (OSError, ValueError, subprocess.TimeoutExpired) as error:
            return {"error": str(error)}

    def tree(self, label):
        tree = self.uia()
        write_json(self.path / f"uia-{label}.json", tree)
        return tree

    def post_system(self, command, expected):
        if self.state()["foreground_is_target"]:
            raise RuntimeError("被测窗口已激活，停止派发")
        checked(self.post(self.hwnd, 0x0112, command, 0))  # WM_SYSCOMMAND
        for _ in range(16):
            time.sleep(0.05)
            state = self.state()
            if all(state[key] == value for key, value in expected.items()):
                return {"message": hex(command), "ok": True, "state": state}
        return {"message": hex(command), "ok": False, "state": state}

    def window_actions(self):
        result = {}
        for label, command, expected in [
            ("maximize", 0xF030, {"maximized": True}),
            ("restore-max", 0xF120, {"maximized": False, "minimized": False}),
            ("minimize", 0xF020, {"minimized": True}),
            ("restore-min", 0xF120, {"maximized": False, "minimized": False}),
        ]:
            result[label] = self.post_system(command, expected)
            result[label]["capture"] = self.picture(label)
        l, t, r, _ = self.state()["rect"]
        x, y = l + (r - l) // 2, t + 12
        point = (x & 0xFFFF) | ((y & 0xFFFF) << 16)
        code = U_PTR()
        ok = self.send(self.hwnd, 0x0084, 0, point, 0x2, 300, c.byref(code))  # WM_NCHITTEST
        result["caption_hit_test"] = {"ok": bool(ok), "point": [x, y], "code": code.value}
        if ok and code.value == 2:  # HTCAPTION
            checked(self.post(self.hwnd, 0x00A3, 2, point))  # WM_NCLBUTTONDBLCLK
            time.sleep(0.3)
            result["caption_double_click"] = self.picture("caption-double-click")
            if self.is_zoomed(self.hwnd):
                result["restore-double-click"] = self.post_system(0xF120, {"maximized": False})
        original = self.state()["rect"]
        shifted = [value + delta for value, delta in zip(original, (64, 48, 64, 48))]
        self.move_resize(shifted)
        time.sleep(0.18)
        result["noactivate_move"] = {"requested_rect": shifted, "capture": self.picture("moved")}
        self.move_resize(original)
        result["drag"] = {"action": "未派发真实标题栏拖动循环", "caption_hit_test_only": True}
        return result

    def move_resize(self, rect):
        if self.state()["foreground_is_target"]:
            raise RuntimeError("被测窗口已激活，停止派发")
        x, y, right, bottom = rect
        set_pos = api(USER, "SetWindowPos", w.BOOL, w.HWND, w.HWND, *([c.c_int] * 4), w.UINT)
        checked(set_pos(self.hwnd, None, x, y, right - x, bottom - y, SWP_NOACTIVATE | 4))

    def snap_sizes(self):
        nearest = api(USER, "MonitorFromWindow", w.HANDLE, w.HWND, w.DWORD)
        get_monitor = api(USER, "GetMonitorInfoW", w.BOOL, w.HANDLE, c.POINTER(MonitorInfo))
        monitor = MonitorInfo(size=c.sizeof(MonitorInfo))
        checked(get_monitor(nearest(self.hwnd, 2), c.byref(monitor)))
        l, t, r, b = rect_tuple(monitor.work)
        mid_x, mid_y = (l + r) // 2, (t + b) // 2
        result = {"monitor_work_area": rect_tuple(monitor.work), "positions": {}}
        for label, (x, y, right, bottom) in {
            "left-half": (l, t, mid_x, b), "right-half": (mid_x, t, r, b),
            "upper-left": (l, t, mid_x, mid_y), "upper-right": (mid_x, t, r, mid_y),
            "lower-left": (l, mid_y, mid_x, b), "lower-right": (mid_x, mid_y, r, b),
        }.items():
            self.move_resize([x, y, right, bottom])
            time.sleep(0.22)
            result["positions"][label] = {"requested_rect": [x, y, right, bottom],
                                          "capture": self.picture(label)}
        return result

    def keyboard(self, baseline_sha):
        map_key = api(USER, "MapVirtualKeyW", w.UINT, w.UINT, w.UINT)
        result = []
        if self.state()["foreground_is_target"]:
            raise RuntimeError("被测窗口已激活，停止派发")
        before = self.uia("Focused")
        previous_sha = baseline_sha
        def key(vk, down):
            scan = map_key(vk, 0)
            extended = 0x1000000 if vk in (0x26, 0x28) else 0
            flags = 0 if down else 0xC0000000
            return bool(self.post(self.hwnd, 0x100 if down else 0x101, vk,
                                  1 | (scan << 16) | extended | flags))

        for label, vk, modifier in [
            ("Tab", 0x09, None), ("Shift+Tab", 0x09, 0x10),
            ("Up", 0x26, None), ("Down", 0x28, None), ("Space", 0x20, None),
            ("Enter", 0x0D, None), ("Ctrl+K", 0x4B, 0x11),
            ("Esc", 0x1B, None), ("Ctrl+F", 0x46, 0x11),
        ]:
            status = []
            if modifier:
                status.append(key(modifier, True))
            status.extend([key(vk, True), key(vk, False)])
            if modifier:
                status.append(key(modifier, False))
            time.sleep(0.16)
            after = self.uia("Focused")
            picture_label = "key-" + label.lower().replace("+", "-")
            capture = self.picture(picture_label)
            capture_sha = capture.get("sha256")
            result.append({"key": label, "queued": all(status), "modifier_state_confirmed": not modifier,
                           "focus_before": before, "focus_after": after,
                           "observed_focus_change": before != after and "path" in after,
                           "observed_pixel_change": (previous_sha != capture_sha
                                                     if previous_sha and capture_sha else None),
                           "capture": capture})
            before = after
            previous_sha = capture_sha
        return result


def summarize_uia(tree, pid):
    if "error" in tree:
        return {"error": tree["error"]}
    nodes = [item for item in tree["nodes"] if item["pid"] == pid]
    buttons = [item for item in nodes if item["role"] == "Button"]
    return {"nodes": len(nodes), "truncated": tree["truncated"],
            "buttons": len(buttons), "empty_button_names": [
                item["path"] for item in buttons if not item["name"].strip()],
            "buttons_with_help_text": [
                {"name": item["name"], "help_text": item["help_text"],
                 "equal": item["name"] == item["help_text"]} for item in buttons if item["help_text"]],
            "focusable": sum(item["focusable"] and item["enabled"] and not item["offscreen"]
                             for item in nodes),
            "roles": Counter(item["role"] for item in nodes)}


THEME_NAMES = ("浅色", "深色", "跟随系统")


def uia_regressions(tree, pid, scenario):
    summary = summarize_uia(tree, pid)
    if summary.get("error") or summary["truncated"]:
        return ["UIA 树不完整"]
    failures = []
    if summary["empty_button_names"]:
        failures.append(f"空名称 Button: {summary['empty_button_names']}")
    expected = {
        "reader-plain": ("回复 (R)", "查找正文 (Ctrl+F)"),
        "settings-appearance": THEME_NAMES,
    }.get(scenario, ())
    nodes = [node for node in tree["nodes"] if node["pid"] == pid]
    for name in expected:
        patterns = {"Invoke", "SelectionItem"} if name in THEME_NAMES else {"Invoke"}
        if not any(node["name"] == name and node["focusable"] and node["enabled"]
                   and patterns.intersection(node["patterns"]) for node in nodes):
            failures.append(f"{name} 缺少焦点或调用模式")
    if scenario == "menu-folder":
        for name in ("重命名", "删除"):
            if not any(node["name"] == f"{name} · 系统文件夹不可修改"
                       and node["role"] == "MenuItem" and not node["enabled"]
                       and "Invoke" not in node["patterns"] for node in nodes):
                failures.append(f"{name} 缺少禁用状态或原因，或者仍可调用")
    if scenario == "quick-filters-narrow":
        for name in ("未读", "星标", "有附件", "稍后提醒"):
            if not any(node["name"] == name and node["role"] == "RadioButton"
                       and node["enabled"] and not node["offscreen"] for node in nodes):
                failures.append(f"无法读出快筛 {name}")
    return failures


def theme_system(probe):
    import winreg
    mode = {"apps_use_light_theme": None}
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER,
                            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize") as key:
            mode["apps_use_light_theme"] = winreg.QueryValueEx(key, "AppsUseLightTheme")[0]
    except FileNotFoundError:
        pass
    mode["transitions"] = []
    for name, label in zip(THEME_NAMES, ("forced-light", "forced-dark", "follow-system")):
        transition = {"requested": name, "action": probe.uia("Select", name)}
        if "selected" in transition["action"]:
            time.sleep(0.3)
            tree = probe.tree(label)
            transition["selected"] = [node["name"] for node in tree.get("nodes", [])
                                      if node["pid"] == probe.pid and node["name"] in THEME_NAMES
                                      and node.get("selected") is True]
            transition["capture"] = probe.picture(label)
        mode["transitions"].append(transition)
    return mode


def wait_ready(process, output, target, windows, signals):
    deadline = time.monotonic() + 40
    evidence = {}
    with output.open("w", encoding="utf-8") as stream:
        while time.monotonic() < deadline:
            try:
                line = signals.get(timeout=max(0.001, deadline - time.monotonic()))
            except queue.Empty:
                break
            if line is None:
                raise RuntimeError(f"未取得 UI_READY，PID {process.pid} 退出 {process.wait(3)}")
            stream.write(line + "\n")
            if line.startswith("UI_PID "):
                target["pid"] = int(line.removeprefix("UI_PID "))
                target["handle"] = checked(windows.open_process(SYNCHRONIZE | 1, False, target["pid"]))
            elif line.startswith("UI_ISOLATION "):
                evidence = json.loads(line.removeprefix("UI_ISOLATION "))
            if line == "UI_READY":
                if not target.get("handle") or not verified_isolation(evidence):
                    raise RuntimeError("采集进程未确认内存凭据和零网络")
                return evidence
    raise TimeoutError(f"等待 PID {process.pid} 的隔离回执超时")


def run_scene(path, scenario, uia_only):
    path.mkdir()
    env = os.environ.copy()
    env["TEMP"] = env["TMP"] = str(path)
    env.pop("MAILBOX_UI_PROFILE_TOKEN", None)
    start = subprocess.STARTUPINFO(dwFlags=subprocess.STARTF_USESHOWWINDOW,
                                   wShowWindow=SW_SHOWNOACTIVATE)
    result = {"scene": scenario}
    target = {}
    capture = WindowsCapture()
    process = None
    reader = None
    try:
        process = subprocess.Popen([str(EXE), "--ui-scenario", scenario], cwd=ROOT, env=env,
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                                   errors="replace", startupinfo=start,
                                   creationflags=subprocess.CREATE_NO_WINDOW |
                                   subprocess.BELOW_NORMAL_PRIORITY_CLASS)
        result["launcher_pid"] = process.pid
        signals = queue.Queue()
        reader = threading.Thread(target=read_signals, args=(process.stdout, signals), daemon=True)
        reader.start()
        isolation = wait_ready(process, path / "harness.log", target, capture, signals)
        pid = target["pid"]
        result["pid"] = pid
        result["isolation"] = isolation
        hwnd = capture.window_for(pid)
        result["hwnd"] = hwnd
        probe = Probe(hwnd, pid, path)
        if probe.state()["foreground_is_target"]:
            raise RuntimeError("采集窗口成为前台，终止该 PID")
        time.sleep(0.2)
        result["baseline"] = probe.picture("baseline")
        if scenario in ("inbox-light", "reader-plain", "settings-appearance",
                        "menu-folder", "quick-filters-narrow"):
            tree = probe.tree("baseline")
            result["uia"] = summarize_uia(tree, pid)
            result["uia_regressions"] = uia_regressions(tree, pid, scenario)
        if scenario == "settings-appearance":
            result["system_theme"] = theme_system(probe)
            for mode in result["system_theme"]["transitions"]:
                if mode.get("selected") != [mode["requested"]]:
                    result["uia_regressions"].append(f"主题未选中: {mode['requested']}")
        elif uia_only:
            pass
        elif scenario == "inbox-light":
            result["window_actions"] = probe.window_actions()
        elif scenario == "reader-plain":
            result["keyboard"] = probe.keyboard(result["baseline"].get("sha256"))
            result["uia_after_keys"] = summarize_uia(probe.tree("after-keys"), pid)
            if not any(item["observed_focus_change"] for item in result["keyboard"]):
                tree = probe.uia()
                eligible = [node for node in tree.get("nodes", []) if node["pid"] == pid
                            and node["framework"] != "Win32" and node["name"] and node["enabled"]
                            and node["role"] != "Window" and node["focusable"] and not node["offscreen"]]
                if eligible:
                    result["uia_focus"] = probe.uia("Focus", eligible[0]["name"])
                    result["uia_focus_observed"] = probe.uia("Focused")
                    result["foreground_after_uia_focus"] = probe.state()["foreground_is_target"]
                    result["uia_focus_capture"] = probe.picture("uia-focus")
                else:
                    result["uia_focus"] = {"reason": "UIA 未提供可用的应用焦点节点"}
            result["command_palette_invoke"] = probe.uia("Invoke", "搜索或运行命令")
            if "invoked" in result["command_palette_invoke"]:
                time.sleep(0.25)
                result["command_palette_capture"] = probe.picture("command-palette")
                probe.tree("command-palette")
                # 发送 Esc 后核对面板是否实际消失。
                checked(probe.post(hwnd, 0x100, 0x1B, 1 | (1 << 16)))
                checked(probe.post(hwnd, 0x101, 0x1B, 1 | (1 << 16) | 0xC0000000))
                time.sleep(0.2)
                result["command_palette_after_esc"] = probe.picture("command-palette-after-esc")
            original = probe.state()["rect"]
            result["snap_sizes"] = probe.snap_sizes()
            probe.move_resize(original)
            result["find_invoke"] = probe.uia("Invoke", "查找正文 (Ctrl+F)")
            if "invoked" in result["find_invoke"]:
                time.sleep(0.25)
                result["find_capture"] = probe.picture("find-in-message")
                probe.tree("find-in-message")
    except (OSError, RuntimeError, ValueError, TimeoutError, subprocess.TimeoutExpired) as error:
        result["error"] = str(error)
    finally:
        if target.get("handle"):
            if capture.wait(target["handle"], 0) != WAIT_OBJECT_0:
                result["target_terminate_requested"] = bool(capture.terminate(target["handle"], 0))
                if not result["target_terminate_requested"]:
                    result["target_terminate_error"] = c.get_last_error()
            result["target_exited"] = capture.wait(target["handle"], 10000) == WAIT_OBJECT_0
            result["reaped_pid"] = target["pid"]
            capture.close(target["handle"])
        if process:
            try:
                result["exit_code"] = process.wait(timeout=6)
            except subprocess.TimeoutExpired:
                try:
                    process.terminate()
                    result["exit_code"] = process.wait(timeout=6)
                except (OSError, subprocess.TimeoutExpired) as error:
                    result["launcher_cleanup_error"] = str(error)
            if reader:
                reader.join(timeout=1)
            if not reader or not reader.is_alive():
                process.stdout.close()
        result["profile_removed"] = not any(path.glob("mailbox-ui-*"))
        if result.get("target_exited") is False:
            result["error"] = "目标 PID 的退出未确认，停止后续场景并关闭本次进程组"
        elif "launcher_cleanup_error" in result:
            result["error"] = "场景启动器的退出未确认，停止后续场景并关闭本次进程组"
        write_json(path / "scene.json", result)
    return result


def run_worker(out, desktop, scenarios, manifest, uia_only):
    current = current_desktop_name()
    input_desktop = input_desktop_name()
    evidence = {"worker_desktop": current, "input_desktop": input_desktop, "scenarios": []}
    if current != desktop or input_desktop == desktop:
        evidence["error"] = "进程未连接到预期的非输入桌面"
        write_json(out / "results.json", evidence)
        return 2
    evidence["binary"] = binary_info(manifest)
    stamp = evidence["binary"]["file_stamp"]
    for scenario in scenarios:
        if binary_stamp(EXE.stat()) != stamp:
            evidence["error"] = "共享采集 exe 已替换，停止启动后续场景"
            write_json(out / "results.json", evidence)
            return 2
        result = run_scene(out / scenario, scenario, uia_only)
        if binary_stamp(EXE.stat()) != stamp:
            result["error"] = "采集 exe 在本场景期间被替换，场景身份待核对"
        evidence["scenarios"].append(result)
        write_json(out / "results.json", evidence)
        if (result.get("target_exited") is False or "launcher_cleanup_error" in result
                or binary_stamp(EXE.stat()) != stamp):
            break
    return int(any("error" in item or item.get("uia_regressions") for item in evidence["scenarios"]))


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / ".tmp/native-acceptance" / uuid4().hex[:12])
    parser.add_argument("--manifest", type=Path, default=ROOT / ".tmp/ui-loop/round-5/manifest.json")
    parser.add_argument("--worker", help=argparse.SUPPRESS)
    parser.add_argument("--uia-only", action="store_true", help="只执行 UIA 名称、焦点和主题验证")
    defaults = ("inbox-light", "inbox-dark", "light-titlebar", "reader-plain", "settings-appearance",
                "tooltip", "row-focus", "row-open", "reader-find-line", "reader-quote-keyboard")
    supported = (*defaults, "menu-folder", "quick-filters-narrow")
    parser.add_argument("--scenarios", default=",".join(defaults), help="逗号分隔的隔离场景")
    args = parser.parse_args()
    scenarios = tuple(dict.fromkeys(args.scenarios.split(",")))
    if any(scene not in supported for scene in scenarios):
        parser.error("未知验收场景")
    out = args.out.resolve()
    if not out.is_relative_to((ROOT / ".tmp/native-acceptance").resolve()):
        parser.error("输出必须位于 .tmp/native-acceptance 内")
    if args.worker:
        try:
            return run_worker(out, args.worker, scenarios, args.manifest.resolve(), args.uia_only)
        except Exception as error:
            write_json(out / "worker-error.json", {"error": str(error),
                                                  "traceback": traceback.format_exc()})
            return 2
    out.mkdir(parents=True)
    print(f"验收输出 {out}", flush=True)
    try:
        return controller(out, args.manifest.resolve(), scenarios, args.uia_only)
    except (OSError, ValueError, TimeoutError) as error:
        write_json(out / "controller-error.json", {"error": str(error)})
        print(error, file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
