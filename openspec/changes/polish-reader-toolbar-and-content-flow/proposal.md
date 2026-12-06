## Why

在三栏客户端日常阅读走查与用户反馈中，邮件阅读器存在六类直接损害可用性与视觉秩序的缺陷：

1. **头部操作条折行与孤儿按钮**：存为联系人、设为 VIP、回复、全部回复、转发、归档、垃圾、删除、星标、置顶、AI 按钮挤在窄区域内换行后，「收起 AI 抽屉」按钮孤悬在第二行右侧，视觉形同破损。
2. **标签行留白与输入框突兀**：标签栏即使无标签也常驻独立边框输入框，占据整行视觉重心。
3. **顶部信息卡片堆叠无节奏**：远程资源保护横幅、附件胶囊、AI 总结卡圆角/边框/内边距/配色不统一，重要度徽标缺少分级克制配色，AI 总结卡缺少折叠态记忆，远程资源横幅缺少「始终信任此发件人」低摩擦路径。
4. **HTML 正文双滚动条与深色「框中框」**：`MailHtmlFrame` 以 `flex: 1; min-height: 360px` 内部滚动，形成外层 `.reader` 与内层 iframe 的双滚动条；短邮件下方大片留白；深色模式下固定 `#161a22` 与外层 `--surface`（`#161616`/`#1e1e1e`）形成突兀圆角框中框；加载中直接露空框；「原始白底/暗色适配」按钮绝对定位在右上角遮挡邮件内容。
5. **纯文本邮件排版粗糙**：纯文本仅渲染在单个 `<p>` 中，换行、引用块 `>`、签名分隔线 `-- ` 与等宽代码块均未区分，可读性差。
6. **窄屏（390×844）操作与层级拥挤**：返回按钮、过多操作图标与主题排布冲突，单手操作回复不便。

## What Changes

- **单行自适应操作工具条与头部层级重组**：头部按「主题（两行省略）→ 弱化 meta（发件人/时间/账户/文件夹/状态徽标）→ 单行操作工具条」纵向排版；主操作（回复、全部回复、转发、归档、删除）与次要操作（垃圾/恢复、置顶、星标、标未读、存联系人、设为 VIP、AI 总结、AI 抽屉开关）分组，通过 `ResizeObserver` 动态计算可用宽度将溢出次要项收进「更多 ⋯」键盘可达菜单，彻底杜绝孤儿换行。
- **紧凑标签 Chip 行与按需输入**：默认展示已有标签与轻量 `+` 按钮；点击 `+` 或按快捷键 `l` 聚焦时才展开内联输入框，空状态极简。
- **统一卡片语言与节奏**：重构远程资源横幅（柔和警示色 +「显示远程图片」+「始终信任此发件人」本地持久化信任列表）、附件胶囊组与可折叠记忆状态的 AI 总结卡，统一 `--r-md` 圆角、边框与 `8px` 节奏，克制化 `0..5` 重要度徽标。
- **单一滚动自适应高度沙箱与无缝深色适配**：`MailHtmlFrame` 基于 `load` / `ResizeObserver` / `MutationObserver` / 图片加载事件防抖测量 `scrollHeight` 自适应高度（带上下限），由 `.reader` 外层统一单滚动；加载期展示骨架屏而非空框；动态读取宿主 `--surface` / `--foreground` 消除深浅色「框中框」；将「原始白底 / 暗色适配」按钮移入独立非遮挡顶条；严守 `sandbox="allow-same-origin"`（禁 `allow-scripts`）、CSP `script-src 'none'` 与 `nodeType === 1` 跨 realm 校验。
- **优雅纯文本阅读器**：新增 `MessageReader.plainText.tsx`，控制行宽 `72ch`、行高 `1.6`，结构化渲染引用块、签名分隔与等宽代码块。
- **窄屏 `sm`（390×844）阅读器优化**：规范返回按钮与单行工具条布局（触控目标 `>= 40px`），并在窄屏底部提供粘性「回复 / 全部回复 / 转发」快捷操作栏。

## Capabilities

### New Capabilities

- `reader-toolbar-overflow`: 阅读器头部三层信息架构、单行分组工具条、基于宽度的溢出检测与键盘可达「更多 ⋯」菜单，以及按需展开的紧凑标签 chip 行。
- `single-scroll-html-frame`: `MailHtmlFrame` 自适应内容高度（消除双滚动条与底部留白）、加载态骨架屏、无缝贴合宿主表面色的暗/浅色适配、非遮挡主题切换条与纯文本结构化排版。
- `reader-cards-rhythm`: 远程资源横幅（「始终信任此发件人」）、附件列表、可折叠且记忆状态的 AI 总结卡与克制 `0..5` 重要度徽标的统一视觉节奏。
- `narrow-reader`: `sm` 断点（390×844）下的返回导航、>=40px 触控目标工具条与底部粘性主操作栏。

## Impact

- 严格限定文件边界：`src/components/{MessageReader.tsx, MessageReader.aiPanel.tsx, AiSummaryPane.tsx, MailHtmlFrame.tsx}` 及新增 `MessageReader.*` 子模块、`src/App.reader.tsx`、`src/mailSecurity/sandbox.ts`、`src/styles/app/stats-reader.css`、新增 `src/styles/app/polish-reader.css` 与 `src/styles/app.css` 末尾单行 import。
- 严禁修改 `MessageList*`、`Sidebar*`、`settings*`、`tokens.css`、`primitives*`。
- 保持 `App.test.tsx`、`MailHtmlFrame.integration.test.tsx`、`trackUiPerf.virtualAndSandbox.test.tsx` 与 `useMessageListBatch.ts`（`[data-reader-label-input='true']`）既有契约完全兼容。
