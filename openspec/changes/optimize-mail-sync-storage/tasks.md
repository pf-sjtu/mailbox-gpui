## 1. 存储层：批提交原子性与批量 API

- [x] 1.1 `commit_imap_envelope_batch_with_delivery_if_cursor`：事务内 prepare 一次 `DELETE`/`INSERT INTO search_index`，仅对实际插入（`changes()>0`）的消息写索引（分词用 `cached_tokenize_search_text`），删除 commit 后逐条 `index_message_content` 循环；验证：新增测试断言批提交后 `search_index` 立即可查且事务内原子。
- [x] 1.2 新增 `imap_existing_uids(account_id, folder_id, uid_validity, &[u32]) -> HashSet<u32>` 单查询；验证：单测覆盖 IN 查询正确性。
- [x] 1.3 新增 `account_by_id(account_id) -> AppResult<Option<Account>>` 主键查询；验证：单测命中/未命中。
- [x] 1.4 实现为 `set_messages_seen_with_outbox(&[(MessageId, Option<OutboxOperation>)], seen)`：seen 更新与 outbox 入队同事务提交，消除「已读已改但远端不回放」的崩溃窗口（比原 spec 的分离 API 更强一致）；验证：批量已读测试断言返回集合与 outbox 行数。
- [x] 1.5 `reindex_missing_search_from_envelopes`：保留 `NOT IN`（`search_index.message_id` 为 FTS5 UNINDEXED 列，`NOT EXISTS` 反而退化为全扫，已在 spec 中更正）；收集后一次 `insert_new_message_documents` 批量插入；验证：`performance.rs` 覆盖检查预算仍通过。

## 2. 同步消费器与 IMAP 单会话

- [x] 2.1 `ServiceEnvelopeBatchConsumer::consume` 改用 1.2 的集合查重（仍在同一 `db.write` 闭包内）；验证：`cargo test -p mailbox-sync` 既有消费器测试通过。
- [x] 2.2 实现为 `AsyncImapClient::visit_folder_envelopes`：单会话内 EXAMINE→按 fetch directive 执行全量/增量拉取（`begin` 在会话内返回 `ImapFetchDirective`），`ImapSource` 提供默认两连接回退；验证：fake/桩测试断言生产路径一次 login。
- [x] 2.3 `sync_imap_folder_with_service` 去掉外层 `source.examine`，状态由会话内 `consumer.begin` 校验；UidTail/Skip 终态直接写 `remote_uid_next` 防 UID 空洞回退游标；验证：既有测试通过 + UIDVALIDITY 变更测试仍返回 `SYNC_UIDVALIDITY_CHANGED`。
- [x] 2.4 `reconcile_imap_folder_with_service`：两次 flags 拉取合并进单会话（3 连接→2，外层 examine 因需远端 UIDVALIDITY 保留）；验证：对账测试通过。

## 3. app 命令层去重读

- [x] 3.1 `account_for_message`/`require_account_server_write`/`compose_send` 等改用 `account_by_id`；验证：`cargo test -p mailbox-app` 通过。
- [x] 3.2 `message_move`/`message_copy`/`message_update_flags`/`message_batch`/`messages_mark_all_read`/`message_labels_get` 等写/读命令从 `open_mailbox_store_for_command` 切到 `database::service()`（`write_blocking`/`read_blocking`），多步写合并进同一 `write` 闭包；验证：既有命令单测通过。
- [x] 3.3 `execute_message_batch`：账户/文件夹解析按 `account_id`/`folder_id` 缓存；`MarkRead`/`MarkUnread` 聚合走 `set_messages_seen_with_outbox` 单事务；验证：批量结果 DTO 逐条语义不变的测试。

## 4. 列表与搜索 N+1

- [x] 4.1 `list_thread_summaries_by_folder` 改两次集合查询：`GROUP BY thread_id` 聚合分页 + 窗口函数取每线程最新信封；验证：conversation 模式既有测试通过。
- [x] 4.2 搜索命中字段：`search_hit_fields_from_index_row` 改批量 `WHERE message_id IN (...)` 一次取五列内存比对；验证：搜索测试 `hit_fields` 断言不变。
- [x] 4.3 UI 高频读查询切 `prepare_cached`（`message_envelope`、`list_*_envelopes*`、`message_labels`、`list_accounts`、`folder_by_id`）；验证：`cargo clippy -D warnings` 通过、行为测试无回归。

## 5. 大文件拆分（≤400 行/文件）

- [x] 5.1 `crates/storage`：`lib.rs` → `store/`（accounts/messages/threads/search/lifecycle/imap_* 等 20+ 域文件）、`mappers/`、`schema/`（`include_str!` SQL 分片）、`search_query.rs`、`types.rs`。
- [x] 5.2 `crates/sync`：`imap.rs` → `imap/`（consumer/reconcile/source/client/tests 子模块）；`outbox.rs` → `outbox/`（replay/executor/plan/tests）；`jmap.rs` → `jmap/`。
- [x] 5.3 `crates/backends`：`imap.rs` → `imap/`（client/fetch/envelopes/flags/move_ops/misc_ops/body/mailbox_ops/mailbox_backend）；ews/graph/jmap/managesieve/pop3/proxy_tunnel/smtp/tempmail 同样按域拆分。
- [x] 5.4 `crates/core`：config/discovery/llm/model/oauth/rules/security/spam 拆为同名目录模块。
- [x] 5.5 `crates/app`：main.rs/main_tests.rs/account/ai/calendar/dtos/ews_sync/folder/message/outbox_worker/rules/runtime/sync_commands/system/tempmail/unsubscribe 全部按域拆分；`tests/` 集成测试拆为 `tests/<name>/main.rs` + part 子模块。
- [x] 5.6 前端：`App.tsx`(2412) → `App.*` hooks/panes 共 14 文件；`tempmail.tsx`(1347) → 6 文件；`compose.tsx`、`rules.tsx`、`MessageList.tsx`、`settings*.tsx`、`Sidebar.tsx`、`MessageReader.tsx`、`MarkdownLite.tsx` 拆分；`api.ts` → `api/` 按命令域 + `mock/`；`i18n.ts` → `i18n/locales/` 按域字典；`mailSecurity.ts` → `mailSecurity/`；`app.css`/`primitives.css` → 按域 CSS 分片。
- [x] 5.7 scripts：`protocol_account_probe.py`/`mailmaster_import.py`/`cloudflare_temp_email.py` 拆为入口 + common/db/probes 模块，CLI 行为不变。
- [x] 5.8 `docs/api-reference.md`(1254) → 入口导航 + `docs/api/` 按域分卷。
- [x] 5.9 拆分机械化 bug 修复：CSS 规则拦腰切断合并、`use super::*`/`use crate::*` 桥接模块 `wildcard_imports` allow、`similar_names`/`needless_pass_by_value`/feature-gated import 修复。

## 6. 收尾验证

- [x] 6.1 `cargo fmt` + `cargo clippy --all-targets -- -D warnings` + `cargo test` 全绿（65 个 test target；app 152、sync 38、storage 全绿；vitest 17 文件 145 用例）。
- [x] 6.2 `cargo test -p mailbox-storage --test performance -- --ignored` 十万级实测（debug）：insert 3.96s / FTS index 9.37s / list page 456µs（预算 200ms）/ search 912µs（预算 300ms）/ reindex 覆盖检查 705ms（预算 2s），全部达标。
- [x] 6.3 `pnpm build:app` 产出 release 可执行文件（`target/release/mailbox-app.exe`）；`verify_reliability.py release` 重建并重新签发 `artifacts/reliability/release-manifest.json`。
- [x] 6.4 `openspec validate optimize-mail-sync-storage --strict` 通过（openspec CLI 1.13.0）。
- [x] 6.5 真实端点验收（新构建 release 二进制）：
  - `scripts/run_native_diagnostics.py` 对 9 个真实配置账户执行 Inbox 只读收信：3 个 ImapSmtp 走单会话增量同步 + 合并对账（17.3s / 1.6s / 11.5s）、1 个 Exchange EWS 分页、5 个 TempEmail，全部 `status=completed`、`errorCode=null`，回执 `artifacts/reliability/native-20260913T011640Z.json`。
  - GreenMail 沙箱：`greenmail_sync_roundtrip`（真实 SMTP 投递→真实 IMAP 增量同步→落库）通过；`imap_integration` 5/5（folder CRUD、flag、move、批量收发、主题搜索）通过。
  - 生产写回探针 14/14 通过：`prod_draft_append_roundtrip`（IMAP APPEND+EXPUNGE）、`prod_imap_copy_and_junk_expunge`、`prod_ews_draft/copy/move/mark_read/send`、`prod_smtp_login_live_accounts`（密码登录）、`prod_smtp_xoauth2_self_send`（XOAUTH2 自发自收）、`prod_rule_forward_self`、`prod_tempmail_list_fetch_pin`、`prod_revalidate_live_accounts`。
  - 唯一未覆盖：`prod_oauth_exchange_bearer` 自行跳过——本机无 Active OAuth Exchange 账户，Bearer 实网路径无验收对象（测试自身报告 skip，非失败）。
