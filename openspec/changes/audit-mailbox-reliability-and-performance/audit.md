# Mailbox 审计：进一步优化空间

as_of: 2026-09-14；基线 HEAD：`566c66ad1cab49f7575318ea71d5dfe381683aaa`。开始时工作区干净。

结论：优先修复用户操作意图与实际结果不一致的问题，再优化大库清理和空闲调度。下列 11 项均有可定位代码证据，其中 2 项 P1、9 项 P2；优先级是本轮判断，不代表已发生生产事故。

本轮检查了前端撰写/列表/刷新/批量操作、原生同步/IDLE/自动总结、存储复制/索引/引用回收、单封操作 outbox 和定时发送调用链，并对照现有提案。不是逐文件全量证明，也不包含真实邮箱行为、视觉截图、全协议端到端、安全渗透或实机性能基准。没有读取用户邮件及凭据、没有发送或删除邮件。

## 发现与证据

所有代码路径相对于仓库根目录，行号取自上述基线。

| ID | 优先级 | 问题 | 主要证据 | 对应 capability |
| --- | --- | --- | --- | --- |
| A01 | P1 | 关闭引用选项仍发送原文 | `src/compose.tsx:229`、`src/compose.controller.ts:53,262,317`、`src/compose.payload.ts:26` | mail-composition |
| A02 | P1 | 单封本地操作与 outbox 非原子 | `crates/app/src/message/ops.rs:35,85,169`、`crates/storage/src/db_service.rs:68` | mail-organization |
| A03 | P2 | 本地复制件缺全文索引 | `crates/storage/src/store/messages_ingest.rs:225-305` | search |
| A04 | P2 | quiet 刷新抢占请求后加载状态卡住 | `src/App.messages.ts:71-86,179-184,365-368` | app-shell |
| A05 | P2 | quiet 合并保留已删除/移出邮件 | `src/App.messages.ts:95-104` | app-shell |
| A06 | P2 | 全部已读失败后 UI 不恢复且重复遍历 | `src/App.actions.ts:133-163` | mail-organization |
| A07 | P2 | 关闭自动同步未及时取消 IDLE | `crates/app/src/config_commands.rs:35-47`、`runtime/idle.rs:185-229`（后者位于 app/src） | sync-engine |
| A08 | P2 | IDLE 过期 due 触发每 5 秒全扫描 | `crates/app/src/runtime/loops.rs:39-90,130-133` | sync-engine |
| A09 | P2 | 关闭自动总结后排队任务仍外发 | `crates/app/src/ai/triage/summary_stage.rs:43-55`、`ai/jobs/exec.rs:100-106`（后者位于 app/src） | ai-triage |
| A10 | P2 | blob 回收逐候选重复全表检查 | `crates/storage/src/store/blobs.rs:10-58` | storage-maintenance |
| A11 | P2 | 定时发送后端缺少立即发送的校验 | `crates/app/src/message/compose_cmds.rs:12,28,122`、`message/compose/smtp.rs:24-63`（后者位于 app/src） | mail-composition |

### A01：引用选择未进入实际内容

回复/转发在 `src/App.composeActions.ts:29-38` 已把原文拼入 body。复选框仅更新 `includeQuotedText`，保存、发送和定时 payload 原样取 body，临时邮箱发送也直接取 body。取消勾选再发送仍带原文，可能外发用户不希望保留的内容。旧 mail-composition 规定引用位置，但未覆盖开关。验收必须检查实际 payload/MIME，不能只断言复选框视觉状态；不得用分隔符截断任意用户文本。

### A02：本地提交成功、入队失败的断裂窗口

move 先自动提交 UPDATE；copy 先提交独立复制事务；flags/pinned/labels 多次写入后再 INSERT outbox。`DbService.write_blocking` 串行执行闭包，不包事务。outbox 写入故障或进程在两步之间退出，可留下本地改变却无远端意图。已有批量 seen 路径 `messages_write.rs:83` 可作正确模式参考；现有 outbox 测试主要覆盖成功和权限分支。用测试库故障注入逐项证明本地和意图一起提交或回滚，批量成功项不受其他业务失败牵连。

### A03：复制后列表可见、搜索不可见

复制事务仅写 messages/attachments/labels，app `execute_message_copy` 也不补索引，无 SQL trigger 自动维护。稳定复现方式是复制已索引邮件到 local_only 文件夹，再限域搜索。启动补索引 `store/search_index.rs:133-190` 只用信封、body=snippet、附件名为空，即使重启也无法恢复原有完整正文/附件检索能力。应在复制提交中维护新 ID 的完整已有索引，并明确源未索引时的恢复边界。

### A04：过期响应被丢弃，loading 却无人清理

分页设置 loadingMore=true 后，原生同步完成触发 quiet 查询（`src/runtime/useNativeRuntimeSync.ts:31`），共同递增 listLoadSeq。旧分页 finally 因序号不同不清理，新 quiet 请求也不清理，于是入口持续禁用。同理初次前台加载可遗留 messagesLoading。需要分别管理请求所有权和视图代次，测试两种响应顺序、错误及切换文件夹。

### A05：并集不能代替权威对账

另一客户端删除邮件，后端 reconcile 删除本地记录（`crates/sync/src/imap/reconcile.rs:59-62`）；前端首屏查询不含该 ID，但 preserveLoaded 把所有旧 ID 又追加回去。还可能保留过期尾页标志，并令按数组长度分页偏移失真。不能反向采用“首屏未返回就删除”，否则误删已加载尾页；应对整个已加载窗口对账并保留仍有效的选中项与阅读内容。

### A06：全部已读的部分失败被乐观状态遮盖

操作前逐封 map 列表并扣徽标；failure_count>0 或异常仅报错，无回滚或权威刷新。混合只读/可写账户、存储错误均可触发；失败项看起来成功，可能漏处理邮件。对 U 封未读、N 条已加载邮件重复更新约 O(U×N)。改为集合更新并按失败明细收敛，网络结果不明时重新查询，不能整批回滚覆盖已成功或并发新状态。

### A07：关闭自动同步后 IDLE 仍等待

设置命令只落盘；IDLE 轮首检查配置，但 should_stop 只检查 cancel 与应用锁。无服务端事件时要等当前 25 分钟等待结束才读新配置。执行层另有自动同步校验，因此这里证明的是连接未及时停止，不声称关闭后仍成功收信。已有 IDLE 生命周期已要求及时取消，本次补接线及等待/退避/快速开关场景。另：AGENTS.md 写 10min 续约，旧 spec/代码为 25min，这是规范冲突，不自行把更换续约周期纳入本轮修复。

### A08：被抑制目标仍驱动空闲 I/O

惰性判定检查全部 due，读取配置与扫描所有账户/文件夹以后才过滤 IDLE Inbox。旧 Inbox due 过期后一直保留，导致每个 5 秒 tick 扫描，即便真正可执行目标均未到期。相对于 60 秒兜底，触发频率可约为 12 倍，这是由循环条件推导的频率，非实测 CPU/延迟。新验收应让 IDLE 持续跨过旧 due，并检查配置/DB 读取计数。

### A09：自动总结关闭仅影响下轮

一轮最多 100 封，任务等待信号量后只检查锁。共享总结核心重新读配置但只检查 LLM 总开关及隐私确认，不检查自动开关。设置写入只唤醒下一轮，因此 LLM 总开关保持启用时剩余候选仍继续调用。必须区分自动与手动来源；关闭后尚未开始请求的任务暂停，已发出的请求无法撤回，不能承诺撤回外发。旧 ai-triage 已有静态开关合同，本次补运行中转换。

### A10：清理成本随候选与库规模相乘

每个候选分别 COUNT messages.body_ref 与 attachments.blob_ref，最后才去重；当前 schema 未发现两列引用索引。维护 GC 最多 500 文件仍可能需要约 1000 次引用查询，删夹/purge/reconcile 同样受影响。风险为规模推断，尚未测量真实耗时。应去重、索引化或批式查询，并保持共享 blob、远端伪引用及在途写入保护。以合成 10 万级数据检查查询计划和清理预算，不能以减少查询文本行数证明性能。

### A11：定时后端可绕过附件上限和 active 检查

立即 compose_send 检查 active 并调用附件策略；compose_schedule 保存后，dispatch 重建草稿，smtp_send_for_account 只检查协议与只读收件人策略，没有等价 active/附件检查。前端 scheduleSend 已限制 25MB，故不是普通 UI 添加附件即可绕过；稳定边界是直接 IPC 提交超限计划，或排程后账户被停用/草稿被修改。排程创建与最终发送都应后端校验，失败保留草稿且不发网络请求。现有 scheduled 测试覆盖只读/重复认领，没有这两个差异场景。

## 验证、去重与范围

- 本轮实际运行 `pnpm test`：21 个测试文件、170 项通过，耗时 9.69 秒。该结果仅是当前前端回归基线，不能证明上述缺陷不存在或已修复。
- 未运行 Rust 全套、真实协议测试和大库性能测量；本轮未修改可执行代码，按项目文档例外未 rebuild release。实现阶段的必需检查见 tasks。
- `openspec list --specs` 为空；已有 7 个 changes，6 个任务表 complete、ai-auto-triage-pipeline 为 0/23。不能把任务勾选直接作为实现或真实验收证据。
- 本提案复用既有能力路径，新增明确的缺陷回归要求；不重新立项 session reuse、通知持久队列、脱敏网关或其他已有功能。
- 待后续小项：WAL checkpoint 的 busy 返回值可能被当成成功（`store/maintenance.rs:150-162` 与 `app/src/maintenance.rs:139`）；先作为候选，不计入上述 11 项或本次实现任务。
- 未开展纯视觉重设计；UI 结论只覆盖可观察的交互/状态正确性。尚未发现不等于全仓无其他问题。

## 2026-11-22 后续整改索引

后续整改以 [124 项编号台账](../../../docs/mailbox-audit-status.md) 为问题、实测证据与余项入口。[本变更提案](proposal.md) 定义范围，`specs/` 记录可验收的行为，[任务清单](tasks.md) 跟踪实施和验收。原始 11 项发现对应任务清单第 1 至 7 节，追加行为及验收见 [第 8 节](tasks.md#8-后续整改与验收)。各项验收按实际构建留档。Jev 相关整改按用户要求排除。

- 收信机制覆盖 OAuth 恢复、IMAP 目录发现的暂态错误，以及临时邮箱分页断流、锚点移动、旧编号复用和畸形页。POP3、JMAP 和 Exchange 的协议路由与正文身份由[协议修正变更](../restore-mail-protocol-routing/proposal.md)跟踪。各账户的原生回执及余项见编号台账。
- 临时邮箱全局管理入口已手动添加，提醒及本地存档关闭。普通邮箱可独立配置提醒且默认开启。行为见 [全局管理邮箱规格](specs/temp-email/spec.md) 和 [提醒规格](specs/notifications/spec.md)。
- 颜色对比度、未读标记、六档重要度以及全局邮箱窄窗布局见 [界面规格](specs/app-shell/spec.md)。长内容与实际 150% 缩放的同包原生复测单独跟踪。
- 单文件便携交付、普通启动无控制台、移动后的开机启动识别与去重在[便携发布变更](../portable-windows-release/proposal.md)跟踪。Windows 实际通知投递和点击由[便携任务 2.3](../portable-windows-release/tasks.md#2-windows-启动与通知)单独验收。

### A07、A09 后续原生复核

- IDLE 关闭后，旧实现会在连接实际退出前移除登记。快速重开可抢先登记另一条连接。修复后用正在等待 IMAP 问候和已进入 IDLE 的两条独立环回 TLS 场景验证，均只恢复一条连接。取消可中断连接准备和服务器等待，Inbox 随后恢复可调度。
- 自动总结最早在候选取得并发名额时读开关。后续还会等待正文、脱敏、共享模型名额和结构化输出回退。关闭后跳过待发请求的验收延伸到实际的 HTTP 派发边界。
- 台账第 102 项复核发现，应用锁在单封总结、会话总结等调用提交到共享模型队列之前检查。取得共享名额后，实际 HTTP 前的现行检查不会统一复核应用锁。该路径仍需通过隔离环回和真实原生锁状态验证，并禁止锁定后尚未发送的请求继续外发。

### A11 定时发送后续复核

- 账户停用等派发前拒绝会保留草稿，但旧恢复查询仍把它当作排程独占。明确未发送的记录现在可恢复原草稿和附件。有远端接受凭据或缺乏明确证据的中断记录继续保护。
- 双连接 SQLite 故障注入证实，旧实现会在终态写入冲突后提示错误状态。提示现跟随实际落库结果，冲突不影响后续到期任务处理。应用内弹条与发件箱统一中英文失败提示。
- 只读复审确认，已有定时任务可能在认领 `sending` 后、为本任务登记发送尝试前退出。超时回收会把记录统一改为 `needs_verification`。发件箱的核验操作只接发送尝试，只有已取消的定时任务可从该列表继续编辑。这条确定未发送的中断路径仍需可恢复，同时保留对旧版不明结果的保护。见任务 7.6。
- 旧代码能够在没有尝试记录的情况下发信，历史 `sending` 缺记录不能用来证明未发送。新版可区分的准备阶段需要持久证据。现存 `scheduled:<id>` 精确对应的尝试已明确失败时，也应能在排程终态未写成功后恢复草稿。回归需同时涵盖确定未发送、已接受、结果未知和同形旧记录。
- 正式窗口已验证失败通知与原草稿留存。失败任务的草稿恢复命令通过了原生 Rust 回归，但发件箱的直接编辑入口目前仅显示于已取消任务。任务 7.7 跟踪正式界面的可恢复判定和编辑入口。

### 第 53 项协议能力复核

以下依据当前生产调用链确认。实施和验收见[协议路由修正提案](../restore-mail-protocol-routing/proposal.md)。未执行真实发信、移动、删除或远端标记操作。

- 手动收信前端的单账户、全部账户及部分批处理入口仅放行 IMAP、Exchange 和临时邮箱。原生同步入口还包含 POP3 和 JMAP。验证需从按钮到原生入队覆盖两个协议，认证验证入口保持自己的协议条件。路径 `src/App.sync.ts`、`src/App.syncPass.ts`、`crates/app/src/sync_commands/sync_now.rs`。
- JMAP 同步连接和冷正文准备复用了会拒绝 JMAP 的 IMAP 配置入口。修正后使用已持久化的 JMAP 地址、代理与现有凭据流程，覆盖同步和 MIME 下载两条实际路径。路径 `crates/app/src/sync_commands/jmap_sync.rs`、`sync_commands/body.rs`、`sync_commands/creds.rs`。
- POP3 同步可以只存信封，冷正文却进入 IMAP 下载分支。验收需用 POP3 信封同步、UIDL 定位、RETR 下载及再次命中本地正文的同一封邮件。路径 `crates/app/src/sync_commands/parse.rs`、`sync_commands/body.rs`。
- Exchange 正文缓存把 `ews-item:` 引用替换为本地 blob，部分服务端操作仍从正文引用读取 ItemId。需要将远端身份独立于缓存持久化，并用读信前后相同的服务端身份验收标记、移动及删除准备环节。路径 `crates/app/src/sync_commands/body.rs`、`crates/app/src/outbox_worker/exec_ews_helpers.rs`、`crates/app/src/message/batch/helpers.rs`。
- 回复或转发 JMAP 邮件时，撰写器可能默认选中另一个可发信账号。来源本身无法发信时，验收应要求用户显式确认替代发件人。路径 `src/App.composeActions.ts`、`src/compose.controller.ts`。

原目录写入先校验账户策略，再乐观修改缓存。由于回放层仅支持 IMAP 建夹、改名及删除，非 IMAP 请求可能先更改本地目录或删掉缓存邮件，随后才被回放拒绝。实现已把能力门禁前移，保留 Exchange 换父、纯本地同级排序及订阅偏好，并补齐系统目录原生改名保护。验收见 [邮件组织规格](specs/mail-organization/spec.md) 和 [任务清单第 8 节](tasks.md#8-后续整改与验收)。

已订阅的本地专用目录原先会进入 IMAP 和 Exchange 同步范围。原生调度和执行现均排除本地专用目录，打开本地目录时的普通刷新改为账户范围。按远端路径发现目录时，冲突的旧本地记录保留目录 ID、父级与邮件，仅调整内部路径。相关验收见 [同步规格](specs/sync-engine/spec.md) 和 [整改台账](../../../docs/mailbox-audit-status.md)。

### 添加邮箱与正文闪烁回归

- 新账户准备阶段在同一 SQLite 事务内新增账户、服务器配置和初始身份。旧代码调用会再开事务的身份更新入口，回归测试复现 `cannot start a transaction within a transaction`。改用已有的身份插入入口后，新增记录完整可读，重复地址仍被拒绝。
- Chromium 合成邮件使用按 iframe 高度生效的媒体查询，修复前正文卡片宽度在 996 和 538 像素之间往返。检测到两种测量结果循环时保留较大的高度，避免重复切换。`pnpm test:mail-reader` 验证宽度稳定，并保留长正文滚动、图片延迟加载和沙箱检查。
- ARM64 标准构建 `237ed67c41274a80b6ede76297a48c1a` 已核对内嵌资源和二进制哈希。前端 437 项通过。隔离 WebView2 窗口可启动，调试端口未监听，账户 IPC 和截图原邮件的原生界面复测仍待验证。
