# Design: Polish Application Shell, Settings Center, Form Controls, and Design Tokens

## Context

`DESIGN.md` 定义了 Sand-Graphite 与 Anthropic 浅/深色双主题视觉体系（4px 栅格、`--text-xs` 11px 起步、禁止硬编码业务 `#hex`、CSS 分层 `tokens -> primitives -> app`）。现有壳层 CSS 与设置组件在连续迭代后出现全局 `:focus` 残留、hover 与 active 视觉同值、原生复选框/下拉/时间输入尺寸割裂、无效类名（`btn--primary` / `settings-section`）及侧栏与主工作区状态脱节等问题。

## Goals / Non-Goals

- **Goals**:
  - 建立以 `workspaceView` + `selection` + `activeSmartSearch` 为唯一输入源的侧栏激活判定函数，保证任意时刻侧栏最多只有一处处于真实激活态。
  - 提供基于设计 token 的 `<Switch>`、`<Checkbox>`、统一高度输入框/下拉与四级按钮体系，全部交互控件严格使用 `:focus-visible`。
  - 统一设置中心头部、分组卡片、两栏设置行、免打扰禁用联动、通知粒度栅格与侧栏账户/徽标/滚动条细节。
  - 所有修改或新建前端源码文件严格保持 `<= 400` 行，零新增硬编码业务色值与 `<11px` 字号。
- **Non-Goals**:
  - 不改动邮件列表、邮件正文阅读器、安全沙箱或后端 Rust/SQLite 逻辑。
  - 不更改 `folderPresentation` 对本地文件夹与账户名映射的既有规则。

## Decisions

### 1. 单一事实来源导航高亮模型
- 新增纯函数 `resolveSidebarActiveState({ workspaceView, selection, activeSmartSearch })`（可导出供测试）：
  - 当 `workspaceView === "settings"`：仅底部设置按钮为激活态（`settings = true`）；所有邮件视图项（统一收件箱、智能文件夹、账户文件夹、规则、临时邮箱）均为 `false`。
  - 当 `workspaceView === "rules"`：仅底部规则按钮激活（`rules = true`）。
  - 当 `workspaceView === "tempMail"`（或 `selection.type === "tempMail"`）：仅临时邮箱入口激活（`tempMail = true`）。
  - 当 `workspaceView === "aiSummary"` 或 `"aiCleanup"` / `"compose"`：所有侧栏导航文件夹均不高亮。
  - 当 `workspaceView === "mail"`：若 `activeSmartSearch` 非空，仅对应智能文件夹激活（`unified` 不激活）；否则按 `selection.type`（`"unified"` 或 `"folder"`）精确匹配唯一项。
- `App.tsx` -> `SidebarSection` (`App.panes.tsx`) -> `Sidebar` / `SidebarSmartFolders` 显式透传 `workspaceView`。当在 `settings` 视图中保留了之前的 `activeSmartSearch` 记忆时，切回 `mail` 可恢复，且在 `settings` 期间不产生虚假高亮。

### 2. 设置中心导航与焦点环分离
- `.settings-nav-item:hover` 仅应用极轻中性悬停底色（如 `color-mix(in srgb, var(--ink) 5%, transparent)`），不与 `.settings-nav-item-active` 共享 `--sidebar-selected`。
- `.settings-nav-item-active` 使用 `--sidebar-selected` + 左侧 2px 强调竖条（`--accent`）+ `font-weight: var(--font-semibold)`，保证悬停项与唯一 `aria-current="page"` 选中项一眼可辨。
- 将 `src/styles/primitives/setting-btn.css` 顶部的 `:focus` 规则改为 `:focus-visible`，避免鼠标点击「保存粒度设置」等按钮后残留永久边框。

### 3. 表单控件与设置页拆分
- 新建 `src/components/ui/Switch.tsx` 与 `src/components/ui/Checkbox.tsx`：
  - `Switch` 内部保留原生 `<input type="checkbox" role="switch" aria-checked={checked} disabled={disabled} />`（视觉隐藏但可键盘 Tab 聚焦、Space 切换、读屏识别），外层包 `.ui-switch` 轨道与滑块。
  - `Checkbox` 内部保留原生 `<input type="checkbox" />` + 16px 自定义勾选框 + ≥32px 点击热区。
- 更新 `SettingToggle`（`src/settings/shared.tsx`）直接渲染 `<Switch>`；更新 `.setting-row` 支持 `:has(> .ui-switch, > .ui-checkbox-field, > input, > select)` 对齐规则。
- `src/settings/ai.tsx` 现有 437 行，拆出 `src/settings/deid.tsx`（脱敏设置模块）使所有文件保持 `<= 400` 行。
- 修复 `src/settings/notifications.tsx` 免打扰 `disabled={!dndEnabled}`、粒度的响应式流式网格以及 `btn-primary` / `btn-secondary`；修复 `src/settings/jev.tsx` 复数类名 `settings-*` 为规范语义类名。

### 4. 侧栏排版与全局 Token 体系
- `src/styles/tokens.css` 新增：`--control-h: 34px`、`--control-h-sm: 30px`、`--transition-fast: 130ms`、`--transition-base: 160ms`、`--scrollbar-size: 6px`、`--scrollbar-track`、`--scrollbar-thumb`、`--scrollbar-thumb-hover`，并增强暗色模式下分隔线与卡片阴影可见度。
- `Sidebar.block.tsx` 与 `Sidebar.tsx` 统一使用 `formatBadgeCount(n)`：超过 999 显示 `999+`，`title` 保留精确数字；数字使用 `font-variant-numeric: tabular-nums` 右对齐。长邮箱使用单行省略 `text-overflow: ellipsis` + `title={account.email}`。
- 壳层样式汇总至 `src/styles/app/polish-shell.css` 并在 `src/styles/app.css` 末尾追加一行 `@import "./app/polish-shell.css";`，最小化与其他并行 worker 的合并冲突。

## Risks / Trade-offs

- **旧 CSS 选择器兼容**：某些测试或模块可能仍使用原生 `<input type="checkbox">` 在 `.setting-row` 中，因此 CSS 选择器同时兼容 `.ui-switch`、`.ui-checkbox-field` 与剩余原生输入框，避免破坏 `App.test.tsx` 等现有测试。
- **跨视图状态切换测试**：需补充单元测试验证 `resolveSidebarActiveState` 与 `Switch` 的 ARIA/键盘行为，并通过 Vite mock build + Playwright 多分辨率浅/深色截图实测确认无视觉回退。
