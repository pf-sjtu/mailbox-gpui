# Single Source Navigation Highlight State

## Purpose

保证应用壳层左侧栏与设置中心左侧导航的选中态由单一事实来源驱动，杜绝非邮件视图下的幽灵高亮及悬停/焦点残留导致的双项同时选中。

## ADDED Requirements

### Requirement: Workspace-Aware Sidebar Active Resolution

系统 SHALL 根据当前 `workspaceView`、`selection` 与 `activeSmartSearch` 计算侧栏唯一激活项。

#### Scenario: Non-mail workspace suppresses folder and smart-folder highlights
- **WHEN** `workspaceView` 为 `"settings"`、`"rules"`、`"tempMail"`、`"compose"`、`"aiSummary"` 或 `"aiCleanup"`
- **THEN** 统一收件箱、所有智能文件夹（如「已延后」）及所有账户文件夹均不得处于激活态；
- **AND** 当 `workspaceView === "settings"` 时仅底部设置按钮显示激活态并带 `aria-current="page"`；
- **AND** 当 `workspaceView === "rules"` 时仅底部规则按钮显示激活态。

#### Scenario: Smart search active in mail view excludes unified inbox highlight
- **WHEN** `workspaceView === "mail"` 且存在选中的 `activeSmartSearch`
- **THEN** 仅对应智能文件夹项显示激活态，统一收件箱与账户文件夹均保持非激活态。

### Requirement: Distinct Hover, Active, and Keyboard Focus-Visible in Settings Navigation

设置中心左侧导航 SHALL 明确区分激活态、鼠标悬停态与键盘焦点环，同一时刻有且仅有一个导航项处于激活态。

#### Scenario: Hovering another settings section does not mimic active selection
- **WHEN** 当前激活页为「通知」，用户将鼠标悬停或鼠标点击其他区域（如「签名」）
- **THEN** 「通知」与「签名」不会出现相同的深色选中态；仅当前 `active` 项带 `aria-current="page"`、`.settings-nav-item-active` 背景与强调指示条；
- **AND** 鼠标点击按钮后不常驻焦点描边，仅键盘导航触发 `:focus-visible` 时显示焦点环。
