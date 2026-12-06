# Mailbox GPUI 视觉与交互系统级重构规范

## 1. 实机诊断根因汇总

1. **单一控件原语导致层级塌陷**：全应用共用 `control(primary: bool)`，黑底实心块滥用于导航/筛选/工作区，非主操作全是无边框裸文字。
2. **零图标体系**：Windows EXE/托盘缺 `.ico`/`32x32.png`；UI 内部用 Unicode 符号替代矢量图标。
3. **布局几何与裁切缺陷**：`uniform_list` 固定行高下文本未 `whitespace_nowrap()` 导致换行撑爆并拦腰截断；悬停操作条覆盖主题；设置页底部内容缺少独立滚动被裁断；HTML 布局表被渲染成窄边框列并带假缩进与 preheader 粘连。
4. **信息架构臃肿**：黑系统标题栏 + 第二工具栏双层割裂；侧栏底部 7 行工作区挤压账户树；设置页出现双侧栏；阅读器顶部堆叠 6 层控件（含两层重复远图提示）。

## 2. 组件原语规范 (`crates/gpui-app/src/views/ui.rs` + `icons.rs`)

- **图标系统**：注册 `gpui_kit::assets::AllAssets`，封装 `icons::icon(IconName, size, color)`（14px 列表/芯片、15px 导航/工具栏、16px 活动侧轨/主按钮）。
- **按钮阶梯**：
  - `PrimaryButton`：仅用于主 CTA（写邮件、发送、添加账户），`bg(primary)` + `text(primary_foreground)` + `rounded(8px)` + `h(34px)`。
  - `SecondaryButton`：`bg(surface_raised)` + `border(border)` + `hover(accent)` + `rounded(6px)` + `h(30px)`。
  - `DangerButton`：`text(danger)` + `border(border_soft)` + `hover(danger tint)`。
  - `GhostIconButton`：`28×28` 透明圆角按钮，`hover(accent)`，带 tooltip。
  - `NavRow`：`h(30px)`，icon + 文本 + 右对齐 muted 计数；选中态 `bg(sidebar_selected)` + 左侧 `2.5px` `primary` 竖条 + `FontWeight::MEDIUM`。
  - `SegmentedControl`：`bg(secondary)` 槽（`p(2px)` `rounded(8px)`），选中项 `bg(surface)` + `border(border_soft)`。
  - `FilterChip`：`h(24px)` `px(10px)` `rounded(999px)` `text(12px)`；选中态 `bg(selected)` + `FontWeight::MEDIUM`。
  - `StatusBadge`：`h(20px)` `px(6px)` `rounded(999px)` `text(11px)`（协议/状态/VIP/只读语义色）。
  - `Avatar`：`32×32` 圆形首字母头像（`bg(secondary)` + `border(border_soft)` + `FontWeight::SEMIBOLD`）。

## 3. 各区域重构蓝图

### 3.1 窗口顶栏与活动导航
- 根据用户确认采用「44px 左侧图标侧轨 + 38px 融合自定义标题栏」或对应组合；所有视觉 token 严格遵循 `MailboxTheme` 四态，消灭亮色模式黑顶条割裂感。

### 3.2 侧栏账户与文件夹树
- 顶部独立 CTA「写邮件」(`PrimaryButton` + `PenLine` 图标)。
- 精选快捷入口（统一收件箱、发件箱、未读、星标、有附件、稍后提醒）统一 `NavRow`。
- 账户树独立 `flex_1 min_h_0 overflow_y_scroll()`，文件夹严格按 `inbox → drafts → sent → archive → junk → trash → custom(alpha)` 排序并去重，每类配专属 Lucide 图标。

### 3.3 邮件列表（中栏）
- 顶部：带搜索图标与内联清除按钮的搜索框 + 1 行 `SegmentedControl` 快筛 + 1 行轻量 `FilterChip` 分类 + `1px` `border_soft` 分割线。
- 行高精确固定：Standard `84px` / Compact `58px`，`overflow_hidden()` + `border_b_1(border_soft)` + 左侧 `3px` 重要度色条。
- 所有文本严格 `whitespace_nowrap() + truncate()`：
  - 行 1：未读圆点 + 发件人 + 右对齐智能短日期（今天 `HH:MM`、当年 `M月D日`/`MMM D`、跨年 `YYYY/MM/DD`）；悬停时右上角由 `bg(surface_raised)` 胶囊替换为 4 枚图标按钮（已读/星标/归档/删除），绝不遮挡主题。
  - 行 2：单行主题 + 紧凑附件/星标/VIP 图标。
  - 行 3（Standard）：单行摘要 + 右侧内联 `复制验证码` 胶囊。

### 3.4 阅读器（右栏）
- 单行 `40px` 工具栏：主要回复组（回复/全部回复/转发）｜图标操作组（归档/删除/星标/已读/移动/标签/稍后）｜右侧工具组（正文查找切换——默认隐藏、安全浏览器预览、`更多 ⋯` 展开次要操作条：邮件头/导出 EML/原始浅底/保存发件人/VIP/新建待办）。
- 精致邮件头：`18px` 主题 + `32px` 头像 + 发件人/时间 + 标签。
- 合并为**唯一一条**单行远图拦截横幅；AI 摘要无内容时折叠为单行 `32px` 触发条。
- 邮件正文通过 P1 升级后的 `html_view` 宽栏渲染（展开布局表、剥离隐藏 preheader、无假缩进），底部固定紧凑快捷回复栏。

### 3.5 设置与扩展工作区
- 设置页不再与邮件文件夹双侧栏叠加；顶部标题 + 搜索 + 最近保存 + 主操作按钮齐平；主体 `flex_1 min_h_0 overflow_y_scroll()` 绝不裁断底栏。
- 账户卡片：独立分组线、头像、display_name == email 自动去重、协议/认证/状态徽标、规整 Secondary 按钮与 Danger 删除按钮。
- 5 个独立工作区共用同一套 `ui.rs` 原语与图标体系。
