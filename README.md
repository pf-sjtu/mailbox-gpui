# Mailbox

Mailbox 是一款使用 Rust 和 GPUI 编写的原生多邮箱桌面客户端。它提供统一收件箱、增量同步、全文搜索、离线缓存和发件队列，支持 IMAP、SMTP、POP3、Exchange 及其他账户类型。主窗口将账户导航、邮件列表和工作区并排显示，在窄窗口切换为单栏。后台同步期间可以继续阅读和撰写。

## 平台支持

| 平台 | 支持状态 | 下载资产 |
| --- | --- | --- |
| Windows 11 ARM64 | 正式 | `mailbox-windows-arm64.zip` |
| Windows 11 x64 | 正式 | `mailbox-windows-x64.zip` |
| macOS ARM64 | 实验 | 构建成功时提供 `mailbox-macos-arm64.tar.gz` |
| Linux x64 | 实验 | 构建成功时提供 `mailbox-linux-x64.tar.gz` |

实验平台尚未完成运行验证。系统凭据后端、原生通知、开机启动和 Windows 文件选择器仅在 Windows 上可用。Linux 构建还需要 GTK、Wayland/X11、Vulkan 和 OpenSSL 等原生依赖。

## 下载与安装

1. 从 [GitHub Releases](https://github.com/pf-sjtu/mailbox-gpui/releases) 下载与系统架构对应的 ZIP 和同名 `.sha256` 文件。
2. 用 `Get-FileHash .\mailbox-windows-arm64.zip -Algorithm SHA256` 检查 ZIP，并与校验文件中的哈希比较。x64 使用对应的文件名。
3. 将 ZIP 解压到固定目录，运行其中的 `mailbox-app.exe`。如需本机 Agent 接口，将 `mailbox-agent.exe` 保留在同一目录。
4. 在「设置 → 账户」添加账户。使用自动配置，或按服务商说明输入服务器设置并完成认证。

## 日常使用

设置、工具目录、快捷键及邮件操作见 [Mailbox 交互指南](docs/interaction-guide.md)。

发件箱分组展示待发送邮件和待同步操作，支持队列内排序、筛选、搜索和待核实处理。

- 邮件列表和搜索结果默认按接收时间倒序。列表头可切换时间正序、发件人或主题，全文搜索另可选相关度。相关度请求回退到旧索引时，界面会显示实际采用的日期排序。两类视图分别记住排序，后台刷新会更新已加载范围和后续翻页的位置。
- 搜索引号内的连续短语时，匹配范围限定在同一字段、同一收件人或同一附件名称内。旧库在后台补齐位置，缺失原文时结果页会提示覆盖缺口。
- 全文索引升级后，应用在空闲且空间充足时整理主库，归还迁移占用的磁盘空间。单封邮件的索引数据损坏时，搜索仍显示匹配邮件，并在后台修复命中字段。
- 从统一收件箱或账户文件夹浏览邮件，按需读取正文和附件。搜索框的信息图标可查看语法和示例。高级面板保留未编辑的搜索条件，`in:` 可使用界面显示的文件夹名。引号内双写引号或反斜杠可输入相应的字面字符。搜索结果的计数和分页包含当前快筛、分类和稍后提醒范围。
- 右键或按 Shift+F10 打开上下文菜单。下拉按钮可通过键盘或辅助技术打开，方向键移动，Enter 执行，Esc 返回触发按钮。禁用项显示原因。在阅读正文时可拖选文字、用 Ctrl+C 复制、用 Ctrl+A 全选正文。拖动侧栏行的边缘可以调整本地顺序，拖到文件夹中部可以移动邮件或调整受支持的文件夹层级。
- 附件可从右键菜单打开常用文档、图片及媒体，也可用系统对话框另存为。IMAP 和 Exchange 的垃圾邮件与已删除文件夹在角色确认后可清空，范围包含尚未同步的邮件。待确认的顶层候选会显示禁用原因及指定入口。仅本地清理需经用户指定，确认框显示本次覆盖的本机邮件数。
- Exchange 历史邮件如果只缓存了正文，重新打开会尝试补齐内嵌图片和附件。已缓存的原始 MIME 会按字符集重解码并补正损坏摘要。对没有原始 MIME 的乱码旧缓存，账户在线、应用解锁且策略允许时，打开邮件会尝试修复这一封。普通附件可从附件区保存，正文中显示的内嵌图片不重复列出。
- Exchange 服务器提供邮件预览时，列表同步后即可显示摘要。旧服务器拒绝该字段时，客户端会沿用原有分页和同步游标。
- 在工作区撰写、回复、转发和管理草稿。需要远端写入时，本地操作和待回放记录一起保存。只读与测试权限由 `settings.json` 中的 `account_policies` 控制。
- HTML 邮件使用原生白名单渲染，默认阻止远程图片，打开外链前确认域名。复杂排版可显式在系统浏览器查看安全版。
- 后台同步优先处理 Inbox。同账户到期的 IMAP 文件夹可复用认证会话，支持 IDLE 的账户可接收即时变化。通知使用 Windows 原生通知，并遵守文件夹偏好和免打扰。

## 配置、数据与隐私

- 邮件资料和 `settings.json` 默认在 `~/.config/mailbox/`。Windows 认证凭据保存在系统凭据管理器。正文缓存默认 2 GiB，可在「设置 → 同步」调整。
- 邮件 HTML 使用原生白名单渲染，界面无 WebView。远程图片默认禁止加载，打开外链前会显示域名确认。复杂排版可以显式导出安全预览并用系统浏览器打开。
- AI 功能需显式配置并开启，涉及外部模型的操作会按设置发送所需内容。可选本地脱敏服务的部署和失败策略见 [本地脱敏](docs/deid.md)。
- `.env.example` 提供开发沙箱和诊断示例的参数说明。普通使用通过应用设置完成。
- Google 桌面 OAuth 的客户端 ID 可在应用设置中配置。授权和刷新所需的配套 `client_secret` 由启动 Mailbox 的进程环境变量 `MAILBOX_GOOGLE_OAUTH_CLIENT_SECRET` 提供。

## 工程结构

| 路径 | 职责 |
| --- | --- |
| `crates/gpui-app` | 原生窗口、托盘、工作区、主题、输入和 HTML 邮件阅读器，产出 `mailbox-app.exe` |
| `crates/service` | 进程内应用服务、后台调度、配置与 DTO，通过 `AppHost` 协调宿主，通过 `AppEvent` 发布状态变化 |
| `crates/core` | 与 UI 解耦的领域模型、配置、提供商目录及协议抽象 |
| `crates/backends`、`crates/sync` | 邮件协议实现、增量同步、UID 对账与待回放操作 |
| `crates/storage`、`crates/keyring` | SQLite/SQLCipher、本地缓存、全文索引及系统凭据 |
| `crates/sqlite-vacuum` | VACUUM 临时文件策略（加密库禁止落盘，明文库同卷路由） |
| `crates/windows-events` | Windows 系统事件和窗口平台接入 |
| `crates/deid`、`crates/deid-server` | 脱敏逻辑与独立回环服务 |

## 从源码构建

安装稳定版 Rust、Visual Studio Build Tools（含目标架构的 MSVC 和 Windows SDK）、Perl 与 Python。Windows SDK 须包含 `fxc.exe`。默认启用 SQLCipher，构建 vendored OpenSSL 时需要 Perl。用 `Get-Command perl.exe` 检查 Perl 是否可用，或者把其绝对路径设为 `PERL`。

```powershell
# 在 ARM64 Windows 上
rustup toolchain install stable-aarch64-pc-windows-msvc
cargo +stable-aarch64-pc-windows-msvc build --locked --release --target aarch64-pc-windows-msvc -p mailbox-gpui -p mailbox-agent --bins

# 在 x64 Windows 上
rustup toolchain install stable-x86_64-pc-windows-msvc
cargo +stable-x86_64-pc-windows-msvc build --locked --release --target x86_64-pc-windows-msvc -p mailbox-gpui -p mailbox-agent --bins
```

产物位于 `target/<目标三元组>/release/`。正常启动直接打开原生窗口，`--tray-only` 延迟打开主窗口，`debug-console` feature 供开发调试。完整门禁、原生自检和工具链配置见 [Windows 工程流程](docs/engineering-workflow.md)。

## 发布与贡献

向仓库推送 `v*` 标签会触发 [Release 工作流](.github/workflows/release.yml)。Windows ARM64 和 x64 构建及自检通过后，GitHub Releases 发布对应归档、SHA-256 校验文件和成功生成的实验平台产物。手动运行工作流可在 Actions 页面下载构建产物。

欢迎通过 Issue 或 Pull Request 提交改进。请附上系统架构、复现步骤和脱敏后的示例。提交代码前运行以下命令，并遵循 [项目约定](AGENTS.md)。

```powershell
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --no-fail-fast
```

需要验证协议功能时，使用 [协议沙箱](docs/protocol-sandbox.md) 和合成邮件。

## UI 迭代

`ui-harness` feature 启用合成场景。用 `python scripts/ui_loop.py capture --round 1` 采集原生窗口，输出 PNG 和 manifest。运行前核对夹具隔离门禁与当前状态。场景、命令和评审依据见 [UI 自动迭代](docs/ui-iteration.md)。

## 参考

- [应用服务与事件契约](docs/api-reference.md)
- [实现参考](docs/implementation-reference.md)
- [视觉规范](DESIGN.md)
- [AI 与脱敏运维](docs/ai-maintenance.md)

### AI 接口与技能

在设置中启用本机 Agent 接口，使用同目录的 `mailbox-agent.exe` 查询和整理邮件、编辑草稿。发送和删除须在 Mailbox 窗口确认。设置页可将技能安装到全局目录。参见 [Agent 接口与技能](docs/agent-api.md)。

## 许可证

Mailbox 按 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双许可发布，使用者可任选其一。随附第三方代码使用其目录中的许可证。
