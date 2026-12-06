# resident-window-lifecycle Specification

## ADDED Requirements

### Requirement: Loopback 单实例唤醒
首实例获取文件锁后 SHALL 在本机 `127.0.0.1:0` 上启动 loopback `TcpListener`，并将监听端口与每次启动生成的随机口令写入 `~/.config/mailbox/runtime.wakeup`；次实例遇 `RUNTIME_ALREADY_RUNNING` 互斥冲突时 SHALL 连接该端口发送 `SHOW <token>\n` 后以 0 正常退出，首实例校验口令匹配后唤醒或重建主窗口。

#### Scenario: 次实例持有效口令唤醒首实例
- **WHEN** 首实例持有 `runtime.lock` 并在 `runtime.wakeup` 写入有效端口与口令，次实例读取并发送 `SHOW <token>\n`
- **THEN** 首实例校验口令一致并触发主窗口显示或按需重建，次实例返回 `None` 退出

#### Scenario: 无效口令被首实例拒绝
- **WHEN** 连接到 loopback 监听端口的请求携带错误口令
- **THEN** 首实例忽略该请求且不触发主窗口显示

### Requirement: 常驻零 WebView2 延迟与回收
仅当以 `--tray-only` 启动、未携带 `--observe-runtime` 且 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 不含 `--remote-debugging-port` 时，应用 SHALL 允许延迟跳过创建初始主窗口 WebView2；主窗口隐藏入托盘空闲超过 5 分钟或应用锁屏时 SHALL 安全销毁隐藏的 WebView2 窗口，托盘点击或单实例唤醒时 SHALL 使用 `WebviewWindowBuilder` 按需重建。

#### Scenario: 调试模式或 observe-runtime 保留初始主窗口
- **WHEN** 启动参数含 `--observe-runtime` 或环境变量 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 含 `--remote-debugging-port`
- **THEN** `should_defer_initial_webview()` 返回 `false`，确保 9223 远程调试观测链路正常

#### Scenario: 入托盘超时或锁屏销毁隐藏主窗并按需重建
- **WHEN** 主窗口隐藏入托盘超过 5 分钟或触发应用锁屏
- **THEN** 已隐藏的 `main` WebView2 窗口被安全销毁，且下次托盘激活或单实例唤醒时按需重建 `main` 窗口

### Requirement: 锁屏前端轮询按需挂起
前端锁屏状态 Hook `src/App.lock.tsx` 在未启用自动锁定、自动锁定时长为 0 或页面不可见时 SHALL 暂停 5 秒周期轮询，并在页面恢复可见时立即刷新一次。

#### Scenario: 页面隐藏或 auto_lock_timeout_secs 为 0 时停止轮询
- **WHEN** `auto_lock_timeout_secs === 0` 或 `document.visibilityState === "hidden"`
- **THEN** 不再触发每 5 秒一次的锁状态 IPC 轮询，页面切回 `visible` 时立即刷新
