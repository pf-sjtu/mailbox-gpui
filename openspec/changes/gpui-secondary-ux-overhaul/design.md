## Context

审计材料在 `evidence/audit/`，共三份：
- `audit-report.md`：逐页打分和问题清单。问题编号 W 指工作区，S 指设置，C 指撰写和命令，O 指对话框和状态，N 指导航。
- `interaction-inventory.md`：菜单矩阵、快捷键、命令面板、设置项全集。
- `ia-proposal.md`：信息架构方案。

用户在 2026-12-05 对其中的设计决策逐项拍板，全部采纳推荐项，结果列在下面的「决策」一节。

## Goals / Non-Goals

**Goals：**
- 除收件箱外的界面，得分全部 ≥ 88，且没有 P0 和 P1。
- 设置项可以搜到具体字段。
- 同一个动作在各入口的名称、可用性和作用范围一致。
- 危险操作按统一规则处理。

**Non-Goals：**
- 不改邮件主界面已经验收的布局。
- 不改设置存储格式。
- 不新增快捷键键位。
- 不加 Ctrl+Enter 发送。
- 不重做主题色板。

## Decisions

### D1 设置分为六类任务（采纳方案 B）

| 主类 | 内容 |
|---|---|
| 账户 | 账户列表、连接状态、添加和重新连接、发信身份与签名、账户级覆盖 |
| 收发与提醒 | 同步计划与文件夹范围、通知与免打扰 |
| 外观 | 主题、浅色/深色/跟随系统、语言、列表密度、窄屏导航与预览 |
| 隐私与安全 | 应用锁、数据库加密、本机缓存与磁盘、外发脱敏（唯一编辑处） |
| AI | 总开关与外发范围、模型、自动分诊；脱敏只显示生效状态并深链到隐私页；Jev 与性能参数折叠显示 |
| 高级 | 本机 Agent 接口、全局技能、审计、临时邮箱服务与管理员权限、诊断 |

- **布局：** 设置首页是目录。桌面宽度下左侧是六类导航、右侧是详情；480 宽时先显示目录，进入详情后有带名称的返回入口。
- **稳定 ID：** 每个设置项有一个稳定 ID（`settings.<类>.<项>`），在注册表里声明名称、所在类、一句用途和关键词。设置搜索、命令面板和深链都从这份注册表生成，不再维护静态关键词表。
- **账户详情：** 采用方案 C 的对象作用域。连接、身份、通知和同步的账户级覆盖放在账户详情里，并标出它覆盖的是哪个全局值。

### D2 导航：工具目录，可固定一项

- **左侧第一层：** 邮件、工具、（固定的一个工具）、设置，底部是锁定和主题切换。
- **工具目录：** 用卡片或列表展示，每个工具有图标、名称和一句说明。顺序按工作路径：联系人、待办、规则、AI 分诊与清理、退订助手、临时邮箱、邮件活动。
- **窄宽度：** 480 宽时，工具目录显示文字标签。
- **固定项：** 只能固定一个工具，保存在本地偏好里。
- **旧路由兼容：** `WorkspaceRoute` 保留原有枚举值。`SettingsTab::Stats` 和 `Unsubscribe` 改为跳转到对应工具。

### D3 交互原则

全文见 `specs/interaction-principles`，要点如下：
- **菜单：** 从当前目标出发，依次分组为：打开/查看 → 高频动作 → 状态与组织 → 管理 → 危险操作（放在最后，单独一组）。
- **危险操作：** 可逆的直接执行，并用 toast 提供撤销。远端不可逆、批量远端、授权外发、授予权限这几类，必须弹确认框，并写明动作、目标、数量和影响。确认框底部固定「取消」和「确认」两个按钮，默认焦点在取消，关闭后焦点回到触发它的元素。
- **反馈形式：** toast 用于短时完成和撤销；inline 用于字段问题、同步状态、权限和可重试的错误；对话框只用于需要用户做选择的高影响动作。
- **空状态和错误：** 套用统一模板。错误状态替代空状态，两者不能同时出现。

### D4 动作目录

- **单一来源：** `actions.rs` 是动作的单一来源。每个动作声明 ID、中英名称、图标、快捷键、作用对象、可用性判定（返回启用，或返回禁用及原因）、是否危险、是否可撤销。
- **各入口只引用 ID：** 菜单、工具栏、命令面板、快捷键帮助都只引用动作 ID，不再各自写文案和判定。
- **命令面板：**
  - 搜索框始终固定并带提示。
  - 结果按上下文分组：当前对象、视图、工具、设置项。设置项来自 D1 的注册表。
  - 支持 ↑↓ 选择、Enter 执行；禁用的结果默认折叠。

### D5 实施批次

| 批次 | 范围 | 依赖 |
|---|---|---|
| B1 共用组件 | 表单行对齐（同行控件中心线偏差 ≤ 1 逻辑像素）、开关语义、确认框底栏、焦点归还、反馈组件、空状态和错误模板、窄宽度滚动 | 无 |
| B2 导航与设置 | D1、D2、设置注册表、旧路径深链 | B1 |
| B3 工作区 | 7 个工具页逐页改造 | B1；路由部分依赖 B2 |
| B4 动作目录 | D4、补齐菜单矩阵、撰写页、同步状态诊断 | B1 |
| B5 冻结验收 | 全量截图矩阵、键盘和 UIA 检查、独立评审 | B1–B4 |

B2、B3、B4 写的是不同的文件，可以在 B1 完成后并行；遇到共享文件（i18n 目录、harness 注册表）时只追加条目。

## Risks / Trade-offs

- **工具多一次点击：** 工具目录让常用工具多点一次，用固定项缓解；验收时确认固定项重启后仍然保留。
- **深链断链：** 设置注册表 ID 一旦被深链引用就不能随意改。注册表要有单测，保证 ID 唯一，且每个 ID 都能定位到一个可聚焦的控件。
- **动作目录改动面大：** 动作目录统一后会触及大量菜单代码。B4 先接入动作目录，再逐个菜单迁移；每迁移一个，都用 harness 断言菜单项列表不变或按矩阵变化。
- **截图没有覆盖键盘和读屏：** 截图只能证明视觉。键盘和 UIA 单独验收，截图证据和交互证据分开记录。

## B1 组件接口

共用组件位于 `crates/gpui-app/src/views/ui/`。下面的 `theme` 均传当前视图的 `MailboxTheme`，界面文字由调用方从双语目录解析。

| 组件 | 入口及参数约定 |
|---|---|
| 表单行 `form_row` | `above(label, field, action)` 把可见标签放在控件行上方。可选 `action` 与输入居中对齐，空间不足时换行。输入应自行携带同名无障碍标签。 `beside(label, field, action, feedback)` 左侧用固定宽度标签，校验反馈放在整行下方。使用 `control_line()` 组合已有同行控件。 |
| 二元状态 `state_control` | `switch(id, label, checked, theme)` 表示开关，`checkbox(id, label, checked, theme)` 表示选择。名称只传控件名，当前值单独传入。复选框的可见文字由所在行提供。用宿主的 `on_control` 绑定动作，状态来自已保存或明确的编辑值。 |
| 确认 `confirmation` | `FocusCycle::new(cancel_focus, submit_focus)` 保留稳定的按钮焦点。打开时 `remember(window, cx)`，异步准备可在入口捕获句柄后传 `remember_trigger(focus)`。关闭调用 `restore(fallback, window, cx)`。`tab_scope(card, order)` 按传入的焦点句柄顺序处理弹层内的 Tab。 `footer(theme)` 是详情区的兄弟元素，放取消及 `submit(id, label, destructive, theme)`。调用者保留权限校验、实际动作和 Esc 分发。 |
| 反馈 `feedback` | `inline(tone, text, theme)` 用于信息、提醒和错误。文案直接说明状态和后续动作。 `toast(message, actions, theme)` 用于短时结果，可在动作区提供真实撤销。由宿主以任务键或批次 ID 合并同源结果，并管理撤销和显示期限。 `long_task(title, elapsed, progress, cancel, theme)` 接受真实经过时间、`TaskProgress::new(completed, total)` 和取消入口。总量未知传 `None`。 |
| 视图状态 `view_state` | `ListState::from_load(has_rows, pending, failed)` 在无可用行时选出失败、加载或空状态。有可用数据时保留数据，并就地说明刷新失败。 `empty(title, reason, action, theme)` 接收标题、原因和下一步。 `failure(title, scope, actions, theme)` 接收未完成的动作、影响范围和恢复操作。诊断详情由宿主按需展开。 |
| 滚动 `scroll` | `region(id, hint, focus, scroll, content, theme)` 绑定稳定的 `FocusHandle` 与 `ScrollHandle`。已有伸展或滚动布局时，用相同参数调用 `viewport` 并将原视口的 `Div` 作为 `content`。固定标题和底栏放在容器之外。容器取得焦点后响应方向键、翻页键和 Home/End。内嵌输入仍能处理自身编辑命令。 `hint(text, theme)` 可在详情顶部补充说明。 |

设置、工具和动作入口迁移时保留持久状态、权限和撤销语义。短时 toast、就地失败状态和需等待用户选择的确认框分别使用对应组件。

## B3 接口

工具列表在 `views/workspaces/row_target.rs` 使用 `ToolTarget { object, id, parent }` 定位对象。行渲染从当前 DTO 构造 `ToolRowScope`，并将完整行交给 `row_target::anchor(row, &scope)`。B4 可在该返回元素上挂上下文触发器，并在回调中捕获其作用范围。键盘和指针均应使用触发时的对象，执行前按现有服务能力重新核对权限。

- 联系人、分组、待办、规则、AI 摘要引用及清理候选使用实体 ID，支持账户作用域的行在 `parent` 中传账户 ID。Sieve 脚本使用服务器脚本名，`parent` 传账户 ID。
- 临时地址使用持久地址 ID。个人收件和已发送使用远端行 ID 及其临时地址 ID；全局管理邮件使用专门的只读对象类型，与个人项目分开。
- 退订候选使用候选 ID。邮件活动使用日期、发件地址或域名。统计行只供查询与复制，退订仍通过既有域名分组和确认入口。
- `scope.targets()` 在触发行属于选中集时返回整个选中集，否则返回触发行。仅有单行操作的列表用 `ToolRowScope::single`，已展开或多选的列表由页面传入当前选中集。
- W4 清理作用域沿用 Delete、K、S、U。键位实际绑定保持在 `views/workspaces/keys.rs`，快捷键帮助由 B4 接入并按作用域说明。

## B2 接口

- `views::settings::search_settings(query: &str) -> Vec<&'static SettingEntry>` 返回逐项结果，空查询返回完整注册表。使用结果的 `id` 跳转，并通过 `name(i18n)`、`location(i18n)` 和 `purpose(i18n)` 生成显示内容。迁移的统计和退订入口通过 `location(i18n)` 显示在「工具」中。
- `Shell::open_setting(id: &str, window: &mut Window, cx: &mut Context<Shell>)` 按稳定 ID 打开并聚焦控件。账户上下文使用 `open_scoped_setting(id, account_id, identity_id, window, cx)`，后两个参数为 `Option<String>`。
- `WorkspaceRoute::Tools` 打开目录，`WorkspaceRoute::MailActivity` 和 `WorkspaceRoute::Unsubscribe` 打开迁移后的工具。`Shell::toggle_pinned_tool(route, window, cx)` 供目录动作使用。
