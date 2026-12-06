# 键盘与 UIA 验收

更新于 2026-12-06 02:12 +08:00。运行环境为 Windows 11 ARM64 Debug `ui-harness`。每个原生场景使用私有桌面、合成资料、内存凭据和禁网入口。键盘按键在目标窗口内回放。UIA 从目标窗口句柄读取，并核对根节点 PID。

| 验收项 | 场景与断言 | 结果 |
| --- | --- | --- |
| 标签 Tab 顺序 | `b4-label-menu`、`b4-label-menu-dark`，`label_tab_cycle=true` | 默认取消按钮、已有标签都可通过 Tab 和 Shift+Tab 到达。 |
| 标签菜单和回焦 | `b4-label-menu`、`b4-label-menu-dark`，`label_context_escape_restores=true` | Shift+F10 打开当前标签菜单，Esc 归还该标签焦点。 |
| 快捷键帮助 | `b4-shortcuts`、`b4-shortcuts-dark`，`shortcut_help_scrolls_to_last_group=true`、`shortcut_help_focus_restores=true` | 打开后正文获得焦点，PgDn、End 可到后续分组，Esc 返回触发焦点。 |
| 菜单方向键和 Enter | `b4-cleanup-menu`、`b4-cleanup-menu-dark`，`cleanup_menu_skip_then_key_undo=true` | 方向键选中跳过，Enter 执行，U 恢复合成候选。 |
| 跨账户菜单首帧 | `menu-row-cross-account-dark`，`cross_account_initial_item_visible=true` | 480×420 深色窗中，首项「标为已读」高亮且整行位于视口内，账户范围标题固定可见。 |
| 联系人 Tab 与 Enter | `b3-contacts-b6-tab-groups-dark`、`b3-contacts-b6-tab-vcards-dark` | 480×420 深色窗从工作区焦点起步，Tab 4 次到「群组」、14 次到 vCard。两项按 Enter 均激活。 |
| 联系人 UIA SelectionItem | `b5a-contact-groups-dark`，`selection_after_select` | 三个分段均有 SelectionItem。调用「群组」的 Select 后，只有「群组」选中。 |
| vCard UIA ExpandCollapse | `b5a-contact-vcards-dark`，`buttons_after_expand`、`collapse_verified` | Expand 后状态为 Expanded，树中出现「导入 vCard」及「导出本页 vCard 到剪贴板」。Collapse 后状态为 Collapsed，两个入口移除。 |
| 通用确认框焦点 | `b1-link-dark`，`cancel_default=true`、`escape_restored=true`、`details_tab_stop=true`、`details_end_scroll=true` | 默认焦点在取消，Tab 到详情，End 滚到底，Esc 返回触发元素。 |
| Agent 确认 | `agent-confirm-dark`，`agent_tab_details=true`、`agent_details_scrolled=true` | 夹具验证默认拒绝，Tab 循环进入详情，End 可滚到底，并保留三个附件名称。 |
| 命令面板、输入拦截和回焦 | `b4-palette`、`b4-shortcuts` 及深色对应场景，`palette_arrow_keys=true`、`input_single_key_guard=true`、`escape_restores=true` | 搜索输入接收字母 j 而邮件选择保持，面板方向键切换结果，Esc 返回搜索输入。 |
| 命令面板 Enter | `b4-palette-enter`、`b4-palette-enter-dark`，`palette_enter_focuses_setting=true` | 键盘从面板结果打开隐私与安全，并聚焦正文配额。 |
| 命令面板危险项 Enter | `b4-palette-empty-folder-dark`，`palette_folder_danger_enters_confirmation=true` | 明确当前文件夹后，键盘从危险组打开确认框。缺数状态展示重新核实，永久清空禁用。 |
| 设置搜索 Enter | `b2-search-focus`、`b2-search-focus-dark`，`quota_field_focused_and_in_view=true` | 480×420 浅、深均通过。断言同时检查焦点和字段在视区内，深色记录 `offset=-887.6001px`。 |
| 目录定位与固定 | `b2-tools-pin`、`b2-tools-pin-dark`，`tool_keyboard=true pin_replaced=true` | 方向键和 Enter 打开待办，固定项可替换。 |
| 目录键盘滚动 | `b2-directory-dark`、`b2-tools-pin-dark`，`settings_directory_keyboard_scroll=true`、`tool_directory_keyboard_scroll=true` | 通过 End 到达末项且整项滚入视区，再通过 Home 回到首项。 |
| 同步详情内滚动 | `b4-partial-long-dark`，`sync_scope_scrolls_independently=true offset=-108px` | 包含 24 个待重试文件夹的清单可用 End 滚到底，最近成功时间的窗口坐标保持固定。 |
| 规则菜单入口一致 | `b4-rule-menu-dark`，`rule_menu_disabled_and_more_match=true` | 右键和卡片「更多」的菜单签名相同，停用规则不可应用，末项不可再下移，均有具体原因。 |
| UIA 名称、开关角色和值 | `b2-notification-controls` 的 `uia_tree.nodes` | 五个「账户提示音」均有 TogglePattern，值为 On。系统通知和系统提示音在同树中为 Off。 |
| UIA 单选角色和选中值 | `b2-notification-controls`、`b2-key-controls`、`settings-signatures` 的 `uia_tree.nodes` | 五组「完整提醒／仅计数／静默」的选中状态均正确。密钥账户和签名账户各有五个 RadioButton，首项选中。签名页还读到选中的「Studio · 默认」身份。各项支持 SelectionItemPattern。 |
| UIA 空目录确认的可用性 | `empty-trash-confirm-dark`、`empty-trash-known-dark` | 缺数时「永久清空」禁用，取消与重新核实可 Invoke。已核实态的「永久清空 3 封」启用且支持 Invoke。 |
| UIA 锁屏名称 | `audit-lock`、`audit-lock-dark` | 两棵树均读到名称为「应用口令」的 Edit 和可 Invoke 的「解锁」。截图显示可见标签。 |

480×420 浅色清单（本地验收产物，未随仓库发布） · 480×420 深色清单（本地验收产物，未随仓库发布） · 窄屏补验清单（本地验收产物，未随仓库发布） · 长同步清单（本地验收产物，未随仓库发布） · 清空键盘入口（本地验收产物，未随仓库发布）

B6 联系人键盘与原生 UIA 清单（本地验收产物，未随仓库发布） · B6 私有桌面隔离回执（本地验收产物，未随仓库发布）

## B7 下拉菜单与跨账户菜单

原生探针从目标 HWND 读取控件树并核对 PID。启用的触发器通过 Invoke 实际打开菜单。夹具用窗口内 Tab、Enter、方向键和 Esc 验证按钮可达、菜单打开、条目移动和回到同一按钮。每个场景使用私有桌面、合成资料、内存凭据和禁网入口。四组合截图与原生清单（本地验收产物，未随仓库发布）

| 入口 | 场景 | 断言 |
| --- | --- | --- |
| 设置账户「更多」 | `b7-accounts`，480×420 浅、深 | 五个账户按钮均有 Invoke。调用 Studio 的按钮后，「上移 · 已是第一个账户」为 `IsEnabled=False` 且无 Invoke。「下移」和「删除账户…」启用且可调用。键盘移到禁用项后按 Enter，菜单仍保持打开，Esc 回焦。 |
| 阅读器「更多邮件操作」 | `b7-reader` | 四组合实测 Invoke、Tab、Enter、方向键和 Esc。菜单项的原生命令与可用状态吻合。 |
| 分类溢出与布局 | `b7-categories`、`b7-layout`，1440×900 浅、深 | 宽窗列表调至应用支持的最小栏宽以触发分类溢出。两个按钮均实测原生打开和键盘回焦。480×420 截图记录直接显示分类的单栏状态。 |
| 规则账户 | `b7-rules`，480×420 浅、深 | Invoke 打开账户列表。列表呈现单选项，Studio 被选中。1440×900 规则页截图记录并列账户控件。 |
| 发件账户、身份、签名、模板 | `b7-compose-account`、`b7-compose-identity`、`b7-compose-signature`、`b7-compose-template` | 四组合实测原生打开和键盘回焦。选项通过 `SelectionItem` 暴露选中值。 |
| 发送选项、附件、正文格式 | `b7-compose-send`、`b7-compose-attachments`、`b7-compose-format` | 发送选项四组合实测。附件与格式的下拉入口在 480×420 浅、深实测，宽窗截图记录内联入口。 |
| 跨账户邮件右键 | `menu-row-cross-account` | 四组合复拍。首帧首个可用项整行可见，两个窄窗原图显示底缘位于完整行之后且仍有滚动提示。 |

## 人工补验

- Windows 真实 IME 组合、候选窗期间的单键守卫。
- 实际读屏软件的播报顺序、选中态和错误播报。私有桌面的焦点断言来自 GPUI 夹具，UIA 检查控件树及模式。
