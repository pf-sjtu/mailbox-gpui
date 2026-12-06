# Design: ai-deid-gateway

## Context

见 proposal.md。现状：5 条 LLM 调用路径各自拼 prompt 直接调 `send_llm_structured_json`，没有统一的"出站文本"抽象；正文由 `load_ai_message_plain` / `strip_html_to_plain` 转纯文本后截断。存储侧 `SCHEMA_VERSION=36`，`messages` 主键 `id TEXT`，子表统一 `ON DELETE CASCADE`。core 已有 `reqwest` 与 `CredentialKind` / nil-UUID app-level target 惯例（LLM API key）。目标硬件 Snapdragon X Elite / Windows ARM64，QNN HTP 不接受动态 shape。

## Goals / Non-Goals

**Goals:**
- 服务与 mailbox 只通过 HTTP JSON 契约耦合，服务无 mailbox 依赖、无状态。
- mailbox 只有一个出站文本入口，任何遗漏的调用点在代码审查与测试中可被机械发现。
- 映射存 mailbox 侧，小体积、可逆、可复用、可级联删除。
- NPU 是 MVP 硬要求，且有可量化的 offload 验证门禁与失败即拒绝启动。

**Non-Goals:**
- 服务进程的自动拉起/守护（MVP 由 `scripts/start_deid.ps1` 或用户启动；后续可加 sidecar 自启）。
- `/v1/redact` 便捷端点、多语言模型、附件/OCR。
- 对非 AI 路径（搜索索引、通知、规则）脱敏。

## Decisions

### D1. 服务用 Rust，不用 Python
- 选：`crates/deid`（lib）+ `crates/deid-server`（bin，`axum`）。推理经 `ort` 2.x（features `qnn`, `load-dynamic`），运行时加载 `Microsoft.ML.OnnxRuntime.QNN` NuGet win-arm64 内的 `onnxruntime.dll`（自带 `QnnHtp.dll` 等），路径来自配置或 `ORT_DYLIB_PATH`。分词用 `tokenizers` crate 加载模型的 `tokenizer.json`，`return_offsets` 得到字符对齐。
- 弃：Python + Presidio + onnxruntime-qnn。原因：用户要求 arm64 高性能常驻服务；Python arm64 轮子链（numpy/tokenizers/onnxruntime-qnn 限 3.11）脆弱，冷启动与内存都差；Presidio 规则本身在 Rust 里用 `regex` + 校验器几十行可覆盖。Python 只保留在**离线模型准备**（导出/量化必须 x64 Python 工具链）。
- 保留在同一 cargo workspace：共享 lint/fmt/CI，但 `crates/deid*` 的 `Cargo.toml` 禁止依赖 `mailbox-*`（tasks 中加检查）。

### D2. 服务只检测、无状态；替换与映射在 mailbox
- 服务返回 span，不返回替换文本、不存映射。理由：让其他应用自己决定占位策略与存储；服务零持久化，安全面最小；mailbox 需要跨邮件稳定占位符，这天然是调用方状态。
- 字符偏移用 Unicode 标量而非 UTF-8 字节：对非 Rust 调用方友好；Rust 侧用 `char_indices` 一次映射。
- `EMAIL`/`URL` span 附带 `local_end`/`host_end`：结构切分点由规则层在匹配时零成本得到，比让每个调用方各自解析邮箱/URL 更可靠（URL 含 userinfo、IPv6 host、端口等边角）。

### D3. 模型选型与门禁（有序候选，不押单一模型）
1. 首选 **OpenMed-PII-Chinese-QwenMed-XLarge-600M INT8 ONNX**（已有 ONNX/offset 输出，54 类）→ 固化 1×128/256/512 三桶 → `onnxruntime-qnn` QDQ 量化 → 实机 QNN 编译。风险：Qwen3 改双向 classifier 的图能否 100% 落 HTP 未验证。
2. 若 1 有 CPU 回退节点且无法通过算子替换消除，切 **`uer/roberta-base-finetuned-cluener2020-chinese`（BERT-base，~100M）**——Qualcomm AI Hub 已验证 BERT-base 在 X Elite HTP 跑通（384 token ≈10ms），类别缩到 PERSON/ADDRESS/ORG/POSITION，其他全靠规则层。
3. AIguard 0.6B 作为 accuracy 上限的后续替换候选，不进 MVP（无官方 ONNX）。
- 门禁：`deid-server --self-test` 打印每桶 QNN EP 节点占比与回退节点名；**回退节点数 = 0 才算 `npu_active=true`**；`require_npu=true` 默认拒绝启动。任务 3.x 明确以门禁结果决定走 1 还是 2，不允许"CPU 也能跑就先上"。
- 分桶策略：文本按 `\n` / 句末标点切片，贪心填充到 ≤ 桶长−2（CLS/SEP），相邻片段 32 token 重叠；片段 ≤128 用小桶以省延迟。

### D4. mailbox 侧网关抽象（`crates/app/src/ai/deid.rs`）
```rust
pub(crate) struct DeidSession { allowed: HashSet<String> /* 本次用过的占位符 */, enabled: bool, stats }
pub(crate) enum DeidSubject { Message { message_id: Uuid }, Adhoc }   // Adhoc = 用户提示词
pub(crate) async fn prepare_ai_text(sess: &mut DeidSession, subject: DeidSubject, text: &str) -> Result<String, String>
pub(crate) fn restore_ai_output(sess: &DeidSession, text: &str) -> String
```
- `prepare_ai_text` 流程：`enabled=false` → 原文透传并标记 `sess.enabled=false`；否则 `hash = blake3/sha256(text)` → 查 `message_deid(message_id, hash)` 且 `policy_version` 兼容 → 命中则读 span → 否则 `DeidClient::detect` → 对每个 span `(kind, normalize(text))` 在 `deid_entities` upsert 取编号 → 写档案 → 用 span 从后往前替换成占位符 → 把用到的占位符加入 `sess.allowed`。

#### D4a. 占位符格式与部分保留（`crates/core::deid::placeholder`）
- 格式 `[[KIND_n]]`。弃 `<KIND_n>`：现有 system prompt 写着"禁止 HTML"，尖括号极易被模型剔除或转义；`[[...]]` 在 Markdown 中无语义，分词友好。
- 渲染规则（`render(kind, ordinal, original, extra) -> String`）：
  - `EMAIL`：`[[EMAIL_n]]@{domain}`，`domain` 取原文 `@` 后部分并小写；服务返回的 `local_end` 直接给出切分点，不在 mailbox 侧重新解析。
  - `URL`：`{scheme}://{host[:port]}/[[URL_n]]`，切分点用服务 `host_end`；原 URL 无路径也输出此形式，保证格式唯一、还原无歧义。
  - 其他 kind：`[[KIND_n]]`。
  - 发件人：组合文本中 `from_display_name` 与 `from_address` 分别作为普通文本参与检测，显示名由 NER 判 PERSON、地址由规则判 EMAIL；不做特殊分支。
- 替换算法：span 已由服务保证非重叠且按 `start` 升序；mailbox 侧再做一次防御性校验（重叠→取前者、丢后者并计数）；按 `start` 降序逐个 `replace_range`，仅触及 span 内字符，往返恒等由属性测试（随机文本 + 随机非重叠 span）覆盖。
- 还原（`restore`）：单一正则 `(?i)(?:(?P<scheme>[a-z][a-z0-9+.-]*://[^/\s]+)/)?\[\[\s*(?P<kind>[A-Z_]+)_(?P<n>\d+)\s*\]\](?P<domain>@[a-z0-9.-]+)?`；匹配后 `(KIND, n)` 归一大写，不在 `sess.allowed` 则原样保留；在集合内则整段匹配（含 scheme/host 或 @domain 前后缀）替换为 `original`。域名/主机丢失时仅凭 `[[EMAIL_n]]`/`[[URL_n]]` 仍可还原（前后缀为可选组）。
- 归一化键：`EMAIL` 全小写；`PHONE` 去 `-`、空格、`+86`；`URL` 去尾部 `/`；其余原文。
- 被脱敏的"文本"是**每封邮件即将进入 prompt 的组合文本**（主题 + 发件人显示名/地址 + 截断后正文，以固定分隔符拼接），而不是各字段分别调用：一次请求、span 偏移单一坐标系、哈希稳定。各调用点先按现有逻辑生成该组合文本，再整体经 `prepare_ai_text`。thread/inbox 摘要按邮件逐个 prepare 再拼 batch，`merge_batch_summaries` 的输入已是占位文本无需再 prepare，但 `restore` 在最终合并后统一做一次。
- 改造点（全部改为只从 `DeidSession` 拿出站文本）：`exec.rs` 三个 `execute_*`、`inbox/run.rs` 的 `PreparedMessage.plain`+envelope 字段、`batches.rs` `format_message_block` 使用的 envelope 字段、`unsubscribe/scan.rs::llm_enrich_unsubscribe_with_progress` 的 `payload`。draft reply 的 `request.prompt` 走 `DeidSubject::Adhoc`（不落档案，只进字典）。
- 防遗漏：`send_llm_structured_json` 在 core 保持不变，但在 `crates/app` 增加一个薄封装 `ai::llm_send(sess, request, tool)`，只接受 `&DeidSession`，并用 `#[deny(clippy::disallowed_methods)]` + `clippy.toml` 把 `mailbox_core::send_llm_structured_json` 列为 `crates/app` 内禁用直调（仅封装函数 `#[allow]`）。这样任何新调用点必须持有 session。

### D5. 存储模型（`SCHEMA_VERSION` 37）
```sql
CREATE TABLE IF NOT EXISTS deid_entities (
    id INTEGER PRIMARY KEY AUTOINCREMENT,      -- 即占位符编号 n（按 kind 独立编号见下）
    kind TEXT NOT NULL,
    normalized TEXT NOT NULL,
    original TEXT NOT NULL,                     -- 首次见到的原文形态（用于还原）
    ordinal INTEGER NOT NULL,                   -- kind 内编号，占位符 [[KIND_ordinal]]
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(kind, normalized), UNIQUE(kind, ordinal)
);
CREATE TABLE IF NOT EXISTS message_deid (
    message_id TEXT NOT NULL,
    input_hash TEXT NOT NULL,                   -- 组合文本 hash（hex）
    policy_version TEXT NOT NULL,
    model_version TEXT NOT NULL,
    spans BLOB NOT NULL,                        -- 紧凑编码: 重复 [u32 start][u32 end][u32 entity_id]
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY(message_id, input_hash),
    FOREIGN KEY(message_id) REFERENCES messages(id) ON DELETE CASCADE
);
```
- 还原只需 `(kind, ordinal) → original`，与任务无关；`allowed` 集合限制范围。`original` 存完整原文（完整邮箱 / 完整 URL），部分保留的域名/主机只是渲染时派生，不单独存。
- `spans` BLOB 每条记录扩为 `[u32 start][u32 end][u32 entity_id][u32 split]`，`split` 对 EMAIL/URL 保存 `local_end`/`host_end`（其他 kind 为 0），命中缓存时无需再解析即可渲染部分保留形式。
- 档案不含正文；`input_hash` 保证输入变了（截断长度/配置变化）自然失效。`policy_version` 来自服务 health（规则版本+模型版本+合并策略版本的组合串），mailbox 侧常驻缓存该值，AI 任务开始时刷新一次。
- 兼容 `MailboxStore::open` 约定：建表走常规 migrate，不在热路径 heal。
- 弃：按账户分字典。统一收件箱摘要跨账户，按账户会导致同一编号指向不同人。

### D6. 配置与凭据
- `AppConfig.deid: DeidConfig { enabled: bool=false, base_url: String="http://127.0.0.1:8765", timeout_secs: u64=10, categories: Vec<String>=[] (空=全部), min_score: String="0.5", allow_degraded: bool=false }`，`#[serde(default)]` 兼容旧 settings。
- `CredentialKind::DeidToken` → `mailbox/00000000-0000-0000-0000-000000000000/deid_token`；不进 `ACCOUNT_CREDENTIAL_KINDS`。
- `DeidClient`（core）：`health()`、`detect()`，`reqwest` 复用现有 TLS/代理配置但**强制直连不走代理**（回环地址）。协议兼容：`protocol_version` major 必须等于客户端常量 `1`。
- 错误码进 `AppError`：`DEID_UNAVAILABLE`、`DEID_PROTOCOL_MISMATCH`、`DEID_DEGRADED_REJECTED`、`DEID_BASE_URL_NOT_LOOPBACK`。AI job 的 `error` 字段带原码，前端按前缀映射文案。

### D7. 前端
- `src/settings/ai.tsx` 新增"本地脱敏"区块（开关、地址、token、超时、允许降级、测试按钮、状态徽标）；`src/api/ai.ts` 增加 `deidConfigGet/Set/Test`；mock 层给 web 预览兜底。
- `AiSummaryPane` 与收件箱摘要头部：根据 job status DTO 新增字段 `deid: "applied" | "off" | null` 显示徽标/未脱敏提示（DTO 新增可选字段，向后兼容）。

### D8. 模型准备流水线（`tools/deid-model/`，Python，仅开发期）
- `export_fixed_shapes.py`：把 HF ONNX 固化 batch=1 的 128/256/512 三桶；`quantize_qdq.py`：用 `onnxruntime-qnn` 的 `quantize` API 做 QDQ（校准集 = 自建中文邮件样本 200 段，不含真实用户邮件）；`verify_npu.py`（在 X Elite 上，`onnxruntime-qnn`）打印 EP 分派统计，作为 D3 门禁的第一道；Rust `--self-test` 是第二道（发布物真实运行环境）。
- 产物：`models/<name>/{model_128.onnx, model_256.onnx, model_512.onnx, tokenizer.json, labels.json, manifest.json(sha256)}`，服务启动校验哈希。
- 校准与验证脚本用 `uv` 管理；遵守全局规范 `python` 命令、脚本落盘不内联。

## Risks / Trade-offs

- [OpenMed 600M 图无法 100% 落 HTP] → D3 有序回退到 BERT-base（Qualcomm 已验证），类别收窄由规则层补；门禁写进 tasks，不允许 CPU 静默上线。
- [QDQ INT8 掉点导致中文人名漏检] → 校准集覆盖邮件体裁；`min_score` 可调；重要类别（手机/证件/卡号）本就由规则层兜底不受量化影响。
- [占位符破坏 LLM 语义（如 `[[PERSON_1]]` 与 `[[PERSON_2]]` 关系）] → 稳定编号保证同人同号；system prompt 增加一句"`[[KIND_n]]` 为脱敏占位符，请原样保留，同号即同一实体"。
- [发件人地址被替换后 inbox 摘要失去"谁发的"] → 域名保留（`[[EMAIL_n]]@corp.example.com`）让模型仍知道来源组织；还原后用户看到原文。
- [URL 只隐路径，主机名本身可能敏感（内网 wiki/内部系统）] → 接受该权衡：主机名对判断"这是什么链接"至关重要，且规则层 `URL` 检测仍会为主机名以外部分脱敏；如需更严格，`categories` 中可把 `URL` 配成整段替换（后续增强，本期不做）。
- [邮箱域名保留导致跨域同名本地部分（`hr@a.com` / `hr@b.com`）编号不同但视觉相似] → 归一化键是完整邮箱，编号必然不同；模型看到的是 `[[EMAIL_1]]@a.com` 与 `[[EMAIL_2]]@b.com`，可区分。
- [`ort` load-dynamic 与 NuGet DLL 版本错配] → 服务启动打印 ORT 版本与 EP 列表；`manifest.json` 固定要求的 ORT 版本；`scripts/fetch_ort_qnn.ps1` 拉取指定版本 NuGet 并解包。
- [字典无限增长] → 每实体一行、几十字节；`storage_maintenance_run` 增加"删除无任何 `message_deid` 引用且 180 天未使用的实体"可选 GC（保守：默认关闭，因为 Adhoc 提示词实体无引用）。
- [脱敏使 AI 全链路多一跳延迟] → 512 字符 ≤150ms 门禁 + 邮件级缓存，会话/收件箱摘要首次会明显变慢，进度文案增加"脱敏中 i/n"。
- [服务 token 明文放 TOML/env] → 服务侧允许 `token_file` 指向仅当前用户可读的文件，`scripts/start_deid.ps1` 从 Windows Credential Manager 读出同一 token 写入临时 env 传给进程。

## Migration Plan

1. 存储迁移 36→37 只建新表，可回滚（旧版本忽略新表）。
2. `AppConfig.deid` 默认关闭：升级后行为不变，AI 面板出现"未脱敏"提示引导启用。
3. 发布物：`target/release/deid-server.exe` + `models/` + ORT QNN DLL 目录；`scripts/start_deid.ps1` 启动，`deid_config_test` 验证。
4. 回滚：关闭 `deid.enabled` 即恢复原路径；新表保留无害。

## 实现偏差与实机记录

- **ORT 1.30 QNN 插件必须走 V2 `OrtEpDevice` 路径。** `onnxruntime-qnn` Python 包/NuGet 1.30 的 QNN EP 在 `onnxruntime_providers_qnn.dll` 插件内，`register_ep_library` 后旧式 `SessionOptionsAppendExecutionProvider("QNN")` 仍报 "not supported in this build"。实现改为 `Environment::current().devices()` 枚举 `QNNExecutionProvider` device 后 `with_devices`（V2 追加）；枚举不到时回退 V1（兼容 NuGet 内置 EP）。选项键前缀 `QNNExecutionProvider.`（如 `backend_path`）。
- **fp32 三桶对 600M 模型不可行（对 BERT 无此约束）。** 实测：OpenMed 600M fp32 三桶同进程建会话，第三桶 execute 报 `QNN_GRAPH_ERROR_GRAPH_DOES_NOT_EXIST`（6002）——HTP PD 内存上限，与桶序号无关。BERT 100M fp32 三桶无此问题。**INT8 对该模型为负优化**：QDQ int8 512 桶实测 p95 ~770ms（fp32 ~90ms，慢 8 倍）——HTP 未融合逐算子 Q/DQ 对（GeluFusion 报 mixed topology），正确性无损（argmax 42/42 一致）但无采用价值；发布固定 `model_suffix = ""`（fp32），int8 产物已删除。
- **首推理失败纳入门禁。** 原实现把首次 execute 失败吞成 `latency_ms=null`；改为桶级失败（会话弃用），`require_npu` 下拒绝启动。
- **实机自检（X Elite, ORT 1.30.0, QnnHtp）：** 600M int8 三桶 `all_on_qnn=true`、回退节点 0（但随后证明数值失真，见下）；BERT 三桶 `npu_active=true`，detect 端到端 16ms、`bench.py` HTTP 模式 512 字符 p95=113.8ms（门禁 ≤150ms）。
- **manifest 覆盖外部数据文件。** `tools/deid-model/gen_server_manifest.py` 生成服务侧 `manifest.json`（files: name→sha256），含 `model_*.onnx` 及其 `.data`/`.onnx.data`、`tokenizer.json`、`labels.json`。
- **最终模型切换为 bert-cluener（D3 门禁分叉被触发，偏差于 D8 默认 OpenMed）。** OpenMed QwenMed 600M 三桶虽 `all_on_qnn=true`（3785 节点 0 回退），但逐层二分对比发现其残差流激活含 ~6000 量级离群点：fp16 累积误差从 layer14 起扩大（rel 0.02→0.27），layer27 输出完全失真（rel≈99），logits 近均匀、argmax 大面积错误——**「全节点落 QNN」不等于「数值正确」**。fp32/fp16/INT8（MinMax 与 get_qnn_qdq_config 两路径）在 HTP 上全部失真，`enable_htp_fp16_clamp_overflow` 无效；单算子探针（attention/sincos/rmsnorm/gather/softmax）与 QNN CPU backend 均正常，定位为该模型对 fp16 的根本不适配（Qwen3 系已知激活离群特征）。按 D3 设计回退到 `protectai/gyr66-bert-base-chinese-finetuned-ner-onnx`（bert-base-chinese，cluener2020 标签集含 name/address/company/organization/government/position/mobile/email/QQ/vx，28+1 类）：三桶 HTP argmax 与 CPU 42/42 完全一致（rel<0.15 仅为 fp16 舍入），detect 端到端 16ms/bench p95=113.8ms，eval 100 条样本 macro loose recall=0.997（规则类全 1.0，PERSON 0.98——两处漏检的人名被标为 ORG，仍被遮盖、仅类别标签不同）。
- **规则层两处加固（随模型切换暴露）。** ① `id_card_valid` 增加出生日期合理性校验（年月日范围）：18 位 Luhn 合法银行卡可能撞 ID 校验位，无日期校验时误报 ID_CARD；② `BankCard` 规则提到 `Uscc` 之前：18 位纯数字串可能同时过 Luhn 与 USCC 校验，邮件中银行卡远比纯数字 USCC 常见，且判错类别不影响遮盖。
- **eval 数据修正。** `gen_calib.make_bankcard` Luhn 校验位奇偶位取反（占位校验位占 reversed index 0，应翻倍奇数位）；`make_idcard` 生日从 `randint(19600101,20051231)` 改为年月日分位随机——旧生成器产出的样本本身就过不了服务端校验位，并非规则缺陷。
- **出站验收暴露两个真实缺陷，已修：** ① 服务端 `local_end`/`host_end` 是全文**绝对** char 偏移（types.rs 契约），客户端渲染误作 span 相对偏移——`host_end` 大于 URL 长度时 `take(split)` 返回整串，渲染退化成「原 URL 全文 + `[[URL_n]]`」，query 参数泄漏出站；修复为 `From<WireEntity>` 做绝对→相对转换（越界清零），`apply_spans` 再加 `split > span 长度 → 0` 防御（旧档案绝对偏移退化为裸占位符而非泄漏）。② `/v1/detect` 响应 `latency_ms` 服务端发 `f64`、客户端声明 `u64` → `DEID_PROTOCOL_MISMATCH`，改为 `f64`。另修正验收脚本：邮件选择须排除 `ews-item:` 远端 body_ref（正文未落盘）；手机号断言加数字边界（URL 追踪参数内 11 位子串不算手机号）；缓存断言改为「二巡 detect 数 ≤ 首巡」（退订/收件箱聚合按设计不落档案，热缓存下两侧都≈1）。

- **交付形态修订：两个独立 exe + 应用托管后端。** 二进制由 `mailbox-deid-server.exe` 改名通用 `deid-server.exe`（crate 名不变）；`deid-server.exe` 无 `--config` 时按 `<exe>/models` + `<exe>/ort/` 自举、keyring 缺 token 自动生成写入共享 target（双击即可运行；显式 `--config` 仍严格 fail-closed）。mailbox-app 侧新增托管：`deid.enabled` 时 setup 后台拉起，health 失败再触发（60s 节流），exe 依次查 `deid.server_path` → `<app_exe>/deid/deid-server.exe` → `<app_exe>/deid-server.exe`，托管 TOML 写 `~/.config/mailbox/deid-managed.toml`，日志追加 `~/.config/mailbox/deid-server.log`，spawn 用 CREATE_NO_WINDOW。`scripts/package_deid_runtime.ps1` 产出 `deid/` 目录（exe+ort+models）。`DeidConfig` 增加可选 `server_path`（不进 UI，settings.json 直改）。
- **detect 响应补 `degraded` 字段透传。** health 的 `degraded` 原本只在建 session 时校验；detect 响应现也解析该字段，供后续按响应级降级判定（契约字段补全，行为不变）。

## 验收记录（X Elite 实机，2026-09-14）

`python scripts/check_deid_outbound.py`（真实 `~/.config/mailbox` 配置 + 真库真邮件 + 假 OpenAI 端点 11434 + deid 计数代理 8877）：

- `health`：npu_active=true、degraded=false、model_version=bert-cluener-gyr66-100m。
- 五路径全 ok：message_summary / thread_summary / draft_reply / inbox_summary / unsubscribe_scan（used_llm=true）。
- 出站请求体：无手机号形态、无完整邮箱；发件人呈 `[[EMAIL_n]]@<原域名>`；URL 呈 `https://facebook.com/[[URL_13]]` 等 `scheme://host/[[URL_n]]` 正确形态。
- 缓存：首巡 `/v1/detect` 40 次 → 二巡 1 次（message_deid 档案命中，仅剩不落档案的聚合输入）。
- fail-closed：deid.base_url 指死端口后诊断报 `DEID_*` 结构化错误，假 LLM 端点零请求。
- 日志卫生：`runtime-diagnostics.jsonl` 无实体原文与占位符残留；服务日志仅长度/耗时/类别计数。

## Open Questions

- 实体字典 GC 是否默认开启（默认关，待观察真实增长量后决定）。
- 是否为 `[[KIND_n]]` 提供用户可见的"本次脱敏了哪些实体"审计列表（不影响契约，可作为后续 UI 增强）。
