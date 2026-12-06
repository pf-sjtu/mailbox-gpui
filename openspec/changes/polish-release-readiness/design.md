## Context

动机与证据见 `proposal.md`、`audit.md`。延续上一轮合同：本地写与 outbox 意图同事务、quiet 刷新不卸载、组件只消费 token、源文件 ≤400 行、文案走 i18n。

## Goals / Non-Goals

Goals：以最小改动消除 P01–P13；每项有自动化测试或可复现的量测；不扩大 IPC 面、不迁移 schema。

Non-Goals：不做视觉重设计、不引入新 UI 框架/状态库、不实现删除撤销、不改变同步调度参数。

## Decisions

### D1 删除语义（P01）

`execute_message_batch_item` 的 Delete 分支查找 Trash 时排除 `message.folder_id` 自身：邮件已在 Trash（或账户没有 Trash）即走现有「本地删除 + 远端 Delete 意图」同事务路径。无需新 storage API。

### D2 同夹移动为空操作（P02）

`execute_message_move` 与批量 Move 在读取邮件信封后比较 `folder_id == target`，相等直接返回成功且 `queued_sync_operation_id=None`，不触碰 DB 与 outbox。账户只读校验仍先执行，避免只读账户借空操作绕过拒绝语义不一致（保持「只读一律拒绝写操作」）。

### D3 错误边界（P03）

新增类组件 `ErrorBoundary`（React 仍要求 class 实现）：`fallback` 显示 i18n 文案、`error.message` 摘要（截断 200 字，不含邮件内容）、「重试」按钮（重置 state 并 bump key）与「重新加载」按钮。根级包住 `<App/>`（I18nProvider 内侧以使用文案；Provider 自身出错时回退到中文硬编码兜底文本）。工作区（ReaderSection）与列表区各包一层，局部崩溃不影响侧栏导航。`window` 级 `unhandledrejection` 仅 `console.error`，不弹 toast（避免后台任务刷屏）。

### D4 Toast 副作用（P04）

`dismiss` 先用 `toastsRef` 找到目标、清计时器、调用 `onDismiss`，再以纯函数 updater 过滤。

### D5 撰写页布局（P05）

撰写容器改为纵向 flex：头部/字段区可滚动，操作栏 `position: sticky; bottom: 0` 并使用面板背景 token，正文 textarea 设置合理 `min-height` 以免挤压。量测验收：1400×860 下「发送」按钮底边 ≤ 视口高度。

### D6 键盘快捷键（P07）

新文件 `src/App.shortcuts.ts` 导出 `useMailShortcuts(opts)` 与纯函数 `resolveShortcut(event, context)`（便于单测）。绑定在 `window` keydown（非 capture），跳过：`event.defaultPrevented`、带 Ctrl/Meta/Alt 修饰、目标为 input/textarea/select/contentEditable、存在打开的对话框（`[role=dialog]`、`.context-menu`）、`workspaceView !== "mail"`（仅 `c`、`/`、`?` 全局可用）。映射：

| 键 | 动作 |
| --- | --- |
| `j` / `ArrowDown` | 下一封 |
| `k` / `ArrowUp` | 上一封 |
| `r` / `a` / `f` | 回复 / 全部回复 / 转发 |
| `e` | 归档 |
| `#` / `Delete` | 删除 |
| `s` | 星标切换 |
| `u` | 已读/未读切换 |
| `c` | 撰写 |
| `/` | 聚焦搜索框 |
| `?` | 快捷键帮助 |

「下一封/上一封」基于当前可见列表（搜索结果优先）计算，并调用既有 `openMessage`（保留既有标读语义）；选中项滚动到可见。帮助面板为轻量 dialog，Esc 关闭。设置→外观增加「启用键盘快捷键」开关，存 `genericPrefs`（localStorage 前端偏好，与现有 blockRemote 等同层），默认开启。

删除：邮件所在账户有 Trash 且不在 Trash 时直接执行、成功后 toast「已移到废纸篓」；否则保留 `confirm` 提示「永久删除」。

### D7 WAL checkpoint（P08）

`wal_checkpoint_truncate` 返回 `WalCheckpoint { busy, log_frames, checkpointed }`；maintenance 在 busy 时等待 200ms 重试至多 2 次，`wal_checkpoint_ok = !busy`。

### D8 锁中毒（P09）/只读 pragma（P10）

`lock().unwrap_or_else(PoisonError::into_inner)`：登记表仅为 HashMap 计数，中毒后内容仍一致。只读连接设 `cache_size=-8000`、`temp_store=MEMORY`，失败忽略（不影响正确性）。

### D9 构建（P11–P13）

- `[profile.release]`：`lto = "thin"`、`codegen-units = 1`、`strip = "debuginfo"`、`opt-level = 3`，`panic` 保持 unwind（Tauri 插件依赖 unwind 边界，改 abort 风险大）。
- `src/api/core.ts` 改为 `await import("./mock")`（仅非 Tauri 非测试分支），Mock 从主 chunk 移出。
- `SettingsPanel` / `SettingsNavigation` 不拆（导航首屏可见），`RulesPanel`、`TempMailWorkspace`、`AiCleanup` 等低频工作区用 `React.lazy` + `Suspense`；`manualChunks` 拆 `react`/`react-dom`/`@tauri-apps`。若测试依赖同步渲染则只做 Mock 与 vendor 拆分。
- 依赖：`pnpm up` 仅限当前主版本内；大版本单独尝试，全绿才保留。`cargo update` 限 semver 兼容。

## Risks

- thin LTO 增加 release 链接时间；可接受。
- 快捷键与 WebView 默认行为冲突（`/` 快速查找在 Chromium 无默认行为；`Delete` 在列表无默认），对输入态已排除。
- `React.lazy` 首次打开面板出现一帧 fallback，使用既有 skeleton 样式。
