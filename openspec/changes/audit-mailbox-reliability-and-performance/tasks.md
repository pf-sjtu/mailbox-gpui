## 1. 实施前复核

- [x] 1.1 复查 HEAD、git status、主规格和关联 changes，按 A01–A11 重核代码是否仍存在缺口；交付一份差异清单，不覆盖用户改动，不替旧变更自动勾选。（2026-09-14 复核：HEAD 仍为基线 `566c66ad`，A01–A11 全部属实，差异清单与路径收敛已写入 design.md「实施复核与路径收敛」）

## 2. 引用与发送校验（A01、A11）

- [x] 2.1 分离 editable body、引用和开关，统一预览/普通发送/临时邮箱发送内容组装；组件及 payload 测试覆盖关闭、重开、转发、相似分隔符及无重复引用。
- [x] 2.2 为草稿 snapshot 增加可选版本化引用元数据（`compose_edit`）并贯穿保存与定时发送重建；当前 UI 无草稿重开路径，恢复语义为前向兼容锚点；测试新草稿元数据写入、旧 snapshot 正文无损、`text_body` 恒为最终发送正文。
- [x] 2.3 抽出后端发送前校验并接入排程创建与执行；对直接接口超限、排程后账户状态/策略变化及附件变化做测试，断言发送替身调用次数为零、草稿保留，合法发送仍成功。
- [x] 2.4 `scheduled_sends` 增 `last_error`（schema v39 迁移），派发失败持久化原因并 emit `mail://scheduled_send` 事件，前端监听弹 toast；新增 `compose_list_scheduled` 只读命令；测试验证用户可见失败且不自动重发未知结果。

## 3. 本地操作事务与复制索引（A02、A03）

- [x] 3.1 storage 增加单封 move/copy/flags 组合事务并由 app 调用，避免嵌套事务；故障注入 outbox INSERT 失败，逐种断言本地、标签及复制件回滚，成功重开库后本地与意图同时存在。
- [x] 3.2 复制事务继承完整源索引，缺索引时从可用本地数据准备；测试 local_only 目标按主题/正文深词/收件人/附件名即时命中、删源和重启后仍命中、索引失败整体回滚。
- [x] 3.3 验证纯本地、只读、无 UID、跨账户拒绝及批量逐项失败隔离；运行相关 organization/outbox/search 测试，确保现有批量 seen 优化没有退化。

## 4. 列表与批量交互（A04–A06）

- [x] 4.1 分离视图代次和请求 loading 所有权；可控异步测试覆盖分页/初次加载与 quiet 两种响应顺序、失败、切夹，断言无永久 loading、无旧视图污染。
- [x] 4.2 quiet 合并改为权威窗口对账：复用现有列表命令按 `max(已加载数, PAGE)` 重取并整体替换（保留未变行对象身份），同步修正 hasMore 与分页偏移；测试已加载多页时新增、删除、移出与尾页状态更新，既不残留旧行也不截掉有效尾页，不漏页不重复。
- [x] 4.3 保持有效选中项阅读稳定，为选中项删除显示明确不可用态；组件测试断言无阅读器无故卸载、无隐式标读下一封。
- [x] 4.4 全部已读改为集合更新与逐项结果收敛，异常时权威重查；测试混合只读失败、全失败、新邮件并发和后来标志修改，核对列表及徽标；用一千条合成列表确认不逐封 map 全表。

## 5. 后台生命周期（A07–A09）

- [x] 5.1 `sync_preferences_set` 持久化后按生效配置调用 `idle::stop_all()`，`IdleHandle` 增 `Notify` 使等待/退避可中断；受控连接测试验证关闭后十秒内释放及快速开关后每账户仅一条有效连接。
- [x] 5.2 惰性判断排除被 IDLE 抑制 due（idle 任务维护的 account→inbox 内存映射，不读库），移除 `due.is_empty()` 常扫触发；IDLE 退出恢复 Inbox 到期；虚拟时钟/读取计数测试覆盖旧 due 过期五分钟完整扫描不超过六次及退出后的轮询恢复。
- [x] 5.3 自动总结在并发排队后及外发边界校验最新开关，增加 paused 结果；阻塞第一项后关闭开关，断言队列其余项零新请求、attempts 不增加、重新启用可续跑且手动总结仍有效。
- [x] 5.4 脱敏服务预热语义：`deid_session_begin`/`deid_config_test` 改为按预算轮询等待就绪（不可达先托管拉起再轮询，health 轮询本身驱动服务端 NPU 自愈重建），超时区分 `DEID_WARMING_UP`（可达未就绪，可重试）与 `DEID_UNAVAILABLE`；`deid_config_test` 超时返回 `ok=false + warming_up` 而非误报 ready；设置页测试期间提示等待、徽标显示「预热中」，AI 面板将 `DEID_WARMING_UP` 映射为友好文案；`allow_degraded` 语义不变。假 deid 服务单测覆盖预热→就绪、预热超时、不可达超时三条路径。

## 6. 清理性能（A10）

- [x] 6.1 候选先去重与过滤，新增引用索引及 EXISTS/有界查询；测试共享正文/附件、最后引用、伪引用与 inflight guard 保留正确性。
- [x] 6.2 对新增 schema 做空库与旧库隔离副本迁移、重复打开验证；确认索引只建一次、热路径不触发迁移，并记录迁移耗时和索引体积。
- [x] 6.3 构造十万 messages/十万 attachments/五百候选，预热后至少二十轮测引用判定，记录硬件/SQLite/库大小/查询计划/p95，达到 ≤1 秒且无逐候选全表扫描；未达预算不能称性能验收完成。

## 7. 集成验收与交付

- [x] 7.1 运行 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`pnpm test`、`pnpm build`；记录全部结果与既有失败，不用 mock 通过替代原生验收。（2026-09-14：全过。cargo test 66 个测试目标全绿；pnpm test 184/184；pnpm build 成功。既有 ignored：GreenMail 往返、历史迁移快照、real_db_smoke 环境门控项）
- [x] 7.2 执行 `pnpm build:app` 并核对 release manifest/可执行文件哈希；通过项目诊断脚本启动匹配 release，记录产物证据。（经 `scripts/verify_reliability.py release` 产出 manifest：复审修复后最终 `binary_sha256=dccc0699…cc566a` 与 `target/release/mailbox-app.exe` 实测哈希一致，capabilities 含三个诊断入口；`run_native_diagnostics.py --exe target/release/mailbox-app.exe` 在匹配二进制上跑通）
- [ ] 7.3 完成以下真实链路验收。用隔离资料验证本地写入与失败路径。需要真实服务端写入、发信或 LLM 外发的场景须另行获准。回执记录构建、场景和结果摘要，省略邮件内容及凭据。

  | 场景 | 已有证据与待验收范围 |
  | --- | --- |
  | 真实库打开及后台刷新 | `real_db_smoke` 打开真实库副本，9 账户、86 文件夹、12,694 未读、统一收件箱 1,552。历史原生回执覆盖 150 秒内的安静刷新。正式 `fadf602b` 在正常凭据路径通过 14/14。移动复制件使用旧 access token 时通过 2/9，同样的禁刷新测试在正常续期后通过 9/9，两次隔离测试原资料摘要一致。回执 `native-20261122T104036Z.json`、`isolated-existing-inbound-fadf602b-before-renewal.json`、`isolated-existing-inbound-fadf602b.json`。 |
  | 本地复制后搜索 | 真实库隔离副本由 schema 48 首测推进至 schema 51 复测。生产复制后重开，目标目录按正文和收件人找到复制件，完整索引相同，源信封、出站队列及原资料摘要一致。真实资料缺可用附件名索引样本，附件名由 SQLite 临时库重启回归覆盖。回执 `real-local-copy-search-first.json`、`real-local-copy-search.json`、`local-attachment-index-coverage-20261122.json`。 |
  | 自动同步关闭和恢复 | 修复后使用真实 TLS/IMAP 的本机环回测试。已进入 IDLE 和等待服务器问候两种场景分别在 11 ms、10 ms 退出，快速重新开启均只恢复一条连接，Inbox 恢复可调度。11 项定向测试和独立环回验收通过。 |
  | 关闭自动总结 | 隔离配置、环回 HTTP 和原生 SQLite 已联测。关闭后未发请求为 0，首发后关闭时无二次回退，原重试次数、末次错误和时间戳不变。关闭自动后手动仍能发送到环回，关闭总开关后手动为 0，重新开启恢复自动。未向外部模型发送。 |
  | 定时发送失败反馈 | 正式 `5ece57bf` 在隔离 WebView2 验证联网前失败落库、同一中文原因出现在应用内弹条与发件箱，点击编辑后恢复原正文和附件。连接、发送尝试和远端写回均为 0。Windows 系统通知实际投递与点击见[便携任务 2.3](../portable-windows-release/tasks.md#2-windows-启动与通知)。 |

- [x] 7.4 用原生回归入口 `scripts/check_native_refresh.ps1` 验证 quiet 阅读稳定性，按 `scripts/run_native_diagnostics.py` 的只读模式观测空闲扫描；报告真实计数及残余风险，不能以 Web mock 当真实结果。（refresh：exit 0，150s，loadingMounts=0、detached=false、failureBadges=0、3 个 IMAP 账户全 completed、maximumConnections=4；诊断：exit 0，9 账户真实端点只读同步全 completed，receipt `native-20260914T174231Z.json`（复审修复后的最终二进制复跑通过）。残余风险：脚本原 `maximumActive<=10` 固定阈值在多账户配置下恒误报（启动全扫对每账户至多排一个自动任务，9 账户 + 3 提交即 11），已按「账户数 + 提交数 + 余量」改为 `totalAccounts + accounts.length + 4`=16，仍可在任务风暴时判失败）
- [x] 7.5 主线程复核全部验收与数字，安排只读子 agent 复审最终实现并修正有效问题；更新相关短文档和本变更状态，运行 OpenSpec strict validate。仅用户另行要求时提交/归档。（子 agent 复审确认无高危问题；修复 2 中问题——`apply_seen_batch` 整批失败重复计数、定时发送成功后未丢弃草稿——及 4 个低危点：compose_schedule 严格加载配置、readerOverride 残留抑制、IDLE_INBOX 摘除加守卫、规则引擎 flag 改组合事务并删死分支；补 2 个测试后全门禁重跑通过并重建 release。`openspec validate --strict` 通过）
- [x] 7.6 区分认领、尝试登记与外发结果。SQLite 两连接和 v50 迁移回归通过，已接受、明确失败、结果不明按对应尝试恢复。正式 `5ece57bf` 冷启 424 ms 恢复明确未发送任务的原计划时间，同一资料目录的第二实例 47 ms 退出，旧认领未复用。回执 `scheduled-retained-draft-5ece57bf.json`。
- [x] 7.7 发件箱仅显示后端确认可恢复的失败排程。正式 `5ece57bf` 用实际按钮恢复原主题、正文与附件，旧中断及待核实任务不显示入口。冻结签名及源草稿防重复排程通过定向测试。回执 `scheduled-retained-draft-5ece57bf.json`。

## 8. 后续整改与验收

- [x] 8.1 验证全局管理邮箱入口持久化、两页浏览、按需详情、提醒与存档关闭。真实配置回执 `tempmail-global-native-510305e1.json`。
- [x] 8.2 核对普通邮箱和固定临时邮箱的账户级默认开启、独立设置、文件夹继承和切换账户行为。已有检查见 [整改台账](../../../docs/mailbox-audit-status.md#临时邮箱全局管理与账号提醒)。
- [x] 8.3 验证四种主题的六档色条、对比度、选中及悬停状态、未读标记和触控勾选。原生回执 `importance-native-2c65fd9b.json` 额外比对了十张真实评分卡片和同档图例。
- [x] 8.4 核对全局邮件长主题和长地址的布局，覆盖窄窗口、已保存栏宽和 100%／150% 显示比例。28 组无头边界检查通过。回执 `tempmail-global-headless-layout.jsonl`。
- [x] 8.5 正式便携构建 `b0e6e43c` 的移动复制件在实际 150% 下使用同包 WebView2、正式前端和正式主窗配置通过 14 组长内容验收。使用隔离合成数据覆盖中英文、360–1600 CSS 像素、每组 6 个阶段。入口、分页、详情和返回按钮实际可命中，页面没有横向溢出。
- [x] 8.6 在本地目录变更前拒绝不受支持的服务端目录操作。原生回归覆盖文件夹、邮件及待执行队列不变、IMAP 路径与 Exchange 移动载荷。前端覆盖协议菜单、只读账户、本地目录和拖动。正式包 `f0719520` 通过构建。
- [x] 8.7 本地专用目录的同步范围、同路径发现和系统目录原生改名均通过回归。正式包 `f0719520` 在真实 Exchange 资料副本中先拒绝本地范围，随后成功收信和打开正文。同一包五个真实临时邮箱完成收发归档。原资料摘要一致，操作仅为远端只读。
- [x] 8.8 正式便携包 `b0e6e43c` 在隔离 WebView2 验证智能文件夹账户失效时禁用运行和隐式保存。显式改绑后仅显示新账户结果，排序及范围重启后保持。回执 `smart-folder-rebind-b0e6e43c.json`。
- [x] 8.9 普通 LLM 和设置页探测在取得共享 HTTP 名额后、每次发送前校验锁状态与任务代次。隔离原生回归覆盖排队、结构化回退和快速解锁。锁定期间排队请求零外发，旧任务解锁后零回退，解锁后新请求成功。SQLite 前后对照确认自动总结的重试次数、末次错误和时间戳一致。正式 ARM64 包 `fadf602b` 通过构建。见台账第 102 项。
- [ ] 8.10 原生同步期间，列表及侧栏数据库读取在异步命令中等待，密集进度合并。实测记录同步期间的界面响应和轻量 IPC，并复核安静刷新与真实账户的收信结果。（已完成：同步后的文件夹与未读数改走异步命令；原生进度按 100 毫秒合并，任务完成时丢弃未显示进度，移除重复进度订阅；前端回归复现旧逻辑同一批 20 条进度触发 20 次状态更新，27 项定向测试通过。待验收：使用匹配 release 在真实收信负载下记录同步期间界面响应与 IPC，并复核安静刷新和真实账户收信。）
