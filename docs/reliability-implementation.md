# 稳定性与资源架构改造

> 历史（WebView 时期）。以下 checklist、界面描述与构建回执对应当时版本。当前同步、托盘和界面接线见 [实现参考](implementation-reference.md)，复验入口见 [工程流程](engineering-workflow.md) 与 [GPUI 自动迭代](ui-iteration.md)。

as_of: 2026-09-08。用户批准全面改造；运行/托盘新邮件目标 1–2 分钟，限制内存但保留磁盘离线副本。历史 outbox 先验证远端状态，再恢复可证明未执行且仍有效的操作。

## 实施与验收清单

- [x] 工作区源码、配置、SQLite 与 blob 可恢复基线
- [x] 原生任务监督、账户互斥、连接预算、取消与超时
- [x] 每账户一个自动任务；Inbox 默认 60 秒，其余文件夹 10 分钟、目录发现 30 分钟
- [x] 认证与网络健康分类，OAuth 刷新去重
- [x] Outbox 到期领取、退避和核对状态机；无法证明的历史操作保持隔离
- [x] 高频查询、入站提交、队列状态接入有界 DB 服务；低频旧命令保留兼容路径
- [x] 串行配置更新、原子替换、同步/通知设置迁移
- [x] 持久新投递候选、偏好/DND/VIP/去重及原生投递
- [x] Blob 跨实例在途保护，磁盘离线内容保留
- [x] 前端状态拆分、32 MiB LRU、附件按需、列表窗口化与静默刷新
- [x] 结构化诊断、受限日志与运行快照
- [x] 回归测试和真实 IMAP / EWS / 临时邮箱收信；不将未知历史写回称为已恢复
- [x] release 构建；原生 150 秒界面回归：两个 IMAP Inbox completed，失败徽标 0，列表卸载 0，全幅 loading 0，最大排队 4 / 活跃任务 8 / 连接 4
- [ ] 完整一小时资源观察与新来信时延统计；已有短时样本不能替代该验收

## 收信失败、队列和闪动的后续修正

- 自定义文件夹的 `special_use=NULL` 曾使通知判定读取 bool 失败；查询改为 `COALESCE(..., 0)` 。新增回归先复现 `Invalid column type Null`，修复后通过；同一真实文件夹再次收信成功。
- 自动任务每账户最多一个，Inbox 优先；下次时间在完成后设置，其他文件夹失败至少间隔 10 分钟。手动请求保留独立语义，不靠前端定时器协调。
- `runtime_snapshot` / `sync://completed` 增加 `folderId`、`scope`、`inboxStatus`、`queuedAtEpochSecs`；执行开始时间与入队时间分开。账户状态在完成事件之前落库。其他文件夹失败不得覆盖 Inbox 成功状态。
- 后台视图更新采用 250ms 合并和 singleflight；不切换全幅 loading、不卸载邮件列表，不清空当前内容，不隐式标已读。
- Schema 35 增加与列表排序匹配的 ASC 表达式索引，反向遍历保留 `rowid DESC` 顺序。10 万封基准中列表约 0.66ms、搜索约 1.22ms、索引完整性检查约 653ms；不代表网络收信时延。
- 原生界面验证使用 `scripts/check_native_refresh.ps1`：仅对哈希验证的新 release 启动受控观察，暂停 outbox 和自动清理；DevTools 仅监听本机，结束后关闭自建进程树。
- 原生结果在 `artifacts/reliability/native-refresh.json`；release 身份在 `release-manifest.json`。本次构建 binary SHA256 为 `15fcc2ac8b4cd9e3d6e6816ec742f633b1c3112282266ccbdd057345f40ae129`，没有自动提交 Git。

## 已确认的改造前证据

前端同步默认 10 分钟且下限 5 分钟；真实库 IMAP 两账户和 Exchange 一账户为 needs_auth。Outbox 前 50 条 pending 均为 EWS_GET_ITEM_FAILED 的 MOVE，累计重试最高 15684。通知在整轮收信后通过总插入数触发，未消费完整决策/去重路径；DND DTO 不匹配。配置直接覆盖写，GC 引用快照无在途保护。

数据库 quick_check=ok；20429 封，75 文件夹，blob 260484976 bytes。前端基线 11 文件 / 125 测试通过。此证据不能替代真实端点故障复现。

## 交付边界

2026-09-09 UI 标识修正：规则目标选项、摘要、侧栏提示、复制菜单、阅读标题统一使用友好名称及父级层级；缺失名称/失效目标使用明确提示。撰写会话 ID 与同步状态账户 UUID 不再直接显示。仅更改展示层，原始协议路径和 IPC 标识保持不变。

本轮前端 143 项测试通过，并完成 `pnpm build:app`。真实原生 Exchange 界面验证覆盖 48 个文件夹（43 个 EWS 路径）：选项文字与侧栏提示的内部标识暴露数均为 0，操作 value 全部保持原 ID，未保存规则。证据见 `artifacts/reliability/native-labels.json`；当前二进制身份以 `release-manifest.json` 为准。

2026-09-09 单封 AI 总结后续修正：真实端点曾返回空对象或错误类型的 bullets，却被当作成功摘要。单封结构化调用现验证 1–3 个非空字符串要点，不合格继续既有三阶段降级，最终仍不合格则报错；其他 AI tool 契约本轮不变。前端等待当前正文就绪，隔离迟到的启动响应和跨邮件结果，并以安全 Markdown 列表显示摘要。侧栏底部工具栏移除重复 padding，按钮下边距从 18px 减至 10px。前端 145 测试与完整 Rust fmt/clippy/test 通过；真实原生回归入口为 `scripts/check_native_refresh.ps1 -TestScript test_native_ai.mjs`，只记录状态和几何信息，不记录邮件内容或凭据。

最终 release 上连续两轮真实回归通过：直接调用与原生按钮均返回有效摘要，界面各显示 3 条要点、无原始 JSON；底部间距均为 10px，按钮高度保持 32px。最后一轮结果见 `artifacts/reliability/native-ai.json`，底栏截图见 `sidebar-footer.png`。

工程收尾运行 [当前 GPUI 门禁](engineering-workflow.md#完整交付门禁)。回退须还原与旧二进制匹配的数据库备份，并核对升级期间的远端写入。
