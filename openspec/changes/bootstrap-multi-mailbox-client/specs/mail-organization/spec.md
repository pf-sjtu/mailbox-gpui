## ADDED Requirements

### Requirement: 文件夹移动与复制
系统 SHALL 支持邮件在文件夹间移动与复制，操作 MUST 同步到服务端（IMAP MOVE/COPY，若服务端无 MOVE 则以 COPY+EXPUNGE 模拟），并在离线时排队。【P0】

当前阶段 SHALL 提供本地移动/复制状态更新和 outbox 入队。IMAP `MailBackend::move_message` 已接入真实远端执行：优先 `UID MOVE`，无 MOVE 时仅在服务端支持 UIDPLUS 的情况下使用 `UID COPY` + `UID STORE +FLAGS.SILENT (\Deleted)` + `UID EXPUNGE`；为避免误删同 mailbox 中其他已标记删除邮件，系统 MUST NOT 使用普通 `EXPUNGE` 作为兜底。由于当前 `async-imap` 未暴露 COPYUID，移动成功后本地清除旧 UID 映射并等待目标文件夹同步重建。离线 outbox 回放、目标不可写自动回滚和目标 UID 精确持久化仍在后续协议回放器完善。

#### Scenario: 移动邮件到自定义文件夹
- **WHEN** 用户将一封邮件移动到自定义文件夹
- **THEN** 本地与服务端均反映该移动，原文件夹不再出现该邮件

#### Scenario: 服务端不支持 MOVE 的兜底
- **WHEN** 服务端不支持 IMAP MOVE 扩展
- **THEN** 若服务端支持 UIDPLUS，系统以 COPY 到目标后对源标记 \Deleted 并对该 UID 执行 UID EXPUNGE 完成等效移动

#### Scenario: 服务端缺少安全移动能力
- **WHEN** 服务端既不支持 IMAP MOVE，也不支持 UIDPLUS
- **THEN** 系统拒绝执行服务端移动并返回能力不足错误，不使用普通 EXPUNGE 清理整个文件夹

#### Scenario: 离线移动排队
- **WHEN** 用户在离线状态下移动邮件
- **THEN** 系统本地立即反映移动并将操作入待同步队列，联网后回放，冲突时以服务端为准并通知用户

#### Scenario: 移动目标不可用
- **WHEN** 目标文件夹在服务端已被删除或不可写
- **THEN** 系统回滚本地移动并提示失败原因

### Requirement: 标志、标星与置顶同步
系统 SHALL 支持打标签、标星(\Flagged)、标记已读/未读(\Seen)与本地置顶。标准 IMAP 标志与自定义关键字 MUST 双向同步服务端（IMAP keywords / JMAP keywords，若协议支持）；置顶为本地视图概念，无须服务端支持。【P0】

当前阶段 SHALL 持久化 `\Seen` / `\Flagged` 本地缓存、本地置顶排序和本地标签集合，并将标准标志/标签变更写入 outbox。服务端 keyword 能力探测和不支持 PERMANENTFLAGS 时的 UI 提示后续接协议能力层。

#### Scenario: 标星同步服务端
- **WHEN** 用户对一封邮件标星
- **THEN** 该邮件在"星标"视图出现，\Flagged 标志同步至服务端

#### Scenario: 自定义关键字回退
- **WHEN** 用户使用自定义标签但服务端不支持 PERMANENTFLAGS 自定义关键字
- **THEN** 系统将该标签保留为本地标签并提示其不会同步到服务端

#### Scenario: 标志的服务端反向同步
- **WHEN** 另一端或网页端修改了某邮件的已读/标星状态
- **THEN** 系统在下次同步时拉取并更新本地状态，保持一致

#### Scenario: 置顶纯本地
- **WHEN** 用户置顶一封邮件
- **THEN** 该邮件在列表顶部固定显示，此状态仅本地保存，不写入服务端

### Requirement: 会话线程归并算法
系统 SHALL 将相关邮件聚合为会话线程，归并 MUST 优先依据 References/In-Reply-To 头构建引用链，缺失时回退到规范化主题（去除 Re:/Fwd: 等前缀）+ 参与者+时间窗启发式，并支持跨文件夹聚合。【P0】

当前阶段 SHALL 提供本地 `thread_id` 物化、主题归一化、按文件夹入口的平铺/会话切换、会话摘要分页和会话内邮件分页。由于现有同步信封尚未持久化 RFC Message-ID / References / In-Reply-To / Date，归并暂以账户 + 规范化主题 + 发件人地址生成稳定本地线程；完整引用链归并与时间窗防误并将在同步层补齐头字段后升级。

#### Scenario: 引用链聚合
- **WHEN** 收到一封带 In-Reply-To/References 指向已存在邮件的回复
- **THEN** 该回复与被引用邮件聚合为同一会话线程

#### Scenario: 缺失引用头的主题归并
- **WHEN** 回复邮件缺失 References/In-Reply-To，但主题为原主题加 Re: 前缀且参与者重叠
- **THEN** 系统按规范化主题+启发式将其归入对应会话，并避免把仅主题相同的无关邮件误并

#### Scenario: 跨文件夹会话聚合
- **WHEN** 同一会话的邮件分布在收件箱与已发送等不同文件夹
- **THEN** 会话视图 MUST 跨文件夹聚合展示完整往来

#### Scenario: 切换平铺/会话模式
- **WHEN** 用户在视图设置中关闭会话模式
- **THEN** 邮件以平铺时间线方式逐封展示

#### Scenario: 会话过大时的性能边界
- **WHEN** 单个会话邮件数超过阈值（默认 500 封）
- **THEN** 系统分批加载会话内邮件并默认折叠较早部分，避免一次性渲染卡顿

### Requirement: 批量操作
系统 SHALL 支持对多选邮件执行批量操作（已读/未读、删除、移动、打标、标垃圾），单次批量上限默认 1000 封，超限时分批提交并显示进度。【P0】

当前阶段 SHALL 提供 Tauri `message_batch` 命令，支持批量已读/未读、删除、移动、追加标签与标垃圾；每封邮件本地立即更新并单独写入 outbox，返回成功/失败计数与逐项错误。标垃圾当前实现为移动到同账户 Junk 文件夹并追加本地 `junk` 标签；服务端 `$Junk/$NotJunk` 训练、批量进度事件、取消和删除撤销窗口后续分别在 18.2 与 UI/worker 层补齐。只读账户（含公司邮箱）MUST 拒绝批量服务端写操作。

#### Scenario: 批量标记已读
- **WHEN** 用户多选若干未读邮件并执行"标记已读"
- **THEN** 所选邮件全部置为已读并同步服务端

#### Scenario: 批量操作部分失败
- **WHEN** 批量操作中部分邮件因服务端错误未能完成
- **THEN** 系统报告成功/失败计数，对失败项提供重试，已成功项不重复执行

#### Scenario: 超上限批量分批
- **WHEN** 用户选择的邮件数超过单次批量上限
- **THEN** 系统自动分批提交并展示总体进度，允许用户中途取消剩余批次

#### Scenario: 批量删除的撤销
- **WHEN** 用户批量删除后立即触发撤销
- **THEN** 系统在撤销窗口内（默认 10 秒）恢复被删邮件到原位置

### Requirement: 邮件撤回与服务端能力探测
系统 SHALL 在服务端支持的前提下提供邮件撤回（如腾讯/网易企业邮撤回协议），并 MUST 在撤回前探测目标账户/服务端是否具备撤回能力。【P2】

当前阶段 SHALL 提供 `message_recall_capability` 与 `message_recall` IPC：系统先检查账号写操作策略、撤回窗口和邮件是否位于 Sent 文件夹，再返回结构化 `unsupported` / `expired` / `blocked` 状态。由于 IMAP/SMTP 没有标准撤回能力，且当前未接入腾讯/网易等私有 provider 撤回协议，系统 MUST 不展示可执行撤回入口，也 MUST NOT 伪造撤回成功。

#### Scenario: 撤回已发送邮件
- **WHEN** 用户对一封支持撤回的已发送邮件在有效期内请求撤回
- **THEN** 系统调用服务端撤回接口并向用户反馈逐收件人的撤回结果

#### Scenario: 服务端能力探测
- **WHEN** 用户对某邮件请求撤回
- **THEN** 系统先探测该账户服务端是否支持撤回，仅在支持时展示撤回入口

#### Scenario: 不支持撤回的提示
- **WHEN** 邮件所在账户/服务端不支持撤回
- **THEN** 系统明确提示该邮件不可撤回，不提供误导性入口

#### Scenario: 超出撤回有效期
- **WHEN** 用户对已超过服务端撤回有效期的邮件请求撤回
- **THEN** 系统提示已超时无法撤回
