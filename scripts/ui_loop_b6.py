"""B6 私有桌面 UIA 回归断言。"""


import time


def verify_contact_uia(scenario, tree, inspect_uia, hwnd, pid):
    nodes = tree.get("nodes", [])
    if scenario.startswith("b5a-contact-groups"):
        selected = {
            node["name"]: node["selected"]
            for node in nodes
            if "SelectionItem" in node["patterns"]
            and node["name"] in {"联系人", "群组", "已删除"}
        }
        if selected != {"联系人": False, "群组": True, "已删除": False}:
            raise RuntimeError(f"联系人分段 Select 后的选中状态不正确：{selected}")
        return {"selection_after_select": selected}

    buttons = {
        node["name"] for node in nodes if node["role"] == "Button"
    }
    expected = {"导入 vCard", "导出本页 vCard 到剪贴板"}
    label = "vCard 导入与导出"
    if not expected <= buttons or expansion(tree, label) != "Expanded":
        raise RuntimeError(f"vCard 展开状态不正确，缺少控件：{sorted(expected - buttons)}")
    collapse = inspect_uia(hwnd, pid, "Collapse", label)
    if collapse.get("collapsed", {}).get("pid") != pid:
        raise RuntimeError(f"隔离窗口未折叠 {label}")
    time.sleep(0.15)
    collapsed_tree = inspect_uia(hwnd, pid, "Tree")
    if expansion(collapsed_tree, label) != "Collapsed" or any(
        node["name"] in expected for node in collapsed_tree.get("nodes", [])
    ):
        raise RuntimeError("vCard 折叠后状态未更新或仍有子控件")
    return {"buttons_after_expand": sorted(expected), "collapse_verified": True}


def expansion(tree, label):
    return next(
        (node["expansion"] for node in tree.get("nodes", []) if node["name"] == label),
        None,
    )
