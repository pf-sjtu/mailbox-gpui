# T2 Mailbox GPUI 测试回执

验证机器为 Windows 11 ARM64，Rust `aarch64-pc-windows-msvc`，LLVM 22.1.6。作用域为 `mailbox-gpui`。工作区的服务层测试仍由对应任务负责。

## 覆盖率

**未达到 80% 行覆盖目标。** 按原生配置当前分母计算，距离目标还差 5,735 条 LLVM 摘要计数行。

| 口径 | 命中行 / 可统计行 |
|---|---:|
| F1 口径基线复测 | 2,115 / 20,048（10.55%） |
| 默认构建与测试 | 2,677 / 20,201（13.25%） |
| 原生合约、库和集成测试，含 `ui-harness` | 11,473 / 21,509（53.34%） |
| 原生合约中属于基线文件集的源码映射 | 10,398 / 20,335（51.13%） |
| 原生合约中 `src/views/` | 7,919 / 17,050（46.45%） |
| 原生合约中 `src/html_view/` | 1,444 / 1,851（78.01%） |

| 主要文件 | 基线命中 / 总行 | 默认命中 / 总行 | 原生命中 / 总行 |
|---|---:|---:|---:|
| `src/actions.rs` | 22 / 57 | 68 / 78 | 78 / 78 |
| `src/i18n.rs` | 52 / 76 | 122 / 122 | 122 / 122 |
| `src/state/actions_bridge.rs` | 72 / 184 | 83 / 195 | 156 / 195 |
| `src/state/folder_presentation.rs` | 50 / 88 | 50 / 88 | 88 / 88 |
| `src/theme.rs` | 187 / 224 | 187 / 224 | 218 / 224 |
| `src/html_view/render.rs` | 0 / 389 | 186 / 414 | 264 / 423 |
| `src/html_view/render/text.rs` | 0 / 239 | 151 / 239 | 181 / 239 |
| `src/html_view/remote.rs` | 50 / 143 | 50 / 143 | 75 / 159 |
| `src/views/shell.rs` | 0 / 458 | 0 / 458 | 379 / 458 |
| `src/views/shell_data.rs` | 0 / 372 | 0 / 372 | 163 / 372 |
| `src/views/message_row.rs` | 0 / 398 | 0 / 398 | 376 / 406 |
| `src/views/operations.rs` | 34 / 471 | 34 / 471 | 34 / 471 |
| `src/views/reader.rs` | 0 / 236 | 0 / 236 | 191 / 248 |
| `src/views/message_list/categories.rs` | 0 / 128 | 31 / 144 | 134 / 145 |
| `src/views/compose_actions.rs` | 0 / 392 | 0 / 392 | 68 / 392 |
| `src/views/compose_options.rs` | 0 / 396 | 0 / 396 | 225 / 397 |
| `src/views/workspaces/mod.rs` | 0 / 309 | 0 / 309 | 226 / 309 |
| `src/views/settings/mod.rs` | 0 / 171 | 0 / 171 | 99 / 171 |
| `src/host.rs` | 0 / 231 | 55 / 260 | 55 / 260 |
| `src/main.rs` | 0 / 51 | 0 / 51 | 11 / 55 |

基线逐文件和未覆盖行（本地验收产物，未随仓库发布） · 默认配置逐文件和未覆盖行（本地验收产物，未随仓库发布） · 原生合约逐文件和未覆盖行（本地验收产物，未随仓库发布）

基线重新执行了 43 项旧测试。F1 中的零测试主程序使用保留的报表副本恢复映射，结果与 F1 的 2,115 / 20,048 完全一致。百分比按 LLVM `export --summary-only` 的文件行摘要合计，`uncovered` 是 LLVM `show` 输出里带零计数的物理源代码行号。两者的计数口径有差异，JSON 同时保留两种数据。报告仅聚合 `crates/gpui-app/` 下的映射。

三个报告均采用 F1 已验证的 ARM64 MSVC 名称对齐修复，只修改原始 profile 和 PE 的报表副本。默认配置中 `#[cfg]` 排除的原生合约目标会产生零函数占位数据，此类记录经过零函数检查后跳过。原生运行合并 72 份有函数的原始记录，`harness::window::run` 合计 35 次，`harness::run` 合计 70 次，分别核对全部场景及每个场景的两个进程。导出前通过同一配置的 `--no-run` 恢复了共享构建目录中缺失的主程序测试映射。

覆盖率导出脚本（本地验收产物，未随仓库发布） · 插桩执行脚本（本地验收产物，未随仓库发布） · 原生场景入口计数（本地验收产物，未随仓库发布） · F1 基线和对齐证据（本地验收产物，未随仓库发布）

## 测试与夹具

- 新增默认行为测试覆盖快捷键显示与 GPUI 动作映射、双语目录占位符与英文的汉字检查、短日期与徽标边界、快筛标志组合、分类溢出宽度、应用锁期间拒绝预览导出、正文折叠引用与可见命中数，以及原生宿主回调的消息顺序和锁屏优先级。
- 原生合约使用真实 Shell、真实 GPUI 渲染和 SQLite 合成数据。场景覆盖收件箱及宽度变化、正文查找前后回绕、折叠引用、远图阻断、列表行聚焦和打开、撰写及账户菜单、全部十个设置页和全部顶级工作区。快捷键合约先验证搜索框焦点，再通过 `EntityInputHandler` 写入并检查中文组合文本，最后验证工作区焦点下同一按键打开撰写。系统输入法的 Win32 消息链未实测。
- 夹具检查真实配置目录之外的全新目录、内存凭据操作与网络拒绝。使用 `focus: false`，锁定的 Win32 GPUI 实现对应 `SW_SHOWNOACTIVATE`。键鼠走窗口内的 GPUI `Window::dispatch_event`。在复拍同版的 `inbox-light` 上采样前台窗口 PID 385 次，夹具命中 0 次。合约成功时正常退出并输出隔离证据。单场景 30 秒后仅回收该启动器直接持有的子进程。前台采样（本地验收产物，未随仓库发布）
- `gpui-kit 0.11.0` 发布版暴露 `test-support`、`TestAppContext` 和 `VisualTestContext`。直接启用该功能在依赖解析时遇到 `gpui-fast` → `proptest 1.12` → `bit-vec 0.10` → `borsh 1.7` 所需的 `borsh-derive ~1.7.0` 当时无法解析。直接启用已经锁定的 `gpui-pre 0.3.14` 功能通过联网解析，但 `--locked` 要求更新共享锁文件。现有 `platform::headless()` 的 Windows `open_window` 明确返回 `cannot open windows while headless`。本轮交付采用现有无激活窗口夹具，最终无新依赖。
- 可测性改动限于夹具场景、状态断言和成功退出分支。最小 ARM64 测试程序确认 `std::process::exit(0)` 生成 0 字节 profile，正常返回生成 408 字节。该差异使第一次原生合约虽通过却没有得到窗口覆盖计数，最终数据从修复后重测生成。

[原生合约源码](../../../../../crates/gpui-app/tests/native_contracts.rs) · GPUI Kit 测试依赖解析日志（本地验收产物，未随仓库发布） · 底层依赖锁定失败日志（本地验收产物，未随仓库发布） · [GPUI Kit 0.11.0 发布说明](https://docs.rs/crate/gpui-kit/0.11.0)

## 未覆盖范围

原生夹具可进入各工作区并绘制真实控件。仍未命中的大块包括邮件写操作与失败恢复、账户向导/OAuth、Sieve、AI/临时邮箱在线任务与完整宿主生命周期。夹具主动拒绝外部网络并使用内存凭据，因此没有验证远图下载成功、真实发信和系统凭据路径。

| 原生运行中未覆盖最多的文件 | 未命中摘要行 |
|---|---:|
| `src/views/operations.rs` | 437 |
| `src/views/compose_actions.rs` | 324 |
| `src/views/reader_tools.rs` | 320 |
| `src/views/overlays.rs` | 307 |
| `src/views/settings/wizard.rs` | 272 |
| `src/views/workspaces/ai_cleanup.rs` | 269 |
| `src/views/workspaces/rules_sieve.rs` | 242 |
| `src/views/workspaces/tasks.rs` | 236 |
| `src/views/shell_data.rs` | 209 |
| `src/views/workspaces/rules_edit.rs` | 209 |

源代码状态中已有四处 `allow(dead_code)`，均在 `src/views/shell.rs`。`reload_after_settings_change`、`trigger_lock_from_settings` 和 `show_feedback_text` 为保留扩展钩子。`open_mail_by_id` 由夹具实际调用，应以该文件逐行报告判断。未通过删除或排除这些代码降低分母。

以基线分母估算，如果固定 `views/` 的 491 条基线命中行，即使其余文件全部命中，也最多 3,610 / 20,048（18.01%）。这个上限适用于不新增任何视图覆盖的测量。无激活原生窗口已经跑通，现有证据不足以设定整套原生测试的理论覆盖上限。

## 门禁与截图

| 门禁 | 结果 |
|---|---|
| `cargo fmt --all --check` | 较早一次退出 0。交付前复查因并行工作中的 `crates/app/tests/service_flows/exchange.rs` 退出 1。初次通过日志（本地验收产物，未随仓库发布） · 交付前日志（本地验收产物，未随仓库发布） |
| `cargo fmt -p mailbox-gpui -- --check` | 交付前复查退出 0。 |
| 默认 `cargo clippy -p mailbox-gpui --all-targets -- -D warnings` | 通过。日志（本地验收产物，未随仓库发布） |
| `cargo clippy -p mailbox-gpui --all-targets --features ui-harness -- -D warnings` | 通过。日志（本地验收产物，未随仓库发布） |
| `cargo test -p mailbox-gpui` | 51 项通过。日志（本地验收产物，未随仓库发布） |
| 带 `ui-harness` 的插桩测试 | 54 项通过，其中原生合约依次执行 35 个场景。日志（本地验收产物，未随仓库发布） |
| 带 `ui-harness` 的文档测试 | 初始 Rustdoc 在共享插桩目录缺一份 `rlib`。单独重跑成功，包内有 0 项文档测试。日志（本地验收产物，未随仓库发布） |
| `python scripts/ui_loop.py capture --round 6` | 本轮 51 个场景通过，`row-focus` 超时。同版采集程序补拍 `row-focus` 通过，最终清单共 52 张有效截图。全轮日志（本地验收产物，未随仓库发布） · 补拍日志（本地验收产物，未随仓库发布） |

第 4 轮与第 6 轮有 46 张截图逐像素一致。差异场景为 settings-accounts, settings-appearance, en-US-1024, resp-1024-settings, resp-1280-settings, resp-1920-settings。五张设置截图的差异限于时间标签。`en-US-1024` 的差异限于标题栏按钮颜色。`row-focus` 补拍与第 4 轮逐像素一致。未观察到主要场景的内容或布局回归。

测试链接仍有上游 OpenSSL 静态库缺 `ossl_static.pdb` 的 `LNK4099` 警告。两种严格 Clippy 门禁均通过。

第 6 轮截图清单（本地验收产物，未随仓库发布） · 与第 4 轮的像素比较（本地验收产物，未随仓库发布） · 差异裁图（本地验收产物，未随仓库发布）
