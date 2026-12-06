# deid-on-demand-lifecycle Specification

## ADDED Requirements

### Requirement: 离线策略校验与缓存全命中免拉起子进程
AI 脱敏会话初始化 SHALL 保持默认 `eager_warmup = false`，优先离线读取 `<deid_dir>/models/manifest.json` 推导 `expected_policy`；当 `message_deid` 对当前消息文本 100% 命中该策略时 SHALL 在本地直接完成占位符替换而不启动托管 `deid-server` 子进程；若存在任何未命中或离线清单缺失，SHALL 按需拉起 `deid-server` 并维持严格 fail-closed（不可达或非预期降级均阻断返回错误，禁止任何明文回退）。

#### Scenario: message_deid 全命中且离线 manifest 匹配时免启动子进程
- **WHEN** 本地存在有效 `models/manifest.json` 且目标邮件正文与摘要已完整缓存于 `message_deid`
- **THEN** `deid_session_for_ai_task` 与 `prepare_ai_text` 在不启动 `deid-server` 且不发出 HTTP 请求的情况下返回脱敏后的占位符文本

#### Scenario: 缓存未命中且脱敏服务不可达时严格 fail-closed
- **WHEN** `message_deid` 未命中或请求 `DeidSubject::Adhoc`，且脱敏服务不可达
- **THEN** 按需拉起/探测失败并直接返回阻断错误，绝不返回明文

### Requirement: 托管 Deid 子进程空闲自退与生命周期绑定
`deid-server` SHALL 在连续 15 分钟无有效检测请求后自动优雅退出；主程序托盘退出或应用锁屏时 SHALL 调用 `terminate_managed_server()` 立即终止托管子进程。

#### Scenario: 15 分钟无请求后 deid-server 自动退出
- **WHEN** `deid-server` 在空闲超时窗口内未收到 `/v1/detect` 请求
- **THEN** 服务触发优雅停机并自动退出

#### Scenario: 锁屏或托盘退出立即回收托管 deid-server
- **WHEN** 用户触发托盘退出或应用锁定
- **THEN** `terminate_managed_server()` 终止当前托管子进程并清理句柄
