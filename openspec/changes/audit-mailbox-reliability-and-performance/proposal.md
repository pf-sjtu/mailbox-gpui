## Why

2026-09-14 对当前 HEAD `566c66ad1cab49f7575318ea71d5dfe381683aaa` 的代码审计发现 11 项可行动问题，涉及引用内容外发、本地操作与 outbox 一致性、搜索、后台开关、列表状态和清理性能。已有优化解决了部分热路径，但缺少跨路径、失败及并发场景验收；本变更补足这些行为合同，详细证据见 `audit.md`。

## What Changes

- P1：让“保留引用正文”控制实际预览、草稿及发送内容；将单封 move/copy/flags 的本地写入与必要 outbox 意图合为事务。
- P2：本地复制同时维护完整搜索索引；降低 blob 回收的重复全表扫描成本。
- P2：解决 quiet 刷新抢占分页、已删除邮件残留和“全部已读”失败后 UI 不收敛的问题。
- P2：关闭自动同步及时取消 IDLE；惰性调度忽略被 IDLE 抑制的过期目标；关闭自动总结阻止队列内尚未开始的外发。
- P2：定时发送在后端执行与立即发送一致的附件限额、账户状态校验。
- 为每项提供故障注入、并发或规模验证任务，并按任务清单记录真实原生环境验收与 release 构建。

## 后续整改范围

- 临时邮箱增加可手动添加的全局管理入口，浏览服务端邮件时关闭提醒和本地存档。普通邮箱和固定临时邮箱可独立配置提醒，默认开启。
- 补齐文字对比度、未读状态、六档重要度图例和邮件列表一致性，以及全局邮箱在窄窗口、长内容和高缩放下的布局约束。
- 按协议约束服务端目录操作。本地变更前校验支持情况，保留纯本地目录管理和已支持的远端能力。
- 将本地专用目录排除出远端收信。目录发现遇到旧本地路径冲突时分别保留两类目录和原邮件。
- 应用锁定时暂停普通模型尚未发出的请求，覆盖并发排队、结构化回退和设置页连通性探测。锁定导致的暂停保留自动总结重试预算。
- 收信恢复与历次真实回执见 [审计索引](audit.md)。POP3、JMAP 和 Exchange 的路由与正文身份修正见 [协议提案](../restore-mail-protocol-routing/proposal.md)。Windows 单文件便携、无控制台启动及历史开机启动项去重见 [便携发布提案](../portable-windows-release/proposal.md)。Jev 相关工作按用户要求排除。

逐项完成状态和待验收场景见 [任务清单](tasks.md)，跨变更整改状态、发布版本和验证回执见 [整改验收台账](../../../docs/mailbox-audit-status.md)。

## Capabilities

### New Capabilities

当前 `openspec list --specs` 返回空，主规格尚未建立。以下复用既有 changes 的能力路径，以独立命名的增量要求补充已有合同；不重复声明整个功能，也不修改旧提案或替其勾选完成。

- `mail-composition`: 引用选择的实际内容一致性、定时发送后端校验一致性。
- `mail-organization`: 单封本地/outbox 原子性、批量已读 UI 结果收敛。
- `search`: 本地复制的完整索引一致性。
- `app-shell`: 列表请求生命周期与已加载窗口权威对账。
- `sync-engine`: 自动同步关闭取消接线、IDLE 抑制下的惰性调度。
- `ai-triage`: 自动总结运行中关闭的待执行任务边界。
- `storage-maintenance`: blob 引用查询与回收的规模约束。
- `temp-email` — 全局管理视图、只读浏览及本地存档边界。
- `notifications` — 各账户提醒默认值、覆盖和全局管理邮箱例外。

### Modified Capabilities

无已发布主规格可直接修改；实施前再次检查主规格及同路径在途变更，按 requirement 名称合并，不能覆盖既有合同。

## Impact

- 前端：`src/compose*`、`src/App.composeActions.ts`、`src/App.messages.ts`、`src/App.actions.ts`、原生刷新 hook。
- Rust：`crates/app/src/message/`、`config_commands.rs`、`runtime/`、`ai/triage/`，storage 的 messages/index/blobs/schema。
- 预计增加内部事务 API、引用结构元数据、已加载列表对账能力和 blob 索引迁移；具体 IPC 兼容及旧草稿处理见 `design.md`。不新增协议或外部服务依赖。
- 关联旧变更：`bootstrap-multi-mailbox-client`、`optimize-mail-sync-storage`、`optimize-sync-scheduling`、`imap-idle-inbox`、`ai-auto-triage-pipeline`。后者目前为 0/23 勾选，但代码已存在；状态差异不等于功能未实现。
- 初始状态记录于上述首轮规划。当前实现、回执和待验收项见 [任务清单](tasks.md)。
