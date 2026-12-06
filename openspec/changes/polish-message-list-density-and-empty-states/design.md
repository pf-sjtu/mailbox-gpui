## Context

邮件列表栏承载于 `.message-list`（三栏布局中栏，桌面受 `--list-width` 控制，中屏 `900×560` 最小可达 `240px`，窄屏 `390×844` 占满 `100%`）。前端样式遵循 `tokens.css` → `primitives.css` → `app.css` 级联规范，禁止在组件层引入硬编码 `#hex` 业务色或 `<11px` 字号，所有改动文件需控制在 ≤400 行。

## Goals / Non-Goals

- **Goals**:
  - 列表头在任意合法列宽（`240px`–`420px`）下保持标题与计数同行且标题完整可读。
  - 分类 Tab 永不折行，与搜索下方过滤 chip 形成清晰的「主层下划线 Tab / 次层紧凑 chip」视觉层级。
  - 邮件行信息降噪，重排为「发件人 + 时间 / 主题 / 真实预览 / 次要 chip」，未读点与复选框共用左侧槽位无跳动。
  - 浅色与深色（Sand-Graphite 与 Anthropic）下未读/已读/选中/hover/focus-visible 五态清晰协调。
  - 所有空态按上下文精准提示，不再把「已延后」显示为收件箱同步引导。
  - 同步退避/部分失败提示收为紧凑可折叠、可关闭、成功自动消隐的状态条。
  - 切夹/加载更多无列表整体闪烁，骨架屏 shimmer 尊重 `prefers-reduced-motion`。
- **Non-Goals**:
  - 不改动后端 Rust 同步调度与 IPC 返回结构（如 `jobs_run.rs` 原文保留在详情折叠区供排查）。
  - 不触碰 `tokens.css`、`primitives/*`、`SyncStatusBar.tsx`、`MessageActionModals.tsx`、`Sidebar*`、`MessageReader*`。

## Decisions

### 1. 容器查询 + 图标化次要操作保障列表头不截断
- 在 `.message-list` 启用 `container-type: inline-size`（名称 `list-pane`）。
- 列表头左侧 `.list-header-title-row` 使用 `display: flex; align-items: baseline; gap: var(--space-1_5)`，主标题 `<h1>`（`var(--text-base)` / `600`）与计数 `<span>`（`var(--text-xs)` / `var(--muted)` / `tabular-nums`）同行展示；多选全选框仅在进入多选模式（`someSelected`）时呈现，避免日常挤压标题。
- 右侧动作区：`AI 总结`、`清理低分` 收为 `32px×32px`（`sm` 断点 `40px×40px`）紧凑幽灵/次级图标按钮，保留完整 `title` 与 `aria-label`；主按钮「立即同步」在 `@container list-pane (max-width: 296px)` 下收起文字仅留同步图标（保留 tooltip 与 `aria-label`），确保标题区始终拥有充足空间。

### 2. 两级筛选视觉区分与 4/8px 栅格
- **主层分类 Tab**（`.list-category-tabs`）：单行 `flex-wrap: nowrap; overflow-x: auto; scrollbar-width: none`，采用底部 `2px solid var(--primary)` 下划线作为激活指示（非激活态 `var(--muted)`），每个 Tab 垂直内边距按 4px 栅格设计且不破坏 `<button role="tab">` 的可访问名称。
- **次层过滤 Chip**（`.list-filters`）：紧随搜索框下方，间距 `padding: 0 var(--space-3) var(--space-2)`、`gap: var(--space-1)`，使用极轻量的分段式小标签（`var(--text-xs)`，`border-radius: var(--r-sm)` 或 `var(--r-pill)`），选中态使用柔和 `var(--secondary)` 底色 + `var(--foreground)` 600 字重，与主层下划线 Tab 拉开清晰层次。

### 3. 邮件行层级、共用槽位与五态视觉
- 左侧 `.message-row-lead` 固定 `width: 18px`，内部采用居中叠加布局：默认未读显示 `6px` `.unread-dot`，已读不渲染灰点噪声；当 `.message-row:hover`、`.message-row:focus-within`、`checked` 为真或列表处于 `data-batch-mode="true"` 时，未读点淡出、15px 自定义风格复选框淡入且 `pointer-events: auto`，在触控空闲态防止误触勾选。
- 主内容 `.message-main` 四层：
  1. `.message-row-top`：`message-peer`（发件人，未读 `700`+`--foreground`，已读 `500`+混合色）+ `.message-meta-right`（置顶、附件图标、`message-time` 等宽右对齐）。
  2. `.message-subject`（主题，未读 `600`，已读 `400`；VIP 徽标前置且小巧）。
  3. `.message-preview`：仅当存在高亮命中或非空且不同于主题的 `snippet` 时渲染；无正文预览时不占 DOM 与高度。
  4. `.message-row-chips`：仅在 `showAccountChip && accounts.length > 1`、存在 `extracted_code` 或 `snoozed_until_epoch` 时渲染单行紧凑次要 chip；账户 chip 使用小号等宽标签（`max-width: 88px`、低对比背景+细边框）。
- 选中态 `.message-row-active`：去掉厚重黑条与硬灰块，改用 `color-mix(in srgb, var(--selected) 68%, var(--surface))` 柔和底色 + 左侧 `2px` 细指示条；`focus-visible` 使用 `box-shadow: inset 0 0 0 2px var(--focus-ring)` 避免被 `overflow: hidden` 裁切。

### 4. 上下文空态、同步条与骨架屏
- `MessageList.empty.tsx` 根据优先级判断当前空态场景：`accountsCount === 0` → `Boolean(searchResults)` → `activeSmartSearch`（细分 `is:snoozed` / `is:unread` / `is:flagged` / `has:attachment` / 自定义）→ `filter !== "all"`（细分未读/星标/附件）→ `activeCategory !== "all"` → 真收件箱或普通文件夹空态。
- `MessageList.syncStatus.tsx` 包装解析 `syncProgress` 与 `statusLine`：活动同步呈现紧凑单行进度条；局部失败/退避提示自动转为温和文案（如「部分文件夹暂未同步完成，稍后会自动重试」）并提供「查看详情」展开原始文本与重试入口及「×」关闭按钮；同步无错完成后 4 秒自动消隐并重置已知警告。
- `MessageList.skeleton.tsx` 提供 7 行贴合真实行高的 shimmer 骨架，在 `@media (prefers-reduced-motion: reduce)` 下关闭位移动画；切夹有既有行时延迟 140ms 才切入骨架屏（期间顶部显示细加载条），并覆盖移除 `message-folder.css` 中造成列表抖动的 `.message-row` `rise` 入场动画。

## Risks / Trade-offs

- **CSS 层叠优先级**：`polish-list.css` 位于 `app.css` 末尾，需准确覆盖 `ai-pane.css` 与 `message-markdown.css` 中高权重旧规则而不破坏 `AiSummaryPane`、`TempMailListPane` 等共用 `.pane-header-list` 的面板。缓解：列表专用精修类名尽量挂载在 `.message-list` 后代选择器下。
- **测试兼容性**：既有 Vitest 依赖 `getByRole("tab", { name: "mail.tab.transactional" })` 与 `getAllByRole("checkbox")` 筛选主题 `aria-label`；复选框保留于 DOM（视觉隐藏）且 Tab 计数若存在须标记 `aria-hidden="true"` 或置于非文本属性，确保无障碍名称与已有测试全绿。
