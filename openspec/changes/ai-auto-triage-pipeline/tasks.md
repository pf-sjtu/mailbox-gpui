# Tasks: ai-auto-triage-pipeline

## 1. 配置与存储

- [x] 1.1 core：新增 `AiTriageConfig` 挂 `AppConfig.ai_triage`（每字段 serde default、Default 值见 design D2）；单测覆盖默认值与缺字段反序列化（`cargo test -p mailbox-core`）。 （`crates/core/src/config/ai_triage.rs` 与 `AppConfig.ai_triage`）
- [x] 1.2 storage：bump `SCHEMA_VERSION`，新表 `message_ai_summaries` + 索引写入 `schema/part_features.sql` 与 migrate 兜底，`messages` 加 `body_partial` 列（`ensure_column`）；对真实库副本验证迁移幂等（打开两次无报错、`PRAGMA table_info`）。 （`part_ai.sql` 与 `part_core.sql` 含 `body_partial`；真实库副本幂等核对并入 6.1）
- [x] 1.3 storage：新模块 `store/ai_summaries.rs`——upsert/failure/读取/`importance_by_message_ids`（分块 IN）/`adjust_message_importance`/`list_ai_body_candidates`/`list_ai_summary_candidates`/`count_ai_pending`/`list_ai_cleanup_candidates`/`list_messages_missing_date_with_body`/`set_message_body_ref_partial`/`message_body_ref_state`/`update_message_has_attachment`；`tests/ai_summaries.rs` 覆盖 upsert 保留调整量、有效重要度钳制、候选筛选（范围/协议/状态/重试间隔）、清理候选排序与 reviewed 排除。 （`store/ai_summaries/*` 与 `storage/tests/ai_summaries/main.rs`）

## 2. IMAP 仅文本拉取

- [x] 2.1 backends：`imap/text_fetch.rs` 实现 `fetch_message_text_bodies`（一次登录批处理、BODYSTRUCTURE 判定、≤1 MiB 无附件走全量、其余合成 multipart/alternative partial）；纯函数（section 收集、HEADER 清洗、合成）单测，并用 mail-parser 断言合成体 `body_html/body_text` 可得且 `attachments()` 为空（`cargo test -p mailbox-backends`）。 （`crates/backends/src/imap/text_fetch.rs`）
- [x] 2.2 sync：`ImapBackendSource` 加 `fetch_text_bodies`，`ImapMailboxBackend::fetch_text_bodies(&[MessageId])` 按 folder path 分组；测试 fake 补实现，既有 sync 测试全绿。 （`crates/sync/src/imap/backend/bodies.rs` 按 folder path 分组）
- [x] 2.3 app：`load_body_inner` 读取 partial 状态，partial 视为未缓存并全量覆盖后清除标记；单测/集成测试验证 partial 邮件打开后 `downloaded=true` 且附件列表恢复。 （`sync_commands/body_preview.rs` 读取 partial 并全量覆盖）

## 3. LLM 与流水线

- [x] 3.1 core：`message_summary_tool_parameters_schema` 增 `importance`（0..5 + 评分定义），新增 `parse_message_summary_json -> (String, Option<u8>)`；`llm_client.rs` 测试覆盖有/无 importance、越界钳制。 （`crates/core/src/llm/tools.rs` importance schema 与 `parse_message_summary_json`）
- [x] 3.2 app：prompt 加评分标准与「发件人显示名/地址、本地时间」；抽出 `summarize_and_persist(message_id)`（加载→截断→LLM→解析→upsert/failure→emit `ai://message_summary`），`execute_message_summary`/手动 job 改为调用它；单测验证失败路径写 `record_message_ai_failure`。 （`crates/app/src/ai/jobs/exec.rs::summarize_and_persist`）
- [x] 3.3 app：`ai/triage/` 模块——`TRIAGE_WAKE`、`spawn_triage_worker`（30s 首轮、10min 兜底、防重入+续跑）、正文阶段（账户分组、`acquire_account/acquire_network`、`Semaphore(body_concurrency)`、每批 ≤20、落 blob + partial 标记 + has_attachment + 缺日期回填、认证失败跳账户、单封失败记 `BODY:` 前缀错误）、总结阶段（`Semaphore(llm_concurrency)`、候选重试 ≥1h/≤3 次）、`[triage]` 轮次日志；纯函数（分组、候选过滤）单测。 （`crates/app/src/ai/triage/*` 与 `TRIAGE_WAKE`）
- [x] 3.4 app：`run_job` 在 `total_inserted > 0` 处 notify `TRIAGE_WAKE`；`main.rs` setup 启动 worker（`--observe-runtime` 不启动）；`cargo build` 通过。 （`crates/app/src/main.rs` setup 启动分诊 worker）

## 4. 命令、DTO 与日期回填

- [x] 4.1 app：命令 `ai_triage_config_get/set`（钳制、`update_at_paths` 只写 `ai_triage`、set 后 notify）、`ai_triage_status`、`ai_triage_run_now`、`ai_message_summary_get`（含 `in_scope`）、`ai_cleanup_candidates`、`ai_message_keep`/`ai_message_unkeep`；`generate_handler!` 与 `system/manifest.rs` 登记；DTO 单测（dto 测试文件）与 manifest 测试通过。 （`ai/triage/commands.rs` 与 manifest 登记）
- [x] 4.2 app：`MessageEnvelopeDto.importance`，在 `message_list_unified_inbox`/`message_list_folder`（thread 取组内最大）/`message_list_thread`/`search_query` 批量填充；集成测试验证有记录邮件返回有效值、无记录为 null、无 N+1（单次批量查询）。 （`message/list.rs::fill_envelope_importance` 批量填充）
- [x] 4.3 app：`heal_missing_dates()` 挂 setup 后台线程与解锁路径；在测试 DB 中构造 NULL 日期 + 含 `Date:` 的 blob 与裸 HTML blob，验证前者回填、后者保持 NULL。 （`system::heal_missing_dates` 挂 setup 后台线程）
- [x] 4.4 Rust 收口：`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全绿。 （本轮 `cargo fmt`、严格 Clippy 与全工作区测试全绿）

## 5. 前端

- [x] 5.1 `types.ts`/`api/ai.ts`/`api/mock`：新 DTO、命令封装、`listenAiMessageSummary`；`api.test.ts` 补 invoke 名称断言。 （`src/api/ai.ts::listenAiMessageSummary`）
- [x] 5.2 列表：`MessageEnvelopeDto.importance` 消费，`MessageRow` `data-importance` + CSS 分级配色（token/`color-mix`）、tooltip「重要度 N/5」、受 `show_importance_on_cards` 控制；事件到达就地 patch `messages/searchResults`（不重载）；组件测试覆盖配色属性与开关。 （`MessageList.row.tsx` `data-importance` 与分级配色）
- [x] 5.3 阅读器：选中邮件时 `aiMessageSummaryGet`，三态展示（done/等待自动总结/失败或范围外可手动）；打开邮件不触发 LLM（测试断言不调用 `ai_summarize_message`）；手动 job 成功后刷新缓存展示；事件到达匹配选中邮件即更新。 （阅读器三态与 `aiMessageSummaryGet`，打开不触发 LLM）
- [x] 5.4 清理工作区 `src/aiCleanup.tsx`（视图 `"aiCleanup"`，中栏入口按钮）：候选加载、逐封卡片、键位（←/Delete 删、→/Space 保留、↓/S 跳过、Backspace/Z 撤销、Esc 关闭）、进度、全部删除剩余（确认）、删除后 `removeMessageFromLists`；测试覆盖键位 → 对应 api 调用与撤销。 （`src/aiCleanup.tsx` 清理工作区）
- [x] 5.5 设置：`settings/aiTriage.tsx` 分区（全部配置项 + 状态 + 立即运行），保存走 `ai_triage_config_set` 并广播偏好变更；`Sidebar.block` 对 trash/junk 依 `show_trash_unread_badge` 隐藏徽标；i18n zh/en 字典补齐；测试覆盖徽标隐藏与开关。 （`src/settings/aiTriage.tsx`、`Sidebar.block.tsx` trash/junk 徽标开关）
- [x] 5.6 本地时区：`MessageList.helpers`/`MessageReader.helpers`/`SyncStatusBar`/`settings/shared` 去掉 `Asia/Shanghai`，改系统本地时区；更新相关测试为本地时区断言；`pnpm test`、`pnpm build` 通过。 （`src` 内已无 `Asia/Shanghai`；`timezone.test.ts` 按系统本地时区断言）

## 6. 真实环境验收与收尾

- [ ] 6.1 `pnpm build:app` 产出 release；启动后观察 `[heal]` 日期回填计数与 `[triage]` 轮次日志；用 `tmp/db_probe.py` 核对 `date_epoch IS NULL` 从 373 降为可解析上限值、`body_partial` 与 `message_ai_summaries` 行数增长。
- [ ] 6.2 真实账户 UI 验收：中栏卡片出现分级配色；打开未总结邮件显示等待态且无新 LLM job；总结到达后自动展示；清理工作区键盘删/留可用且保留后重要度 +1；侧栏 Trash 无徽标；时间为本地时区。
- [x] 6.3 更新 AGENTS.md（ai_triage 约定、partial 正文语义、事件名、时区规则）与 README 相关段；git commit。 （约定已落 `docs/ai-maintenance.md` 与 `implementation-reference.md`；AGENTS.md 精简后以按需查阅入口引用）
