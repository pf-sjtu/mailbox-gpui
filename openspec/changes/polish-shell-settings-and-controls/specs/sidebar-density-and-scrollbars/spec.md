# Sidebar Density, Account Truncation, Unread Badges, and Global Scrollbars

## Purpose

解决侧栏长邮箱折行省略异常、未读数对齐不一致、底部入口工具栏可访问性与激活态缺失，以及全局浅/深色滚动条与微动效/字号合规问题。

## ADDED Requirements

### Requirement: Clean Two-Layer Account Header and Tabular Unread Badges

侧栏账户块 SHALL 采用「主名称 + 单行省略次要邮箱」结构，所有未读徽标采用右对齐等宽数字排版并支持超限收纳。

#### Scenario: Long email truncates smoothly with tooltip and unread counts align via tabular-nums
- **WHEN** 账户邮箱较长（如 `exampleuser@example.com`）或文件夹未读数超过 `999`（如 `3520`）
- **THEN** 次要邮箱行采用单行 `text-overflow: ellipsis` 并保留完整邮箱的 `title` 提示，不出现四点折行；
- **AND** 所有未读数字启用 `font-variant-numeric: tabular-nums` 并统一右对齐，超过 `999` 显示 `999+` 并在 `title` 保留原始准确数字；
- **AND** 底部 4 个图标按钮均具备 `aria-label`、`title`、清晰可区分激活态与 >=32px（窄屏 >=40px）触控热区。

### Requirement: Thin Tokenized Scrollbars, Motion Guard, and Typography Floor

全局 SHALL 通过设计 token 控制浅/深色细滚动条、`::selection`、过渡时长及字体下限。

#### Scenario: Scrollbars, selection, reduced motion, and >=11px typography across themes
- **WHEN** 在浅色或深色主题下滚动侧栏与设置区或开启 `prefers-reduced-motion`
- **THEN** 滚动条宽度与颜色由 `--scrollbar-*` token 控制且在浅/深色下对比自然；
- **AND** 壳层与设置样式中不包含 `<11px` 字号及新增硬编码业务 `#hex`，并在 `prefers-reduced-motion: reduce` 下关闭过渡与位移动画。
