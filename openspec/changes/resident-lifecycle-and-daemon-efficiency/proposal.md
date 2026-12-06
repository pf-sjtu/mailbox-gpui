# Proposal: Resident Lifecycle and Daemon Efficiency

## Why

当前桌面客户端在常驻后台、多文件夹 EWS 同步、后台任务调度与本地脱敏（Deid）服务管理上存在显著闲时资源开销：

1. 多夹 EWS 同步未消费批处理 `folder_ids`，每次同步重复触发夹发现与逐条写入，且文件夹级 `403` / `ErrorFolderNotFound` 与账户级 `401` / `ERROR_ACCESS_DENIED` 未区分，易误覆盖前端 Inbox 正常状态并触发不必要的账户级 60 分钟退避。
2. `outbox_worker`、`maintenance` 与 `runtime/loops` 采用固定短间隔轮询（30s / 1min / 5s），且 `outbox_worker` 每 30s 新建临时 Tokio Runtime、`maintenance_scan` 扫完一轮目录后立即重扫、`App.lock.tsx` 在禁用自动锁或窗口隐藏时仍每 5s 轮询。
3. 单实例互斥仅返回 `None` 直接退出，无法唤醒已有托盘实例；`--tray-only` 或长期入托盘/锁屏后主窗口 WebView2 常驻内存。
4. 本地脱敏默认开机/启动热预热拉起 `deid-server.exe`，未利用离线模型清单与 `message_deid` 全命中缓存跳过子进程启动，且 `deid-server` 缺少长闲时自动退出。

## What Changes

- **EWS 批同步与错误分级**：支持 `folder_ids` 非空过滤，复用单次 `find_folders` 发现结果并合并多夹变更落库；区分账户级鉴权失败（`401` / `ERROR_ACCESS_DENIED`，60 分钟退避与 `NeedsAuth`）与单夹 `403` / `ErrorFolderNotFound`（`scope = "folder"`，不覆盖 Inbox 正常徽标）。
- **事件驱动后台循环**：引入 `OUTBOX_WAKE`、`SCHEDULED_WAKE`、`MAINTENANCE_WAKE`、`PERIODIC_WAKE` 唤醒原语；发件箱与维护循环改为按最近到期时间或兜底上限的 `tokio::select!` 睡眠并消除 30s 临时 Runtime；`BlobScan` 完成一轮后进入至少 6 小时冷却；网络恢复全量同步增加 3 秒防抖；前端 `App.lock.tsx` 在隐藏或未启用自动锁时暂停轮询。
- **零新依赖单实例唤醒与常驻零 WebView2**：首实例绑定 `127.0.0.1:0` loopback 并将端口与每次启动随机口令写入 `~/.config/mailbox/runtime.wakeup`，次实例发送 `SHOW <token>\n` 唤醒主窗并退出 0；满足 `--tray-only` 且非 `--observe-runtime`、且 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 不含 `--remote-debugging-port` 时支持延迟创建初始主窗 WebView2；关闭入托盘空闲超 5 分钟或锁屏时销毁隐藏 WebView2 并在托盘/唤醒时按需重建。
- **Deid 按需拉起与空闲退出**：离线读取 `<deid_dir>/models/manifest.json` 构造 `expected_policy`，`message_deid` 100% 命中时免拉起子进程直接替换占位符，未命中再拉起托管 `deid-server.exe` 并保持严格 fail-closed；默认 `eager_warmup = false`；`deid-server` 新增 15 分钟无请求空闲自退；托盘退出与锁屏时终止托管子进程。

## Impact

- 涉及范围：`crates/app/src/{tray.rs, maintenance.rs, maintenance_scan.rs}`、`crates/app/src/system/app_lock.rs`、`crates/app/src/ai/deid*`、`crates/deid-server/src/*`、`crates/app/src/ews_sync/sync.rs`、`crates/app/src/runtime/{locks.rs, loops.rs, jobs_status.rs, network.rs}`、`crates/app/src/outbox_worker/*`、`src/{App.lock.tsx, runtime/useNativeRuntimeSync.ts}`。
- 跨文件接线点（`main.rs`、`manifest.rs`、`system/lock.rs`、`sync_commands/sync_now.rs`、storage enqueue 点）保持向后兼容，通过 `[INTEGRATION HOOK]` 交付集成方接入。
