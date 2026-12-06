# Design: optimize-sync-scheduling

## 1. 文件夹 due 修正

`jobs_run.rs` 终态回写处：`run_scope == "folder"` 的 600s 改为 `max(600, poll_secs)`，其中 `poll_secs = poll_interval_minutes.max(1) * 60`（与 inbox 分支同一来源）。语义：文件夹间隔 = `max(10min, poll_interval)`——默认 1min 下维持原 10min，用户调大间隔时文件夹不再比 Inbox 勤。

## 2. 认证失败长退避

在 due 回写分支加判定：`authentication_rejected(error) && run_scope != "folder"`（与 `NeedsAuth` 状态迁移同一条件）时，due = now + 60min，不走 `retry_delay`。账户已转 `NeedsAuth`，用户修复凭据后由手动/重启同步即时恢复；自动路径不再每分钟撞认证墙。

## 3. 调度器惰性扫描

`periodic_loop` 每 5s tick 先做纯内存检查：锁 `NEXT_DUE`，看是否存在 `*next <= now` 的 key。

- 有到期 key → 走现有全量流程（config + accounts + folders）。
- 无到期 key 且 `due` 非空且距上次全量扫描 < 60s → `continue`，零 I/O。
- `due` 为空（启动冷态/全部被 prune）或距上次全量扫描 ≥60s → 全量流程，刷新扫描时间戳。

这保证：新账户最迟 60s 被拾取；`settings.json` 变更最迟 60s 生效；正常稳态下 5s tick 只做一次 Mutex 读。

## 4. 通知事件驱动

- 新增 `pub(crate) static NOTIFICATION_WAKE: Notify`（runtime 模块）。
- `notification_loop` 改为 `select! { _ = NOTIFICATION_WAKE.notified() => dispatch, _ = sleep(30s) => dispatch }`——事件即时派发 + 30s 兜底。
- 唤醒点：`jobs_run` 同步任务完成且 `report.total_inserted > 0` 时 `notify_one()`；其余 intents 写入路径（若有）同样戳醒。

兜底 tick 保留的原因：intents 在 storage 事务内写入，跨 crate 无回调；30s 兜底覆盖任何漏戳路径。

## 风险

- 惰性扫描依赖 `NEXT_DUE` 覆盖全部应调度对象；`due.retain` 清账户时若误删导致永不调度——扫描保底每 60s 一次可自愈。
- 通知 30s 兜底下，极端漏戳路径最坏延迟 30s，可接受。
