# Mailbox 124 项整改验收台账

> 历史（WebView 时期）。下方构建与界面回执按原版本保留。续验使用 [GPUI Release 与诊断入口](engineering-workflow.md)、[原生截图迭代](ui-iteration.md) 和 [AppEvent 契约](api/events.md)。表内旧界面指标和 IPC 名称仅用于定位历史证据。

台账按 2026 年 11 月 21 日工作区记录。定向证据来自单测、合成数据或浏览器 Mock。已实施表示代码已接通。部分实施表示已有改动且仍缺功能或验收。未核销表示缺少明确的变更或测量。各项右列保留需要补做的功能与验收。原生操作以匹配源码的 release 和真实配置回执为准。

OpenSpec 的范围、规格和验收任务分别见 [整体审计](../openspec/changes/audit-mailbox-reliability-and-performance/proposal.md)、[协议路由修正](../openspec/changes/restore-mail-protocol-routing/proposal.md) 和 [Windows 便携发布](../openspec/changes/portable-windows-release/proposal.md)。本台账的编号和余项保留为问题及证据索引，相关行为要求和验收结果随对应变更更新。

首轮使用临时 Tauri 配置时，规范化构建路径返回 Windows `os error 5`。恢复项目标准 `pnpm build:app` 后，先后通过 ARM64 release `3e9f308a5617406f9ebba9604d9f94f9` 和包含 schema 47 的 `e843ecea4e1d4c42b1b415b1420feb65`。各条原生验收按对应构建记录。

| 编号 | 阶段 | 代码与证据 | 余项 |
|---|---|---|---|
| 01 | 定向证据 | 信封列表走独立 reader，Snooze 移出读列表命令。 | 真实 writer 队列干扰 |
| 02 | 定向证据 | 同步事件在刷新在途时记待补跑。 | 多账户突发下原生事件顺序 |
| 03 | 定向证据 | 安静刷新携带受影响账户，列表与侧栏可并行。 | 真实多账户 IPC 与缺事件重连 |
| 04 | 定向证据 | 深页按旧游标范围对账，未受影响账户按排序归并。 | 文件夹大规模并发变化 |
| 05 | 定向证据 | 游标带稳定排序键，同一视图的追加与后台刷新串行。 | 真实连续写入下全区间一致性 |
| 06 | 已实施 | 深页继续用键集排序。统一首页同 SQLCipher 配置 101 行 p95 11.46→3.30 ms，251 行 22.81→8.41 ms。WebView2 真实 IPC 两轮均连读 5,000 行无重复，首页 p95 10.0–13.4 ms，深页 9.1–18.7 ms。原分页索引占 836 页，1,000 条合成信封多写 15 个 WAL 帧。 | 冷首屏和完整生产链路写放大 |
| 07 | 已实施 | 原生 Snooze 定时与显式唤醒。 | 托盘、休眠、时钟和重启 |
| 08 | 定向证据 | 列表限制单页行数，旧视图请求可跳过。 | 原生 IPC 编码与取消 |
| 09 | 定向证据 | 保护在途的乐观计数，写后账户级重新计数。 | 完整增量计数与真实 SQL 定期对账 |
| 10 | 定向证据 | 会话代表与排序共用有效邮件日期。 | 真实大库活动线程性能 |
| 11 | 定向证据 | 高代价搜索使用独立 reader，定向验证普通读写可继续。 | 生产数据库队头等待 |
| 12 | 定向证据 | 按日期或相关度和唯一行号续页，相关度版本变化可重搜。 | 完整真实库查询矩阵和中文精度 |
| 13 | 已实施 | 统计与存储用量可中断执行中的查询。35 万封夹具中，退订扫描取消后释放名额的中位数 686.9→8.7 ms，四类本地查询收到取消后 3.7–8.2 ms 结束。 | 文件系统已开始的单次读取需返回后才能退出 |
| 14 | 已实施 | 六个元数据入口复用共享只读连接。正式 WebView2 四轮交替对照中，六个暖查询中位数 2.35–3.45→1.30–1.50 ms，四查询并发 p95 8.9–11.2→2.6 ms。已测连接生命周期和 SQLite 页缓存。 | 密文库的原生端到端耗时、模板渲染首次调用尾部 |
| 15 | 已实施 | 升至 SQLite 3.51.3／SQLCipher 4.14.0，旧 WAL 和明文／密文备份均通过恢复验收。后台非等待回写，手动不等待截断。隔离对照中旧单次等待停顿 1.73–1.77 秒，两种新策略无超过 100 ms 的写入。 | 密文库长期混合负载的写入尾延迟 |
| 16 | 已实施 | 启动整理延迟，历史日期恢复分批提交且可续跑。正式包已通过隔离 v42 迁移与后台日期回填。 | 大型密文历史库的前台写延迟 |
| 17 | 已实施 | 两种常见 CID 嵌套结构原生流式保存通过，36 MiB 峰值增量约 102→0.31–0.48 MiB，73 MiB 样本可保存。历史 MBX1 已有界认证读取，明文及已知长度的压缩缓存提前拒绝超限。Windows 原生凭据、隔离的 SQLCipher 与 MBX1 已通过生产附件保存路径联测。 | 正式包的加密附件 Tauri IPC 联测 |
| 18 | 部分实施 | 真实小邮件和大邮件的原生冷缓存对照、独立附件保存和内容一致性已验证。历史档案有可靠 Message-ID 时，可查找并显式恢复唯一服务端副本。隔离 IMAPS 已串联验证独立落库、重复恢复、正文与附件读取及服务器未读状态。真实候选原生查找命中已存在的本地副本。 | 原生窗口中从服务端独有副本恢复的端到端验证；缺少身份依据的恢复 |
| 19 | 定向证据 | 旧阅读任务可取消排队，取许可后重新查缓存。 | 真实多连接与快速切换 |
| 20 | 已实施 | Windows 系统选档绕开附件字节 IPC，25 MiB 确认到附件出现中位数 2,368→170 ms。粘贴保留分块进度和取消。隔离正式包验证移走原件后保存、重启重开、排程取消和再次编辑均保留完整附件。 | 更慢磁盘和剪贴板大图对照 |
| 21 | 已实施 | 正式 WebView2 验证 32 MiB 估算上限、命中和淘汰。49 次打开共 29 次正文 IPC，重复轮换三轮后 GC 后 JS 堆约 22 MiB。 | 真实复杂 HTML、内联图片和长时间工作集 |
| 22 | 已实施 | 有界原生 MIME 渲染缓存，近期访问按同一只读快照跳过写队列。正式包复测 1.1 秒写锁期间近期正文 7.8–11.1 ms 返回。 | 更多真实多段 MIME 的重访与首读尾延迟 |
| 23 | 已实施 | 正文只解析一次，未引用 CID 不编码。约 125 kB 合成 HTML 覆盖净化、延迟图片重排和超过 24,000 像素后的滚动回退。8 封真实缓存 HTML 在 390 像素宽时末尾可达，外部请求为零。 | 原生 WebView2 超长视口及实机打印抽查 |
| 24 | 已实施 | 撰写、联系人和发件箱按需加载。入口 JS 496.61→452.86 kB，正式 WebView2 首行阶段加载 698,367→655,243 个脚本代码单元。已采正式包冷启动、覆盖与模块编译跟踪。 | 冷启动尾延迟和更大设备样本 |
| 25 | 部分实施 | 当前 release 真实托盘回收后 WebView2 子进程 6→0，约 0.71 秒恢复设置。锁定时卸载邮件及撰写界面，保留内存编辑；历史 HTML 草稿有防有损覆盖测试。 | 真实原生锁定与托盘联测、HTML 无损编辑 |
| 26 | 已实施 | 记录排队、账户许可、全局许可、供应商和状态提交耗时。 | 真实逐阶段轨迹和调度公平 |
| 27 | 部分实施 | 原生进程注册 Windows 接口变化及电源恢复事件，共用防抖与认证退避，已验证无窗口注册/注销和迟到回调。 | 真实网络切换和系统休眠恢复 |
| 28 | 部分实施 | 七类 worker 有单调时间轴。前一版已完成 30 分钟真实收信/通知模式观测。 | 全 worker 空闲对照及负载突发实测 |
| 29 | 已实施 | LLM 和 Jev 请求复用 HTTP 客户端。 | 真实连接建立次数和网关兼容性 |
| 30 | 部分实施 | 手动、分诊、收件箱分别汇总正文读取、脱敏、模型与还原阶段。 | 实际链路差异与派生结果复用 |
| 31 | 定向证据 | 跟踪实际在途检测，关闭与接纳共用状态锁。ARM64 候选包在本机 NPU 通过冷启动、检测和默认 900 秒空闲退出。 | Mailbox 托管自动重拉与真实邮件链路归因 |
| 32 | 部分实施 | 数据库整理按单轮行数和时长分批。 | 各类低优先级工作与前台负载闭环 |
| 33 | 部分实施 | 账户 lane 保留在途引用，闲置条目有回收逻辑。 | 长期新建删除账户的内存和并发基线 |
| 34 | 定向证据 | 邮件行采用列表语义，阅读焦点和多选独立。 | Narrator 与 NVDA |
| 35 | 定向证据 | 键盘滚动按实际挂载行聚焦。 | 原生跨页、缩放与回焦 |
| 36 | 定向证据 | 保留可见行和行内偏移作为滚动锚点。 | 原生插入、删除、置顶矩阵 |
| 37 | 定向证据 | 分隔条支持键盘宽度和取消拖拽。 | 原生多 DPI、失去捕获 |
| 38 | 定向证据 | 可见范围用二分计算并合并行高测量。正式 ARM64 release 在真实列表观察到 165 行，挂载峰值 19，帧间隔 p95 16.8 毫秒。 | 不同视口、并发刷新负载和帧长尾 |
| 39 | 已实施 | 窄屏合并筛选入口。无头 Chromium 在 320 像素、1.5 倍显示比例下验证中英文筛选文字、未读与全部切换和可见边界。 | Windows 原生 WebView2 多 DPI 抽查 |
| 40 | 已实施 | 同步展示最近成功和进度播报。 | 真实认证、离线和部分失败 |
| 41 | 已实施 | 窄屏返回、溢出菜单和正文快捷键区分焦点。 | 真实输入法和辅助技术 |
| 42 | 已实施 | 增加强制配色与交互目标样式。浏览器已验证强制配色下未读轮廓和键盘焦点，以及两套配色在浅色和深色下的对比度。 | Windows 系统高对比度和辅助技术联测 |
| 43 | 定向证据 | 批量失败保留失败行和明细，成功项才进入撤销。 | 真实大批量和跨页操作 |
| 44 | 已实施 | 独立 Mock 构建与浏览器审计入口。正式 ARM64 WebView2 使用真实配置，已验证首行、发件箱、联系人及撰写入口。 | 持续覆盖发布后的原生烟测 |
| 45 | 定向证据 | 命令面板提供可见入口与快捷提示。 | 新用户任务测试 |
| 46 | 部分实施 | 账户登记去重，分阶段接入记录跨进程保留，设置页可继续或中止。修复新增账户时默认身份写入开启嵌套事务的问题，SQLite 回归验证完整保存和重复地址拒绝。 | 真实凭据库和供应商接入中断复测 |
| 47 | 已实施 | 分别报告 IMAP 与 SMTP 探测，可选择仅收信。 | 真实供应商部分成功 |
| 48 | 已实施 | 手动配置收发服务器、用户名及 TLS。 | 真实自定义域验证与提示 |
| 49 | 部分实施 | 探测能力按项目协议路径校正。 | 真实 probe、同步与 IDLE 一致性 |
| 50 | 部分实施 | 自动和手动刷新共用接入锁，确认未发送时结束尝试。正式包 `fadf602b` 真实对照中，禁刷新且仍用旧 access token 时 7 个 IMAP 被服务商拒绝。正常凭据路径 14/14 完成后，禁刷新副本 9/9 完成。 | 多进程同时续期及厂商明确要求交互重授的验收 |
| 51 | 已实施 | 授权等待、取消和超时。 | 真实浏览器回调和供应商回归 |
| 52 | 部分实施 | 分阶段凭据补偿，Windows 短凭据直接覆盖，长凭据先写非活跃分块再切换，保留旧版读取和中断清理索引。主程序、脱敏服务与维护脚本共用按用户 SID 的进程间锁。真实 Windows 随机条目已通过维护脚本提交前后故障注入及 Rust/Python 四分块互读。正式包两组实际 OAuth access/refresh 凭据均完成轮换后收信。 | Rust 多分块提交中断、跨登录会话及并发轮换 |
| 53 | 部分实施 | 已修复 POP3/JMAP 手动收信及冷正文、JMAP 发件人选择、Exchange 正文缓存后的 ItemId、目录操作能力门禁及本地专用目录的收信隔离。正式包及真实 Exchange 隔离验收通过。 | 真实 POP3/JMAP 服务商账户、实际远端目录写回、历史缺证 Exchange 身份与本地草稿远端身份。见 [OpenSpec 审计记录](../openspec/changes/audit-mailbox-reliability-and-performance/audit.md) |
| 54 | 部分实施 | 区分停用、验证与重连。 | 真实单账户故障隔离 |
| 55 | 定向证据 | 收件人补全归属到当前字段和查询。 | 多次原生慢请求交错 |
| 56 | 定向证据 | 引号、转义与活动片段共用分词。 | 外部客户端地址兼容性 |
| 57 | 定向证据 | 结构化回复头排除自身身份，头缺失显示降级。 | 真实 EWS 与 IMAP 转发组 |
| 58 | 定向证据 | 发送前持久化实际 Message-ID 和尝试，未知结果阻断重发。 | 真实 SMTP 数据阶段断线 |
| 59 | 定向证据 | 接受回执与本地补写分开，已发送副本可恢复。 | 真实提交、断电和磁盘满 |
| 60 | 定向证据 | 草稿版本、附件、索引和同步意图一次提交。 | 真实 DB 与文件系统故障 |
| 61 | 已实施 | 排程与冻结草稿同一事务。v51 使用持久认领和精确尝试恢复，正式便携包验证冷启接管和同资料双实例。 | 真实服务端接受后中断的专项联测 |
| 62 | 已实施 | 桌面和窄屏显示尝试、排程及待回放。正式窗口验收从失败项恢复正文和附件，旧中断及待核实条目不提供编辑入口。 | 不同 DPI 下的托盘窗口重建 |
| 63 | 部分实施 | 待核验可人工确认，不自动重发；已证明的 flags 和 EWS 移动可对账。 | 真实服务器移动和 flags |
| 64 | 定向证据 | 跨账户有限并行，按账户保序并区分排队和执行。 | 真实多账户长时运行 |
| 65 | 定向证据 | 仅覆盖同邮件、同字段相邻且未认领的 flags 操作。真实 IMAPS 回环验证版本错配不会发送已读写入，恢复匹配版本后可正常设置和清除。 | 真实账户重放与并发同步 |
| 66 | 定向证据 | 撤销发送基于持久排程，取消后可恢复撰写。 | 托盘、重启和竞争输掉 |
| 67 | 定向证据 | 改期使用后端期望值保护旧队列快照。 | 休眠、DST 和时区更改 |
| 68 | 定向证据 | 地址字段、附件读取、仅收信和密送明确提示。 | 真实策略冲突及完整 MIME 发信验证 |
| 69 | 部分实施 | 模板预览、未填写变量、保存和群发计划。 | 已授权的逐收件人发送与失败复核 |
| 70 | 部分实施 | 临时邮箱收发按小页和持久断点续跑，按编号和内容确认停止点。环回验证编号复用、重启去重、锚点删除和单条反复插删后的续扫。收发客户端拒绝含坏编号的整页并保持旧断点，合法空页继续支持。 | 更强并发波动下的收敛及其他部署字段形态 |
| 71 | 已实施 | EWS 逐页原子同步并处理状态失效。 | 真实租户、跨夹移动和历史补漏 |
| 72 | 部分实施 | 界面区分 Exchange 本地和 Online 能力。 | Graph OAuth 和协议接线 |
| 73 | 已实施 | POP3 与 JMAP 纳入原生调度。 | 真实供应商并发与限流 |
| 74 | 已实施 | 手动全账户强制发现目录，首夹复用认证连接。 | 原生目录重命名及结构事件 |
| 75 | 部分实施 | 生产共享会话支持 QRESYNC。旧游标需完整确认，删除、标志和游标原子提交。1 万、10 万封有本地协议流测量。正式版首轮真实对账命中 1 项 QRESYNC、6 项完整对账，定向复测再次命中增量。 | 单独测量对账网络延迟和内存峰值，补验畸形旧信的重新连接恢复 |
| 76 | 部分实施 | UIDVALIDITY 重置保护存量正文、标签和待操作，阅读器可显示本地档案并按可靠标识查找远端副本。 | 真实服务商 epoch 重置与远端副本命中 |
| 77 | 定向证据 | 历史补拉固定 UID 上界并保护向前游标。 | 可单独管理的日期区间队列 |
| 78 | 定向证据 | RFC Message-ID 索引与反向引用边有十万封合成基准；本地复制和 JMAP 各提交入口保留引用。 | 真实 JMAP 服务及旧库补头复测 |
| 79 | 定向证据 | 晚到父邮件、跨夹引用和同 ID 副本归并。 | 旧线程回跳和真实样本 |
| 80 | 定向证据 | JMAP 分页全量、增量、失效重扫及正文读取已接。 | 真实服务能力和远端写操作 |
| 81 | 部分实施 | 临时邮箱地址身份复用及删除保护。 | 远端创建、本地凭据之间的崩溃恢复 |
| 82 | 已实施 | 窗口尺寸事实来源统一，允许 360×480。 | Windows 分屏和多 DPI |
| 83 | 定向证据 | 菜单支持方向键、子菜单、Esc 与回焦。 | 原生与大列表移除行 |
| 84 | 定向证据 | 命令分组、禁用原因与限定初始渲染；800 夹纯匹配已有基准。 | 真实命令发现、端到端延迟 |
| 85 | 定向证据 | 保存搜索错误与真实空表区分，允许重试。 | 原生存储失效 |
| 86 | 部分实施 | 支持编辑条件和数值排序。v49 删除账户时保留保存搜索与原作用域。正式便携包 `b0e6e43c` 通过失效账户禁用、显式改绑、实际结果限域、排序及重启回归。 | 快捷重排和多项原子换序 |
| 87 | 定向证据 | 识别条件片段和错误，支持恢复搜索。 | 原生输入法和复杂组合 |
| 88 | 定向证据 | 点击命中按需读取受控正文片段。 | 缓存缺失和原生回跳 |
| 89 | 已实施 | 原始头、Message-ID、限额 .eml 与打印入口。 | 原生下载、打印、不同 MIME |
| 90 | 已实施 | 账户级标签合并或重命名并更新所选邮件。 | 大量标签、跨页筛选与失败回滚 |
| 91 | 已实施 | 联系人管理、原生分页、vCard 预览和导入处置。 | 真实企业目录和大库回归 |
| 92 | 已实施 | 附件逐条显示状态、重试、取消及保存路径。 | 原生资源管理器和多附件 |
| 93 | 已实施 | 待办邮件来源回跳和日历邀请预览。 | 真实 RSVP 发送、同步及重复规则 |
| 94 | 定向证据 | 未来版本数据库显式拒绝打开。 | 真实安装升级和用户提示 |
| 95 | 已实施 | 首次打开失败后允许再次初始化服务。 | 真实路径及暂时锁冲突 |
| 96 | 已实施 | 显示 SQLite 实际加密状态及存量文件格式。 | 真实 SQLCipher 与旧密文 |
| 97 | 部分实施 | 离线转换及异目录恢复已有正式 exe 实证。具来源指纹的备份可离线启用，启动与备份门禁保护中断阶段；已覆盖文件阶段和口令阶段故障。 | 真实资料与 Windows 凭据整体验收、断电级持久性 |
| 98 | 定向证据 | 锁住活动实例后备份并验 SHA-256，恢复只写异目录。 | 真实 SQLCipher 备份与换机恢复 |
| 99 | 定向证据 | 账户删除 journal 原子持久化，失败独立恢复。 | 真实凭据及极端崩溃 |
| 100 | 部分实施 | 逐出按 500 行分页，活跃续页走独立两秒节奏。GC 可续扫并按实际删除计数。已有十万行合成库测量。 | 真实大邮箱、待回放积压和长期前台延迟分布 |
| 101 | 定向证据 | 部分设置采用版本化保存队列，旧响应丢弃，可重试。 | 所有设置页覆盖及跨页面状态 |
| 102 | 部分实施 | 锁定清正文和标签。普通 LLM 及设置页探测在共享 HTTP 队列出队后复核锁状态与任务代次。隔离原生回归验证待发请求、快速解锁后的旧回退和自动总结重试账目。 | 原生系统锁屏、托盘与通知隐私 |
| 103 | 定向证据 | 只读库健康检查报告 SQLite、FTS 与 blob 引用。 | 真实大库预算与显式修复 |
| 104 | 已实施 | Windows Toast 协议路由通过实例令牌和已投递目标守卫。 | 安装、冷启动、点击已移或删除邮件 |
| 105 | 已实施 | 区分已读、已移动、DND、禁用和投递失败。 | 真实系统通知验收 |
| 106 | 部分实施 | 32 条意图批量读，按账户与地址合并 VIP 查询，投递前复核最新状态、文件夹偏好与免打扰策略，成功仍即时写回执。 | 真实 Windows Toast 突发延迟与整机受载 |
| 107 | 定向证据 | 规则外发使用已接受或未知尝试防重记账。 | 真实 SMTP 与进程故障 |
| 108 | 定向证据 | 生产和预览共享三态匹配及停止规则。 | 批量预览和真实缺头补判 |
| 109 | 定向证据 | Sieve 支持版本化上传、差异、结果核对及带守卫恢复。 | 真实供应商和跨客户端并发 |
| 110 | 已实施 | 区分邮件退订头、正文链接与 AI；显示目标域名和打开结果。 | 真实邮件 MIME 和系统默认客户端 |
| 111 | 已实施 | 扫描去重、取消，重新进入可恢复最近任务或结果。 | 托盘重建、锁屏和结果寿命 |
| 112 | 已实施 | 受保护时摘要只保留内存并拒绝失效账户范围。 | 真实锁定、账户移除和重启 |
| 113 | 定向证据 | 按本地日历日界，正负时区测试。 | Windows DST 切换 |
| 114 | 部分实施 | 同请求与隐私上下文下复用成功批次，合并失败只重试合并。取消和应用锁使内存重试快照失效。 | 真实模型故障注入、合并重试延迟与成本 |
| 115 | 已实施 | 摘要任务由 ID 事件唤醒，可见时低频补查。 | 原生丢事件与窗口重建 |
| 116 | 部分实施 | 未知评分排除出清理候选。配置模型已完成 24 封合成样本，21 封与参考分完全一致。 | 独立人工标注复核和长期误判统计 |
| 117 | 部分实施 | 按需查询归档数量、大小、年龄及精确哈希复用。 | 安全引用映射和可续扫回收 |
| 118 | 部分实施 | CI 接入前端测试与独立 Mock 浏览器烟测。 | 新产物原生烟测及故障注入 |
| 119 | 部分实施 | 当前 Windows ARM64 release 已校验源码、内嵌资源及真实窗口启动。 | x64 构建与签名安装验证 |
| 120 | 已实施 | Tauri 构建负责一次前端打包。 | 匹配资产的可启动发布包 |
| 121 | 部分实施 | 新增命令纳入 manifest，多个错误改为结构化。 | 全量契约与跨版本回归 |
| 122 | 部分实施 | 运行诊断隐去地址、主题和部分原始错误。OAuth 端点回执只暴露稳定分类，断线、截断及携带私有正文的本地 HTTP 回归通过。 | 其他协议和 AI 路径的真实日志采样 |
| 123 | 部分实施 | 收信诊断校验构建和非空结果。正式 `3ae8dcd4` 补齐 POP3 和 JMAP 诊断入口，缺凭据或端点返回失败。移动复制件禁刷新复测 9 个普通邮箱全部通过，原资料摘要一致。既有四项实例锁验证通过。 | 首装、升级、畸形配置和真实重新授权 |
| 124 | 部分实施 | 发布记录构建时长、产物和 Cargo 目录逻辑大小；原生回执记录实际加载的 WebView2 版本及 exe 大小。 | 安装包体积、安装后的完整运行时占用和跨版本缓存趋势 |

## 早期验证

- TypeScript、56 组 Vitest 文件中的 302 项测试、Chrome Mock 烟测通过。
- Rust 协议、同步、存储和相关集成共 231 项通过，2 项需要额外数据条件的用例忽略。核心规则定向 9 项通过。通知 URI、退订邮件头和摘要范围等隔离测试 9 项通过。
- Tauri 注册表与桥接清单的 240 条命令一致。此检查核对命令集合，跨版本 DTO 与事件契约仍需补验。
- `pnpm build:app` 已完成生产前端资源构建。记录的静态资源总计 994,168 字节。Tauri 在 `dist` 规范化处返回 Windows `os error 5`，无新版 exe 可验收。源码与旧 release 的身份不得混用。
- 附件流式保存保留 256 MiB 附件上限。复杂 MIME 和 MBX1 加密缓存走原始邮件 96 MiB 的有界兼容路径，超限会明确报错。
- Chrome Mock 的 5 次新页面样本中，首封邮件可操作中位数为 477 ms，范围 461–512 ms。首屏执行约 40.4% 已加载 JS 字符。该基准覆盖浏览器和 Mock IPC，原生 WebView2 结果待测。

## 持续整改验收

- 发布以 `python scripts/verify_reliability.py release` 为入口。最近尝试必须通过，脚本将构建编号、源码和 exe 哈希绑定。原生探针拒绝旧产物和空诊断。身份门禁回归 3 项通过。
- 分页续页失败后暂停自动请求，保留已加载邮件并可手动重试。附件编码前检查已选与在读文件的总量。含临时邮箱确认操作的最新前端 319 项与生产构建均通过。
- 真实库只读快照含 31,476 封邮件。隔离副本从 schema 42 升至 46，邮件数不变，未发现 FTS 映射错误，成功读取 14 个账户、132 个文件夹和统一收件箱。迁移前后均有 1 条历史外键违规（`identities → accounts`）。新建隔离副本中，将未被加密密钥引用的孤立身份原样归档后，外键违规归零，邮件数不变。真实库严格备份仍待处理该历史记录。SQLCipher 加密数据库和正文的离线备份、口令校验与异目录恢复已在隔离样本通过。
- 本机 GreenMail 的真实 SMTPS 到 IMAPS 往返通过。信封入库后逐出正文文件，全文索引仍命中，同一 UID 重取的完整正文与原字节一致。另有 7 项协议集成通过，包括文件夹 CRUD、标记、移动、搜索、IDLE 唤醒与取消。Windows 休眠和网络切换仍待原生验证。
- IMAP 定向回归通过（后端 34、同步 19、应用回放 6）。COPY、APPEND 与 MOVE 的未知结果进入待核验，明确拒绝可见，标记和删除也核对服务端最终响应。注入远端成功后落库失败与二轮回放，确认不会重跑同一写操作。
- 临时邮箱跨重启回归通过。换意图 ID 仍不能重发同内容未决邮件，只读查询不会发起远端操作；历史待核验仅在用户明确核对后可恢复。存储 5 项和应用 9 项通过。
- 严格归档现在会拒绝 FTS 映射错配。旧明文库根据文件头保持可读，真实密文仍要求正确口令；迁移冒烟只写新建的独立副本。
- 本轮全仓 `cargo fmt --all --check`、严格 Clippy 和 `cargo test --workspace --no-fail-fast` 通过。891 项通过、37 项默认忽略。最新 Chrome Mock 烟测通过，原生结论以正式构建回执为准。
- 正式 `pnpm build:app` 通过，release 为 Windows ARM64 PE、33,319,936 字节，前端入口引用的四个资源全部嵌入。前端产物清单无 Mock 分包，源码和 exe SHA-256 已登记在 `artifacts/reliability/release-manifest.json`。
- 正式 release 的原生窗口标题为 Mailbox，真实配置 UI 检查六项通过。真实收信覆盖 14 个账户，8 个 IMAP、1 个 Exchange、4 个临时邮箱首次完成。另 1 个临时邮箱首次返回 `TEMPMAIL_HTTP_FAILED`，用同一 exe 单账户复测约 12 秒完成。两次回执均保留。收信不写远端，正常同步结果落本地。
- 原生 WebView2 真实列表程序滚动 8 秒，455 帧，rAF 间隔 p95 18.3 ms，峰值 19 个挂载邮件行，观察到 166 个不同行，恢复滚动偏移误差为 0。样本未观察到有效焦点，首屏在 CDP 连接前已可用，不能作为冷启动耗时。见 `artifacts/reliability/native-perf.json`。
- 同一正式 release 的 Inbox 刷新复测通过。150 秒内 8 个提交任务全部完成，观测到 20 次成功 quiet 列表查询，列表零卸载、零 loading 挂载、零失败徽标，后台连接峰值 4、容量 6。CDP 观测校准独立于实际样本，回执见 `artifacts/reliability/native-refresh.json`。
- schema 47 为无 RFC 头的会话回退建立规范主题索引，并持久化 RFC 引用边。旧版 4,000 / 8,000 封信封写入分别耗时 18.64 / 81.46 秒，十万封写入超过五分钟后结束旧基准进程。新版同构十万封写入 9.55 秒，列表首页 0.56 毫秒、全文搜索 1.43 毫秒、覆盖检查 364 毫秒。已有十万封 RFC 邮件时，一千封迟到父邮件的 IMAP 提交用时 1.14 秒并验证实际归并。真实库独立副本从 schema 42 升至 47，账户、文件夹和统一收件箱可读。旧 JMAP 批提交与本地复制目前未填全 RFC 头，后续需验收这两个入口。
- 文件选择和粘贴图片共用读取前总量和在读计数，发送会等待尚未编码的附件。新版 321 项前端测试及浏览器烟测、896 项 Rust 测试及严格 Clippy 通过，Rust 默认忽略 37 项。
- schema 47 的 ARM64 release `e843ecea4e1d4c42b1b415b1420feb65` 通过标准构建，耗时约 10 分 35 秒。可执行文件 33,340,928 字节，前端入口四项资源已嵌入，生产包无 Mock 分包。同一 exe 的真实配置原生 UI 六项通过。原生探针已改为等待 Tauri 页面目标出现，再启动 UI 检查。
- 该版本真实账户只读收信首轮 14/14 完成，覆盖 8 个 IMAP、1 个 Exchange、5 个临时邮箱。回执为 `artifacts/reliability/native-20261120T163129Z.json`。资源观察短测采样 20.149 秒、4 次，生成了同构建的 `observation.json` 完成回执，其模式停用 AI、待发和维护 worker。
- `e843ecea…` 的 Windows 主窗口标题为 Mailbox。150.733 秒原生刷新复测中，8 个 IMAP Inbox 任务全部完成，实际成功的安静列表查询 21 次，列表零卸载、零 loading、零失败徽标，后台连接峰值 4 路、容量 6 路。见 `artifacts/reliability/test_native_refresh-receipt.json` 和 `native-refresh.json`。

## 接续验收

- 第 25 项的托盘释放与重开已有上一版原生证据。当前代码还需实测应用锁与托盘联动，历史 HTML 草稿需要无损编辑路径。
- 第 27、28 项还需实际切换网络及系统休眠，测全 worker 空闲和负载突发。收信与通知模式已有 30 分钟原生基线。
- 第 30、31、116 项需分别记录各 AI 路径的输入准备、脱敏档案命中、模型和输出耗时，在隔离样本验证空闲退出和重启，再用本机 NPU 和标注集量化常驻内存、冷启动与质量。
- 账户接入需用真实 Windows 凭据库及供应商复测中断后恢复。真实库归档先保全原样副本，在副本中隔离历史孤儿并保留完整证据，经正式备份与异目录恢复复验。

## 工作区、原生恢复与观测补验

- 选中项、文件夹、设置分类和滚动锚点通过白名单检查点恢复。普通草稿从本地持久 ID 只读恢复，已排程草稿继续由待发箱管理。未保存编辑阻止托盘空闲回收，临时正文只保存在当前会话。本轮测试覆盖锁定时卸载可见编辑器并保留撰写控制器、解锁恢复及迟到附件。历史 HTML 草稿保留原记录和恢复入口。
- 原生 Windows 监听使用生命周期固定的回调上下文，停止时先清除发送端。定向测试覆盖真实注册注销、非阻塞回调、重复注册与迟到回调。验证未切换本机网络或进入系统休眠。
- `runtime_snapshot` 提供七类 worker 的聚合计数，`ai_phase_metrics` 按手动、分诊和收件箱汇总分阶段样本。`scripts/observe_native.ps1 -Seconds 1800 -RuntimeCounters` 在原生观察模式中记录聚合计数和进程树资源。该模式不启动发件、维护和 AI worker。
- 两次独立 ARM64 冷启动分别为 49.1 和 54.5 秒，短文本 HTTP 推理每轮 16 个样本，p95 为 39.2 和 37.0 毫秒。4,840 字合成长文本约 0.51 秒，第二轮推理后私有内存约 1.24 GiB。两次都验证了 NPU 活跃和 6 秒空闲阈值下的正常退出。第二次在空闲窗口收到 26 次健康请求和 26 次无效 JSON 请求。发布目录的 `deid-server.exe` 哈希匹配实测候选。
- 隔离归档保全原证据，候选严格验过备份与异目录恢复后才发布完成标记。SQLCipher 归档及恢复套件 10 项通过。全仓 Rust 919 项通过、37 项默认忽略，格式与严格 Clippy 通过。
- 解锁后立即唤醒收信调度。原生观察模式解锁时仍暂停账户删除回放、修复和索引补建，新增回归后全仓 Rust 920 项通过、37 项默认忽略。前端 332 项通过，Chrome 生产预览两项烟测覆盖实际 reload 恢复。
- 标准 ARM64 release `7ab9aaa4753746bcae6ec26578d2f023` 编译通过，四项入口资源完整，生产包无 Mock 资源。该 exe 实跑离线合成库归档命令，原样证据哈希匹配、严格备份通过、恢复库外键违规 0、隔离 1 条身份。回执 `artifacts/reliability/archive-recovery-cli-goal.json`。
- 该版本真实账户只读收信首轮 14/14 完成，8 个 IMAP、1 个 Exchange、5 个临时邮箱。原生 UI 六项通过，包含分页 IPC、密码遮盖、真实缓存设置及 390 像素下的设置导航。收信回执 `artifacts/reliability/native-20261120T173440Z.json`。
- 同一脱敏发布候选未覆盖默认空闲配置，在真实 NPU 检测后 901.819 秒退出，期间接受 90 次健康请求、拒绝 90 次无效 JSON 请求。回执 `artifacts/reliability/deid-npu-default.json`。
- 标准 release 的真实托盘复测在隐藏 300.229 秒后回收旧 WebView 目标。所属 WebView2 子进程由 6 个（私有内存 332,988,416 字节）降至 0。原应用进程仍存活，单实例唤醒后 776 毫秒恢复同步设置，新目标达到 6 个子进程。细节见 `artifacts/reliability/native-workspace.json` 和对应构建回执。
- 同一 release 的统一收件箱复测覆盖 150.796 秒，8 个 IMAP Inbox 任务完成、19 次成功安静查询，列表零卸载、零 loading、零失败徽标。后台连接峰值 4 路、容量 6 路。进程内计数记录调度唤醒增加 2、通知唤醒增加 5。原生探针通过正常侧栏导航进入统一收件箱，保留了因恢复停留设置页而在起步超时的首次回执。
- 30 分钟原生观察在 `7ab9aaa4…` 完成。基线至结束 1,801.990 秒，同一进程 176 个样本。累计 CPU 增量 27.797 秒，首分钟后私有内存中位数 308.4 MiB、峰值 345.2 MiB。调度计数完成 54 轮、空转 41 轮、跳过 7 轮，通知完成 61 轮、空转 60 轮、处理 1 个项目，两者均无失败轮次。观测未运行 AI、待发和维护。回执 `artifacts/reliability/observation.json`。
- 账户恢复故障回归已覆盖写入中断、旧记录与后来凭据的冲突、未知 OAuth 网络结果及已收到刷新令牌的保全。设置页呈现可执行操作，已验证未知 OAuth 结果不会展示继续接入。
- RFC 引用定向回归覆盖本地复制、JMAP 旧批量提交、生产分页提交、已有邮件补头和迟到父邮件；JMAP 尚未用真实供应商验证。
- AI 评分缺失回归已复现误进入清理候选的问题。修复后验证可读摘要保留、邮件和会话无虚假分数、清理候选只包含实际有分数的邮件。合成模型诊断命令为 `python scripts/run_importance_audit.py`，须匹配最新正式版本。
- 本轮全仓 Rust 格式、严格 Clippy 和测试通过，942 项通过、37 项默认忽略。前端 343 项通过，标准生产资源构建与 2 条 Chrome Mock 烟测通过。终态账户回执仅含版本、账户和意图标识、类型和阶段。
- 独立复核后补齐 AI 清理面板的锁定 DOM 门禁、附件读取中的导航守卫，以及托盘回收的实时确认。只有当前隐藏轮次明确确认无待保全编辑时才回收。锁定时的清理内容卸载、附件读取和回收确认均已有定向回归。
- 标准 ARM64 release `fc626117b3994778a14e6ee60060ccbf` 已通过，构建约 10 分 5 秒，PE 类型 `0xAA64`，可执行文件 33,768,960 字节。入口所需资源均内嵌，生产包无 Mock 分包。Windows 主窗口标题为 Mailbox，真实配置原生 UI 六项通过，回执见 `artifacts/reliability/release-manifest.json` 和 `test_native_audit-receipt.json`。
- 当前 release 真实账户只读收信首轮 13/14。一个临时邮箱返回 `TEMPMAIL_BODY_READ_FAILED`，同构建单独复测通过。合计覆盖 8 个 IMAP、1 个 Exchange、5 个临时邮箱。原始及复测回执为 `native-20261120T183900Z.json`、`native-20261120T184023Z.json`。
- 当前 release 用配置模型在 59.376 秒内完成 24 封合成邮件评分。21 封完全一致，24 封与参考分差距不超过 1 分，参考分至少 3 分的样本降到 2 分及以下为 0，配置阈值为 0。样本标签为开发用参考分。回执见 `artifacts/reliability/importance-audit.json`。
- 当前 release 用回收确认流程完成真实托盘验收。隐藏 301.281 秒后，WebView2 子进程从 6 个（私有内存 302,665,728 字节）降到 0 个。原应用进程仍存活，单实例唤醒后 711 毫秒恢复同步设置。回执见 `artifacts/reliability/native-workspace.json`、`test_native_workspace-receipt.json`。本机应用锁设置保持原状，真实锁定路径另待验收。

## 存量加密、正文维护与分批摘要

- 存量数据库与 blob 的离线转换共六项 SQLCipher 定向回归。覆盖明文到密文、换密、回到明文、新口令异目录恢复、只有 WAL 存在的提交、缺失设置的历史副本、FTS 和原目录哈希不变。待恢复账户接入阻断备份和迁移。明文库混有旧密文 blob 时，恢复也必须逐件成功解密。交互脚本校验 exe 能力、结构化结果及相应完成标记。
- 十万条合成缓存、同秒与不同秒各 20 次暖样下，旧候选查询 p95 为 112.896–118.163 毫秒，新首/深分页为 7.182–10.693 毫秒。十万封邮件加十万条附件的 500 个孤儿候选基准 p95 为 8.868 毫秒。双 SQLite 连接、在途文件锁、共享引用和跨轮尾部均有回归。两秒缓存续扫不会加快常规目录和孤儿 GC 时钟。日志见 `tmp/cache-paging-benchmark.log` 与 `tmp/cache-orphan-benchmark.log`。
- 收件箱摘要 13 项定向回归和局部严格 Clippy 通过。历史回归先复现同轮成功批次被重发，再验证只补缺失。匹配依赖有序请求、模型、账户范围和脱敏上下文。成功分批只在当前进程保留，锁定或取消后无法被迟到任务重新写回。
- 最终 Windows ARM64 release `f465e5b0e3704955ab94726bd9e9dece` 已通过标准构建，用时约 10 分 52 秒，可执行文件 33,875,968 字节。入口四项资源全部嵌入，生产包无 Mock 分包。全仓 958 项 Rust 测试通过，37 项按默认设置忽略；格式、严格 Clippy 与前端 343 项通过。
- 用该 release 对无设置、含 WAL 的隔离副本实跑加密、换密、异目录恢复、解密和 PowerShell 恢复。错误旧口令被拒绝；WAL 内的最新提交、FTS 命中、blob 及源文件 SHA-256 均通过。回执见 `artifacts/reliability/storage-encryption-cli.json`。现有活动资料与 Windows 凭据尚未做切换验收。
- 同一 release 的原生 UI 六项通过，Windows 主窗口标题为 Mailbox，实际加载 WebView2 `157.0.4341.60`，其可执行文件为 3,576,136 字节。Cargo 发布 `build/deps` 两个目录逻辑体积约 2.63 GiB，调试 `incremental` 约 18.94 GiB。见 `test_native_audit-receipt.json` 与 `build-sizes.json`。

## 活动库切换、IMAP 对账与通知突发

- 活动库切换九项回归使用实际 SQLCipher、临时文件和注入的凭据存储。覆盖移动一半后继续、换密写入前后中断、反向移动中断、原目录及口令恢复、活动实例文件锁、启动和备份保护、损坏日志、过期候选、切换后新增资料保护，以及拒绝覆盖中断后由人工设置的不同口令。暂存凭据仅于显式归档时删除，原文件留在对应 case。现有故障注入覆盖进程中断。
- 本地 async-imap 协议流模拟每箱只有一封邮件变化。1 万及 10 万封的完整对账响应分别为 386,697 字节和 4,166,700 字节；QRESYNC 响应均为 45 字节，对账命令从 2 条变 1 条。这不含服务商网络、TLS 或完整会话负载。历史 MODSEQ 须有完整对账基线，SQLite 测试验证删除和标志的事务回滚。生产信封、搜索和对账都验证 matching tagged OK，并拒绝矛盾的 UIDVALIDITY 或 MODSEQ。已复现旧库流式解析吞掉 NO/BAD 会被误当成功，修复后失败轮不跳过待收信封。回执见 `tmp/goal-qresync-scale.log` 和 `tmp/goal-qresync-envelope-green.log`。
- 通知用 SQLite 磁盘库和实际数据库服务测 32 条待办、1,024 条历史记录、每场景 100 个暖样。决策和发出前实时策略校验 p95 在免打扰关闭时从 14.29 毫秒降至 4.29 毫秒，全 VIP 场景由 23.73 毫秒降至 6.76 毫秒，混合免打扰由 28.85 毫秒降至 5.25 毫秒。回归覆盖投递期间启用免打扰、撤销 VIP、关闭通知及覆盖偏好；抑制走批写，投递回执仍逐条确认。此测量不包含 Windows Toast 系统投递。
- Windows ARM64 release `5aaff74346034a609a2505fff31f1f72` 通过标准构建。可执行文件 34,065,920 字节，四项入口资源完整且无 Mock 分包。全仓 Rust 985 项通过、39 项默认忽略，格式、严格 Clippy 与前端 343 项通过。
- 同一正式 exe 对隔离副本完成加密、换密、旧口令拒绝、恢复、解密、WAL、全文索引及 blob 往返。PowerShell 活动库状态查询返回 `idle`，真实配置原生 UI 六项通过。回执见 `artifacts/reliability/storage-encryption-cli.json` 和 `test_native_audit-receipt.json`；活动生产资料的切换故障注入仍待验收。
- 同构建的真实账户只读收信完成 13/14（7 个 IMAP、1 个 Exchange、5 个临时邮箱）。第 8 个 IMAP 账户在首次及定向复测均返回 `IMAP_XOAUTH2_FAILED`，未到达文件夹对账。该账户有早于本轮的 `oauth_network` 记录，旧构建在记录已存在时仍曾收信成功。诊断未取得原始 OAuth 响应，记录保持原状。回执见 `artifacts/reliability/native-20261120T235206Z.json` 和 `native-20261120T235307Z.json`。

## OAuth 刷新预检与恢复提示

- 先在旧实现复现了凭据暂存中断误写 `oauth_network`。新版仅在暂存成功后记录网络窗口。账户接入定向回归 12 项通过，覆盖缺失和空白刷新令牌、暂存中断后的安全中止、既有网络记录字节不变，以及已收到轮换令牌的保全。回执见 `tmp/goal-oauth-preflight-red.log` 和 `tmp/goal-oauth-preflight-green.log`。
- 正式 ARM64 release `43468caec47f449aa780a04a5185e464` 标准构建通过，耗时 934.856 秒，可执行文件 34,066,944 字节。源码和 exe 哈希匹配，四项入口资源嵌入且生产包无 Mock 分包。全仓 Rust 格式、严格 Clippy 和 987 项测试通过，39 项默认忽略；前端 343 项和生产构建通过。
- 同构建真实账户只读收信完成 13/14，同一个 IMAP 账户仍在认证阶段返回 `IMAP_XOAUTH2_FAILED`。其历史未决记录 SHA-256 相同。收信回执完成后，原生探针期间另有一个此前收信成功的 IMAP 账户出现 `oauth_network`。当前证据不含供应商原始刷新响应，未处置两条记录。回执见 `artifacts/reliability/oauth-native-43468cae.json` 和 `native-20261121T002448Z.json`。
- 原生 UI 七项通过，覆盖两条当前网络未决记录的恢复提示和按钮。此次生产资料没有本地暂存中断案例，该分支由故障注入覆盖。原生主窗口标题为 Mailbox，WebView2 为 `157.0.4341.60`。同构建原生列表探针经统一收件箱正常导航，程序滚动 8 秒记录 457 帧、165 行、峰值挂载 19 行、帧间隔 p95 为 16.8 毫秒、最大为 133.4 毫秒，滚动锚点恢复误差为 0，焦点元素保持。该样本未测冷启动或构成版本间性能对照。回执见 `native-audit.json`、`native-perf.json` 和各自的原生构建回执。
- 真实 SQLite 只读测量覆盖 8 个 IMAP 账户、73 个文件夹，其中 46 个有服务端 MODSEQ，9 个已保存匹配的确认基线。诊断收信窗口触及 7 个文件夹，其中 6 个有确认基线。游标结果无法区分 QRESYNC 与全量对账。回执见 `imap-checkpoint-43468cae.json`。

## IMAP 对账回执与真实库分页对照

- 原生收信回执按账户汇总已提交的 QRESYNC、已验证全量、旧对账路径、跳过和失败。登录前失败保留为账户错误。SQLite 定向测试覆盖全量基线和 QRESYNC 删除事务，旧对账报告保留原有语义。脚本只接受白名单内的非负整数计数，不输出文件夹信息或供应商响应内容。
- 真实 SQLite 快照有 51,086 封邮件、14 个收件箱。直接调用现有的键集和偏移存储查询，每页 250 行时前 5,000 行顺序完全一致，无重复。独立快照不运行迁移，探针结束后删除，未复制正文文件。
- 两种查询用同一调试版存储库交替采样，首页及第 5,000 行之后各 50 个暖样。键集/偏移首页 p50 为 26.08/9.05 毫秒、p95 为 43.07/14.45 毫秒；深页 p50 为 30.94/115.80 毫秒、p95 为 43.85/239.95 毫秒。没有测 Tauri IPC、可见首屏或跨版本速度。当前键集首页为每个收件箱取候选并合并，后续需复测减少首页候选的方法。回执 `artifacts/reliability/mail-page-real-storage.json`。
- 正式 ARM64 构建 `2a05ce3fd2f6417d9cb5ae40aa3c2218` 通过，四项入口资源全部嵌入，无 Mock 资源。全仓 Rust 989 项通过、39 项默认忽略，格式和严格 Clippy 通过，生产前端构建通过。发布优化会把部分参数比较编为指令，诊断改用内嵌回执字段加运行时确认核对功能。
- 正式 exe 使用已有 OAuth 凭据运行首轮真实只读收信，13/14 通过。7 个 IMAP 账户完成对账，1 个用 QRESYNC、6 个用完整对账。另 1 个 IMAP 账户返回 `IMAP_XOAUTH2_FAILED`，未计入文件夹对账。单独复测命中账户，QRESYNC 再次提交成功。两次均确认 OAuth 刷新关闭，既有 2 条接入记录哈希一致。聚合回执 `artifacts/reliability/imap-reconciliation-2a05ce3f.json`，原始回执 `native-20261121T005206Z.json`、`native-20261121T005207Z.json`。仍缺分支级延迟、网络字节和峰值内存对照。

## 统一收件箱首页优化

- 统一、无首尾游标的第一屏在只读事务内先排序并选出行号，再取本页信封，复用已存在的过滤和页键结构。续页与指定范围仍按既有文件夹索引定位。存储回归同时比较分类、延后、置顶、同秒游标、零行和插入新邮件后的续页。
- 旧版 101 行首页中位数 10.04 毫秒，同口径偏移查询 2.74 毫秒，未达相对门槛。最终新旧探针均启用 SQLCipher，使用同一份 52,115 封邮件、14 个收件箱的快照，每种页长各 50 个暖样。101 行首页 p95 从 11.46 降至 3.30 毫秒，251 行从 22.81 降至 8.41 毫秒。两版各验证前 5,050/5,020 行顺序与偏移页逐条一致。新版深页 p95 分别为 7.78/21.35 毫秒，同轮偏移对照为 56.69/62.96 毫秒。样本直接调用调试版存储层。回执 `artifacts/reliability/mail-page-first-page-optimized.json`。
- 快照对照测得 `idx_messages_folder_order` 占 836 个 4,096 字节页，约 3.27 MiB。1,000 条固定合成信封的 SQLite 原始写入，有/无该索引分别为 183/168 个 WAL 帧。该对照不含应用索引文本、写入正文与完整收信处理。回执 `artifacts/reliability/mail-page-index-cost.json`。
- 正式 ARM64 release `b4221eff32d44d09be6d4ad68b8abe17` 通过标准构建，四项入口资源完整且无 Mock 分包。Rust 990 项通过、39 项默认忽略，格式和严格 Clippy 通过。真实 WebView2 首轮对 `message_list_page` 发起 120 次只读调用，核对连续 5,000 行无重复，30 次暖样首页、深页 IPC p95 为 10.0、9.1 毫秒。观测窗口显式使用已有 OAuth 令牌，两条未决记录的内容哈希相同。原始回执 `artifacts/reliability/native-page-b4221eff-initial.json`。
- 同一正式包第二轮重复 120 次调用，前 5,000 行无重复，首页和深页 IPC p95 为 13.4、18.7 毫秒。空闲和滚动的帧间隔 p95 均为 33.4 毫秒，所测窗口可见且有焦点，无法将与早期 16.8 毫秒样本的差异归因于滚动。滚动覆盖 165 行、峰值挂载 18 行。两条 OAuth 未决记录仍一致。回执 `artifacts/reliability/native-page-b4221eff.json` 和 `artifacts/reliability/native-perf.json`。

## 原生冷启动与工作区按需加载

- 正式包 `b4221eff` 在 5 个独立空 WebView2 数据目录中运行，沿用真实邮箱资料和已存 OAuth 凭据。进程启动到探针观测到首行的时间上界中位数 1,195 毫秒，范围 1,144–1,459 毫秒，可能保留操作系统缓存。受控重载禁用资源缓存并提前挂载覆盖和跟踪。文档开始时挂载的观察器记录首行 DOM，探针检测到首行可见后取性能计数及覆盖。首行 DOM 中位数 212.7 毫秒，脚本执行计数 111.19 毫秒。资源脚本加载 698,367 个 UTF-16 代码单元，超过本轮 680,000 的相对验收门槛。基线 `artifacts/reliability/native-startup-b4221eff-five.json`。
- ES module 编译用 `v8.compileModule` 跟踪，只累加受控重载期间应用资源的模块编译调用，无法代表后台流式解析的完整 CPU 成本。初版调用计时中位数 0.507 毫秒；覆盖率使用代码单元口径，与静态产物的字节体积分别记录。
- 正式包 `98efed87` 的入口 JS 452,860 字节左右，旧版为 496,614 字节。生产总前端资源从 1,020,602 增至 1,023,299 字节。界面延后加载撰写、联系人和发件箱，草稿工厂保持可同步使用。命令面板关闭时跳过全部命令和文件夹标签计算。编辑器有独立加载边界，联系人和发件箱浮层可取消正在加载的视图或关闭错误反馈。前端 345 项通过，包含模拟加载失败和取消后的迟到结果。
- 新版五轮均加载 655,243 个代码单元，执行覆盖中位数 310,384。冷启动上界中位数 1,136 毫秒，范围 1,119–1,858 毫秒。受控重载首行 DOM 中位数 203.9 毫秒，模块编译跟踪和脚本执行中位数分别为 0.448 和 108.33 毫秒。冷启动最长样本增加，未验证尾部改善。五轮回执 `artifacts/reliability/native-startup-98efed87-five.json`。
- 同一正式 exe 原生烟测确认三个独立分包在首行阶段均未载入。自动化实际打开了发件箱、联系人和空白撰写，列表保持可见。各入口单次点击到见面板的探针耗时为 853、380、416 毫秒，包含自动化操作成本，缺同口径旧版对照。两条既有 OAuth 未决记录逐文件一致。回执 `artifacts/reliability/native-startup-98efed87-workspaces.json`。

## OAuth 端点明确拒绝与恢复记录

- 核心只将原令牌端点的符合约定的 400 JSON 拒绝，或 401 `invalid_client`，作为明确拒绝。拒绝回执须满足完整 UTF-8 JSON、正确媒体类型、已知错误以及令牌字段缺失。重定向、超时、截断、限流或矛盾响应保留为未决。响应体、服务端描述和请求错误原文不进入 IPC 或日志。规范依据为 [RFC 6749 §5.2](https://www.rfc-editor.org/rfc/rfc6749.html#section-5.2)。
- 手动换授权码、手动刷新与后台刷新都复用当前意图核对。明确拒绝且无已暂存新令牌时，只结束本次网络意图与回收自己暂存槽。先保存本地中止终态，清理中断后可续跑，迟到回调不能覆盖终态。后台明确拒绝后冷却一小时，保全已存 access token 和较新的交互授权结果。
- 中止结果未知的刷新前，先写入按账户持久化的刷新限制，其中只保存状态。后续授权码交换仍可发起，授权拒绝或只返回 access token 时保留限制。暂存好的轮换令牌安全进入系统凭据库后解除限制。后台提交失败时仅回读已存 access token，迟到的 IDLE 等调用也不会拿到未提交的网络结果。
- 本机 TCP 定向覆盖明确和不确定拒绝、请求超时与截断、成功字段及空白刷新令牌。应用侧使用隔离 SQLite 和注入的凭据库，包含错意图、未决状态、清理故障和轮换令牌保全。未决中止回归先复现旧实现重投，再校验清理中断、重启恢复、后续拒绝及重新授权成功。全仓 Rust 格式、严格 Clippy 和 1,001 项测试通过，39 项默认忽略。
- 同一版 Rust 核心使用合成无效凭据访问两家真实 OAuth 端点，Microsoft 判定 `OAUTH_INVALID_GRANT`，Google 判定 `OAUTH_INVALID_CLIENT`。真实测试仅采聚合类型与耗时，不读取用户 keyring 或要求授权。回执 `artifacts/reliability/oauth-endpoint-live.json`。
- 正式 ARM64 构建 `2844db261ebd4a429a2ffae344802937` 通过，耗时 705.721 秒，四项入口资源全部嵌入，无 Mock 资源。主窗口标题为 Mailbox，真实配置原生 UI 七项通过，包括两条既有 OAuth 未决记录的恢复入口。两条记录在两轮收信和 UI 验证前后的哈希一致。构建回执 `artifacts/reliability/release-manifest.json`，UI 回执 `artifacts/reliability/test_native_audit-receipt.json`。
- 同构建使用已有凭据只读收信，首轮 7/14 完成（1 个 IMAP、1 个 Exchange、5 个临时邮箱），其余 7 个 IMAP 返回 `IMAP_XOAUTH2_FAILED`。通过的 IMAP 单独复测再次完成 QRESYNC。相隔 105.8 分钟的两次只读回执中，6 个 IMAP 从成功转为失败。7 个失败账户的系统 access 凭据距最后写入 133.0–532.6 分钟。该数据支持过期推断，但无法确定服务端拒绝原因。两个阶段均关闭 OAuth 刷新。回执 `artifacts/reliability/imap-reconciliation-2844db26.json`、`artifacts/reliability/oauth-native-comparison-2844db26.json`。
- 该构建的原生凭据库还有替换中断窗口。先删除主条目再写新凭据，进程中断可能导致主条目缺失，恢复日志将其识别为外部冲突。下一节记录后续修复。依据见 [Microsoft CredWriteW 文档](https://learn.microsoft.com/en-us/windows/win32/api/wincred/nf-wincred-credwritew)。

## Windows 凭据替换与维护脚本兼容

- 短凭据走原生覆盖。长凭据在两个分块槽间交替，先登记清理范围，再写完整分块，最后更新主条目。清理迟于提交，失败后保留索引供重试。Rust 和 Python 都能读取旧分块，维护脚本也能安全写入和显式删除。已提交的分块缺失时返回错误。
- 原生应用、脱敏服务和维护脚本使用同一按 Windows 用户 SID 命名的全局互斥体。接入恢复在一个锁区间内检查并提交全部候选凭据。真实 Windows 单会话探针验证 Rust 等待 Python 释放与同线程嵌套获取，2,048 次无争用锁获取合计 928 微秒，不含凭据操作。现有 22 个凭据目标的存在性和解码后长度在两端一致，包含 2 个旧版分块和 12 个短凭据。回执 `artifacts/reliability/keyring-cross-process-lock.json`、`artifacts/reliability/keyring-reader-parity.json`。
- 中止结果未知的请求时，只把实际发出的旧刷新令牌指纹写入系统凭据库。脚本换入不同值后可继续刷新，重新放回任一已登记的旧值仍被拦截。历史布尔标记没有可比对值，需走应用内重新授权。实际供应商成功轮换仍待验收。
- 正式 ARM64 构建 `efed1a037032418aa7ccb59d75eb9610` 通过，标准构建耗时 690.176 秒，四项入口资源全部内嵌。Rust 格式、严格 Clippy、1,010 项测试和 Python 9 项通过，Rust 有 39 项默认忽略。真实配置 WebView2 原生 UI 七项通过，主窗口标题为 Mailbox。两条历史接入记录在只读诊断和 UI 验收前后哈希一致。
- 同一发布包关闭 OAuth 刷新后，真实只读收信首轮 7/14 完成，6 个 IMAP 报 `IMAP_XOAUTH2_FAILED`，1 个报 `IMAP_LIST_TIMEOUT`。定向复测通过的 IMAP 账户再次完成 QRESYNC。超时账户单独复测仍在发现文件夹阶段约 30 秒超时。回执 `artifacts/reliability/imap-reconciliation-efed1a03.json`、`artifacts/reliability/native-20261121T031750Z.json`。
- 同版脱敏服务使用项目脚本重建和打包，安装布局中的 exe 与构建二进制哈希一致。用合成文本完成 NPU 启动、16 个短文本和 4,840 字符长文本检测，短文本 p95 为 42.62 毫秒。六秒空闲配置实测 8.41 秒退出，包含退出清理时间。此试验用合成鉴权密钥，回执 `artifacts/reliability/deid-keyring-runtime-npu.json`。
- 阅读器轻正文落盘缺口已在隔离 `SQLite` 与合成 MIME 复现。完整正文先入库，迟到的合成轻正文仍覆盖同一 blob，完整标记未变，附件已丢失。该证据复现实际存储调用顺序。回执 `artifacts/reliability/body-preview-overwrite-before.json`。

## 正文缓存隔离与阅读器预览

- 预取正文先写入独立候选文件，发布期间有 GC 保护。SQLite 仅在缺少完整正文时采用候选，并同时提交完整标志、附件状态和 MIME 日期。实测旧实现会使交错测试失败，新实现通过轻正文迟到及先到两种顺序。旧版有正确轻正文标记的缓存仍可预览。历史曾被覆盖且没有可靠标记的文件还需识别与重取。
- 阅读器命中已保存的 IMAP 轻正文时可先呈现纯文本，完整正文成功后自动替换。完整下载失败保留预览及重试。预览读取最高 3 MiB 解码后的缓存，最多返回 32 KiB UTF-8 文本。仅使用完整正文进行回复、转发、原文与附件处理。
- 真实 GreenMail 回环对三种合成邮件各做 10 次协议调用。小文本轻量路径与全量均返回同样 231 字节。12 MiB 附件邮件完整 MIME 为 17,219,314 字节，附件哈希匹配。混合与内联 CID 邮件的轻量路径均返回 `IMAP_TEXT_PARTS_EMPTY`。对照的带括号请求可读出 HEADER、MIME 和正文，原多项目请求缺少括号。此基线未测真实账户首屏。回执 `artifacts/reliability/imap-body-preview-loopback.json`、`artifacts/reliability/greenmail-section-compatibility.json`。
- 隔离库的 UIDVALIDITY 与服务端不一致时，现有完整正文路径仍接受相同 UID。此证据证明缺少校验，沙箱仍是原同一邮件。单独复现也表明现有合成函数会改变 Latin-1 正文字节。回执 `artifacts/reliability/imap-body-preview-loopback.json`、`artifacts/reliability/imap-light-charset-before.json`。
- 正式 ARM64 构建 `842610ad14714f0fa705e4c9152275f0` 通过，四项入口资源全部内嵌。Rust 格式、严格 Clippy、1,015 项 Rust 和 351 项前端测试通过，Rust 有 39 项默认忽略。真实配置原生 UI 七项烟测通过，两条历史接入记录哈希一致。关闭 OAuth 刷新的只读收信首轮 7/14 通过，其余七个 IMAP 返回 `IMAP_XOAUTH2_FAILED`，通过的 IMAP 定向复测再次完成 QRESYNC。回执 `artifacts/reliability/imap-reconciliation-842610ad.json`、`artifacts/reliability/test_native_audit-receipt.json`。
- 同一 release 可打开隔离 Mailbox 窗口并加载隔离 SQLite。该配置的 WebView2 未开放调试端口，Windows 桌面操作管道也不可用，因此缓存预览的原生可见顺序与重试行为仍由前端定向测试证明，未完成隔离界面断言和首屏耗时对照。回执 `artifacts/reliability/native-imap-body-preview-blocked.json`。

## IMAP 正文分段与 UIDVALIDITY

- IMAP 多项 FETCH 按协议加括号。合并响应缺段时只补未取得的段。合成正文保留原始字节和传输编码。嵌套 `.MIME` 缺失或错把文本叶子标为容器时，根据 BODYSTRUCTURE 中受验证的文本类型、字符集和编码重建叶子头。完整正文核对 UID、完整响应及选箱版本。 [RFC 9051 §6.4.5](https://www.rfc-editor.org/rfc/rfc9051.html#section-6.4.5)
- 读取正文前在同一会话的 EXAMINE 核对 UIDVALIDITY，重连后重新校验。批量轻正文分组依据文件夹和版本，保留健康组结果。适配器返回前重新核对本地映射。远端已读等旗标写入在 SELECT 后校验版本，再发送 UID STORE。版本异常时阅读器提示先同步文件夹。 [RFC 9051 §2.3.1.1](https://www.rfc-editor.org/rfc/rfc9051.html#section-2.3.1.1)
- 最终真实 GreenMail IMAPS 回环覆盖五类合成邮件，各做十对完整和轻正文读取。包括 Latin-1、普通 CID 以及只有 HTML 的 CID 邮件。两类 CID 轻正文都识别出真实 HTML 和引用，均没有图片数据或附件节点。完整 12 MiB 附件哈希一致。隔离数据库模拟版本错配时完整读取、轻正文和已读写入均被拒绝，恢复匹配后对照成功，未读数由 5 保持为 5。
- 12 MiB 附件样本，完整和轻正文耗时中位数为 610.02 和 25.56 毫秒，服务端 TLS 下行分别为 17,302,056 和 3,613 字节。两类小 CID 邮件轻正文略慢、协议下行稍高。这是回环协议测量，尚无真实账户首屏对照。最终、初始和中间回执分别为 `artifacts/reliability/imap-body-preview-loopback-after.json`、`artifacts/reliability/imap-body-preview-loopback.json`、`artifacts/reliability/imap-body-preview-loopback-before-cid-header-fix.json`。
- 独立回环测试在 16 KiB、64 KiB、256 KiB、1 MiB、4 MiB 和 12 MiB 各做六对交替请求。按同对请求计算，轻正文耗时优势的中位数依次为 −0.60、0.78、8.49、42.08、171.86 和 485.71 毫秒。完整附件哈希全部匹配，未读数保持为 6。这组数据提供初始阈值的依据，客户端阈值仍需按原生首屏对照校准。回执 `artifacts/reliability/imap-cold-reader-attachment-size-sweep.json`。
- ARM64 正式构建 `6ba903a44a3c4445a30137a83d6271e2` 通过，四项入口资源均已内嵌。Rust 格式、严格 Clippy、1,025 项 Rust 测试和 354 项前端测试通过，Rust 有 39 项默认忽略。真实配置七项原生 UI 烟测通过，两条历史接入记录的哈希一致。禁用 OAuth 刷新后，真实收信通过 7/14，其余七个 IMAP 返回 `IMAP_XOAUTH2_FAILED`，通过的 IMAP 账户再次完成 QRESYNC。回执 `artifacts/reliability/release-receipt.json`、`artifacts/reliability/test_native_audit-receipt.json`、`artifacts/reliability/imap-reconciliation-6ba903a4.json`。
- 同一正式包用正文 IPC 从真实 IMAP 账户读取两封已读邮件，两封都有正文且命中完整缓存。定向复查最近页 41 封已读邮件的本地轻正文缓存，未找到可进行远程补读的候选。真实账户冷缓存下载与首屏时延仍待验收。回执 `artifacts/reliability/native-imap-body-6ba903a4.json`、`artifacts/reliability/native-imap-body-partial-6ba903a4.json`。
- schema 48 为 IMAP UID 映射增加可空 `RFC822.SIZE`，由现有信封请求同批返回。读取时要求文件夹当前 UIDVALIDITY 匹配，坐标改变时清除旧大小。已知达到 1 MiB 且未缓存完整正文的邮件优先读取轻正文，界面明确提供完整正文和附件入口。1 MiB 是根据六档回环测量选择的初始完整 MIME 阈值，真实客户端阈值仍可按首屏观测校准。历史缺大小邮件保持原读法。 [RFC 9051 §2.3.4](https://www.rfc-editor.org/rfc/rfc9051.html#section-2.3.4)
- 完整正文、后台预取及阅读器轻正文发布均在 SQLite 更新条件中核对下载时的 UID 坐标。完整正文引用及缓存账目同事务提交。跨连接更新映射后，旧结果保留当前引用，清理未发布的候选缓存。隔离 GreenMail 冷缓存夹具已核对小邮件及 4 MiB 附件邮件的 UID、空正文引用和附件哈希。该次隔离运行未开放 CDP，Windows TLS 拒绝测试证书，尚未取得原生冷路径时延。回执 `artifacts/reliability/native-cold-reader-isolated-6ba903a4.json`。
- Vite 与 Playwright 的隔离界面夹具覆盖 1251 px 和 480 px。打开邮件各调用一次阅读入口，完整正文调用均为零。点击后完整正文只请求一次，附件出现，轻正文退出。回执 `artifacts/reliability/reader-cold-ui-playwright-schema48.json`。
- 下一步的单附件读取已完成协议原型验证。GreenMail 在嵌套 MIME 中含两个同名附件，目标 `1.2` 分 17 段读取，返回 112,126 编码字节，解码后 81,937 字节，SHA-256 一致。全邮件 4,417,763 字节，3 MiB 同名部件未请求，邮件保持未读。精确 EOF 返回空内容和 `OK`，越过 EOF 返回 `NO`。这项回环测试尚未接入应用 IPC。回执 `artifacts/reliability/imap-remote-attachment-section-greenmail.json`。
- schema 48 的 ARM64 正式构建 `60e0c7b0d6164e9da2d4f9cc821830e5` 经 `pnpm build:app` 通过，四项前端入口资源均已内嵌。格式、严格 Clippy、1,030 项 Rust 和 358 项前端测试通过，39 项 Rust 默认忽略。从 schema 47 升级的回归测试核对版本登记、原 UID 映射和历史空大小。回执 `artifacts/reliability/release-receipt.json`、`artifacts/reliability/rust-receipt.json`、`artifacts/reliability/frontend-receipt.json`。
- 同一正式包在真实配置通过七项原生 UI 烟测。仅用已有 OAuth 凭据的收信通过 7/14，其余七个 IMAP 账户为 `IMAP_XOAUTH2_FAILED`，通过的 IMAP 账户再次完成 QRESYNC，两条历史接入记录的哈希一致。新 IPC `message_open_reader` 可读取两封已读邮件，均为完整缓存命中。真实账户的大邮件冷缓存分支和原生首屏时间仍待验收。回执 `artifacts/reliability/test_native_audit-receipt.json`、`artifacts/reliability/imap-reconciliation-60e0c7b0.json`、`artifacts/reliability/native-imap-open-reader-60e0c7b0.json`。
- 修复前的 `imap-proto 0.16.7` 将 `RFC822.SIZE` 解析为 `u32`。定向协议复现确认，从 4,294,967,296 字节起整条 FETCH 解析失败，原会话直接 EOF。新会话省略大小字段能读取信封，原同步重试仍带大小。回执 `tmp/audit18-rfc822-size.log`、`tmp/audit18-rfc822-session.log`。 [RFC 9051 §9](https://www.rfc-editor.org/rfc/rfc9051.html#section-9)

## IMAP 单附件按需保存

- 预览点击「查看附件」后查询 `BODYSTRUCTURE`。普通 Base64、quoted-printable、7bit、8bit MIME 叶子可单独保存。同名项按顺序区分；嵌入邮件、复杂容器和二进制 literal8 等保留完整邮件入口。客户端使用短期标识指向对应远端 MIME 分段，本地附件仍使用完整邮件解析索引。
- 下载通过检查 UID、UIDVALIDITY、分段和分块偏移的 `BODY.PEEK` 读取，逐块解码并写入同目录临时文件。每段先验证完成响应；解析和输出有独立上限。保存前校验取消状态和本地 UID 坐标，在数据库写锁内进行无覆盖发布。GreenMail 省略分段偏移后空格的响应经定向兼容测试。
- 生产 Rust 后端在真实 GreenMail IMAPS 定向测试中只读取嵌套 MIME 目标 `1.2`，解码 450,571 字节且 SHA-256 一致，TLS 下行 623,276 字节。整封 MIME 为 4,922,209 字节，3 MiB 的同名附件未传输。旧 UIDVALIDITY 在写入前被拒绝，Seen 保持为 false。回执 `artifacts/reliability/imap-remote-attachment-backend-greenmail.json`。
- Vite 与 Playwright 隔离夹具验证从正文预览选择第二个同名附件，只发送一个远端保存请求，未调用完整正文，也未传本地附件序号。480 px 下两项均在视口内。回执 `artifacts/reliability/remote-attachment-playwright.json`。
- ARM64 正式构建 `5e15cd16f06141c6802c474cce576dbc` 通过标准 `pnpm build:app`，四项前端入口资源均内嵌。格式、严格 Clippy、1,038 项 Rust 和 364 项前端测试通过，39 项 Rust 默认忽略。回归覆盖跨连接 UID 改写后拒绝发布并清理暂存、取消和大小限制，以及远端标识不会退回本地序号匹配。回执 `artifacts/reliability/release-receipt.json`、`artifacts/reliability/rust-receipt.json`、`artifacts/reliability/frontend-receipt.json`。
- 同一正式包通过真实配置七项原生 UI 烟测。仅使用已有 OAuth 凭据的收信通过 7/14，其余七个 IMAP 账户认证失败。两条历史接入记录哈希一致。附件列表 IPC 复测中，两封优先选取的历史邮件缺 UID 映射而被安全拒绝，四封映射有效的已读邮件成功返回空清单。该 IMAP 账户暂无同时满足有效 UID、已读和本地附件提示的候选，真实账户含附件的列表和原生落盘仍待验收。回执 `artifacts/reliability/imap-reconciliation-5e15cd16.json`、`artifacts/reliability/native-imap-attachment-list-5e15cd16.json`、`artifacts/reliability/native-imap-attachment-coordinates-5e15cd16.json`。

## IMAP 63 位邮件大小

- 普通信封读取、带 QRESYNC 校验的读取、最小信封兼容路径及轻正文解析保留 `RFC822.SIZE` 的 63 位有效范围。大小仍沿原 FETCH 顺带读取，无额外往返。锁定的 `imap-proto 0.16.7` 与 `async-imap 0.11.3` 使用本地窄补丁，许可证、上游提交号和原包源码一并保留。存储使用现有 SQLite `INTEGER`，无需迁移，超出 `i64::MAX` 的写入拒绝并回滚整批。回归还核对 UID、旗标、游标、重复同步和通知。 [RFC 9051 §9](https://www.rfc-editor.org/rfc/rfc9051.html#section-9)
- 已知大小达到 512 MiB 响应缓冲上限时，阅读器保留轻正文和单附件入口。后台和前台的轻正文读取遇到分段失败时，共用完整响应缓冲上限，大小未知时也不自动回退到完整读取。480 px 隔离 Playwright 验证没有轻正文时仍能列出和保存所选附件，完整正文请求为零。回执 `artifacts/reliability/imap-wide-size-reader-playwright.json`。
- 生产后端在真实 GreenMail 加 TLS 中继中以合成邮件验证，跨 32 位大小的定向改写保留了 4,294,967,296 与 9,223,372,036,854,775,807 两个精确数值，主题、UID、已读和星标不变。两条独立信封读取路径均仅执行一次 LOGIN、EXAMINE、FETCH。4 GiB 广告样本返回 602 字节轻正文，最大值广告样本的文本叶子超限时未整封读取。回执 `artifacts/reliability/imap-wide-size-greenmail.json`。
- 历史邮件缺 UID 映射的只读抽查发现，同一真实 IMAP 收件箱有 182 封解绑邮件，全数仍有本地缓存引用且文件可读；173 份以 HTML 开头。数据库和缓存前 64 KiB 均未提供可用 RFC Message-ID，六封带附件提示的历史邮件也是如此。这组样本只证明本地档案存在，无法凭主题或发件人重新绑定远端 UID。回执 `artifacts/reliability/imap-history-repair-identity-coverage.json`。
- ARM64 正式构建 `6bf806c0f74a412dafb2bd251a45f603` 通过标准 `pnpm build:app`，四项前端入口资源均内嵌。格式、严格 Clippy、1,043 项 Rust 和 365 项前端测试通过，39 项 Rust 默认忽略。回执 `artifacts/reliability/release-receipt.json`、`artifacts/reliability/rust-receipt.json`、`artifacts/reliability/frontend-receipt.json`。
- 同一正式包通过真实配置七项原生 UI 烟测。仅使用已有 OAuth 的收信通过 7/14，其余七个 IMAP 账户返回 `IMAP_XOAUTH2_FAILED`，通过的 IMAP 账户复验仍走 QRESYNC。两条历史接入记录哈希一致。`message_open_reader` 复测的两封真实邮件均命中缓存。合成超大尺寸的证据来自 GreenMail 协议回放，真实账户冷缓存首屏和附件落盘待验收。回执 `artifacts/reliability/imap-reconciliation-6bf806c0.json`、`artifacts/reliability/native-imap-open-reader-6bf806c0.json`。

## IMAP 历史本地档案

- 阅读器在原有数据库读取中识别 UID 缺失或失效的 IMAP 历史邮件，离线展示已有完整正文、轻正文或信封。打开后自动标读与本地旗标、移动、复制、标签及垃圾邮件整理均沿用既有账户权限，档案操作只更新本地，既有 outbox 记录由原机制处理。
- 找副本要求可靠的原始 Message-ID 和当前文件夹 UIDVALIDITY。在只读 IMAP 会话中搜索最多 32 个候选，逐封只取 Message-ID 头并精确核对。远端候选只有同时具备有效本地 UID 映射和相同 Message-ID 才能直接打开。用户须再点击一次，流程不会改写档案与远端的映射。缺少可靠原始标识的历史档案可手动搜索。 [RFC 9051 §6.4.4](https://www.rfc-editor.org/rfc/rfc9051.html#section-6.4.4)
- GreenMail 2.1.8 通过生产后端验证，从三个搜索候选中选出唯一精确匹配，并拒绝重复与旧 UIDVALIDITY，查找前后保持未读。对可校验的远端所选头字段兼容省略末尾空行。当前依赖遇到仅返回 `ESEARCH` 的服务器会安全返回查找错误。回执 `artifacts/reliability/imap-archive-locator-greenmail.json`。 [RFC 9051 §7.3.4](https://www.rfc-editor.org/rfc/rfc9051.html#section-7.3.4)
- Playwright 在 1251 px 验证无可靠标识的档案仍显示已有正文与附件，查找和完整正文请求均为零。在 480 px 验证仅请求一次查找，原正文在结果返回后继续显示，按 Enter 激活独立按钮后才打开副本。回执 `artifacts/reliability/imap-archive-reader-playwright.json`。
- 真实历史抽查中的 182 份缓存缺少可核对的原始 Message-ID。已有本地内容可阅读，缺失的原始 MIME 或附件仍需要可靠标识及可取回的原件。回执 `artifacts/reliability/imap-history-repair-identity-coverage.json`。
- ARM64 正式构建 `090af1b618414189b40b81ab66e16e35` 通过标准 `pnpm build:app`，四项入口资源均内嵌。格式、严格 Clippy、1,057 项 Rust 和 376 项前端测试通过，39 项 Rust 默认忽略。回归覆盖档案与有效 UID 混合批量操作、整夹标读、从垃圾箱移回及原有待回放意图。回执 `artifacts/reliability/release-receipt.json`、`artifacts/reliability/rust-receipt.json`、`artifacts/reliability/frontend-receipt.json`。
- 同一正式包在真实配置下通过七项原生界面检查。两封有历史附件提示的真实已读邮件均返回本地档案和可读正文，远端下载为零，未取得完整附件内容或可靠标识。仅使用已有 OAuth 的收信探测通过 7/14，七个 IMAP 账户返回 `IMAP_XOAUTH2_FAILED`。成功的 IMAP 账户两次命中 QRESYNC，历史接入记录一致。回执 `artifacts/reliability/test_native_audit-receipt.json`、`artifacts/reliability/native-imap-archive-090af1b6.json`、`artifacts/reliability/imap-reconciliation-090af1b6.json`。

## 撰写附件传输

- 原生 WebView2 对文件和粘贴图片按 512 KiB 读取，按偏移写入 Rust 进程内暂存，进度按已接收字节推进。暂存有总容量上限，完整句柄不可修改，取消和移除释放暂存。锁定会取消未完成导入，完整句柄在锁定期间不可读取。
- 自动保存、主动保存、排程与立即发送共用附件来源校验，持久草稿和发件箱仍使用现有快照。草稿与撤销恢复支持只返回句柄，旧 IPC 调用可继续提交或读取 Base64。撤销恢复保留编辑时的原始正文和签名开关。纯附件草稿可自动保存，强制卸载时先取消未完成导入再保存其余内容。
- 主窗口 CSP 允许 Tauri 自带的本机 IPC 地址，邮件正文沙箱独立禁止连接。旧正式包 `090af1b6` 的 Chromium 测量在 Tauri 调用入口截取。25 MiB 文件的草稿请求约 34.95 MB，单次 JSON 序列化中位数约 64.7 ms，粘贴约 70.3 ms。旧包的隔离配置 WebView2 调试端口未开放，缺少旧版原生 IPC 耗时。回执 `artifacts/reliability/compose-attachment-baseline-090af1b6-chromium.json`。
- ARM64 正式构建 `f67c5c466f3e4b6db6307724f84de394` 通过 `pnpm build:app`，格式、严格 Clippy、1,060 项 Rust 和 383 项前端测试通过。四项入口资源均内嵌。正式页面经 Chromium 在 1、10、25 MiB 下重复文件选择及粘贴各三次，25 MiB 的草稿请求分别为 404 和 385 字节，无 Base64。480 px 验证进度可见、取消操作支持键盘且完成回包随后释放句柄。回执 `artifacts/reliability/compose-attachment-candidate-f67c5c46-chromium.json`。
- 同一正式包在真实 WebView2 中确认 25 MiB 内容分 50 块通过二进制 IPC，三次中位数 1,322.5 ms，错位及释放后写入均被拒绝。真实配置下七项 UI 检查通过，收信探测通过 7/14，七个 IMAP 账户返回 `IMAP_XOAUTH2_FAILED`，历史接入记录一致。回执 `artifacts/reliability/compose-attachment-native-f67c5c46.json`、`artifacts/reliability/test_native_audit-receipt.json`、`artifacts/reliability/imap-reconciliation-f67c5c46.json`。
- 隔离 SQLite 测试验证以新句柄恢复的附件字节和元数据一致。首次独立原生草稿往返尝试中 WebView2 未提供可用的调试端点，未执行写草稿和排程。旧版原生 Base64 对照缺测，当前结果可量化 JSON 请求缩减和二进制链路的绝对耗时。
- 后续隔离启动移除子进程的 `USERPROFILE` 覆盖并使用独立 `HOME`，保持独立 WebView2 数据目录，调试端点可用。同一正式包保存 1,048,593 字节附件后释放原句柄并重启进程。重开、取消排程恢复、再次编辑落盘均逐字节一致，SQLite 核实取消且没有远端 ID。回执 `artifacts/reliability/compose-attachment-durable-isolated-f67c5c46.json`。
- 正式包 `f67c5c46` 在 WebView2 以 25 MiB 负载扫测六档。128、256、512 KiB 完整暂存的中位数分别为 2,345、2,366、2,535 ms。同一会话内 1、2、4 MiB 分块经过二进制通道并被 Rust 上限拒绝，耗时分别为 2,460、2,575、2,577 ms。这组数据未显示增大分块能降低整文件传输耗时，且大分块未完成暂存。回执 `artifacts/reliability/compose-attachment-chunk-sweep-f67c5c46.json`。
- Windows 选档由独立 STA 线程持有系统多选对话框。Rust 从打开的文件句柄核对配额和长度，通过现有附件暂存分块读取。界面只获取文件名、MIME 类型、进度、错误和句柄。剪贴板和其他 Tauri 平台继续走二进制 IPC。保持原 Tauri 和 WebView2 绑定版本。 [Windows 系统选档](https://learn.microsoft.com/windows/win32/api/shobjidl_core/nn-shobjidl_core-ifileopendialog)
- 正式包 `5a95b683d09c484b853b3a6e2a17361b` 通过标准 ARM64 构建，四个入口资源均内嵌。格式、严格 Clippy、1,063 项 Rust 和 386 项前端测试通过。回执 `artifacts/reliability/release-receipt.json`、`artifacts/reliability/rust-receipt.json`、`artifacts/reliability/frontend-receipt.json`。
- 同机隔离 WebView2 随后交替运行旧、新两版各三轮。25 MiB 系统选档从确认到 IPC 回包的中位数为 2,366→169 ms，到附件条目出现为 2,368→170 ms。旧版每轮 50 次分块写入，新版均为零，系统选择 IPC 返回 178 字节。三轮新包均在保存前移走合成源文件，重启原生进程及 WebView2 后逐字节读回。另以 1,048,593 字节完成草稿重开、排程取消和再编辑，全程使用隔离应用资料。回执 `artifacts/reliability/compose-attachment-picker-comparison-5a95b683.json`、`artifacts/reliability/compose-attachment-durable-isolated-5a95b683.json`。
- 同一正式包通过真实配置七项原生 UI 烟测。收信仅使用现有 OAuth 凭据，7/14 项成功，另七个 IMAP 账户返回 `IMAP_XOAUTH2_FAILED`。成功的 IMAP 账户两次命中 QRESYNC，历史接入记录保持一致。回执 `artifacts/reliability/test_native_audit-receipt.json`、`artifacts/reliability/imap-reconciliation-5a95b683.json`。

## 阅读器 WebView2 缓存

- 正式包 `5a95b683` 在 WebView2 `157.0.4341.60` 使用隔离合成邮件验收。49 次实际阅读操作触发 29 次 `message_open_reader`，全部来自本地正文。约 10 MiB 估算正文在缓存预算内重复命中，第四封按 LRU 淘汰最久未访问项。约 34 MiB 估算正文两次都触发 IPC，返回后同一工作集仍可命中缓存。
- 每个检查点三次 GC 后取 JS 堆中位数。小正文时 5.48 MiB，三封大正文时 21.79 MiB，超限访问后 21.92 MiB，三轮八封大正文交替访问后 22.03 MiB，再次循环命中固定工作集后 22.09 MiB。夹具用 HTML 注释填充，不包含图片解码或复杂 DOM。这组数值覆盖渲染页的 JS 堆，真实邮件的总工作集与长时间内存仍待测量。回执 `artifacts/reliability/reader-webview2-memory-5a95b683.json`。

## 原生正文重复解析和访问账目

- 复用按正文版本划分的本地完整渲染，合并同版本并发解析。缓存最多 48 项，正文和元数据按约 8 MiB 内存预算逐出。独立发布的明文在引用仍有效且文件标记一致时可跳过再次读盘。历史固定引用仍读入并比对内容摘要，密文仍先通过认证解密。源邮件归档范围、IMAP 轻正文入口和附件按需获取沿用现有逻辑，锁定和取消会使过时结果失效。
- 使用共享只读连接一次取得完整正文引用和账目。引用及正文大小一致、访问时间仍在 20 秒内时跳过写队列。到期及缺账目仍由 writer 条件更新，保留逐出年龄语义。
- 正式旧包 `5a95b683` 使用隔离 WebView2 和 49 封合成邮件建立基线。反复打开 423,117 字节的多段 MIME（内联 CID 和普通附件）中位数 6.3 ms，独立 Rust 解析加渲染中位数 3.16 ms。重复读取不增加 WAL，但在约 1.1 秒 SQLite 写锁下，近期重访均需约 1.20 秒才返回。回执 `artifacts/reliability/body-cache-baseline.json`、`artifacts/reliability/body-cache-standalone.json`、`artifacts/reliability/body-cache-pressure-baseline.json`。
- ARM64 正式包 `8cd8bb99fba9415193022d39baa72a8c` 由 `pnpm build:app` 构建，四个入口资源均内嵌。格式、严格 Clippy、1,069 项 Rust 和 386 项前端测试通过。新增回归覆盖同版本并发合并、等长数据替换、锁定后拒绝迟到结果、超限跳过、固定/密文快路径约束及账目窗口。SQLite 查询计划对邮件主键和访问账目主键各执行一次索引查找。
- 同机隔离 WebView2 对照中，固定引用的多段 MIME 重访 p50/p95 从 6.3/7.9 ms 降到 3.5/4.2 ms，版本化引用为 5.8/6.3→2.5/2.9 ms。固定引用首次读取多段 MIME 样本 p50 6.4→6.2 ms，p95 7.5→9.1 ms（12 封）。固定和版本化引用的 24 个非空阶段回包摘要全部一致。回执 `artifacts/reliability/body-cache-final.json`、`artifacts/reliability/body-cache-versioned-baseline.json`、`artifacts/reliability/body-cache-versioned-final.json`。
- 在同样的 1.1 秒 SQLite 写锁下，四次近期正文从旧包 1,195–1,213 ms 降为新包 7.8–11.1 ms，并在写锁释放前返回。新包正常 writer 对照仍耗时约 1.19 秒，访问账目与 WAL 保持一致。等长覆写固定引用后读到新正文。回执 `artifacts/reliability/body-cache-pressure-final.json`。
- 同一正式包通过七项真实配置 UI 烟测。两封真实本地档案各复读三次，六次回包与首次完全一致，远端下载为零，均无可验证远端标识。只用现有 OAuth 的收信探测通过 7/14，另七个 IMAP 账户仍返回 `IMAP_XOAUTH2_FAILED`，现有接入记录保持一致。隔离 WebView2 重跑 49 次阅读操作仍触发 29 次正文 IPC，末次 GC 后 JS 堆中位数 22.10 MiB。回执 `artifacts/reliability/native-imap-archive-8cd8bb99.json`、`artifacts/reliability/imap-reconciliation-8cd8bb99.json`、`artifacts/reliability/reader-webview2-memory-8cd8bb99.json`。

## 统计与退订扫描取消

- 统计概览、热力图、单日发件人、存储用量使用独立请求标识。取消会唤醒正在等待读取许可的请求，并通过 SQLite 进度回调中断执行中的查询。存储用量遍历逐项检查取消，应用锁定触发原生取消。新请求可在旧请求退出后重试。页面取消后保留已有结果，切换日期时取消旧详情。 [SQLite 进度回调](https://www.sqlite.org/c3ref/progress_handler.html)
- 旧版 `8cd8bb99` 在隔离 WebView2 的 35 万条合成邮件中执行退订扫描。三次均在七日邮件查询阶段取消。取消确认 2.1–3.2 ms，工作器释放扫描名额 676.0–714.3 ms，中位数 686.9 ms。
- ARM64 正式包 `282b93189cf94576bb589789ae565dd3` 通过 `pnpm build:app`，用时 728.217 秒，四项入口资源均内嵌。格式、严格 Clippy、1,072 项 Rust 和 389 项前端测试通过，39 项 Rust 测试默认忽略。存储回归验证实际收到 `SQLITE_INTERRUPT`，同一连接的下一条查询正常执行。
- 同规格 35 万条合成邮件的候选对照中，三次退订取消后 6.2–10.5 ms 释放名额，中位数 8.7 ms，随后每次均正常扫描 800 封。四类查询在取消后分别用时 3.7 ms（概览）、5.3 ms（热力图）、3.9 ms（单日发件人）和 8.2 ms（存储用量）。提前取消和重复取消均可处理，重试数据与正常读取一致。回执 `artifacts/reliability/local-scan-cancel-baseline-8cd8bb99.json`、`artifacts/reliability/local-scan-cancel-native-282b9318.json`。
- WebView2 设置页验证忙时取消后保留已有统计卡片及热力图，缓存页首次用量扫描也可停止，两处重试均成功，取消未触发错误提示。原生 IPC 与界面两轮在启动后取样，五张业务表和设置文件摘要一致。回执 `artifacts/reliability/local-scan-cancel-webview2-282b9318.json` 及两份对应的 `-readonly.json`。
- 同一正式包在真实配置下通过七项原生 UI 烟测。只用现有 OAuth 的收信探测通过 7/14，另七个 IMAP 账户仍返回 `IMAP_XOAUTH2_FAILED`。通过的 IMAP 账户两次完成 QRESYNC，两条既有接入记录保持一致。回执 `artifacts/reliability/test_native_audit-receipt.json`、`artifacts/reliability/imap-reconciliation-282b9318.json`。

## 数据库服务资源基线

- 在三个独立进程中使用生产 `DbService`，每轮加载含 2,048 条合成身份的明文库，每阶段采三次 Windows 宿主指标。三轮的句柄与线程变化一致。触发对外停止接单、但仍持有一个服务引用时，搜索和常规工作线程仍在。释放最后一个引用后，三个样本均回到初始的 74 句柄、4 线程。常规读取后进程私有内存约 5.98–6.00 MiB，最后回落至 1.48–1.50 MiB。进程采样覆盖宿主开销，页缓存实耗与命中率待按连接采集。回执 `artifacts/reliability/db-service-connection-baseline-20261121.json`。
- 另以正式包的 ARM64 SQLCipher 库采集 SQLite 连接级页缓存。合成 12,000 行邮件元数据中，每组 24 次查询各返回相同的 120 行。明文 mmap 模式下，新开读写连接的查询命中／缺页为 24／24，两个复用只读连接为 46／2，后者每连接实际页缓存 13,752 字节。密文模式分别为 4,056／1,824 和 5,728／152，后者每连接 344,504 字节。两轮原始输出一致，测量范围为 SQLite pager，实际 IPC 性能与生产负载待对照。回执 `artifacts/reliability/db-page-cache-sqlcipher-20261121.txt`。
- 短身份查询复用对照使用生产 `MailboxStore` 和 `DbService`。每组 1–5 条合成身份，各有 600 对计时，另有 20 对预热。逐字段结果一致，重复开库 p50 为 2.21–3.84 ms，共享只读连接为 0.085–0.144 ms。合成 SQLCipher 库的独立直连对照有 8 对计时，反复开库 p50 为 231.69 ms，保留单个读写连接为 0.053 ms。密文结果仅说明开库、密钥验证及初始化的综合成本。回执 `artifacts/reliability/db-shared-reader-plaintext-20261121.json`、`artifacts/reliability/db-shared-reader-cipher-direct-20261121.json`。
- 身份、签名、模板列表和渲染、规则列表、保存搜索改为异步共享只读连接。正式包 `876cf383` 和 `13cdfffb` 用同一夹具，在同一 WebView2 上按旧、新、新、旧四轮独立启动。每轮六个命令各采 80 个暖样，另有 30 组四查询并发。六个暖调用的中位数与 p95 均下降。保存搜索中位数 3.30–3.45→1.30 ms，并发中位数 7.05–10.25→2.40 ms。模板渲染首次显式调用旧版 4.1、4.3 ms，新版 6.1、3.0 ms，未显示一致改善。五次本地提交后的四组并发读取均看到新值，模板输出和错误契约保持一致。回执 `artifacts/reliability/db-shared-reader-native-13cdfffb.json`。
- ARM64 正式包 `13cdfffb608f413894048e9119c19495` 经 `pnpm build:app` 构建，四项入口资源内嵌，格式、严格 Clippy 和 1,084 项 Rust 测试通过。真实配置下 14/14 个账户在开启正常 OAuth 刷新时收信成功，此前恢复的两个 Microsoft 账户再次完成令牌轮换与收信。原生 UI 七项通过，暂存与未决记录均为 0。回执 `artifacts/reliability/normal-oauth-13cdfffb-full.json`、`artifacts/reliability/test_native_audit-13cdfffb-receipt.json`。

## 正常收信与 OAuth 未决恢复

- 正式包 `282b9318` 的历史 7/14 回执使用了只读既有 access token 的模式。随后允许正常 OAuth 刷新的同包复测为 6/8 个 IMAP 成功，其中五个在取得并提交新 access token 后收信。两个仍失败的 Microsoft 账户在刷新前均被旧 `oauth_network` 记录拦住。一条有已收到的新刷新令牌，另一条只有匹配现用凭据的 access 暂存记录。脱敏回执 `artifacts/reliability/normal-oauth-282b9318-all.json`。
- 过期未决 Microsoft 刷新在校验服务器、账户配置和现用凭据后，先提交已暂存的新凭据，再建立新的刷新意图。连接建立前和本地工作器启动失败等可确认未发送的尝试会结清。已发送但结果不明的请求按供应商规则保留未决保护，明确的交互授权请求沿用现有单次交换。 [Microsoft 刷新令牌规则](https://learn.microsoft.com/en-us/entra/identity-platform/refresh-tokens)
- Windows ARM64 正式包 `876cf38356194b7ba023ea8e30eb7490` 通过 `pnpm build:app` 和内嵌入口资源校验。全仓格式、严格 Clippy 和 1,084 项 Rust 测试通过，39 项默认忽略。正常 OAuth 模式下，真实收信 14/14 通过，包含 8 个 IMAP、1 个 Exchange 和 5 个临时邮箱。两个旧未决账户的 access 和 refresh 凭据均提交新版本，记录均结清。其中一个账户实际同步到一封新邮件。新进程的真实配置原生 UI 七项通过，未决及暂存项均为 0。回执 `artifacts/reliability/normal-oauth-876cf383-full.json`、`artifacts/reliability/test_native_audit-876cf383-receipt.json`。

## WAL 维护与数据库升级

- 正式包同一 ARM64 SQLCipher 静态库的隔离探针报告 SQLite 3.46.1。SQLite 上游在 3.51.3 修复了罕见的 WAL 数据完整性问题。候选 `rusqlite 0.40.0` 内含 SQLCipher 4.14.0，捆绑的加密版 SQLite 为 3.51.3。升级须验证现有明文及密文库读取、SQLCipher 备份恢复和正常收信。 [SQLite 说明](https://www.sqlite.org/wal.html#walreset) · [候选捆绑头文件](https://raw.githubusercontent.com/rusqlite/rusqlite/v0.40.0/libsqlite3-sys/sqlcipher/sqlite3.h)
- 第 15 项使用补丁版 `rusqlite 0.40.2` 和 `libsqlite3-sys 0.38.2`。后台只处理当前可回写的 WAL 帧，按实际回写帧数标记完成或未完成。手动维护通过阻塞工作器发起一次不等待锁的截断，并保留忙状态。常规写入仍依赖 SQLite 自带的自动 checkpoint。针对旧引擎的定向回归先复现版本低于修复线、截断等待活跃读者，升级后验证了版本、忙状态、部分回写与读者释放后的完整回写。 [选用版本的捆绑头文件](https://raw.githubusercontent.com/rusqlite/rusqlite/v0.40.2/libsqlite3-sys/sqlcipher/sqlite3.h)
- 正式包 `19b6c968` 使用旧引擎 3.46.1 的独立样本，成功读取只有 WAL 才含的新邮件，校验并恢复旧明文备份，恢复且解密旧 SQLCipher 备份。三份可读结果的完整性检查及外键检查通过，邮件标题、全文检索和正文一致，错误口令拒绝恢复，原始输入哈希相同。回执 `artifacts/reliability/wal-engine-compat-19b6c968.json`。
- 在 SQLite 3.51.3／SQLCipher 4.14.0 上，每种策略三轮各 1,200 次写入，均有持续读取的事务。旧单次 1,500 ms 等待策略的最大写入延迟为 1,728.6–1,773.2 ms，每轮各一次超过 500 ms。自然 checkpoint、后台 PASSIVE 和手动不等待截断均无超过 100 ms 的写入，最大值分别为 47.89、20.01 和 0.35 ms。部分回写时 PASSIVE 即使 `busy=false` 也会标记未完成。12 组快照、最终值与完整性通过，读者释放后 WAL 均可截断为零。该对照使用本地明文合成库，不包含真实同步或密文写入吞吐。回执 `artifacts/reliability/wal-checkpoint-policy-19b6c968.json`。
- ARM64 正式包 `19b6c96822574542823d47c7a31cbf5a` 的四项入口资源均内嵌，格式、严格 Clippy 和 1,086 项 Rust 测试通过，39 项默认忽略。35 万封隔离 WebView2 回归中，四种取消后的工作线程退出为 4.2–7.1 ms，退订扫描 7.0–9.6 ms 释放名额，业务数据与设置摘要一致。真实配置下启用正常 OAuth 刷新，14/14 个账户完成收信，正常新增两封邮件。七项原生 UI 检查通过，OAuth 暂存和未决均为 0。回执 `artifacts/reliability/local-scan-cancel-native-19b6c968.json`、`artifacts/reliability/normal-oauth-19b6c968-full.json`、`artifacts/reliability/test_native_audit-19b6c968-receipt.json`。

## 启动日期整理与旧库迁移

- 历史入库日期兜底修正按摘要主键续扫，单次最多扫描 200 条。邮件日期、AI 正文失败次数和两个修复游标在同一事务提交。无命中的批次也保存位置。历史恢复结束后，MIME 日期回填从校正后的游标开始，复用共享读写队列，文件读取和解析在写事务之外完成。修复达到当轮预算后分轮续扫，锁定时停止开始新批。定向回归覆盖事务失败回滚和旧 MIME 游标已经越过待修邮件的情况。
- 在由真实历史 DDL 生成的 v42 明文合成库上，10,000 和 50,000 封样本分别恢复 5,000 和 25,000 条历史日期。5 万封场景中旧单次事务为 714.1 ms；首次分批候选 p95 为 28.6 ms、最大 45.8 ms，整轮为 1,248.2 ms。在同时编译正式包时，最终源码的批次 p95 为 51.2 ms、最大 68.9 ms，整轮为 2,045.4 ms。旧版、首次分批和最终测量的并发列表 p95 分别为 1.37、2.56、5.12 ms。重开续跑、重复执行、原输入哈希、完整性、外键和逐行数据校验均通过。三组负载为单轮合成样本。回执 `artifacts/reliability/startup-heal-v42-db-baseline-19b6c968.json`、`artifacts/reliability/startup-heal-v42-db-candidate.json`、`artifacts/reliability/startup-heal-v42-db-final-candidate.json`。
- 在同规格 5 万封副本中，使用真实 `DbService` 写队列固定入队顺序。第一批修复后已经排队的前台写入先于第二批提交，前台写入和全轮 25,000 条修复均持久化，数据库完整性通过。回执 `artifacts/reliability/startup-heal-v42-writer-interleave.json`。
- ARM64 正式包 `ddb58775b3a245cebc87c36ba84953f9` 通过 `pnpm build:app`，四项入口资源均内嵌。格式、严格 Clippy 和 1,087 项 Rust 测试通过，39 项默认忽略。真实配置正常刷新 OAuth 后，8 个 IMAP、1 个 Exchange 与 5 个临时邮箱全部完成收信检查。此前恢复的两个 Microsoft 账户再次轮换并提交令牌。七项真实配置原生 UI 检查通过，OAuth 暂存和未决均为 0。回执 `artifacts/reliability/normal-oauth-ddb58775-full.json`、`artifacts/reliability/test_native_audit-ddb58775-receipt.json`。
- 同一正式包在正常运行模式下将隔离 v42 样本迁移到 schema 48。修复前后通过原生 UI 读到相同的 12 封邮件，保留 6 封未读。约 30.8 秒后观察到后台任务撤销旧兜底日期，随后从 MIME 头恢复目标日期、清零失败次数并提交完成标记。其余日期、空发件箱、完整性和外键检查通过，原件哈希一致。首次列表在启动后约 719 ms 被观察到，含测量客户端连接时间。回执 `artifacts/reliability/startup-heal-v42-native-ddb58775.json`。

## 大附件流式保存与缓存超限预检

- 冻结 ARM64 旧包 `ddb58775`，用隔离 WebView2 调用真实 `message_attachment_save`。同样保存第二个同名的 36 MiB 附件，平铺与 `multipart/alternative` 正文样本均获得正确 SHA-256，耗时分别为 248.8 和 245.2 ms。应用进程私有内存采样峰值增量分别为 0.41 和 101.93 MiB。回执 `artifacts/reliability/attachment-save-native-flat-ddb58775.json`、`artifacts/reliability/attachment-save-native-nested-ddb58775.json`。
- 带 `multipart/related` 的约 99.9 MiB 原始邮件超过兼容解析预算。旧包的明文与 Zstd 样本均返回 `ATTACHMENT_MIME_LIMIT`、源哈希一致、未留下输出，私有内存峰值增量分别为 193.20 和 195.77 MiB。压缩样本通过高重复数据模拟高压缩率。回执 `artifacts/reliability/attachment-save-native-unsupported-over-limit-ddb58775.json`、`artifacts/reliability/attachment-save-native-unsupported-over-limit-zstd-ddb58775.json`。
- 外层 `multipart/mixed` 的首个正文部件可包含 `multipart/alternative` 文本表示。扫描器验证内外边界和传输编码，用原 MIME 头与内容标记交给正式解析器复核同名附件序号和二进制类型。保存使用暂存文件、主动取消与无覆盖发布。无法证明布局时走 96 MiB 兼容解析预算。 [RFC 2046 §5.1](https://www.rfc-editor.org/rfc/rfc2046.html#section-5.1)
- 兼容读取在同一读取句柄检查原始文件或 MBX1 密文大小。Zstd 帧公布的原始长度超限时在解压前返回，认证后的 MBX1 压缩内容也使用同一检查。未知长度、拼接帧和增长的文件继续按实际读取量限额。MBX1 的认证格式保持兼容，前缀读取的整块解密开销另行验证。 [Zstd 帧长度接口](https://docs.rs/zstd-safe/7.2.4/zstd_safe/fn.get_frame_content_size.html)
- 实际 `BlobStore::read_limited` 对照使用独立进程读取 50 MiB 合成样本的前 48 KiB。高压缩率明文与对应 MBX1 的采样私有内存增量分别为约 0.23 和 67.1 MiB，不可压缩的明文和对应 MBX1 分别为约 0.09 和 100.2 MiB。四组前缀均与各自源内容的 SHA-256 一致。样本为调试构建，测量时本机也在编译正式版。回执 `artifacts/reliability/attachment-mbx1-prefix-cases.json`、`artifacts/reliability/attachment-mbx1-prefix-memory.json`。
- ARM64 正式包 `33be0def964d4e9ca766efb4a156fda4` 通过 `pnpm build:app` 与四项入口资源内嵌校验。格式、严格 Clippy 与 1,093 项 Rust 测试通过，39 项默认忽略。真实配置的正常 OAuth 收信通过 14/14，两条此前受影响的 Microsoft 路径均再次轮换。真实配置七项原生 UI 检查通过，暂存与未决记录均为零。回执 `artifacts/reliability/normal-oauth-33be0def-full.json`、`artifacts/reliability/test_native_audit-33be0def-receipt.json`。
- 同一正式包完成两轮各五项原生附件测试。36 MiB 平铺样本私有内存峰值增量为 0.32–0.45 MiB，嵌套 `multipart/alternative` 为 0.46–0.49 MiB。73 MiB 嵌套附件两次均正确保存，峰值增量 0.42–0.49 MiB，耗时 412.2–458.1 ms。六次保存均验证第二个同名附件的 SHA-256，所有源缓存哈希一致。
- 超限 `multipart/related` 明文和 Zstd 样本四次均返回 `ATTACHMENT_MIME_LIMIT`，耗时 8.9–9.5 ms，目录没有残留。一次采样到私有内存增量 0.30 MiB，另外三次在调用区间内未捕获样本。四次的进程累计工作集及提交峰值均未上升。峰值回执覆盖应用进程，累计峰值可能被此前的启动峰值遮盖。两轮回执为 `artifacts/reliability/attachment-save-native-*-33be0def-1.json`、`artifacts/reliability/attachment-save-native-*-33be0def-2.json`。

## MBX1 历史密文的有界认证读取

- 标准 SQLCipher 构建保留旧 MBX1 文件格式，同一文件句柄先用 OpenSSL AES-GCM 校验完整密文，记录每个 64 KiB 块的 SHA-256。重放先核对对应块和长度，再交付已认证版本的明文。完整读取也检查原头、标签和 EOF。前缀只解出所需部分，认证阶段约每 MiB 检查取消与锁定。 [OpenSSL AEAD 认证](https://docs.openssl.org/3.1/man3/EVP_EncryptInit/#aead-interface)
- 四项存储回归覆盖旧文件、认证失败、重放块被改写、完整结果的边界变化、取消和 GC。生产附件保存核心用隔离合成密钥读取超出 96 MiB 兼容预算的加密 MIME，验证同名附件索引和 SHA-256。错误密钥、损坏标签与取消均无残留文件。本机日常配置未启用数据库加密，原生真实配置验收未覆盖凭据库选取 MBX1 密钥的路径。
- 相同 50 MiB 冻结输入、48 KiB 输出的独立进程对照中，MBX1 的采样私有内存增量从 67.1 和 100.2 MiB 降到 0.53 和 0.55 MiB。四种输入均匹配各自前缀的 SHA-256，源文件哈希一致。50 MiB 密文在约 1 MiB 认证检查点取消成功。内存是采样峰值，耗时为并行编译期间的调试进程观测。回执 `artifacts/reliability/attachment-mbx1-prefix-candidate-memory.json`、`artifacts/reliability/attachment-mbx1-prefix-candidate-cancel.json`。
- Windows ARM64 的应用构建通过 `--no-default-features` 检查。标准正式包 `9e7e9e94df184f9ebedec4a2d25070d6` 通过 `pnpm build:app`，四项入口资源均内嵌，PE 导入表确认 ARM64 且无独立 OpenSSL DLL。格式、严格 Clippy 和 1,098 项 Rust 测试通过，39 项默认忽略。
- 同一正式包使用正常 OAuth 通过 14/14 个真实账户收信，两个此前受影响的 Microsoft 账户再次轮换，真实配置的七项原生 UI 检查通过，OAuth 暂存和未决均为零。隔离原生环境也复测了 36 MiB 明文嵌套同名附件的 SHA-256，以及 Zstd 超限拒绝与无残留。回执 `artifacts/reliability/normal-oauth-9e7e9e94-full.json`、`artifacts/reliability/test_native_audit-9e7e9e94-receipt.json`、`artifacts/reliability/attachment-save-native-*-9e7e9e94.json`。
- 后续内联 MIME 夹具已使用 `mail-parser 0.11.9` 验证。在两种 `multipart/related` 嵌套形态中，索引 0、1 均为 CID 图片，2、3 为外层同名附件，四个内容各自匹配。样本和摘要 `tmp/mailbox-related-identity/fixture-manifest.json`、`tmp/mailbox-related-identity/parser-receipt.txt`。

## 含 CID 图片的 MIME 流式保存

- `multipart/mixed` 的首个正文部件支持 `multipart/related`，也支持通过 `multipart/alternative` 嵌套 `related`。支持的 `related` 以 HTML 为首部件，`type` 匹配 HTML，声明的 `start` 匹配 HTML 的 CID，其余部件为有效 CID 的 Base64 图片。检查全部祖先边界与容器内重复 CID。 [RFC 2387 §3](https://www.rfc-editor.org/rfc/rfc2387.html#section-3) · [RFC 2046 §5.1.2](https://www.rfc-editor.org/rfc/rfc2046.html#section-5.1.2)
- 内联图片和外层附件共用按遍历顺序分配的唯一标记。扫描器复核完整骨架的解析结果、附件类型、数量、标记和目标名称，读至真正 EOF 后才发布。回归检查四个同名附件的各自内容，以及晚到的坏编码清理已经写入的暂存文件。
- 冻结旧包 `9e7e9e94` 对两种结构均正确保存 36 MiB 的索引 3，私有内存采样峰值增量分别为 101.83 和 101.91 MiB，耗时分别为 222.7 和 222.1 ms。两种 73 MiB 样本均返回 `ATTACHMENT_MIME_LIMIT`，源缓存哈希一致，目录无残留。回执 `artifacts/reliability/attachment-save-native-cid*-9e7e9e94.json`。
- ARM64 正式包 `3ffc230143ec49d6a58f4c30601c03ad` 通过 `pnpm build:app` 和四项入口资源内嵌校验。格式、严格 Clippy 和 1,101 项 Rust 测试通过，39 项默认忽略。正常 OAuth 模式下 14/14 个真实账户通过收信，两个此前受影响的 Microsoft 账户均再次完成轮换。七项真实配置原生 UI 检查通过，OAuth 暂存及未决均为零。回执 `artifacts/reliability/normal-oauth-3ffc2301-full.json`、`artifacts/reliability/test_native_audit-3ffc2301-receipt.json`。
- 正式包对同样的四个源缓存完成两轮成功保存，均核对索引 3 的 SHA-256。36 MiB 样本的私有内存采样峰值增量为 0.31–0.48 MiB，耗时 222.0–227.8 ms。73 MiB 样本均成功保存，峰值增量为 0.34–0.47 MiB，耗时 420.1–432.9 ms。四个明文或 Zstd 超限用例仍在 8.7–9.1 ms 返回 `ATTACHMENT_MIME_LIMIT`，目录无残留。其中三次没有调用内内存样本，四次的进程累计峰值均未上升。源缓存哈希全程一致。十二次回执 `artifacts/reliability/attachment-save-native-*-3ffc2301-*.json`。

## IMAP 真实冷缓存候选盘点

- 2026-11-21 本地只读查询从活跃 IMAP 账户找到 1,243 封已读且 UIDVALIDITY 匹配的邮件。817 封缺本地正文，这 817 封的 `RFC822.SIZE` 全为空，附件标志也未置位。统计只反映本地元数据。现有阅读入口只对已知达到 1 MiB 的冷缓存走轻正文，后端在轻正文会话已有 `BODYSTRUCTURE` 与 `RFC822.SIZE` 查询。后续接线需要复用同一会话返回的完整小邮件，避免再登录下载。回执 `artifacts/reliability/imap-cold-candidate-inventory-20261121.json`。

## 未知大小的 IMAP 冷缓存阅读

- 当前 UID 映射有效、大小未知的邮件进入已有 IMAP 自适应正文会话。`EXAMINE` 核对 `UIDVALIDITY` 后，同会话获取 `BODYSTRUCTURE` 和 `RFC822.SIZE`，按结果选择 `BODY.PEEK` 的完整或分段读取。已知小邮件保留原快路径。已认证请求返回的完整正文直接落库并渲染，保留正文索引、日期和会话信息，避免重复登录。 [IMAP FETCH 规范](https://www.rfc-editor.org/rfc/rfc9051.html#section-6.4.5)
- 大小按当前 UID 坐标校验后回写，覆盖 63 位边界并保留本地乐观移动的来源映射。未知大小且无法获取文本时保留手动加载入口，已知超出完整读取上限时保留单附件入口。后端定向验证单次选箱与小邮件完整、大邮件分段、尺寸缺失无盲目整封回退、异 UID 的尺寸无效。应用定向覆盖原路由缺口和手动入口。
- ARM64 正式包 `d0a592287c4e47f0b3bb70ac32b970dd` 通过构建与入口资源校验。Rust 格式、严格 Clippy 和 1,106 项测试通过，39 项默认忽略。真实配置的七项原生检查通过。正常 OAuth 收信首轮 13/14 通过，一个临时邮箱在 25 秒超时报 `TEMPMAIL_BODY_READ_FAILED`，同包同账户定向复测 12.3 秒通过。回执 `artifacts/reliability/normal-oauth-d0a59228-first.json`、`artifacts/reliability/normal-oauth-d0a59228-tempmail-retest.json`。
- 同一真实 OAuth IMAP UID 在两份隔离冷缓存中读取。新版读取 8.08 秒，回写 25,587 字节的服务端大小。旧版读取 5.69 秒，大小字段为空，两版完整缓存字节一致。这组顺序单样本只验证实际路径与内容一致性，真实大邮件和单附件还需验证。回执 `artifacts/reliability/native-imap-unknown-size-d0a59228.json`。

## 界面对比度、未读标记与重要度配色

- 修正同步按钮文字继承、VIP 和深色危险提示的色值、表单占位符和提示操作按钮的悬停对比。浅色 VIP 徽标基线最低 3.43:1，重要度 0 分的浅色摘要基线约 2.52:1。检查以普通文字 4.5:1、可见状态标记 3:1 为阈值。 [WCAG 2.2 文字对比度](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) · [非文本对比度](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html)
- 图例和卡片共用六档色条与底色。选中和悬停保留色条，低分摘要使用正常文字颜色。未读圆点显示在发件人旁边，在鼠标悬停、触控和批量勾选时均可见。阅读器和批量工具用带圆点的信封表示「标为未读」。
- 389 项前端测试和生产前端构建通过。八项 Playwright 回归通过，包括四种主题的图例与邮件卡片样式、触控批量勾选、设置保存后重新打开。图例截图在 `artifacts/ui-audit/importance-*.png`。
- ARM64 正式包 `45e4dd10107a46a9988e595ef4eef2ff` 通过 `pnpm build:app`，原生编译 13 分 42 秒，四个入口资源均内嵌，生产包无 Mock 分包。原生首轮验收被启动弹层挡住，测试按 Escape 关闭后，同包的八项真实配置原生检查全部通过，主窗口标题为 Mailbox。回执 `artifacts/reliability/test_native_audit-45e4dd10-receipt.json`。
- 同一正式包正常 OAuth 收信首轮 14/14 通过，覆盖 8 个 IMAP、1 个 Exchange 和 5 个临时邮箱，新增一封邮件。两个此前受影响的 Microsoft 账户再次轮换并提交令牌，OAuth 暂存及未决为零。回执 `artifacts/reliability/normal-oauth-45e4dd10-full.json`。
- 正式包 `4a34003b` 重新验证图例六档和八项原生界面检查。独立浏览器构建的八项回归全部通过，覆盖两套主题的浅色和深色、图例与卡片逐档匹配、悬停与选中后的色条和文字对比度、设置保存后重新打开。另有 21 项列表和阅读器相关单测通过，覆盖 0 分与无评分、关闭卡片着色，以及阅读器读取已有评分。原生回执 `artifacts/reliability/test_native_audit-4a34003b-receipt.json`，图例截图 `artifacts/ui-audit/importance-*.png`。

## 临时邮箱收件页断流恢复

- 旧版在收到完整响应头、响应体中断时终止同步。旧的通用错误同时用于 JWT 获取和收件分页，因此无法将 25.029 秒的历史真实故障归到其中一段。新版区分 JWT、Inbox、Sent 以及响应头、响应体、HTTP 状态和 JSON，错误内容只带阶段与安全状态码。
- 收件箱整轮共享一次网络重试，等待 200 毫秒后沿用当前偏移；认证拒绝沿用一次凭据续签。429 和无效响应按原调度规则退避。每页仅在完整读取并验证后推进，25 秒请求上限和外层同步预算仍生效。 [上游限流说明](https://github.com/dreamhunter2333/cloudflare_temp_email/blob/main/skills/cf-temp-mail-agent-mail/SKILL.md)
- 环回 HTTP 和独立 SQLite 验收复现了第二页截断，修复后共落库 24 封。另一用例确认第一页用完额度、第二页失败时先前 20 封和偏移 19 保留，下一轮从原锚点补齐其余 4 封。另验证 429 和坏 JSON、JWT 与 Inbox 响应体超时及错误内容脱敏。工作区格式、严格 Clippy 和 1,110 项 Rust 测试通过，39 项默认忽略。
- 正式包 `5b10163385664cc6a26ba36a1aafb1fc` 经 `pnpm build:app` 生成，通过 ARM64 PE 和四个入口资源内嵌校验。八项原生检查通过，真实收信首轮 14/14 通过，包括五个临时邮箱。回执 `artifacts/reliability/normal-oauth-5b101633-full.json`、`artifacts/reliability/test_native_audit-5b101633-receipt.json`。
- 同一正式包用现有真实账号在隔离空收件箱走 20 封分页，18.84 秒回填 121 封且均有正文，扫描正常结束，偏移归零，收件基线就绪。原数据库和设置文件哈希一致，未写远端邮箱。原库的 134 封是累计本地历史口径。回执 `artifacts/reliability/tempmail-real-pagination-5b101633.json`。
- 正式包 `4a34003b` 一轮真实收信通过 13/14，八个 IMAP 和一个 Exchange 均通过。单个临时邮箱的首轮和定向复测分别在 50.237 秒和 50.242 秒收到 `TEMPMAIL_INBOX_BODY_TIMEOUT`，与两个 25 秒请求和 200 毫秒间隔一致。稍后的同一账户首页原生读取对照，5 封两次分别用 3.313 秒和 3.480 秒，10 封用 3.897 秒，20 封恢复后用 7.602 秒。回执 `artifacts/reliability/normal-oauth-4a34003b-full.json`、`artifacts/reliability/normal-oauth-4a34003b-tempmail-retest.json`、`artifacts/reliability/tempmail-page-size-4a34003b.json`。
- 收件响应体超时或中断时，将本轮页长从 20 缩至 10 后重试当前位置，按实际请求页长判断末页；下轮从最后提交的锚点继续，恢复默认页长。环回真实 HTTP 测试先复现旧实现重试仍请求 20 封，再确认新版从原偏移继续翻页并完整落库 40 封；另覆盖重试额度耗尽后从已保存锚点补齐。工作区格式、严格 Clippy、1,112 项 Rust 测试和 389 项前端测试通过。
- 缩页版本 `2c65fd9b` 正式构建通过，真实账户首轮收信 14/14，包含 8 个 IMAP、1 个 Exchange 和 5 个临时邮箱，之前连续超时的临时邮箱在 13.949 秒完成。本轮真实请求未观测到超时，缩页恢复由 HTTP 回归覆盖。原生检查八项通过，并比对十张真实评分卡片的色条，均与图例同档匹配。回执 `artifacts/reliability/normal-oauth-2c65fd9b-full.json`、`artifacts/reliability/importance-native-2c65fd9b.json`。

## 大 IMAP 邮件真实样本准备

- 当前有效 UID 且已读的 IMAP 邮件中，29 封有至少 1 MiB 的完整本地缓存。离线解析确认其中 21 封属于可用 OAuth 收件箱且同时含正文和普通附件，另 8 封超出本次 16 MiB 的离线检查上限。这些候选的附件标志未置位，服务端线缆大小也尚未在本地记录。
- 最小隔离候选已准备。正式包 `5b101633` 的隔离应用窗口与 WebView2 子进程均启动，但调试端口未监听，读取请求尚未执行。正常真实配置的原生烟测在同一正式包上通过。仍需验证大邮件实际轻正文、独立附件落盘和内容一致性。回执 `artifacts/reliability/native-imap-large-5b101633-startup.json`。

## 临时邮箱全局管理与账号提醒

- 「临时邮箱」可手动添加全局管理邮箱。只保存入口开关，浏览时通过现有管理员凭据按 10 封分页读取，正文按需拉取。提醒和本地存档关闭，离开或锁定后清除界面中的数据。全局管理邮箱不创建普通账号或文件夹，不参与同步和通知。
- 已有普通邮箱和固定的临时邮箱继续共用账户及文件夹级偏好。默认开启横幅和声音，显式关闭保留，文件夹可以继承账户。修复切换账户时被其他账户的旧值覆盖、清除后未显示继承值、以及保存或读取失败不显式反馈的问题。
- 实际 Worker 只读接口：首页 10 封符合数据契约，5.242 秒返回；同一页选取一封详情，2.816 秒返回，两条请求均为 HTTP 200。环回测试覆盖旧版详情回退、认证错误脱敏、禁止重定向和响应限额。严格 Clippy、1,122 项 Rust 测试及 393 项前端测试通过。定向交互用例覆盖添加、分页、打开、退出和快速切换时旧回包不重新打开全局页。 [上游管理员读信接口](https://temp-mail-docs.awsl.uk/en/guide/feature/mail-api#admin-mail-api)
- 正式包 `1bae6683` 已在真实配置手动添加全局入口并复核持久化。两次均读到首、次两页各 10 封并打开详情，提醒与存档状态均关闭。首轮观察到的 641 条邮件和正文引用全属于既有 Exchange 账户的非收件箱后台同步。全局视图未新增账户或通知。原始回执 `artifacts/reliability/tempmail-global-native-1bae6683-first.json`，归因 `artifacts/reliability/tempmail-global-native-1bae6683-attribution.json`。该正式包 14 个真实账户收信全部通过，回执 `artifacts/reliability/normal-oauth-1bae6683-full.json`。
- 在 150% 缩放的实际 1280 像素原生窗口中，未强制设置浏览器视口时按钮右边界为 1260。浏览器独立复现保存大栏宽后窗口为 1200 像素时阅读区右边界到 1340。现在按剩余窗口宽限制列表栏，保留右侧 420 像素阅读区域，放大到 1600 像素后恢复已存偏好。全局列表与阅读区标题和按钮允许换行，只读页面空状态仅提示从列表选择邮件。393 项前端测试及 9 项浏览器回归通过。
- 全局列表和详情的内部尺寸也受长主题、长地址影响。修复前页面总宽度正常，但七种窗口宽度下都能把分页和关闭按钮推出容器。全局列表现在在栏内省略长内容，详情允许主题、地址和操作换行。无头 Chrome 加载实际组件及样式，用合成邮件覆盖 320–1600 像素、中英文及 100%／150% 显示比例，28 组边界检查全部通过。前端 398 项、浏览器回归 9 项通过。真实 Worker 的首页、次页和详情只读检查均返回 HTTP 200，两页各 10 封。这一轮布局复测在后台完成。回执 `artifacts/reliability/tempmail-global-headless-layout.jsonl`、`artifacts/reliability/tempmail-global-headless-contract.json`。
- 上述长内容修复进入 ARM64 正式包 `aaeff29df19a4fd1ab77eba2d5d34c22`，四个入口资源均已内嵌，源码与产物指纹一致。新包本轮用无头布局和真实服务接口分别验收，原生窗口验收记录对应下文的此前版本。
- 修复包 `510305e1` 通过正式 ARM64 构建和资源校验。原生实际窗口为 1280 像素、150% 缩放，阅读区右边界为 1280，移除入口按钮右边界为 1261。全局入口持久化、两页各 10 封、打开详情和退出通过，账户和通知数量未变。观察窗口中的 640 条邮件与正文引用全部计入 Exchange，其他协议净增为零。14 个现有账户的账号级生效提醒均未关闭。回执 `artifacts/reliability/tempmail-global-native-510305e1.json`，标题栏截图 `artifacts/ui-audit/global-inbox-header.png`。
- 同包真实收信首轮 13/14，5 个临时邮箱和 Exchange 均通过。其中一个 IMAP 账户成功更新 OAuth 凭据后，文件夹发现阶段等待 33.469 秒并返回 `IMAP_LIST_TIMEOUT`，定向复测在 10.877 秒通过。回执 `artifacts/reliability/normal-oauth-510305e1-full.json`、`artifacts/reliability/normal-oauth-510305e1-IMAP-1.json`。

## IMAP 目录发现遇到临时网络错误

- 普通同步请求有齐全的本地目标时，目录发现超时或可重试网络错误后丢弃旧会话，按原有范围、UID 校验和任务预算重新连接后同步邮件。显式发现、认证失败、缺少目标或取消继续返回相应状态。
- 目录发现失败后的下一次尝试延后 5 分钟，成功后的正常间隔仍为 30 分钟。环回服务器发送半条 LIST 响应并停住，测试确认旧连接被关闭，本轮选择已知目录续收路径。另覆盖缓存范围、显式发现、认证和取消。
- 最终正式包 `129c380e0ad1495e955885b052e4a6dc` 通过格式检查、严格 Clippy、1,127 项 Rust 测试、393 项前端测试和 9 项浏览器回归。Tauri ARM64 正式构建与四项内嵌资源校验通过，嵌入前端入口与已验收的 `510305e1` 一致。实际窗口标题为 Mailbox，原生观察到列表用时 1.134 秒。回执 `artifacts/reliability/test_native_startup-129c380e-receipt.json`。
- 同一个最终包首轮真实收信 14/14，通过 8 个 IMAP、1 个 Exchange 和 5 个临时邮箱。此前发现超时的 IMAP 账户用时 9.293 秒，两项 OAuth 凭据更新均完成。本轮真实链路未触发目录回退，超时处理由环回回归验证。回执 `artifacts/reliability/normal-oauth-129c380e-full.json`。

## 大 IMAP 邮件无界面原生验收入口

- 对照使用同一正式包与独立 WebView2 目录，保留真实应用资料路径，1.17 秒观察到列表。替换为隔离应用资料时，窗口和独立目录仍能启动，调试端口未监听。两种启动器复现该现象，未确认更深的系统原因。 [WebView2 启动与调试参数说明](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/webview2-idl)
- `--diagnostic-reader` 只在显式观察模式、现有 OAuth 模式、配置路径确认和只读单一账号的隔离库中运行。要求目标已读、当前 UID 有效、大小未知且无正文缓存；直接调用生产阅读命令，复用远端附件清单、下载及 UID 校验后的原子发布。诊断下载写入隔离配置下的新目录，回执只保留耗时、大小和状态。普通下载入口仍写入用户下载目录并定位文件。
- 格式、严格 Clippy 和 1,112 项全仓 Rust 测试通过，39 项默认忽略。新增用例验证隔离配置、错误脱敏、陈旧 UID 和已缓存邮件拦截。
- 正式包 `4a34003ba22d4828be99aced593432dc` 已按 `pnpm build:app` 编译并核对四项嵌入资源。真实 OAuth 隔离冷缓存样本原始大小 3,113,201 字节，原生阅读命令 12.25 秒返回可读预览。单独保存的远端附件为 2,517,188 字节，与原缓存解析出的附件 SHA-256 一致。诊断共 48.32 秒，正文仍为 13,489 字节的部分缓存，已读标志及 UID、原始 SQLite 和设置文件指纹一致，隔离发件队列为空。回执 `artifacts/reliability/native-imap-large-4a34003b.json` 和 `artifacts/reliability/native-imap-large-4a34003b-release.json`。

## 历史 IMAP 档案的服务端副本恢复

- 阅读器确认唯一副本仅在服务端时提供「恢复服务端副本」。恢复时在同一只读 IMAP 会话核对 UIDVALIDITY 与精确 Message-ID，并取对应信封。随后在一个本地事务内重新核对归档快照和 UID 归属，提交独立信封、UID 映射、线缆大小及全文索引。已有同身份副本时直接返回，身份冲突时拒绝写入。
- 恢复后可另行打开邮件，正文和附件使用现有按需读取路径。隔离 GreenMail 与临时 SQLite 验证从 `server_only` 到新副本，重复恢复稳定、原档案保持原值、正文 Message-ID 与附件字节相符，服务器未读状态保持。存储回归还覆盖原游标和通知不变、索引可查询、UID 冲突和写入失败回滚。回执 `artifacts/reliability/imap-archive-restore-greenmail.json`。
- 最新只读资料盘点共 253 封现存归档，1 封可从缓存邮件头取到 Message-ID 且有当前文件夹版本，247 封为早期标记格式，另 5 封格式未识别。资料缺少可信身份的邮件继续保留在原档案中。
- ARM64 正式包 `ce8b8cc8ca6b46cf834bb6494f5a043d` 通过 Clippy、1,131 项 Rust 测试、398 项前端测试和 9 项浏览器回归。四项 Tauri 入口资源核验通过，同版本真实收信首轮 14/14 通过，原生窗口标题为 Mailbox。唯一真实候选通过只读 IPC 查找返回 `found`，表示已存在匹配的本地副本。独立恢复写入由隔离 IMAPS 验收覆盖。回执 `artifacts/reliability/normal-oauth-ce8b8cc8-full.json`、`artifacts/reliability/imap-archive-live-lookup-ce8b8cc8.json`。

## 原生诊断隔离与加密附件验证

- 旧正式包 `aaeff29d` 在隔离资料占用测试中，收信、Toast 和脱敏诊断均向占用锁的一方发送窗口唤醒信号。三种诊断现在复用无唤醒的原生文件锁，锁不可用时以退出码 2 返回。普通第二实例仍可唤醒已运行窗口。验收脚本 `scripts/check_native_diagnostic_isolation.py` 使用真实 Windows 文件锁和独立的回环监听器。
- Windows 专项测试通过真实 Credential Manager 的随机条目读取主口令，复用缓存附件的生产 SQLCipher 查询、MBX1 读取、索引定位和临时文件发布路径。缺少口令和错误口令均未发布文件，正确口令只导出指定的同名附件，导出字节、源密文及清理后凭据状态均通过校验。隔离资料验收使用原生 Rust 测试二进制，正式包的 Tauri IPC 仍待联测。
- Windows 凭据维护脚本使用真实系统存储和随机条目，模拟提交前写入失败和提交后回收失败。旧值在提交前保留，新值提交后仍可读，下一次写入清理遗留分块。Rust 写入的四块 Unicode 合成值由 Python 完整读回，Python 覆盖并清理后 Rust 正确读回新值。临时条目已删除。回执 `artifacts/reliability/keyring-windows-isolated-faults.json`。
- 无头浏览器回归共 12 项。新增 320 像素、1.5 倍显示比例下的中英文筛选切换，以及强制配色下未读标记和键盘焦点轮廓的检查。它们验证浏览器样式和交互，Windows 系统辅助技术留待专项验收。
- ARM64 正式包 `a2153eb37f394e45b11ab32297a5aee7` 通过 1,131 项常规 Rust 测试、加密附件专项、格式检查和严格 Clippy，并内嵌全部四项 Tauri 前端入口资源。隔离 Windows 文件锁复测四项通过，普通第二实例仍发出唤醒信号，三种诊断直接退出。回执 `artifacts/reliability/native-diagnostic-isolation.json`。
- 使用同一正式包后台运行真实配置，检查期间进程没有主窗口。收信首轮 14/14 完成，包含 8 个 IMAP、1 个 Exchange 和 5 个临时邮箱。两个 IMAP 账户同时更换 OAuth access 与 refresh 凭据后收信成功，远端邮箱写入为零。回执 `artifacts/reliability/normal-oauth-a2153eb3-full.json`。

## 临时邮箱收件编号复用与保存搜索范围

- 上游收件表使用 `INTEGER PRIMARY KEY`，删除当前最大行后可重用编号。旧同步在相等水位处直接截断，环回 HTTP 回归复现第二封入库为零。新收件箱停止点同时核对编号和内容，自动同步与手动归档共用本地身份判断。真实应用逻辑连接环回服务验证了两封正文分别保存、替换信只生成一个通知意图、重开数据库后再见同一封不会重复入库。已确认的旧版边界可核对原正文并直接升级，其他旧状态按原页预算补扫。 [上游数据库定义](https://github.com/dreamhunter2333/cloudflare_temp_email/blob/main/db/schema.sql) · [SQLite 行号分配](https://sqlite.org/autoinc.html)
- schema v49 在删除账户前转存保存搜索的原账户标识，查询继续通过原字段返回该标识。失效搜索保留名称、检索式与排序，UI 禁用运行，显式改绑后重新可用。隔离新库与 v48 升级库已覆盖删除、重开、全局及其他账户不受影响、显式改绑及稳定排序。无头界面回归验证失效提示、改绑和重载后的排序与范围。
- ARM64 正式包 `46aa68938f8a43769cb9b59e88789714` 通过格式检查、严格 Clippy、1,134 项 Rust 测试、13 项无头浏览器回归及 4 项原生锁竞争检查，四个 Tauri 入口资源全部内嵌。同包连接真实临时邮箱，在隔离资料副本中约 10.75 秒完成收件历史回填并写入内容停止点，121 封均保存正文。副本从 v48 升到 v49，保存搜索数量及历史回填前后通知意图数量一致，原资料指纹一致，远端邮箱写入为零。回执 `artifacts/reliability/tempmail-real-pagination-46aa6893.json`。

## 长 HTML 正文无头测量

- 124,936 字节合成正文经生产 HTML 净化器与 iframe 组件测量，两次净化约 8.5–8.7 ms。默认不发出图片请求，显式允许后合成 HTTPS 图片请求一次，加载后 iframe 从 19,381 增到 19,785 像素。沙箱仍只允许 `allow-same-origin`。
- 修复前，540 像素下正文约 32,815–33,219 像素，iframe 高度限制为 24,000。外层已到底且滚轮无法滚动内层，正文末尾约有 8,800–9,200 像素不可达。在测试页同时调整 iframe 滚动和沙箱纵向溢出时，内层滚到末尾且最后一段可见。回执 `artifacts/reliability/long-mail-headless-layout.json`。
- 超长正文现在进入有界内部视口，普通正文继续由阅读区滚动。合成样本在窄栏下使用滚轮和 Tab、Home、End、方向键到达正文末尾，扩大宽度或切换短邮件后恢复普通模式。方向键留在正文内，Ctrl+K 继续转发给应用，打印媒介沿用原测量高度。默认拦图为零请求，显式允许后一个 HTTPS 图片完成加载；iframe 沙箱允许项仍为 `allow-same-origin`。回归 `pnpm test:mail-reader` 已接入 CI。
- 8 封真实缓存 HTML 由本机只读加载，在 390 像素宽的无头浏览器中页面末尾均可达，并观察到零次外部请求。样本的最大实测文档高度为 17,987 像素，未进入超长回退。回执 `artifacts/reliability/long-mail-real-cache-headless.json`。
- Chrome 和 Edge 在 540 像素宽的无头复测中均使用约 500 像素内部视口，轮滚或键盘后可读取约 32,815–33,219 像素正文的最后一段，放宽后恢复外层滚动。回执 `artifacts/reliability/long-mail-headless-layout-fixed.json` 和 `artifacts/reliability/long-mail-headless-layout-fixed-edge.json`。

## 临时邮箱发件箱身份和深页回探

- 环回发件箱先返回旧正文，再以相同编号返回新正文。旧实现第二轮新增零封，新实现保留两份原文，重开数据库后再拉取新增零封。发送状态变化时手动固定复用同一归档，且保持收发不同的本地身份空间。旧版可核对的档案沿用原 UUID、正文和置顶状态。历史记录未保存收件人，迁移时仅收件人不同且其他存量字段完全相同的情形缺少可核证的区分依据，新身份会纳入收件信息。
- 深页锚点不在本页时按附近重叠窗口继续探测。若本页可证明跨过已删除的锚点，只处理之后的较旧邮件，避免因单次删除重扫首页。定向回归从偏移 119 回探到 100，保留候选停止点并从较旧邮件接续。
- 独立复核构造了持续交替增删一封新信的快照序列，偏移可在 119 与 100 间往返，稳定快照对照能继续。另外，发件解析跳过无有效数字 ID 的记录后，剩余条数可能误判为短尾页。日期文本格式变化或正文偶尔缺省也可能产生额外版本。当前验收限定为稳定形态和单次插删，持续并发及异常形态保留在第 70 项余项。
- ARM64 正式包 `c1cc419b037147369f9d7a615343e144` 通过格式、严格 Clippy、1,137 项 Rust 测试、398 项前端测试、13 项无头回归、长正文和链接探针。四个 Tauri 入口资源均内嵌，四项原生无唤醒回归通过。同一正式包连接真实临时邮箱，在隔离资料中从空发件箱回填 51 封含正文记录，第二轮仍为 51 封且停止点一致。收件箱回填 121 封含正文记录。两次均完成 v48 至 v49 升级，原资料指纹一致、无远端写入。回执 `artifacts/reliability/tempmail-real-pagination-c1cc419b-sent.json` 和 `artifacts/reliability/tempmail-real-pagination-c1cc419b.json`。

## 临时邮箱分页抖动和畸形页

- 探测方向反转时按上次与本次请求偏移的中点继续，探测位置随现有游标持久化。反复增删一条记录的回归，旧逻辑在 119 与 100 间往返六次未提交。修复后在序列 119→100→109 的第三次请求接续旧信，每次中间请求均通过序列化模拟重启。
- 发件客户端和收件客户端共用整页校验。发件箱二十行含一个无效编号时，旧客户端误报十九行成功，新客户端返回 `TEMPMAIL_PAGE_INVALID`。合法空页、原列表字段别名及管理接口解析口径均有回归覆盖。
- 应用层模拟一个合法满页和一个含坏编号的满页，畸形页后仍只有已提交的二十封，候选旧水位未完成。重开数据库从同一偏移 19 继续，最终完整提交四十封。
- 使用生产请求头和已有地址 JWT 对真实部署五个发件首页做各两次只读采样。均为 `results` 数组，三组真实空页，其余两组样本重叠三十七条，日期均为 SQLite UTC 秒级时间格式且正文均存在，两次未观察到形态变化。仅统计字段出现及格式，无正文或凭据写盘。回执 `artifacts/reliability/tempmail-sendbox-shapes.json`。
- ARM64 正式包 `18b53950e6d74f87ad613a3db6c665e0` 通过格式、严格 Clippy、1,141 项 Rust 测试和标准构建，四个入口资源内嵌，四项原生启动隔离检查通过。同一正式包在隔离资料副本连接五个真实临时邮箱，收件箱及发件箱均完成初始化，其中一个收件箱从首轮 153 封续跑至 285 封。共归档收件 590 封、发件 68 封，原资料摘要一致且无远端写入。回执 `artifacts/reliability/tempmail-page-matrix-18b53950-continuations.json`。

## Windows ARM64 交付与开机启动

2026-11-22 起日常交付改用标准 Tauri Release。现有标准 exe 35.41 MiB，历史便携 exe 454.39 MiB，主要体积来自约 388 MiB 的本地脱敏模型，其余是脱敏服务、推理库和 VC 运行库。已移除旧便携 exe 和历史测试二进制，并通过哈希核对清理了重复脱敏候选运行时。历史回执保留。启用本地脱敏时可使用标准版旁置或自定义的独立运行时。

- 新要求见 [便携版 OpenSpec 变更](../openspec/changes/portable-windows-release/proposal.md)。标准构建 `47430db3725b43cd8853f6c127f766a7` 通过格式、严格 Clippy、1,153 项 Rust、400 项前端及 13 项无头界面回归。交付目录仅有一个 476,117,219 字节的 ARM64 GUI exe，四项界面资源与 13 个脱敏组件已校验。另有四项原生诊断隔离检查通过。
- 将同一文件复制到带空格路径并在隔离桌面以 GUI 观测模式启动。确认窗口标题、独立资料初始化与 WebView2 子进程，样本中只有 Mailbox 和 WebView2，未提前解包。隔离桌面未获得 CDP 页面，暂未验证该环境中的界面 DOM，托盘和显式 Debug 的真实启动也单独列在 OpenSpec 任务中。
- 对复制件复用生产解析器，冷解包 2.364 秒，内置脱敏服务 40.222 秒就绪。NPU 正常活跃且无降级，仅回环请求识别一项合成实体，未访问 LLM。回执 `artifacts/reliability/portable-release.json`、`portable-desktop-47430db3.json`、`portable-deid-47430db3.json`。
- 本机开机启动只读盘点发现一条自管历史登记。隔离注册表通过路径迁移、重复开启、关闭、外部冲突及系统停用等回归。用户或公共启动文件夹和 Run/RunOnce 纳入识别。系统原生通知快捷方式的身份和路径更新实测通过，真实通知展示与点击仍待单独验收。
- 从同一个便携 exe 的复制件在隔离资料中发起真实收信诊断。五个临时邮箱的收件箱与发件箱均完成初始化，共归档收件 590 封、发件 68 封。其中一个较大收件箱由首轮 153 封续跑至 285 封。远端无写入，原资料摘要一致。回执 `artifacts/reliability/tempmail-page-matrix-47430db3-portable.json`。

### 缓存自修复、窄屏开机启动和 Debug

- 新的正式构建 `33eb9eb0d307433a91e1d07713f0bba6` 通过格式、严格 Clippy、1,158 项 Rust、400 项前端、15 项无头界面和四项原生启动隔离回归。内嵌四项入口资源和 13 个运行时组件，单文件 476,124,387 字节。复制件在隔离桌面观察到 Mailbox 窗口、WebView2 与独立资料初始化。
- 真实复制件内的小型模型清单可以在不解包的情况下校验和读取。隔离缓存删去标签清单并改变一个 DLL 的内容后，1.850 秒完成两个组件的修复，大模型时间戳一致。修复后的脱敏服务在并行构建和收信验收期间 65.228 秒就绪，NPU 活跃、无降级，仅经回环识别合成文本。遭破坏的内置载荷拒绝替换文件。回执 `artifacts/reliability/portable-deid-cache-33eb9eb0.json`。
- Windows 隔离 ACL 用例先复现写批准项被拒时已改写旧路径，修复后原登记保留。中文和英文的 320 像素无头回归先复现旧路径文本越过可见边界，修复后路径换行，旧入口修复和外部冲突提示均通过。
- 显式 `debug-console` 的 Tauri Debug 构建为 ARM64 CUI。后台运行在隔离空资料中获取诊断回执和标准错误输出。正式包为 ARM64 GUI。无观测参数的普通及托盘启动和系统通知点击仍待验证，当前生产回跳登记指向另一现有程序位置。回执 `artifacts/reliability/debug-console-33eb9eb0.json`。
- 从便携复制件对五个真实临时邮箱作隔离只读扫描，各账户的收件箱和发件箱均完成初始化，共归档收件 590 封、发件 68 封。较大收件箱连续归档 73、225、285 封，第三轮完成。原资料摘要一致，远端无写入。回执 `artifacts/reliability/tempmail-page-matrix-33eb9eb0-portable.json`。

### POP3、JMAP 和 Exchange 协议路由

- 原版 POP3 分别在不同连接执行 UIDL 与 RETR，实际环回复现重新编号后正文和信封取到另一封邮件。新版生产路径在同一会话完成，原生 TLS 环回验证了重编号后的同一本地身份、精确 MIME、附件和缓存复用。JMAP 配置拒绝旧例复现，原生 HTTP 环回通过保存配置、首次同步、冷正文及缓存重开。POP3/JMAP 当前未配置本机真实供应商账户。
- 前端恢复 POP3/JMAP 的账户、文件夹和统一收件箱手动同步入口，按实际能力提交作用域。回复或转发 JMAP 邮件需要用户明确选发件人。新增回归覆盖选择前不保存或发送、导航保护，以及选择后草稿归属。前端 406 项、TypeScript、15 项无头浏览器回归通过。
- 在 Exchange 同步→正文缓存→复制回归中，旧逻辑不入队，新版保留独立 ItemId。v50 迁移保护重复占位，覆盖已完成的旧移动和复制。服务端换号后的旧事件不再改错本地记录，新 ID 的事件保留原 UUID 与正文。
- 新版 `1c90236df27e42619caa89e5ec3fe91c` 完成 1,167 项 Rust、格式、严格 Clippy、标准 Tauri release、四项原生隔离检查。ARM64 GUI 单文件 476,208,355 字节，四个入口资源与 13 个附加组件通过摘要校验。复制件可在隔离桌面启动 Mailbox 和 WebView2。
- 同一便携包复制件以真实 Exchange 的 v48 隔离资料运行。首次打开及迁移 1.893 秒，准确恢复 50,426 条可确认身份，其余 54 条历史占位缺少确证，保留原数据。真实只读同步完成，冷正文 434 毫秒、缓存重开 1 毫秒，写回准备保留同一 ItemId，原资料摘要一致。未执行真实标记、移动、复制或删除。回执 `artifacts/reliability/ews-reader-identity-1c90236d.json`。规格见[协议路由修正](../openspec/changes/restore-mail-protocol-routing/proposal.md)。
- 同一便携复制件的五个真实临时邮箱只读同步全部完成，收件箱及发件箱均初始化。有一个收件箱通过两轮从 153 封续跑至 285 封。合计收件 590 封、发件 68 封，远端无写入且原资料摘要一致。回执 `artifacts/reliability/tempmail-page-matrix-1c90236d-portable.json`。

### 目录能力、本地目录收信隔离与正式启动

- 已复现非 IMAP 入队建夹、JMAP 同级排序误入远端队列、系统收件箱原生命令改名和前端对本地目录发起远端补拉。协议能力门禁前移。IMAP 同级排序保留目录路径，Exchange 换父继续发送原有远端载荷，系统目录不可原生改名。
- 本地专用目录使用独立内部路径。旧路径发生冲突时保留本地 ID、名称、父级和邮件。自动调度、整账户同步、IMAP IDLE 及 Exchange 发现只使用远端目录。从本地目录刷新时保留本地当前列表，账户收信按远端范围执行。临时邮箱原有账户级收发归档路径保持适用。
- ARM64 正式包 `f0719520cc704d9cbc9ca43121d4f3dd` 通过标准构建、格式、严格 Clippy、1,174 项 Rust 测试、422 项前端测试和 15 项无头回归。四个入口资源全部内嵌，便携目录仅含一个 476,230,883 字节的 exe，基础和 13 个附加组件摘要均核对。
- 同一 exe 移到隔离目录，零参数启动 748 毫秒内出现 Mailbox 窗口，约 5 秒观测只见 Mailbox 和 WebView2。按实际登记参数启动托盘，721 毫秒内初始化，约 5 秒观测只见 Mailbox，未启动 WebView2。两种模式都无控制台，通知和开机启动登记摘要一致。未切换用户桌面。回执 `portable-ordinary-f0719520.json`、`portable-tray-f0719520.json`。
- 真实 Exchange 资料在隔离副本中拒绝显式本地目录请求，原生耗时小于一毫秒，零邮件入库。随后同账户真实只读同步完成，冷正文 335 毫秒、缓存重开 2 毫秒，远端 ItemId 保留。原资料摘要一致，远端无写入。回执 `ews-reader-identity-f0719520.json`。
- 同一包的五个真实临时邮箱均完成收件箱及发件箱初始化。较大的收件箱从首轮 153 封续跑至 285 封，总计收件 590 封、发件 68 封。原资料摘要一致，远端无写入。回执 `tempmail-page-matrix-f0719520-portable.json`。POP3 原生环回 TLS 正文回归通过，本机未配置真实 POP3 或 JMAP 供应商账户。

### 全局管理邮箱 150% 缩放补测

- 用当前组件和样式重新构建合成长邮件夹具。无头 Chrome 的 28 组检查通过。独立 WebView2 运行时 `157.0.4341.60` 在隔离桌面的实际 144 DPI 下通过 14 组检查，两个语言、320 至 1600 CSS 像素、每组 7 个控件，页面和按钮均在相应边界以内。正式便携复制件实际窗口同为 144 DPI，但隔离桌面未开放该窗口的 WebView2 调试端点，尚缺正式窗口内的长内容联测。回执 `tempmail-global-headless-scheduler-cycle.jsonl`、`tempmail-global-native-webview2-fixture.json`。

### Windows 开机与登录计划任务盘点

- 通过 Windows Task Scheduler 原生只读接口识别可访问的开机、登录任务。任务、相关触发器均开启才计为生效；按当前 exe 路径或已知历史文件名匹配直接执行目标。活动的外部任务阻止新增或迁移自管登记。局部读取失败时保留能确认的任务及原自管状态，并提示重查。停用任务仍可见，自管入口始终可按原归属关闭。
- 本机盘点有 23 条符合类型的直接执行目标，其中 13 条启用，0 条指向 Mailbox。原生盘点约 376 毫秒。应用侧只读综合检查识别一条既有 Mailbox 自管登记。使用隔离注册表验证冲突阻止改写、停用任务允许更新、局部错误保留已知冲突。真实系统启动登记和计划任务均保持原值。
- ARM64 正式包 `4bafcf300250481d996af5b69f748030` 通过标准构建、1,180 项 Rust、425 项前端和 15 项无头回归。四项入口资源与单文件摘要一致。移动后普通启动 801 毫秒内出现 Mailbox 窗口，实际 144 DPI，托盘启动 382 毫秒内初始化。两种模式各采样约 5 秒，无控制台，通知与开机登记摘要未变。真实 Exchange 隔离资料的同步、冷正文和缓存重开回归通过。回执 `portable-ordinary-4bafcf30.json`、`portable-tray-4bafcf30.json`、`ews-reader-identity-4bafcf30.json`。

### 正式 WebView2 窄屏布局与通知协议回跳

- 实际界面复现 360 和 390 像素时临时邮箱列表行被隐式详情行压到零高，吸附导航遮挡添加按钮。修正窄屏临时邮箱栅格行和纵向滚动后，生产前端无头复测 16 组均通过，中英文与 8 个宽度都有实际命中检查。
- ARM64 正式包 `a6e16cf4dece4695a93cbc906580edea` 通过标准 Tauri 构建、格式、严格 Clippy、1,182 项 Rust、425 项前端和 15 项无头回归。便携包为 476,372,195 字节的单个 exe，四项入口资源内嵌且摘要一致。
- 从新目录启动同一个正式 exe，独立 WebView2 诊断复用正式主窗配置及内嵌前端。中英文、七个宽度（360–1600 CSS 像素）实测均为原生 1.5 倍缩放。14 组全部通过临时邮箱首页、全局首页、次页、长详情、关闭详情、返回首页共 84 个阶段。没有横向溢出或可见按钮无法命中。未打开用户桌面或真实资料。回执 `tempmail-global-packaged-layout-a6e16cf4.json`。
- Windows 临时快捷方式测试验证了旧自管记录补齐固定通知标识、迁移保持相同 GUID 和外部快捷方式不被改动。正式复制件收到合成 URI 时，冷启动 5.639 秒内选中指定邮件。托盘已有进程 7.345 秒内接收转发并选中邮件，第二实例退出。未投递或点击 Windows 通知，系统登记摘要一致。回执 `portable-notification-activation-a6e16cf4.json`。

### 真实库本地复制与 IMAPS 快速开关

- `scripts/check_local_copy_search.py` 用只读 SQLite 备份准备 schema 48 隔离副本，复用应用的复制事务和高级搜索。重新打开库后，目标目录能按正文及收件人找到复制件。全文索引列一致，源信封和出站队列不变，前后原资料摘要一致。资料中的附件名索引为 0，附件名仍由 SQLite 合成邮件重启回归覆盖。回执 `real-local-copy-search.json`。
- IDLE 快速关闭再开启保留旧会话的账户名额，直到连接释放。环回端使用实际 IMAPS 会话，已在 IDLE 中和 TLS 建连后等待 IMAP 问候两种场景分别观察到 11 ms 和 10 ms 退出，随后单条 IDLE 恢复。两种场景都恢复了 Inbox 的可调度性。使用隔离设置和合成账户。

### 自动总结发送门与定时发送失败恢复

- 自动总结在正文与脱敏准备完成后、每次模型请求取得共享名额后重查设置。Rust 应用使用隔离设置、SQLite 和实际环回 HTTP 验证发送前关闭为 0 请求、首发后关闭仅保留 1 请求，已有重试计数和错误记录不变。手动总结在自动关闭时仍可用，LLM 总开关关闭时不发送，重开后自动恢复。测试未对外部模型发送。
- 定时任务明确未发送时，原生草稿恢复命令可重开原草稿、正文和附件。旧版中断、接受结果不明或已有远端回执时继续保护。双连接 SQLite 回归注入终态写入冲突，失败提示只在状态持久化后发布，同批任务继续处理。应用内弹条和发件箱的失败提示跟随中英文设置。22 项定向 Rust 测试和 428 项前端测试通过，正式发件箱还需增加失败任务的直接编辑入口。

### 正式便携包 b0e6e43c

- Windows ARM64 标准 Tauri 构建 `b0e6e43ca507423bb385832c4597c8b7` 通过。全仓格式、严格 Clippy、1,189 项 Rust 测试、428 项前端测试、15 项无头界面回归通过，44 项 Rust 默认忽略。单文件 476,409,059 字节，源码、正式前端四项入口资源和 13 个附加运行时组件均已核对。回执 `release-manifest.json`、`portable-release.json`。
- 从带空格的隔离新目录启动。普通启动约 1.20 秒出现 Mailbox，进程树仅见主程序和 WebView2。托盘启动约 2.41 秒完成资料初始化，采样仅见主程序。两种启动各观测约 5 秒，没有控制台，开机启动及通知登记摘要不变。回执 `portable-ordinary-b0e6e43c.json`、`portable-tray-b0e6e43c.json`。
- 同一个便携包在实际 150% 下通过 14 组、84 个阶段的全局邮箱布局回归。中英文、360–1600 CSS 像素下，入口、分页、长详情与返回均可命中且无横向溢出。回执 `tempmail-global-packaged-layout-b0e6e43c.json`。
- 正式 WebView2 在隔离桌面显示定时任务失败提示与发件箱的相同中文原因。测试账户在派发前被停用，任务状态写入 `failed`。草稿、快照、附件字节保留，连接、发送尝试和远端操作队列均为 0。本机登记未变，原生 Rust 回归另验草稿恢复。回执 `scheduled-send-failure-b0e6e43c.json`。
- 便携复制件在真实 Exchange 资料副本通过迁移、同步、冷正文与缓存重开。50,426 条已确认身份保留，冷正文 339 ms、缓存重开 1 ms，原资料摘要一致，远端写入为 0。回执 `ews-reader-identity-b0e6e43c.json`。
- 同包使用五个真实临时邮箱分别拉取收发。隔离副本共保存 590 封收件、68 封发件，最大账户用两轮从 153 封续至 285 封并完成收件基线。所有账户收发基线就绪，原资料摘要一致，远端写入为 0。回执 `tempmail-page-matrix-b0e6e43c-portable.json`。
- 智能文件夹使用合成扫描资料，在真实 WebView2 中验证失效范围禁止运行和隐式保存。显式改绑与修改顺序后，查询只返回新账户结果。完整重启后仍保持，SQLite 对应记录及旧失效标记核对通过。回执 `smart-folder-rebind-b0e6e43c.json`。

### 定时发送持久恢复与发件箱草稿保护

- v51 持久保存本轮认领的尝试身份。SQLite 两连接回归覆盖已认领未登记、明确失败、已接受、结果不明和历史无证据。重新认领后，旧标识不能登记尝试、释放新认领或写回终态。人工核验的结论只能作用于对应的尝试和排程。
- 失败草稿恢复、定时发送及撤回发送共享已存在尝试的保护规则。前端使用后端授权的草稿 ID，原生端再次确认可编辑。冻结签名只追加一次，无法分离的旧引用和签名原样保留。普通草稿仍能创建独立冻结快照，原正文不变。
- 发件箱的保护查询采用覆盖索引，同秒条目使用种类和标识稳定排序。SQLite 3.50.4 内存夹具含 2,500 条排程、2,500 条尝试，两组返回的 100 条相同。三轮读取中位数从 650.82 ms 降至 28.01 ms。v50 迁移回归验证实际索引列。回执 `outbox-draft-protection-query.json`。
- 正式便携包 `5ece57bf` 在隔离桌面冷启。424 ms 内清除未登记旧认领并恢复原计划时间，同资料第二实例 47 ms 退出。到期后只记录一次派发前失败，中文发件箱和提示原因一致。实际点击「编辑保留的草稿」恢复原主题、正文和附件，旧中断和待核实条目没有按钮。连接、发送尝试及远端操作队列为 0。原草稿和附件字节一致。回执 `scheduled-retained-draft-5ece57bf.json`。
- Windows ARM64 构建 `5ece57bfcfa7416e874c1a50b383864c` 经标准 Tauri 流程生成，单文件 476,445,923 字节。格式、严格 Clippy、1,199 项 Rust 测试、430 项前端测试、15 项无头界面测试通过。44 项 Rust 默认忽略。内嵌四项入口资源与 13 项运行时组件的摘要均匹配。移动后的普通窗口 679 ms 内出现，托盘在 329 ms 内初始化，各采样 5 秒均无控制台，启动及通知登记摘要保持一致。回执 `portable-ordinary-5ece57bf.json`、`portable-tray-5ece57bf.json`。
- 同一个便携包打开真实 Exchange 副本并从 v48 迁移至 v51，保留 50,426 条可确认服务端身份。原生只读收信和正文读取通过，冷正文 491 ms、缓存重开 3 ms。原资料摘要一致，远端写入为 0。回执 `ews-reader-identity-5ece57bf.json`。
- 同包全局邮箱烟测通过中文 1280、英文 390 CSS 像素两种窗口共 12 个阶段。此前全宽度矩阵按原构建保留。回执 `tempmail-global-packaged-layout-5ece57bf-smoke.json`。
- 同一正式复制件零参数正常启动和实际登记参数托盘启动均通过。约 5 秒进程采样没有控制台，通知和开机登记未变。回执 `portable-ordinary-a6e16cf4.json`、`portable-tray-a6e16cf4.json`。
- 同一包完成真实 Exchange 收信、冷正文及缓存重开和五个临时邮箱的收发归档。临时邮箱隔离副本共归档 590 封收件、68 封发件，较大收件箱从 153 封续跑到 285 封。源资料摘要一致，远端仅只读。回执 `ews-reader-identity-a6e16cf4.json`、`tempmail-page-matrix-a6e16cf4-portable.json`。

### 普通模型派发与应用锁

- 隔离原生测试以两条本机 HTTP 请求占满共享名额。锁定后排队的结构化请求和设置页探测均返回应用锁定错误，服务端仍只收到原先的两条请求。首个结构化响应触发回退前锁定并快速解锁时，旧任务零回退，新建任务可发出请求。两类测试只用合成内容和临时资料。
- SQLite 前后对照确认自动总结暂停后重试次数、末次错误和时间戳一致。手动总结向界面返回锁定原因，也保留已存在的失败记录。测试名为 `model_lock_revokes_structured_fallback_after_unlock` 和 `prepared_summary_uses_live_settings_and_pauses_without_counting_failure`，均见 `artifacts/reliability/rust-2.log`。
- 正式便携包 `fadf602b8f144c8e8599618c35b629c4` 为 476,457,699 字节，SHA-256 为 `6eed0f6d949d06b844ee0f0a0483e6423007012060d763ab0bc0adaca1979e5f`。格式、严格 Clippy、1,200 项 Rust 测试、430 项前端测试、15 项无头界面测试与标准 Tauri 构建通过。44 项 Rust 测试按现有配置忽略。
- 移动后的普通窗口在 717 ms 内出现，托盘在 2,525 ms 内初始化。每种模式采样约 5 秒，没有控制台，启动与通知登记一致。全局邮箱原生烟测覆盖中文 1280、英文 390 CSS 像素，共 12 个通过阶段。回执 `portable-ordinary-fadf602b.json`、`portable-tray-fadf602b.json`、`tempmail-global-packaged-layout-fadf602b-smoke.json`。

### 正式包 fadf602b 的收信与通知权限复测

- 2026-11-22 使用一致 SQLite 副本和移动后的单文件复测。只用已有 access token 时，Exchange 和 1 个 IMAP 完成，其他 7 个 IMAP 返回 `IMAP_XOAUTH2_FAILED`。正常路径一次完成 8 个 IMAP、1 个 Exchange、5 个临时邮箱。正常续期后，同样的禁刷新隔离诊断通过 9/9，两轮隔离测试原设置、SQLite 及 WAL 摘要一致。三份回执为 `isolated-existing-inbound-fadf602b-before-renewal.json`、`native-20261122T104036Z.json`、`isolated-existing-inbound-fadf602b.json`。
- 同包在真实 Exchange 资料副本中维持 schema 51 和全部 50,427 条已确认的服务端身份。显式同步本地目录返回 `SYNC_LOCAL_FOLDER_ONLY`，随后远端只读收信完成，冷正文 309 ms、缓存重读 2 ms，首次读取后 ItemId 仍可解析。原资料摘要一致。回执 `ews-reader-identity-fadf602b.json`。
- 原生通知权限只读采样表明，当前 Windows 对稳定 Mailbox 标识返回 `Enabled`。没有发送通知或写入设置。独立登录会话仍需验证真实投递、点击回跳及关闭通知后抑制投递。四项诊断实例隔离检查通过。回执 `readonly-windows-toast-setting-fadf602b.json`、`diagnostic-isolation-fadf602b.json`。

### 收信诊断覆盖 POP3 与 JMAP

- 旧包 `fadf602b` 的诊断跳过 POP3、JMAP，隔离资料里的全量与两个单账户回执均缺失结果。正式 `3ae8dcd4` 通过同样三组回归。POP3 缺凭据返回 `IMAP_CREDENTIAL_MISSING`，JMAP 缺端点返回 `JMAP_SERVER_CONFIG_MISSING`。两个账户仍为待认证，邮件写入计数为 0。回执 `diagnostic-protocols-fadf602b.json`、`diagnostic-protocols-3ae8dcd4.json`，验收脚本 `scripts/check_native_sync_protocols.py`。
- 标准 ARM64 Tauri 构建、格式、严格 Clippy 和 1,200 项 Rust 测试通过，44 项按配置忽略。单文件 476,457,699 字节，SHA-256 为 `9c01bd5733af8a87b6aad76b2f670df2552de825078edf0af9d3cd7b6987e621`。移动后普通窗口 795 ms 内出现，托盘 423 ms 内初始化。两种启动约 5 秒内均无控制台，通知和开机启动登记摘要一致。回执 `portable-ordinary-3ae8dcd4.json`、`portable-tray-3ae8dcd4.json`。
- 新包在同一套真实资料副本上禁刷新复测，8 个 IMAP 和 1 个 Exchange 均完成。原设置、SQLite 和 WAL 摘要一致，没有远端修改。回执 `isolated-existing-inbound-3ae8dcd4.json`。

### Exchange 完整正文收件人索引

- 真实 schema 51 隔离副本通过生产本地复制。重开后按正文和收件人找到目标复制件，源信封、完整索引、待发队列及原资料摘要一致。真实库中 139 封带附件提示且有正文引用，独立附件元数据及附件名 FTS 行均为 0。未找到同时满足完整 MIME、现有正文和收件人索引、允许本地复制的真实附件名候选。回执 `real-local-copy-search.json`、`local-attachment-index-coverage-20261122.json`。
- 在真实 Exchange 隔离副本读取同一封邮件。`3ae8dcd4` 的缓存有 8 个 To/Cc 地址，收件人索引为空，限域查询未命中。`f0861e34` 复用一次 MIME 解析，把同样的地址头纳入索引。进程退出后重开数据库，限域查询命中。新包冷正文 603 ms、缓存重读 2 ms，ItemId、已读状态和待发队列保持一致，未向远端写入，原资料摘要一致。回执 `ews-recipient-index-3ae8dcd4.json`、`ews-recipient-index-f0861e34.json`。
- 逐份检查 328 封真实完整 Exchange 历史缓存。采样窗口为每份 MIME 的 64 KiB 前缀，所有文件可读，均没有可补索引的 To/Cc 头。后续需区分有本地头的离线补齐和缺地址时的只读地址字段补取，保留原正文。回执 `ews-legacy-recipient-coverage-20261122-full.json`。
- ARM64 构建 `f0861e34262f455fa362dedfbf420baa` 通过格式、严格 Clippy、1,200 项 Rust 测试和标准 Tauri 构建。单文件 476,458,211 字节，SHA-256 为 `c245ca4e5b15d26c48853aff2a466544117aa0d04866e1b08cf0ab300560b682`。首次打包因磁盘空间不足失败。用 NTFS 可逆压缩 14 份旧调试符号文件后，可用空间由 294,047,744 增至 1,135,468,544 字节，抽样符号哈希相同，同一构建重试打包通过。
- 移动复制件的普通窗口 729 ms 内出现，托盘 325 ms 内初始化。分别采样约 5 秒，没有控制台，开机启动及通知登记摘要一致。回执 `portable-ordinary-f0861e34.json`、`portable-tray-f0861e34.json`。

### 同步完成后的账户状态与定向刷新

- 收信成功后后端先入库账户状态再发 `sync://completed`，但前端定向刷新只复用缓存的账户列表，界面会停在「待认证」，用户看到「有账号收信失败」。修复后除标读补查（countsOnly）外，刷新都重读账户列表并以它为准：已删账户与其文件夹/未读缓存一并清理，新账户按其顺序补查；文件夹与未读数仍只补查受影响账户（含新增账户）。受影响 id 含未知账户时回退为全量刷新；countsOnly 仍只补未读数，不重读列表。前端 5 个回归断言状态更新、调用范围、删除账户、新增账户与未知 id 回退（`src/App.accounts.test.tsx`）。
- 同一轮改动含原生同步进度按 100 毫秒合并、任务完成后丢弃未显示进度，以及同步后的文件夹/未读数改走异步命令，缓解同步期间前台卡死。定向回归复现旧逻辑同一批 20 条进度提交 20 次状态更新。真实收信负载下的界面响应实测见 [审计任务 8.10](../openspec/changes/audit-mailbox-reliability-and-performance/tasks.md)。
- 复核补两处边界：定向刷新丢弃已删账户时同时清理其文件夹与未读缓存，新账户按服务端列表顺序纳入并补查。新增删除、新增账户两个回归用例。
- 前端门禁 `python scripts/verify_reliability.py frontend` 通过：73 个测试文件、436 项全部通过，生产构建成功。
- 标准 ARM64 Release `7ed8670c`（源码 `6cf98b7`）经 `python scripts/verify_reliability.py release` 生成：`target/release/mailbox-app.exe` 37,457,408 字节，SHA-256 `ac31bd4e…a375`，内嵌四项界面资源核对通过、无 Mock 残留，与 `release-manifest.json` 一致。Rust 门禁在本树实跑通过：`cargo fmt --all --check`、严格 Clippy 与 `cargo test --workspace --no-fail-fast` 三项 exit 0，77 个测试目标共 1,210 项通过、44 项按配置忽略、0 失败（回执 `rust-receipt.json`、`rust-2.log`）。上一会话在 18b5d4e 上的同一门禁只完成格式与 Clippy，测试停在编译阶段，其结论不计入验收。

### 列表多选交互与侧栏/列表密度

- 用户反馈列表左侧常驻空列、标题被截断、侧栏行间空隙过大。根因三处：`.message-row-lead` 无论是否多选都保留 24px 槽位与 8px 列间距；AI 总结按钮遗留 `min-width: 5.5rem`（实测 77px，其余图标按钮 32px）；列表标题与操作组争宽导致「统一收件箱」被截断。
- 改为按需多选：默认不进入勾选模式，行首不渲染复选框与槽位；右键菜单「多选…」或首次按 `x` 进入，`Esc`、批操作条关闭、整批成功后退出；顶部全选只在勾选模式出现。Web Mock 实测（列表宽 455 CSS）：未进模式时行首复选框 0 个、行首文字起点由约 32px 提前至 9px；进入模式后复选框出现并保留 Shift 范围连选。
- AI 总结按钮去掉遗留最小宽度后回到 32px；列表宽压到 332 CSS 时标题「统一收件箱」不再截断。侧栏统一间隙 8px 收紧至 4px，28px 行高下的行间节奏与 4px 版本前后截图对比通过。
- 前端门禁 436 项与生产构建通过。以上为 Web Mock 测量，正式窗口的实际观感按原生单文件复核。

### 存储维护重试与规范勾选回填

- WAL 截断补上维护侧有限重试：`wal_checkpoint_truncate` 仍在活跃读者下立即返回 busy（`crates/storage/tests/wal_checkpoint.rs` 断言不等待），`maintenance::checkpoint_once` 对 Truncate 模式最多尝试 3 轮、每轮间隔 50ms，仍 busy 则如实上报失败；新增 `wal_truncate_retry_is_bounded_and_only_while_busy` 覆盖决策边界。
- 本轮 Rust 门禁实跑通过：`cargo fmt --all --check`、严格 Clippy 与 `cargo test --workspace --no-fail-fast` 三项 exit 0，77 个测试目标共 1,211 项通过、44 项按配置忽略、0 失败。前端 436 项与生产构建通过。
- 规范勾选按代码现状逐条核实后回填，不再保留“已完成但未勾选”的失真：`polish-release-readiness` 19 条全部核销（其中 5.1 重试为本轮补实现）；`ai-auto-triage-pipeline` 回填 21 条，保留 6.1（真实库日期回填/行数核对）与 6.2（真实账户 UI 验收）未核销。
- 剩余未核销仍集中在真实环境：收信诊断覆盖之外的 audit 7.3（真实服务端写入与对外发信需授权）、audit 8.10（同步期间界面响应实测）、restore-mail-protocol-routing 5.2（真实 Exchange 只读会话）、portable-windows-release 2.3（系统通知实际投递与点击）。

### 原生收信验收与 SJTU 校友邮箱 TLS 失败

- 正式构建 `298cfa4b`（二进制 `215cfc4e…`）的原生诊断覆盖 14 个账户：13 个完成，`user@alumni.example.com`（IMAP + 应用密码）在 180 ms 内返回 `IMAP_TLS_FAILED`。回执 `native-20261123T000019Z.json`。
- 端点 `mail.alumni.example.com:993` 证书链经 OpenSSL 校验通过（有效期至 2026-12-05，TrustAsia 交叉链）。同一端点用 Windows Schannel 复现失败：`curl --tls-max 1.2` 与 .NET `SslStream`（TLS1.2/1.3）均握手失败，OpenSSL TLS1.2 成功并协商 `ECDHE-RSA-AES128-GCM-SHA256`。
- 决定性证据：客户端仅提供 PSS 签名算法时服务器返回 `illegal_parameter(47)`，同时提供 PKCS#1 时握手成功 —— 该服务器只接受 PKCS#1 签名算法，而当前 IMAP TLS 栈为 `native-tls`（Windows 上即 Schannel），与服务器协商不兼容。
- 同一次原生安静刷新验收的响应性数据达标：快照最大 20 ms、界面计时器最大间隔 116 ms、侧栏账户/未读读取 5 ms 与 7 ms、quiet read 20 次、连接峰值 4/6；脚本整体仍判失败只因为该账户留下 1 个失败徽标，故 audit 8.10 暂不核销。

### IMAP TLS 回退实现与 SJTU 网关上游限制

- 已落地「系统 TLS 优先、握手失败换 OpenSSL 重连一次」的 IMAP 传输层回退：仅 `IMAP_TLS_FAILED`、`IMAP_STARTTLS_UPGRADE_FAILED` 触发，凭据/代理/超时不切换；回退用系统根证书（`rustls-native-certs` 导入 60 个根），TLS 1.2 为上限，保持校验强度。纯函数回退判定有单测。
- 复验结论：`user@alumni.example.com` 仍为 `IMAP_TLS_FAILED`。日志证明回退确实执行（`[imap] tls backend Native failed` → `openssl tls fallback ready, roots=60` → `[imap] tls backend OpenSsl failed`，耗时 180→394 ms）。同一端点在 msys OpenSSL 3.5.4 CLI 下可握手（协商 `ECDHE-RSA-AES128-GCM-SHA256`），而 vendored OpenSSL 3.6.3、3.5.5 与 Python 的 OpenSSL 3.0.18 均被服务器直接断开；仅提供 PSS 签名时服务器返回 `illegal_parameter(47)`，含 PKCS#1 才成功。
- 因此该账户缺口属上游 TLS 构建差异，非本项目配置可解；回退机制保留（对其它可能受 Schannel 签名算法限制的网关有效），临时固定 OpenSSL 版本与调试探针已撤销。真实端点探针以 `MAILBOX_TLS_COMPAT_HOST` 环境变量门控、默认忽略，供后续版本复验。

- 交付构建 `cd4b5883`（二进制 `2d4f22e5…`，37,524,992 字节）经 `run_native_diagnostics.py` 复跑 14 个真实账户：13 个完成（outlook 新增 1 封、Exchange 新增 3 封），仅上述 SJTU 账户仍 `IMAP_TLS_FAILED`。回执 `native-20261123T022222Z.json`。

- 2026-11-23 用户决策：SJTU 校友邮箱按「已知限制」处理，不再继续深挖 TLS 实现。界面侧把 `IMAP_TLS_FAILED` 从笼统网络失败改为说明性文案（已尝试系统 TLS 与 OpenSSL 兼容模式、可更换端口/加密方式或联系服务商），并标为非重试类，避免误导性「请稍后重试」。

- 交付构建 `ab31d7b5`（二进制 `e8013a86…`，37,525,504 字节）经标准 Tauri 流程生成并通过内嵌资源与无 Mock 核对；前端 73 文件 437 项测试与生产构建通过。

### 附件系统与保存链路审计

- 审计覆盖下载/保存、二进制 IPC、blob 压缩与逐出、撰写侧打包发送。已落地的一批见 [附件体验变更](../openspec/changes/attachment-save-and-ux-polish/tasks.md)：保存成功 toast 与已保存态（避免静默生成同名副本）、`aria-label` 含文件名与大小（同名项带位置）、远端附件显示 `encoded_size`、保存中不确定进度条、远端列表失败清空并可重试、撰写侧合计用量与具名删除按钮、未定义 token 与窄栏 chip 挤压修复、`sanitize_filename` 拒绝全点名与 Windows 保留名（附单测）。
- 性能类发现记录为后续项（未在本轮改动）：`message_attachment_bytes` 仍按 96 MiB 上限整封载入并二次拷贝而非真正流式；正文渲染仅为取附件大小就对每个附件 base64 解码，缓存命中路径会重放；发送侧附件多次全量 `clone()` 再整封 base64（+33%），25 MiB 附件峰值约 110 MiB；远端附件每次保存新建 IMAP 会话并重复拉 BODYSTRUCTURE，取消窗口 30 秒、无断点续传；无内容寻址去重；本地附件读存闸门仍为 1 个许可（放大并发会成倍抬高内存峰值，故暂不调整）。
- 本轮门禁：前端 73 文件 437 项与生产构建通过；Rust fmt、严格 Clippy 与全工作区测试通过（77 个目标、1,213 项通过、46 项按配置忽略、0 失败）。

- 附件改动版交付构建 `d3dc4345a7bb4bbeb139d01a5f9f5c89`（二进制 `783b63b9…`，37,526,528 字节）经标准 Tauri 流程生成，内嵌资源与无 Mock 核对通过。

### 附件性能：只解码目标附件（已落地）

- `message_attachment_bytes` 从「整封读入（96 MiB 上限）+ 全量解析 + 全部分件」改为复用骨架流式路径：`open_verified_read_stream` + `copy_verified_attachment` 只解码请求的那一个附件，峰值内存从 ~96 MiB 降到「附件本身」（仍受 25 MiB 内存档位约束）；骨架不可用或格式超出扫描器能力时退回有界完整解析。远端附件在该命令上显式拒绝（`ATTACHMENT_REMOTE_SAVE_ONLY`），并补了回归用例。
- 核实结论：mail-parser 0.11 在 `parse()` 阶段已把各 part 解码进 `PartType`，`contents()` 只是只读视图，因此原审计里「渲染期为取 size 解码附件」在本库实现下不可达；真正可省的是 `message_attachment_bytes` 的整封载入与全解析（已做）。
- 其余四项按依赖记录在变更里：发送侧 `Arc<[u8]>` 去克隆与 SMTP 分块写出、远端清单缓存+并发闸门+会话复用/续传、附件内容寻址去重（需 schema 迁移）、按块 Channel IPC（需前后端协议同步改）。
- 流式附件版交付构建 `afba637d84634233a46c3362a101c2bd`（二进制 `3658cfb9…`，37,572,096 字节），资源自检与无 Mock 核对通过；Rust 门禁 fmt/Clippy/全工作区测试全绿。
