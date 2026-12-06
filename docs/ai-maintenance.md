# AI、脱敏与分诊维护

常驻边界见 [项目 AGENTS.md](../AGENTS.md)。服务配置与部署见 [脱敏服务说明](deid.md)，API 见 [LLM 接口](api/llm.md)。

## 外发与结构化输出

- 携带邮件或用户提示内容的普通 LLM 调用必须经 app 的 `llm_send` 或 `llm_send_guarded`，并持有 `DeidSession`。Jev 经 `llm_send_jev`。`clippy.toml` 的 `disallowed-methods` 防止 app 直调 core 外发函数。
- `AppConfig.llm.enabled` 是普通 AI 外发隐私开关。普通模型取得共享 HTTP 名额后，在每次派发前检查应用锁和任务代次。快速解锁后旧任务仍失效。自动总结暂停保留已有结果、尝试次数、错误和时间戳。
- 启用脱敏时，主题、发件人、正文、用户提示词和 URL 先经本机回环服务替换为 `[[KIND_n]]`。服务不可达、降级不允许或协议不兼容时停止任务。还原只覆盖本次使用的占位符，字典和邮件档案用 `deid_entities`、`message_deid`。API 密钥和 `CredentialKind::DeidToken` 走 keyring。
- 结构化路径复用 core `send_llm_structured_json` 的封装逻辑。顺序为 function tool-use、JSON object 响应格式、从正文提取并校验 JSON。设置页连通性探测使用合成提示，并与普通请求共用发送门和锁检查。`llm_config_*` 只在应用配置保存非敏感字段，UI 只收到 `has_api_key`。

## 本机脱敏托管

- app 启用脱敏时按需启动 `mailbox-deid-server`。先处理显式 `deid.server_path`，再尝试单文件内置运行时，最后兼容 exe 旁的 `deid/deid-server.exe` 或 `deid-server.exe`。独立运行可从 exe 旁的 `models/`、`ort/` 自举，keyring 中缺 token 时由现有流程生成。
- `scripts/package_deid_runtime.ps1` 准备运行时目录。`require_npu` 取反 `allow_degraded`，缺模型时核对运行时完整性和 NPU 状态。就绪检查区分 `DEID_WARMING_UP` 和 `DEID_UNAVAILABLE`。
- 托管用 child 句柄检查早退，配合 `deid-server.pid` 认领可证明属于 Mailbox 的孤儿。外部进程占端口时返回 `DEID_PORT_OCCUPIED`。按 `base_url` 的就绪断路器冷却 60 秒，设置和连通测试可以复位。spawn 退避由 60 秒延长至 10 分钟。
- detect 中途可恢复一次。遇 401 重读 keyring token 并恢复托管，超过 15 万字符按空白边界分片。日志超过 2 MB 时轮转为 `deid-server.prev.log`。
- NER 默认只加载 128 桶，TOML 的 `buckets` 可覆盖。建会话只用 `ner::chunk::resolve_buckets` 去重后的真实桶。 `normalize_buckets` 的补齐结果仅供 `ChunkConfig`。新增实际桶会增加模型常驻内存。模型数据、短文本和长文本评测见 [脱敏模型维护](../tools/deid-model/README.md)。

### 端口和故障定位

端口来源是 `settings.json` 中的 `deid.base_url`。 `deid-managed.toml` 由应用生成，修改地址使用设置并由托管流程应用。查不通时核对三个证据：

- 端口监听者是否为 Mailbox 托管的 `deid-server.exe`。可查看进程父子关系和端口监听。
- `GET /v1/health` 的 `npu_active`、`degraded`、`perf_warning`。这是免鉴权健康接口。
- 资料目录中的 `deid-server.log` 及轮转文件。实际 detect 的长度、耗时和类别计数从日志检查。敏感 token 留在系统凭据库。

## 总结、撰写与自动分诊

- 单封和会话总结分别使用 `submit_message_summary`、`submit_thread_summary`。输入受隐私门和字符上限约束，`ai_cancel` 协作取消。会话可跳过无正文邮件并提示数量。
- `ai_draft_reply` 只提供预览，后续保存和发送由撰写工作区处理。
- 收件箱总结从 Inbox 与 Junk 取本地近 7 天未读和最近 24 小时所有邮件的并集。命令为 `ai_inbox_summary_start` 与 `ai_inbox_summary_cached`，按并行分批和合并执行。复用成功批次时保持原请求和隐私上下文一致。
- `TRIAGE_WAKE` 唤醒自动分诊，启动等待 30 秒，10 分钟兜底。范围为近 `scope_days` 天的 Active IMAP Inbox。先准备轻正文再跑模型。 `text_fetch` 用 BODYSTRUCTURE 及 text 叶子控量，按已支持的小邮件和缺 section 路径回退。Exchange 和临时邮箱继续按各自入口提供按需正文和手动 AI。
- 总结存在 `message_ai_summaries`，通过 `ai://message_summary` 推送。正文阶段和模型阶段分别计数，正文错误加 `BODY:`，上限 `TRIAGE_MAX_ATTEMPTS=3`，冷却 1 小时。打开阅读器只读取缓存摘要。
- 重要度为 0–5，通过 `data-importance` 和语义色展示。 `ai_message_keep`、`ai_message_unkeep` 记录保留选择。清理按有依据的候选执行并走移动至 Trash 的常规路径。
- 配置在 `AppConfig.ai_triage`（范围天数、正文与模型并行度、清理阈值、保留加分、卡片配色、Trash 徽标），经 `ai_triage_config_set` 写入并只更新该路径。临时邮箱与全局管理邮箱不进入自动流水线，仍按需手动。
- `messages.body_partial=1` 表示只缓存了文本部分；阅读器遇到 partial 视为未缓存并全量重取，覆盖后清除标记，附件列表随之恢复。日期缺失由 `heal_missing_dates` 从正文 `Date:` 头回填，裸 HTML 无日期时保持为空。
- 事件名为 `ai://message_summary` 与分诊轮次日志 `[triage]`；前端只用这两个既有入口，不新增轮询。邮件时间一律按系统本地时区展示，禁止硬编码时区。

## Jev 先验评分

- `grade_source` 区分 `jev_envelope`、`jev_body`、`llm`，历史 NULL 且已有评分视为 LLM。无结果时可评分信封，正文就位后可升级信封评分。正式 LLM 评分不得被 Jev 覆盖。 `ews-item:` 占位不算正文就位。
- `upsert_message_jev_grade` 负责写入守卫，`list_jev_grade_candidates` 选择候选。Jev 不占自动总结的 `attempts`、`last_error` 和重试预算，仍可进 `list_ai_summary_candidates`。没有文字总结的 Jev 条目不参与清理候选。
- Jev 配置、默认模型和协议以 `AppConfig.jev` 为准。默认禁用。密钥用 `CredentialKind::JevApiKey`。发送经脱敏会话和 Jev 入口。
- 批量判定的每题 instructions 要点名自己的 state 键。 `score` 按量规位置解释，优先以 `probabilities` 和 `legend` 索引求期望。明确的网关限流走全局退避，单封失败使用内存冷却。
