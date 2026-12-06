## Purpose

邮件时间在所有界面按用户系统本地时区展示，存量缺失日期的邮件通过原文回填；侧栏 Trash/Junk 默认不显示未读徽标。

## ADDED Requirements

### Requirement: 本地时区展示

所有邮件时间展示（中栏卡片、阅读器头部、同步状态条、设置中的时间戳）MUST 使用用户系统当前本地时区，不得硬编码固定时区。相对格式规则保持：今天显示 `HH:mm`，今年显示 `MM-DD HH:mm`，更早显示 `YYYY-MM-DD`，且「今天/今年」的判定 MUST 基于同一本地时区。

#### Scenario: 非北京时区用户
- **WHEN** 系统时区为 UTC−5 且邮件 `date_epoch` 对应 UTC 15:00
- **THEN** 卡片与阅读器显示 10:00 当地时间，tooltip 完整时间同为本地时区

### Requirement: 存量缺失日期回填

应用启动后 MUST 在后台为 `date_epoch` 为空且已有正文缓存的邮件解析原文 `Date:` 头并回填；解析失败或原文为裸 HTML 片段的邮件保持为空，不得以同步时刻或当前时间冒充。回填 MUST 分批执行、受应用锁门控制，且无待处理行时开销限于一次计数查询。

#### Scenario: 存量修复
- **WHEN** 应用启动且存在 373 封缺日期但有正文的邮件
- **THEN** 后台回填后这些邮件在列表中按真实发送时间排序显示，不再显示「—」

#### Scenario: 无法解析
- **WHEN** 某邮件正文缓存为裸 HTML 片段、无 `Date:` 头
- **THEN** 该邮件 `date_epoch` 保持为空，UI 继续显示「—」

### Requirement: Trash/Junk 未读徽标默认隐藏

侧栏 MUST 默认不为 `special_use` 为 trash 或 junk 的文件夹显示未读计数徽标；用户可在设置开启。统一收件箱未读聚合不受影响。

#### Scenario: 默认隐藏
- **WHEN** 废纸篓中有 12 封未读且未开启显示开关
- **THEN** 侧栏「已删除邮件」不显示徽标，Inbox 徽标不变

#### Scenario: 开启显示
- **WHEN** 用户在设置开启「Trash/Junk 显示未读徽标」
- **THEN** 侧栏两类文件夹恢复显示未读数
