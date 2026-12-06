# Mailbox 实现参考

常驻规则见 [项目 AGENTS.md](../AGENTS.md)。按所改模块查阅本页。接口字段以当前实现和契约测试为准，历史进度见 [OpenSpec](../openspec/) 与 [整改台账](mailbox-audit-status.md)。

## 同步调度与网络许可

- `runtime` 是唯一自动收信调度者。每账户最多一个自动任务，Inbox 优先，入队与实际开始计时分离，完成后再计算到期时间。同账户已到期的文件夹合并为 `folder_ids`，IMAP 批次复用一条已认证会话。
- 普通文件夹成功间隔为 `max(10min, poll_interval)`，不短于 Inbox。认证失败固定 60 分钟退避。低优先级错误不得持续短周期重入队。调度器空闲时不读配置和数据库，60 秒兜底全扫。
- `runtime::sync_budget_for` 用每夹 `FOLDER_SYNC_TIMEOUT`、`SYNC_BUDGET_BASE` 和 `SYNC_BUDGET_MAX` 计算批次预算。预算耗尽时停止开始新夹。`write_batch_due` 对未执行或超预算文件夹使用 15 秒 `DEFERRED_FOLDER_DELAY` 续跑，不增加失败次数。
- 后台收信、outbox 和 AI 正文阶段使用 `acquire_account` 与 6 路 `acquire_network_background`，阅读器与重新验证用独立账户 lane 和 2 路 `acquire_foreground`。AI 正文按 `BODY_BATCH_SIZE` 获取和释放。单账户可能同时占用前台、后台、IDLE 三条连接，调整前先核实服务商上限。
- `runtime::idle` 在 IMAP Inbox 成功后可建立 IDLE，每 10 分钟续约。失败指数退避，连续失败或不支持时进入 30 分钟轮询冷却。IDLE 活跃时抑制本账户 Inbox 轮询，关闭自动同步、锁定或删除账户时立即取消。
- `RunSnapshot.scope` 与 `inbox_status` 分开表达 Inbox 和其他文件夹，先落账户状态，再通过 `AppHost` 广播 `AppEvent::SyncCompleted`。同步故障分类与重试在 `crates/sync::retry`，使用 `SyncFailureReport`。
- `crates/sync` 编排协议与本地 UUID。IMAP 通过 storage UID 映射寻址。后端以 `BODY.PEEK` 读取正文。普通附件通过 `attachment_index` 和 `message_attachment_get` 按需加载。

接口和诊断见 [同步接口](api/sync.md) 与 [工程流程](engineering-workflow.md#真实配置与隔离验收)。

## 账户、协议与文件夹

- `account_server_configs` 存放非敏感登录名。发信必须优先使用持久化的 SMTP 用户名。历史缺配置的 IMAP/SMTP 账户走 `load_or_infer_server_config` 和 `ProviderCatalog`。JMAP 和 Exchange 按各自的端点配置分流。
- `account_revalidate` 负责账户实际协议验证。IMAP OAuth 用 XOAUTH2，SMTP 用 lettre XOAUTH2。自动同步、读取和重新验证复用现有凭据刷新及接入记录。仅有旧 access token 的测试结果须与正常续期路径区分。
- 代理的非敏感字段在 SQLite，密码用 `CredentialKind::ProxyPassword`，前端只收到 `has_password`。`AccountProxyConfig::proxy_url` 负责 userinfo 转义，HTTP 代理与 SOCKS 使用现有构造器和错误分类。
- POP3 后端为 `crates/backends::pop3`，只轮询一个合成 Inbox，提供本地标志。UIDL 定位与获取正文应在同一连接。SMTP 发送由独立的 `SmtpBackend` 处理。
- IMAP 优先用 `UID MOVE`。缺 MOVE 时须具备 UIDPLUS 才可用 `UID COPY`、`UID STORE \Deleted` 和 `UID EXPUNGE`。禁止普通 `EXPUNGE` 回退。移动后清理旧 UID 映射，从目标文件夹同步重建。
- 本地文件夹元数据用 `folder_list`、`folder_upsert`、`folder_set_subscription` 和 `folder_set_special_use`。IMAP 的完整列表记录 SPECIAL-USE 或 XLIST 角色证据。服务器未报告任何角色时，按实际分隔符只检查根目录与 INBOX 的直接子级名称。历史 IMAP 数据刷新列表后才能清空。IMAP modified UTF-7 在展示和名称回退时解码，`folders.path` 保留线协议形态。
- IMAP 按完整 LIST 的逐条分隔符和原始路径构建树，目录、父级、角色和层级证据同事务提交。新建、重命名和改层级沿用目标命名空间的已存分隔符，改层级保留原路径中已编码的叶名。重命名及改层级的本地改动和 outbox 意图同事务提交，路径级联及回滚仅触及同命名空间的子孙。旧库完成文件夹同步后可获得分隔符。本地同级排序无需层级证据。
- 目录创建、删除、改名、订阅和配额使用协议实际能力。服务端操作前先校验目标和目录能力，纯本地目录排除出远端收信范围。未接通能力时给出明确状态。
- JMAP 使用自身邮箱、邮件状态和标志模型。Exchange 服务端 ItemId 独立于正文缓存。不要把 Graph、EWS、JMAP 的标识或能力相互替代。
- Exchange 附件及 CID 图片按需通过 EWS 获取完整 MIME。历史仅正文缓存重开时依据附件标志或 CID 引用补取，失败保留已有正文。图片原文件和普通附件均使用 MIME 部件下标保存。
- Exchange 的 `FindItem` 和 `SyncFolderItems` 请求尝试读取 `item:Preview`。服务端拒绝该属性时按操作回退，原样重试当前页。写入前滤除图片占位和乱码预览。打开已缓存邮件时，使用本地原始 MIME 重解码，并在 ItemId 和缓存引用仍匹配时更新损坏摘要及对应全文索引。

详见 [账户接口](api/accounts.md)、[协议路由变更](../openspec/changes/restore-mail-protocol-routing/proposal.md) 和 [原生生命周期](reliability-implementation.md)。

## 存储、组织与搜索

- 统一收件箱使用 `message_list_unified_inbox`，分页聚合 Inbox 信封。未读徽标用账户和文件夹计数。会话用本地 `thread_id`，通过 `message_list_folder` 的平铺或会话模式及 `message_list_thread` 读取。线程归并复用已有 RFC 头字段和引用索引。
- 待发与待写操作在 `outbox_operations`。单封移动、复制与标志修改在事务中同时提交本地效果和需要的 outbox 意图。回放失败保留记录与 `last_error_json`。置顶只影响本地排序。`message_batch` 分 writer jobs 并返回逐项结果。只读账户不能执行远端写操作。
- 删除或逐出之前收集引用，删行后经 `filter_orphaned_blob_refs` 判断，再交给 `BlobStore::delete_refs`。保留共享引用、年龄和 inflight 保护。正文配额 `storage.body_cache_max_bytes` 默认 2 GiB，0 表示禁用配额。仅逐出可远端重取的 IMAP 正文缓存，保护本地唯一、置顶、保留和待操作邮件。
- `database_encryption_status` 和 `database_encryption_set` 管理 SQLCipher 状态，缺少支持时返回 `SQLCIPHER_UNAVAILABLE`。数据库口令和应用锁口令分别使用 `CredentialKind::DbPassphrase`、`CredentialKind::AppLock` 的应用级目标。锁定状态下 UI 隐藏邮件内容。
- 明文 blob 写入为 Zstd，读取兼容 `MBX1` 密文、`MBXZ\x01` 和历史明文。附件按需通过 Rust 服务读取有界二进制内容或流式保存。读取权限、认证和输出原子发布由对应附件入口负责。
- 邮件列表按页从 SQLite 补充空摘要项的首个非内嵌附件名。附件另存为保留同名目标文件，系统打开使用独立临时目录，在锁定或进程正常退出时回收。
- 垃圾邮件和已删除文件夹支持服务器级清空。IMAP 写前重新 LIST 并校验已知 UIDVALIDITY。EWS 使用内置路径或用户指定的 FolderId 执行 EmptyFolder，并保留子文件夹。执行前用 GetFolder 核对指定文件夹的原名和根目录位置。远端确认成功后分批清理本机缓存。JMAP 及纯本地路径需要用户显式指定，并按确认时冻结的本机范围清理。
- 邮件移动将来源文件夹与 outbox 意图一同写入。服务器明确拒绝时，失败记录和本地归位在同一事务提交。若已有更新的移动，本次失败不覆盖该移动。远端结果不明时继续等待核验。
- `search_message_results_advanced` 和 `search_query` 从信封主题及摘要生成结构化高亮 span。正文命中字段从当前页的索引列计算，列表查询不批量读正文 blob。`upsert_search_document_full` 处理收件人、正文、附件名并保留已有字段。schema v54 的 `search_index` 只保存 FTS 词项及位置，列数据压缩在 `search_message_rows`。旧库后台按持久游标搬迁，分批复用当前数据库中的空间。
- v54 搜索迁移完成后，空闲维护先合并 FTS 段，再用专用连接执行可中断的 VACUUM 和 WAL 截断。带密钥的连接使用内存临时存储，VACUUM 的 VFS 拒绝临时文件打开请求。明文连接的临时文件位于数据库旁的独立目录。维护完成或中断后清理所创建的目录并恢复连接设置。载荷修复逐条提交，失败条目留队，后续条目继续处理。
- 高级搜索支持 `from:`、`to:`、`subject:`、`filename:`、`has:attachment`、`is:unread|read|flagged|starred`、`after:`、`before:`、`newer_than:`、`older_than:`、引号短语、`OR`、排除条件、`in:` 和 `account:`。范围名称匹配相应 ID，再与当前作用域相交。同名结果全部保留。中文组合显式使用空格，例如 `六月 发票`。`to:` 依赖已有收件人索引。完整地址头的历史覆盖以实测为准。
- 快筛、分类和稍后提醒条件与搜索表达式一起进入 SQL，命中计数、第一页及续页共用相同过滤。高级面板的「其他条件」显示并保留 OR 组、普通含冒号词和未识别运算符等片段。旧索引回退的相关度请求按接收时间倒序显示。
- `in:` 支持导航显示名和带父级的消歧名。相邻全文词和短语可用 `OR` 组合，带引号的排除短语要求连续匹配。引号内用 `""` 输入字面引号、用 `\\` 输入字面反斜杠。引号未闭合时诊断并略过同一个空白分隔片段，继续解析后面的条件。高级面板回填最后一个有效标量条件，保留多个范围条件以及其余未编辑条件。
- 文件夹与搜索默认按有效邮件时间倒序，置顶区保留时间排序。续页游标与排序字段一致，两个排序偏好分别本地保存。邮件时间优先用服务端接收时间，其次邮件头时间。迁移和启动修复使用批次、稳定游标和预算。未知日期不能用常规入库时间伪装成邮件日期。版本号以 `crates/storage/src/lib.rs` 的 `SCHEMA_VERSION` 为准。
- 旧索引 LIKE 回退使用正式分页游标和同口径命中数。后台刷新按当前排序重读已加载范围，一起更新末行游标。历史日期回填预算耗尽后保留游标并继续下一轮，日志记录本次累计更新量和剩余状态。

查询方式见 [搜索接口](api/search.md)。回归条件见 [审计变更](../openspec/changes/audit-mailbox-reliability-and-performance/tasks.md)。

## 撰写、待发与规则

- GPUI 撰写工作区先保存再切换。失败保留当前会话。切换邮件来源时隔离编辑状态和旧异步响应。
- `compose_save_draft` 保存原始内容。`DraftAutosavePolicy` 控制自动保存。`AppendDraft` 走 outbox，遵守只读策略。签名模板存 `signatures`，身份默认签名由 `identities.signature_id` 引用，后端统一追加。定时快照保存最终内容，执行时不重复加签名。
- `scheduled_sends` 由原生 worker 扫描到期任务。认领、发送尝试、服务端结果和本地收尾按持久状态分别处理。结果不明保留待核验，不自动重发。失败草稿恢复须由后端确认当前尝试可恢复。
- 附件使用撰写入口支持的 DTO。成功保存 Sent 副本时同步维护附件 blob、metadata 与搜索索引。直发执行 `LargeAttachmentPolicy`，超限提示与实际可用的上传能力匹配。
- 发出已读回执请求须由用户显式勾选，写 `Disposition-Notification-To`。收到 MDN 请求时默认每次询问。撤回能力按 `message_recall_capability` 的结构化结果展示。
- 模板使用 `mail_templates` 和 `render_mail_template`，保留未知 `{{变量}}` 并返回未解决项。`compose_bulk_single_plan` 对每个收件人生成单 To、空 Cc/Bcc 的计划。批量执行要能逐收件人记录状态和重试。
- `evaluate_sender` 处理账户及全局黑白名单，黑名单优先，域名包含子域。垃圾标记和移动复用原有 outbox 策略。服务端反垃圾头用于展示和判定证据。
- `apply_rules` 与 `rules_preview` 共用规则语义。规则存 `mail_rules`，按优先级和 `stop_after_match` 执行。Sieve 由 `compile_rules_to_sieve` 生成，发布须确认服务器能力。转发遵守账户策略、防重复发送和重试约束。

## 通知、托盘与临时邮箱

- 新邮件意图持久化到 `notification_intents`，由原生 dispatcher 消费。`NOTIFICATION_WAKE` 事件唤醒，30 秒兜底。只有符合实时新投递条件的 Inbox 产生提醒。识别历史 Inbox 时处理 `special_use=NULL`。历史同步和 Sent、Drafts、Junk 不作新邮件提醒。
- `notification_preferences` 用空 `folder_id` 表示账户默认值。文件夹覆盖必须属于同账户。模式为 `off`、`banner`、`count_only`，缺省为 `banner + sound=true`。
- `do_not_disturb_schedule` 按本地一天的分钟数表示，可跨午夜。VIP 判断走 `notification_new_mail_decision`，同账户且未删除的 `vip=true` 联系人匹配发件人。`suppress_vip` 控制是否拦截 VIP。禁止在免打扰结束后重放历史通知。
- GPUI 宿主通过 `AppHost` 对接 `crates/service/src/tray.rs`，按需创建原生主窗，回收前核对隐藏工作区代次。单实例唤醒使用 `runtime::locks`。Windows 通知使用稳定应用身份，移动程序后只修复可确认的自管登记。
- `crates/backends::tempmail` 对接 Worker，JWT 进 keyring。普通地址按账户独立配置，收发和归档要保护远端编号复用以及本地续扫。全局管理邮箱是手动只读浏览，分页从远端读取，提醒和本地存档关闭。
- 临时邮箱验证码和链接来自 `metadata.ai_extract`，需兼容对象和 JSON 字符串。对服务端地址补充信息时保留本地状态和已有地址。

通知契约见 [通知接口](api/notifications.md)；交付与构建门禁见 [Windows 构建、发布与验收](engineering-workflow.md)，历史便携版验收记录见 [便携发布 OpenSpec](../openspec/changes/portable-windows-release/tasks.md)。

## 前端与管理功能

- 主界面由 `crates/gpui-app` 的导航、列表和工作区组成，窗口窄时切换至单栏。各视图调用进程内 Rust 应用服务，后台事件合并到当前工作区。
- `state/folder_presentation.rs` 提供友好名称和必要的父级名。协议路径和真实 ID 用于服务调用。列表分页读取信封并按可见窗口渲染。
- `actions.rs` 维护统一快捷键路由，输入与中文 IME 阻断单键快捷键。邮件列表支持键盘焦点、选择与批处理。
- 删除语义按所在文件夹区分：废纸篓内删除即永久删除（需确认，本地+远端 Delete 意图同事务），其它位置删除为可恢复的移入废纸篓；同夹移动视为成功空操作，不写 outbox。
- 视觉依据为 [DESIGN.md](../DESIGN.md)。组件从 `theme.rs` 读取 `MailboxTheme` 的语义 token。未读、已读、选中和重要度在不同主题保持清晰层级。中英文案通过 `i18n.rs` 和 `catalog.json` 管理。
- `html_view/` 解析 HTML5 并用白名单 AST 渲染，默认阻断远图，支持暗色适配和原始浅底。外链打开前确认域名。复杂邮件的系统浏览器安全预览使用随机临时文件和严格 CSP，锁定与退出时回收。
- 联系人用 `ContactRecord` 聚合地址和电话，地址小写并去 `+tag` 做唯一匹配。自动补全走 `recipient_autocomplete`，空查询跳过，最多返回 8 条。群展开取成员主邮箱并去重，超过默认 50 人需要确认。企业导入不得覆盖同地址的本地联系人。vCard 字段覆盖以当前存储契约为准。
- 日历本地事件、出席者、提醒分别存 `calendar_events`、`calendar_event_attendees`、`calendar_reminders`。提醒投递后标记以防重复。iCalendar 邀请可本地接受、暂定或拒绝。涉及回复或 provider 同步时核对真实能力。待办用 `tasks`，来源回链存邮件和账户 UUID。
- 服务与事件以 [进程内契约](api-reference.md) 为准。视觉验收使用显式启用 `ui-harness` 的 [原生采集](ui-iteration.md)。S/MIME/PGP 的密钥登记、信任和能力查询应与实际加解密能力分开描述，私钥口令保存在系统凭据库。
