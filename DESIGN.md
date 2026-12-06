---
version: alpha
name: Mailbox · Sand-Graphite
description: >-
  桌面三栏邮件客户端视觉系统。默认砂石暖调 / 石墨纯黑（Demo C），副配色 Anthropic 暖陶土。
  系统 UI 字体、平面卡片、紧凑密度；禁止绿色主按钮与高饱和强调色。
colors:
  background: "#f0ece6"
  foreground: "#292524"
  surface: "#f8f6f2"
  surface-raised: "#f8f6f2"
  card: "#f8f6f2"
  card-foreground: "#292524"
  muted: "#e4dfd8"
  muted-foreground: "#78716c"
  primary: "#292524"
  primary-foreground: "#f8f6f2"
  secondary: "#e7e2db"
  secondary-foreground: "#292524"
  accent: "#d6d0c8"
  accent-foreground: "#292524"
  border: "#d6d0c8"
  border-soft: "#e4dfd8"
  input: "#d6d0c8"
  ring: "#78716c"
  destructive: "#9b3333"
  danger: "#9b3333"
  warning: "#784700"
  unread: "#356379"
  success: "#3f6b4f"
  info: "#78716c"
  sidebar: "#eae5de"
  sidebar-foreground: "#292524"
  sidebar-muted: "#78716c"
  dark-background: "#000000"
  dark-foreground: "#f0f0f0"
  dark-surface: "#161616"
  dark-surface-raised: "#1e1e1e"
  dark-card: "#161616"
  dark-card-foreground: "#f0f0f0"
  dark-muted: "#1f1f1f"
  dark-muted-foreground: "#a3a3a3"
  dark-primary: "#f0f0f0"
  dark-primary-foreground: "#000000"
  dark-secondary: "#242424"
  dark-secondary-foreground: "#f0f0f0"
  dark-accent: "#3a3a3a"
  dark-accent-foreground: "#f0f0f0"
  dark-border: "#2e2e2e"
  dark-border-soft: "#1f1f1f"
  dark-input: "#2e2e2e"
  dark-ring: "#8a8a8a"
  dark-destructive: "#f17b7b"
  dark-danger: "#f17b7b"
  dark-unread: "#87b5ce"
  dark-warning: "#d6a84c"
  dark-success: "#7ab889"
  dark-info: "#a3a3a3"
  dark-sidebar: "#0d0d0d"
  dark-sidebar-foreground: "#f0f0f0"
  dark-sidebar-muted: "#7a7a7a"
typography:
  display:
    fontFamily: -apple-system, BlinkMacSystemFont, Segoe UI, Microsoft YaHei, system-ui, sans-serif
    fontSize: 24px
    fontWeight: 600
    lineHeight: "1.2"
  title:
    fontFamily: -apple-system, BlinkMacSystemFont, Segoe UI, Microsoft YaHei, system-ui, sans-serif
    fontSize: 17px
    fontWeight: 600
    lineHeight: "1.3"
  body:
    fontFamily: -apple-system, BlinkMacSystemFont, Segoe UI, Microsoft YaHei, system-ui, sans-serif
    fontSize: 14px
    fontWeight: 400
    lineHeight: "1.5"
  body-sm:
    fontFamily: -apple-system, BlinkMacSystemFont, Segoe UI, Microsoft YaHei, system-ui, sans-serif
    fontSize: 13px
    fontWeight: 400
    lineHeight: "1.45"
  caption:
    fontFamily: -apple-system, BlinkMacSystemFont, Segoe UI, Microsoft YaHei, system-ui, sans-serif
    fontSize: 12px
    fontWeight: 400
    lineHeight: "1.35"
  label-mono:
    fontFamily: Cascadia Code, ui-monospace, SFMono-Regular, monospace
    fontSize: 11px
    fontWeight: 400
    lineHeight: "1.2"
    letterSpacing: 0.08em
rounded:
  sm: 6px
  md: 8px
  lg: 12px
  pill: 999px
spacing:
  "1": 4px
  "2": 8px
  "3": 12px
  "4": 16px
  "5": 20px
  "6": 24px
  "1.5": 6px
  "2.5": 10px
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.primary-foreground}"
    rounded: "{rounded.sm}"
    padding: 8px 16px
  button-secondary:
    backgroundColor: "{colors.secondary}"
    textColor: "{colors.secondary-foreground}"
    rounded: "{rounded.sm}"
    padding: 8px 16px
  button-ghost-hover:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.accent-foreground}"
    rounded: "{rounded.sm}"
  icon-button:
    backgroundColor: transparent
    textColor: "{colors.foreground}"
    rounded: "{rounded.sm}"
  field:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.foreground}"
    rounded: "{rounded.md}"
  card:
    backgroundColor: "{colors.card}"
    textColor: "{colors.card-foreground}"
    rounded: "{rounded.lg}"
    padding: 16px
  panel:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.foreground}"
  badge-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.primary-foreground}"
    rounded: "{rounded.sm}"
  chip:
    backgroundColor: "{colors.secondary}"
    textColor: "{colors.foreground}"
    rounded: "{rounded.pill}"
  nav-item:
    backgroundColor: transparent
    textColor: "{colors.sidebar-foreground}"
    rounded: "{rounded.sm}"
  message-row:
    backgroundColor: transparent
    textColor: "{colors.foreground}"
  toast:
    backgroundColor: "{colors.surface-raised}"
    textColor: "{colors.foreground}"
    rounded: "{rounded.md}"
  sidebar:
    backgroundColor: "{colors.sidebar}"
    textColor: "{colors.sidebar-foreground}"
---

## Overview

Mailbox 是**三栏桌面邮件客户端**（侧栏 / 列表 / 阅读·工作区），视觉基准来自 `tmp/demo-c-sand-graphite.html`：**砂石暖调（浅）/ 石墨纯黑（深）**。

气质：朴素、直接、低装饰、紧凑密度。暖砂底、暖白卡片、深棕石字、砂色边框；深色为纯黑底、近白字、低亮度卡片与边框。

**默认配色** `sand_graphite`。**副配色** `anthropic`（暖陶土 / 奶油）仅换色板，不换布局、字阶与组件结构。运行时由 `data-theme-palette` + `data-theme-mode` 驱动（见 `src/theme.ts`）。

设置、撰写、临时邮箱、规则、AI 总结与邮件列表必须共用同一套 token 与原语，禁止各自独立色系。

## Colors

### 默认 Sand-Graphite（浅色）

| Token | 值 | 用途 |
|-------|-----|------|
| background | `#f0ece6` | 页面底色 |
| surface / card | `#f8f6f2` | 列表、阅读、弹层、卡片 |
| surface-raised | `#f8f6f2` | 浮起面板 / toast（浅色可与 surface 同） |
| foreground | `#292524` | 正文与标题 |
| muted-foreground | `#78716c` | 辅助文字（CSS `--muted`） |
| muted / border-soft | `#e4dfd8` | 弱背景 |
| primary | `#292524` | 主按钮、强强调 |
| primary-foreground | `#f8f6f2` | 主按钮字 |
| secondary | `#e7e2db` | 次按钮、chip 底 |
| accent | `#d6d0c8` | hover / 选中底 |
| border | `#d6d0c8` | 统一边框 |
| sidebar | `#eae5de` | 侧栏底 |
| danger / destructive | `#9b3333` | 危险 |
| warning | `#784700` | 警告和 VIP 标签 |
| unread | `#356379` | 发件人旁的未读圆点 |
| success | `#3f6b4f` | 成功（克制绿，不作主品牌色） |
| info | `#78716c` | 信息 |

### 默认 Sand-Graphite（深色）

| Token | 值 | 说明 |
|-------|-----|------|
| background | `#000000` | 纯黑 |
| surface / card | `#161616` | 卡片 |
| surface-raised | `#1e1e1e` | 比 surface 亮一档 |
| foreground | `#f0f0f0` | 近白 |
| muted-foreground | `#a3a3a3` | **有意偏离 demo `#666`**，保证辅助字可读 |
| accent | `#3a3a3a` | **有意偏离 demo `#262626`**，保证选中/hover 可辨 |
| secondary | `#242424` | 次面 |
| border | `#2e2e2e` | 边框 |
| sidebar | `#0d0d0d` | 侧栏 |
| danger | `#f17b7b` | 危险和有色背景上的提示文字 |
| unread | `#87b5ce` | 发件人旁的未读圆点 |

### 副配色 Anthropic

暖陶土 accent，不引入高饱和绿。完整四态值见 CSS `src/styles/tokens.css` 中
`[data-theme-palette="anthropic"]` 块；扩展 UI 时只改 token，不改组件结构。

### CSS 变量映射

| DESIGN / 语义 | CSS 变量 |
|---------------|----------|
| background | `--background` |
| surface / card | `--surface`（列表/阅读底优先用 surface，勿写死白） |
| surface-raised | `--surface-raised` |
| foreground | `--foreground` |
| muted-foreground | `--muted` |
| border / border-soft | `--border` / `--border-soft` |
| primary / primary-foreground | `--primary` / `--primary-foreground` |
| secondary | `--secondary` |
| accent / accent-foreground | `--accent` / `--accent-foreground` |
| sidebar* | `--sidebar` / `--sidebar-foreground` / `--sidebar-muted` / `--sidebar-selected` |
| danger / warning / success / info | `--danger` / `--warning` / `--success` / `--info` |
| unread | `--unread` |
| control hover / selected | `--control` / `--control-hover` / `--selected` |
| ring | `--ring` / `--focus-ring` |

禁止在组件规则中写新的 `#hex` 业务色；语义色一律走变量。

邮件卡片与「重要度配色示例」共用六档色条和底色，0–2 分为灰阶，3 分为蓝灰，4 分为琥珀，5 分为红色。选中与悬停保留档位色条，主题和摘要保持正常对比度。未读圆点与批量复选框分开，且随主题配色切换。

## Typography

**系统 UI 字体栈**（不嵌入 Web 字体）：

- UI / 标题：`-apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", system-ui, sans-serif`
- 等宽标签：`"Cascadia Code", ui-monospace, "SFMono-Regular", monospace`

### 字号阶梯（唯一允许来源）

| 阶梯 | CSS | 值 | 用途 |
|------|-----|-----|------|
| xs | `--text-xs` | 11px | 大写标签、极次要 meta |
| sm | `--text-sm` | 12px | 导航、文件夹、计数、辅助 |
| md | `--text-md` | 13px | 列表正文、toast、按钮 |
| base | `--text-base` | 14px | 设置正文、表单 |
| lg | `--text-lg` | 16px | 栏内强调 |
| xl | `--text-xl` | 17px | 品牌名、栏标题 |
| 2xl | `--text-2xl` | 24px | 锁屏 / 空态大标题 |

新样式禁止再写 `12.5px` / `11.5px` 等半级字号；旧半级在迁移中并入最接近阶梯。

字重：正文 400；列表未读主题 600–700；已读收弱 400–500。不要用展示性超大标题破坏邮件客户端密度。

## Layout

三栏由 `.app-shell` grid 驱动，列宽 CSS 变量 + JS resizer：

- `--sidebar-width` / `--list-width` / reader `1fr`
- 折叠：`data-sidebar-collapsed` / `data-list-collapsed` / `data-reader-collapsed` → 列宽 0 + 边缘 rail
- 断点：根节点 `data-layout-breakpoint=lg|md|sm`（`src/layout.ts`）；窄屏 `data-mobile-pane`
- 面板：底 `surface`，页底 `background`，边框统一 `border`
- 密度：侧栏/列表行高偏紧（约 28–36px 行），间距优先 `spacing` 阶梯

## Elevation & Depth

平面卡片为主。仅允许轻阴影 token：

- `--shadow-sm`：按钮、小浮层
- `--shadow-md`：toast、对话框
- `--shadow-lift`：偶发抬起

hover 优先 `background: accent` 或边框变化，禁止重投影与强渐变。

## Shapes

| 用途 | token | 值 |
|------|-------|-----|
| 按钮、小控件 | `--r-sm` | 6px |
| 输入、行 | `--r-md` | 8px |
| 卡片、面板 | `--r-lg` | 12px |
| 徽标 pill | `--r-pill` | 999px |

整体避免过度胶囊化 SaaS 风；徽标可用 pill，主按钮保持 6px。

## Components

### CSS 范式（强制）

```
tokens.css       → 变量 only（色/字阶/间距/圆角/阴影）
primitives.css   → 视觉配方 only（type / surface / control / btn / chip / nav-row）
app.css          → 结构 only（grid/flex/宽高/overflow/定位/显示隐藏）
```

加载顺序（`main.tsx`）：tokens → primitives → app。

| 要改什么 | 改哪里 |
|----------|--------|
| 颜色 / 字号阶梯 / 间距刻度 | `tokens.css` + 本文件 frontmatter |
| 按钮 / 输入 / 下拉 / 卡片边框 / 标题字阶 | `primitives.css` 配方，或把选择器并入已有配方 |
| 某面板多一列、某列表滚动、折叠宽度 | `app.css` 结构规则 |

**禁止**：在 `app.css` 再写 `border + background + font-size` 三件套；在特性选择器里发明新 hex；为单个 DOM 复制一整段控件样式。

**归纳后的配方名**：

- `type-title` / `type-body-sm` / `type-caption` / `type-label` / `type-xs` / `type-mono`
- `surface` / `surface-raised` / `surface-card` / `surface-inset`
- `control`（及 compact `control-sm`）— 覆盖 settings/compose/wizard/tempmail/rules/search 全部 input·select·textarea
- `btn` / `btn-primary` / `btn-secondary` / `btn-ghost` + 旧类名 `primary-button` 等别名
- `chip` / `badge` / `nav-row` / `panel-header`

旧类名（`.setting-row select`、`.primary-button`…）已并入 primitives 选择器列表，TSX 无需一次改完。

### 组件约定

- **Primary button**：primary 底 + primary-foreground 字
- **Secondary button**：surface 底 + border
- **Ghost / icon-button**：透明底，hover → selected/accent
- **Control**：34px 高、`--text-md`、统一 focus ring 与 select 箭头
- **Setting card**（`.setting-row`）：surface-raised 卡片 + 标题 type-body-sm + 说明 type-caption + 控件 control
- **Nav / folder row**：透明，hover/active → sidebar-selected
- **Message row**：未读加粗；选中 selected；subject=`--text-md`，preview/peer=`--text-sm`
- **Chip / badge / count**：pill + `--text-xs`
- **Panel header**：底边 border，标题 type-title
- **Toast**：surface-raised + shadow-md
- **Sidebar**：仅 sidebar 色面

## Do's and Don'ts

Do:

- 以本文件 + `src/styles/tokens.css` 为 SSOT，改色只改 token
- 所有主操作保持高对比（浅色深石主按钮 / 深色近白主按钮）
- 设置、撰写、列表、阅读、临时邮箱共用 card/border/button token
- 字号与间距只引用 `--text-*` / `--space-*`
- Demo 参考副本放在项目 `tmp/`，禁止改写外部仓库 demo

Don't:

- 不要引入绿色主按钮或高饱和强调色（success 仅状态语义）
- 不要使用与 demo 冲突的强渐变或编辑式装饰
- 不要为折叠增加突兀的常驻大箭头控件
- 不要「一元素一色一规则」；应落到原语 + 修饰符
- 不要在组件 CSS 写死 `#hex`（除 tokens.css 配色层）
- 外部项目原型仅供参考。
