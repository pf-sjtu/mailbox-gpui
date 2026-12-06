# 优化邮件收发与数据存取热路径

## Why

对核心收/发与数据存取路径做了一轮对照审计（参照 Delta Chat、Thunderbird、Stalwart 等客户端实践），发现若干结构性浪费：同步批提交后 FTS 索引按「每封一个事务」写入；批内逐条 UID 存在性检查；Tauri 写命令每次新建 SQLite 连接并重读 `settings.json`；批量操作按项重查账户/独立事务；IMAP 每个 API 独立 TCP+TLS+LOGIN，单文件夹一次同步至少 2 条连接、对账 3 条、outbox 每操作 1 条。这些在大库/多账户场景放大为可感知的列表卡顿与收信延迟，也放大了崩溃不一致窗口。

## What Changes

- **同步批提交事务合并**：`commit_imap_envelope_batch_with_delivery_if_cursor` 把 `search_index` 的 delete+insert 并入同一事务（信封+UID 映射+通知 intent+FTS 原子提交），消除每封一个 WAL 事务与「已入库未索引」崩溃窗口。
- **批内存在性检查集合化**：信封去重改为一次 `uid IN (...)` 查询进 HashSet，替代逐条 `message_id_by_imap_uid`。
- **批量操作事务化与解析缓存**：新增 `set_messages_seen` / `enqueue_outbox_operations` 等批量存储 API（单事务 + prepare 复用）；`execute_message_batch` 按账户缓存 `list_accounts`/`list_folders` 解析结果；MarkRead/MarkUnread 走批量路径。
- **命令热路径去重读**：新增 `account_by_id` 定点查询替代 `list_accounts().find(...)`；写路径命令复用 `database::service()` 的 DbService 连接而非每次 `open_app_database`。
- **列表/搜索 N+1 消除**：`list_thread_summaries_by_folder` 改单条 GROUP BY 聚合；搜索命中字段改一次 `message_id IN (...)` 批量读取。
- **补索引自愈批量化**：`reindex_missing_search_from_envelopes` 改 `NOT EXISTS` + `insert_new_message_documents` 单事务批写。
- **IMAP 会话复用（协议层）**：`ImapSource` 新增「单会话 examine+拉取」方法（默认回退两连接实现），生产 `AsyncImapClient` 覆盖为一条连接完成 EXAMINE+分批 FETCH，把单文件夹同步从 2 条连接降为 1 条；对账路径同理会话合并。
- **热路径 prepared statement 缓存**：UI 高频读查询（列表/信封/标签/账户）切到 `prepare_cached`。

## Capabilities

### New Capabilities

（无新能力——本变更为既有能力的性能与原子性强化。）

### Modified Capabilities

- `sync-engine`: 收信提交的原子性与批内查重要求变化；新增单会话同步要求。
- `mail-organization`: 批量本地操作+outbox 入队的事务粒度要求变化。
- `search`: 命中字段标注与补索引的批式读写要求变化。

## Impact

- 代码：`crates/storage/src/lib.rs`（批提交、批量 API、查询改写）、`crates/sync/src/imap.rs`（消费器去重）、`crates/backends/src/imap.rs`（单会话拉取）、`crates/app/src/message*.rs`、`crates/app/src/system.rs`。
- 无 schema 变更、无 IPC 契约变更、无外部行为变化（纯性能/原子性）。
- 验证：`cargo test` + `crates/storage/tests/performance.rs`（十万级预算测试）+ release 构建。
