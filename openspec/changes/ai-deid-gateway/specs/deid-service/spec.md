## Purpose

独立于 mailbox 的本地文本脱敏检测服务：对任意 UTF-8 文本用规则层 + 本地 NER（NPU）识别敏感要素并返回字符级 span，供 mailbox 及其他本地应用在把文本送往外部 AI 之前使用。服务无状态、只检测不存储。

## ADDED Requirements

### Requirement: 本地 HTTP 检测契约
服务 SHALL 只监听回环地址（默认 `127.0.0.1:8765`，可配置端口），提供 `GET /v1/health` 与 `POST /v1/detect`。所有非 health 请求 MUST 携带 `Authorization: Bearer <token>`；token 缺失或错误返回 401 且不读取请求体内容做任何处理。`/v1/detect` 请求体为 JSON `{ text, categories?, min_score?, language_hint? }`，响应为 JSON `{ entities: [{ start, end, kind, text, score, detector }], protocol_version, model_version, policy_version, npu_active, latency_ms }`。`start`/`end` 为 Unicode 标量（字符）偏移、左闭右开；`kind` 为大写枚举（`PERSON`、`PHONE`、`EMAIL`、`ID_CARD`、`BANK_CARD`、`PASSPORT`、`USCC`、`ADDRESS`、`ORG`、`POSITION`、`IP`、`URL`、`IM_ACCOUNT`、`SECURITIES_ACCOUNT`、`OTHER`）；`detector` ∈ {`rule`, `ner`}。响应 MUST 不回显完整输入文本，`entities[].text` 仅为命中片段。单次请求文本上限 200_000 字符，超限返回 413 与结构化错误 `{ code: "DEID_INPUT_TOO_LARGE" }`。

`EMAIL` 与 `URL` span MUST 额外携带结构化字段以支持调用方做部分保留：`EMAIL` 带 `local_end`（本地部分结束的字符偏移，即 `@` 位置），`URL` 带 `host_end`（`scheme://host[:port]` 结束的字符偏移）；span 本身仍覆盖完整邮箱/完整 URL。

#### Scenario: 合法请求返回 span
- **WHEN** 客户端携带正确 token POST `/v1/detect`，文本为 `请联系张三 13800138000`
- **THEN** 响应 200，`entities` 含 `PHONE` span（`detector=rule`）与 `PERSON` span（`detector=ner`），偏移能在原文按字符切出对应片段

#### Scenario: 未鉴权
- **WHEN** 请求缺少或携带错误 Bearer token
- **THEN** 返回 401，响应体不含任何输入文本，服务日志不记录文本

#### Scenario: 健康检查
- **WHEN** 客户端 GET `/v1/health`
- **THEN** 返回 200 与 `{ status, protocol_version, model_version, policy_version, npu_active, rules_version }`，不需要 token

#### Scenario: 非回环绑定被拒绝
- **WHEN** 配置文件或启动参数要求绑定 `0.0.0.0` 或非回环地址
- **THEN** 服务拒绝启动并输出明确错误

### Requirement: 规则层检测与校验
服务 SHALL 内置零模型的规则层，覆盖中国大陆手机号、固话、邮箱、18 位身份证（含校验位校验）、银行卡（Luhn 校验）、护照、统一社会信用代码（校验位校验）、IPv4/IPv6、URL、微信/QQ 号（需上下文关键词触发）、证券/资金账户（需上下文关键词触发）。带校验位的类别 MUST 在校验失败时不报告；规则层结果 `score` 固定为 1.0。规则层 MUST 在 NER 层不可用时仍可单独工作（服务以 `degraded` 状态启动并在 health 中标明），但 mailbox 侧是否接受降级由 `ai-deid-gateway` 决定。

#### Scenario: 邮箱与 URL 的结构化偏移
- **WHEN** 文本含 `alice.w@corp.example.com` 与 `https://track.example.com/u/abc?id=9`
- **THEN** `EMAIL` span 带 `local_end` 指向 `@`，`URL` span 带 `host_end` 指向 `https://track.example.com` 之后；裸域名 `example.com`（无 scheme、无路径）不产生 `URL` span

#### Scenario: 校验位过滤误报
- **WHEN** 文本含 18 位数字串但身份证校验位不匹配
- **THEN** 不产生 `ID_CARD` span

#### Scenario: 关键词触发的弱模式
- **WHEN** 文本含 `微信：abc_123` 
- **THEN** 产生 `IM_ACCOUNT` span 覆盖 `abc_123`；而孤立的 `abc_123` 不触发

### Requirement: NER 层与 NPU 执行
服务 SHALL 加载中文 token-classification NER 模型（ONNX，固定 shape 128/256/512 三桶）并经 ONNX Runtime QNN Execution Provider 在 Hexagon HTP 上推理。启动时 MUST 做一次自检推理：若任一 bucket 的图存在回退到 CPU 的节点，`npu_active=false`，并按配置决定是否拒绝启动（`require_npu=true` 时拒绝，默认 true）。长文本 MUST 按句/换行切分成不超过桶长的片段并带重叠窗口，跨片段实体合并去重，span 偏移换算回原文。NER 输出 MUST 对齐到字符边界（不得切在多字节字符中间或半个 token）。同一输入两次请求 MUST 返回相同 span 集合（确定性）。

#### Scenario: NPU 自检通过
- **WHEN** 服务在 Snapdragon X Elite 上启动且模型三桶全部落 QNN EP
- **THEN** health 报 `npu_active=true`，`/v1/detect` 中文姓名/地址/机构以 `detector=ner` 返回

#### Scenario: NPU 不可用且要求 NPU
- **WHEN** QNN EP 注册失败或存在 CPU 回退节点且 `require_npu=true`
- **THEN** 服务启动失败并输出诊断（缺失 DLL / 回退节点列表），不以静默 CPU 模式提供服务

#### Scenario: 长文本切分
- **WHEN** 输入 3000 字符且姓名恰好跨越切分边界
- **THEN** 该姓名仍作为单个 `PERSON` span 返回，偏移对应原文位置

### Requirement: 结果合并与阈值
规则层与 NER 层结果 SHALL 合并：重叠时规则层优先；同类相邻/嵌套 span 合并为最大覆盖；`score < min_score`（默认 0.5）的 NER 结果丢弃；`categories` 非空时只返回列出的类别。返回 span 按 `start` 升序且互不重叠。

#### Scenario: 规则覆盖 NER 重叠
- **WHEN** NER 把 `13800138000` 的一部分标为 `OTHER`，规则层标为 `PHONE`
- **THEN** 只返回 `PHONE` span

#### Scenario: 类别过滤
- **WHEN** 请求 `categories=["PHONE","EMAIL"]`
- **THEN** 响应不含 `PERSON` 等其他类别

### Requirement: 性能、日志与数据卫生
服务 MUST 不落盘、不缓存输入文本与实体片段；日志只允许记录长度、耗时、类别计数与错误码。单请求 512 字符文本在 NPU 路径下 p95 延迟 MUST ≤ 150ms；服务空闲时不占用 NPU 会话之外的后台计算。服务 MUST 提供 `--config` 指向 TOML 配置（端口、token 文件路径或环境变量名、模型目录、`require_npu`、`min_score` 默认值）；token 不得写入日志或 health 响应。服务二进制为通用 `deid-server.exe`（非 mailbox 专有）；无 `--config` 运行时 MUST 按 `<exe>/models`、`<exe>/ort/` 相对路径自举，keyring 缺 token 时自动生成写入共享 target，保证双击即可运行（显式 `--config` 模式仍严格解析，读不到 token 拒绝启动）。

#### Scenario: 日志不含明文
- **WHEN** 处理任意含 PII 的请求后检查服务日志
- **THEN** 日志中不出现输入文本或实体片段，仅有长度/耗时/计数

#### Scenario: 延迟门禁
- **WHEN** 对 512 字符中文样本连续请求 100 次
- **THEN** p95 延迟 ≤ 150ms（NPU 路径）；不满足时 health 标注 `perf_warning`
