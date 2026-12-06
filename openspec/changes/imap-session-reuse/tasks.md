# Tasks: imap-session-reuse

## 1. 后端多 mailbox 会话

- [x] 1.1 单会话 examine+envelopes+flags：`backends::imap::cycle::run_folder_cycle_on_session`（`ImapSession` 提升为 `pub`）。
- [x] 1.2 单会话逐夹循环 + 失败重连隔离：`sync::imap::session::SharedImapSession`（惰性连接，任一夹出错即丢弃会话，后续夹重连）。

## 2. 同步层

- [x] 2.1 `ImapSource::visit_folder_cycle` 默认回退实现 + `AsyncImapClient` 生产覆盖。
- [x] 2.2 reconcile 拆出纯本地 `reconcile_apply_flags`；consumer 增加 `reconcile_plan` 钩子产出 `ReconcileFlagsPlan`（可选 `CHANGEDSINCE`）。
- [x] 2.3 多文件夹共享会话入口：`SharedImapSession::run_folder_cycle` / `close`（LOGOUT）。

## 3. App 接线

- [x] 3.1 `sync_account_inner` 支持 `folder_ids` 列表；>1 时共享 `SharedImapSession`。
- [x] 3.2 `periodic_loop` 同账户多夹到期合并为一个批任务（Inbox 优先）。
- [x] 3.3 手动整账户 continuation 路径：保持逐夹 job（保留账户槽让出/取消粒度），但每夹已降为单会话 cycle。跨 job 会话复用有意不做，偏差见下。

## 4. 测试

- [x] 4.1 批任务 due 回写逐夹正确（`batch_due_writes_per_folder_results`）、Inbox 优先（`due_targets_batch_all_overdue_folders_with_inbox_first`）。
- [x] 4.2 GreenMail 集成回归：`imap_integration` 7 用例全过（含 2 个新增 IDLE 用例）。

## 5. 收尾

- [x] 5.1 fmt + clippy + cargo test（54 target 全绿）+ vitest 无回归。
- [x] 5.2 `pnpm build:app` + 真实账户诊断复跑。

## 实现偏差

- 手动整账户同步的 `remaining_folders` continuation 仍是逐夹 job：每个 job 用单会话 cycle（3→1 conn），但跨 job 不共享会话。这是有意取舍——continuation 每夹让出账户槽并降优先级，避免全账户同步饿死实时收信；若把全部余夹塞进 `folder_ids` 会失去该让出语义。
