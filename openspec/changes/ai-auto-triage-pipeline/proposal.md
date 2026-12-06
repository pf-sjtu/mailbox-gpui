# ai-auto-triage-pipeline

## Why

当前单封 AI 总结只能在阅读器手动点「AI」触发，结果只存内存，且正文只在打开邮件时才按需全量下载（含附件）。用户期望的是「收信完成 → 自动下载文本正文 → 自动 AI 总结 + 重要度评分」的流水线：打开邮件即看到总结，中栏按重要度配色，并能用键盘快速清理低分（广告/垃圾）邮件。

同时存量库存在数据缺陷（已核实 2026-09-13，真实库 20817 封）：373 封 `messages.date_epoch IS NULL`（全部已有正文 blob，可从 `Date:` 头回填）；前端 4 处硬编码 `Asia/Shanghai` 时区，不随用户系统时区。侧栏 Trash 文件夹仍显示未读徽标。

## What Changes

- **正文自动下载（仅文本部分）**：同步完成后，对流水线范围内（默认各账户 Inbox 最近 30 天）尚无正文的 IMAP 邮件，后台按账户并行、同账户复用一条会话批量拉取。有附件/超阈值的邮件只取 `BODYSTRUCTURE` 中的 text 叶子并合成 RFC822（标记 `body_partial=1`），不拉附件与图片；阅读器打开 partial 邮件时视为未缓存，重新全量下载。
- **AI 总结自动化 + 重要度**：正文就绪后按可配置并行度自动调用 LLM；`submit_message_summary` tool 增加 `importance`（0~5 整数，0=100% 广告/垃圾，5=紧急关键）。结果持久化到新表 `message_ai_summaries`（含用户调整量 `importance_adjust` 与 `reviewed` 标记）。手动「AI」按钮走同一函数并同样落库。**打开邮件本身不触发任何 AI 请求**：阅读器只展示已缓存结果，未生成时显示「等待自动总结」状态（范围外邮件仍可手动触发）。
- **重要度展示**：列表 DTO 增加 `importance`（有效值 = clamp(LLM 值 + 调整量, 0, 5)），中栏卡片按分值分级配色（5/4 重点色深/浅，3 中性，2/1 弱化，0 灰化），可在设置关闭。
- **低分邮件键盘清理**：新工作区视图逐封展示候选（有效重要度 ≤ 阈值，默认 0，且未被用户「保留」过）；键盘 `←`/`Delete` 移入废纸篓（复用 `message_batch delete` 语义），`→`/`Space` 保留并 `importance_adjust += keep_bonus`（默认 +1）且标记 `reviewed`；支持撤销最近一次、跳过、全部删除剩余（需确认）。
- **设置可配置**：新增 `AppConfig.ai_triage`（自动下载/自动总结开关、范围天数、正文并行度、LLM 并行度、清理阈值、保留加分、卡片配色开关、Trash/Junk 未读徽标开关），设置→AI 面板增加分区，并显示流水线状态（待下载/待总结/失败数）与「立即运行」。
- **日期修复与本地时区**：启动 heal 从正文 blob 的 `Date:` 头回填 `date_epoch IS NULL`；正文自动下载路径同样回填。前端所有邮件时间展示改用系统本地时区（去掉硬编码 `Asia/Shanghai`）。
- **Trash 未读徽标默认隐藏**：侧栏对 `special_use=trash` 与现有 `junk` 一致，默认不显示未读数，可由设置打开。

非目标：不为 Exchange/JMAP/POP3/TempEmail 做自动正文预取（仅 IMAP）；不做服务端 keyword 同步重要度；不做多邮件批量 LLM 打分（单封一次调用，成本可通过范围天数/开关控制）。

## Capabilities

### New Capabilities
- `ai-triage`: 收信后自动正文预取（仅文本）、自动 AI 总结与 0~5 重要度评分持久化、阅读器/列表消费缓存结果、低分邮件键盘清理与保留加分、流水线配置与状态。
- `mail-list-display`: 邮件时间按系统本地时区展示、存量缺失日期回填、Trash/Junk 未读徽标默认隐藏。

### Modified Capabilities
（`openspec/specs/` 目前为空，历史能力仅存在于 `bootstrap-multi-mailbox-client` 变更内，无法以 delta 修改；与 `ai-assistant` 中「单封邮件 AI 总结」的关系在 `ai-triage` 规范中以 ADDED 形式覆盖：手动总结路径保留，但改为与流水线共享持久化。）

## Impact

- **core**：`AppConfig.ai_triage`（新 `AiTriageConfig`，serde 默认兼容旧 settings.json）；`llm/tools.rs` 单封总结 schema 增 `importance` 与解析函数。
- **storage**：`SCHEMA_VERSION` bump；新表 `message_ai_summaries`；`messages.body_partial` 列；新 store 模块 `ai_summaries.rs`（候选查询、批量重要度、调整、清理候选、缺日期查询）。
- **backends/imap**：新增批量仅文本拉取 `fetch_message_text_bodies`（一次登录处理多 UID，BODYSTRUCTURE→text 叶子合成）；`ImapBackendSource` trait 新增方法（测试 fake 同步）。
- **sync**：`ImapMailboxBackend::fetch_text_bodies` 按文件夹分组映射 UID。
- **app**：新模块 `ai/triage/`（wake + 循环 + 正文阶段 + 总结阶段）；`runtime/jobs_run.rs` 同步成功后唤醒；新命令 `ai_triage_config_get/set`、`ai_triage_status`、`ai_triage_run_now`、`ai_message_summary_get`、`ai_cleanup_candidates`、`ai_message_keep`；事件 `ai://message_summary`；列表命令批量附加 `importance`；`load_body_inner` 识别 partial；`heal_missing_dates` 启动钩子；`app_bridge_manifest` 登记。
- **前端**：`types.ts`/`api/ai.ts`（含 mock）；`MessageList.row` 配色；`MessageReader` 缓存总结/等待态；新 `AiCleanupWorkspace`（键盘）；`settings/ai.tsx` 新分区；`Sidebar.block` 徽标；`MessageList.helpers`/`MessageReader.helpers`/`SyncStatusBar`/`settings/shared` 时区；i18n 字典（zh/en）。
- **成本/风险**：每封一次 LLM 调用；默认范围 30 天 Inbox 控制成本，可在设置调小；正文预取增加 IMAP 流量但只取文本。
- **运维**：release 重建（`pnpm build:app`）与真实账户验收；AGENTS.md 更新约定。
