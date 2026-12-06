## ADDED Requirements

### Requirement: 发件人优先的四层邮件行结构与降噪渲染
`MessageRow` MUST 按照「发件人（未读加粗）+ 状态图标 + 时间 / 主题 / 真实预览 / 次要 chip」的层级渲染；当邮件缺少正文预览或预览与主题完全一致（且无搜索摘要高亮）时，MUST NOT 渲染「无正文预览」占位行；账户 chip MUST 仅在跨账户视图且账户数大于 1 时渲染，并保持小巧低对比样式。

#### Scenario: 邮件无独立摘要文本
- **WHEN** 邮件 `snippet` 为空、仅含空白或与 `subject` 相同且无搜索高亮
- **THEN** 行内不渲染 `.message-preview` 节点与「无正文预览」文本，不占用额外行高

#### Scenario: 单账户或单一文件夹视图
- **WHEN** `showAccountChip` 为 `false` 或 `accounts.length <= 1`
- **THEN** 邮件行内不渲染账户标签 `.tag-account`

### Requirement: 左侧共用槽位复选框与浅深色五态层级
邮件行左侧 MUST 使用固定宽度槽位由未读圆点与复选框共用位置：默认空闲态隐藏复选框仅展示未读圆点，仅在行悬停、`focus-within`、已勾选或处于多选模式时在同一槽位显露复选框，避免布局跳动；浅色与深色主题下的未读、已读、选中、悬停与 `focus-visible` 五态 MUST 层级分明，选中态不得使用生硬黑条重灰块，`focus-visible` 使用内嵌高亮环避免被裁切。

#### Scenario: 悬停或进入多选模式显示复选框
- **WHEN** 用户悬停某行、键盘聚焦行内或至少勾选了一封邮件进入多选模式
- **THEN** 复选框在原未读点槽位内淡入且可交互，主题与发件人横向位置不发生位移
