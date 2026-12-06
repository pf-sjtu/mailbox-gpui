# Tasks: resident-lifecycle-and-daemon-efficiency

## 1. OpenSpec 立项与规范校验
- [x] 创建 `.openspec.yaml`、`proposal.md`、`design.md`、`tasks.md` 与 4 个 capability specs
- [x] 运行 `openspec validate resident-lifecycle-and-daemon-efficiency` 并提交规范文档

## 2. EWS 批同步与错误分级
- [x] 更新 `crates/app/src/ews_sync/sync.rs`：支持 `folder_ids` 非空过滤、单次 `find_folders` 复用与多夹变更合并事务写入
- [x] 更新 `crates/app/src/runtime/jobs_status.rs` 与 `crates/app/src/ews_sync/sync.rs`：区分账户级 `401`/`ERROR_ACCESS_DENIED`（60min 退避与 `NeedsAuth`）与单夹 `403`/`ErrorFolderNotFound`（`scope = "folder"`，不触发 `NeedsAuth`）
- [x] 更新 `crates/app/src/runtime/loops.rs` 合并 Exchange 到期夹至 `folder_ids`，并更新 `src/runtime/useNativeRuntimeSync.ts` 不覆盖正常 Inbox 徽标

## 3. 事件驱动后台循环与防抖
- [x] 更新 `crates/app/src/outbox_worker/{types.rs, mod.rs, replay.rs, scheduled.rs}`：引入 `OUTBOX_WAKE` / `SCHEDULED_WAKE`、最近到期或 10min 兜底 `tokio::select!` 睡眠，移除 30s 临时 Tokio Runtime 重建
- [x] 更新 `crates/app/src/maintenance_scan.rs` 与 `crates/app/src/maintenance.rs`：新增 `Phase::BlobScan` >= 6h 冷却与 `MAINTENANCE_WAKE` 事件驱动睡眠
- [x] 更新 `crates/app/src/runtime/loops.rs` 与 `crates/app/src/runtime/network.rs`：`PERIODIC_WAKE` 驱动与网络恢复 3s 防抖
- [x] 更新 `src/App.lock.tsx`：`auto_lock_minutes === 0` 或页面隐藏时暂停 5s 轮询，恢复可见时立即刷新

## 4. 零新依赖单实例唤醒与常驻零 WebView2
- [x] 更新 `crates/app/src/runtime/locks.rs`：`127.0.0.1:0` loopback `TcpListener` + `runtime.wakeup` 端口与随机口令校验唤醒
- [x] 更新 `crates/app/src/tray.rs` 与 `crates/app/src/system/app_lock.rs`：实现 `should_defer_initial_webview`（兼容 `--observe-runtime` 与 `--remote-debugging-port`）、5min 空闲/锁屏销毁隐藏 WebView2、托盘/唤醒按需 `WebviewWindowBuilder` 重建

## 5. Deid 按需拉起与空闲退出
- [x] 拆分重构 `crates/app/src/ai/deid.rs` 至 `crates/app/src/ai/deid/*`（每文件 <= 400 行）
- [x] 实现离线读取 `<deid_dir>/models/manifest.json` 构造 `expected_policy`、`message_deid` 100% 命中免拉起本地替换、未命中按需拉起与严格 fail-closed、`eager_warmup = false` 默认与锁屏/退出终止子进程
- [x] 更新 `crates/deid-server/src/*` 增加 15min 无请求空闲自退与测试

## 6. 验证与交付
- [x] 补齐所有真实逻辑单元测试（loopback 唤醒、EWS `folder_ids` 与 401/403 分级、outbox/maintenance 冷却唤醒、3s 防抖、deid 缓存命中免拉起+fail-closed、deid-server 空闲自退）
- [x] 核查全部修改/新增文件 `<= 400` 行并更新本 `tasks.md` 勾选
- [x] 通过 `cargo fmt --all --check`、`cargo clippy -p mailbox-app -p mailbox-deid-server --all-targets -- -D warnings`、`cargo test -p mailbox-app -p mailbox-deid-server` 与 `pnpm exec tsc --noEmit`
