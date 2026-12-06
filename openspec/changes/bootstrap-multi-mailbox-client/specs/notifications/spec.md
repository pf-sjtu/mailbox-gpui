## ADDED Requirements

### Requirement: 新邮件系统通知
系统 SHALL 在收到新邮件时通过 Windows 通知中心（Toast / WinRT Notifications）提醒用户。通知 SHALL 展示发件人显示名与主题摘要（主题超长时截断），并携带定位信息（account_id + message_id）以支持点击直达。仅对收件箱类（非垃圾/草稿/已发送）的真正新邮件触发。【P0】

当前阶段 SHALL 提供 core `NewMailNotification`、SQLite `mail_notification_deliveries`、storage `new_mail_notification_candidate` / `record_mail_notification_delivered` / `mail_notification_already_delivered`，以及 Tauri `notification_new_mail_candidate` / `notification_mark_delivered` 命令。该载荷包含 `account_id` / `folder_id` / `message_id` 的点击定位 JSON，过滤历史同步与非 Inbox 文件夹，并处理空主题/超长主题。真实 Windows Toast 发送由 app-shell/plugin 接线消费该载荷；当前 Rust 后端不直接依赖通知插件，以免在 UI 壳尚未落地前绑定具体权限和前台窗口行为。

#### Scenario: 新邮件系统通知
- **WHEN** 任一启用通知的账户在收件箱收到新邮件
- **THEN** 系统经 Windows 通知中心弹出包含发件人与主题摘要的 Toast 通知

#### Scenario: 点击通知打开邮件
- **WHEN** 用户点击新邮件通知
- **THEN** 应用窗口前置并打开通知所指向的对应邮件

#### Scenario: 主题为空或超长
- **WHEN** 新邮件无主题或主题极长
- **THEN** 通知对空主题显示「(无主题)」、对超长主题截断并加省略号，仍可正常点击直达

#### Scenario: 同步入库的非新邮件不通知
- **WHEN** 首次同步历史邮件或邮件落入垃圾/草稿/已发送文件夹
- **THEN** 系统不为这些邮件弹出通知

### Requirement: 通知聚合与频控
系统 SHALL 对短时间内的多封新邮件进行聚合，避免逐封刷屏。聚合 SHALL 按账户在一个聚合窗口（默认 5 秒可配置）内合并为一条摘要通知（如「账户 X 收到 N 封新邮件」），并对单位时间通知条数设上限（默认每分钟不超过若干条，超出转为聚合）。聚合通知点击 SHALL 直达对应文件夹/会话列表。【P1】

#### Scenario: 多封合并为摘要
- **WHEN** 同一账户在聚合窗口内收到 5 封新邮件
- **THEN** 系统弹出一条「收到 5 封新邮件」的聚合通知，而非 5 条独立通知

#### Scenario: 点击聚合通知
- **WHEN** 用户点击聚合通知
- **THEN** 应用前置并打开对应账户/文件夹的邮件列表

#### Scenario: 频率超限转聚合
- **WHEN** 单位时间内新邮件触发的通知数超过频控上限
- **THEN** 系统将超出部分合并为聚合通知而非逐条弹出

### Requirement: 通知去重
系统 SHALL 对同一邮件（同 account_id + message_id）保证至多一次通知，避免重复同步、IDLE 抖动或重连导致的重复弹窗。【P1】

#### Scenario: 重复同步不重复通知
- **WHEN** 同一封邮件因重连或重复同步被再次拉取
- **THEN** 系统识别其已通知过，不再次弹出通知

#### Scenario: 通知后邮件被快速删除/已读
- **WHEN** 一封邮件通知弹出后立即在其他客户端被标记已读或删除
- **THEN** 系统不重复通知该邮件，已弹出的通知按平台行为存留或随状态撤回

### Requirement: 免打扰时段
系统 SHALL 支持免打扰（DND）时段设置，在该时段内抑制通知，邮件仍正常同步入库。免打扰 SHALL 支持跨午夜区间（如 22:00–07:00）。VIP 例外按其策略可穿透（见 VIP 需求）。【P1】

当前阶段 SHALL 提供 core `DoNotDisturbSchedule`，SQLite `do_not_disturb_schedule`，storage `upsert_do_not_disturb_schedule` / `do_not_disturb_schedule` / `do_not_disturb_active_at`，以及 Tauri `do_not_disturb_*` 命令。时段按本地一天分钟数判断，支持跨午夜；`suppress_vip=false` 时 VIP 可穿透普通 DND，`suppress_vip=true` 表示完全免打扰。真实通知 worker 需在发送前调用该判定；DND 结束后的未读汇总 UI 仍留给 app-shell。

#### Scenario: 免打扰时段静默
- **WHEN** 当前时间处于用户设置的免打扰时段且收到普通新邮件
- **THEN** 系统不弹出通知，但邮件正常入库，可在应用内查看

#### Scenario: 跨午夜区间判定
- **WHEN** 免打扰设为 22:00–07:00 且当前为次日 02:00
- **THEN** 系统判定处于免打扰时段并抑制通知

#### Scenario: 免打扰结束不补弹历史
- **WHEN** 免打扰时段结束
- **THEN** 系统不为时段内被抑制的每封邮件补弹通知，仅以应用内未读计数体现（可选一条汇总）

### Requirement: VIP 与重要邮件提醒
系统 SHALL 支持标记 VIP/重要联系人，对来自 VIP 的邮件给予强提醒，并支持识别/标记重要邮件单独提醒。优先级规则：VIP 邮件在普通免打扰下仍可按用户配置穿透提醒；用户可设置「完全免打扰（含 VIP）」以关闭穿透。【P1 VIP / P2 重要邮件智能识别】

当前阶段 SHALL 复用联系人 `vip` 字段识别 VIP 发件人，提供 core `NotificationPriority` / `NewMailNotificationDecision`，storage `new_mail_notification_decision`，以及 Tauri `notification_new_mail_decision` 命令。决策结果包含通知载荷、`normal` / `vip` 优先级、`strong_reminder` 与 `suppressed_by_dnd`，并按同账户、未删除 VIP 联系人的邮箱地址匹配。重要邮件智能识别与真实强提醒样式/声音由后续 app-shell/AI 任务接线。

#### Scenario: VIP 强提醒穿透免打扰
- **WHEN** 在普通免打扰时段收到来自 VIP 联系人的邮件且 VIP 穿透开启
- **THEN** 系统仍给予提醒（可用区别于普通通知的强提醒样式/声音）

#### Scenario: 完全免打扰下 VIP 也静默
- **WHEN** 用户启用「完全免打扰（含 VIP）」且收到 VIP 邮件
- **THEN** 系统不弹出任何通知，邮件正常入库

#### Scenario: 重要邮件单独提醒
- **WHEN** 系统识别或用户标记某邮件为重要
- **THEN** 系统以重要级别提醒，且不与普通新邮件聚合为同一条

### Requirement: 通知粒度控制
系统 SHALL 支持按账户与按文件夹配置通知开关与通知方式（弹窗/声音/仅计数）。关闭某账户或文件夹通知 SHALL 不影响其他账户/文件夹。【P1】

当前阶段 SHALL 提供 core `NotificationMode` / `NotificationPreference`，SQLite `notification_preferences`，storage `upsert_notification_preference` / `list_notification_preferences` / `effective_notification_preference` / `clear_notification_preference`，以及 Tauri `notification_preference_*` 命令。账户默认偏好可被文件夹级偏好覆盖；未配置时默认为 `banner + sound=true`。偏好已可被 11.1 的通知候选/发送 worker 读取，但真实声音播放和仅计数 UI 展示仍需 app-shell 接线。

#### Scenario: 关闭某账户通知
- **WHEN** 用户关闭某账户的通知
- **THEN** 该账户新邮件不再触发通知，其他账户不受影响

#### Scenario: 仅对特定文件夹通知
- **WHEN** 用户仅为某账户的收件箱开启通知、为其订阅文件夹关闭
- **THEN** 仅收件箱新邮件触发通知，被关闭文件夹的新邮件不通知

#### Scenario: 粒度配置与全局/免打扰叠加
- **WHEN** 账户通知开启但当前处于免打扰时段
- **THEN** 免打扰优先抑制（VIP 穿透除外），账户级开关不覆盖免打扰策略

### Requirement: 系统通知不可用降级
系统 SHALL 在 Windows 通知中心不可用或被系统/用户禁用时优雅降级，至少以应用内未读计数与角标体现，不阻塞邮件同步。【P1】

#### Scenario: 系统通知被禁用
- **WHEN** Windows 系统层面已关闭本应用的通知权限
- **THEN** 系统不报错崩溃，改以应用内未读计数/角标提示，并可一次性提示用户去开启权限

#### Scenario: 通知发送失败
- **WHEN** 调用 Windows 通知 API 失败
- **THEN** 系统记录错误并降级为应用内提示，不影响后续邮件接收与同步
