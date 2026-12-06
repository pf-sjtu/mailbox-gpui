# Design: Multi-Tier Inbox Rules and Domain Workflows

## Context

`b87da54` Spine 已经落地 v42 Schema（`messages.category_bucket`, `sub_kind`, `category_source`, `category_override`, `extracted_code`, `snoozed_until_epoch`, `snooze_return_folder_id`；`message_ai_summaries.category_bucket`, `sub_kind`, `extracted_code`；`mail_rules`, `rule_applied_actions`, `notification_intents`）以及对应的 Core/App DTO 字段（`MessageEnvelope`, `MessageEnvelopeDto`, `MessageListRequestDto.category`, `MessageListFolderRequestDto.category`）。

本设计受文件独占边界约束：不能修改 `unified_inbox.rs`、`mappers/rows.rs`、`main.rs`、`manifest.rs` 及 `dtos/*`。

## Goals / Non-Goals

- Goals:
  - 确定性 L0 分类（毫秒级）+ L1 Jev / L2 LLM 渐进合并，严格遵循硬优先级与用户覆盖锁。
  - 同步落库 -> L0 分类 -> 原生规则执行（幂等）-> 通知意图书写/抑制 -> `NOTIFICATION_WAKE` 的严格时序。
  - 修复 `CountOnly` 通知漏发问题。
  - Jev 候选集 SQL 收口至近 90 天活跃非垃圾/已发送/草稿且正文非 `ews-item:` 占位。
  - 完整支持 Snooze、Undo Send 短延迟窗口、Sent/`scheduled_sends` 补全合并与分类/信封批量填充查询。
- Non-Goals:
  - 不修改 `main.rs` 注册表或前端代码（由 `integrator` 统一接入）。
  - 不新增外部 LLM 通道；所有模型调用继续仅经 `crate::ai::llm_send` / `llm_send_jev`。

## Decisions

### 1. L0->L1->L2 分类引擎分层与优先级
- **L0 (`crates/core/src/classify/`)**：纯同步无 IO 确定性引擎，输入为发件人、主题、摘要/正文预览、头部（`List-Unsubscribe`/`List-Id`/`Precedence`/`Auto-Submitted`）、线程关系（`in_reply_to`/`has_user_replied_in_thread`）、`is_vip`、附件与日历信号。
- **硬优先级顺序**（严格高于 `List-Unsubscribe`）：
  1. `OTP / 验证码`（匹配中英文验证码模式且排除年份/金额/订单号误报）-> `transactional` + `sub_kind = otp` + `extracted_code`。
  2. `Security / 安全告警` -> `priority` + `sub_kind = security`。
  3. `VIP 联系人` -> `priority`。
  4. `同线程往返回复`（`in_reply_to` 或同线程存在用户回复）-> `priority`。
  5. 常规信号：`action`（含 `calendar`/明确待办请求）> `transactional`（`bill`/`shipping`/订单收据）> `newsletter`（`List-Unsubscribe`/营销推广）> `screener`（未知冷启动发件人）或默认 `priority`/`transactional`。
- **L1/L2 合并与覆盖保护**：
  - `category_override IS NOT NULL` 时，L0/L1/L2 一律禁止覆盖 `messages.category_bucket`（但仍可保留或补充非冲突摘要）。
  - `category_source` 记录 `'l0'` / `'l1_jev'` / `'l2_llm'` / `'user'`。当 L0 命中硬优先级（`otp`/`security`/VIP/同线程回复）时，L1 不覆盖其桶，除非用户手动覆盖。

### 2. 原生规则同步前执行与通知闭环
- 在 `crates/app/src/rules/` 提供 `run_pre_notify_triage_and_rules(store, account_id)`：
  1. 批量拉取该账户近期未分类邮件与同线程回复信号、VIP 发件人集合，执行 L0 分类并落库。
  2. 查出该账户启用的 `mail_rules`（`enabled = 1`），依次评估条件并执行动作（含移动、标读、删除、标垃圾、设置分类、跳过通知等），动作记录写入 `rule_applied_actions` 实现幂等。
  3. 对于命中规则后已被移出 Inbox、标为已读/已删/垃圾，或触发跳过通知的邮件，将其处于 `pending` 状态的 `notification_intents` 标记为 `suppressed`（原因 `SUPPRESSED_BY_RULE`）。
- 在 `jobs_run.rs` 中先调用该管线，再唤醒 `NOTIFICATION_WAKE`。
- 在 `notifications/native.rs` 中：`NotificationMode::CountOnly` 且未受 DND/非 Inbox 抑制时，发出轻量 `mail://new` 计数状态事件，标记意图 `delivered` 并计入 `accepted`。

### 3. Jev 候选集收口
- `list_jev_grade_candidates` 与 `count_jev_grades` 统一联表 `accounts a` 与 `folders f`：
  - `a.status = 'active'`
  - `(f.special_use IS NULL OR f.special_use NOT IN ('trash', 'junk', 'sent', 'drafts'))`
  - `COALESCE(m.date_epoch, CAST(strftime('%s', m.created_at) AS INTEGER)) >= ?cutoff`（当前时间减 90 天）
  - 正文就绪判断统一使用 `m.body_ref IS NOT NULL AND m.body_ref NOT LIKE 'ews-item:%'`。

### 4. Snooze、Undo Send、补全与列表批量填充
- **Snooze**：`snooze_message` 写入 `snoozed_until_epoch` 并保留原始 `snooze_return_folder_id`；`unsnooze_due_messages` 将 `snoozed_until_epoch <= now` 的邮件清除延后字段、恢复原文件夹并返回受影响邮件 ID。列表查询自动过滤活跃延后邮件，仅在 `category == "snoozed"` 时展示。
- **Undo Send**：`scheduled_sends.rs` 与 `message/compose/scheduled.rs` 增加短延迟（`grace_secs`）入队支持与撤回取消能力，沿用 `outbox_worker/scheduled.rs` 到期派发闭环。
- **补全扩充**：`autocomplete.rs` 在查询收件箱发件人历史的基础上，联合 `search_index.recipients` 中来自 Sent 文件夹及 `scheduled_sends` 对应草稿的收件人记录，按频次与时间聚合返回。
- **分类列表与信封填充**：因不能修改 `unified_inbox.rs` 与 `mappers/rows.rs`，在 `messages_read.rs` 提供分类/延后感知列表查询及基于 `IN (...)` 批量补全方法，在 `message/list.rs` 中驱动列表过滤并填充 `category_bucket`、`sub_kind`、`extracted_code`、`snoozed_until_epoch`、`is_vip`。
