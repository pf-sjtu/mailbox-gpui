## ADDED Requirements

### Requirement: 外接 LLM 配置与校验
系统 SHALL 支持配置外部 LLM 服务（OpenAI 兼容接口），配置项包括 base URL、API key、模型名、最大 token、温度、超时与重试次数；可选配置本地回退服务（如 Ollama）。API key MUST 经安全存储（见 `security-privacy`，keyring target `mailbox/<scope>/llm_api_key`），不明文落库。保存前 MUST 校验配置完整性与连通性。【P2】

当前阶段 SHALL 在 core 提供 OpenAI 兼容 LLM 客户端基础件：从 `AppConfig.llm` 构造运行时 `LlmClientConfig`，配置 `base_url` / `model` / `timeout`，默认回退到本地 Ollama OpenAI-compatible endpoint `http://127.0.0.1:11434/v1` 与模型 `llama3.2`；构造 `/chat/completions` payload，运行期可传入 API key 作为 Bearer token，解析首个 assistant message content，并将未配置 key、HTTP、鉴权和响应格式错误映射到现有 `AppError`。API key 不进入 `AppConfig`、settings 或日志。真实设置 UI、keyring 写入、连通性校验、重试策略和隐私开关分别由 15.2/15.3/后续总结任务接入。

当前阶段 SHALL 提供 Tauri `llm_config_get` / `llm_config_set` / `llm_config_test` 命令与设置中心 AI 面板。`llm_config_get` MUST 只返回 `has_api_key`，不得回显 API key；`llm_config_set` MUST 将非敏感配置写入 `~/.config/mailbox/settings.json`，将 API key 写入 app-level keyring target `mailbox/00000000-0000-0000-0000-000000000000/llm_api_key`，并在启用 AI 或前端要求测试时先用最小 OpenAI-compatible chat completion 校验连通性，校验失败时不保存配置。`llm_config_test` MAY 使用前端临时输入的 API key 做一次无邮件正文的合成提示词测试，不持久化配置或凭据。15.2 的连通性校验不得发送邮件内容；正文外发授权仍由 15.3 隐私总开关负责。

#### Scenario: 配置自定义 LLM 网关
- **WHEN** 用户在设置中填入 OpenAI 兼容的 base URL、API key 与模型名并保存
- **THEN** 系统发起一次轻量连通性校验（如 models 列举或最小补全）
- **AND** 校验通过后保存配置，API key 写入安全存储，AI 功能变为可用

#### Scenario: 配置校验失败
- **WHEN** base URL 不可达、API key 无效或模型名不存在
- **THEN** 系统保存失败并提示具体原因（网络/鉴权/模型），不将 AI 标记为可用

#### Scenario: 未配置时禁用 AI
- **WHEN** 未配置任何 LLM 服务
- **THEN** AI 总结等入口显示为未启用状态，不发起请求

#### Scenario: 配置项非法
- **WHEN** 用户填入非法的最大 token（≤0）、温度（超出合理区间）或超时（≤0）
- **THEN** 系统校验失败并提示合理取值范围，不保存非法值

#### Scenario: 本地回退服务
- **WHEN** 主 LLM 服务不可用且已配置本地回退
- **THEN** 系统在用户允许的前提下尝试回退服务，并标识本次结果来自回退

### Requirement: AI 隐私开关与首次告知
系统 SHALL 提供 AI 隐私总开关（默认关闭），仅在用户显式开启后才允许将邮件正文发送至外部 LLM。首次启用时 MUST 明确告知数据将发往所配置的外部服务并要求确认。关闭开关时 MUST 立即停止后续外发。【P2】

当前阶段 SHALL 使用 `AppConfig.llm.enabled` 作为 AI 正文外发隐私总开关，并新增 `privacy_notice_acknowledged` 记录首次告知确认。Tauri `llm_config_set` 在持久化启用状态前 MUST 要求 `acknowledge_privacy_notice=true`，否则返回 `AI_PRIVACY_NOTICE_REQUIRED` 且不保存启用状态；前端 AI 设置面板在首次启用保存前 MUST 显示包含目标 LLM base URL 的外发告知确认。`llm_config_test` 只发送合成提示词，不代表用户已允许发送邮件正文。

#### Scenario: 默认不外发正文
- **WHEN** 用户未开启 AI 隐私开关
- **THEN** 系统不向任何外部 LLM 发送邮件正文，AI 入口提示需先开启

#### Scenario: 启用前告知
- **WHEN** 用户首次开启 AI 功能
- **THEN** 系统展示数据外发提示（含目标服务地址）并要求确认后方才生效

#### Scenario: 关闭后即时停发
- **WHEN** 用户关闭 AI 隐私开关
- **THEN** 系统不再发起新的外发请求，进行中的请求被取消

### Requirement: 单封邮件 AI 总结
系统 SHALL 支持对单封邮件生成 AI 总结（要点提炼）。过长正文 MUST 按 `MAILBOX_SUMMARIZE_MAX_INPUT_CHARS` 截断或分段处理。总结过程 MUST 异步非阻塞、展示加载态、可取消，并受 token/超时/重试约束。【P2】

当前阶段 SHALL 提供 Tauri `ai_summarize_message` / `ai_job_status` / `ai_cancel`。`ai_summarize_message` MUST 立即返回 `job_id` 并在后台执行，后台任务读取本地正文 blob，检查 `AppConfig.llm.enabled`，按 `summarize_max_input_chars` 截断输入，调用已配置 LLM 生成中文要点摘要；正文缺失、空正文、隐私开关关闭、鉴权或网络失败 MUST 进入 `failed` job 状态而不影响阅读窗格。`ai_cancel` SHALL 对 queued/running job 标记 `cancelled`；若底层 HTTP 已发出，完成回调 MUST 尊重取消状态，不得覆盖为成功。前端阅读窗格 SHALL 提供单封邮件 AI 总结按钮、加载态、取消按钮、失败信息与截断提示。

#### Scenario: 总结单封邮件
- **WHEN** 用户在一封邮件上点击"AI 总结"
- **THEN** 系统异步调用 LLM 返回要点，期间显示加载态，完成后在邮件旁展示要点摘要

#### Scenario: 超长正文截断
- **WHEN** 邮件正文长度超过 `MAILBOX_SUMMARIZE_MAX_INPUT_CHARS`
- **THEN** 系统按阈值截断或分段处理，并提示用户内容已截断/分段

#### Scenario: 取消进行中的总结
- **WHEN** 用户在总结返回前点击取消
- **THEN** 系统中止该请求，界面恢复且不展示部分结果

#### Scenario: 超时与重试
- **WHEN** LLM 请求超过配置超时
- **THEN** 系统按配置重试次数内重试，仍失败则报告超时失败

#### Scenario: LLM 调用失败降级
- **WHEN** LLM 请求返回错误（鉴权/限流/服务端错误）
- **THEN** 系统提示总结失败与原因，不影响邮件正常阅读

#### Scenario: 空内容拒绝
- **WHEN** 邮件正文为空或仅含被拦截的远程资源
- **THEN** 系统提示无可总结内容，不发起请求

### Requirement: 会话线程 AI 总结
系统 SHALL 支持对整条会话线程（多封往来邮件）生成 AI 总结，提炼讨论脉络、结论与待办。聚合输入 MUST 按时间顺序拼接并受同一输入上限约束，超限时分段处理或择要保留。【P2】

当前阶段 SHALL 提供 Tauri `ai_summarize_thread`，复用 `ai_job_status` / `ai_cancel`。后台任务 MUST 使用 storage `list_thread_messages` 按时间正序读取线程内邮件，聚合可读正文，跳过正文未下载、空正文或 blob 读取失败的邮件，并在结果中提示跳过数量；聚合输入 MUST 继续受 `summarize_max_input_chars` 约束并标记 `truncated`。当前前端仍未绑定真实 thread 数据，线程总结入口由后续真实会话视图数据接线时展示。

#### Scenario: 总结整条会话
- **WHEN** 用户对一条包含多封往来的会话点击"总结会话"
- **THEN** 系统将会话邮件按时间顺序聚合后调用 LLM，返回脉络、结论与行动项摘要

#### Scenario: 超长会话分段
- **WHEN** 会话聚合后超过输入上限
- **THEN** 系统分段总结再合并，或保留最近/关键部分并提示用户已做取舍

#### Scenario: 部分邮件不可读
- **WHEN** 会话中含尚未下载正文或加密无法解密的邮件
- **THEN** 系统仅基于可读邮件总结并提示存在被跳过的邮件

### Requirement: 流式输出（可选）
系统 MAY 支持 LLM 流式输出，逐步渲染生成中的总结/草稿文本。流式过程 MUST 同样可取消，取消或失败时清理已渲染的部分结果或明确标记其不完整。【P2】

#### Scenario: 流式渲染总结
- **WHEN** 配置启用流式且发起总结
- **THEN** 界面随 token 到达逐步渲染文本，完成时标记结束

#### Scenario: 流式中途取消
- **WHEN** 用户在流式过程中点击取消
- **THEN** 系统中止流并清理或明确标记未完成的部分文本，不将其当作最终结果

#### Scenario: 流式连接中断
- **WHEN** 流式传输中途连接断开
- **THEN** 系统报告中断，已渲染部分标记为不完整，提供重试入口

### Requirement: AI 智能撰写辅助
系统 SHALL 为撰写/回复提供 AI 辅助（根据要点生成草稿、润色、扩写、改写语气）。生成内容 MUST 由用户确认后才进入正文，MUST NOT 自动发送。生成同样受 token/超时/取消约束。【P2】

当前阶段 SHALL 提供 Tauri `ai_draft_reply`，复用 `ai_job_status` / `ai_cancel`。命令输入 MUST 包含用户要点，可选原邮件 `message_id` 与语气；后台任务 MUST 检查 AI 隐私总开关，若提供原邮件则读取本地正文 blob 并受 `summarize_max_input_chars` 约束。生成结果只作为 job `result` 返回给前端预览，MUST NOT 写入草稿、正文、outbox 或触发发送。真实撰写器接受/丢弃 UI 由后续 compose 数据绑定时接入。

#### Scenario: AI 生成回复草稿
- **WHEN** 用户在回复时点击"AI 起草"并输入要点
- **THEN** 系统生成回复草稿供用户编辑确认，不自动发送

#### Scenario: 生成内容需确认入正文
- **WHEN** AI 返回草稿/润色结果
- **THEN** 内容以可预览/可接受/可丢弃的形式呈现，用户接受后才写入正文，不覆盖未保存的已有内容

#### Scenario: 生成失败不损坏草稿
- **WHEN** AI 撰写请求失败或被取消
- **THEN** 用户当前已编辑的草稿内容保持不变，仅提示生成失败

### Requirement: AI 调用审计
系统 SHALL 记录 AI 调用审计：时间、功能类型（单封/会话/撰写）、目标服务、模型、是否成功、是否截断；审计记录 MUST NOT 含邮件正文与 API key 明文。用户可查看与清除审计记录。【P2】

#### Scenario: 记录一次调用
- **WHEN** 系统完成一次 AI 调用（成功或失败）
- **THEN** 写入一条审计记录，含元数据但不含正文与凭据

#### Scenario: 查看与清除审计
- **WHEN** 用户在设置中查看 AI 审计并点击清除
- **THEN** 系统展示历史记录列表，清除后记录被删除

#### Scenario: 审计不泄露敏感内容
- **WHEN** 审计记录被导出或展示
- **THEN** 其中不含邮件正文片段、API key 或其他凭据
