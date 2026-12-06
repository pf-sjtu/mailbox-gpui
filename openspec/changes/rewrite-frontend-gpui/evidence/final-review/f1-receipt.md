# F1 代码整改回执

2026-12-03，Windows ARM64。对应 本地验收产物，未随仓库发布 的凭据隔离、采集离线、应用锁设置及数据库加密文案。

## 逐项处置

- P0 · 采集进程校验隔离资料目录后安装内存 `AppSecretStore`。应用服务、BlobStore、数据库及归档统一选择该后端。采集功能下安装前的读、写、删、独占操作都失败。Windows 采集 exe 额外链接原生凭据拒绝入口，覆盖应用和 GPUI 平台的已知 Credential Manager 入口。调用拒绝入口以 77 退出。采集脚本校验导入符号和隔离回执。
- P1 · 同一离线策略拦截收信、发送、账户验证和自动配置、OAuth、Sieve、临时邮件 HTTP、模型和脱敏探测、远图及外部浏览器。缓存读取保留，缓存未命中在网络操作前报 `UI_HARNESS_NETWORK_DISABLED`。
- P1 · 关闭应用锁先显示当前口令确认区。GPUI 将当前口令原样提交，错误口令不能关闭。已解锁且配置了口令时，单独改超时保留口令和失败次数上限。首个回归用例复现 `EMPTY_APP_LOCK_PASSPHRASE` 后修复。
- P1 · 安全页分别显示数据库实际格式、新写入策略、当前正文与附件文件加密统计，并提示使用 `scripts/storage_encryption_migrate.ps1` 离线迁移。应用锁、安全页和密钥设置的相关文案都从中英目录读取。
- 本次使用 Clang 编译采集版专用的 Windows 拒绝对象，支持 ARM64/x64 MSVC。Windows 采集构建可通过 `MAILBOX_UI_HARNESS_CLANG` 指定 Clang 路径。正式构建的常规依赖图已核对，未启用采集或测试内存凭据功能。

## 采集与试探证据

`python scripts/ui_loop.py capture --round 5 --scenarios inbox-light,settings-appearance,reader-remote-blocked` 退出 0。三场景均为 1440×900，隔离资料目录和离线拒绝均为真，内存凭据操作数分别为 3、2、3。最终 exe 为 ARM64，SHA-256 `53fe5d243fa119833da6039f30c4a04936f04920b643e04839ef4e11bd5261fd`，与 manifest 一致。PE 无 `CredRead/Write/Delete/Enumerate` A/W 导入。用同一拒绝对象链接的独立 `CredReadW` 导入探针退出 77。

- 第 5 轮 manifest（本地验收产物，未随仓库发布）
- 采集命令日志（本地验收产物，未随仓库发布）
- 最终 exe 的 PE 导入回执（本地验收产物，未随仓库发布）
- 独立凭据拒绝探针日志（本地验收产物，未随仓库发布）

## 门禁与覆盖率

| 命令 | 最终结果 |
|---|---|
| `cargo fmt --all --check` | 退出 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 退出 0。日志（本地验收产物，未随仓库发布） |
| `cargo clippy -p mailbox-gpui --all-targets --features ui-harness -- -D warnings` | 退出 0。日志（本地验收产物，未随仓库发布） |
| `cargo test -p mailbox-app -p mailbox-gpui` | 退出 0。462 通过，0 失败，19 忽略。默认测试通过开发依赖使用内存凭据。日志（本地验收产物，未随仓库发布） |
| `cargo test -p mailbox-app -p mailbox-gpui --features mailbox-gpui/ui-harness --lib capture_rejects` | 退出 0。服务派发与远图两项通过，回环监听器未收到连接。日志（本地验收产物，未随仓库发布） |
| `cargo test -p mailbox-gpui --features ui-harness --lib security_form_and_services_use_only_fixture_credentials` | 退出 0。GPUI 表单经真实应用服务完成锁与数据库策略联动。日志（本地验收产物，未随仓库发布） |
| 本地验收产物，未随仓库发布 | 插桩测试 462 通过，0 失败，19 忽略。原命令在 ARM64 MSVC 的原始 profile 合并阶段退出 1。LLVM 恢复导出退出 0。运行日志（本地验收产物，未随仓库发布） · 导出日志（本地验收产物，未随仓库发布） · 行覆盖率 JSON（本地验收产物，未随仓库发布） |

| Crate | 命中行 | 可统计行 | 行覆盖率 |
|---|---:|---:|---:|
| `mailbox-app` | 25,546 | 47,956 | 53.27% |
| `mailbox-gpui` | 2,115 | 20,048 | 10.55% |

按目标 crate 的源码路径汇总 LLVM 导出的文件行统计，两项覆盖率均低于 80%。当前 ARM64 MSVC 的 `symbol name is empty` 在最小程序复现，`rust-lld` 对照可合并。恢复只在副本上消除 profile 和 PE 名称区的对齐填充，保持覆盖计数和映射。47 份原始 profile 的名称哈希逐份校验，和 7 个测试产物副本一起导出。最小程序修复后的函数计数和完整覆盖率摘要与 `rust-lld` 对照一致。 [LLVM 原始格式](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.6/llvm/include/llvm/ProfileData/InstrProfData.inc) · [ARM64 构建对照](https://github.com/pingdotgg/ts-rust/blob/main/.github/workflows/release.yml) · profile 校验脚本（本地验收产物，未随仓库发布） · 导出脚本（本地验收产物，未随仓库发布）

测试链接日志保留上游 OpenSSL 缺 PDB 的 `LNK4099` 警告。实际网络拒绝证据来自服务端点测试与采集进程离线回执，覆盖本轮已审计的派发路径。应用锁的实际键鼠操作留待主线程原生验收。

## 执行偏差与交付边界

首轮默认 `cargo test` 的既有 BlobStore 用例会用全零账户 UUID 查询真实 Windows `DbPassphrase` 目标。临时 `USERPROFILE` 无法隔离系统凭据，查询返回值未出现在本轮测试日志。发现后停止了尚在编译的覆盖率任务，给应用测试的开发依赖启用内存凭据并重跑门禁。采集过程始终使用专用临时资料目录和内存凭据库。正式 Release 与其原生验收由主线程统一处理。

## 改动文件

按项目相对路径列出本轮改动。

```text
crates/app/Cargo.toml
crates/app/src/account/commands.rs
crates/app/src/account/credential.rs
crates/app/src/account/journal.rs
crates/app/src/account/journal_commands.rs
crates/app/src/account/oauth_cmds.rs
crates/app/src/account/prepare.rs
crates/app/src/account/proxy.rs
crates/app/src/account/remove.rs
crates/app/src/ai.rs
crates/app/src/ai/deid/commands.rs
crates/app/src/ai/deid/detect.rs
crates/app/src/ai/deid/jev_send.rs
crates/app/src/ai/deid/managed_proc.rs
crates/app/src/ai/deid/session.rs
crates/app/src/ai/importance_audit.rs
crates/app/src/ai/inbox/mod.rs
crates/app/src/ai/inbox/run.rs
crates/app/src/ai/jev/commands.rs
crates/app/src/ai/jev/rank.rs
crates/app/src/ai/jobs/exec.rs
crates/app/src/ai/triage/commands.rs
crates/app/src/dtos/system.rs
crates/app/src/lib.rs
crates/app/src/message/compose/ews.rs
crates/app/src/message/compose/scheduled.rs
crates/app/src/message/compose/smtp.rs
crates/app/src/message/compose_cmds.rs
crates/app/src/network_policy.rs
crates/app/src/outbox_worker/replay.rs
crates/app/src/protocol_probe.rs
crates/app/src/rules/sieve.rs
crates/app/src/runtime/diagnostics.rs
crates/app/src/runtime/locks.rs
crates/app/src/sync_commands/archive.rs
crates/app/src/sync_commands/attachment.rs
crates/app/src/sync_commands/attachment/keyring_tests.rs
crates/app/src/sync_commands/body.rs
crates/app/src/sync_commands/creds.rs
crates/app/src/sync_commands/jmap_sync.rs
crates/app/src/sync_commands/mod.rs
crates/app/src/sync_commands/revalidate.rs
crates/app/src/sync_commands/sync_now.rs
crates/app/src/system/app_lock.rs
crates/app/src/system/db.rs
crates/app/src/system/lock.rs
crates/app/src/system/misc_cmds.rs
crates/app/src/tempmail/commands_account.rs
crates/app/src/tempmail/commands_mail.rs
crates/app/src/tempmail/commands_send.rs
crates/app/src/tempmail/dto.rs
crates/app/src/tempmail/global_inbox.rs
crates/app/src/tempmail/helpers.rs
crates/app/src/tempmail/mod.rs
crates/app/src/tempmail/sync.rs
crates/app/src/tests/dto_b.rs
crates/app/src/tests/jev_real.rs
crates/app/src/tests/prod_b.rs
crates/app/src/tests/prod_c.rs
crates/app/src/unsubscribe/commands.rs
crates/app/src/unsubscribe/scan.rs
crates/gpui-app/build.rs
crates/gpui-app/src/catalog.json
crates/gpui-app/src/harness/deny_wincred.c
crates/gpui-app/src/harness/mod.rs
crates/gpui-app/src/harness/window.rs
crates/gpui-app/src/html_view/remote.rs
crates/gpui-app/src/html_view/safe_preview.rs
crates/gpui-app/src/main.rs
crates/gpui-app/src/views/overlays.rs
crates/gpui-app/src/views/reader_tools.rs
crates/gpui-app/src/views/remote_view.rs
crates/gpui-app/src/views/settings/security.rs
crates/gpui-app/src/views/settings/security/encryption.rs
crates/gpui-app/src/views/settings/security/tests.rs
crates/gpui-app/src/views/settings/security_keys.rs
crates/gpui-app/src/views/shell_security.rs
crates/storage/Cargo.toml
crates/storage/src/archive.rs
crates/storage/src/archive/recovery.rs
crates/storage/src/archive/recovery/tests.rs
crates/storage/src/archive/tests.rs
crates/storage/src/harness_credentials.rs
crates/storage/src/lib.rs
crates/storage/src/mappers/blob.rs
crates/storage/src/mappers/mod.rs
crates/storage/src/store/lifecycle.rs
scripts/ui_loop.py
```
