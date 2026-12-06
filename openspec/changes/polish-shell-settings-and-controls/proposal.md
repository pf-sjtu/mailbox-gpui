# Change Proposal: Polish Application Shell, Settings Center, Form Controls, and Design Tokens

## Why

当前应用壳层（侧栏、设置中心、表单控件与全局设计 token）存在以下已反馈的界面与交互缺陷：
1. **设置导航双项高亮与焦点残留**：设置左侧导航「通知」与「签名」可同时呈现选中视觉态（`.settings-nav-item:hover` 与 `.settings-nav-item-active` 共享完全一致的背景色，且全局规则使用 `:focus` 导致鼠标点击后焦点描边残留）。
2. **非邮件视图下侧栏智能文件夹仍高亮**：切入设置、规则、临时邮箱或 AI 统计/清理等非邮件工作区时，侧栏智能文件夹（如「已延后」）与邮件文件夹仍维持激活态，造成主导航与子视图状态冲突；底部设置按钮缺少激活态。
3. **表单控件风格割裂与语义/对齐缺陷**：设置页大量使用未封装的大尺寸原生复选框（如通知、同步、AI、Jev 页开关）、原生下拉与时间输入框；`启用免打扰` 未对齐且关闭时未禁用起止时间框；`notifications.tsx` 与 `SidebarSmartFolders.tsx` 引用不存在的 `btn--primary` 导致样式丢失；`jev.tsx` 使用复数 `settings-*` 类名与无样式 `<button>`。
4. **设置页头部、卡片与粒度表单排布不均**：部分下拉框和按钮在窄宽下错行或挤压，卡片边框、阴影、最近保存提示与分组节奏不统一。
5. **侧栏密度、邮箱截断与徽标/滚动条缺陷**：长邮箱（如 `exampleuser@example.com`）折行截断显示 `....`；未读徽标缺少 `tabular-nums` 与超长（>999）收纳；文件夹缩进、折叠箭头、图标尺寸与底部 4 个工具按钮缺少明确一致规范；滚动条在浅/深色下未由统一 token 控制。
6. **全局视觉基础缺口**：缺少统一控件高度、滚动条与动效时长 token，部分组件存在 `<11px` 字号或未覆盖 `prefers-reduced-motion`。

## What Changes

1. **单源导航高亮（`single-source-nav-state`）**：
   - 将 `workspaceView` 注入侧栏导航状态计算，非 `"mail"` 工作区下自动抑制邮件视图（统一收件箱、智能文件夹、账户文件夹）的高亮，仅对应入口（设置齿轮、规则、临时邮箱）激活。
   - 当 `activeSmartSearch` 在 `"mail"` 视图生效时，不与统一收件箱同时高亮。
   - 严格区分设置左侧导航 `:hover`、`:focus-visible` 与激活态（唯一 `aria-current="page"` + `.settings-nav-item-active`）。
2. **统一表单控件体系（`form-controls-system`）**：
   - 新增可复用 `<Switch>`（保留原生 `checkbox` 语义 + `role="switch"` + `aria-checked` + 键盘操作与禁用态）与 `<Checkbox>`，并接入 `SettingToggle` 与所有设置页。
   - 统一 `.control` / `<select>` / `<input type="time|number">` 高度（`--control-h` / `--control-h-sm`）、自定义下拉箭头、`.btn-primary` / `.btn-secondary` / `.btn-ghost` / `.btn-danger` 层级、禁用态与 `aria-invalid` 错误态；全局 `:focus` 切换为 `:focus-visible`。
3. **设置页布局与拆分（`settings-row-layout`）**：
   - 统一 `.settings-header`、最近保存提示、卡片圆角/边框/阴影，两栏 `.setting-row`（左标题+弱化说明，右控件）适配自定义 `<Switch>` / `<Checkbox>`。
   - 修复免打扰勾选对齐与关闭时禁用起止时间框、通知粒度表单响应式流排布、以及 `jev.tsx` / `notifications.tsx` 类名缺失；拆分 `ai.tsx` 脱敏区块至 `deid.tsx` 以确保所有文件 `<= 400` 行。
4. **侧栏密度、滚动条与全局 token（`sidebar-density-and-scrollbars`）**：
   - 账户行采用「主名 + 次要单行省略邮箱（含 `title`）」双层结构；未读徽标右对齐 `tabular-nums`（超 `999` 展示 `999+` 并在 `title` 保留精确数值）；统一文件夹树缩进/箭头/图标与底部 4 按钮 `aria-label`/`title`/激活态。
   - 在 `src/styles/tokens.css` 补充 `--control-h*`、`--transition-*`、`--scrollbar-*` 等浅/深色 token；新增 `src/styles/app/polish-shell.css` 统管壳层精修、`::selection`、`prefers-reduced-motion` 及 `<11px` 字号清理。

## Impact

- Affected areas: `src/styles/tokens.css`, `src/styles/primitives/*`, `src/styles/app.css`, `src/styles/app/polish-shell.css`, `src/components/ui/*`, `src/components/Sidebar*.tsx`, `src/settings*.tsx`, `src/App.nav.ts`, `src/App.tsx`, `src/App.panes.tsx`, `src/App.ux.tsx`。
- Strict boundary compliance: 不修改任何邮件列表/正文阅读器组件（`MessageList*`、`MessageReader*`、`MailHtmlFrame*`、`App.reader.tsx`）。
