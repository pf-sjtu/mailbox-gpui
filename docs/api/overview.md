# 宿主与应用服务

## 生命周期

1. GUI 调用 `acquire_single_instance_for_gui()`。返回的守卫持有至退出。后续实例可转交通知激活请求。
2. GPUI 创建并持有 Tokio 运行时，通过 `AppHost::new(handle, callbacks)` 建立宿主。来自后台的 `HostCallbacks` 必须快速返回，窗口操作投递到 GPUI 线程。系统文件对话框可从回调取得所属窗口 HWND。
3. UI 调用 `host.subscribe()` 订阅后续事件，再由 `start_services(host, observe_only)` 初始化数据库并启动后台任务。服务启动在单进程内只执行一次，观察模式暂停 outbox、自动维护及其他写入型 worker。
4. 退出前调用 `shutdown_services()` 停止恢复监控和托管脱敏。无窗口调用者可使用 `AppHost::headless()`。

生产接线见 [GPUI 宿主](../../crates/gpui-app/src/host.rs) 与 [应用服务入口](../../crates/service/src/lib.rs)。

## 调用与结果

应用服务按域导出同步或异步函数。GPUI 在后台任务调用异步服务，然后在 GPUI 上下文应用结果。

```rust
let accounts = mailbox_service::account::account_list().await?;
```

使用函数签名声明的请求、UUID、分页游标和返回类型。结构化错误由部分入口以 `AppCommandErrorDto` 返回，其余入口可返回 `String`。调用方从对应签名确认错误类型，按已知错误码处理可恢复状态。阻塞工作交给服务侧阻塞线程池，附件入口按用途返回有界二进制结果或执行流式保存。

[DTO 入口](../../crates/service/src/dtos.rs) · [宿主类型](../../crates/service/src/platform.rs) · [事件契约](events.md)
