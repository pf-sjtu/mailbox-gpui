# T2b Mailbox GPUI 实施回执

Windows 11 ARM64，`aarch64-pc-windows-msvc`。工作范围为 GPUI、原生探针和截图脚本。正式发布由主任务负责。

## UIA 复测

| 场景 | 本进程 Button 总数 | Button 空名称 | Button 可键盘聚焦 |
| --- | ---: | ---: | ---: |
| 收件箱 | 121 → 121 | 16 → 0 | 2 → 121 |
| 普通邮件阅读器 | 122 → 122 | 16 → 0 | 3 → 122 |
| 外观设置 | 30 → 19 | 10 → 0 | 0 → 19 |

外观页的 11 个分段选项现在采用 `RadioButton` 语义。浅色、深色和跟随系统均公开可聚焦及 `SelectionItem`，三个依次执行 `Select()` 的操作都读回唯一选中的目标。DWM 标题栏深色位为 `0 → 1 → 1`，Windows 的 `AppsUseLightTheme=0`。阅读器「回复 (R)」和「查找正文 (Ctrl+F)」保留 Invoke，并改为可键盘聚焦。原生合约的 Tab 往返、方向键、Space 批选和 Enter 开信也通过。 [首轮原生缺陷](../native-acceptance/n1-receipt.md) · 收件树（本地验收产物，未随仓库发布） · 阅读树（本地验收产物，未随仓库发布） · 外观转换（本地验收产物，未随仓库发布）

按钮原语沿用可见文案或现有提示作为名称，并提供实际的 GPUI 焦点句柄。设置和 Shell 的鼠标、键盘和无障碍动作进入同一回调。一次中间版本已公开 SelectionItem，但 GPUI 的默认动作会合成应用内指针事件，受到夹具的外部输入拦截，无法切换设置。最终使用显式 AccessKit 点击动作，复测读取到了设置和 DWM 的实际变化。 [共享按钮原语](../../../../../crates/gpui-app/src/views/ui.rs) · [外观分组](../../../../../crates/gpui-app/src/views/settings/appearance.rs)

最终第 7 轮哈希 `9ac01080aa0a4bc940d0a9d939113b2cf640f6f84ef60d1b19af148c39e1f9c5` 也通过复测。该轮收件和阅读树一次通过，外观首次有两次 UIA Select 客户端超时，换新私有桌面后全部通过。四个目标 PID 均已退出，合成目录均已回收。 最终哈希三场景（本地验收产物，未随仓库发布） · 最终哈希外观重跑（本地验收产物，未随仓库发布） · 重跑隔离（本地验收产物，未随仓库发布）

## 新增原生合约

- 邮件写入涵盖混合成功和失败的批量标读、星标、归档、三类撤销，以及发件箱读回本地写回记录。
- 撰写涵盖空收件人、发送失败保留同一会话和正文、切换前保存失败、恢复账户后重试落盘、离线定时入队和发件箱读回。
- 账户向导涵盖无效邮箱、无效服务器端口，以及通过表单校验后的发现、准备被网络门禁拒绝。已输入表单保留，账户总数仍为 5。
- 规则与 AI 清理涵盖本地 Sieve 预览、远端读取受限后保留预览、缓存候选的跳过、保留和各自的撤销。

四个新场景均使用真实 Shell、合成 SQLite、内存凭据和拒绝网络的夹具。逐场景快跑退出码均为 0。 [测试与断言](../../../../../crates/gpui-app/src/views/harness_contracts.rs) · 快跑日志（本地验收产物，未随仓库发布）

## 行覆盖率

| 统计范围 | T2 | T2b |
| --- | ---: | ---: |
| `mailbox-gpui` 全包 LLVM 摘要 | 11,473 / 21,509（53.34%） | 13,329 / 22,139（60.21%） |
| 两轮共同的视图文件 | 7,919 / 17,050（46.45%） | 9,334 / 17,212（54.23%） |
| `operations.rs` | 34 / 471 | 349 / 480 |
| `compose_actions.rs` | 68 / 392 | 211 / 392 |
| `settings/wizard.rs` | 0 / 272 | 132 / 318 |
| `settings/wizard_fields.rs` | 0 / 119 | 89 / 119 |
| `workspaces/rules_sieve.rs` | 0 / 242 | 68 / 270 |
| `workspaces/rules_sieve/render.rs` | 0 / 112 | 0 / 112 |
| `workspaces/ai_cleanup.rs` | 9 / 278 | 152 / 314 |
| `workspaces/ai_cleanup/render.rs` | 0 / 119 | 94 / 119 |
| `reader_tools.rs` | 26 / 346 | 26 / 346 |
| `overlays.rs` | 29 / 336 | 112 / 336 |
| `shell_data.rs` | 163 / 372 | 199 / 372 |

同 T2，使用 LLVM `export --summary-only` 的行摘要，逐文件报告另存 `llvm-cov show` 零计数物理行。39 个场景经插桩运行，合并 82 份非空 profile。共同视图文件排除了新增的 `harness_contracts.rs`，其中已有文件内的夹具辅助方法仍在各自统计中。保持原有源码统计范围，未删除或剔除生产代码。 基线报告（本地验收产物，未随仓库发布） · 本轮逐文件报告（本地验收产物，未随仓库发布） · 增量与缺口（本地验收产物，未随仓库发布） · 场景入口计数（本地验收产物，未随仓库发布）

距离 80% 仍差 4,383 条 LLVM 计数行。以本轮分母和其余文件覆盖不变计算，剩余缺口最大的十个文件全部命中时，上限为 70.01%。按缺口从大到小至少要覆盖 24 个文件的剩余分支才可能够到目标。该口径衡量缺口跨文件的规模。现有夹具没有给出任意后续离线测试的理论上限。

主要剩余路径包括阅读器附件系统对话框、正文导出、日历邀请等 320 行，待办工作区 236 行，对话层 224 行，规则编辑 209 行，完整宿主生命周期 205 行。真实 OAuth、Sieve 远端部署、AI 模型、外发和原生凭据路径需要其他验证条件，夹具执行网络拒绝分支。联系人编辑、任务更新和本地规则编辑仍有可离线补测的路径。

Sieve 合约直接调用工作区的本地加载动作。规则页的 Sieve 显示判断接受 `imap` 和 `imap_smtp`，账户 DTO 以 `Debug` 格式返回 `ImapSmtp`，Shell 原样传给工作区。该显示条件与实际 DTO 不匹配，页面渲染分支留待修正和验证。 [显示条件](../../../../../crates/gpui-app/src/views/workspaces/rules/render.rs) · [DTO](../../../../../crates/service/src/dtos/account/responses.rs)

保留 `shell.rs` 的四处 `allow(dead_code)` 标注。`open_mail_by_id` 有夹具使用，`reload_after_settings_change` 由设置调用。其余标注仍按源码用途保留。没有为提高比例清理这些方法。

## 隔离与清理

UIA、原生测试和截图运行于 `CreateDesktopW` 创建的独立桌面，控制器未切换输入桌面。每个有效场景逐一启动和回收，记录独立目录、内存凭据和网络拒绝。采样的输入桌面在各轮前后均为 `Default`。目标进程按句柄回收，整组由 Job Object 兜底。探针只做进程内控件调用和目标窗口消息，源代码无 `SendInput`、`SetCursorPos`、`SetForegroundWindow` 或 `SwitchDesktop`。 UIA 隔离回执（本地验收产物，未随仓库发布） · 合约隔离回执（本地验收产物，未随仓库发布）

一次预检使用 PowerShell 运行 GUI 子进程，启动器未等待子进程退出，也没有收集退出码，无法证明该预检的启动是串行的。预检始终位于私有桌面，结束时由 Job Object 回收。随后改用持有进程句柄的 Python 启动器逐项等待，正式快跑与覆盖率结果采用可核对的退出记录。 预检回执（本地验收产物，未随仓库发布）

## 门禁

| 验证 | 结果 |
| --- | --- |
| `cargo fmt -p mailbox-gpui --check` | 退出 0。日志（本地验收产物，未随仓库发布） |
| 默认严格 Clippy | `--all-targets -- -D warnings` 退出 0。日志（本地验收产物，未随仓库发布） |
| `ui-harness` 严格 Clippy | `--all-targets --features ui-harness -- -D warnings` 退出 0。日志（本地验收产物，未随仓库发布） |
| `cargo test -p mailbox-gpui` | 51 项通过。日志（本地验收产物，未随仓库发布） |
| `ui-harness` 插桩 `cargo test` | 54 项通过，原生合约依次运行 39 个场景。日志（本地验收产物，未随仓库发布） |
| `ui-harness` 文档测试 | 单独运行退出 0，0 项文档测试。日志（本地验收产物，未随仓库发布） |

部分测试链接保留上游 OpenSSL 静态库 `ossl_static.pdb` 缺失的 `LNK4099` 警告。未运行正式发布构建，未执行 Git 写操作。

## 第 7 轮截图回归

最终执行 `python scripts/ui_loop.py capture --round 7`，52 个场景全部通过，截图哈希和尺寸已核对。52 个目标 PID 均确认退出，52 个场景的合成资料目录均回收。控制器采样 2,581 次，输入桌面始终保留为 `Default`，私有桌面已关闭。 [最终清单](../../../gpui-interaction-polish/evidence/round-7/manifest.json) · [最终截图隔离回执](../../../gpui-interaction-polish/evidence/round-7/desktop-isolation.json)

与第 4 轮相比，47 张逐像素一致，5 张变化仅位于设置页时间标签。与第 6 轮相比，46 张逐像素一致，5 张设置截图变化仍仅位于时间标签，英文 `en-US-1024` 的 281 个差异像素位于标题栏窗控。收件、阅读、撰写、键盘、窄窗和工作区均未发现布局回归。 第 4、7 轮（本地验收产物，未随仓库发布） · 第 6、7 轮（本地验收产物，未随仓库发布）

较早的第 7 轮尝试有六个场景在就绪前超时。最终执行中相应场景全部就绪，包括 `row-open`、`reader-find-line`、两个窄窗引用、`resp-1280` 及 `reader-more`。 较早清单（本地验收产物，未随仓库发布） · 最终采集日志（本地验收产物，未随仓库发布）
