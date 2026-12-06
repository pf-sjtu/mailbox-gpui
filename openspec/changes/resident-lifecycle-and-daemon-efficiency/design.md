# Design: Resident Lifecycle and Daemon Efficiency

## Context

`mailbox-app` 为 Tauri 2 桌面客户端，后台包含多类常驻循环与本地 AI 脱敏子进程（`deid-server.exe`）。在保留既有 spine DTO 与跨模块签名兼容性、且不直接修改共享入口文件（`main.rs`、`manifest.rs`、`system/lock.rs`、`sync_commands/sync_now.rs`、`crates/core/src/config/deid.rs`）的前提下，本变更将所有生命周期与调度能力收敛在 Track 1 独占模块中，并为 `integrator` 暴露清晰、幂等的 hook 函数。

## Decisions

### 1. EWS 批同步与错误分级

- 在 `crates/app/src/ews_sync/sync.rs` 新增 `sync_exchange_account_batch(..., folder_filter, folder_ids, history_backfill)`，保留原 `sync_exchange_account` 签名作为兼容包装。
- 若 `folder_ids` 非空则仅保留命中的到期夹（同时兼容 `folder_filter`）；单次调用 `client.find_folders` 发现远端夹并复用；多夹远端项拉取完毕后通过单次 `database.write(...)` 事务合并落库。
- `sync_exchange_account_batch` 在发现文件夹或拉取单项时显式区分：
  - **账户级鉴权失败**（HTTP `401`、`Unauthorized`、`ERROR_ACCESS_DENIED`、`ErrorAccessDenied`、`invalid_grant`、`oauth_access_missing`、`authenticationfailed` 等）：立即中止批同步并返回 `Err(error)`，由 `jobs_status::classify_error` 判定为 `NeedsAuth`（60 分钟退避）。
  - **单夹级权限/缺失错误**（HTTP `403` / `Forbidden` / `ErrorFolderNotFound` 且不含 401/`ERROR_ACCESS_DENIED`）：记录 `FolderSyncReportDto.error` 并继续其余到期夹；`jobs_status::authentication_rejected` 对其返回 `false`。
- `runtime/loops.rs` 对 Exchange 到期夹亦合并为多夹批次写入 `SyncJob.folder_ids`；`useNativeRuntimeSync.ts` 在 `scope === "account"` 且 `inboxStatus == null` 时仅触发队列与账户计数刷新，不覆盖前端 Inbox 正常徽标。

### 2. 事件驱动后台循环与防抖

- **Outbox & Scheduled Send**：在 `outbox_worker/types.rs` 定义 `pub(crate) static OUTBOX_WAKE: LazyLock<Notify>` 与 `SCHEDULED_WAKE: LazyLock<Notify>` 及唤醒辅助函数。`OUTBOX_REPLAY_GATE` 改为异步 `tokio::sync::Mutex<()>`，消除 `replay.rs` 每 30 秒通过 `Builder::new_current_thread()` 重建临时 Tokio Runtime 的开销。Worker 通过探测最近到期操作/定时发送计算精确睡眠时长（上限 10 分钟），通过 `tokio::select!` 等待唤醒或到期。
- **Maintenance**：在 `maintenance_scan.rs` 增加 `Phase::BlobScan` 与 `Phase::Cooldown { until: Instant }`（扫描完成一轮后进入至少 6 小时冷却）；在 `maintenance.rs` 定义 `MAINTENANCE_WAKE: LazyLock<Notify>`，冷却期且无待处理临时清理时直接在 `tokio::select!` 睡眠，不再每分钟打开 SQLite。
- **Runtime Loops & Network**：`runtime/loops.rs` 引入 `PERIODIC_WAKE: LazyLock<Notify>`，基于下次计划时间或 60 秒上限调度；`runtime/network.rs` 对 `runtime_network_restored` 增加 3 秒防抖窗口并唤醒 `PERIODIC_WAKE`。
- **App Lock Frontend**：`src/App.lock.tsx` 在 `!enabled || auto_lock_timeout_secs <= 0 || document.visibilityState === "hidden"` 时暂停 5 秒定时器，切回可见或获得焦点时立即调用 `checkLock`。

### 3. 零新依赖单实例唤醒与常驻零 WebView2

- **Loopback 单实例唤醒**（`runtime/locks.rs`）：沿用 `runtime.lock` 文件锁。首实例获取锁后绑定 `127.0.0.1:0` `TcpListener`，生成随机 128-bit hex 口令并写入 `~/.config/mailbox/runtime.wakeup`（JSON/行格式含 `port` 与 `token`），后台线程接收短连接校验 `SHOW <token>\n` 后调用已注册的主窗唤醒回调；次实例锁冲突时读取 `runtime.wakeup` 发送 `SHOW <token>\n` 后返回 `None` 正常退出 0（口令错误则首实例忽略不显示窗口）。
- **零 WebView2 常驻**（`tray.rs` & `system/app_lock.rs`）：
  - `tray::should_defer_initial_webview()` 仅在参数含 `--tray-only`、不含 `--observe-runtime` 且环境变量 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 不含 `--remote-debugging-port` 时返回 `true`，保证 `scripts/check_native_refresh.ps1` 的 9223 远程调试兼容。
  - `tray::show_or_recreate_main_window` 在 `"main"` 窗口已销毁时使用 `WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))` 按需重建；隐藏入托盘超过 5 分钟或 `app_lock::on_app_locked()` 触发时调用 `tray::destroy_hidden_main_window()` 释放 WebView2 进程，并暴露 `tray::handle_run_event` 供 `main.rs` 阻止无窗口退出。

### 4. Deid 按需生命周期与 15 分钟空闲退出

- 将 `crates/app/src/ai/deid.rs`（原 1968 行）拆分为 `crates/app/src/ai/deid/{mod.rs, session.rs, archive.rs, managed.rs, commands.rs}`，确保每个文件 `<= 400` 行。
- 离线读取 `<deid_dir>/models/manifest.json` 构造 `expected_policy`（`rules2+<model_version>+merge1`）。`deid_session_for_ai_task` 返回懒初始化 `DeidSession`：当 `prepare_ai_text` 处理 `DeidSubject::Message` 且 `message_deid` 对本批次文本 100% 命中时直接本地占位符替换，零子进程、零 HTTP；一旦存在任何缓存未命中、`Adhoc` 文本或缺少离线清单，再触发 `ensure_deid_server` + `/v1/health` 等待（不可达或非预期降级仍严格 fail-closed 报错）。
- `spawn_deid_server_if_enabled()` 默认 `eager_warmup = false`（仅当显式环境变量 `MAILBOX_DEID_EAGER_WARMUP=1` 时启动预热）；`tray` 退出与 `app_lock::on_app_locked()` 调用 `crate::ai::deid::terminate_managed_server()`。
- `crates/deid-server` 在 `AppState` 中跟踪最近一次有效请求时间（`/v1/detect`），默认 15 分钟（900s，可在配置与测试覆写）无请求时通过 graceful shutdown 自动退出。

## Risks / Trade-offs

- **共享文件边界限制**：`main.rs`、`tauri.conf.json`、`system/lock.rs`、`sync_commands/sync_now.rs` 与存储层 enqueue 点不在本轨道可写范围，因此需要保持原有对外函数签名兼容并输出完整 `[INTEGRATION HOOK]` 清单由集成方完成最后接线；各模块自身单元测试可独立编译并充分验证核心行为。
- **WebView2 销毁与无窗保活**：未在 `main.rs` 拦截 `RunEvent::ExitRequested { code: None }` 前，销毁最后一个窗口可能导致进程退出，因此 `main.rs` 集成 hook 须同步合入。
