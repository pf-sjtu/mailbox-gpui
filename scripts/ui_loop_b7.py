"""B7 原生 UIA 断言，截图与桌面隔离沿用 ui_loop.py。"""

import json
import os
from pathlib import Path
import sys
import time

import ui_loop


TRIGGERS = {
    "b7-accounts": ("account-more-anchor-0", "Studio"),
    "b7-reader": ("reader-more-anchor", "更多邮件操作"),
    "b7-categories": ("category-more-anchor", "更多"),
    "b7-layout": ("pane-layout-anchor", "布局"),
    "b7-rules": ("rule-account-anchor", "账户"),
    "b7-compose-account": ("compose-account-anchor", "发件账户"),
    "b7-compose-identity": ("compose-identity-anchor", "身份"),
    "b7-compose-signature": ("compose-signature-anchor", "签名"),
    "b7-compose-template": ("compose-template-anchor", "模板"),
    "b7-compose-send": ("send-options-anchor", "发送选项"),
    "b7-compose-attachments": ("compact-attachments-anchor", "附件 0"),
    "b7-compose-format": ("compose-format-anchor", "正文格式"),
}

READ_UIA = ui_loop.inspect_uia


def inspect_uia(hwnd, pid, action="Stateful", name=None):
    if name not in TRIGGERS:
        return READ_UIA(hwnd, pid, action, name)
    automation_id, menu_name = TRIGGERS[name]
    before = READ_UIA(hwnd, pid, "Tree")
    buttons = [node for node in before.get("nodes", [])
               if node["automation_id"] == automation_id]
    if len(buttons) != 1:
        raise RuntimeError(f"{name} 找到 {len(buttons)} 个触发器 · {before.get('error') or ''}")
    trigger = buttons[0]
    if not (trigger["enabled"] and trigger["focusable"] and "Invoke" in trigger["patterns"]):
        raise RuntimeError(f"{name} 触发器不可调用 · {trigger}")
    result = READ_UIA(hwnd, pid, "Invoke", trigger["name"])
    if result.get("invoked", {}).get("automation_id") != automation_id:
        raise RuntimeError(f"{name} Invoke 未命中指定控件 · {result}")
    for _ in range(4):
        after = READ_UIA(hwnd, pid, "Tree")
        menu = next((node for node in after.get("nodes", [])
                     if node["role"] == "Menu" and node["name"] == menu_name), None)
        if menu:
            break
        time.sleep(0.15)
    if not menu:
        names = [node["name"] for node in after.get("nodes", []) if node["role"] == "Menu"]
        raise RuntimeError(f"{name} Invoke 后找不到菜单 {menu_name} · {names}")
    items = [node for node in after["nodes"] if node["path"].startswith(menu["path"] + ".")
             and node["role"] in {"MenuItem", "RadioButton", "CheckBox"}]
    def callable_item(item):
        pattern = "SelectionItem" if item["role"] == "RadioButton" else "Invoke"
        return pattern in item["patterns"]

    if not items or any(item["enabled"] != callable_item(item) for item in items):
        raise RuntimeError(f"{name} 菜单项调用模式与可用状态不符 · {items}")
    disabled = [item for item in items if not item["enabled"]]
    if name == "b7-accounts":
        if not any(item["name"] == "上移 · 已是第一个账户" for item in disabled):
            raise RuntimeError(f"首账户的上移未正确禁用 · {items}")
        account_buttons = [node for node in before["nodes"]
                           if (node["automation_id"] or "").startswith("account-more-anchor-")]
        if len(account_buttons) != 5 or any("Invoke" not in node["patterns"] for node in account_buttons):
            raise RuntimeError(f"五条账户菜单触发器未全部支持 Invoke · {account_buttons}")
        result["account_triggers"] = account_buttons
    return {**result, "menu": menu, "items": items, "disabled_items": disabled}


def main():
    # 以同一个脚本重启 worker，从而在私有桌面也加载 B7 断言。
    ui_loop.__file__ = str(Path(__file__).resolve())
    ui_loop.inspect_uia = inspect_uia
    width = int(sys.argv[sys.argv.index("--ui-size") + 1].split("x")[0])
    for name in TRIGGERS:
        ui_loop.SCENARIOS[name] = ui_loop.SCENARIOS[name + "-dark"] = (1440, 900)
        if ((width > 800 and name in {"b7-accounts", "b7-rules", "b7-compose-attachments", "b7-compose-format"})
                or (width <= 800 and name in {"b7-layout", "b7-categories"})):
            continue
        ui_loop.UIA_ENTRY_SCENES[name] = (name, name, "Invoke")
    if "--natural-exit" not in sys.argv or "--skip-build" not in sys.argv:
        raise RuntimeError("B7 使用已构建的隔离 Debug 夹具并等待自然退出")
    if "MAILBOX_UI_LOOP_OUTPUT_DIR" not in os.environ or "MAILBOX_UI_LOOP_TARGET_DIR" not in os.environ:
        raise RuntimeError("B7 需要指定截图及 Debug 构建目录")
    expected = os.environ.get("MAILBOX_UI_B7_EXE_SHA256")
    if not expected or ui_loop.capture_binary_hash() != expected.lower():
        raise RuntimeError("B7 采集构建与指定 SHA-256 不一致")
    result = ui_loop.main()
    if "--private-desktop" in sys.argv:
        return result
    round_number = int(sys.argv[sys.argv.index("--round") + 1])
    manifest = ui_loop.OUTPUT / f"round-{round_number}" / "manifest.json"
    if not manifest.is_file():
        return result
    report = json.loads(manifest.read_text(encoding="utf-8"))
    keyboard_failures = []
    for scenario in report["scenarios"]:
        if not scenario.get("uia_confirmation_trigger"):
            continue
        checks = " ".join(scenario.get("checks", []))
        expected_checks = {"tab_reached=true", "keyboard_open=true", "arrow_moves=true",
                           "escape_restored=true"}
        if scenario["id"].startswith("b7-accounts"):
            expected_checks.add("disabled_guard=Some(true)")
        if not all(check in checks for check in expected_checks):
            keyboard_failures.append(scenario["id"])
    report["keyboard_failures"] = keyboard_failures
    manifest.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return int(bool(result or keyboard_failures))


if __name__ == "__main__":
    raise SystemExit(main())
