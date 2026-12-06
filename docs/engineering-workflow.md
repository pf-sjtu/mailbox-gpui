# Windows 开发、构建与发布

日常执行规则见 [项目 AGENTS.md](../AGENTS.md)。本页适用于 Windows ARM64 纯原生 Rust + GPUI 开发与验收。

## 工具链

- 默认使用原生 ARM64 工具链（`aarch64-pc-windows-msvc`）与 VS 2022 ARM64 MSVC / Windows SDK 10.0.26100.0（含 ARM64 `fxc.exe`），Python 使用 `python`。
- 默认启用的 SQLCipher 会编译 OpenSSL。PowerShell 会话中的 `PERL` 应指向可用的 Perl，例如本机的 `C:\msys64\clangarm64\bin\perl.exe`。Git Bash 自带 Perl 缺少所需模块时，改用上述环境。CI 使用 Strawberry Perl。
- `.env` 由 `scripts/env_*.py` 维护。修改 `.env.example` 后运行 `python scripts/env_update.py`。

## 低磁盘占用的迭代方式

1. 在同一仓库只使用一套 Cargo 输出目录。修改过程中优先运行 `cargo check -p <crate>` 和受影响模块的定向测试（服务层 `mailbox-service`、GPUI 前端 `mailbox-gpui` 彼此增量解耦）。
2. 磁盘紧张或需要跑完整测试时，在首次启动 Rust 构建前为当前会话设置下面的选项。本轮检查、测试和构建复用这组设置，减少切换参数形成的重复缓存：

   ```powershell
   $env:PERL = 'C:\msys64\clangarm64\bin\perl.exe'
   $env:CARGO_INCREMENTAL = '0'
   $env:CARGO_PROFILE_TEST_DEBUG = '0'
   ```

3. 真实资料副本、日志和临时测试目录放在系统临时目录或独立隔离目录，验收结束后及时回收，仅保留脱敏回执。
4. 发布验收通过后，可安全清理 `target/debug`、`target/release/{deps,build,.fingerprint}` 以回收数 GiB 中间缓存，同时保留 `target/release/mailbox-app.exe` 与独立脱敏运行时 `target/release/deid`。

## 完整交付门禁

改动可运行代码或构建配置后，先运行全工作区检查，再重建正式 ARM64 Release。仅文档、注释或规划变更且不影响产物时可跳过。

```powershell
python scripts/verify_reliability.py rust
python scripts/verify_reliability.py frontend
python scripts/verify_reliability.py release
```

- `rust` 依次检查 `cargo fmt --all --check`、全工作区严格 `cargo clippy --workspace --all-targets -- -D warnings` 和 `cargo test --workspace`。
- `frontend` 运行 `mailbox-gpui` 的严格 Clippy 与全部 GPUI/HTML 安全/主题/i18n/设置与工作区测试。
- `release` 构建 `mailbox-app` 与 `mailbox-agent`，随后运行 `scripts/verify_release_assets.py` 与 `scripts/collect_build_sizes.py`。两个产物均校验 ARM64 PE 机器码 `0xAA64`，应用验证 GUI 子系统 `2` 和 `--self-test`，CLI 验证控制台子系统 `3` 和 `--version`。回执记录源码指纹、产物大小和 SHA-256。

## CI 与公开 Release

[CI 工作流](../.github/workflows/ci.yml) 在 `main`、`master` 的推送及 PR 上运行。`windows-latest` 执行格式、严格 Clippy、全工作区测试及核心 crate 覆盖率，`windows-11-arm` 重建和验证原生 ARM64 产物。作业使用合成夹具和回环测试，需真实服务的测试为显式忽略项。日常 CI 通过命令及日志报告结果。

[Release 工作流](../.github/workflows/release.yml) 由 `v*` 标签推送或手动运行触发。两个 Windows 作业均需成功，`windows-11-arm` 构建 `aarch64-pc-windows-msvc`，`windows-latest` 构建 `x86_64-pc-windows-msvc`。两套 ZIP 均包含应用、Agent CLI、README 与双许可文本，并单独附 SHA-256 校验文件。实验作业在 `macos-latest` 和 `ubuntu-latest` 构建 macOS ARM64 / Linux x64，成功时提供保留可执行权限的 `.tar.gz` 及校验文件。手动运行的构建文件从 Actions 下载。标签运行还将成功产物上传至 GitHub Releases。

macOS ARM64 实验作业使用 Rust `stable`。该平台的 `gpui-pre-macos` 依赖调用了 `map_or_default`，Rust 1.97.0 会报 `E0658`（`result_option_map_or_default`）。Windows 和 Linux Release 继续固定在 Rust 1.97.0。

在同架构 Windows 上可按 [README 的源码构建命令](../README.md#从源码构建) 复现。编译完成后运行相应的产物校验，新版校验脚本默认沿用 ARM64。

```powershell
python -B scripts/verify_release_assets.py --arch arm64 --release-dir target/aarch64-pc-windows-msvc/release
python -B scripts/verify_release_assets.py --arch x64 --release-dir target/x86_64-pc-windows-msvc/release
```

## ARM64 标准 Release 与启动验证

交付 `target/release/mailbox-app.exe` 与同目录 `mailbox-agent.exe`，停用内嵌脱敏模型与推理库的便携打包。日常邮件功能使用标准 exe。启用 AI 本地脱敏时，按 [脱敏运行时部署](deid.md) 准备独立运行时（`target/release/deid`）。

普通启动和开机启动均使用原生 GUI 子系统，无命令行窗口或后台控制台。显式启用 `debug-console` feature 才保留控制台。普通启动显示标题为 `Mailbox` 的原生 GPUI 窗口；`--tray-only` 驻留系统托盘并延迟创建窗口，关闭主窗默认隐藏至托盘，托盘左键/菜单可恢复或重建窗口，菜单「退出」安全清理临时安全预览并终止托管脱敏服务。

移动后在「设置 → 同步」核对开机启动登记。修复时更新 Mailbox 自管旧路径，已有可识别的启用外部入口要显示来源并阻止重复登记。

验收依据为 `artifacts/reliability/release-manifest.json`、`release-assets.json` 与 `release-receipt.json`。核销和历史证据见 [整改台账](mailbox-audit-status.md)。

## 真实配置与隔离验收

- 收信等排障应使用真实配置、真实端点和现有系统凭据复跑。写入场景优先在隔离资料副本或受控协议端点完成。真实服务端写入、对外发信或使用外部模型处理邮件按用户授权范围执行。
- Live 示例由进程环境选定目标。[环境变量模板](../.env.example) 列出必填值。EWS 示例需要端点、登录名和已配置凭据的本地账户 UUID。Outlook 示例需要邮箱和账户 UUID。QQ 示例需要邮箱和授权码。单文件夹落库探测另需指向隔离资料副本的 `MAILBOX_LIVE_DATA_DIR`，SMTP 示例会向指定邮箱发送一封自测邮件。
- 原生诊断只启动源码和二进制哈希匹配、且已登记相应诊断入口的 release：通过 `python scripts/release_identity.py --exe target/release/mailbox-app.exe --require=--self-test` 校验身份；收信使用 `python scripts/run_native_diagnostics.py --exe target/release/mailbox-app.exe`。`--observe-runtime` 暂停 outbox 和自动清理。
- 协议沙箱使用 Stalwart Windows 原生服务、GreenMail standalone/JRE（`tools/sandbox/`）或 `MAILBOX_SANDBOX_*` 外部端点。项目协议沙箱禁用 Docker。GreenMail 往返测试在 `crates/sync/tests/greenmail_sync_roundtrip.rs`，使用 `insecure-tls-sandbox` feature。配置见 [协议沙箱](protocol-sandbox.md)。

## 清理中间文件

- 清理前确认没有该工作区的构建进程在写文件。
- 正式产物、发布清单、运行时必要资源、源码、验收回执和邮件资料要先识别并保护：保全 `target/release/mailbox-app.exe`、`target/release/deid`、`tools/deid-model/models/bert-cluener`、`tools/sandbox`、`artifacts/reliability/release-manifest.json` 及用户 `~/.config/mailbox/`。
- 完成后记录实际可用空间变化及保留产物的构建号与 SHA-256。
