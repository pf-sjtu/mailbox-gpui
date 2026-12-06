# Design: superhuman-ux-command-palette-compose-and-triage-ui

## Context

- Spine commit `b87da54` 已在 `src/types.mail.ts` 的 `MessageEnvelopeDto` 上暴露 `importance`、`category_bucket`、`sub_kind`、`extracted_code`、`snoozed_until_epoch`、`is_vip`，并在后端提供了 `saved_search_*`、`notification_preference_*`、`contact_add_sender_from_message`、`contact_upsert`、`recipient_autocomplete` 等命令。
- 严格文件独占约束：`src/api/core.ts`、`src/api/mock/rules.ts`、`src/App.messages.ts`、`src/App.panes.tsx`、`src/components/MailHtmlFrame.tsx`、`src/components/VirtualMessageRows.tsx`、`src/styles/*` 不可修改。
- 单文件严格 ≤ 400 行；UI 文件夹名统一走 `folderPresentation`；样式只复用 `var(--*)` token 与轻量语义类名/inline token 样式。

## Goals / Non-Goals

- **Goals**:
  1. 在不修改 `VirtualMessageRows.tsx`、`MailHtmlFrame.tsx` 与 `src/styles/*` 的前提下，交付 Superhuman 级命令面板、多选批操作、6s Undo Toast、非阻塞分栏写信器、分类 Tab、一键 OTP、VIP、智能文件夹、规则防崩及通知粒度 UI。
  2. 所有新增/修改前端源码单文件严格 ≤ 400 行，复杂子组件拆分为同目录模块（如 `CommandPalette.tsx`、`UndoToast.tsx`、`ComposeToolbar.tsx` 等）。
  3. 保持 `prepareComposeNavigation` 草稿保存契约完整不被旁路破坏。
- **Non-Goals**:
  1. 不修改 Rust 后端及 Tauri 命令签名；针对 `App.messages.ts` 未传 `category` 或非 Tauri Web Mock 缺命令的情况，在独占 `src/api/*` 与前端层做平滑兼容与 `[INTEGRATION HOOK]` 标注。
  2. 不修改 `src/styles/*`，新增交互控件使用既有语义类名与基于 `var(--*)` CSS 变量的轻量内联/局部样式。

## Decisions

### D1: 命令面板与快捷键安全流（`CommandPalette.tsx` + `MessageList.shortcuts.ts`）
- **设计**：全局监听 `Ctrl+K` / `Cmd+K`（Windows/macOS 统一支持 `event.ctrlKey || event.metaKey`，键为 `k`/`K`，忽略 `altKey` 与 `isComposing`）打开 `CommandPalette`。
- **动作注册表**：由 `App.tsx` 注入当前上下文命令（切文件夹/智能文件夹/分类 Tab、写信、同步、切换明暗主题、当前选中邮件的归档/移动/标签/延后/标读/星标/删除），通过子串 + 缩写模糊匹配并支持 `↑`/`↓`/`Enter`/`Esc` 导航。
- **IME 与 iframe 护栏**：`resolveShortcut` 严格检查 `event.isComposing`、`isEditableTarget(event.target)`（含 `INPUT`/`TEXTAREA`/`SELECT`/`isContentEditable`），以及 `hasBlockingOverlay(document)`；并监听来自阅读器 iframe 通过 `window` 转发或自定义事件 `mailbox:shortcut-key`（若未在编辑态）以保持协同。
- **扩展键位**：在 `MessageList.shortcuts.ts` 增加 `x`（切换多选）、`v`（打开移动面板）、`l`（聚焦/打开标签）、`z`（延后）。

### D2: 多选批处理与 6s Undo Toast（`MessageList.tsx` + `App.actions.ts` + `UndoToast.tsx`）
- **多选模型**：在 `MessageList.tsx` 内维护 `selectedIds: Set<string>` 与 `lastClickedId` 锚点：
  - 点击行复选框：`Ctrl/Cmd` 或单独点框切换单项；`Shift+Click` 按 `visibleList` 顺序选取 `[anchor..current]` 连续区间；
  - `x` 键切换当前焦点邮件选中状态；提供表头「全选/取消全选」控制；
  - 底部浮出批操作条 `MessageBatchBar`，提供：归档、标已读、标未读、标星、垃圾、删除，调用 `api.messageBatch` 或批量 `messageUpdateFlags`/`messageMove`（并保持与 `App.actions.ts` 同步更新列表与未读计数）。
- **Undo Toast（6s 倒计时）**：新增 `src/components/UndoToast.tsx`（及轻量状态总线 `src/components/undoStore.ts`），对删除、归档、移动、标记垃圾邮件、以及发送邮件（6s 延迟提交队列，支持立即取消发送）展示 6000ms 可视倒计时进度与「撤销」按钮；倒计时结束或被关闭时确认最终状态，点击「撤销」执行逆向 `messageMove` / 恢复列表行 / 取消延迟发送。

### D3: 非阻塞分栏写信器与折叠头（`App.tsx` + `App.reader.tsx` + `compose.tsx` + `compose.controller.ts`）
- **布局模式**：`compose` 草稿存在时支持三种工作态：
  1. `split` / `docked`（默认或按需切换分栏：在右侧工作区同时上方/左侧保留原信阅读器预览与底部/侧边撰写区，互不遮挡）；
  2. `minimized`（最小化为底部浮动草稿胶囊条，显示主题/收件人摘要，随时点击恢复，同时 `workspaceView` 回到 `mail` 自由看任意邮件）；
  3. `workspace`（全幅撰写）。
  切换/最小化均不销毁未保存状态，关闭/切换草稿前严格调用 `prepareComposeNavigation()` 保存草稿。
- **默认折叠头与紧凑空间**：`compose.tsx` 中 `抄送` / `密送` 默认收起，仅在 `cc`/`bcc` 非空或用户点击 `+抄送` / `+密送` 按钮时展开，保证 900×560 视口下正文编辑器获得充足高度。
- **自动补全、轻量格式条与贴图**：`compose.controller.ts` 接入 `recipientAutocomplete`（兼容 `{ address, display_name }` 与 `{ email, name }` 两种响应结构）；正文上方提供轻量格式工具条（加粗 `**...**`、斜体 `*...*`、无序列表 `- `、引用 `> `），在光标处插入或包裹选区；`onPaste` 捕获剪贴板图片 `image/*` 转为 `LocalAttachment`（Base64）加入附件列表。

### D4: 分级分类 Tab、OTP 一键复制、VIP、智能文件夹、规则与通知 UI
- **分类 Tab 与 `src/api/message.ts`**：`MessageList.header.tsx` 增加 6 个分类 Tab：`all`（全部）、`important`（重要）、`todo`（待办）、`notifications_otp`（通知与验证码）、`subscriptions`（订阅）、`pending_review`（待审）。在 `src/api/message.ts` 为 `messageListUnifiedInbox` 和 `messageListFolder` 增加可选 `category?: string | null` 参数透传给后端命令，同时在列表前端根据 `category_bucket` / `sub_kind` / `extracted_code` / `snoozed_until_epoch` / `is_vip` 做兜底过滤，确保在 `App.messages.ts` 未改造前或 Web Mock 模式下同样即时生效（并标记 `[INTEGRATION HOOK]`）。
- **一键 OTP 与 VIP**：`MessageList.row.tsx` 当 `message.extracted_code` 存在时渲染 `[复制验证码 XXX]` 按钮（`stopPropagation` 调用 `navigator.clipboard.writeText` + Toast 成功提示），`message.is_vip` 为真时渲染 VIP 金星标记。`MessageReader.tsx` 头部新增「存为联系人 / VIP」快捷按钮（调用 `contactAddSenderFromMessage` / `contactUpsert`）与「AI 总结抽屉」切换按钮（在阅读区右侧/顶部以非阻塞抽屉呈现，不遮挡正文，并联动 `AiSummaryPane.tsx`）。
- **智能文件夹**：新增 `src/api/savedSearch.ts`（对接 `saved_search_list` / `saved_search_upsert` / `saved_search_delete`），`Sidebar.tsx` 渲染「智能文件夹」区块（默认含未读、星标、含附件、延后等预设，支持点击执行搜索/筛选、新建及删除自定义智能文件夹）。
- **规则防崩与通知 UI**：`rules.helpers.ts` / `rules.controller.ts` / `rules.tsx` 新增 `normalizeRuleConditions` 将 `Array`、`{ all: [...] }`、`{ any: [...] }` 统一归一化，彻底消除 `mock/rules.ts` 导致的 `conditions.map is not a function` 崩溃；扩展条件字段（发件人/主题/收件人/抄送/正文）与多条件加减行，支持分类、加标签、移到文件夹、转发等动作。`src/api/notifications.ts` 与 `src/settings/notifications.tsx` 接入 `notification_preference_list` / `upsert` / `clear`（账户默认与文件夹覆盖：`off` / `banner` / `count_only` + 提示音）及免打扰时段与 VIP 穿透开关。

## Risks / Trade-offs

- **文件边界约束**：由于 `App.messages.ts`、`App.panes.tsx`、`src/styles/*` 与 `src/api/mock/rules.ts` 在独占禁改列表中，分类 Tab 与智能文件夹筛选通过 `MessageList.tsx` / `Sidebar.tsx` / `App.tsx` 的 props 与前端过滤协同完成；待合入主干后若需服务端分页联动，可按 `[INTEGRATION HOOK]` 补充 `App.messages.ts` 传参。
- **Undo 发送策略**：发信后若立即调用后端 `compose_send` 将无法撤回已发出的 SMTP 邮件，因此 6s Undo Toast 采用「先入 6s 延迟发送队列、超时后正式提交 `composeSend`，期间点撤销则直接取消提交并恢复草稿」的安全机制（对已落盘移动/归档/删除操作则执行逆向 `messageMove`）。
