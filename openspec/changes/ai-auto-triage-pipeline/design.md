# Design: ai-auto-triage-pipeline

## Context

动机见 proposal.md。与本设计直接相关的现状（2026-09-13 已核实）：

- 单封总结：`crates/app/src/ai.rs::ai_summarize_message` → `ai/jobs/exec.rs::execute_message_summary`（读 `body_ref` blob → `load_ai_message_plain` → `build_message_summary_request` → `send_llm_structured_json` + `message_summary_submit_tool`）。tool schema（`crates/core/src/llm/tools.rs`）只有 `bullets`；结果仅存 `AI_JOBS` 内存注册表。前端 `App.ai.ts::useAiJobs` 轮询 job。
- 正文：`sync_commands/body.rs::load_body_inner` 命中 `body_ref` 直接解析，否则 `acquire_account` + `acquire_network` 后 `ImapMailboxBackend::fetch_message_body`（`AsyncImapClient::fetch_message_body` 每次登录一次、`BODY.PEEK[]` 全量）。同步 FETCH 项固定 `(UID FLAGS INTERNALDATE ENVELOPE)`，`has_attachment` 基本恒 false；`bodystructure_has_attachment` 已存在于 `backends/src/imap/parse.rs`。`ImapMailboxBackend.source: Arc<dyn ImapBackendSource>`（trait 在 `sync/src/imap/backend.rs`，测试 fake 在 `tests/support.rs`）。
- 调度：`runtime/loops.rs` 的 `NOTIFICATION_WAKE: Notify` + `notification_loop` 模式；`runtime/jobs_run.rs::run_job` 在 `report.total_inserted > 0` 处 notify；`runtime/locks.rs` 提供 `acquire_account`（每账户 1）与 `acquire_network`（全局 4）；`ai/jobs/registry.rs::acquire_body_work`（全局 2，blob 解析）。IDLE 任务不占用 account lane。
- DB：`crate::database::service()` → `DbService`（1 写 2 读 worker，闭包禁网络）。`MailboxStore::open` 在 `schema_migrations` 已达 `SCHEMA_VERSION` 时跳过 migrate，因此任何新表/列都必须 bump 版本。存量 heal 钩子在 `main.rs` setup 后台线程与 `system/lock.rs` 解锁路径。
- 真实库：20817 封；373 封 `date_epoch IS NULL`（全部有 `body_ref`）；718 封无 `body_ref`（716 IMAP）。settings.json 现有 `llm` 已启用（外部 OpenAI 兼容端点，`summarize_max_input_chars=256000`）。
- 前端：`MessageList.row.tsx` / `MessageList.helpers.tsx` / `MessageReader.helpers.ts` / `SyncStatusBar.tsx` / `settings/shared.tsx` 硬编码 `Asia/Shanghai`；`Sidebar.block.tsx` 只对 `junk` 隐藏未读徽标；删除走 `messageBatch({kind:"delete"})`（后端有 Trash 则 `move_message_to_folder`）。

## Goals / Non-Goals

**Goals:**
- 流水线与手动路径共用一个「总结+落库+事件」函数，避免两套真源。
- 正文预取对服务器友好：一账户一会话批处理、只取文本叶子、按范围与并发上限节流。
- 阅读器/列表只读缓存，零额外 LLM 请求；UI 通过事件实时更新，不整列表重载。
- 新增配置全部经 `AppConfig.ai_triage` 持久化于 `~/.config/mailbox/settings.json`，旧文件零迁移。

**Non-Goals:**
- 不改动同步 FETCH 项（不在信封同步阶段拉 BODYSTRUCTURE，规避 QQ 等畸形响应风险）。
- 不做 Exchange/JMAP/POP3/TempEmail 的自动预取（沿用打开时按需路径）。
- 不实现多封合并打分或本地启发式打分；重要度只来自 LLM + 用户调整量。

## Decisions

### D1. 持久化模型：独立表 `message_ai_summaries`，`messages` 仅加 `body_partial`

```sql
CREATE TABLE IF NOT EXISTS message_ai_summaries (
  message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
  status TEXT NOT NULL,                 -- 'done' | 'failed'
  summary TEXT NOT NULL DEFAULT '',     -- 已渲染的要点列表文本（Markdown）
  importance INTEGER,                   -- LLM 原始 0..5；failed 为 NULL
  importance_adjust INTEGER NOT NULL DEFAULT 0,
  reviewed INTEGER NOT NULL DEFAULT 0,  -- 清理流程中用户已做保留决定
  model TEXT, truncated INTEGER NOT NULL DEFAULT 0,
  attempts INTEGER NOT NULL DEFAULT 0, last_error TEXT,
  updated_at_epoch INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_msg_ai_importance ON message_ai_summaries(status, importance);
ALTER TABLE messages ADD COLUMN body_partial INTEGER NOT NULL DEFAULT 0;  -- ensure_column
```
- 有效重要度 = `clamp(importance + importance_adjust, 0, 5)`，在查询层计算（`importance_by_message_ids` 分块 `IN`，≤500/块）。
- 为什么不直接在 `MessageEnvelope`（core 模型）加字段：该模型被 60+ 测试 fixture 构造，改动面过大；改在 app 层 `MessageEnvelopeDto.importance: Option<u8>`，列表命令返回前批量填充。
- `reviewed` 单独存而不是只靠 +1：阈值 >0 时被保留的 0 分邮件加 1 后仍可能 ≤ 阈值，需显式排除。
- 备选：把总结存 blob → 否决，总结体量小（≤ 数百字），SQLite 查询/排序更方便。

### D2. 配置 `AppConfig.ai_triage: AiTriageConfig`（core，`#[serde(default)]` 每字段）

| 字段 | 默认 | 钳制 |
|---|---|---|
| auto_download_enabled | true | — |
| auto_summary_enabled | true | — |
| scope_days | 30 | 1..=3650 |
| body_concurrency | 2 | 1..=8 |
| llm_concurrency | 2 | 1..=8 |
| cleanup_threshold | 0 | 0..=5 |
| keep_bonus | 1 | 0..=5 |
| show_importance_on_cards | true | — |
| show_trash_unread_badge | false | — |

独立于 `LlmConfig`：`llm_config_set` 会整体覆盖 `stored.llm`，混入会让 AI 面板两个分区互相覆盖。命令 `ai_triage_config_get/set` 用 `AppConfig::update_at_paths` 只写 `ai_triage`。

### D3. IMAP 仅文本批量拉取（backends 新 `imap/text_fetch.rs`）

`AsyncImapClient::fetch_message_text_bodies(username, secret, mailbox, uids, kind) -> Vec<ImapTextBodyFetch{uid, raw:Option<Vec<u8>>, partial, has_attachment, error}>`，一次 login + EXAMINE 处理整批，逐 UID：
1. `UID FETCH n (BODYSTRUCTURE RFC822.SIZE)`；`has_attachment = bodystructure_has_attachment`。
2. `!has_attachment && size ≤ 1 MiB` → `BODY.PEEK[]`，`partial=false`（完整缓存，阅读器直接受益）。
3. 否则递归 BodyStructure 收集 text/plain、text/html 叶子 section（1-based 路径 `1`、`1.2`…；单部件非 multipart 用 `1`；`message/rfc822` 不深入；disposition=attachment 的 text 跳过；单叶子 >2 MiB 跳过）。拉 `BODY.PEEK[HEADER]` + 每 section 的 `BODY.PEEK[<sec>.MIME]` 与 `BODY.PEEK[<sec>]`，合成：原 HEADER 去掉 `Content-Type`/`Content-Transfer-Encoding`（含折行续行）→ 追加 `Content-Type: multipart/alternative; boundary=<随机>` → 各部分 = 原 MIME 头 + 空行 + 原始（仍是传输编码态）内容。`partial=true`。
4. 单 UID 失败仅记 `error`。
- 备选 `BODY.PEEK[TEXT]`：仍包含附件字节 → 否决。备选按 `has_attachment` 决策：该列不可信（同步不拉 BODYSTRUCTURE）→ 否决，改为拉取时判定并回写 `has_attachment`（顺带修正附件图标）。
- 合成体用 mail-parser 单测验证 `body_html`/`body_text` 可得、附件数为 0。
- `ImapBackendSource` trait 加 `fetch_text_bodies`；`ImapMailboxBackend::fetch_text_bodies(&[MessageId])` 按 UID 映射的 folder path 分组调用。

### D4. 阅读器对 partial 的处理

`load_body_inner` 读取 `(body_ref, body_partial)`；`partial=true` 视为缓存未命中 → 全量下载 → `set_message_body_ref_partial(id, ref, false)`。AI 路径 `load_ai_message_plain` 不区分 partial。这样附件语义对用户永远完整，而 AI 只花文本流量。

### D5. 流水线 `crates/app/src/ai/triage/`（mod/loop/body_stage/summary_stage，每文件 ≤400 行）

- `TRIAGE_WAKE: Notify`；`spawn_triage_worker()` 在 `main.rs` setup（非 `--observe-runtime`）启动，首轮延迟 30s；`select!{wake, sleep(10min)}`；`RUNNING: AtomicBool` 防重入 + `PENDING_WAKE` 标记一轮结束后续跑。`run_job` 在 `total_inserted > 0` 处同时 `TRIAGE_WAKE.notify_one()`；`ai_triage_config_set` / `ai_triage_run_now` 也 notify。
- 每轮先检查 `app_lock_blocks_background_work()`、`ai_triage` 开关；轮次内每封前再查锁门（沿用 `require_app_unlocked`）。
- 正文阶段：`list_ai_body_candidates(cutoff, 200)` → 按账户分组 → 每账户 task：`acquire_account` + `acquire_network`，全局 `Semaphore(body_concurrency)`；凭据/客户端构造复用 `body.rs` 的 `load_account / load_or_infer_server_config / login_username / resolve_imap_credentials_fresh / build_imap_client`（提升为 `pub(crate)`）；每批 ≤20 UID；成功项：`put_message_body` → `set_message_body_ref_partial` → `update_message_has_attachment` → 缺 `date_epoch` 时 mail-parser `date()` 回填。认证类错误跳过整账户。
- 总结阶段：`list_ai_summary_candidates(cutoff, now-3600, max_attempts=3, 100)`，`Semaphore(llm_concurrency)`；每封调用 `summarize_and_persist(message_id) -> Result<MessageAiSummaryDto,String>`（从 `execute_message_summary` 抽出：加载→截断→请求→解析 `(summary, importance)`→`upsert`/`record_failure`→emit `ai://message_summary`）。手动 job 同样调用它。
- LLM 层：tool schema 增 `importance`（integer 0..5，描述含评分定义）；新增 `parse_message_summary_json -> (String, Option<u8>)`；prompt system 段加入评分标准，user 段加发件人显示名/地址与本地时间（`chrono::Local` `YYYY-MM-DD HH:mm`）。LLM 未给 importance 时存 2（中性）。
- 备选：把流水线塞进 `runtime` 作业队列 → 否决，runtime 是「每账户一个同步任务」的调度器，语义不同；独立 Notify 循环与 `notification_loop` 同构、易读。

### D6. 命令与事件（app，`generate_handler!` + `system/manifest.rs` 登记）

- `ai_triage_config_get/set(AiTriageConfigDto)`，`ai_triage_status -> {running, pending_bodies, pending_summaries, failed, last_round_epoch}`，`ai_triage_run_now`。
- `ai_message_summary_get(message_id) -> Option<MessageAiSummaryDto{message_id, status, summary, importance(有效), raw_importance, reviewed, truncated, model, updated_at_epoch, error, in_scope}>`；`in_scope` 供阅读器区分「等待自动总结」与「范围外，可手动」。
- `ai_cleanup_candidates({threshold?, limit?}) -> Vec<{message: MessageEnvelopeDto, importance, summary}>`。
- `ai_message_keep(message_id) -> MessageAiSummaryDto`（`adjust(+keep_bonus, reviewed=1)` + emit）；`ai_message_unkeep(message_id)`（`adjust(-keep_bonus, reviewed=0)` + emit，供撤销）。删除/撤销删除复用现有 `message_batch delete` 与 `message_move` 回 Inbox。
- 列表填充点：`message_list_unified_inbox`、`message_list_folder`（message/thread 两种 item，thread 取组内最大）、`message_list_thread`、`search_query`。
- 事件 `ai://message_summary` payload = `MessageAiSummaryDto`。

### D7. 前端

- `types.ts`：`MessageEnvelopeDto.importance?: number|null`、`MessageAiSummaryDto`、`AiTriageConfig`、`AiTriageStatus`；`api/ai.ts` + `api/mock` 对应函数与 `listenAiMessageSummary`。
- `App.messages`（或新 `App.aiTriage.ts` hook）：监听事件 → 就地 patch `messages`/`searchResults` 的 `importance`（quiet，不重载）；维护 `summaryByMessageId` 缓存；选中邮件变化时调用 `aiMessageSummaryGet`。
- `MessageReader`：顶部区域三态——有 `done` 记录 → 展示总结 + 重要度徽标；`in_scope && 无记录` → 「等待自动总结…」（不请求）；`failed` 或范围外 → 保留手动 AI 按钮（现有 job 流程，完成后再次 `aiMessageSummaryGet`）。移除「正文加载完自动 startAiSummary」的任何倾向（现状本就没有）。
- `MessageList.row`：`data-importance="0..5"` + CSS 变量分级（`--importance-5-bg` 等基于 token 的 `color-mix(accent)`），受 `show_importance_on_cards` 控制（前端从 `ai_triage_config_get` 读取，缓存于 App 状态，设置保存后广播 `mailbox-ai-triage-pref-changed`）。
- 新 `src/aiCleanup.tsx`（工作区视图 `"aiCleanup"`）：入口为中栏头部按钮「清理低分」+ AI 总结面板；键位见 spec；撤销栈仅保留最近一步；删除后调用现有 `removeMessageFromLists`。
- `settings/ai.tsx` 新分区（拆到 `settings/aiTriage.tsx` 保持 ≤400 行）。
- 时区：`formatMessageDate`/`MessageReader.helpers`/`SyncStatusBar`/`settings/shared` 移除 `timeZone`，用 `Intl.DateTimeFormat(undefined 或 "zh-CN")` 默认本地时区；同步更新对应测试用本地时区断言。
- `Sidebar.block.tsx`：`special_use in {junk, trash}` 且 `show_trash_unread_badge=false` 时不渲染徽标。

### D8. 日期回填 heal

`system/db.rs::heal_missing_dates()`：分批 `list_messages_missing_date_with_body(500)` → 读 blob → 以 `<` 开头的裸 HTML 跳过 → mail-parser `date().map(to_timestamp)` → `update_message_date_epoch`。挂在 `main.rs` 后台线程（`heal_encoded_subjects` 之后）与解锁路径；每次启动运行，无候选时只有一次查询。

## Risks / Trade-offs

- [LLM 成本：每封一次调用] → 默认范围 30 天 Inbox + 并行度 2 + 失败最多 3 次/≥1h 间隔；设置可随时缩小范围或关闭。
- [部分服务端 BODYSTRUCTURE 畸形（QQ 历史邮件）] → 单 UID 失败仅记录错误，整批继续；候选查询不会永久重试同一封（无 body 的邮件下轮仍会成为候选——需在 body 阶段记录失败：复用 `message_ai_summaries` 的 `status='failed'` + `last_error` 前缀 `BODY:`，attempts 同样 ≤3）。
- [partial 合成体解析异常] → 单测覆盖 multipart/mixed、multipart/alternative 嵌套、单部件 text/html、QP/base64 传输编码；解析失败则视同下载失败不落 blob。
- [IMAP 并发与同步/IDLE 争抢] → 走 `acquire_account`（同账户串行）与 `acquire_network`；正文阶段每账户每轮 ≤200 封、每批 ≤20。
- [事件风暴导致列表重渲染] → 前端就地 patch 单条 `importance`，`MessageRow` 已 memo；总结面板只在选中邮件匹配时更新。
- [重要度语义漂移（模型差异）] → 评分定义写入 tool 描述与 system prompt；用户可通过清理流程 +N 纠偏；后续可加「发件人级校正」（非本次）。
- [`reviewed` 只在清理流程写入] → 直接在列表删除/归档不影响；阈值调高时旧「保留」仍被排除，符合「保留即用户判断」。

## Migration Plan

1. 部署：schema bump 自动迁移（新表 + `body_partial` 列，幂等）；settings.json 缺 `ai_triage` 取默认；首次启动 30s 后流水线开跑，先补 Inbox 30 天正文，再逐步总结。
2. 回滚：关闭 `auto_download_enabled`/`auto_summary_enabled` 即停；新表与列对旧逻辑无副作用；`body_partial=1` 的 blob 在旧版本会被当完整正文解析（只是附件列表为空），无数据损坏。
3. 验收（AGENTS 硬约束）：真实账户观察一轮 `[triage]` 日志与 `ai_triage_status`；核对 373 封日期回填后 `date_epoch IS NULL` 计数；`pnpm build:app` 产出 release。

## Open Questions

- 清理工作区入口除中栏按钮外是否要在 AI 收件箱总结面板加一行「N 封低分邮件待清理」提示——不影响接口，前端实现时按 UX 判断补充即可。
