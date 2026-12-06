## Context

存储层现状：`MailboxStore` 包一个 `rusqlite::Connection`（`!Send`），`DbService` 已落地一写两读 worker。收信批提交 `commit_imap_envelope_batch_with_delivery_if_cursor` 在 `tx.commit()` 后对每条消息再调 `index_message_content`（每条一个事务）。消费器 `ServiceEnvelopeBatchConsumer::consume` 逐条 `message_id_by_imap_uid` 查重。app 写命令用 `open_mailbox_store_for_command` 每命令开新连接，并用 `list_accounts().find()` 解析单账户。IMAP 后端 24 个入口各自 `login→命令→logout`；一次文件夹同步 = examine（1 连接）+ visit_*（1 连接）。

约束（AGENTS.md）：core crate 不依赖 Tauri；删消息必须先收集 blob refs；搜索热路径禁止 bulk reindex；新命令优先结构化错误 DTO；改动后必须 `pnpm build:app` 出 release。

## Goals / Non-Goals

**Goals:**
- 收信批提交全程原子（信封+UID 映射+游标+通知 intent+FTS 同一事务），批级事务数为常数。
- 批内查重、命中字段、会话摘要、批量 flags/outbox 全部消除 N+1。
- 单文件夹 IMAP 同步/对账各一条连接；Tauri 命令全面走 `DbService`。
- 行为与 DTO 契约不变；全部改动可被现有测试 + 新事务计数测试覆盖。

**Non-Goals:**
- 不改 schema（`sort_epoch` 物化/统一收件箱索引覆盖留作后续 change）。
- 不做 IMAP 连接池跨操作复用（`ConnectionPoolPolicy` 接线留作后续 change）；不动 IDLE。
- 不拆 `storage/src/lib.rs` 9.8k 行单文件（纯结构调整，收益低风险高）。
- 不把 `search_index` 改 contentless/external-content（`message_id` UNINDEXED 列查询依赖现有形态）。

## Decisions

- **D1 批提交内联 FTS**：在 `commit_imap_envelope_batch_with_delivery_if_cursor` 事务内 prepare 一次 `DELETE`/`INSERT INTO search_index`，仅对 `INSERT OR IGNORE` 实际插入（`changes()>0`）的消息写索引；`recipients`/`attachment_name` 传空与现状一致，分词复用 `cached_tokenize_search_text`。备选：提交后调 `insert_new_message_documents`——仍有「已提交未索引」窗口，否决。
- **D2 查重改集合查询**：消费器 `consume` 内一次 `SELECT uid FROM imap_message_uids WHERE account_id=? AND folder_id=? AND uid_validity=? AND uid IN (...)`（批 ≤200 直接拼 IN），进 `HashSet<u32>` 过滤。保留 `envelope_to_message` 先决条件——`messages.id` 是随机 UUID，`INSERT OR IGNORE` 无法对信封去重，只能先查 UID 映射。备选：给 `imap_message_uids` 触发器或用 UID 派生 message id——改动面大，否决。
- **D3 命令层复用 DbService**：`message_*` 等命令把 `open_mailbox_store_for_command` 换成 `database::service()` 的 `read_blocking`/`write_blocking`。多步写（本地更新+outbox 入队）放进同一 `write` 闭包天然串行，消除与同步 worker 的 busy 竞争。`AppConfig::load_*` 本轮仍每次读盘（文件小、5s 周期循环可接受），仅消除 `list_accounts` 全表扫——新增 `account_by_id` 主键查询。
- **D4 批量 API**：`MailboxStore` 新增 `set_messages_seen(&[MessageId], bool) -> AppResult<Vec<MessageId>>`（单事务、prepare 一次、返回实际更新者）与 `enqueue_outbox_operations(&[OutboxOperation])`（单事务）。app 层 `execute_message_batch` 对 `MarkRead`/`MarkUnread` 聚合 ID 走批量 API + 每账户一次 `account_by_id`/`list_folders` 缓存；Move/Delete/AddLabels/MarkJunk 保留逐项语义但复用同一缓存。
- **D5 N+1 改写**：`list_thread_summaries_by_folder` 改单条 `GROUP BY thread_id` + 关联最新信封（窗口/相关子查询取每线程 `MAX(rowid)` 行）；搜索命中字段改 `WHERE message_id IN (...)` 一次拉回五列在内存比对；`reindex_missing_search_from_envelopes` 改 `NOT EXISTS` + 收集后一次 `insert_new_message_documents`。
- **D6 IMAP 单会话**：`ImapSource` 新增 `visit_uid_range_envelopes_since(auth, mailbox, uid_start, batch_limit, consumer) -> AppResult<ImapMailboxStatus>`，默认实现 = `examine` + 旧 `visit_uid_range_envelopes`（两连接，fake 兼容）；`AsyncImapClient` 覆盖为单连接（EXAMINE 一次拿 status，`uid_end` 由会话内 `uid_next-1` 推导，UID FETCH `start:*` 语义）。`consume.begin(status)` 已校验 UIDVALIDITY。`sync_imap_folder_with_service` 增量路径改走该入口，去掉外层 `source.examine`。对账同理新增 `reconcile_fetch_flags` 单会话方法。
- **D7 `prepare_cached`**：仅切换 UI 高频读路径（`message_envelope`、`list_*_envelopes*`、`message_labels`、`folder_*`、`list_accounts`）——`Connection::prepare_cached` 换签名最小；事务内循环语句维持显式 prepare 不变。

## Risks / Trade-offs

- [FTS 并入事务拉长写事务时长] → 批量仍按 `batch_limit ≤200` 分段提交，单事务时长有界；WAL 下读者不阻塞。
- [消费器 `expected_cursor` 乐观锁与去重集合查询的交互] → 集合查询在同一 `db.write` 闭包内执行，与提交同事务，无新并发面。
- [单会话 sync 改变 `ImapSource` trait] → 新增方法带默认实现，fake source 与既有测试不破坏；生产覆盖经单测断言「一次 login」。
- [批量 `set_messages_seen` 与逐项 outbox 语义差异] → outbox 仍逐条入队（同事务），`queued_sync_operation_ids` 逐条返回，DTO 契约不变。
- [DbService write_blocking 与旧 `open_app_database` 并存] → 逐命令迁移，旧路径保留给启动期/诊断命令；不一次全切。

## Migration Plan

无数据/配置迁移。全部改动向后兼容；回滚 = revert 对应 commit。

## Open Questions

- `sort_epoch` 物化列 + 统一收件箱覆盖索引：需 schema v37 + 回填，单独立项评估真实大库收益。
- outbox 回放按账户共享 IMAP 会话（`AppOutboxExecutor` 层 session 缓存）：依赖协议层 session 抽象稳定后再接。
