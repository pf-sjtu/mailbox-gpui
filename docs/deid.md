# 本地脱敏服务（deid-server）

所有发往 LLM 的邮件内容先经本地脱敏服务替换为 `[[KIND_n]]` 占位符，
mailbox 侧存档映射并在 AI 返回后还原。服务不可达 / NPU 降级 / 协议不兼容时
AI 任务 fail-closed（`DEID_*` 错误），不会明文外发。

## 架构

```text
mailbox-app.exe ──HTTP(127.0.0.1, Bearer)──> deid-server.exe（通用脱敏服务，可被其他应用复用）
   │  （deid.enabled 时 mailbox-app 自动拉起并托管该进程，无需手动启动后端）
   │                                        ├─ 规则层（regex+校验位/Luhn，纯 Rust）
   │                                        └─ NER 层（ort → QNN EP → Hexagon HTP NPU）
   └─ SQLite: deid_entities（全局字典）+ message_deid（按消息档案，命中免调服务）
```

- 服务**无状态、零持久化**：只返回字符 span，替换/还原/映射全在 mailbox SQLite。
- 服务只绑定回环地址（非回环拒绝启动），Bearer token 鉴权。
- **运行时无 Python**：单 exe + ORT/QNN DLL + models/ 目录即可运行。
  Python/uv 仅用于一次性离线模型准备（`tools/deid-model/`），终端机器不需要。
- Bearer token 存 Windows Credential Manager 共享 target
  `mailbox/00000000-0000-0000-0000-000000000000/deid_token`：mailbox-app 托管拉起时
  缺省自动生成写入；`deid-server.exe` 无 `--config` 独立运行时也会自动生成——
  任意一方先启动皆可配对。显式 `--config` 模式保持严格解析（读不到即拒绝启动）。

## 部署形态：两个独立 exe

```text
release/
├── mailbox-app.exe            # 主程序（双击即用；deid.enabled 时自动托管拉起后端）
└── deid/
    ├── deid-server.exe        # 通用脱敏服务（双击也可独立运行：默认 <exe>/models + <exe>/ort + keyring token 自举）
    ├── models/                # bert-cluener 三桶 + tokenizer/labels/manifest
    └── ort/                   # onnxruntime.dll、onnxruntime_providers_qnn.dll、QnnHtp*.dll 等
```

`scripts/package_deid_runtime.ps1` 把 `target/release/deid-server.exe` +
`target/ort-qnn-*/` + `tools/deid-model/models/bert-cluener/` 组装成上述 `deid/` 目录。
mailbox-app 依次在 `<app_exe>/deid/deid-server.exe`、`<app_exe>/deid-server.exe`、
`deid.server_path`（settings.json 可选覆盖）中定位服务。

托管行为：应用启动时 `deid.enabled=true` 即后台拉起（首次 HTP 图编译需数分钟）；
AI 任务/设置页探测遇到 health 失败也会唤起确保逻辑。托管配置自动写在
`~/.config/mailbox/deid-managed.toml`（`require_npu` 取 `!allow_degraded`），
服务日志在 `~/.config/mailbox/deid-server.log`（>2MB 轮转为 `.prev.log`），
`deid-server.pid` 记录托管进程号供重启后认领。

托管生命周期（`DEID_RUNTIME` 进程内状态）：

- **早退检测**：保留子进程句柄，`try_wait` 发现退出（NPU 门禁拒绝/模型缺失/
  端口绑定失败等）立即返回 `DEID_UNAVAILABLE` 并附日志尾部，不烧满 5min
  预热预算；连续早退按 60s→10min 指数退避再拉起。
- **预热不重复拉起**：托管进程存活即视为加载中，不会按节流重复 spawn
  （两个 ORT/QNN 会话会互抢 HTP）。
- **带病连败只计监听期**：「监听中但 health 失败」的连败计数只在端口确有
  监听者时累计——编译预热期的失败不计入，connect 探测与 `netstat` 快照
  之间刚绑上目标端口的我方进程按预热处理，避免服务刚就绪就被误杀重拉。
- **端口归属校验**：health 失败且端口可达时，用 `netstat -ano` 取该端口的
  全部监听者 pid——Windows 的 `SO_REUSEADDR` 语义允许后来者「劫持式」
  共绑已占用端口（实测外来进程与本服务并存在同一端口、请求随机分流），
  只查 pid 文件会误判。**任一监听者 pid 非我方（child/pid 文件）即报
  `DEID_PORT_OCCUPIED` 且不动任何进程**；无法枚举时按外来处理，宁误报
  不误杀。
- **孤儿认领**：`deid-server.pid` 指向的存活 `deid-server.exe` 视为我方托管——
  确认其监听目标端口且 health 持续失败（旧 token/旧协议/卡死）时安全
  kill+重拉；监听的是别的端口（配置已换）或超时未监听（加载挂死）也重启；
  未监听且年轻视为仍在预热。**外来监听者永不主动杀**，报
  `DEID_PORT_OCCUPIED` 提示更换端口。
- **持续降级自愈**：health 可达但 `degraded` 超 90s → 重启托管进程拾取
  期间补齐的模型；`allow_degraded=true` 时托管 TOML 写 `require_npu=false`，
  服务先规则模式起来再后台 NER 自愈。
- **就绪断路器**：就绪等待超时/早退后记 60s 断路器（按 `base_url` 隔离），
  期间同 url 的 AI 任务快速失败、自动 triage 整阶段跳过（不消耗邮件
  attempts）；成功 health、`deid_config_set`、`deid_config_test` 复位。
- **detect 恢复**：detect 途中传输失败/401 时恢复一次——401 重读 keyring
  token 并重启托管进程（其内存里可能是旧 token），重等就绪（≤45s）后
  重试一次；校验类与协议错误不重试。
- **大输入分片**：超过 150k 字符的文本按空白边界分片 detect（服务端硬上限
  200k），实体 offset 平移回全文坐标合并；detect 超时随输入规模放宽。

## 部署（Snapdragon X Elite / Windows ARM64，开发期手动方式）

### 1. 拉取 ONNX Runtime QNN 运行时

```powershell
powershell scripts/fetch_ort_qnn.ps1 -Version 1.30.0
# 产出 target/ort-qnn-130/：onnxruntime.dll、onnxruntime_providers_qnn.dll、QnnHtp.dll 等
```

### 2. 模型目录

`tools/deid-model/models/bert-cluener/`（gyr66 bert-base-chinese NER，
cluener2020+mobile/email/QQ/vx 标签集，~100M）：

```text
model_128.onnx / model_256.onnx / model_512.onnx          # fp32（HTP 内部转 fp16 执行）
tokenizer.json / labels.json / manifest.json
```

三桶固定 shape（batch=1 × seq∈{128,256,512}）——QNN 不接受动态 shape。
`manifest.json` 由 `tools/deid-model/gen_server_manifest.py` 生成，
服务启动时校验每个文件 sha256，篡改即拒绝启动。

> 注：首选方案 OpenMed QwenMed 600M 在 X Elite HTP 上数值不可信——
> 残差流含 ~6000 量级激活离群点，fp16 逐层累积误差到第 27 层完全失真
> （logits 近均匀、argmax 大面积错）。BERT-base 无此问题
> （三桶 argmax 与 CPU 完全一致），详见 design.md「实现偏差」。
>
> 注 2：QDQ INT8 对该模型**负优化**——实测 512 桶 p95 从 fp32 的 ~90ms
> 恶化到 ~770ms（HTP 未融合逐算子 Q/DQ 对，GeluFusion 报 mixed topology），
> 正确性虽无损（argmax 42/42 一致）但已删除 int8 产物，发布用 fp32。

### 3. 配置 TOML（示例见 tmp/deid-dev.toml）

```toml
bind = "127.0.0.1"
port = 8765
token_source = "keyring"        # keyring | file:<path> | env:<VAR>
model_dir = ".../models/bert-cluener"
model_suffix = ""               # fp32；该模型 int8 在 HTP 反而慢 8 倍，勿切
ort_dylib_path = ".../target/ort-qnn-130/onnxruntime.dll"
qnn_backend_path = ".../target/ort-qnn-130/QnnHtp.dll"
require_npu = true              # 有 CPU 回退节点/无 NER 时拒绝启动
min_score = 0.5
```

### 4. 启动与自检

```powershell
powershell scripts/start_deid.ps1 -Config tmp/deid-dev.toml
# 或自检（打印每桶 EP 节点统计，回退节点>0 时退出码非零）：
target/release/deid-server.exe --config tmp/deid-dev.toml --self-test
```

健康检查：`GET /v1/health` 返回 `npu_active` / `degraded` / `model_version` /
`policy_version` / `protocol_version`（当前 major=1）。

## mailbox 侧设置

设置 → AI → 本地脱敏区块：启用开关、`base_url`（仅回环）、token（keyring，
`has_token` 只回显是否存在）、`allow_degraded`（默认关）、测试按钮。
GPUI 设置页调用 [`mailbox_service::ai::deid`](../crates/service/src/ai/deid/mod.rs) 的 `deid_config_get`、`deid_config_set`、`deid_config_test`、`deid_token_set` 和 `deid_token_clear`。

AI 路径全部经 `crates/service/src/ai/deid.rs`：`DeidSession` → `prepare_ai_text`
（档案命中纯本地渲染，否则 detect+落库）→ `llm_send`（唯一出站口，
`clippy.toml` 禁直调 `send_llm_structured_json`）→ `restore_ai_output`
（只还原本任务用过的占位符，幻觉占位符原样保留）。

## 占位符格式

| 实体 | 出站形式 | 还原 |
|---|---|---|
| 通用 | `[[PERSON_3]]` | 完整原文 |
| 邮箱 | `[[EMAIL_3]]@corp.example.com`（保留域名） | 完整地址 |
| URL | `https://pay.example.com/[[URL_2]]`（保留 scheme+host） | 完整 URL |

同实体同号（按归一化键），还原容忍模型大小写/空白改写与前后缀丢失。

## 离线模型准备（开发机一次性，Python/uv）

```powershell
cd tools/deid-model
uv run python download_models.py        # 拉 HF 模型到 models_cache/
uv run python export_fixed_shapes.py    # 固化三桶 + tokenizer/labels
uv run python calib/gen_calib.py        # 生成 200 段虚构中文校准文本
uv run python quantize_qdq.py           # QDQ INT8（可选；当前模型实测 HTP 上变慢，不用）
uv run python gen_server_manifest.py    # 产出服务用 manifest.json
uv run python verify_npu.py             # 门禁：每桶 CPU 回退节点=0
uv run python bench.py                  # p95 延迟
uv run python eval_run.py               # 经 /v1/detect 跑质量抽检
```

校准只在 CPU 上跑（win-arm64 Python 即可），正确性由 verify_npu.py 与
`--self-test` 门禁判定。注意：**节点全落 QNN ≠ 数值正确**——还必须用
CPU 参考输出逐 token 对比 argmax（`tmp/bert_qnn_check.py` 流程），
600M 模型的教训是 fp16 离群激活在 HTP 上会静默失真。

## 诊断与日志

- 服务日志只记长度/耗时/类别计数/错误码，**不记输入文本**。
- `DEID_TIME=1` 环境变量开启逐段计时（encode/建张量/推理），输出到 stderr。
- mailbox 侧 `runtime-diagnostics.jsonl` 不含实体原文（验收 6.4 覆盖）。

## 故障排查

| 现象 | 原因 |
|---|---|
| 启动报 `QNN execution provider is not supported` | 缺 `onnxruntime_providers_qnn.dll` 或未注册 provider 库 |
| `QNN_GRAPH_ERROR_GRAPH_DOES_NOT_EXIST` (6002) | 600M fp32 三桶超 HTP PD 内存——BERT 无此问题；偶发图编译竞态，重启服务 |
| `npu_active=false` | manifest/桶文件缺失或有节点回退 CPU；`--self-test` 列节点名 |
| mailbox 报 `DEID_UNAVAILABLE` | 服务未启动/token 不匹配；AI 任务按设计 fail-closed。附「启动后退出+日志尾部」时看 `deid-server.log` 尾部原因（常见：缺 `deid/models` 运行时——重跑 `package_deid_runtime.ps1`） |
| `DEID_PORT_OCCUPIED` | `deid.base_url` 端口被非托管进程占用；换端口或停掉占用进程 |
| `DEID_WARMING_UP` | 服务可达但 NPU 预热/自愈未过门禁；稍后重试即可 |
| `DEID_DEGRADED_REJECTED` | `npu_active=false` 且 `allow_degraded=false` |
| `DEID_UNAUTHORIZED` | Bearer token 不匹配；服务端内存里是旧 token（改 token 后自动重启托管服务）或外来服务占用 |
| `DEID_INPUT_TOO_LARGE` | 单请求超 200k 字符（>150k 已自动分片，只在极端路径出现） |
