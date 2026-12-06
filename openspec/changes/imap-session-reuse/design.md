# Design: imap-session-reuse

## 1. 后端：多 mailbox 单会话 API

`AsyncImapClient` 新增：

- `visit_folder_envelopes_and_flags(auth, mailbox, consumer, flag_uids, changed_since) -> (status, all_flags, changed_flags)`：登录一次 → `examine` → `consumer.begin` 决策 → 按指令分批 FETCH → 同会话 `UID FETCH FLAGS`（全量 + 可选 `CHANGEDSINCE`）→ 返回。复用现有 `*_on_session` 私有 helper，零协议语义变化。
- `visit_mailboxes_envelopes(auth, mailboxes, per_folder)`：登录一次，逐 mailbox 执行上面的完整周期；任一 mailbox 出错时 drop 会话、重新登录、继续后续 mailbox（失败隔离）。

## 2. 同步层：例行周期合并

- `ImapSource` 新增 `visit_folder_cycle(...)` 默认实现 = 现 `visit_folder_envelopes` + `reconcile_uid_list_flags` 两次调用（fake/桩无感）。
- `reconcile_imap_folder_with_service` 拆出 `reconcile_with_status(db, request, status, all_flags, changed_flags)` 纯本地部分（删除检测/CONDSTORE 回放/游标提交）；远端拉取部分由 cycle 方法在会话内完成。
- `sync_account_inner` 的单夹路径改为一次 `visit_folder_cycle`：`UidTail/Skip` 终态游标语义、Junk/Trash 跳过对账等不变。

## 3. App：多文件夹任务共享会话

- `sync_account_inner` 接受文件夹集合（`folder_ids`）；集合大小 >1 时走 `visit_mailboxes_envelopes` 单会话路径，逐夹 commit 与错误隔离保持现语义。
- `periodic_loop`：同账户多个文件夹同时到期时合并为一个任务（携带 folder 列表），仍受「每账户一个自动任务」约束；单夹到期行为不变。
- 手动整账户同步的 `prepare_manual_full_job` 拆分保留（进度与可取消粒度），但 continuation 改为携带剩余 folder 列表的单次 session 任务——实现上以 `folder_ids` 队列表达。

## 4. 连接数目标

| 场景 | 现状 | 目标 |
|---|---|---|
| 单夹例行同步 | 3 conn | 1 conn |
| N 夹到期的账户一轮 | 3N conn | 1 conn |
| 单夹同步中途会话断 | — | 重连 1 次后继续，重试仍受既有 deadline/取消约束 |

## 风险

- 长会话跨文件夹被服务端 idle 断开：逐夹操作间无空闲等待（连续命令），风险低；失败隔离已覆盖。
- `visit_folder_cycle` 默认实现要保证 fake 测试兼容：默认 = 两次旧调用。
