# Settings Header, Card Rhythm, and Responsive Row Layout

## Purpose

规范设置中心各分页的头部信息、卡片容器、两栏设置行、免打扰时段联动及通知粒度表单在宽屏与窄屏下的整齐排布。

## ADDED Requirements

### Requirement: Unified Two-Column Setting Row and DND Disablement

设置行 SHALL 保持清晰的「左：标题+弱化说明，右：控件」或垂直堆叠布局，并确保免打扰开关与时间控件联动一致。

#### Scenario: DND checkbox aligns cleanly and disables time inputs when off
- **WHEN** 进入通知设置页且未勾选「启用免打扰」
- **THEN** 勾选框与标题垂直居中对齐；
- **AND** 起止 `<input type="time">` 均带有 `disabled` 属性，视觉明确呈现不可编辑态；开启后恢复可编辑。

### Requirement: Responsive Notification Scope Granularity Grid and Clean Card Rhythm

系统 SHALL 保证账户与文件夹通知粒度选择栏在常规与窄视口下整齐对齐不挤压、不产生按钮常驻焦点框，并保证所有设置文件不超过 400 行。

#### Scenario: Notification granularity controls and settings cards stay aligned across viewports
- **WHEN** 在 `1440x900`、`900x560` 与 `390x844` 下查看通知设置与 AI 设置页面
- **THEN** 账户选择、文件夹选择、提示音复选框及「保存粒度设置」等按钮具备合理的换行网格与间距，中文选项文本不被不当截断；
- **AND** 拆分超长的 `src/settings/ai.tsx`（提取脱敏部分至 `src/settings/deid.tsx`），确保全部设置源码文件 `<= 400` 行。
