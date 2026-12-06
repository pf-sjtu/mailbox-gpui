## Purpose

提供 `Ctrl/Cmd+K` 全局命令面板与高可靠键盘安全流，使用户无需离开键盘即可检索并执行文件夹/智能视图/分类 Tab 切换、写信、同步、明暗主题切换与高频邮件处理，同时在 IME 组字、输入控件与跨 iframe 焦点场景下绝不误触发单键快捷键。

## ADDED Requirements

### Requirement: 全局命令面板（Ctrl/Cmd+K）

前端 MUST 注册全局 `Ctrl+K` / `Cmd+K` 快捷键（`event.ctrlKey || event.metaKey`，键名忽略大小写 `k`/`K`）以打开或切换 `CommandPalette` 模态对话框；面板支持实时模糊搜索过滤动作列表，并通过 `ArrowUp`/`ArrowDown`/`Enter`/`Esc` 完成选择、执行与关闭。

#### Scenario: 模糊搜索并切换视图或主题
- **WHEN** 用户按下 `Ctrl+K`（macOS 为 `Cmd+K`）打开命令面板并输入关键字（如 `收件` 或 `dark`）
- **THEN** 命令面板即时筛选匹配的文件夹、智能文件夹、分类 Tab、同步、写信、主题切换或当前邮件操作，按 `Enter` 后执行对应动作并自动关闭面板

### Requirement: 快捷键扩展与速查面板

`MessageList.shortcuts.ts` 与 `ShortcutHelp.tsx` MUST 在既有单键基础上支持 `x`（切换多选）、`v`（移动到文件夹）、`l`（编辑标签）、`z`（延后处理），并在按 `?` 打开的 `ShortcutHelp` 面板中完整列出全部可用快捷键。

#### Scenario: 单键触发高频邮件处理
- **WHEN** 邮件列表存在当前焦点邮件且未处于编辑态或遮罩弹窗内，用户按下 `e`、`v`、`l`、`z`、`u`、`s`、`x` 或 `Delete`/`#`
- **THEN** 系统执行对应的归档、移动面板、标签聚焦、延后、已读/未读切换、星标、多选切换或删除操作，并在 `ShortcutHelp` 面板中与键位映射一致展示

### Requirement: IME 与输入安全护栏

当 `event.isComposing` 为真、`event.defaultPrevented` 为真、任意修饰键（`ctrlKey`/`metaKey`/`altKey`）按下、`document` 存在阻塞性弹窗/菜单（`role="dialog"` / `role="alertdialog"` / `role="menu"`）、或事件目标位于 `INPUT` / `TEXTAREA` / `SELECT` / `isContentEditable` 元素时，单字母快捷键 MUST 不被拦截触发；同时支持与已聚焦的阅读器 iframe 协同接收显式转发的安全快捷键事件。

#### Scenario: 中文输入法与输入框聚焦不误触
- **WHEN** 用户在搜索框、写信输入框或 IME 组字（`isComposing: true`）过程中按键 `j`/`k`/`e`/`x`/`c`
- **THEN** `resolveShortcut` 返回 `null` 且不调用 `preventDefault()`，用户输入不被截断
