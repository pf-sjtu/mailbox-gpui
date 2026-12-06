# tools/deid-model — 脱敏 NER 模型离线准备流水线

对应 OpenSpec 变更 `ai-deid-gateway` 任务 3.1–3.6（design.md D3/D8）。
产出固定 shape 三桶 ONNX + 分词器 + 标签 + manifest，供 `deid-server`
（Rust + ort load-dynamic + Microsoft.ML.OnnxRuntime.QNN NuGet）使用。

## 环境

- Windows 11 on ARM（Snapdragon X Elite X1E78100 实测），原生 ARM64
  Python 3.12（uv 管理，`.python-version` 已 pin——uv 的 win-arm64 托管
  Python 目前只到 3.12；onnxruntime-qnn 要求 ≥3.11，兼容）。
- 依赖见 `pyproject.toml`：numpy / onnx / onnxruntime / onnxruntime-qnn /
  huggingface_hub / hf_xet / tokenizers / transformers。**未装 torch**
  （无 win-arm64 wheel），不依赖 onnxsim（见阻塞点）。
- `onnxruntime-qnn 2.6.0` **有** `win_arm64` wheel（cp311–cp314），
  内含原生 ARM64 `onnxruntime_providers_qnn.dll` + `QnnHtp.dll`
  （V68/V73/V81 stub/skel）。本机实测可向 Hexagon HTP 下发算子。

## 运行顺序

```powershell
cd tools\deid-model
uv sync                                        # 建 .venv（arm64 py3.12）

uv run python download_models.py               # 1. 下 OpenMed ONNX + cluener 备用
uv run python calib\gen_calib.py               # 2. 200 段虚构中文校准文本
uv run python gen_eval.py                      # 3. 100 条带标注 eval_samples.jsonl
uv run python export_fixed_shapes.py           # 4. 固化 128/256/512 三桶 fp32
uv run python quantize_qdq.py                  # 5. QDQ INT8 量化 + manifest.json
uv run python verify_npu.py                    # 6. NPU 门禁：CPU 回退节点必须=0
uv run python verify_npu.py --pattern "model_*_int8.onnx"   # int8 桶同样过门禁
uv run python bench.py                         # 7. p50/p95/p99（p95≤150ms 门禁）
uv run python bench.py --backend http --url http://127.0.0.1:8765 --token <t>
```

下载慢时可走国内镜像：`$env:HF_ENDPOINT="https://hf-mirror.com"`；
大文件也可直接对 `https://modelscope.cn/models/OpenMed/<repo>/resolve/master/<file>`
做分段下载（本仓库 OpenMed ONNX 在 ModelScope 有同名镜像）。

## 产物

```
models/openmed-qwenmed/
  model_128.onnx + model_128.data ...   # fp32 三桶（ORT BASIC 折叠 + QNN 融合）
  model_128_int8.onnx ...               # quantize_qdq.py 或官方 int8 固化
  tokenizer.json  labels.json  config.json
  export_report.json  manifest.json  verify_report.json
models_cache/                           # HF 原始下载（.gitignore 覆盖）
calib/texts/calib_*.txt                 # 200 段校准文本（虚构数据）
eval_samples.jsonl                      # 100 条评测样本（生成器计算偏移）
```

## 本机实测结论（Snapdragon X Elite, X1E78100）

- **固化**：三桶均产出（7355 → 2060 节点：ORT BASIC 常量折叠 +
  Gelu/LpNorm/SpaceToDepth/LayerNorm 融合）。轻量 proto 上 infer_shapes 仍有
  ~2400 个 `unk__*` 符号维度——均为数据依赖 shape（由输入值推导），
  ONNX 层无法静态化；**不影响 QNN 建图**，以 verify 门禁为准。
- **NPU 门禁**：fp32 三桶全部 PASS——每桶 2060 节点 100% 落 QNN EP，
  CPU 回退节点数 = 0，推理实测可执行。
- **官方 model_int8.onnx 不可用**：它是动态量化（DynamicQuantizeLinear），
  QNN EP 无该算子 OpBuilder，会话直接建不起来。**必须走本地 QDQ 静态量化**
  （quantize_qdq.py），且只能量化 MatMul/Gemm——默认全算子量化会在 bool
  输出上插 Q/DQ 导致 QNN graphAddNode 6007 失败。
- **延迟（ORT+QNN 会话直测，预热 5 次后）**：

  | 桶 | 精度 | 样本 | p50 | p95 |
  |---|---|---|---|---|
  | 128 | fp32 | 120 字符 ×100 | 65ms | 66ms ✅ |
  | 256 | fp32 | 250 字符 ×100 | 210ms | 234ms ❌ |
  | 512 | fp32 | 512 字符 ×100 | 598ms | 630ms ❌ |
  | 128 | QDQ int8 | 120 字符 ×60 | 112ms | 112ms ✅ |
  | 256 | QDQ int8 | 250 字符 ×60 | 298ms | 317ms ❌ |
  | 512 | QDQ int8 | 512 字符 ×100 | 657ms | 658ms ❌ |
  | 512 | fp32 + htp_opt_mode=3 | 512 字符 ×60 | 494ms | 495ms ❌ |

  结论：**QDQ int8 在本图上比 fp32 更慢**（Q/DQ 胶水开销 > MatMul 位宽收益），
  建议发布 fp32 三桶 + 保留 int8 产物备查。512 桶 **不满足** spec 的
  p95≤150ms；`htp_graph_finalization_optimization_mode=3` 有约 17% 收益。
  若 512 桶延迟是硬门禁，按 D3 回退 cluener BERT-base（~100M，Qualcomm
  已验证 ~10ms@384t）——需在 x64 环境导出 ONNX（见阻塞点）。

## 桶策略实测（2026-09-27，bert-cluener fp32，QNN/NPU）

`deid-server` 的 `buckets` 配置项决定加载哪几个 `model_{bucket}.onnx`。
`eval_samples.jsonl` 的 100 条样本只有 46–106 字符，**全部落在 128 桶**，
无法区分单桶与三桶——本节数据来自两个补充评测集：

- `eval_long.py --gen` → `eval_long.jsonl`：15 条样本拼成整封长邮件
  （1029–1218 字符、1107 个实体），考察硬切分与 32-token 重叠跨片合并；
- `eval_stress.py --gen` → `stress_samples.jsonl`：13 条压力样本，
  40–43 字无标点长机构名/长地址/连续人名/中英数字混排。

| 桶配置 | 稳态 private | 稳态 WS | 峰值 WS | 启动 | 图编译次数 | 长文本 macro loose | 长文本 p50/p95 |
|---|---|---|---|---|---|---|---|
| `[128,256,512]` | 3282 MB | 3853 MB | 4563 MB | 95s | 3 | 0.995 | 148 / 274 ms |
| **`[128]`（当前默认）** | **1253 MB** | **1468 MB** | **2187 MB** | **35s** | **1** | **0.996** | 142 / 195 ms |
| `[256]` | 1277 MB | 1493 MB | — | 38s | 1 | 0.996 | 137 / 211 ms |
| `[512]` | 1352 MB | 1561 MB | 2057 MB | 50s | 1 | 0.995 | 202 / 295 ms |

内存规律（修复后实测，权重口径见下）：

- **桶数是唯一的大头：每多一个桶 ≈ +1.0GB**（1 桶 1.25GB → 3 桶 3.28GB）。
- **桶长几乎不影响进程内存**：128 → 512 只差 99MB（1253 → 1352MB）。
  推理用的激活 arena 主要在 HTP/VTCM 侧，进程侧只留 IO 缓冲；
  每份 387MB 的 fp32 权重才是进程内存的来源。
- 因此 `buckets` 的取舍是**"要几个形状"而不是"要多大形状"**：多桶换来的是
  少切片、上下文更完整，代价是每桶约 1GB + 一次 HTP 图编译。

长实体压力集（单 128 vs 三桶，逐类宽松召回差全为 `+0.000`）：
`ADDRESS 1.000/1.000`、`PERSON 1.000/1.000`、`ORG 0.714/0.714`——40+ 字
机构名被切断是 **模型能力上限**（`ORG` 在两种配置下都只有 0.714），
与桶策略无关。

结论：

1. **默认只加载最小桶 128**（`crates/deid-server/src/config.rs::DEFAULT_BUCKETS`）。
   长文本召回与三桶持平（macro 0.996 vs 0.995），长文本 p95 反而更低；
   短文本 `eval_run.py` 均为 macro 0.997，无回归。收益：常驻 3.3GB→1.25GB、
   启动 95s→35s、部署只需一个 `model_128.onnx`。
2. 512 桶单推理 91ms、p95 295ms 已超 150ms 预算，收益（长文本少切片）远小于
   代价，本机不需要。

### 单桶不省内存的根因（2026-09-27 排查记录）

症状：切到 `buckets = [128]` 后稳态 private 只从 3282MB 降到 3162MB，几乎没省。
定位手段（都是可复现的外部观测，不靠推测）：

1. **分阶段采样**（每秒 `Get-Process` 采 WS/Private/Virtual，对齐 stdout 的
   `outlen`）→ 内存呈 3 个约 +1.0GB 的台阶：1.3 → 2.26 → 3.29GB，
   与「3 个会话」吻合，而配置里只有 1 个桶。
2. **数 QNN 图编译次数**（日志 `Starting stage: Graph Optimizations` 出现几次
   = 编译了几张 HTP 图）→ 单桶配置出现 **3 次**。
3. **`--self-test` 数 JSON 行数** → `buckets=[128]` 打印 **3 行** `bucket:128`。

根因：`normalize_buckets()` 为适配 `ChunkConfig.buckets: [usize; 3]` 会把
单桶补齐成 `[b, b, b]`，而 `load_engine` 直接遍历这个补齐后的数组去
`build_bucket_session` —— 于是单桶被展开成三个同桶会话，每个都加载了完整
权重与 HTP 图。修复：拆出 `resolve_buckets()`（去重后的真实桶，仅用于建会话）
与 `normalize_buckets()`（补齐 3 槽位，仅用于切片），并加单测
`resolve_buckets_keeps_only_real_sessions` 锁死这个语义。修复后 3 次编译 → 1 次，
3162MB → 1253MB，质量指标不变。

教训：**固定长度数组用来做「三档选择」时，补齐逻辑不能泄漏到「建资源」的循环里**；
验证方式是数「资源句柄 / 编译次数」这类一比一可数的外部可观测量，而不是只看总量。

- **校准集规模**：本次 QDQ 产物用 48 段校准样本（`--max-samples`，
  约 10min/桶）；全量 200 段每桶约 1h+，发布前建议复跑：
  `uv run python quantize_qdq.py`（无参即全量）。

## 已知阻塞点 / 注意事项

- **onnxsim 无 win-arm64 wheel**（源码构建缺 nanobind）：固化改用 ORT 官方
  `save_and_reload_optimize_model` + `make_input_shape_fixed`，等价且更贴
  QNN 目标。
- **onnx 1.22 的 infer_shapes 对 >2GB 外部数据模型返回退化 proto**
  （丢 ir_version/opset/graph.name/graph.output）：export 脚本绕开——
  shape 推导在剥离大权重的轻量 proto 上做，checker 直接查落盘文件。
- **torch 无 win-arm64 wheel**：本机不做 PyTorch→ONNX 导出。
  cluener 回退模型官方仓库**无 ONNX**，需 Windows x64 + torch 环境导出。
- **hf_transfer 无 win-arm64 wheel**（源码构建卡在 OpenSSL/perl）：
  已用 hf_xet 或 ModelScope 分段下载替代。
- **QNN EP 注册方式**（ORT 1.30 插件机制）：
  `ort.register_execution_provider_library("QNN",
  onnxruntime_qnn.get_library_path())`，注册后 provider 名是 `"QNN"`；
  EP 分派统计用 `session.record_ep_graph_assignment_info=1` +
  `get_provider_graph_assignment_info()`。
- **备选 int8 路径**：`uv run python export_fixed_shapes.py --src
  models_cache/openmed-qwenmed/model_int8.onnx --suffix _int8`
  （官方 int8 直接固化三桶，跳过本地量化）。
- `.gitignore` 已加 `/tools/deid-model/{models_cache,models,.venv}/`。
