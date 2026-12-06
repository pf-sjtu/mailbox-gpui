## ADDED Requirements

### Requirement: 协议后端抽象
系统 SHALL 定义统一的协议后端抽象（trait），使文件夹列举、信封拉取、正文/附件拉取、标志变更、追加/移动/删除、发送等操作与具体协议解耦。后端 MUST 至少实现 IMAP 与 SMTP；POP3、JMAP、Exchange/EWS(Graph 优先) SHALL 作为可插拔后端按 roadmap 以同一接口接入。后端能力差异 MUST 通过能力查询(capability)暴露给上层，上层 MUST 对缺失能力优雅降级。【P0】

#### Scenario: 通过统一接口列举邮件
- **WHEN** 上层请求列举某文件夹邮件信封(envelope)
- **THEN** 无论账户底层为 IMAP 还是 JMAP，均通过同一后端接口返回结构一致的邮件信封列表

#### Scenario: 新增协议后端不影响上层
- **WHEN** 接入 JMAP 后端
- **THEN** 账户切换为 JMAP 后无需修改上层同步/UI 逻辑即可正常收发

#### Scenario: 能力缺失优雅降级
- **WHEN** 后端为 POP3（不支持服务端标志/多文件夹/CONDSTORE）
- **THEN** 上层经能力查询得知后退化为本地标志管理与单收件箱模型，不调用不支持的接口而报错

#### Scenario: POP3 以合成收件箱接入统一 trait
- **WHEN** POP3 后端通过统一 `MailBackend` 列举文件夹
- **THEN** 系统 SHALL 返回单个合成 `INBOX` 文件夹，`folders=none`、`flags=local_only`、`move_messages=none`、`push=poll`、`send=none`
- **AND** 系统 MUST 使用服务端 `UIDL` 派生稳定本地 `MessageId`，正文读取时通过 `UIDL` 反查 POP3 会话内序号
- **AND** SMTP 发送能力 MUST 由独立 SMTP 后端暴露，不得把 POP3 自身标记为可发送

### Requirement: IMAP 增量同步（UID 模型）
系统 SHALL 对每个 IMAP 文件夹基于 UIDVALIDITY + UIDNEXT 执行增量同步：以上次同步保存的 UIDNEXT 为起点用 `UID FETCH <last_uidnext>:*` 拉取新邮件，并周期性核对已知 UID 区间的存在性以发现服务端删除。每次 SELECT/EXAMINE 后 MUST 校验 UIDVALIDITY，变更则整文件夹缓存失效重建。单批 FETCH 的 UID 数量 MUST 设上限（建议 ≤ 500/批）以控制内存与超时。【P0】

#### Scenario: 仅拉取新邮件
- **WHEN** 文件夹自上次同步后新增 5 封邮件
- **THEN** 系统以 `UID FETCH <last_uidnext>:*` 仅拉取这 5 封，不重复下载已缓存邮件

#### Scenario: UIDVALIDITY 变更全量重建
- **WHEN** SELECT 返回的 UIDVALIDITY 与本地持久化值不一致
- **THEN** 系统判定该文件夹本地缓存失效，丢弃旧 UID 映射并触发安全的重新同步

#### Scenario: 服务端删除检测
- **WHEN** 服务端删除了若干已缓存邮件
- **THEN** 系统通过比对服务端 UID 集合（或 VANISHED 响应）发现缺失 UID 并在本地标记/移除，保持一致

#### Scenario: 大文件夹分批拉取
- **WHEN** 某文件夹一次性出现超过单批上限的新 UID
- **THEN** 系统分批 FETCH（每批 ≤ 500）逐步入库，单批失败可重试且不影响已入库批次

### Requirement: IMAP 标志与 CONDSTORE/QRESYNC 增量
系统 SHALL 在服务端支持 CONDSTORE 时持久化 HIGHESTMODSEQ，并以 `FETCH (FLAGS) (CHANGEDSINCE <modseq>)` 仅增量拉取标志变更；支持 QRESYNC 时 MUST 在 SELECT 时使用 `QRESYNC (UIDVALIDITY HIGHESTMODSEQ)` 一次性获取标志变更与 VANISHED 删除。不支持 CONDSTORE 的服务端 MUST 回退为周期性全量标志比对。【P1】

#### Scenario: CONDSTORE 增量标志同步
- **WHEN** 服务端支持 CONDSTORE 且若干邮件被在其他客户端标记已读
- **THEN** 系统以 CHANGEDSINCE 拉取仅变更的 FLAGS 并更新本地，不重拉全部标志

#### Scenario: QRESYNC 重连快速对账
- **WHEN** 服务端支持 QRESYNC 且客户端重新 SELECT 文件夹
- **THEN** 系统通过 QRESYNC 一次取回自上次 MODSEQ 以来的标志变更与 VANISHED 列表，快速对账

#### Scenario: 不支持 CONDSTORE 的回退
- **WHEN** 服务端不返回 CONDSTORE 能力
- **THEN** 系统回退为按周期全量比对标志，并降低该比对频率以控制开销

### Requirement: JMAP 状态增量同步
系统 SHALL 在 JMAP 后端基于 JMAP state 字符串执行增量同步：持久化每类对象(Mailbox/Email)的 state，通过 `Email/changes`、`Mailbox/changes` 拉取 created/updated/destroyed 增量。当服务端返回 `cannotCalculateChanges` 时，系统 MUST 回退为全量重新同步该对象集合。【P2】

读模型 MVP 阶段 SHALL 在 `crates/backends::jmap` 提供 JMAP Mail 基础件（请求/响应 JSON 契约、`Mailbox/get`、`Email/query`、`Email/get`、`Mailbox/changes`、`Email/changes` 解析、capability 模型、确定性本地 UUID 派生），并在 `crates/sync::jmap` + storage 落地 state 持久化与增量落库：账户级 `Email`/`Mailbox` state 存 `jmap_account_states`，email id 映射存 `jmap_message_ids`，信封+映射+state 在 `commit_jmap_envelope_batch` 单事务内提交，确保不出现「游标已前移但邮件未入库」。该基础件 MUST 使用 RFC 8620 的三元数组 `methodCalls` / `methodResponses` 表示法。blob 正文下载、`Email/set` 标志/移动写回、`EmailSubmission/set` 发送在后续子任务接入。

#### Scenario: JMAP 增量拉取变更
- **WHEN** JMAP 账户自上次同步后有新邮件与标志变更
- **THEN** 系统以持久化的 state 调用 `Email/changes` 取回 created/updated/destroyed 并应用到本地

#### Scenario: state 不可计算回退全量
- **WHEN** `Email/changes` 返回 `cannotCalculateChanges`
- **THEN** 系统丢弃旧 state 并对该文件夹/账户执行一次全量重新同步

#### Scenario: JMAP 方法调用使用标准三元数组
- **WHEN** JMAP 后端构造 `Mailbox/get`、`Email/query`、`Email/get` 或 changes 请求
- **THEN** `methodCalls` MUST 序列化为 `[methodName, arguments, callId]` 三元数组
- **AND** 响应解析 MUST 按 `methodResponses` 的 `[methodName, arguments, callId]` 三元数组匹配 call id

#### Scenario: JMAP state 与邮件数据原子提交
- **WHEN** JMAP 增量同步把 created/updated 邮件入库并前移 `Email` state
- **THEN** 信封、`jmap_message_ids` 映射与 `jmap_account_states` 的新 state MUST 在同一事务内提交
- **AND** 全量同步 MUST 在所有分页落库完成后才持久化 `Email` state，崩溃后未完成的分页以未前移的 state 触发重新全量

### Requirement: 同步游标持久化与断点续传
系统 SHALL 为每个账户文件夹持久化同步游标（IMAP: UIDVALIDITY/UIDNEXT/HIGHESTMODSEQ；JMAP: state）。游标写入 MUST 与对应邮件数据入库在同一事务内提交，确保崩溃后不出现「游标已前移但邮件未入库」的丢邮件状态。重启后系统 MUST 从持久化游标续传。【P0】

#### Scenario: 断点续传
- **WHEN** 同步进行中应用被关闭后重启
- **THEN** 系统从持久化的同步游标继续，不从头重新同步

#### Scenario: 游标与数据原子提交
- **WHEN** 一批邮件入库后、游标更新前应用崩溃
- **THEN** 由于二者在同一事务，未提交的批次回滚，重启后从上一个已提交游标重拉，无邮件丢失

### Requirement: IMAP IDLE 实时推送
系统 SHALL 通过 IMAP IDLE 维持长连接接收新邮件实时推送，收到 EXISTS/EXPUNGE 通知后 MUST 触发对应文件夹增量同步。每条 IDLE 连接 MUST 在 ≤ 29 分钟（RFC 推荐上限内）主动重发 DONE/IDLE 续约以避免服务端 30 分钟空闲断开；建议续约周期 ≤ 10 分钟。【P0】

#### Scenario: IDLE 推送新邮件
- **WHEN** 服务端支持 IDLE 且收到新邮件
- **THEN** 系统经 IDLE 收到 EXISTS 通知并即时触发该文件夹增量同步，无需等待轮询周期

#### Scenario: IDLE 续约防空闲断开
- **WHEN** IDLE 持续空闲接近服务端超时阈值
- **THEN** 系统在 ≤ 10 分钟周期内主动 DONE 后重新 IDLE 续约，保持长连接存活

#### Scenario: 单连接监听单文件夹约束
- **WHEN** 一个账户需对多个文件夹保持 IDLE
- **THEN** 系统为关键文件夹（如收件箱）分配 IDLE 连接，非关键文件夹改用轮询，受连接池上限约束

### Requirement: IDLE 断线重连与退避
系统 SHALL 在 IDLE 长连接因网络中断、服务端关闭或超时断开时自动重连，采用指数退避：初始 1 秒，每次翻倍，上限 ≤ 300 秒，并叠加 ±20% 抖动避免重连风暴。退避重连期间系统 MUST 启用 fake-idle 轮询（周期建议 60～300 秒）兜底以不漏邮件。网络恢复后退避计时 MUST 重置。【P0】

#### Scenario: 断线重连退避
- **WHEN** IDLE 长连接因网络中断
- **THEN** 系统以 1s→2s→4s…（上限 300s，带抖动）指数退避重试重连

#### Scenario: 退避期 fake-idle 兜底
- **WHEN** 处于重连退避等待期
- **THEN** 系统以 60～300 秒周期轮询检查新邮件，保证退避期间不漏邮件

#### Scenario: 不支持 IDLE 回退轮询
- **WHEN** 服务端不返回 IDLE 能力
- **THEN** 系统对该账户直接采用 fake-idle 周期轮询，周期可配置

#### Scenario: 恢复后退避重置
- **WHEN** 重连成功并恢复 IDLE
- **THEN** 系统将退避计时重置为初始值并停止 fake-idle 轮询

### Requirement: 本地存储三分层数据层
系统 SHALL 将邮件元数据(信封/标志/文件夹/账户/UID 映射)存入 SQLite，正文与附件以 blob/文件方式分离存储，全文索引以 FTS5(jieba-rs 中文分词)独立维护。列表查询 MUST 不加载正文 blob。存储层 MUST 支撑设计目标百万级邮件下的高效分页列表与检索。【P0】

#### Scenario: 元数据与正文分离存储
- **WHEN** 一封含大附件的邮件被同步
- **THEN** 其信封元数据写入 SQLite，正文与附件 blob 单独存储，列表查询不加载正文 blob

#### Scenario: 海量邮件列表性能
- **WHEN** 某文件夹本地缓存达到十万级邮件
- **THEN** 邮件列表分页加载与滚动保持流畅，单页查询走索引、不一次性加载全部正文

#### Scenario: FTS5 索引与正文同步
- **WHEN** 邮件正文入库或被删除
- **THEN** FTS5 索引相应建立或移除，索引与正文保持一致，不残留孤儿索引项

### Requirement: 单文件夹缓存上限与正文按需拉取
系统 SHALL 对单文件夹的信封缓存深度与正文/附件本地缓存设置可配置上限，默认仅缓存近期信封（建议默认信封缓存上限可配，正文按需拉取与 LRU 回收）。超过上限的旧正文 blob MUST 可被回收（保留元数据），用户再次打开时按需重新拉取。【P1】

#### Scenario: 信封优先正文按需
- **WHEN** 首次同步一个含数万邮件的文件夹
- **THEN** 系统优先拉取信封元数据建列表，正文与附件在用户打开邮件时按需拉取

#### Scenario: 正文 blob LRU 回收
- **WHEN** 本地正文缓存超过配置上限
- **THEN** 系统按 LRU 回收最久未访问的正文/附件 blob，保留信封元数据，列表不受影响

#### Scenario: 回收后重新拉取
- **WHEN** 用户打开一封正文已被回收的邮件
- **THEN** 系统按需重新从服务端拉取正文并展示，必要时再次缓存

### Requirement: 离线访问与待发操作队列
系统 SHALL 支持离线访问已缓存邮件，并将离线状态下的用户操作（标记已读/未读、加星、删除、移动、发送）记入持久化待发队列，恢复联网后按序自动回放到服务端。队列 MUST 持久化跨重启，回放 MUST 幂等以容忍重复执行。【P1】

#### Scenario: 离线阅读已缓存邮件
- **WHEN** 设备断网且用户打开已缓存邮件
- **THEN** 邮件正文与附件可正常查看（若已缓存）

#### Scenario: 离线操作联网后回放
- **WHEN** 用户离线时将某邮件标记已读并删除另一封，随后恢复联网
- **THEN** 系统将这些操作按序回放同步到服务端，状态最终一致

#### Scenario: 回放幂等
- **WHEN** 某队列操作回放后未收到确认即断开，重连后重试
- **THEN** 重复回放不产生副作用（如重复移动/重复发送），最终状态唯一

### Requirement: 离线队列冲突解决
系统 SHALL 在回放待发操作时检测与服务端的冲突（目标邮件已被服务端删除/移动、UID 失效、远端同字段已变更），并按既定策略解决。删除/移动目标已不存在 MUST 视为该操作已达成（吞掉）；标志类冲突 MUST 以「用户显式操作优先」合并；不可调和的冲突 MUST 上报而非静默丢弃。【P1】

#### Scenario: 目标邮件已被远端删除
- **WHEN** 回放「移动某邮件」时该邮件已在服务端被删除
- **THEN** 系统将该操作视为无需执行并从队列移除，不报错

#### Scenario: 标志冲突合并
- **WHEN** 离线期间用户标记某邮件已读，但服务端侧已被标记为未读
- **THEN** 系统以用户的显式离线操作为准合并为已读

#### Scenario: 不可调和冲突上报
- **WHEN** 回放发生无法自动解决的冲突
- **THEN** 系统保留该队列项并向用户上报冲突详情，不静默丢弃用户操作

### Requirement: 多账户并发同步与连接池
系统 SHALL 管理多账户并发同步与每账户连接池，限制全局与单账户的并发连接数（建议单账户活跃 IMAP 连接 ≤ 5，全局并发同步任务设上限），优先同步当前查看的活跃文件夹。连接 MUST 复用、空闲超时(建议 ≤ 5 分钟)后回收，防止连接耗尽。【P1】

#### Scenario: 多账户并发同步受控
- **WHEN** 同时有多个账户需要同步
- **THEN** 系统在受控并发数内调度，避免连接耗尽，当前查看的收件箱优先

#### Scenario: 连接复用与空闲回收
- **WHEN** 同步任务完成后短期无新任务
- **THEN** 连接进入池中复用，超过空闲超时（≤ 5 分钟）后被回收关闭

#### Scenario: 达到连接上限排队
- **WHEN** 待执行同步任务数超过连接池上限
- **THEN** 超额任务进入队列等待空闲连接，按优先级（活跃文件夹优先）出队，不无限创建连接

### Requirement: 同步错误分类与重试上报
系统 SHALL 对同步与收发错误进行分类（网络/连接错误、鉴权错误、协议/解析错误、服务端限流、客户端 bug），并按类别采取策略：网络与限流类 MUST 退避重试（限流类尊重服务端退避提示、指数退避上限 ≤ 300 秒）；鉴权类 MUST 停止重试并触发重新授权流程；连续失败超过阈值(建议 5 次)后 MUST 向用户上报账户同步异常状态。【P1】

#### Scenario: 临时网络错误退避重试
- **WHEN** 某账户同步因临时网络错误失败
- **THEN** 系统按指数退避（上限 300s）重试，恢复后继续同步

#### Scenario: 服务端限流尊重退避
- **WHEN** 服务端返回限流响应（如频率超限）
- **THEN** 系统降低请求频率并按服务端提示或退避策略延后重试，不加剧限流

#### Scenario: 鉴权错误不盲目重试
- **WHEN** 同步因鉴权失败（token/授权码失效）
- **THEN** 系统停止重试并触发重新授权/重新登录流程，标记账户需处理

#### Scenario: 连续失败上报
- **WHEN** 某账户同步连续失败超过阈值（建议 5 次）
- **THEN** 系统向用户上报该账户同步异常状态及错误类别，便于用户干预

### Requirement: 同步状态机与状态可见性
系统 SHALL 以明确的同步状态机管理每个账户/文件夹的同步生命周期（Idle/空闲 → Connecting/连接 → Syncing/同步 → Idling/IDLE 监听 → Backoff/退避 → Error/错误），状态转换 MUST 可被 UI 订阅展示。系统 MUST 向上层发出同步进度与状态事件（开始/进度/完成/失败），并避免同一文件夹的并发重复同步。【P1】

#### Scenario: 状态对 UI 可见
- **WHEN** 某账户正在同步
- **THEN** 系统发出同步中状态事件，UI 可展示该账户/文件夹处于同步进度

#### Scenario: 防止重复并发同步
- **WHEN** 一个文件夹的同步尚未完成时又被触发同步
- **THEN** 系统合并或忽略重复触发，不对同一文件夹并发跑多份同步

#### Scenario: 进入错误状态可恢复
- **WHEN** 同步进入 Error 状态后网络恢复或用户重新授权
- **THEN** 状态机从 Error 经 Backoff/Connecting 恢复到正常同步流程
