# Tasks: superhuman-ux-command-palette-compose-and-triage-ui

## 1. OpenSpec 立项与 API 契约准备

- [x] 1.1 创建 OpenSpec 提案、设计、任务与 4 个 capability specs 并通过 `openspec validate`。
- [x] 1.2 扩展 `src/api/message.ts`（`messageListUnifiedInbox` / `messageListFolder` 可选 `category`、`contactAddSenderFromMessage`、`contactUpsert`、`recipientAutocomplete`、`messageSnooze` 兼容封装），新增 `src/api/notifications.ts` 与 `src/api/savedSearch.ts`，补齐 `src/api/rules.ts` 条件归一化类型。

## 2. 全局命令面板与键盘安全流

- [x] 2.1 新增 `src/components/CommandPalette.tsx`：`Ctrl/Cmd+K` 全局唤醒、模糊匹配过滤、键盘上下选择与执行（切夹/智能视图/分类 Tab/写信/同步/主题切换/邮件动作）。
- [x] 2.2 更新 `src/components/MessageList.shortcuts.ts` 与 `src/components/ShortcutHelp.tsx`：补充 `x`/`v`/`l`/`z` 键位与帮助清单；强化 `event.isComposing`、`INPUT`/`TEXTAREA`/`isContentEditable` 护栏及跨 iframe 焦点协同。

## 3. 多选批操作与全局 Undo Toast

- [x] 3.1 新增 `src/components/UndoToast.tsx`（含 6s 倒计时与撤销动作回调）及 `src/App.actions.ts` 批操作与逆向撤销逻辑（删除/归档/移动/垃圾邮件/延迟发送撤销）。
- [x] 3.2 更新 `src/components/MessageList.tsx` 与 `src/components/MessageList.row.tsx`：行复选框、`x` 切换、`Shift+Click` 范围连选、全选与底部浮出批操作栏（对接 `api.messageBatch`）。

## 4. 非阻塞分栏写信器与折叠头

- [x] 4.1 更新 `src/App.tsx`、`src/App.reader.tsx`、`src/compose.tsx`、`src/compose.controller.ts`：支持分栏对照阅读原信与最小化为底部草稿胶囊条（严守 `prepareComposeNavigation` 存草稿）。
- [x] 4.2 更新 `src/compose.tsx` 与 `src/compose.controller.ts`：默认折叠 `抄送`/`密送` 为 `+抄送`/`+密送` 按钮；接入 `recipientAutocomplete`；新增轻量格式工具条（加粗/斜体/列表/引用）与剪贴板图片粘贴附件。

## 5. 分级分类 Tab、OTP 一键复制、VIP、智能文件夹与规则/通知 UI

- [x] 5.1 更新 `src/components/MessageList.header.tsx` 与 `src/components/MessageList.row.tsx`：顶部分类 Tab（全部/重要/待办/通知与验证码/订阅/待审）、`extracted_code` 一键复制按钮、VIP 金星展示。
- [x] 5.2 更新 `src/components/MessageReader.tsx`、`src/components/MessageReader.aiPanel.tsx`、`src/components/AiSummaryPane.tsx`：阅读器头「存为联系人/VIP」及非阻塞 AI 总结抽屉切换。
- [x] 5.3 更新 `src/components/Sidebar.tsx` 与 `src/components/Sidebar.block.tsx`：接入 `savedSearchList`/`Upsert`/`Delete` 展示「智能文件夹」（含未读/星标/含附件/延后预设），保持文件夹名称统一走 `folderPresentation`。
- [x] 5.4 更新 `src/rules.tsx`、`src/rules.controller.ts`、`src/rules.helpers.ts`、`src/rules.listPane.tsx` 与 `src/settings/notifications.tsx`：兼容规则条件数组与 `{all}` 结构消除崩溃，支持多条件与分类/标签/移动/转发动作；完善通知粒度（账户/文件夹 `off`/`banner`/`count_only` + 提示音）与免打扰设置接线。

## 6. 国际化、测试与验证

- [x] 6.1 补齐 `src/i18n/*`（zh/en）词条；确认全部新增与修改文件严格 <= 400 行。
- [x] 6.2 新增 Vitest 测试覆盖 CommandPalette、IME 护栏、Shift 连选、Undo Toast、分类 Tab、OTP 复制、Rules 防崩、折叠 Cc/Bcc，运行 `tsc --noEmit`、`vitest run` 与 `vite build` 全绿并更新任务勾选。
