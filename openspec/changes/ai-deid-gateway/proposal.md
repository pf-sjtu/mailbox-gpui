# ai-deid-gateway

## Why

当前 5 条 AI 外发路径（单封总结、会话总结、AI 草稿、收件箱摘要分批+合并、退订 LLM 增强）都把邮件主题、发件人地址与正文明文直接拼进 `LlmChatRequest` 发往外部 LLM（`crates/app/src/ai/**`、`crates/app/src/unsubscribe/scan.rs`）。唯一防线是 `AppConfig.llm.enabled` 隐私总开关与首次告知——只能"全发或不发"，无法在允许使用 AI 的同时保护姓名、手机号、身份证、银行卡、地址、账号等敏感要素。

需要一个**与 mailbox 解耦、可被其他本地应用复用**的本地脱敏服务（规则 + 本地 NER，运行在 Snapdragon X Elite NPU 上），以及 mailbox 侧的统一外发网关：任何邮件文本进入 LLM 之前必须先脱敏，AI 结果展示前自动还原；脱敏要素以小体积存档在邮件旁，命中缓存时无需再次调用服务。

## What Changes

- **新增独立脱敏服务 `mailbox-deid`（Rust，arm64-windows 优先）**：workspace 内新增 `crates/deid`（纯检测库，不依赖 mailbox 任何 crate）与 `crates/deid-server`（独立 HTTP 二进制，监听 `127.0.0.1`，Bearer token 鉴权）。两层检测：Stage 0 规则 + 校验器（手机/座机/邮箱/身份证/银行卡/护照/统一社会信用代码/IP/URL/微信QQ号/证券账户等），Stage 1 中文 token-classification NER（PERSON/ADDRESS/ORG/POSITION 等）经 ONNX Runtime QNN EP 跑 Hexagon NPU，固定 128/256/512 bucket。服务**只做检测、无状态**，返回字符级 span，不存储任何映射。
- **新增 mailbox 侧 AI 外发网关**：`crates/core::deid` 提供 `DeidClient`、占位替换与还原原语；`crates/app::ai::deid` 提供唯一外发准备入口 `prepare_ai_text` / `restore_ai_output`，5 条 LLM 调用路径 MUST 全部改经该入口；用户在 AI 草稿中输入的提示词同样脱敏。
- **可逆映射存 mailbox SQLite**（用户倾向）：全局实体字典 `deid_entities`（kind + 归一化值 → 稳定占位符编号，跨邮件/跨账户同一实体同一占位符）+ 每封邮件的紧凑 span 档案 `message_deid`（`message_id` + 输入哈希 + 策略版本 → span 列表）。命中且策略版本兼容时本地直接替换，不调服务；删除邮件级联删除档案。
- **fail-closed**：脱敏启用而服务不可达/超时/协议不兼容时返回结构化错误 `DEID_UNAVAILABLE`，不得外发；不提供绕过。
- **语义保留式占位符**：占位符统一为 `[[KIND_n]]`（不用尖括号，避免被 LLM 当 HTML 剔除）；邮箱只隐去本地部分、保留域名（`[[EMAIL_3]]@example.com`）；URL 保留 scheme + host、隐去路径/查询/片段（`https://example.com/[[URL_2]]`）；发件人显示名按 PERSON 处理。同一封邮件多处实体按非重叠 span 从后向前一次性替换，同实体同编号，保证多处替换互不干扰、上下文可读。
- **自动还原**：AI 输出中出现本次任务实际使用过的占位符时还原为原文（容忍大小写/内部空白等轻微改写）；未出现在本次输入中的占位符原样保留（防 LLM 幻觉泄露无关实体）。退订增强返回的 `unsubscribe_url` 同样还原。
- **设置耦合**：`AppConfig.deid { enabled, base_url, timeout_secs, categories, min_score }`，token 入 keyring `CredentialKind::DeidToken`；新增 Tauri `deid_config_get/set/test`、AI 设置面板脱敏区块与状态徽标（服务可达 / 模型版本 / NPU 是否生效）。
- **离线模型准备流水线**（Python，仅开发期一次性）：`tools/deid-model/` 导出固定 shape ONNX → QDQ INT8 量化 → 在 X Elite 实机验证 QNN 100% offload；产物与哈希清单随服务发布。

不含：云端 LLM 提供商的服务端脱敏、附件/图片 OCR 脱敏、非 AI 路径（搜索索引、通知）脱敏、服务自动拉起（MVP 由脚本/用户启动）。

## Capabilities

### New Capabilities
- `deid-service`: 独立本地脱敏检测服务——HTTP 契约（`/v1/health`、`/v1/detect`）、鉴权、规则层与 NER 层检测要求、NPU 执行与验证门禁、固定 shape 分桶与长文本切分、性能/确定性约束。
- `ai-deid-gateway`: mailbox 侧 AI 外发网关——所有 LLM 调用路径必须经过脱敏、实体字典与邮件级 span 档案、缓存复用规则、fail-closed、AI 输出自动还原、设置与状态展示、凭据与数据卫生。

### Modified Capabilities
（无：`openspec/specs/` 尚无已归档主规格；`ai-assistant` 的"AI 隐私开关"要求在 `ai-deid-gateway` 中以叠加约束表达，不改写既有 delta。）

## Impact

- 新 crate：`crates/deid`（依赖 `ort`(qnn + load-dynamic)、`tokenizers`、`regex`、`serde`）、`crates/deid-server`（`axum`/`tokio`）。运行期依赖 `Microsoft.ML.OnnxRuntime.QNN` win-arm64 的 `onnxruntime.dll` + `QnnHtp*.dll`，由 `ORT_DYLIB_PATH` 或服务同目录解析。
- `crates/core`：新增 `deid` 模块、`AppConfig.deid`、`CredentialKind::DeidToken`、`AppError` 码 `DEID_UNAVAILABLE` / `DEID_PROTOCOL_MISMATCH`。
- `crates/storage`：`SCHEMA_VERSION` 36→37，新表 `deid_entities`、`message_deid`；`message_delete`/purge 路径依赖 `ON DELETE CASCADE`。
- `crates/app`：`ai/jobs/exec.rs`、`ai/jobs/prompts.rs`、`ai/inbox/run.rs`、`ai/inbox/batches.rs`、`unsubscribe/scan.rs` 全部改经网关；新 Tauri 命令进 `app_bridge_manifest`；`ACCOUNT_CREDENTIAL_KINDS` 不受影响（token 为 app-level nil UUID target）。
- 前端：`src/settings/ai.tsx` 脱敏区块、`src/api/ai.ts` 新命令、i18n 中英文案；AI 结果面板不变（还原在后端完成）。
- 构建/收尾：`pnpm build:app` 之外新增 `cargo build -p mailbox-deid-server --release（产出 deid-server.exe）`；真实验收必须在 X Elite 实机上用真实邮件跑通并核对 LLM 出站请求体无原文 PII。
