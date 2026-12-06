# Mailbox 项目约定

## 开发与交付

- 交流、注释和文档默认用简体中文。Windows 优先使用 ARM64 工具链（`aarch64-pc-windows-msvc`）。桌面客户端采用纯原生 Rust + GPUI（`crates/gpui-app`，基于 `gpui-kit = "=0.11.0"`），应用服务与协议编排位于无 UI 耦合的 `crates/service` 库（`mailbox-service`），`core` 不依赖任何 UI 框架。
- 迭代阶段使用同一套 Cargo 输出目录，先跑 `cargo check -p <crate>` 和定向测试。低磁盘模式关闭 Cargo 增量缓存并去掉测试调试符号（`$env:CARGO_INCREMENTAL='0'; $env:CARGO_PROFILE_TEST_DEBUG='0'`）。交付前执行相关完整门禁。命令、取舍和清理范围见 [工程流程](docs/engineering-workflow.md)。
- 改动可运行代码或构建配置后，必须通过 `python scripts/verify_reliability.py release` 重建正式 ARM64 Release（`cargo build --release -p mailbox-gpui --bin mailbox-app`）并生成产物核验、体积统计与构建回执。脚本会先按完整路径结束从该产物目录运行的 Mailbox（`scripts/stop_release_app.py`），无需等用户手动退出。仅文档、注释或规划的改动可跳过。
- Windows 默认交付 ARM64 标准 Release `target/release/mailbox-app.exe`，停用内嵌脱敏运行时的便携打包。普通启动和开机启动使用 GUI 子系统（无命令行窗口或后台控制台），显式 `debug-console` feature 才允许控制台。应用移动后能识别旧开机启动项并防止重复登记。验收优先使用隐藏、隔离环境或 `--self-test`。
- 公开发布走 [Release 工作流](.github/workflows/release.yml)，推送 `v*` 标签后要求 Windows ARM64/x64 均成功，macOS ARM64/Linux x64 为实验目标。手动触发只生成 Actions 产物。公开仓库禁止提交真实账户、凭据、私有服务器地址及含真实邮件的截图。诊断示例从环境变量选择账户、端点和隔离数据目录，缺失必填参数立即退出。变量见 [.env.example](.env.example)。
- 排障要用真实配置、真实账户和端点复跑。原生诊断只运行源码、哈希与支持参数都匹配发布清单的产物。记录真实证据和剩余缺口。真实服务端写入、对外发信和外部模型处理邮件遵守用户授权。
- 审计发现、方案与验收写入对应的 [OpenSpec 变更](openspec/changes/)，跨变更证据记入 [整改台账](docs/mailbox-audit-status.md)。用户指定合并或清理顺序时按约定执行。

## 磁盘配额

- 上限：项目 `target/` 与临时目录 `.tmp` 合计 ≤ 60 GB；C 盘剩余 ≥ 40 GB；`target/` 下除 `release` 外最多 3 个输出目录。计划任务 `Mailbox\DiskGuard` 每 10 分钟运行 `scripts/disk_guard.py scan --notify`，超限弹系统通知；Claude 钩子在会话开始和每次命令后提醒。
- **超限或收到警告时，立即停下当前工作先释放空间**：删除 `target/` 下非 `release` 目录（先确认没有构建进程在写）、覆盖率 profile、临时目录中可再生的构建与测试缓存（profile、数据库副本、日志）；截图、manifest 和回执等验收证据保留。释放后运行 `python scripts/disk_guard.py scan` 确认恢复，再继续原任务。
- 并行代理默认共用 `target/` 的同一输出目录（Cargo 自带锁）。确需隔离时用 `target/agent-<任务>`，并设 `CARGO_INCREMENTAL=0`；任务结束删除自己的目录。覆盖率构建导出报告后删除其目录和 profile。派发任务书必须写明收尾清理。

## 收信与同步

- `runtime` 是自动收信的唯一调度者。每账户一个自动任务，Inbox 优先。同账户到期文件夹合批，复用已认证 IMAP 会话。普通文件夹成功间隔不短于 Inbox，认证失败走长退避，空闲调度走事件唤醒与低频兜底。
- 整轮同步预算按文件夹数量计算。预算耗尽时停开新夹，未执行或超预算的文件夹仅短期延后，不记失败。账户状态先入库，再经 `AppHost` 广播 `AppEvent::SyncCompleted`。非 Inbox 错误不得覆盖收件失败状态。
- 前台正文和重验证使用独立许可。后台收信、发送和 AI 正文使用现有后台账户与网络限额，AI 正文按批释放。活动 IDLE 抑制 Inbox 轮询，应用锁、删除账户或关自动同步能即时取消 IDLE。
- 协议操作必须校验真实能力和当前远端身份。POP3 只有合成 Inbox、轮询收件和本地标志，发送交给 SMTP。IMAP 移动优先 UID MOVE，UIDPLUS 回退必须按 UID expunge。Exchange 服务端 ItemId 独立于正文缓存。
- IMAP 文件夹树、新建、重命名和改层级沿用完整 LIST 的服务器分隔符与原始路径。完整 LIST 在同一事务内提交目录、父级和角色及层级证据。改名及改层级的本地改动与 outbox 意图同事务提交，子孙路径更新限定于同命名空间。历史日期回填按持久游标分轮继续，直到完整扫描或应用锁定。
- Exchange 阅读按需取完整 MIME，历史仅正文缓存由阅读入口补齐。缓存发布同时核对 ItemId 和原引用，回源失败保留旧正文。打开已有原始 MIME 时按字符集重解码，损坏摘要及索引的本地回填同样核对 ItemId 和缓存引用。没有原始 MIME 的乱码旧缓存只在用户打开、应用解锁、账户在线且策略允许时单封回源，成功时同事务更新摘要和索引。

## 数据、写入与隐私

- 用户资料存于 `~/.config/mailbox/`。凭据只进 Windows Credential Manager 或 keyring。测试注入 `SecretStore`，不得将密钥写进 SQLite、配置或日志。只读与自发自收策略来自 `account_policies`，禁止按地址硬编码策略。`.env` 用项目脚本维护。
- schema 已达当前版本时打开数据库应跳过迁移。历史整理走后台有界批次。FTS 保留词位，压缩列数据与 rowid 映射保存在 `search_message_rows`，两者在同一事务更新或删除。收件人和附件名须经 `join_search_values` 保留元素边界。热路径不得批量重索引或按未索引的 message ID 扫描。
- 全文迁移末批事务登记一次空间回收。存储维护在空闲时检查数据库卷余量，合并 FTS 段并执行可中断的 VACUUM，随后分批回收增量空闲页。VACUUM 限制页缓存。加密连接只使用内存临时存储，明文连接可使用同卷临时目录。压缩列损坏时保留搜索命中并轮转修复候选。
- 单封组织操作原子提交本地效果和必要 outbox 意图。批量返回逐项结果并遵守只读策略。未知发送结果待核验，避免自动重发。定时快照按已冻结内容发送。
- 删除前收集 blob 引用，删行后确认无共享引用再清理。正文逐出只处理可远端重取的 IMAP 缓存，保留本地唯一、置顶、保留及待操作邮件。加密、应用锁和外发检查失败时按拒绝处理。
- 邮件和提示内容经 `mailbox-service` 的 `llm_send`、`llm_send_guarded` 或 `llm_send_jev` 外发。启用脱敏时先经本机回环服务，失败时禁止明文回退。普通模型及设置探测在每次 HTTP 派发前检查应用锁和任务代次。打开阅读器只读已有 AI 摘要。

## UI 与交互

- 发件箱仅显示活动队列，发送任务与同步操作分组。重新核实只访问远端读取接口，放弃只结束本地排队。状态排序和需处理计数以活动条目为准。

- 文件夹显示统一经 `crates/gpui-app/src/state/folder_presentation.rs`，必要时显示父级名。协议路径和标识只用于服务调用。缺失目标显示不可用。视觉依据为 [DESIGN.md](DESIGN.md)，组件统一消费 `crates/gpui-app/src/theme.rs` 中的 `MailboxTheme` 语义 token。
- 邮件行菜单根据整行边界定位，空间不足时显示滚动条，并让方向键选中的项目滚入视口。清空只适用于有角色证据的垃圾邮件和已删除文件夹，菜单和服务使用同一判定。IMAP 写入前再次核对远端角色及已知 UIDVALIDITY，远端确认清空后才分批清理缓存。仅本地可清理时，确认框显示本次覆盖的本机邮件数。附件打开使用进程持有的临时目录，另存为通过原生选择器确定路径。
- 下拉动作菜单沿用窗口内菜单原语。按钮支持原生 Invoke，禁用项同时给出原因和禁用状态，Esc 归还按钮焦点。滚动菜单首帧在完整行处收束。
- 邮件列表与搜索默认按接收时间倒序，邮件头日期兜底。其他排序使用相同排序键续页，按文件夹列表与搜索分别保存。后台重读全部已加载范围时同时更新游标。搜索计数和游标共用快筛条件。高级表单保留未编辑的查询条件与顺序，生成的字面值使用共享转义。运算符、帮助和补全共用定义，文件夹范围复用导航名称与消歧标签。
- 保持导航、列表和工作区三栏及窄屏单栏语义。后台刷新安静合并，不卸载阅读器、清空内容或隐式标读。撰写切换先保存，失败保留编辑会话。旧任务不得修改新会话。
- HTML 邮件经 `crates/gpui-app/src/html_view/` 纯原生 HTML5 解析与白名单 AST 渲染（零脚本、默认零远图请求、外链域名确认、支持暗色对比度适配与原始浅底切换），复杂营销模板提供显式「在系统浏览器查看安全版」（严格 CSP、随机临时文件、锁屏与退出自动回收）。禁止引入 WebView。
- 新邮件提醒使用持久 `notification_intents` 和原生 WinRT 派发，尊重账户及文件夹偏好、免打扰和应用锁。普通邮箱默认开启提醒。全局管理临时邮箱仅供手动只读浏览，提醒和本地存档关闭。
- 所有可见文案统一经 `crates/gpui-app/src/i18n.rs`（`catalog.json`）维护中英双语，禁止在英文模式遗留中文硬编码。统一快捷键路由见 `crates/gpui-app/src/actions.rs`，输入与中文 IME 态自动阻断单键快捷键。

## 按需查阅

- [设置、工具目录、快捷键与邮件交互](docs/interaction-guide.md)
- [Windows 构建、低磁盘流程与原生验收](docs/engineering-workflow.md)
- [同步参数、协议能力、搜索存储与 UI 实现](docs/implementation-reference.md)
- [AI、脱敏托管与分诊状态机](docs/ai-maintenance.md)
- [进程内服务与事件契约](docs/api-reference.md)
- [本机 Agent 接口、确认与全局技能](docs/agent-api.md)
