# GPUI 自动迭代

`ui-harness` 在独立 Debug 目录构建采集程序。场景使用合成账户和邮件，正式 Release 使用默认 feature。采集应与真实资料、系统凭据及网络隔离。本轮独立验收发现了系统凭据与网络隔离缺口，执行前核对最新修复及隔离回执。

场景矩阵以 [脚本中的 SCENARIOS](../scripts/ui_loop.py) 为准。覆盖浅色、深色、紧凑与英文，检查导航、列表、阅读、撰写、规则、AI、设置及悬停和键盘操作，窗口宽度包括 480、820、1024、1100、1280、1440 和 1920 px。

```powershell
python scripts/ui_loop.py capture --round 1
python scripts/ui_loop.py capture --round 2 --scenarios inbox-dark,reader-more
python scripts/ui_loop.py capture --round 3 --scenarios compose --ui-size 1280x800
python scripts/ui_loop.py contact-sheet --round 1
```

采集输出 PNG、场景结果和二进制哈希，具体位置由脚本输出。这些是本地验收产物，未随仓库发布。 `contact-sheet` 使用 Pillow 生成总览图。每轮记录有问题的场景、区域、期望及 P0/P1/P2 优先级，修复后在相同主题和尺寸补拍。评分、复查和收敛条件见 [UI 自动迭代规格](../openspec/changes/rewrite-frontend-gpui/ui-iteration-loop.md)。

桌面邮件交互使用 `list-empty-snippet`、`quick-filters-*`、`menu-row`、`menu-row-multi`、`menu-folder`、`menu-reader`、`reader-selection`、`drag-messages` 和 `drag-folder-deny`，深色场景加 `-dark`。场景中的窗口输入在私有桌面内派发，正文剪贴板使用内存出口。合成账户、隔离资料目录、内存凭据与网络拒绝断言通过后，控制台才输出 `UI_READY`。

## 退役的历史工具（WebView 时期）

- 2026-12-03 已删除 12 个依赖 WebView2/CDP 或旧桌面构建链的脚本：`check_native_refresh.ps1`、`read_native_worker_activity.mjs`、`test_native_{ai,audit,labels,perf,refresh,startup,workspace}.mjs`、`observe_native.ps1`、`native_window_probe.ps1`、`start_mailbox.ps1`。历史审计文档中对它们的引用仅作为当时的证据记录，需要时可从 Git 历史恢复。
- 当前视觉回归用本页的采集脚本，原生交互验收见 `tests/tour/native_acceptance/`，正式产物和协议诊断见 [工程流程](engineering-workflow.md)。
