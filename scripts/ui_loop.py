#!/usr/bin/env python3
"""使用隔离的 ARM64 开发构建逐场景采集 Mailbox 原生窗口。"""

import argparse
import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
import os
from pathlib import Path
import queue
import re
import struct
import subprocess
import sys
import threading
import time
import zlib


ROOT = Path(__file__).resolve().parents[1]
OUTPUT = Path(os.environ.get("MAILBOX_UI_LOOP_OUTPUT_DIR", ROOT / ".tmp" / "ui-loop")).resolve()
TARGET = Path(os.environ.get("MAILBOX_UI_LOOP_TARGET_DIR", OUTPUT / "target")).resolve()
EXE = TARGET / "debug" / "mailbox-app.exe"
SCENARIOS = dict.fromkeys((
    "inbox-light", "light-titlebar", "inbox-dark", "inbox-compact", "reader-plain",
    "reader-remote-blocked", "list-hover", "compose", "compose-dark", "compose-account", "settings-accounts",
    "settings-appearance", "settings-agents", "agent-confirm", "workspace-ai", "workspace-rules", "workspace-rules-empty",
    "narrow", "en-US", "tooltip", "reader-find", "reader-find-next", "reader-quote-keyboard",
    "starred-hover", "compose-empty", "plain-quote-service", "reader-find-quote", "reader-find-quote-expand",
), (1440, 900))
SCENARIOS.update({
    "narrow": (820, 900), "narrow-compose-account": (820, 900),
    "starred-hover-narrow": (820, 900), "row-focus": (480, 420),
    "starred-hover-tooltip": (820, 900), "list-hover-narrow": (820, 900),
    "row-open": (480, 420), "reader-find-line": (480, 420),
    "reader-find-quote-480": (480, 420), "reader-find-quote-expand-480": (480, 420),
    "settings-accounts-480": (480, 420), "workspace-rules-480": (480, 420),
    "settings-accounts-480-more": (480, 420),
    "en-US-1024": (1024, 768), "en-US-1024-more": (1024, 768),
    "min-reader": (480, 420), "min-reader-find": (480, 420), "min-compose": (480, 420),
    "min-compose-account": (480, 420),
    "resp-1024": (1024, 768), "resp-1024-settings": (1024, 768),
    "resp-1280": (1280, 800), "resp-1280-settings": (1280, 800),
    "resp-1920": (1920, 1080), "resp-1920-settings": (1920, 1080),
    "resp-reader-narrow": (1100, 800), "reader-more": (1100, 800),
})
SCENARIOS.update(dict.fromkeys(("reader-charset", "reader-charset-dark"), (1440, 900)))
SCENARIOS["reader-charset-refetch"] = (1440, 900)
for _scene in ("quota", "directory", "exclusions", "compose", "link", "error", "toast"):
    SCENARIOS[f"b1-{_scene}"] = (1440, 900)
    SCENARIOS[f"b1-{_scene}-dark"] = (480, 420)

NOTES = {
    "settings-agents": ["本机接口与全局技能设置。"],
    "agent-confirm": ["合成发送确认。验证拒绝焦点、单键阻断及 Enter 无法批准。"],
    "plain-quote-service": ["通过常规正文服务加载缓存 MIME，检查原生引用展开按钮已渲染。"],
    "min-reader-find": ["480×420，长主题、远图阻挡提示和正文查找同屏。"],
    "row-focus": ["从 Tab 顺序取得行焦点，用方向键移动并用 Space 批选，阅读器保持关闭。"],
    "row-open": ["窄窗先取得列表行焦点，再按 Enter 打开该邮件。"],
    "reader-find-line": ["输入内按 Enter、Shift+Enter 和 Enter，定位到超长段落最后一处命中。"],
    "reader-remote-blocked": ["打开含远图与已缓存摘要的夹具邮件，保留初始折叠状态。"],
    "tooltip": ["悬停阅读器的查找图标。"],
    "reader-more": ["打开 1100px 阅读器的更多操作菜单。"],
    "reader-find": ["进入正文查找状态。"],
    "light-titlebar": ["窗口以深色启动，采集前切换固定浅色，记录实时 DWM 更新。"],
    "compose-account": ["打开新撰写邮件并展开可用发件账户。"],
}

for scene, dimensions in {
    "quick-filters-480": (480, 420), "quick-filters-1024": (1024, 768),
    "quick-filters-1440": (1440, 900), "quick-filters-narrow": (1440, 900),
    "list-empty-snippet": (1440, 900), "menu-row": (1440, 900),
    "menu-row-multi": (1440, 900), "menu-folder": (1440, 900),
    "menu-reader": (1440, 900), "reader-selection": (1440, 900),
    "drag-messages": (1440, 900), "drag-folder-deny": (1440, 900),
}.items():
    SCENARIOS[scene] = dimensions
    SCENARIOS[f"{scene}-dark"] = dimensions
for _scene, _size in {
    "sort-menu": (1440, 900), "sort-control": (1440, 900), "sort-control-480": (480, 420),
    "search-sorted": (1440, 900), "search-sorted-480": (480, 420), "search-help": (1440, 900),
    "search-filtered": (1440, 900), "search-legacy-sort": (1440, 900),
    "drag-hierarchy-missing": (1440, 900), "drag-hierarchy-mismatch": (1440, 900),
    "search-help-480": (480, 700), "search-advanced": (1440, 900), "search-diagnostic": (1440, 900),
    "search-positions-incomplete": (820, 900),
    "menu-empty-unconfirmed": (1440, 900), "empty-role-confirm": (1440, 900),
    "move-four-batches": (480, 700), "dot-hierarchy": (1440, 900),
}.items():
    SCENARIOS[_scene] = SCENARIOS[_scene + "-dark"] = _size
SCENARIOS["drag-messages-commit"] = (1440, 900)
for _name in ("outbox-sorted", "outbox-filter", "outbox-menu", "outbox-detail", "outbox-480"):
    SCENARIOS[_name] = SCENARIOS[f"{_name}-dark"] = (480, 420) if _name.endswith("-480") else (1440, 900)
SCENARIOS["drag-messages-rejected"] = (1440, 900)
SCENARIOS["drag-messages-unknown"] = (1440, 900)
SCENARIOS["menu-ordinary-trash"] = (1440, 900)
SCENARIOS["menu-ordinary-junk"] = (1440, 900)
SCENARIOS["empty-trash-partial"] = (1440, 900)
SCENARIOS["en-US-empty-trash-partial-details"] = (480, 420)
SCENARIOS["reader-compact-480-attachments"] = (480, 420)
for b2_scene in (
    "directory", "accounts", "mail", "appearance", "privacy", "ai",
    "advanced", "search", "search-focus", "unsaved", "unsaved-choices", "deeplinks", "registry", "tools", "tools-pin",
    "ai-status-matrix", "signature-persist",
):
    SCENARIOS[f"b2-{b2_scene}"] = (1440, 900)
    SCENARIOS[f"b2-{b2_scene}-dark"] = (480, 700)
for _name, _size in {
    "menu-row-edge": (480, 420), "reader-selection-short": (480, 420),
    "menu-row-edge-last": (480, 420),
    "reader-compact-480": (480, 420), "reader-compact-1024": (1024, 600),
    "menu-row-mark-five": (1440, 900), "menu-row-outside": (1440, 900),
    "menu-reader-link": (1440, 900), "reader-input-shortcuts": (1440, 900),
    "menu-reader-address": (1440, 900),
    "compose-input-shortcuts": (1440, 900),
    "menu-trash": (1440, 900), "list-empty-snippet-single": (1440, 900),
    "empty-trash-confirm": (1440, 900), "empty-trash-denied": (1440, 900),
    "drag-folder-deny-release": (1440, 900),
    "drag-account-order": (1440, 900), "drag-folder-order": (1440, 900),
    "reader-copy-remote": (1440, 900),
    "menu-attachment": (1440, 900),
}.items():
    SCENARIOS[_name] = SCENARIOS[_name + "-dark"] = _size


for b3_tool in ("tempmail", "ai", "tasks", "contacts", "rules", "unsubscribe", "activity"):
    for b3_state in ("main", "empty", "error"):
        SCENARIOS[f"b3-{b3_tool}-{b3_state}"] = (1440, 900)
        SCENARIOS[f"b3-{b3_tool}-{b3_state}-dark"] = (480, 420)

for b4_scene in (
    "palette", "palette-search", "palette-disabled", "palette-enter", "palette-empty-folder", "shortcuts", "shortcuts-ai", "partial", "partial-long", "offline",
    "account-menu", "tool-menu", "rule-menu", "contact-menu", "task-menu",
    "label-menu", "temp-address-menu", "temp-mail-menu", "cleanup-menu", "reconnect",
    "rule-confirm", "temp-delete-confirm",
):
    SCENARIOS[f"b4-{b4_scene}"] = (1440, 900)
    SCENARIOS[f"b4-{b4_scene}-dark"] = (480, 700)
for b4_scene in ("empty-trash-local", "menu-row-cross-account"):
    SCENARIOS[b4_scene] = (1440, 900)
    SCENARIOS[f"{b4_scene}-dark"] = (480, 700)
SCENARIOS["agent-confirm-dark"] = (480, 420)
SCENARIOS.update(dict.fromkeys((
    "en-US-audit-settings-ai", "en-US-audit-settings-accounts",
    "en-US-audit-contacts", "en-US-audit-tasks",
), (1440, 900)))
for _name in (
    "b3-contacts-detail", "b3-rules-preview", "b3-tempmail-detail", "b3-tempmail-read-error",
    "b2-notification-controls", "b2-key-controls",
    "empty-trash-known", "audit-inbox-list", "audit-lock", "audit-loading", "audit-loading-long", "audit-loading-cancelled", "audit-list-empty",
    "audit-list-error", "audit-folder-tree", "audit-error-details",
    "compose-account", "compose-empty", "settings-notifications", "settings-signatures",
    "settings-tempmail", "workspace-tempmail", "workspace-rules", "workspace-ai",
    "workspace-rules-empty", "audit-tools-restored",
):
    SCENARIOS.setdefault(_name, (1440, 900))
    SCENARIOS.setdefault(f"{_name}-dark", (1440, 900))

UIA_ENTRY_SCENES = {
    "b3-tasks-form": ("b3-tasks-main", "新建待办", "Invoke"),
    "b3-contacts-form": ("b3-contacts-main", "新建联系人", "Invoke"),
    "b5a-contact-groups": ("b3-contacts-main", "群组", "Select"),
    "b5a-contact-vcards": ("b3-contacts-main", "vCard 导入与导出", "Expand"),
    "b5a-scoped-signature": ("b4-reconnect", "发信身份与签名", "Invoke"),
    "b5a-scoped-alerts": ("b4-reconnect", "该账户的提醒", "Invoke"),
}
for scene in ("b3-contacts-b6-tab-groups", "b3-contacts-b6-tab-vcards", "b6-batch-menu", "b6-batch-palette"):
    SCENARIOS.update({scene: (1440, 900), f"{scene}-dark": (480, 420)})
for _name in UIA_ENTRY_SCENES:
    SCENARIOS[_name] = SCENARIOS[f"{_name}-dark"] = (1440, 900)


class BitmapInfo(c.Structure):
    _fields_ = [
        ("size", w.DWORD), ("width", w.LONG), ("height", w.LONG),
        ("planes", w.WORD), ("bits", w.WORD), ("compression", w.DWORD),
        ("image_size", w.DWORD), ("x_resolution", w.LONG), ("y_resolution", w.LONG),
        ("colors", w.DWORD), ("important_colors", w.DWORD),
    ]


def api(library, name, result, *args):
    function = getattr(library, name)
    function.restype = result
    function.argtypes = args
    return function


class WindowsCapture:
    def __init__(self):
        user = c.WinDLL("user32", use_last_error=True)
        gdi = c.WinDLL("gdi32", use_last_error=True)
        kernel = c.WinDLL("kernel32", use_last_error=True)
        dwm = c.WinDLL("dwmapi")
        self.enum_callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
        self.enum_windows = api(user, "EnumWindows", w.BOOL, self.enum_callback, w.LPARAM)
        self.window_pid = api(user, "GetWindowThreadProcessId", w.DWORD, w.HWND, c.POINTER(w.DWORD))
        self.visible = api(user, "IsWindowVisible", w.BOOL, w.HWND)
        self.get_rect = api(user, "GetWindowRect", w.BOOL, w.HWND, c.POINTER(w.RECT))
        self.get_client = api(user, "GetClientRect", w.BOOL, w.HWND, c.POINTER(w.RECT))
        self.get_dpi = api(user, "GetDpiForWindow", w.UINT, w.HWND)
        self.foreground = api(user, "GetForegroundWindow", w.HWND)
        self.frame_bounds = api(dwm, "DwmGetWindowAttribute", w.LONG, w.HWND, w.DWORD, c.c_void_p, w.DWORD)
        self.print_window = api(user, "PrintWindow", w.BOOL, w.HWND, w.HDC, w.UINT)
        self.create_dc = api(gdi, "CreateCompatibleDC", w.HDC, w.HDC)
        self.delete_dc = api(gdi, "DeleteDC", w.BOOL, w.HDC)
        self.create_bitmap = api(gdi, "CreateDIBSection", w.HBITMAP, w.HDC, c.POINTER(BitmapInfo), w.UINT,
                                 c.POINTER(c.c_void_p), w.HANDLE, w.DWORD)
        self.select_object = api(gdi, "SelectObject", w.HANDLE, w.HDC, w.HANDLE)
        self.delete_object = api(gdi, "DeleteObject", w.BOOL, w.HANDLE)
        self.stretch_mode = api(gdi, "SetStretchBltMode", c.c_int, w.HDC, c.c_int)
        self.stretch = api(gdi, "StretchBlt", w.BOOL, w.HDC, *([c.c_int] * 4), w.HDC,
                           *([c.c_int] * 4), w.DWORD)
        self.flush = api(gdi, "GdiFlush", w.BOOL)
        self.open_process = api(kernel, "OpenProcess", w.HANDLE, w.DWORD, w.BOOL, w.DWORD)
        self.terminate = api(kernel, "TerminateProcess", w.BOOL, w.HANDLE, w.UINT)
        self.wait = api(kernel, "WaitForSingleObject", w.DWORD, w.HANDLE, w.DWORD)
        self.close = api(kernel, "CloseHandle", w.BOOL, w.HANDLE)
        dpi_aware = api(user, "SetProcessDpiAwarenessContext", w.BOOL, w.HANDLE)
        dpi_aware(c.c_void_p(-4))  # 物理像素，避免与 DWM 边界口径不同。

    def window_for(self, pid):
        candidates = []

        @self.enum_callback
        def visit(hwnd, _):
            owner, rect = w.DWORD(), w.RECT()
            self.window_pid(hwnd, c.byref(owner))
            if owner.value == pid and self.visible(hwnd) and self.get_rect(hwnd, c.byref(rect)):
                candidates.append(((rect.right - rect.left) * (rect.bottom - rect.top), hwnd))
            return True

        self.enum_windows(visit, 0)
        if not candidates:
            raise RuntimeError(f"PID {pid} 没有可见窗口")
        return max(candidates)[1]

    def dib(self, width, height):
        info = BitmapInfo(c.sizeof(BitmapInfo), width, -height, 1, 32)
        pixels = c.c_void_p()
        dc = self.create_dc(None)
        if not dc:
            raise c.WinError(c.get_last_error())
        bitmap = self.create_bitmap(dc, c.byref(info), 0, c.byref(pixels), None, 0)
        if not bitmap:
            self.delete_dc(dc)
            raise c.WinError(c.get_last_error())
        previous = self.select_object(dc, bitmap)
        return dc, bitmap, previous, pixels

    def release(self, surface):
        dc, bitmap, previous, _ = surface
        self.select_object(dc, previous)
        self.delete_object(bitmap)
        self.delete_dc(dc)

    def verify_window_size(self, hwnd, width, height):
        rect, dpi = w.RECT(), self.get_dpi(hwnd)
        if not dpi or not self.get_client(hwnd, c.byref(rect)):
            raise RuntimeError("无法读取目标窗口的客户区或 DPI")
        physical = (rect.right - rect.left, rect.bottom - rect.top)
        logical = tuple(round(side * 96 / dpi, 2) for side in physical)
        if any(abs(actual - expected) > 2 for actual, expected in zip(logical, (width, height))):
            raise RuntimeError(f"客户区逻辑尺寸 {logical} 与请求 {(width, height)} 不符")
        return {"dpi": dpi, "client_px": physical, "client_dip": logical}

    def capture(self, hwnd, width, height, client_size=None):
        rect, frame = w.RECT(), w.RECT()
        if client_size is None:
            if not self.get_rect(hwnd, c.byref(rect)):
                raise c.WinError(c.get_last_error())
            src_w, src_h = rect.right - rect.left, rect.bottom - rect.top
        else:
            src_w, src_h = client_size
        if src_w < 100 or src_h < 100:
            raise RuntimeError(f"窗口尺寸异常 {src_w}×{src_h}")
        left, top, right, bottom = (0, 0, src_w, src_h)
        if client_size is None and self.frame_bounds(hwnd, 9, c.byref(frame), c.sizeof(frame)) == 0:
            left, top = max(0, frame.left - rect.left), max(0, frame.top - rect.top)
            right, bottom = min(src_w, frame.right - rect.left), min(src_h, frame.bottom - rect.top)
        source = self.dib(src_w, src_h)
        try:
            flags = 2 if client_size is None else 3  # PW_RENDERFULLCONTENT | PW_CLIENTONLY
            if not self.print_window(hwnd, source[0], flags):
                raise RuntimeError(f"PrintWindow flags={flags} 失败")
            destination = self.dib(width, height)
            try:
                self.stretch_mode(destination[0], 4)  # HALFTONE
                if not self.stretch(destination[0], 0, 0, width, height, source[0], left, top,
                                    right - left, bottom - top, 0x00CC0020):  # SRCCOPY
                    raise c.WinError(c.get_last_error())
                self.flush()
                pixels = c.string_at(destination[3], width * height * 4)
                return pixels, (right - left, bottom - top)
            finally:
                self.release(destination)
        finally:
            self.release(source)


def png_bytes(bgra, width, height):
    rgb = bytearray(width * height * 3)
    rgb[0::3], rgb[1::3], rgb[2::3] = bgra[2::4], bgra[1::4], bgra[0::4]
    stride = width * 3
    pixels = b"".join(b"\0" + rgb[i:i + stride] for i in range(0, len(rgb), stride))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(pixels, 6)) + chunk(b"IEND", b"")


def read_signals(stream, signals):
    with stream:
        for line in stream:
            signals.put(line.rstrip())
    signals.put(None)


def inspect_uia(hwnd, pid, action="Stateful", name=None):
    powershell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    probe = ROOT / "tests/tour/native_acceptance/uia.ps1"
    args = [str(powershell), "-NoProfile", "-NonInteractive", "-File", str(probe),
            "-Window", str(hwnd), "-TargetPid", str(pid), "-Action", action]
    if name is not None:
        args.extend(("-Name", name))
    result = subprocess.run(args, capture_output=True, encoding="utf-8", errors="replace",
                            creationflags=subprocess.CREATE_NO_WINDOW)
    if result.returncode:
        return {"error": result.stderr.strip()[-900:]}
    return json.loads(result.stdout)


def capture_scene(windows, folder, scenario, size_override, verify_window_size, natural_exit):
    width, height = size_override or SCENARIOS[scenario]
    notes = NOTES.get(scenario, [])
    launch_scene, invoke_label, uia_action = scenario, None, "Invoke"
    if scenario.removesuffix("-dark") in UIA_ENTRY_SCENES:
        launch_scene, label, uia_action = UIA_ENTRY_SCENES[scenario.removesuffix("-dark")]
        launch_scene += "-dark" if scenario.endswith("-dark") else ""
        if natural_exit:
            invoke_label = label
    if natural_exit and scenario in {"b4-rule-confirm", "b4-rule-confirm-dark"}:
        launch_scene = scenario.replace("b4-rule-confirm", "b3-rules-main")
        invoke_label = "重应用近期收件箱"
    if natural_exit and os.environ.get("MAILBOX_UI_REVIEW_HELP_VIA_UIA") and scenario in {
        "search-help", "search-help-dark"
    }:
        launch_scene = scenario.replace("search-help", "audit-inbox-list")
        invoke_label = "搜索语法"
    command = [str(EXE), "--ui-scenario", launch_scene]
    if size_override is not None:
        command.extend(("--ui-size", f"{width}x{height}"))
    output = folder / f"{scenario}.png"
    output.unlink(missing_ok=True)
    result = {"id": scenario, "width": width, "height": height, "sha256": None, "error": None,
              "notes": notes, "window_logical_size": (width, height)}
    start = time.monotonic()
    child = None
    charset_fixture = scenario.startswith("reader-charset")
    graceful = natural_exit or scenario.startswith("outbox-") or charset_fixture
    stateful = natural_exit and scenario.startswith(("b1-quota", "outbox-sorted", "settings-notifications", "settings-signatures", "b2-privacy"))
    visual_only = os.environ.get("MAILBOX_UI_LOOP_VISUAL_ONLY") == "1"
    uia_tree = natural_exit and not visual_only and scenario.startswith(("audit-lock", "empty-trash-confirm", "empty-trash-known", "b4-label-menu",
                                                     "b5a-contact-", "b6-batch-menu",
                                                     "settings-notifications", "settings-signatures", "b2-privacy",
                                                     "b2-notification-controls", "b2-key-controls", "b3-contacts-main"))
    ready_timeout = 180 if graceful else 40
    exit_timeout = 30 if graceful else 5
    diagnostics = []
    env = os.environ.copy()
    env["TEMP"] = env["TMP"] = str(folder)
    env.pop("MAILBOX_UI_PROFILE_TOKEN", None)
    if graceful:
        env["MAILBOX_UI_AUDIT_EXIT"] = "1"
        env.pop("MAILBOX_UI_CONTRACT_EXIT", None)
    if stateful or uia_tree:
        env["MAILBOX_UI_AUDIT_EXIT_MS"] = "15000"
    if invoke_label is not None:
        env["MAILBOX_UI_AUDIT_EXIT_MS"] = "15000"
    if invoke_label is not None and scenario.startswith("b5a-contact-"):
        env["MAILBOX_UI_AUDIT_EXIT_MS"] = "90000"
        exit_timeout = 95
    profiles_before = set(folder.glob("mailbox-ui-*"))
    try:
        with subprocess.Popen(command, cwd=ROOT, env=env,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                              errors="replace", creationflags=subprocess.CREATE_NO_WINDOW |
                              subprocess.BELOW_NORMAL_PRIORITY_CLASS) as launcher:
            signals = queue.Queue()
            reader = threading.Thread(target=read_signals, args=(launcher.stdout, signals), daemon=True)
            reader.start()
            try:
                ready = False
                pid = None
                while not (child and ready):
                    remaining = ready_timeout - (time.monotonic() - start)
                    if remaining <= 0:
                        raise TimeoutError("等待 UI_READY 超时")
                    try:
                        line = signals.get(timeout=remaining)
                    except queue.Empty as error:
                        raise TimeoutError("等待 UI_READY 超时") from error
                    if line is None:
                        reason = next((item.removeprefix("UI_ERROR ") for item in reversed(diagnostics)
                                       if item.startswith("UI_ERROR ")), None)
                        raise RuntimeError(reason or "采集进程在 UI_READY 前退出")
                    if line.startswith("UI_PID ") and pid is None:
                        pid = int(line.removeprefix("UI_PID "))
                        result["target_pid"] = pid
                        child = windows.open_process(0x100000 if graceful else 0x100001, False, pid)
                        if not child:
                            raise c.WinError(c.get_last_error())
                    elif line == "UI_READY":
                        ready = True
                    elif line.startswith("UI_ISOLATION "):
                        result["isolation"] = json.loads(line.removeprefix("UI_ISOLATION "))
                    elif line.startswith("UI_READER_OCCUPANCY "):
                        result["reader_occupancy"] = json.loads(line.removeprefix("UI_READER_OCCUPANCY "))
                    elif line.startswith("UI_DRAG_GEOMETRY "):
                        result["drag_geometry"] = json.loads(line.removeprefix("UI_DRAG_GEOMETRY "))
                    elif line.startswith("UI_B1_CHECK "):
                        result.setdefault("checks", []).append(line.removeprefix("UI_B1_CHECK "))
                    elif line.startswith("UI_B2_CHECK "):
                        result.setdefault("checks", []).append(line.removeprefix("UI_B2_CHECK "))
                    elif line.startswith("UI_B3_CHECK "):
                        result.setdefault("checks", []).append(line.removeprefix("UI_B3_CHECK "))
                    elif line.startswith("UI_B4_CHECK "):
                        result.setdefault("checks", []).append(line.removeprefix("UI_B4_CHECK "))
                    elif line.startswith("UI_B4_MENU "):
                        result["menu_signature"] = line.removeprefix("UI_B4_MENU ")
                    else:
                        diagnostics.append(line)
                isolation = result.get("isolation", {})
                if not (isolation.get("isolated_profile") is True
                        and isolation.get("credential_backend") == "memory"
                        and isolation.get("memory_secret_operations", 0) > 0
                        and isolation.get("network_denied") is True):
                    raise RuntimeError("未收到有效的采集隔离回执")
                hwnd = windows.window_for(pid)
                time.sleep(0.15)  # 让 DWM 提交最后一帧。
                if invoke_label is not None:
                    result["launch_scenario"] = launch_scene
                    activation = inspect_uia(hwnd, pid, uia_action, invoke_label)
                    result["uia_confirmation_trigger"] = activation
                    activation_key = {"Invoke": "invoked", "Select": "selected", "Expand": "expanded"}[uia_action]
                    if activation.get(activation_key, {}).get("pid") != pid:
                        raise RuntimeError(f"隔离窗口未触发 {invoke_label}")
                    time.sleep(0.15)
                result["target_was_foreground"] = bool(hwnd == windows.foreground())
                if result["target_was_foreground"]:
                    raise RuntimeError("采集窗口出现在前台")
                client_size = None
                if verify_window_size:
                    result["window_geometry"] = windows.verify_window_size(hwnd, width, height)
                    client_size = result["window_geometry"]["client_px"]
                pixels, source = windows.capture(hwnd, width, height, client_size)
                result["source_size"] = source
                if verify_window_size and abs(source[0] * height / (source[1] * width) - 1) > 0.02:
                    raise RuntimeError(f"源帧 {source} 与输出 {(width, height)} 宽高比不符")
                colors = len({pixels[i:i+3] for i in range(0, len(pixels), 31 * 4)})
                result["distinct_sampled_colors"] = colors
                if colors < 16:
                    raise RuntimeError(f"画面近乎空白，仅采到 {colors} 种颜色")
                data = png_bytes(pixels, width, height)
                output.write_bytes(data)
                result["sha256"] = hashlib.sha256(data).hexdigest()
                result["capture_method"] = ("PrintWindow(PW_RENDERFULLCONTENT | PW_CLIENTONLY)"
                                            if verify_window_size else "PrintWindow(PW_RENDERFULLCONTENT)")
                if graceful and scenario.startswith("b2-tools-pin") and env.get("MAILBOX_UI_REVIEW_SAVE_PIN"):
                    for profile in set(folder.glob("mailbox-ui-*")) - profiles_before:
                        prefs = profile / ".config" / "mailbox" / "native-ui.json"
                        if prefs.is_file():
                            snapshot = prefs.read_bytes()
                            if json.loads(snapshot).get("pinned_tool") == "tasks":
                                (folder / "pin-snapshot.json").write_bytes(snapshot)
                                result["pin_snapshot_sha256"] = hashlib.sha256(snapshot).hexdigest()
                if uia_tree:
                    tree = result["uia_tree"] = inspect_uia(hwnd, pid, "Tree")
                    if scenario.startswith("b5a-contact-"):
                        from ui_loop_b6 import verify_contact_uia
                        result["contact_uia"] = verify_contact_uia(scenario, tree, inspect_uia, hwnd, pid)
                    if stateful:
                        result["uia_stateful"] = {**tree, "nodes": [
                            node for node in tree.get("nodes", []) if node.get("toggled") is not None
                        ]}
                elif stateful:
                    result["uia_stateful"] = inspect_uia(hwnd, pid)
                if scenario in {"light-titlebar", "inbox-dark"} and height > 47:
                    def sampled_rgb(x, y):
                        offset = (y * width + x) * 4
                        return "#" + pixels[offset:offset + 3][::-1].hex()

                    result["caption_sample_rgb"] = sampled_rgb(width // 3, 11)
                    result["toolbar_sample_rgb"] = sampled_rgb(width // 4, 47)
            finally:
                if child:
                    if not graceful and windows.wait(child, 0) != 0:
                        windows.terminate(child, 0)
                    result["target_exited"] = windows.wait(child, exit_timeout * 1000) == 0
                    windows.close(child)
                try:
                    launcher.wait(timeout=exit_timeout)
                except subprocess.TimeoutExpired:
                    if not graceful:
                        launcher.kill()
                        launcher.wait(timeout=5)
                reader.join(timeout=1)
                while not signals.empty():
                    line = signals.get_nowait()
                    if line:
                        diagnostics.append(line)
                if launcher.returncode == 77:
                    raise RuntimeError("采集触发了原生凭据调用拒绝入口")
                if result.get("target_exited") is False:
                    raise RuntimeError(f"采集 PID {pid} 未退出")
    except (OSError, RuntimeError, ValueError) as error:
        result["error"] = str(error)
    result["profile_removed"] = set(folder.glob("mailbox-ui-*")).issubset(profiles_before)
    if diagnostics and (result["error"] or any(line.startswith("UI_PROFILE_CLEANUP") for line in diagnostics)):
        result["diagnostics"] = diagnostics[-12:]
    result["elapsed_seconds"] = round(time.monotonic() - start, 3)
    return result


def build():
    env = os.environ.copy()
    env["CARGO_INCREMENTAL"] = "0"
    env["CARGO_PROFILE_DEV_DEBUG"] = "0"
    perl = Path("C:/msys64/clangarm64/bin/perl.exe")
    if perl.is_file():
        env.setdefault("PERL", str(perl))
    env.pop("CARGO_BUILD_TARGET", None)
    subprocess.run(["cargo", "build", "-j", str(max(1, (os.cpu_count() or 1) // 2)),
                    "-p", "mailbox-gpui", "--bin", "mailbox-app", "--features",
                    "ui-harness", "--target-dir", str(TARGET)], cwd=ROOT, env=env, check=True)


def capture_binary_hash():
    image = EXE.read_bytes()
    if b"MAILBOX_UI_PROFILE_TOKEN" not in image:
        raise RuntimeError("采集构建缺少隔离资料目录入口")
    # PE 导入名以 NUL 结尾。阻止 --skip-build 启动仍连接原生凭据 API 的旧二进制。
    if re.search(rb"Cred(?:Read|Write|Delete|Enumerate)[AW]\x00", image):
        raise RuntimeError("采集构建仍包含原生凭据 API 导入")
    return hashlib.sha256(image).hexdigest()


def capture(args):
    chosen = tuple(dict.fromkeys(args.scenarios.split(","))) if args.scenarios is not None else tuple(SCENARIOS)
    unknown = [scenario for scenario in chosen if scenario not in SCENARIOS]
    if unknown:
        raise ValueError(f"未知场景 {unknown}")
    folder = OUTPUT / f"round-{args.round}"
    folder.mkdir(parents=True, exist_ok=True)
    sys.path.insert(0, str(ROOT / "tests/tour/native_acceptance"))
    from probe import current_desktop_name, input_desktop_name, run_private_desktop

    if args.private_desktop is None:
        if not args.skip_build:
            build()
        command = [str(Path(__file__).resolve()), "capture", "--round", str(args.round),
                   "--skip-build", "--scenarios", ",".join(chosen)]
        if args.ui_size is not None:
            command.extend(("--ui-size", "x".join(map(str, args.ui_size))))
        if args.verify_window_size:
            command.append("--verify-window-size")
        if args.natural_exit:
            command.append("--natural-exit")
        result = run_private_desktop(
            folder, lambda desktop: [*command, "--private-desktop", desktop],
            max(120, sum(215 if args.natural_exit or scene.startswith(("outbox-", "reader-charset")) else 55
                         for scene in chosen)),
            force_cleanup=not args.natural_exit and not all(
                scene.startswith(("outbox-", "reader-charset")) for scene in chosen))
        print(folder / "manifest.json")
        return result

    if (current_desktop_name() != args.private_desktop
            or input_desktop_name() == args.private_desktop):
        raise RuntimeError("截图进程未连接到预期的非输入桌面")
    with (folder / "capture.log").open("w", encoding="utf-8") as log:
        return capture_on_desktop(args, folder, chosen, log)


def capture_on_desktop(args, folder, chosen, log):
    report = {"round": args.round, "scenarios": [], "build_error": None}
    try:
        if not EXE.is_file():
            raise FileNotFoundError(f"未找到采集构建 {EXE}")
        print("核验采集构建", file=log, flush=True)
        report["binary_sha256"] = capture_binary_hash()
        report["native_credential_imports"] = []
        print("初始化 Win32 采集", file=log, flush=True)
        windows = WindowsCapture()
        for scene in chosen:
            print(f"采集 {scene}", file=log, flush=True)
            result = capture_scene(
                windows, folder, scene, args.ui_size, args.verify_window_size, args.natural_exit)
            report["scenarios"].append(result)
            verdict = result["error"] or f"{result['width']}×{result['height']} px"
            print(f"  {verdict} · {result['elapsed_seconds']:.2f}s", file=log, flush=True)
            if result.get("target_exited") is False or not result["profile_removed"]:
                raise RuntimeError("停止采集并回收本次私有桌面进程组")
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        report["build_error"] = str(error)
        print(error, file=log, flush=True)
    finally:
        manifest = folder / "manifest.json"
        manifest.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return int(bool(report["build_error"] or
                    any(entry["error"] for entry in report["scenarios"])))


def contact_sheet(args):
    try:
        from PIL import Image, ImageDraw
    except ImportError:
        print("未安装 Pillow，已跳过总览图。")
        return 0
    folder = OUTPUT / f"round-{args.round}"
    manifest = json.loads((folder / "manifest.json").read_text(encoding="utf-8"))
    names = [item["id"] for item in manifest["scenarios"] if item.get("sha256")]
    if not names:
        raise ValueError("本轮没有可用截图")
    sheet = Image.new("RGB", (1200, ((len(names) + 2) // 3) * 270), "#edece9")
    draw = ImageDraw.Draw(sheet)
    for index, name in enumerate(names):
        left, top = (index % 3) * 400 + 10, (index // 3) * 270 + 10
        draw.text((left, top), name, fill="#222222")
        with Image.open(folder / f"{name}.png") as image:
            image.thumbnail((380, 237))
            sheet.paste(image, (left, top + 18))
    sheet.save(folder / "contact-sheet.png")
    print(folder / "contact-sheet.png")
    return 0


def parse_size(value):
    width, _, height = value.lower().partition("x")
    if width.isascii() and height.isascii() and width.isdecimal() and height.isdecimal():
        size = (int(width), int(height))
        if all(0 < side <= 65535 for side in size):
            return size
    raise argparse.ArgumentTypeError("尺寸需为 WxH，宽高均为 1–65535 的整数")


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="command", required=True)
    capture_args = actions.add_parser("capture")
    capture_args.add_argument("--round", type=int, required=True)
    capture_args.add_argument("--scenarios", help="逗号分隔的场景 ID")
    capture_args.add_argument("--ui-size", type=parse_size, metavar="WxH", help="覆盖场景的窗口逻辑尺寸与输出像素")
    capture_args.add_argument("--verify-window-size", action="store_true", help="核验 HWND 的 DPI、客户区逻辑尺寸与源帧宽高比")
    capture_args.add_argument("--skip-build", action="store_true")
    capture_args.add_argument("--natural-exit", action="store_true", help="等待夹具自行退出，不终止进程")
    capture_args.add_argument("--private-desktop", help=argparse.SUPPRESS)
    sheet_args = actions.add_parser("contact-sheet")
    sheet_args.add_argument("--round", type=int, required=True)
    args = parser.parse_args()
    if args.round < 0:
        parser.error("轮次不能小于 0")
    try:
        if args.command == "contact-sheet":
            return contact_sheet(args)
        if sys.platform != "win32":
            parser.error("原生窗口采集需要 Windows")
        if args.verify_window_size and args.ui_size is None:
            parser.error("--verify-window-size 需要显式 --ui-size")
        return capture(args)
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    raise SystemExit(main())
