# superhuman-ux-command-palette-compose-and-triage-ui

## Why

当前 Mailbox 前端虽然已经具备基础三栏邮件壳、单键快捷键、基础规则表单与内嵌撰写，但在高频邮件分诊与极速键盘流体验上仍存在明显缺口：
1. 缺少 `Ctrl/Cmd+K` 全局命令面板，切换文件夹/分类 Tab/主题、触发同步与撰写无法通过统一模糊检索即时直达；快捷键尚未覆盖 `x`（多选）、`v`（移动）、`l`（标签）、`z`（延后），且需强化 IME 组合输入与跨 iframe 焦点场景的键盘安全流。
2. 邮件列表仅支持单封选中与操作，缺少行复选框、`Shift+Click` 范围连选、全选、底部批操作栏（对接 `message_batch`）以及删除/归档/移动/垃圾邮件/发送后的 6 秒全局 Undo Toast 逆向撤销闭环。
3. 内嵌撰写占满右侧工作区，回复或撰写时无法同时查看原信或最小化为底部草稿胶囊条，且 `抄送`/`密送` 默认全部展开，在 900×560 紧凑视口下严重挤压正文编辑空间；同时缺少轻量富文本格式条与剪贴板图片粘贴附件支持。
4. 列表尚未利用 spine DTO 已提供的 `category_bucket`、`extracted_code`、`is_vip` 与 `snoozed_until_epoch`：缺少顶部分类 Tab、列表行一键复制验证码按钮、VIP 金星与「存为联系人/VIP」、不阻塞主读区的 AI 总结抽屉、侧栏智能文件夹（`saved_search_*`），且规则中心未兼容 `{ all: [...] }` 条件结构导致崩溃、通知中心未接线分账户/文件夹粒度（`notification_preference_*`）与免打扰设置。

## What Changes

- **全局命令面板与键盘安全流**：新增 `CommandPalette`（`Ctrl/Cmd+K` 呼出），支持模糊匹配并执行切夹、智能视图、分类 Tab、写信、同步、明暗主题切换及邮件操作（`e`/`v`/`l`/`z`/`u`/`s`/`Delete`/`#`）；完善 `MessageList.shortcuts.ts` 与 `ShortcutHelp.tsx`，严守 `event.isComposing`、`INPUT`/`TEXTAREA`/`isContentEditable` 护栏并协同 iframe 焦点消息流。
- **多选批操作与全局 Undo Toast**：`MessageList` / `MessageList.row` / `App.actions.ts` 支持复选框、`x` 键切换、`Shift+Click` 范围连选、全选与底部批操作条（归档/已读/未读/标星/垃圾/删除 → `api.messageBatch`）；为删除/归档/移动/垃圾邮件及发信提供 6 秒倒计时 Undo Toast，点击「撤销」可执行逆向移回或取消发送。
- **非阻塞分栏写信器与折叠头**：`App.tsx` / `App.reader.tsx` / `compose.tsx` / `compose.controller.ts` 支持写信/回复与右侧阅读器分栏对照或最小化为底部草稿胶囊条（严格保留 `prepareComposeNavigation` 草稿守卫）；默认折叠 `抄送`/`密送` 为 `+抄送`/`+密送` 按钮以在 900×560 视口留足正文空间；接入 `recipientAutocomplete` 自动补全、轻量格式工具条（加粗/斜体/列表/引用）及剪贴板图片粘贴附件。
- **分级分类 Tab、一键 OTP、VIP、智能文件夹与规则/通知 UI**：
  - `MessageList.header.tsx` / `MessageList.row.tsx` 增加顶部分类 Tab（全部/重要/待办/通知与验证码/订阅/待审），向 `message_list_unified_inbox` / `message_list_folder` 传递可选 `category` 参数；存在 `extracted_code` 时渲染一键 `[复制验证码 XXX]`；渲染 VIP 金星；`MessageReader.tsx` / `MessageReader.aiPanel.tsx` / `AiSummaryPane.tsx` 增加「存为联系人/VIP」及可折叠 AI 总结抽屉。
  - `Sidebar.tsx` 接入 `savedSearchList` / `savedSearchUpsert` / `savedSearchDelete` 展示「智能文件夹」（含未读/星标/含附件/延后等预设）。
  - `rules.tsx` / `rules.helpers.ts` 兼容规则条件数组与 `{ all }` / `{ any }` 结构防止崩溃，补齐多条件与分类/标签/移动/转发动作；`settings/notifications.tsx` 接入 `notification_preference_*` 账户/文件夹粒度偏好与 `do_not_disturb_*` 免打扰 UI。

## Capabilities

### New Capabilities
- `command-palette-and-shortcuts`: 全局 `Ctrl/Cmd+K` 命令面板、扩展键盘快捷键流、IME/Editable 安全护栏与快捷键速查面板。
- `multi-select-batch-and-undo`: 列表多选（复选框、`x`、`Shift+Click` 连选、全选）、底部批操作栏与 6 秒倒计时全局 Undo Toast。
- `non-blocking-compose-split-view`: 非阻塞分栏/最小化胶囊写信器、默认折叠 Cc/Bcc、收件人自动补全、轻量格式条与剪贴板贴图附件。
- `tiered-inbox-tabs-otp-and-rules-ui`: 分级分类 Tab、一键验证码复制、VIP 标识与存为联系人、AI 总结非阻塞抽屉、侧栏智能文件夹、规则多形态兼容与通知粒度设置接线。

### Modified Capabilities
- （无：本仓 `openspec/specs/` 为空，所有能力规格均在本次变更 `specs/` 中以 ADDED 形式独立建档。）

## Impact

- **前端组件与控制器**（严格限定 Track 6 独占文件）：`CommandPalette.tsx`、`MessageList*.{tsx,ts}`、`MessageReader*.tsx`、`AiSummaryPane.tsx`、`ShortcutHelp.tsx`、`Sidebar*.tsx`、`App.tsx`、`App.actions.ts`、`App.reader.tsx`、`compose*.{tsx,ts}`、`rules*.{tsx,ts}`、`settings/notifications.tsx`。
- **API 与类型兼容**：`src/api/message.ts`、`src/api/rules.ts`、新增 `src/api/notifications.ts` 与 `src/api/savedSearch.ts`；在禁止修改 `App.messages.ts` / `api/mock/rules.ts` 的边界下，于独占 API 层提供前端过滤兼容与健壮解析（并标记 `[INTEGRATION HOOK]`）。
- **国际化与测试**：补齐 `src/i18n/*` 词条；新增 Vitest 单元测试覆盖命令面板、IME 护栏、Shift 连选、Undo Toast、分类 Tab、OTP 复制、规则防崩、折叠 Cc/Bcc 与智能文件夹/通知设置。
