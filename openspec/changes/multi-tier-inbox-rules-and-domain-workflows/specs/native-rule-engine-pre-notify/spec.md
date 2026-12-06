# Native Rule Engine Pre-Notify Execution

## Purpose

将确定性 L0 分类与账户启用的原生邮件规则（`mail_rules`）接入同步落库后、通知派发前的关键链路，并修复 `CountOnly` 通知模式行为，实现规则幂等执行与精确通知抑制。

## ADDED Requirements

### Requirement: Execute L0 Classification and Mail Rules Before Notification Wake

系统 SHALL 在同步引擎将新邮件写入数据库之后、唤醒 `NOTIFICATION_WAKE` 之前，自动完成 L0 分类并执行该账户启用的 `mail_rules`。

#### Scenario: Rule moves or marks message read before notification dispatch
- **WHEN** 同步落库新邮件后存在待派发 `notification_intents`，且启用的 `mail_rules` 将某封新邮件移至其他文件夹、标为已读、删除/标为垃圾或执行跳过通知动作
- **THEN** 规则执行写入 `rule_applied_actions` 防重记录，对应的 `notification_intents` MUST 在通知派发前被抑制（标记 `suppressed`），用户不会收到该邮件的桌面横幅弹窗。

#### Scenario: Repeated rule execution is idempotent
- **WHEN** 同步管线或人工规则运行对同一封邮件重复触发同一动作
- **THEN** 系统基于 `rule_applied_actions(message_id, action_kind, argument)` 幂等跳过已执行动作，不产生重复移动或副作用。

### Requirement: CountOnly Notification Mode Emits Lightweight Event

系统 SHALL 在账户通知偏好为 `NotificationMode::CountOnly`（且未受系统开关或免打扰抑制）时发送轻量级 `mail://new` 计数/状态事件，而非静默丢弃。

#### Scenario: CountOnly mode emits mail://new without full toast suppression
- **WHEN** 全局通知开启、未命中免打扰且邮件位于收件箱，账户通知模式为 `CountOnly`
- **THEN** 派发器 MUST 发出包含未读/新邮件计数信息的轻量 `mail://new` 事件，将意图标记为已处理并计入 `accepted` 计数，同时不弹出单封详情横幅。
