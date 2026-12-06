# 发布前打磨审计

as_of: 2026-09-25；基线 HEAD：`47f4e0d`；工作区干净。

方法：Linux 容器内 `cargo build --workspace --all-targets`、`pnpm test`（23 文件 / 185 项通过）、`pnpm build`；`pnpm preview` + Playwright（Chromium 1194）对 Web Mock 截图 1400×860 浅/深色、390×800 窄屏、撰写页，并用 DOM 几何量测主按钮位置；代码走查整理、维护、应用壳与构建配置。未访问真实邮箱、未读取凭据。

| ID | 优先级 | 问题 | 证据 | capability |
| --- | --- | --- | --- | --- |
| P01 | P1 | Trash 内删除仍「移动到 Trash」，永远删不掉且入队同夹 MOVE | `crates/app/src/message/batch/executor.rs:230-255` 仅按账户找 Trash，不比对当前文件夹 | mail-organization |
| P02 | P1 | 移动到当前文件夹无空操作保护，入队 MOVE；IMAP 移动成功后清旧 UID 映射，可能丢映射 | `message/ops.rs:25-55`、`batch/executor.rs` Move 分支 | mail-organization |
| P03 | P1 | 无 React 错误边界，任一组件抛错整窗白屏 | `src/main.tsx` 直接渲染 `<App/>`，全仓无 `componentDidCatch` | app-shell |
| P04 | P2 | Toast `dismiss` 在 `setToasts` updater 内调 `onDismiss`，StrictMode 双调 | `src/components/Toast.tsx:11-23` | app-shell |
| P05 | P2 | 撰写页「发送」在 1400×860 位于 y=882，需滚动才可见 | Playwright 量测：`.reader` scrollHeight 932 / clientHeight 860 | app-shell |
| P06 | P3 | HTML 正文沙箱 body 无内边距，文字贴边 | `src/mailSecurity/sandbox.ts` `html, body { margin: 0 }`；截图 | app-shell |
| P07 | P2 | 无全局键盘快捷键；删除到废纸篓也弹阻塞 `window.confirm` | `grep keydown` 仅 Toast/锁屏/清理页/撰写；`App.actions.ts:61` | app-shell / mail-organization |
| P08 | P2 | `wal_checkpoint(TRUNCATE)` busy=1 被当成功 | `store/maintenance.rs:137-146` 丢弃结果；`app/src/maintenance.rs` `is_ok()` | storage-maintenance |
| P09 | P3 | blob 在途登记锁中毒即 panic | `storage/src/mappers/blob.rs:351` `.expect` | storage-maintenance |
| P10 | P3 | 只读连接未设 cache/temp_store，与写连接不一致 | `store/lifecycle.rs:4-14` | storage-maintenance |
| P11 | P2 | 无 release profile（LTO/codegen-units/strip） | 根 `Cargo.toml` | build-release |
| P12 | P2 | 生产 JS 单 chunk 577KB（gzip 172KB），包含 Web Mock | `pnpm build` 输出；`src/api/core.ts` 静态 import `./mock` | build-release |
| P13 | P3 | 前端依赖落后补丁/次版本（react 19.3、@tauri-apps/api 2.11.1 等） | `pnpm outdated` | build-release |

## 不纳入本轮

- TypeScript 7（原生编译器）、Vite 8 / Vitest 5 / plugin-react 6 大版本：先尝试，失败或需大范围改动则回退并记录，不强推。
- 删除撤销（undo）：IMAP 移动后源 UID 映射被清除，撤销需等待目标夹同步重建 UID，语义复杂；本轮只去掉可恢复删除的阻塞确认。
- 真实账户、Windows release 与 keyring 验收：容器不具备条件，保留为缺口。
