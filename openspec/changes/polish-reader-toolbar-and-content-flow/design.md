## Context

邮件阅读器承载用户单封邮件阅读与高频决策（回复、归档、删除、AI 摘要、安全审阅）。此前迭代把多个操作直接平铺在 `.reader-actions` 中，并将 `.mail-frame` 设为内部滚动的 `flex: 1` 固定盒，导致中/窄视口折行错位、双滚动条与深色「框中框」问题。本设计在不越界修改 `tokens.css` / `primitives*` / `MessageList*` 的前提下，通过消费现有设计 token 完成阅读器体验重塑。

## Goals / Non-Goals

**Goals:**
- 阅读器头部工具条在任意宽度下保持**严格单行**，次要操作按空间动态收入键盘可达的「更多 ⋯」菜单，AI 抽屉开关并入工具条。
- 消除阅读器与 iframe 间的双滚动条及短邮件底部大片空白；加载态使用柔和骨架屏；深浅色主题下 iframe 背景与 `--surface` 无缝融合；「原始白底 / 暗色适配」开关绝不遮挡正文。
- 统一标签行、安全横幅、附件组与 AI 总结卡的卡片语言、重要度分级配色与折叠记忆。
- 提供结构化纯文本阅读排版（72ch 行宽、1.6 行高、引用/签名/等宽块）。
- 窄屏 390×844 下触控目标 `>= 40px`，提供清晰返回与底部粘性回复操作栏。

**Non-Goals:**
- 不修改 Rust 后端、IPC 协议、Tauri 命令或数据库结构。
- 不放宽邮件 HTML 沙箱安全策略（`sandbox="allow-same-origin"`、禁 `allow-scripts`、CSP `script-src 'none'`、`nodeType === 1`）。
- 不修改 `MessageList*`、`Sidebar*`、`settings*`、`tokens.css`、`primitives*`、`src/i18n/`。

## Decisions

### 1. 头部结构与溢出测量策略
- **架构**：`.reader-header` 改为纵向栈：`top`（窄屏返回按钮 + 主题 `h2.reader-title` 两行省略）→ `meta`（发件人、邮箱、完整时间、账户/文件夹、状态徽标）→ `toolbar`（单行不换行：`flex-wrap: nowrap`）。
- **分组**：
  - 主操作组（始终优先保留在工具条）：`回复`、`全部回复`、`转发`、`归档`、`删除`。
  - 次要操作组（按空间自右向左动态溢出进「更多 ⋯」）：`AI 总结`、`AI 抽屉开关`、`星标`、`置顶`、`标为垃圾/非垃圾`、`标为未读`、`存为联系人`、`设为 VIP`。
- **窄环境与测试兼容**：利用 `ResizeObserver` 监听工具条容器宽；当 `measuredWidth === 0`（如 happy-dom 无真实布局测量时）默认全展开（保证 `App.test.tsx` 可直接定位 `.icon-button` AI 总结按钮）；当 `measuredWidth > 0` 时按固定槽位预算精确切分可见项与溢出项。`MessageReader.toolbar.tsx` 也接受可选 `forcedContainerWidth`（仅内部/测试注入）以便在 Vitest 确定性验证溢出与键盘菜单。
- **键盘与 ARIA**：更多菜单使用 `aria-haspopup="menu"`、`aria-expanded`、`role="menu"`、`role="menuitem"`；支持 `ArrowDown` / `ArrowUp` / `Home` / `End` 焦点循环、`Escape` 关闭并归还焦点至触发按钮、点击外部关闭。

### 2. 标签按需输入与快捷键兼容
- 默认渲染已有 `.label-chip` 与紧凑 `+` 按钮（空时显示 `+ 添加标签`，已有标签时显示 `+`）。
- 为不越界修改 `useMessageListBatch.ts` 中 `[data-reader-label-input='true']?.focus()` 的快捷键 `l` 行为，输入框始终以隐藏聚焦锚点形态挂载于 DOM；一旦触发 `focus` 或点击 `+`，立即切换 `labelInputOpen=true` 展开可见输入框并保留焦点；`Enter` 提交、`Escape` 取消、`Blur` 仅在空值时折叠回紧凑态。

### 3. 卡片堆栈统一与「始终信任此发件人」
- 统一容器 `.reader-cards`（`gap: var(--space-2)`），内部卡片统一 `border-radius: var(--r-md)` 与 `--border-soft` / `--border` 边界、`padding: 10px 12px`。
- **远程资源横幅**：温和 `--warning` 左侧线 + 低透明度底色，右侧动作含「显示远程图片」与「始终信任此发件人」。信任列表持久化于 `localStorage`（key: `mailbox.reader.trustedRemoteSenders.v1`，按小写规范化邮箱存储），命中后自动触发显示远程图片并允许用户知情查看状态。
- **AI 总结卡**：折叠状态持久化于 `localStorage`（key: `mailbox.reader.aiDrawerOpen.v1`，默认 `true`）；同时在卡片头部提供收起/展开按钮、在工具条提供状态同步切换按钮；用户主动点击「AI 总结」触发新任务时自动展开面板。重要度 `0..5` 采用阶梯克制样式，避免高饱和色块干扰正文。

### 4. 单一滚动自适应高度 `MailHtmlFrame` 与无缝背景
- **自适应高度**：`MailHtmlFrame` 监听 iframe `load`、内部 `doc.body` `ResizeObserver` & `MutationObserver`、内部 `<img>` `load`/`error` 事件以及外层 `.mail-frame-shell` `ResizeObserver`，经 32ms/rAF 防抖取 `Math.max(body.scrollHeight, documentElement.scrollHeight)` 并钳位在 `[120, 24000]` px，差值 `>= 2px` 时更新 iframe `height` 样式。
- **防锁定陷阱**：`sandbox.ts` 显式保证内部 `html, body { height: auto !important; min-height: 0 !important; overflow-y: hidden; overflow-x: auto; }`，防止 `height: 100%` 邮件样式导致 `scrollHeight` 自我锁死。
- **无缝视觉与兼容性**：保留 `buildDarkAdaptiveCss()` 中 `#161a22` / `#7aa2f7` / `filter: none !important` 以通过既有契约测试；同时在 `applySandboxTheme` 增加可选 `surfaceBackground` / `surfaceColor` 参数，由 `MailHtmlFrame` 从宿主 `getComputedStyle(document.documentElement)` 读取真实 `--surface` 与 `--foreground` 注入覆盖，使浅/深色及 Sand-Graphite/Anthropic 四态均与阅读器背景零色差、无「框中框」；仅当开启「原始白底」时才呈现轻纸面卡片边框。
- **主题切换条与骨架屏**：将「原始白底 / 暗色适配」按钮放置在 iframe 上方独立 `.mail-frame-bar`（右对齐、极简胶囊），绝不覆盖邮件内容；在 `bodyLoading` 或 iframe 初次渲染就绪前展示柔和 `.reader-body-skeleton`。

### 5. 纯文本与窄屏 `sm`
- `MessageReader.plainText.tsx` 将纯文本按行解析为普通段落、`blockquote` 引用（支持多级 `>`）、`-- ` 签名分隔线与弱化签名区、围栏等宽代码块，行宽 `72ch`、行高 `1.6`。
- `sm` 断点（390×844）下 `.reader-header` 第一行放置 `40×40px` 返回按钮与精简单行工具条，第二行为主题与 meta；阅读区底部提供粘性 `.reader-mobile-reply-bar`（`回复` 主按钮 `min-height: 40px` + `全部回复`/`转发` 次按钮）。

## Risks / Trade-offs

- **HTML 邮件自带固定高度/绝对定位**：部分营销邮件含 `height: 100vh` 或固定像素容器。缓解：`sandbox.ts` 限制 `html, body { height: auto !important; }` 并设 `MAX_FRAME_HEIGHT = 24000` 兜底。
- **跨文档 `ResizeObserver` 在测试环境缺失**：happy-dom 下 `ResizeObserver` 可能未覆盖所有 DOM 变动。缓解：所有 observer 访问均做存在性守卫与 `try/catch`，并确保 `tryWire` 在同步 `doc.body` 就绪时立即可测。
- **CSS 级联覆盖**：`audit-ux.css`、`stats-reader.css`、`message-folder.css`、`tempmail-compose.css` 均含阅读器旧样式。缓解：新建 `src/styles/app/polish-reader.css` 并在 `src/styles/app.css` 末尾追加 import，同时清理 `stats-reader.css` 中冲突的旧阅读器尺寸/边框定义。
