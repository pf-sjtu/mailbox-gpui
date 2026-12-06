# Mailbox GPUI 最终独立验收

验收于 2026-12-03，覆盖当前未提交的 Windows ARM64 工作树、正式 Release 和既有截图证据。

## 结论

**整体不可交付。P0 共 1 项，位于测试版的凭据隔离。** 自动迭代使用的采集程序仍能经正常设置界面改写正式版使用的应用锁口令，应暂停使用该采集程序，直至隔离修复。正式 Release 的原生入口、二进制身份和采集功能隔离已经核验。正式 UI 的应用锁关闭流程、数据库加密说明及新检出的 CI 流程仍需修复，空间清理也尚未执行。

本次采用静态调用链、现有截图证据复算、隔离环境中的正式 exe 参数探针和本地门禁。未启动交互式 harness、未运行真实账户的收发和外发、未读取真实资料目录或真实凭据内容、未重建 Release、未删除文件或写入 Git。Windows 凭据风险由源码证实，未对实际凭据做验证性写入。

## 门禁与正式产物

| 检查 | 本次结果 |
|---|---|
| `cargo fmt --all --check` | 通过，退出 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 通过，退出 0，14 分 12 秒 |
| `cargo test --workspace --no-fail-fast` | 四并发重试通过，退出 0。84 组共 1,260 通过、0 失败、46 忽略，含 GPUI 的 41 项。首次在 `macro_rules_attribute-proc_macro` 编译时退出 101，未运行用例，根因未独立证实。重试有 OpenSSL 缺 PDB 等 MSVC 链接警告 |
| `python -B -m unittest discover -s tests -p test_release_identity.py` | 3 通过，退出 0 |
| 正式原生产物 | 清单核验通过。当前磁盘 exe 为 55,682,560 字节（53.10 MiB），PE 机器码 `0xAA64`、GUI 子系统 `2`。隔离 `--self-test` 退出 0，有无采集用环境变量均通过 |
| 行覆盖率 ≥80% | 当前版本无覆盖率回执。本机安装了 `cargo-llvm-cov 0.8.7`，本次按指定门禁运行。既有 CI 只对 core、backends、storage 测量，未覆盖 GPUI/app |

门禁使用 ARM64 Rust 1.97.0、原生 Perl、`CARGO_INCREMENTAL=0`、`CARGO_PROFILE_TEST_DEBUG=0` 和独立进程资料路径。正式构建回执退出 0，耗时约 20 分 55 秒。发布 ID `f1b9a2c9ae3941adab7154f5c08b1c59`，exe SHA-256 `4e27b1924ab75d7ef335bc38c952312493fa26a048b16057e63f90b78094be38`，源码 SHA-256 `a242077c2f7959ae15a524a1d61f42204b29680af6b686bd43aab3dd8f0fa02d`。以本次实测和发布清单为准。 产物（本地验收产物，未随仓库发布） · 清单（本地验收产物，未随仓库发布） · 构建回执（本地验收产物，未随仓库发布） · PE 与自检回执（本地验收产物，未随仓库发布）

## 目标差距

| 用户目标或规格 | 验收结果与差距 |
|---|---|
| GPUI 重写，移除 Tauri/WebView/React | 默认 Windows 功能图为原生 GPUI，当前 Release 为 GUI 程序。旧前端源码、Vite / Playwright 配置和本地 Node 产物已移除。Cargo.lock 内仅有的历史 Tauri 字样来自非当前 Windows 构建图的通知依赖。CI、开发入口和当期使用文档仍沿用已删前端。正式版的完整收发、OAuth、草稿恢复和真实托盘链路缺同一构建的端到端回执。 |
| UI/UX、图标与 tooltip、断点适配 | C4 含 52 张截图与 4 张补拍，重新计算的文件哈希均匹配清单。覆盖 480、820、1024、1100、1280、1440、1920 七档。独立评分 77→82→89→92，C4 在采集场景内 P0/P1 均为 0；键盘/鼠标实际覆盖仅限已有断言。UIA、贴靠、拖动/缩放、系统主题跟随、480 窄屏页面滚到底和部分菜单焦点返回仍缺原生证据。 |
| UI 自动迭代由主线程组织 Sol | 采集脚本、场景断言、PNG/manifest 与独立评审形成实际闭环。评审和返工由主线程编排，脚本提供采集和总览；规范中的统一结构化 findings.json 仍未成为持续输出。锁口令 P0 违反零真实凭据的迭代约束。 |
| 标题栏与控件层级 | 实际采用 Win32/DWM 原生标题栏与主题同步，落入规格允许的回退分支。未找到明确记录回退触发条件及 Win11 交互验收。C4 已记录深色窗控观感、规则间距/展开线索、引用查找定位、英文跨年日期和 DESIGN token 差异。 |
| HTML 邮件安全、隐私和 i18n | AST、远图默认阻断、外链确认与 CSP 证据见下。中英文入口和截图已覆盖部分页面。多个设置页仍通过 `local(zh,en)` 直接在视图双语分支，偏离 catalog 单一文案来源；应用锁及数据库加密存在正式 UI 问题。 |
| 普通 / 开机启动无控制台、移动识别旧登记 | PE 与源码证实正式版使用 GUI 子系统。移动路径、外部来源防重复有隔离 RegistryFixture 的测试覆盖。未以当前 Release 执行真实登录触发或迁移开机登记，也未改动本机登记。 |
| 空间占用清理 | 退役 Web 目录已不存在；截图和构建缓存仍占空间。已盘点可释放路径和保留资产，实际删除及可用空间增量待授权。Proposal 所称缓存清理完成与当前磁盘不符。 |

依据 [Proposal](../../proposal.md) · [视觉规范](../../design-overhaul.md) · [迭代规范](../../ui-iteration-loop.md) · C4 评审（本地验收产物，未随仓库发布） · 主批清单（本地验收产物，未随仓库发布） · 补拍清单（本地验收产物，未随仓库发布） · [开机启动测试](../../../../../crates/service/src/tray/autostart/tests.rs#L216)

## 采集功能与正式版安全

| 边界 | 结论 |
|---|---|
| Cargo 编译 | 两 crate 默认启用 SQLCipher。只有显式启用 `mailbox-gpui/ui-harness` 才转启 `mailbox-app/ui-harness`。默认 Cargo 功能图无该功能。场景模块、夹具、进程内离线标志及两个业务分支均受 `cfg(feature = "ui-harness")` 控制。正式构建回执未启用任何额外 feature。 |
| 现有正式 exe | `--ui-scenario inbox-light`、仅 `--ui-size`、夹具参数叠加环境变量、夹具参数叠加 `--self-test` 全部退出 2，无输出，不创建隔离资料路径。仅走 `--self-test` 时，有无采集环境变量均退出 0，无残留文件。对实际 exe 扫描 ASCII/UTF-16LE，未见 `MAILBOX_UI_PROFILE_TOKEN`、`UI_HARNESS_BODY_NOT_CACHED`、`UI_PROFILE_CLEANUP` 或 `UI_PID `。字符串扫描作为辅助，编译条件和运行探针提供主要证据。 |
| 夹具解析与文件范围 | 测试版场景使用固定 ID，尺寸为两个非零 u16；UUID、已规范化的临时根目录名、marker 内容、目录仅含 marker、资料目录精确匹配后才种本地数据。夹具为 Rust 常量和生成的虚构账户/邮件，5 个账户各 12 封，非任意外部文件导入。marker 证明目录形状，无法隔离同一 Windows 账号下的系统能力。 |
| 正文命中与缓存未命中 | 正式版无采集分支。测试版未命中在前台许可和协议拉取前返回 `UI_HARNESS_BODY_NOT_CACHED`。已经进入的 `BlobStore::open_app_blobs` 默认接原生凭据库，即使测试配置关闭加密，也会查询固定的 `DbPassphrase`。截图里常规正文读取可走这条调用链。 |
| 测试版应用锁凭据 P0 | 采集启动仍使用同一个可交互 Shell；只有 `app_lock_status` 跳过凭据，`app_lock_set` 仍使用原生存储。启用分支直接写入全零账户 UUID 的 `AppLock`，与正式版同一个 Windows 目标，有覆盖原有口令的风险。数据库设置也读取共用固定口令，缺失时有权限创建。截图库只核对资料目录元数据，既有清单无法证明系统凭据未读写。建议在采集宿主统一注入内存 SecretStore，并对任何真实凭据调用建立拒绝断言。 |
| 测试版网络 | 夹具配置关闭自动同步与通知，远图默认阻断，正文缺缓存时直接失败；已检查的采集动作未要求网络。手动远图、验证账户、发送或设置探测等共享操作没有全局离线限权。禁止访问真实资源的保证仍缺统一隔离和可复验断言。 |
| 正式 HTML 安全 | 纯原生 HTML5 解析与结构渲染，默认不拉远图，普通阅读器通过确认再打开外链。复杂邮件可显式导出，使用独占随机文件名、严格 CSP、锁屏与退出清理。自检验证 CSP、远图剔除和回收；已在浏览器打开的页面及异常终止后的临时文件生命周期需单独实测。 |

依据 [功能定义](../../../../../crates/gpui-app/Cargo.toml) · [进程入口](../../../../../crates/gpui-app/src/main.rs#L15) · [夹具校验](../../../../../crates/gpui-app/src/harness/mod.rs#L207) · [夹具窗口](../../../../../crates/gpui-app/src/harness/window.rs#L97) · [正文缓存](../../../../../crates/service/src/sync_commands/body.rs#L41) · [blob 凭据](../../../../../crates/storage/src/mappers/blob.rs#L159) · [锁状态及设置](../../../../../crates/service/src/system/lock.rs#L10) · [应用锁共用凭据](../../../../../crates/service/src/system/app_lock.rs#L65) · [数据库凭据](../../../../../crates/service/src/system/database.rs#L59) · [远图操作](../../../../../crates/gpui-app/src/views/remote_view.rs#L167) · [安全预览](../../../../../crates/gpui-app/src/html_view/safe_preview.rs#L15)

## 空间盘点

以下为门禁结束后的实测。目录大小为常规文件长度，跳过 reparse point，候选合计按 NTFS 文件标识去除硬链接重复以及保留资产的硬链接。实际磁盘释放另受文件分配、压缩和其他链接影响。

| 路径 | 门禁后大小 | 处置 |
|---|---:|---|
| 本地验收产物，未随仓库发布（除 `target/`） | 45.35 MiB | 保留 C4、补拍、各轮评分及必要 manifest/回执直到归档。归档后其余临时输出可删 |
| 本地验收产物，未随仓库发布 | 6,609.57 MiB | 可删，独立测试构建。重建前应先修隔离 |
| `target/debug/` | 10,078.92 MiB | 门禁完成并确认无构建写入后可删 |
| `target/release/deps/` | 2,309.28 MiB | 可删。正式 exe 与 PDB 的根目录路径保留，目录内约 67.79 MiB 的对应硬链接不会释放底层空间 |
| `target/release/build/` | 372.19 MiB | 可删，重建成本以 OpenSSL 等上游依赖为主 |
| `target/release/.fingerprint/` | 1.32 MiB | 可删 |
| `target/release/{examples,incremental}/`、`target/tmp/` | 空 | 可留空或移除 |
| `node_modules/`、`src/`、`dist/`、`dist-audit/`、`public/`、`crates/app/{gen,capabilities}/` | 均不存在 | 无空间可释放 |
| `target/release/mailbox-app.exe`、`mailbox_app.pdb` | 53.10 MiB、14.68 MiB | 保留正式 exe 与发布回溯符号 |
| `target/release/deid/` | 1,581.20 MiB | 保留独立脱敏运行时 |
| `tools/deid-model/models/bert-cluener/` | 1,551.22 MiB | 保留部署用模型 |
| `tools/sandbox/` | 10.06 MiB | 保留协议沙箱 |
| `artifacts/reliability/` | 12.91 MiB | 保留发布清单、构建/资产回执、体积数据与审计证据；历史 Web 证据可标记 |
| `artifacts/ui-audit/` | 0.49 MiB | 既有历史 UI 证据，未列入清理候选 |
| 本地验收产物，未随仓库发布 内本轮隔离测试目录 | 1,911 字节 | 仅测试目录可回收，保留本报告 |
| 用户资料、Windows 凭据、仓库和源文件 | 未计量 | 保留 |

门禁后，可重建缓存的去重文件长度合计 19,079,766,955 字节（17.769 GiB），另有 45.35 MiB 截图、日志和清单等待留档。实际未释放磁盘空间。 [工程清单](../../../../../docs/engineering-workflow.md#L56)

## 文档与遗留工具

| 路径 | 状态 |
|---|---|
| `README.md` | 行 3、23–82、86–98 仍描述 Tauri/React、IPC 与旧目录；157–186 仍把 Evergreen WebView2、pnpm、CDP 当正式前提或命令；267 起仍列旧 Tauri 账号命令。 |
| `AGENTS.md` / `CLAUDE.md` | Git 中前者为 120000 符号链接，工作区实际指向后者。正文已经是 GPUI 规范，WebView 字样用于禁用。若全局规范以 AGENTS.md 为正文、允许 CLAUDE.md 为兼容链接，当前主从方向相反。两者均已在 HEAD 跟踪，本次为更新原有 CLAUDE.md，未发现新增同名文件。 |
| `docs/api-reference.md`、`docs/api/{overview,events}.md` | 主 API 标题、`generate_handler!`、`invoke`、`emit` 仍介绍已退役的 IPC，应改为 AppHost、应用服务与事件。 |
| `docs/implementation-reference.md` 36、59、68–80 | 仍描述二进制 IPC、WebView2、`src/components`、React 分包、Vite mock 与 iframe。 |
| `docs/dependencies.md` 9、44，`docs/deid.md` 142，`docs/protocol-sandbox.md` 233–259 | Tauri 依赖与覆盖率范围、脱敏和 OAuth/协议调用描述过期。协议沙箱文档中旧账户地址硬编码示例也与当前策略规则冲突，应移除实际地址并改用策略记录。 |
| `docs/{audit-remediation-2026-10-19,reliability-implementation,performance-disk-audit,mailbox-audit-status}.md` | Tauri/Playwright、`pnpm build:app`、React 及 CDP 内容中，有明确日期的回执可保留；仍作为本轮操作指引或未完门禁的部分应改为 GPUI 实际入口。 |
| `openspec/changes/rewrite-frontend-gpui/proposal.md` 30–41、`DESIGN.md` 43 | 旧 Release 哈希 `0c8924eb…62eb`、体积 53,258,240 字节、1,250 项通过和已完成清理需更新；深色主按钮配色应按最终产品 token 同步。 |
| `.github/workflows/ci.yml`、`.claude/launch.json`、`scripts/check_native_refresh.ps1` 与旧 `test_native_*.mjs` | CI 的 frontend、app-release 任务与启动入口保留 pnpm/Vite；CDP 脚本仍依赖 WebView2 和旧 Tauri invoke。应按原生入口更新或标记为历史。Windows Release 资产门禁固定检查 ARM64，CI 未明确提供 ARM64 runner/构建目标。 |

## 风险 Top 10

1. **P0 · 采集版可改写正式版应用锁口令。** 同 Windows 用户下共用固定凭据项，默认 Release 自身的采集路径已隔离。切断采集版系统凭据读写后再启用自动迭代。 [凭据写入](../../../../../crates/service/src/system/app_lock.rs#L95)
2. **P1 · CI 不能从新检出正常完成。** 两个任务在现已删除 pnpm 清单或脚本处失败。改为原生 GPUI 门禁和可执行的 ARM64 发布验收。 CI（历史路径，当前快照未收录）
3. **P1 · 正式 GPUI 无法关闭应用锁。** `save_lock(false)` 固定生成 `None`，后端要求当前口令。已配置口令后空值保存超时设置同样会被后端拒绝。旧 Web UI 会传入 disable 口令。补交互与服务联动回归。 [GPUI 设置](../../../../../crates/gpui-app/src/views/settings/security.rs#L153) · [服务校验](../../../../../crates/service/src/system/app_lock.rs#L124)
4. **P1 · 数据库加密 UI 宣称现存库会迁移。** 服务只修改新写入策略，现有明文库需独立迁移。界面应展示实际格式、明确新写入策略，接通或指向已验证的离线迁移。 [界面](../../../../../crates/gpui-app/src/views/settings/security.rs#L72) · [实际语义](../../../../../crates/service/src/system/database.rs#L59)
5. **P1 · 采集版零网络没有统一保证。** 按钮仍可调用真实服务；应在宿主或服务入口统一拒绝真实派发，测试验证网络零请求。 [远图派发](../../../../../crates/gpui-app/src/views/remote_view.rs#L167)
6. **P1 · ≥80% 门禁缺 GPUI/app 的实际回执。** 通过数量和截图评分无法代替覆盖率。用完整工具链回执补测受影响 crate 和关键交互。 现有门禁（历史路径，当前快照未收录）
7. **P1 · 当前正式版缺关键原生路径验收。** 开机入口/托盘恢复、真实 OAuth/收信、草稿与安全本地交互需用匹配源码的 Release 和隔离配置复核。 [正式宿主](../../../../../crates/gpui-app/src/host.rs#L68)
8. **P2 · UIA、贴靠、窄屏滚动终点、键盘遍历仍有盲区。** 控件有 ARIA 名和 tooltip，已有截图和交互只覆盖矩阵内的动作，应补原生交互证据。 C4 证据范围（本地验收产物，未随仓库发布）
9. **P2 · `gpui-kit = "=0.11.0"` 和上游原生平台栈窄锁定。** 当前锁定有助于复现。更新时应通过 ARM64、DWM、输入法、UIA 与现有截图场景回归。 版本定义（历史路径，当前快照未收录）
10. **P2 · Release OpenSSL PDB 缺失。** 构建日志含 912 条 `LNK4099` 明细，Rust 汇总为 1 个 linker warning。构建、自检、哈希均通过；影响为对应 OpenSSL 静态对象的调试符号缺失。补齐上游构建符号或记录可复现的符号发布策略。 链接日志（本地验收产物，未随仓库发布）

工作区精确锁定 `gpui-kit = "=0.11.0"`，相关 GPUI 组件版本由 Cargo.lock 固定。升级时应以本机 ARM64、IME、DWM 和 UIA 交互回执作基准。 工作区依赖（历史路径，当前快照未收录）

## 需要用户决定

- 确认清理范围与截图留档。最小保留集包括 C4 主批、补拍、manifest、各轮评分及已有发布资产业务证据。可先清理独立 harness target 和 Cargo 中间缓存。
- 确认是否接受原生 DWM 标题栏作为定稿，以及是否把 UIA、贴靠和完整键盘验收纳入首版阻断。采集隔离、锁关闭、加密说明和 CI 属于已经查明的缺口。
- 正式版涉及真实服务端写入、外发或第三方模型的端到端验收需单独授权；可优先用已有隔离沙箱。无需变更真实资料或开机登记就能完成若干关键检查。
