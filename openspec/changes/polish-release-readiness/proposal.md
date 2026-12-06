## Why

2026-09-25 以 HEAD `47f4e0d` 为基线，对照「精品可发布」目标再做一轮审计（上一轮 `audit-mailbox-reliability-and-performance` 的 A01–A11 已落地）。本轮在 Linux 云容器内完成全量编译、前端单测、Web Mock 预览截图（1400×860 桌面浅/深色、390 宽窄屏、撰写页）与代码走查，发现以下仍影响发布质量的问题，证据见 `audit.md`：

- 邮件整理存在两个会破坏服务端一致性的边界缺陷：在「已删除」里删除永远删不掉（同夹 MOVE），移动到当前所在文件夹会入队无意义 MOVE 并清掉 UID 映射。
- 前端缺少错误边界：任一面板渲染异常即整窗白屏；Toast 在 state updater 内执行副作用，StrictMode 下 `onDismiss` 双调。
- 撰写页主操作「发送」在常见 1400×860 窗口需滚动才可见；HTML 正文紧贴卡片边框；没有键盘快捷键，重度用户只能靠鼠标。
- 维护任务把 `wal_checkpoint` 的 busy 结果当成功；blob 在途登记锁中毒会 panic。
- 发布构建未配置 release profile（无 LTO/单 codegen unit/strip），前端单 chunk 577KB 且把仅 Web 预览用的 Mock 打进生产包。
- 前端依赖存在可无风险升级的补丁/次版本。

## What Changes

- **邮件整理**：删除位于 Trash 的邮件改为永久删除（本地 + 远端 Delete 意图同事务）；目标文件夹与当前文件夹相同的移动/批量移动视为成功空操作，不写 outbox。前端对「移到废纸篓」不再弹阻塞确认，仅永久删除保留确认。
- **应用壳稳健性**：新增根级与工作区级 `ErrorBoundary`（可重试、显示错误摘要、不暴露邮件内容）；修复 Toast 副作用；全局 `unhandledrejection` 兜底记录。
- **交互体验**：撰写页操作栏吸底常驻；HTML 正文沙箱增加阅读内边距；新增全局键盘快捷键（j/k 或 ↑/↓ 切换、r/a/f 回复/全部回复/转发、e 归档、# / Delete 删除、s 星标、u 未读、c 撰写、/ 搜索、? 帮助面板），输入态与锁屏时不触发。
- **存储维护**：`wal_checkpoint` 返回 busy 时如实上报并有限重试；在途登记锁中毒可恢复。只读连接补齐缓存/临时表 pragma。
- **构建与包**：release profile 启用 thin LTO、`codegen-units=1`、strip 调试符号；Mock 仅在非 Tauri 环境动态加载；设置/规则/临时邮箱面板按需加载并拆分 vendor chunk；升级前端补丁/次版本依赖，Cargo.lock 做 semver 内更新。

## Capabilities

### New Capabilities

- `build-release`: release 构建优化与前端分包、依赖升级约束。

### Modified Capabilities

沿用既有 changes 的能力路径，增加新的不重名要求：

- `mail-organization`: Trash 内删除即永久删除；同夹移动为空操作；非永久删除免确认。
- `app-shell`: 错误边界、Toast 副作用、撰写主操作可见、键盘快捷键、正文内边距。
- `storage-maintenance`: WAL checkpoint busy 语义、锁中毒恢复、只读连接 pragma。

## Impact

- Rust：`crates/app/src/message/{ops.rs,batch/executor.rs}`、`crates/app/src/maintenance.rs`、`crates/storage/src/store/{maintenance.rs,lifecycle.rs}`、`crates/storage/src/mappers/blob.rs`、根 `Cargo.toml`。
- 前端：`src/main.tsx`、`src/App.tsx`、新 `src/components/ErrorBoundary.tsx`、新 `src/App.shortcuts.ts`、`src/components/Toast.tsx`、`src/api/core.ts`、`src/App.actions.ts`、`src/App.panes.tsx`/`App.reader.tsx`、`src/mailSecurity/sandbox.ts`、样式与 i18n、`vite.config.ts`、`package.json`。
- 不新增 IPC 命令、不改 schema、不新增外部服务。快捷键为纯前端能力，复用既有命令。
- 本容器为 Linux：无法跑 Windows release 二进制、真实 keyring 与真实账户；此类验收在 tasks 中如实标注为缺口。
