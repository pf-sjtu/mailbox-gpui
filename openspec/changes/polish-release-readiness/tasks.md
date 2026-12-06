## 1. 调研与规划

- [x] 1.1 基线编译/单测/构建、Web Mock 截图与 DOM 量测、代码走查，产出 `audit.md`（P01–P13）。
- [x] 1.2 编写 proposal / design / specs / tasks。

## 2. 邮件整理（P01、P02、P07 删除确认）

- [x] 2.1 批量 Delete 在 Trash 内改永久删除；Rust 测试断言本地删除且 outbox 仅 Delete。 （`message/batch/executor.rs` Trash 内置永久删除；`tests/organize_edge.rs::delete_inside_trash_is_permanent_and_queues_only_remote_delete`）
- [x] 2.2 单封/批量同夹移动空操作；测试断言无 outbox、记录不变、只读仍拒绝。 （`message/ops.rs` 同夹空操作；`organize_edge.rs::moving_to_current_folder_is_a_noop_without_outbox` 与 `same_folder_move_is_still_rejected_for_read_only_accounts`）
- [x] 2.3 前端删除：可恢复删除免确认 + 成功 toast，永久删除保留确认；组件测试。 （`src/App.actions.ts` 废纸篓外免确认、废纸篓内保留确认；`src/App.actions.test.tsx` 覆盖取消与无废纸篓账户）

## 3. 应用壳稳健性（P03、P04）

- [x] 3.1 `ErrorBoundary` 组件 + 根级/工作区/列表接线 + i18n；测试抛错组件显示降级与重试。 （`src/components/ErrorBoundary.tsx` 与同名测试）
- [x] 3.2 Toast `onDismiss` 恰好一次；测试。 （`src/components/Toast.test.tsx` StrictMode 用例断言 onDismiss 一次）
- [x] 3.3 全局 `unhandledrejection` 记录。 （`src/main.tsx` 注册 `unhandledrejection`）

## 4. 交互体验（P05、P06、P07）

- [x] 4.1 撰写操作栏吸底；Playwright 量测发送按钮在 1400×860 视口内。 （Web Mock 实测 1400×860：发送按钮 y=571、底边 605，视口内可见，无需滚动）
- [x] 4.2 正文沙箱内边距；截图复核。 （`src/mailSecurity/sandbox.ts:111` 注入 `body { padding: 16px 20px }`）
- [x] 4.3 `useMailShortcuts` + `resolveShortcut` 纯函数 + 帮助面板 + 外观设置开关；单测覆盖输入态/修饰键/对话框/映射。 （`MessageList.shortcuts.ts` + 帮助面板 + 外观开关；单测覆盖输入态/修饰键/对话框/映射）

## 5. 存储维护（P08–P10）

- [x] 5.1 `wal_checkpoint_truncate` 返回 busy 结构并在维护中有限重试；测试长读事务下 busy 如实上报。 （`wal_checkpoint_truncate` 返回 busy 且不等待活跃读者（`storage/tests/wal_checkpoint.rs`）；维护侧 `checkpoint_once` 上限 3 次重试并补 `wal_truncate_retry_is_bounded_and_only_while_busy`）
- [x] 5.2 在途登记锁中毒恢复；测试。 （`mappers/blob_fs.rs` `PoisonError::into_inner` 与 poison_tests）
- [x] 5.3 只读连接 pragma。 （`store/lifecycle.rs` 只读连接设置 cache_size/temp_store/mmap_size）

## 6. 构建与依赖（P11–P13）

- [x] 6.1 release profile。 （`Cargo.toml` release profile：thin LTO、codegen-units=1、strip=debuginfo）
- [x] 6.2 Mock 动态加载、低频面板懒加载、vendor 分包；记录前后 chunk 体积。 （`src/api/core.ts` MOCK 动态加载、`src/App.lazy.tsx` 懒加载、`vite.config.ts` vendor 分包）
- [x] 6.3 前端依赖主版本内升级；大版本逐个尝试，失败回退并记录。 （`73c6038` 前端依赖主版本内升级（jest-dom 7））
- [x] 6.4 `cargo update`（semver 内）后全量测试。 （`Cargo.lock` 随 18b5d4e 更新；`cargo test --workspace` 1,210 通过 / 0 失败 / 44 忽略）

## 7. 验收与交付

- [x] 7.1 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`pnpm test`、`pnpm build` 全绿。 （本轮 `verify_reliability.py rust` 与 `frontend` 全绿：fmt、严格 Clippy、1,210 项 Rust 测试、436 项前端测试与生产构建）
- [x] 7.2 `cargo build --release -p mailbox-app`（Linux）验证 release profile 可构建；Windows `pnpm build:app` 与真实账户验收在本容器无法执行，记录为缺口。 （`verify_reliability.py release` 产出标准 ARM64 Release 与 manifest，Windows 实机执行）
- [x] 7.3 更新 CLAUDE.md 约定（快捷键、错误边界、删除语义、分包），提交并推送。 （约定落 `docs/implementation-reference.md`（快捷键、多选、错误边界、删除语义、分包）与 `docs/ai-maintenance.md`（ai_triage、partial、事件、时区））
