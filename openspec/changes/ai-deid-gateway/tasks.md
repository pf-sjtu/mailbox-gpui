# Tasks: ai-deid-gateway

顺序：1 → 2 → 3（NPU 门禁决定模型）→ 4 ∥ 5（可并行）→ 6 → 7 → 8。第 3 组是硬门禁，未通过不得进入 6 的真实验收。

## 1. 脱敏库 `crates/deid`（无 mailbox 依赖）

- [x] 1.1 新建 `crates/deid` 加入 workspace，声明 `regex` / `serde` / `serde_json` / `tokenizers` / `ort`(features `qnn`,`load-dynamic`,无 `download-binaries`)；加脚本 `scripts/check_deid_isolation.ps1` 断言 `cargo tree -p mailbox-deid` 不含 `mailbox-*`，运行通过。
- [x] 1.2 实现 `types.rs`：`Entity { start, end, kind, text, score, detector }`、`Kind` 枚举（spec 列表）、字符偏移工具（byte↔char）；单测覆盖含 emoji/中文的偏移换算。
- [x] 1.3 实现规则层 `rules.rs`：手机/固话/邮箱/身份证(校验位)/银行卡(Luhn)/护照/USCC(校验位)/IPv4/IPv6/URL/微信QQ(关键词触发)/证券账户(关键词触发)；`EMAIL` 输出 `local_end`、`URL` 输出 `host_end`（覆盖端口、userinfo、IPv6 host、无路径、裸域名不命中）；表驱动单测：每类 ≥3 正例 + ≥2 校验失败/无关键词负例，EMAIL/URL 额外断言切分偏移。
- [x] 1.4 实现 `merge.rs`：规则优先、同类合并、`min_score`、`categories` 过滤、按 `start` 排序无重叠；单测覆盖重叠/嵌套/阈值/过滤 4 个场景。
- [x] 1.5 实现 `ner/chunk.rs`：按换行/句末切片、贪心装桶（128/256/512，含 32 token 重叠）、跨片段实体合并与偏移回映；单测：3000 字符样本中跨边界姓名返回单一 span。
- [x] 1.6 实现 `ner/session.rs`：`ort::init_from(dylib)`、注册 QNN EP（HTP backend）、三桶 session 加载、`tokenizer.json` 分词 + offsets、BIO 解码对齐到字符；提供 `self_test()` 返回每桶 EP 节点统计与回退节点名。用 CPU EP 假模型（tests/fixtures 微型 ONNX）做单测验证解码与对齐逻辑。
- [x] 1.7 `Detector` 门面：`detect(text, opts) -> Vec<Entity>`，规则+NER 合并，NER 缺失时 `degraded=true`；确定性单测（同输入两次结果相等）。

## 2. 服务二进制 `crates/deid-server`

- [x] 2.1 `axum` 服务：`GET /v1/health`、`POST /v1/detect`、Bearer 鉴权中间件、200_000 字符 413、仅回环绑定校验（非回环拒绝启动）；集成测试用 `reqwest` 打本地端口覆盖 200/401/413/非回环启动失败。
- [x] 2.2 TOML 配置（端口、`token_file`/`token_env`、`model_dir`、`ort_dylib_path`、`require_npu`、`min_score`）+ `--self-test` 子命令打印 EP 统计并以退出码反映门禁；`require_npu=true` 且有回退节点时启动失败并列出节点名。
- [x] 2.3 日志卫生：`tracing` 只记长度/耗时/类别计数/错误码；测试断言处理含 PII 请求后日志缓冲不含输入片段。
- [x] 2.4 `manifest.json` 哈希校验模型文件；篡改后启动失败测试。
- [x] 2.5 `scripts/fetch_ort_qnn.ps1`：下载指定版本 `Microsoft.ML.OnnxRuntime.QNN` NuGet，解包 win-arm64 `onnxruntime.dll` 与 `Qnn*.dll` 到 `target/ort-qnn/`；`scripts/start_deid.ps1`：从 Credential Manager 读 token 注入 env 后拉起服务。手工验证：两脚本在本机成功执行。

## 3. 模型准备与 NPU 门禁（`tools/deid-model/`，Python x64 工具链 + X Elite 实机）

- [x] 3.1 `export_fixed_shapes.py`：下载 OpenMed Chinese QwenMed 600M ONNX，固化 batch=1 × {128,256,512}，导出 `tokenizer.json` / `labels.json`；`onnx.checker` 通过，Python CPU 推理三桶输出形状正确。
- [x] 3.2 `quantize_qdq.py`：用 `onnxruntime-qnn` 量化 API 做 QDQ INT8，校准集为 `tools/deid-model/calib/*.txt`（自建 200 段中文邮件体裁样本，无真实用户邮件）；输出 `manifest.json` 含 sha256 与要求的 ORT 版本。
- [x] 3.3 `verify_npu.py`（X Elite 实机，`onnxruntime-qnn`）：打印每桶节点 EP 分派统计；**门禁：回退节点数 = 0**。
- [x] 3.4 门禁分叉：3.3 若 OpenMed 三桶全部 0 回退 → 采用；否则对 `uer/roberta-base-finetuned-cluener2020-chinese` 重跑 3.1–3.3（类别缩为 PERSON/ADDRESS/ORG/POSITION）。在 design.md「实现偏差」记录最终模型与统计。
- [x] 3.5 `deid-server --self-test` 在 X Elite 上对最终模型报告三桶 `npu_active=true`；`/v1/detect` 512 字符中文样本 100 次 p95 ≤150ms（`tools/deid-model/bench.py` 输出记录到 design.md）。
- [x] 3.6 质量抽检：`tools/deid-model/eval_samples.jsonl`（自建 100 条含姓名/地址/机构/手机/证件标注样本）跑 `/v1/detect`，PERSON/ADDRESS/ORG 实体级 recall ≥0.85、规则类 recall = 1.0；不达标则调 `min_score` 或回到 3.4 换模型。

## 4. mailbox core 与 storage

- [x] 4.1 `crates/core::deid`：`DeidConfig`（`AppConfig.deid`，`#[serde(default)]`）、`DeidClient { health, detect }`（回环强制直连、`protocol_version` major 校验）、错误码 `DEID_UNAVAILABLE` / `DEID_PROTOCOL_MISMATCH` / `DEID_DEGRADED_REJECTED` / `DEID_BASE_URL_NOT_LOOPBACK`；`CredentialKind::DeidToken`。单测：旧 settings.json 反序列化得默认值、非回环 URL 拒绝、协议不匹配映射。
- [x] 4.2 `crates/core::deid::placeholder`：`normalize(kind, text)`、`render(kind, ordinal, original, split)`（`[[KIND_n]]` / `[[EMAIL_n]]@domain` / `scheme://host/[[URL_n]]`）、`apply_spans(text, spans, resolver) -> (redacted, used_placeholders)`（防御性重叠校验 + 从后向前替换，char 偏移）、`restore(text, allowed, lookup)`（design D4a 正则，容忍大小写/空白/丢失域名或主机）；单测：跨邮件同实体同占位、邮箱大小写归一、发件人 `王五 <wangwu.hr@corp.example.com>` 渲染、URL 无路径/带端口渲染、幻觉占位符不还原、轻微改写还原、中文/emoji 偏移；属性测试：随机文本 + 随机非重叠 span 的替换→还原往返恒等。
- [x] 4.3 storage：`SCHEMA_VERSION` 37，新表 `deid_entities` / `message_deid`（design D5），API `deid_entity_upsert_batch`、`deid_entity_lookup(kind, ordinal)`、`message_deid_get(message_id, hash)`、`message_deid_put`；span BLOB（含 `split` 字段）编解码单测；迁移测试（35/36 库升级后表存在）；删除邮件级联删除档案测试。
- [x] 4.4 `storage_maintenance_run` 增加可选实体 GC（默认关闭，`AppConfig.storage.deid_entity_gc_days: Option<u32>`）；单测：无引用且过期实体被删、有引用保留。

## 5. mailbox app 网关与前端

- [x] 5.1 `crates/app/src/ai/deid.rs`：`DeidSession` / `DeidSubject` / `prepare_ai_text` / `restore_ai_output` / `llm_send` 薄封装（design D4），策略版本从 health 获取并在任务开始刷新一次；fail-closed 路径返回结构化错误。单测用本地假 HTTP 服务（`tokio` + `axum`/`hyper` test server）覆盖：命中缓存不发请求、未命中发请求并落档案、服务不可达→`DEID_UNAVAILABLE`、`npu_active=false` 且 `allow_degraded=false`→`DEID_DEGRADED_REJECTED`。
- [x] 5.2 `clippy.toml` `disallowed-methods` 禁止 `crates/app` 直调 `mailbox_core::send_llm_structured_json`（仅 `llm_send` `#[allow]`）；`cargo clippy -- -D warnings` 在故意加一处直调时失败、移除后通过。
- [x] 5.3 改造 `ai/jobs/exec.rs` 三个 `execute_*`（含 draft 的 `request.prompt` 走 `Adhoc`）、`ai/jobs/prompts.rs`（system prompt 追加占位符保留说明）；测试：假 LLM 端点捕获请求体，断言不含样本 PII 原文且结果已还原。
- [x] 5.4 改造 `ai/inbox/run.rs` + `batches.rs`：`PreparedMessage` 持有脱敏后组合文本，进度文案「脱敏 i/n」，`merge` 后统一 `restore`，缓存文件写还原后内容；测试同 5.3 方式覆盖分批+合并。
- [x] 5.5 改造 `unsubscribe/scan.rs::llm_enrich_unsubscribe_with_progress`：payload 经 `prepare_ai_text`（`rule_urls` 亦为 `scheme://host/[[URL_n]]` 形式），`service_name` 与 `unsubscribe_url` 还原；测试断言出站 payload 无 PII 且还原后的 `unsubscribe_url` 与原链接逐字相同。
- [x] 5.6 Tauri `deid_config_get/set/test`（`test` 用合成样本）、写入 `app_bridge_manifest`；`AiJobStatusDto` 新增可选 `deid` 字段；`crates/app` 测试覆盖 get 不回显 token、非回环拒绝保存。
- [x] 5.7 前端：`src/api/ai.ts` 新命令 + mock；`src/settings/ai.tsx` 脱敏区块与状态徽标；`AiSummaryPane` 与收件箱摘要头部「已脱敏 / 未脱敏」提示；zh/en i18n；`pnpm check && pnpm test` 通过，Vitest 覆盖设置区块保存/测试按钮与徽标渲染。

## 6. 真实环境验收（X Elite 实机，真实账户）

- [x] 6.1 启动 `deid-server`（crate `mailbox-deid-server`，二进制 `deid-server.exe`；3.4 最终模型），`deid_config_test` 显示可达 + `npu_active=true` + 模型版本。
- [x] 6.2 用 `scripts/run_native_diagnostics.py` 风格新增 `scripts/check_deid_outbound.py`：起本地假 OpenAI 兼容端点作为 `llm.base_url`，对真实账户中一封含姓名/手机号的邮件依次触发单封总结、会话总结、AI 草稿、收件箱摘要、退订扫描；断言 5 条路径出站请求体均不含原文实体、发件人地址呈 `[[EMAIL_n]]@<原域名>`、正文 URL 呈 `scheme://host/[[URL_n]]`、UI/返回结果已还原（含退订链接可点）、第二次触发无 `/v1/detect` 请求（缓存命中）。记录输出到 design.md「验收记录」。
- [x] 6.3 停掉脱敏服务再触发 AI 总结：任务失败 `DEID_UNAVAILABLE`，假 LLM 端点零请求；前端提示指向设置页。
- [x] 6.4 检查 `runtime-diagnostics.jsonl` 与服务日志无实体原文。

## 7. 文档

- [x] 7.1 `AGENTS.md` 增加脱敏网关约束（唯一入口、fail-closed、字典/档案表、禁直调 LLM 发送）；`README.md`/`docs/deid.md` 写服务部署（fetch_ort_qnn / start_deid / 模型目录 / 门禁）；行数约束遵守。
- [x] 7.2 `.env.example` 新增开发期变量（假 LLM 端点端口、deid 测试端口）后运行 `python scripts/env_update.py`。

## 8. 收尾

- [x] 8.1 `cargo fmt` + `cargo clippy -- -D warnings` + `cargo test` 全 workspace 通过；`scripts/check_deid_isolation.ps1` 通过。
- [x] 8.2 `pnpm build:app` 与 `cargo build -p mailbox-deid-server --release`（二进制 `deid-server.exe`）产出 `target/release/` 二进制；提交并在 design.md 追加「实现偏差」与「验收记录」。
- [x] 8.3 交付形态收敛为两个独立 exe：二进制改名通用 `deid-server.exe`；无 `--config` 按 `<exe>/models`+`<exe>/ort/` 自举、keyring 缺 token 自动生成写入共享 target（双击可用）；mailbox-app 在 `deid.enabled` 时自动托管拉起（`deid.server_path` → `<app_exe>/deid/deid-server.exe` → `<app_exe>/deid-server.exe`，60s 节流，配置写 `~/.config/mailbox/deid-managed.toml`）；`scripts/package_deid_runtime.ps1` 产出 `deid/` 目录。
- [x] 8.4 审计补漏：detect 响应 `degraded` 字段透传并参与 `reject_degraded`；`perf_warning` 由滑动窗口（最近 100 次 detect p95 >150ms）驱动置位/恢复。
