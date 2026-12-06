## Purpose

mailbox 侧 AI 外发网关：所有把邮件文本送往外部 LLM 的路径必须先经本地脱敏服务脱敏，脱敏映射以可逆、小体积形式存档在邮件数据库中并可复用，AI 输出在展示前自动还原。

## ADDED Requirements

### Requirement: 所有 AI 外发路径必须经过脱敏网关
系统 SHALL 提供唯一的 AI 外发文本准备入口；单封总结、会话总结、AI 草稿（含用户输入的提示词与原邮件上下文）、收件箱摘要（分批与合并）、退订 LLM 增强，以及后续任何新增的 LLM 调用 MUST 只能通过该入口获取要发送的文本。脱敏启用时，进入 LLM 请求的主题、发件人显示名与地址、正文、用户提示词 MUST 已完成占位替换；LLM 出站请求体中 MUST 不出现任一被识别实体的原文。脱敏关闭时保持现有行为（仍受 `AppConfig.llm.enabled` 与首次告知约束），但 AI 设置面板与 AI 结果面板 MUST 显示"未脱敏"提示。

#### Scenario: 单封总结外发无原文实体
- **WHEN** 脱敏启用，用户对含姓名与手机号的邮件发起 AI 总结
- **THEN** 发往 LLM 的请求体中该姓名与手机号被 `[[PERSON_n]]` / `[[PHONE_n]]` 替换，主题同样脱敏，发件人显示名替换为 `[[PERSON_m]]`、地址替换为 `[[EMAIL_k]]@<原域名>`

#### Scenario: 用户提示词也脱敏
- **WHEN** 用户在 AI 草稿要点中输入 `请回复李四 13912345678`
- **THEN** 出站请求中的提示词为占位符形式，还原后草稿中显示原文

#### Scenario: 脱敏关闭时标注
- **WHEN** `deid.enabled=false` 且 AI 启用
- **THEN** AI 结果面板显示"本次未脱敏"提示，AI 设置面板脱敏区块显示关闭状态

#### Scenario: 用户提示词中的 URL
- **WHEN** 用户在 AI 草稿要点中粘贴 `请参考 https://wiki.corp.example.com/pages/1234`
- **THEN** 出站提示词为 `请参考 https://wiki.corp.example.com/[[URL_n]]`，生成草稿中还原为原链接

### Requirement: fail-closed
脱敏启用时，若脱敏服务不可达、超时、返回非 2xx、`protocol_version` 不兼容、或 health 报 `npu_active=false` 且用户未在设置中允许降级（默认不允许），系统 MUST 中止该 AI 任务并返回结构化错误 `DEID_UNAVAILABLE`（或 `DEID_PROTOCOL_MISMATCH` / `DEID_DEGRADED_REJECTED`），MUST 不向 LLM 发送任何文本，也不得回退为仅规则脱敏或明文。AI 任务状态 MUST 为 failed 并携带该错误码；前端提示服务未运行并给出到设置页的入口。

#### Scenario: 服务未启动
- **WHEN** 脱敏启用但本地服务未运行
- **THEN** AI 任务失败并返回 `DEID_UNAVAILABLE`，LLM 端点未收到任何请求

#### Scenario: 服务降级被拒
- **WHEN** 服务 health 报 `npu_active=false` 且设置 `allow_degraded=false`
- **THEN** AI 任务失败并返回 `DEID_DEGRADED_REJECTED`

### Requirement: 全局实体字典与稳定占位符
系统 SHALL 维护 app 级实体字典：以 `(kind, 归一化值)` 为键分配 kind 内单调递增编号，占位符形式为 `[[KIND_n]]`（如 `[[PERSON_3]]`；不使用尖括号，避免被模型当作 HTML 剔除）。同一实体在不同邮件、不同账户、不同 AI 任务中 MUST 得到同一占位符；归一化规则：邮箱小写、电话去分隔符、URL 去尾部 `/`、其余保留原文。字典 MUST 存于 mailbox SQLite（与邮件同等保护级别，随数据库加密），不写入日志、settings 或缓存文件。

#### Scenario: 跨邮件一致
- **WHEN** 会话总结包含 5 封提到同一人 `张三` 的邮件
- **THEN** 5 封邮件的脱敏文本中 `张三` 都为同一 `[[PERSON_n]]`

#### Scenario: 归一化合并
- **WHEN** 两封邮件分别含 `Alice@Example.com` 与 `alice@example.com`
- **THEN** 二者映射到同一 `[[EMAIL_n]]@example.com`

### Requirement: 语义保留式部分脱敏（邮箱、URL、发件人）
邮箱 MUST 只替换 `@` 之前的本地部分并保留域名，形式 `[[EMAIL_n]]@<domain>`；URL MUST 保留 `scheme://host[:port]`、把路径/查询/片段整体替换为 `[[URL_n]]`，形式 `scheme://host/[[URL_n]]`（原 URL 无路径时同样输出该形式）；发件人显示名 MUST 按 `PERSON` 处理，发件人地址按邮箱规则处理。上述占位符整体（含保留的域名/主机）作为一个可还原单元，还原 MUST 恢复为完整原文（含原路径、查询、原大小写）。

#### Scenario: 发件人保留域名
- **WHEN** 发件人为 `王五 <wangwu.hr@corp.example.com>`
- **THEN** 出站文本为 `[[PERSON_n]] <[[EMAIL_m]]@corp.example.com>`，还原后完整恢复

#### Scenario: URL 保留主机
- **WHEN** 正文含 `https://pay.example.com/invoice/8821?token=abc`
- **THEN** 出站文本为 `https://pay.example.com/[[URL_n]]`，模型仍能判断这是一个支付站点链接；还原后为原 URL

### Requirement: 同一邮件多处替换的连贯性与可逆性
一封邮件（组合文本）内的全部 span MUST 在单次操作中按偏移从后向前替换，span 互不重叠；同一实体多次出现 MUST 使用同一占位符；不同实体即使同类 MUST 编号不同；替换 MUST 不改动 span 之外的任何字符（含换行与标点）。系统 MUST 保证「替换 → 还原」对任意 span 集合恰好恢复原文（往返恒等）。发往 LLM 的 system prompt MUST 说明 `[[KIND_n]]` 为脱敏占位符、须原样保留且同号同实体。

#### Scenario: 多实体密集段落
- **WHEN** 正文一句话内含两个人名、一个手机号、一个邮箱与一个 URL
- **THEN** 出站文本中五处均被替换、其余字符逐字相同，两个人名编号不同；对该文本做还原得到与原文逐字相同的字符串

#### Scenario: 同实体多次出现
- **WHEN** `张三` 在同一邮件出现 4 次
- **THEN** 4 处均为同一 `[[PERSON_n]]`，还原后 4 处均恢复

### Requirement: 邮件级脱敏档案与缓存复用
系统 SHALL 为每封进入 AI 的邮件保存紧凑 span 档案：键为 `(message_id, 输入文本哈希)`，值含策略版本、模型版本与 `[start, end, entity_id]` 列表，不保存脱敏后文本副本。再次需要同一邮件同一输入文本时，若哈希命中且策略版本兼容，MUST 直接本地替换而不调用脱敏服务；策略/模型版本不兼容时 MUST 重新检测并覆盖档案。删除邮件、清空垃圾箱、删除账户时相关档案 MUST 级联删除。单封档案体积 MUST 与实体数线性相关、不含正文。

#### Scenario: 缓存命中不调服务
- **WHEN** 用户对同一邮件第二次发起 AI 总结且输入文本未变
- **THEN** 不向脱敏服务发请求，脱敏结果与首次一致

#### Scenario: 策略版本变化重检
- **WHEN** 服务升级导致 `policy_version` 变化
- **THEN** 下次 AI 任务重新调用服务并更新档案

#### Scenario: 删除级联
- **WHEN** 邮件被彻底删除
- **THEN** 其 `message_deid` 档案随之删除，实体字典条目保留

### Requirement: AI 输出自动还原
系统 SHALL 在 AI 任务结果落缓存与返回前端之前，把结果中出现的占位符还原为原文；还原范围 MUST 限定为本次任务输入中实际使用过的占位符集合，集合外的占位符（含格式相近的幻觉）原样保留。还原 MUST 容忍模型对占位符的轻微改写：大小写差异（`[[person_3]]`）、方括号内空白（`[[ PERSON_3 ]]`）、邮箱/URL 占位符保留部分的大小写变化；`[[EMAIL_n]]@domain` 与 `scheme://host/[[URL_n]]` 作为整体单元还原，若模型只保留了 `[[EMAIL_n]]` 而丢失域名部分也 MUST 能还原为完整邮箱。收件箱摘要的 `overview`、`items.title`、`items.detail` 与缓存文件 MUST 保存还原后的内容；退订增强结果的 `service_name` 与 `unsubscribe_url` 同样还原。

#### Scenario: 正常还原
- **WHEN** LLM 摘要返回 `请尽快回复 [[PERSON_3]] 关于 [[ORG_1]] 的报价，链接 https://pay.example.com/[[URL_2]]`
- **THEN** 用户看到的摘要为原姓名、机构名与完整原 URL

#### Scenario: 轻微改写仍还原
- **WHEN** LLM 输出 `[[ person_3 ]]` 且本次输入使用过 `[[PERSON_3]]`
- **THEN** 该处被还原为原姓名

#### Scenario: 幻觉占位符不还原
- **WHEN** 本次输入仅使用 `[[PERSON_3]]`，而 LLM 输出含 `[[PERSON_99]]`
- **THEN** `[[PERSON_99]]` 原样保留，不查字典

#### Scenario: 退订链接还原
- **WHEN** 退订增强的出站 payload 中链接为 `https://news.example.com/[[URL_5]]`，模型在 `unsubscribe_url` 返回同一占位形式
- **THEN** 结果中的 `unsubscribe_url` 为原完整链接，可直接用于退订

### Requirement: 脱敏设置与状态
系统 SHALL 提供 `deid_config_get` / `deid_config_set` / `deid_config_test` 命令与 AI 设置面板脱敏区块：`enabled`、`base_url`（默认 `http://127.0.0.1:8765`，MUST 为回环地址否则拒绝保存）、`timeout_secs`、`categories`、`min_score`、`allow_degraded`；Bearer token 写入 keyring app-level target `mailbox/<nil-uuid>/deid_token`，`get` 只返回 `has_token`。`test` MUST 调用服务 health 并用合成样本（不含用户邮件）调用 detect，返回 `reachable`、`npu_active`、`model_version`、`protocol_version`、检测样本命中数。启用脱敏且服务可达时，AI 设置面板与 AI 结果面板显示脱敏徽标。

#### Scenario: 非回环地址拒绝
- **WHEN** 用户填写 `http://192.168.1.10:8765`
- **THEN** 保存失败并提示只允许本机回环地址

#### Scenario: 连通性测试
- **WHEN** 用户点击"测试脱敏服务"
- **THEN** 显示可达状态、NPU 是否生效、模型版本，以及合成样本识别出的类别数；测试不发送任何用户邮件

### Requirement: 脱敏服务进程托管
交付物为两个独立 exe：`mailbox-app.exe` 与通用 `deid-server.exe`（非 mailbox 专有，可被其他应用复用），运行时不依赖 Python/uv/其他脚本。`deid.enabled` 时 mailbox-app MUST 自动拉起并托管 `deid-server.exe`（依次检查 `deid.server_path` 覆盖、`<app_exe>/deid/deid-server.exe`、`<app_exe>/deid-server.exe`），token 缺失时自动生成写入 keyring 共享 target；拉起后 health 仍不可达时按 fail-closed 返回 `DEID_*` 错误（retryable），绝不因托管失败退化为明文外发。`deid-server.exe` 无 `--config` 运行时 MUST 使用 exe 相对默认配置（`<exe>/models`、`<exe>/ort/`）并在 keyring 缺 token 时自动生成写入，保证双击即可独立运行。

#### Scenario: 服务未运行时 AI 任务自动拉起
- **WHEN** `deid.enabled=true` 且 deid-server 未运行，用户触发任意 AI 任务
- **THEN** mailbox-app 自动 spawn `deid-server.exe` 并仍按 fail-closed 返回 `DEID_UNAVAILABLE`（可重试）；服务就绪后重试成功，全程无明文外发

#### Scenario: 服务独立双击运行
- **WHEN** 用户直接双击 `deid-server.exe`（无 `--config`）
- **THEN** 服务按 `<exe>/models` + `<exe>/ort/` 自举，keyring 缺 token 时自动生成并写入共享 target，正常提供 `/v1/health` 与 `/v1/detect`

### Requirement: 数据与日志卫生
脱敏服务 token MUST 只存 keyring；实体字典与档案只存 SQLite；诊断日志（含 `runtime-diagnostics.jsonl`）MUST 只记录实体计数、缓存命中、耗时与错误码，不记录实体原文与占位映射。

#### Scenario: 诊断无明文
- **WHEN** 完成一次带脱敏的 AI 任务后检查诊断日志
- **THEN** 日志包含 `entities=N cache_hit=true/false latency_ms` 等字段，不含任何实体原文
