# F2 · GPUI 文档与 CI 迁移回执

2026-12-03

## 改动文件

| 文件 | 改动 |
| --- | --- |
| `README.md` | 62 行。说明 GPUI、应用服务和 Rust workspace，提供构建、发布核验、 `--self-test` 与截图迭代入口 |
| `docs/api-reference.md`、`docs/api/overview.md`、`docs/api/events.md` | 按 Rust 源码写明 `AppHost` 生命周期、服务调用、11 个 `AppEvent` 变体及订阅落后时的恢复语义。旧 API 分域页在索引中标为历史资料 |
| `docs/implementation-reference.md`、`docs/dependencies.md`、`docs/deid.md` | 更新原生窗口、HTML 阅读器、附件、服务与依赖/覆盖率口径 |
| `docs/protocol-sandbox.md` | 改为合成账号及 `account_policies` 记录示例。更新 OAuth、同步与原生服务入口 |
| `docs/audit-remediation-2026-10-19.md`、`docs/reliability-implementation.md`、`docs/performance-disk-audit.md`、`docs/mailbox-audit-status.md` | 加注 WebView 时期历史范围，保留有日期的历史证据，现行复验链接到 GPUI 工程流程与迭代指南 |
| `docs/ui-iteration.md` | 说明隔离采集、场景矩阵、截图与 manifest、评审口径，以及旧工具的退役边界 |
| `.github/workflows/ci.yml` | 改为下列原生 CI 作业 |
| `.claude/launch.json` | 清空 Vite 服务配置。桌面开发改由 Cargo 启动 |
| `scripts/` 下列 12 个脚本 | 仅加头部历史注释 |

## CI

- `rust` 在 `windows-latest` 运行全工作区格式、严格 Clippy 和 `cargo test --workspace`。锁定依赖、关闭增量/测试符号并限制构建并发。
- `coverage` 在独立 `windows-latest` runner 保留核心、协议后端与存储的 80% 行覆盖率门禁。GPUI 与应用服务参加工作区测试，这两个 crate 的覆盖率回执待补测。
- `app-release` 在 `windows-11-arm` 选择 `stable-aarch64-pc-windows-msvc` 和镜像的 Perl，先跑发布身份测试，再调用 `verify_reliability.py release` 构建 `mailbox-gpui` 的 `mailbox-app`。核验 ARM64 PE、GUI 子系统、 `--self-test` 和产物身份。[GitHub runner 标签](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) · [Windows ARM64 镜像工具](https://github.com/actions/runner-images/blob/main/images/windows/Windows11-VS2026-Arm64-Readme.md)

## 退役脚本

- 建议在历史证据归档、主线程确认无引用后删除 `scripts/check_native_refresh.ps1`、`scripts/read_native_worker_activity.mjs`、`scripts/test_native_ai.mjs`、`scripts/test_native_audit.mjs`、`scripts/test_native_labels.mjs`、`scripts/test_native_perf.mjs`、`scripts/test_native_refresh.mjs`、`scripts/test_native_startup.mjs`、`scripts/test_native_workspace.mjs`。这些脚本依赖旧版 WebView2/CDP。
- 建议保留并在后续按需移除历史分支的工具为 `scripts/observe_native.ps1`（CDP 计数）、`scripts/native_window_probe.ps1`（WebView 进程树）与 `scripts/start_mailbox.ps1`（Tauri 重建）。其余用途分别涉及进程观察、PID 校验窗口探针及启动已有 exe。

## 校验与未处理项

- `actionlint v1.7.12` 退出 0。发布身份单测 3 项通过。 `cargo metadata --locked --no-deps` 确认 `mailbox-gpui` 提供 `mailbox-app`， `ui_loop.py` 两个子命令的帮助与文档一致。
- 60 个本次文档相对路径及锚点通过，作用域内 `git diff --check` 通过，12 个退役脚本的其余内容与 HEAD 一致。协议文档中的 12 个地址示例使用保留域名 `.test`。
- 当前 `AGENTS.md` 是符号链接（Git 模式 `120000`），指向普通文件 `CLAUDE.md`（`100644`，40 行）。保留项目在途变更和既有链接方向。
- 尚待 GitHub 托管 runner 从新检出实跑 CI。按委派范围执行了本地静态校验及发布身份单测，正式 Release 重建、UI 采集及真实账户复验留给主线程。历史分域 API 页、旧脚本删除、源码行为修复、OpenSpec、视觉规范及空间清理不在本次变更内。
