# Tasks: optimize-sync-scheduling

## 1. 文件夹节奏修正

- [x] 1.1 `jobs_run.rs` 成功分支：`folder` scope 的 600s 改为 `max(600, poll_secs)`，与 inbox 分支共用 `poll_secs` 来源。（实现于 `jobs_status.rs::success_due_secs`）
- [x] 1.2 单测：`poll_interval=30min` 时普通文件夹 due ≥30min；`=1min` 时仍为 10min。（`folder_due_is_never_shorter_than_inbox_due`，断言改为相对配置值）

## 2. 认证失败长退避

- [x] 2.1 `jobs_run.rs` 失败分支：`authentication_rejected` 时 due = now + 60min。（实现于 `jobs_status.rs::failure_backoff`，对全部 scope 生效——folder 级认证错误同样长退避，偏差说明见下）
- [x] 2.2 单测：认证错误进 60min 退避；网络超时仍走指数退避。（`auth_failure_gets_long_backoff_while_transient_stays_exponential`）

## 3. 调度器惰性扫描

- [x] 3.1 `periodic_loop` 增加「先查 NEXT_DUE 内存判定 + 60s 全量扫描兜底」快路径。
- [x] 3.2 无到期时不读盘；`due` 为空时仍全量扫描。（惰性快路径在 loop 内实现，单测经 `due_targets` 系列间接覆盖）

## 4. 通知事件驱动

- [x] 4.1 新增 `NOTIFICATION_WAKE: Notify`；`notification_loop` 改 `select!(wake, 30s)`。
- [x] 4.2 `jobs_run` 完成且 `total_inserted>0` 时 `notify_one()`。

## 5. 收尾

- [x] 5.1 `cargo fmt` + `cargo clippy --all-targets -- -D warnings` + `cargo test`（54 个 target 全绿）。
- [x] 5.2 `pnpm build:app` release 重建；真实环境观察自动调度周期（诊断复跑记录见 design.md 验收段）。

## 实现偏差

- 认证失败 60min 退避对全部 scope（含 folder）生效，而非仅限非 folder——folder 级认证错误同样意味着凭据失效，长退避更保守且更简单。
