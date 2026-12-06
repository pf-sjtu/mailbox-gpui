## ADDED Requirements

### Requirement: 内置日历事件管理
系统 SHALL 提供内置日历，支持创建/编辑/删除日程事件，字段至少包含：标题、开始/结束时间、全天标记、时区、地点、描述、参与者、提醒（可多个）、重复规则（RRULE）。日程持久化于本地 SQLite。【P1】

当前阶段 SHALL 提供 core `CalendarEvent` / `CalendarReminder`、SQLite `calendar_events` / `calendar_event_attendees` / `calendar_reminders`、storage 事件 upsert/range list/delete/due reminders/mark triggered，以及 Tauri `calendar_*` 命令。RRULE 当前仅持久化原始字符串，尚不展开重复实例。

#### Scenario: 创建带提醒日程
- **WHEN** 用户在日历中新建一个带「开始前 15 分钟提醒」的日程
- **THEN** 日程保存，并在开始前 15 分钟触发一次提醒

#### Scenario: 结束早于开始
- **WHEN** 用户保存的日程结束时间早于开始时间
- **THEN** 系统拒绝保存并提示时间区间非法，不写入数据库

#### Scenario: 全天事件
- **WHEN** 用户勾选「全天」并选择一个日期
- **THEN** 系统按全天（无具体时刻、按日期对齐）存储与展示，不受当日时刻时区偏移影响

### Requirement: 日历多视图展示
系统 SHALL 以日 / 周 / 月视图展示日程，并支持视图间切换与按日期跳转。【P1】

当前阶段 SHALL 通过 `calendar_event_list(account_id, range_start_epoch_secs, range_end_epoch_secs)` 返回与窗口相交的事件，供 UI 组装日/周/月视图；空窗口返回空列表。

#### Scenario: 多视图切换
- **WHEN** 用户在日 / 周 / 月视图间切换
- **THEN** 日历按对应粒度展示该时间范围内的全部日程（含重复事件展开的实例）

#### Scenario: 跨日/跨视图边界事件
- **WHEN** 某日程跨越午夜或跨越周/月边界
- **THEN** 该事件在相邻日/周/月视图中均正确显示其覆盖区段，不丢失也不重复计为两个独立事件

#### Scenario: 空白时段
- **WHEN** 所选时间范围内无任何日程
- **THEN** 视图正常渲染空白网格，不报错

### Requirement: 重复事件与 RRULE
系统 SHALL 支持 iCalendar RRULE 重复规则（FREQ=DAILY/WEEKLY/MONTHLY/YEARLY、INTERVAL、BYDAY、COUNT、UNTIL）与 EXDATE 例外，并支持对单个实例的「仅此次」修改/删除（生成 RECURRENCE-ID 覆盖项）以及「此次及以后」「全部」三种编辑范围。展开实例数 MUST 设上限（如无 UNTIL/COUNT 的无限重复，按视图窗口惰性展开，不一次性全量物化）。【P1】

#### Scenario: 编辑单个实例
- **WHEN** 用户对一条每周重复事件选择「仅此次」修改时间
- **THEN** 仅该实例被覆盖（RECURRENCE-ID），其余实例不变，原系列规则保留

#### Scenario: 删除单个实例
- **WHEN** 用户对某重复实例选择「仅此次删除」
- **THEN** 系统为该日期写入 EXDATE，该实例不再出现，其他实例保留

#### Scenario: 无限重复惰性展开
- **WHEN** 用户创建一条无 COUNT 且无 UNTIL 的每日重复事件并浏览某月视图
- **THEN** 系统仅展开当前视图窗口所需实例，不无限物化，切换月份时按需展开

#### Scenario: 不支持的 RRULE 片段
- **WHEN** 导入的事件含当前不支持的复杂 RRULE 片段（如 BYSETPOS 组合）
- **THEN** 系统尽力按可识别部分展开并标注「重复规则部分不受支持」，不丢弃整条事件

### Requirement: 时区处理
系统 SHALL 以带时区（IANA tzid）方式存储与展示事件时间，跨时区时按用户当前时区换算显示；导入 .ics 中的 VTIMEZONE/TZID 与 UTC（Z 后缀）时间 MUST 正确解析；全天事件按浮动日期处理不受时区换算影响。【P1】

#### Scenario: 跨时区显示换算
- **WHEN** 一个标注为 America/New_York 时区的事件在用户处于 Asia/Shanghai 时区时被查看
- **THEN** 系统按用户当前时区换算后显示本地时刻，并可提示原始时区

#### Scenario: 夏令时切换
- **WHEN** 事件落在夏令时切换日附近
- **THEN** 系统按该时区的 DST 规则计算实际偏移，显示时刻正确不偏移一小时

#### Scenario: 缺失或未知时区
- **WHEN** 导入的事件时间无时区信息或 TZID 未知
- **THEN** 系统按浮动时间（本地时区）处理并记录告警，不因此丢弃事件

### Requirement: 会议邀请（iCalendar）与 RSVP
系统 SHALL 解析邮件中的 iCalendar(.ics) 会议邀请（METHOD:REQUEST），展示会议详情，支持接受 / 拒绝 / 暂定，并在协议支持时向组织者发送 RSVP 回复（METHOD:REPLY，含对应 PARTSTAT=ACCEPTED/DECLINED/TENTATIVE）。接受/暂定 SHALL 将事件加入本地日历；同时处理取消（METHOD:CANCEL）与更新（同 UID 再次 REQUEST）。【P1】

当前阶段 SHALL 提供 storage `handle_calendar_invite` 与 Tauri `calendar_invite_handle`，解析单个 `VEVENT` 的 `UID` / `SUMMARY` / `DTSTART` / `DTEND` / `LOCATION` / `DESCRIPTION` / `ATTENDEE`。`accepted` / `tentative` 会写入本地日历，`declined` 不写入；命令返回 `rsvp_reply_required=true` 和 `PARTSTAT`，实际 RSVP 邮件发送留给后续发送路径。

#### Scenario: 接受会议邀请
- **WHEN** 用户在含 .ics 邀请的邮件中点击「接受」
- **THEN** 事件加入本地日历，并在协议支持时向组织者发送 PARTSTAT=ACCEPTED 的 REPLY

#### Scenario: 会议被取消
- **WHEN** 用户收到与已入库事件相同 UID 的 METHOD:CANCEL 邀请
- **THEN** 系统将本地对应事件标记为已取消或移除，并提示用户

#### Scenario: 会议更新（改期）
- **WHEN** 收到同 UID 但 SEQUENCE 更高的更新邀请
- **THEN** 系统以更新后的时间/内容覆盖本地事件，并提示「会议已更新」

#### Scenario: 损坏的 .ics
- **WHEN** 邮件附带的 .ics 无法解析（缺少 VEVENT 或字段损坏）
- **THEN** 系统不展示 RSVP 操作，提示邀请无法识别，邮件本身仍正常阅读

### Requirement: 服务端日历双向同步
系统 SHALL 在服务端支持时双向同步日历（CalDAV / Microsoft Graph 日历）。同步 SHALL 增量进行（CalDAV 用 ctag/etag + sync-collection，Graph 用 delta token，游标持久化），并处理本地与远端的更新冲突。冲突解决 SHALL 基于 SEQUENCE/etag 比对：远端更新则以远端为准并保留本地副本，本地与远端同时变更则提示用户选择或按「最后修改时间胜出」策略并记录冲突日志。【P2】

当前阶段 SHALL 提供 core `CalendarSyncState` / `CalendarSyncOperation` / `CalendarSyncConflict`，SQLite `calendar_sync_states` / `calendar_sync_operations` / `calendar_sync_conflicts`，storage 游标 upsert/get、同步操作 enqueue/list/mark done、冲突 record/list/resolve，以及 Tauri `calendar_sync_*` 命令。真实 CalDAV `sync-collection` 请求、Graph `delta` 拉取、远端事件 JSON 到 `CalendarEvent` 的映射和自动冲突策略执行留给 provider/worker 任务；本阶段先保证游标、断点续传队列和冲突审计可持久化验证。

#### Scenario: 双向同步
- **WHEN** 账户提供日历服务且用户启用同步
- **THEN** 本地新增/修改上传到服务端，服务端变更下行到本地，使用增量游标避免全量

#### Scenario: 仅远端变更
- **WHEN** 某事件仅在服务端被修改（etag 变化、本地无改动）
- **THEN** 系统以远端版本更新本地，不产生冲突提示

#### Scenario: 双向同时变更冲突
- **WHEN** 同一事件在本地与服务端自上次同步后都被修改
- **THEN** 系统检测到冲突，按配置策略解决并记录冲突日志，必要时保留败方副本供用户找回

#### Scenario: 同步中断恢复
- **WHEN** 同步过程中网络中断
- **THEN** 系统保留已持久化的游标与已完成部分，下次从断点续传，不重复上传已成功项

### Requirement: 待办事项管理
系统 SHALL 提供待办事项管理，字段至少含：标题、描述、截止日期、提醒、优先级、完成状态、关联邮件引用。支持创建/编辑/删除、按截止日期与优先级排序、完成与重新打开。【P1】

当前阶段 SHALL 提供 core `TaskItem`、SQLite `tasks`、storage `upsert_task` / `list_tasks` / `task_by_id` / `complete_task` / `reopen_task` 和 Tauri `task_*` 命令。列表按优先级、截止时间和标题排序；提醒仅持久化时间，系统通知触发留给通知任务。

#### Scenario: 待办完成标记
- **WHEN** 用户将一项待办标记完成
- **THEN** 该待办状态更新为已完成并记录完成时间，列表中可按设置隐藏或置底

#### Scenario: 逾期待办
- **WHEN** 一项未完成待办的截止日期已过
- **THEN** 系统将其标记为逾期并在列表中突出显示

#### Scenario: 待办带提醒触发
- **WHEN** 待办设置了提醒时间且到达该时间且未完成
- **THEN** 系统触发一次提醒（经通知能力）

### Requirement: 邮件转待办与回链
系统 SHALL 支持将一封邮件转换为待办事项，默认以邮件主题为标题，并保存指向原邮件的稳定引用（account_id + message_id），支持从待办一键回跳原邮件。原邮件被删除时回链 SHALL 优雅降级。【P1】

当前阶段 SHALL 提供 storage `create_task_from_message` 与 Tauri `task_from_message`，使用邮件主题作为待办标题、snippet 作为描述，并保存 `source_account_id` / `source_message_id` 回链。UI 回跳与原邮件不可用提示等待 app-shell 路由接入。

#### Scenario: 邮件转待办
- **WHEN** 用户对一封邮件选择「转为待办」
- **THEN** 系统以该邮件主题创建待办并保存对原邮件的引用

#### Scenario: 从待办回跳邮件
- **WHEN** 用户在一条由邮件生成的待办上点击「打开原邮件」
- **THEN** 系统定位并打开被引用的邮件

#### Scenario: 原邮件已删除
- **WHEN** 待办关联的原邮件已被删除或不可访问
- **THEN** 待办仍保留，回链入口提示「原邮件不可用」，不报错崩溃
