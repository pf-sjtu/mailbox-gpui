# 真实协议测试沙箱

本项目使用本机原生服务或独立沙箱端点执行真实协议测试。

应用设置不从 `.env` 加载；`.env` 仅用于这些开发/测试沙箱变量。正式设置、DB 与 blob 数据位于 `~/.config/mailbox/`。

## 推荐路线

1. Stalwart Windows 原生服务：适合后续 IMAP/SMTP/JMAP/ManageSieve 等完整协议 PoC。
2. GreenMail standalone：轻量，覆盖 SMTP/POP3/IMAP，适合短期收发集成测试；需要 JRE。
3. 外部或局域网沙箱账户：当本机没有 Java、没有原生邮件服务时，用 `.env` 指向现有 IMAP+SMTP 端点。

## 网易邮箱大师离线 fixture

本机已安装的网易邮箱大师可以作为离线邮件 fixture 来源，但不能替代真实 IMAP/SMTP 沙箱：

- 可导入：账号目录、文件夹、邮件信封、可解压正文，并写入 `~/.config/mailbox/mailbox.sqlite` 与 `~/.config/mailbox/blobs/`。
- 不导入：MailMaster 的加密 `IMAPServerConfig` / `SMTPServerConfig`、密码、授权码、OAuth token。
- 导入后的账号状态为 `NeedsAuth`，只用于本地列表、正文 blob、搜索索引、批量数据路径验证。
- 导入后核对 `settings.json` 的 `account_policies`。离线专用账户可设置 `skip_credentials=true` 并关闭协议测试权限。临时邮箱按 Worker 配置和账户类型接入。

只导入账号与策略：

```powershell
python scripts/mailmaster_import.py --accounts-only --apply
```

预览导入规模：

```powershell
python scripts/mailmaster_import.py --limit-per-account 200
```

实际写入默认应用目录：

```powershell
python scripts/mailmaster_import.py --limit-per-account 200 --apply
```

如需避免污染真实应用目录，可写入临时配置目录：

```powershell
python scripts/mailmaster_import.py --config-dir "tmp\mailmaster-import-config" --limit-per-account 200 --apply
```

## 环境变量

```text
MAILBOX_SANDBOX_IMAP_HOST=127.0.0.1
MAILBOX_SANDBOX_IMAP_PORT=3143
MAILBOX_SANDBOX_SMTP_HOST=127.0.0.1
MAILBOX_SANDBOX_SMTP_PORT=3025
MAILBOX_SANDBOX_USERNAME=test@example.test
MAILBOX_SANDBOX_PASSWORD=test-password
MAILBOX_SANDBOX_TIMEOUT_SECS=5
```

## 验证命令

```powershell
python scripts/sandbox_probe.py
cargo test -p mailbox-backends --test tour_protocol_sandbox -- --ignored
```

普通 `cargo test --workspace --all-targets` 不会运行该测试，避免没有真实沙箱的机器被阻塞。

## GreenMail standalone 发收往返（非 mock）

`tour_protocol_sandbox` 只读 banner。真正驱动本项目 `SmtpClient` + `AsyncImapClient` 跑通
SMTP 投递 → IMAP 拉取闭环的测试是 `crates/backends/tests/sandbox_roundtrip.rs`。

GreenMail 使用自签证书，本项目 IMAP/SMTP 默认用系统根证书校验、且只支持 `ssl`/`starttls`
（无明文模式，生产安全）。为对接自签沙箱，新增默认关闭的 cargo feature
`insecure-tls-sandbox`：仅在显式启用时让 IMAP/SMTP 的 TLS 接受无效证书与主机名，
**绝不进入 release/生产构建**。

启动 GreenMail（需 JDK/JRE，禁止 Docker）：

```powershell
# 下载 standalone jar（一次性，持久化到 tools/sandbox/，已 gitignore，不随 tmp 清理）
curl -sSL -o tools/sandbox/greenmail-standalone-2.1.8.jar `
  "https://repo1.maven.org/maven2/com/icegreen/greenmail-standalone/2.1.8/greenmail-standalone-2.1.8.jar"

# 全协议测试端口：SMTP 3025 / SMTPS 3465 / IMAP 3143 / IMAPS 3993 / POP3 3110
& "C:\Program Files\Microsoft\jdk-25.0.3.9-hotspot\bin\java.exe" `
  -Dgreenmail.setup.test.all -Dgreenmail.users=test@example.test:test-password `
  -jar tools/sandbox/greenmail-standalone-2.1.8.jar
```

运行往返测试（走 SMTPS 3465 / IMAPS 3993）：

```powershell
cargo test -p mailbox-backends --features insecure-tls-sandbox `
  --test sandbox_roundtrip -- --ignored --nocapture
```

测试流程：用 `SmtpClient` 经 SMTPS self-send 一封唯一主题邮件 → 用 `AsyncImapClient`
经 IMAPS 登录、`LIST`（断言含 INBOX）、轮询 `EXAMINE`+`FETCH` 直到命中该主题。可选
环境变量覆盖：`MAILBOX_SANDBOX_HOST`、`MAILBOX_SANDBOX_IMAPS_PORT`、
`MAILBOX_SANDBOX_SMTPS_PORT`、`MAILBOX_SANDBOX_USERNAME`、`MAILBOX_SANDBOX_PASSWORD`。

该测试已对 GreenMail v2.1.8 实测通过，并在过程中发现并修复了 `build_mime_message` 把已带
尖括号的 message-id 二次包裹成 `<<…>>` 的 RFC 5322 违规（单元测试
`message_id_header_is_not_double_bracketed` 锁定）。

### 同步层落库往返（验证「收历史邮件」根因修复）

`crates/sync/tests/greenmail_sync_roundtrip.rs` 进一步验证 `account_sync_now` 依赖的
`sync_imap_folder_incremental` 端到端：SMTPS self-send → 真实 `AsyncImapClient` 拉取 →
落进真实 `MailboxStore`（`:memory:`）→ `list_message_envelopes_by_folder` 命中主题。
sync crate 透传 `insecure-tls-sandbox` feature 接受 GreenMail 自签证书：

```powershell
cargo test -p mailbox-sync --features insecure-tls-sandbox `
  --test greenmail_sync_roundtrip -- --ignored --nocapture
```

同步层测试固定在回环地址投递。除信封落库外，也检查真实 UID 正文缓存逐出后能按原 UID 重取完整邮件，同时保留信封和全文索引。没有编入沙箱 feature 时，显式执行此测试会失败并给出启用方法。

## 凭据录入

真实账号凭据 MUST 写入 Windows Credential Manager。脚本只显示凭据是否存在，不会打印 secret。

```powershell
python scripts/credential_config.py list
python scripts/credential_config.py set-mail --account "sandbox@example.test"
python scripts/credential_config.py set --account "oauth@example.test" --kind "oauth_refresh"
python scripts/credential_config.py delete --account "sandbox@example.test" --kind "imap_password"
```

`set-mail` 会把同一授权码写入 `imap_password` 与 `smtp_password` 两个 target。target 命名遵循 OpenSpec：`mailbox/<account_id>/<credential_kind>`。

测试权限来自 `settings.json` 中的账户策略记录。例如只读测试账户可使用以下配置。

```json
{
  "account_policies": {
    "sandbox@example.test": {
      "read_only": true,
      "allow_read_tests": true,
      "allow_write_tests": false,
      "allow_self_send_tests": false
    }
  }
}
```

只读账户的凭据维护需要显式传入 `--allow-read-only-account`。仅在账户策略允许且用户授权时，才可用 `--send-self` 验证发信通道。

## Cloudflare 临时邮箱 HTTP API

`cloudflare_temp_email` 账户通过 Worker HTTP API 接入。使用沙箱自己的 API 主机与邮箱域名，以下值为保留域名示例。

应用配置优先从 `~/.config/mailbox/settings.json` 的 `temp_mail` 读取；`.env` 仅作为开发脚本的兼容/种子来源：

```text
MAILBOX_TEMP_EMAIL_BASE_URL=https://mail-api.example.test
MAILBOX_TEMP_EMAIL_DOMAIN=temp.example.test
MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES=
MAILBOX_TEMP_EMAIL_ADMIN_PASSWORD=
```

常用命令：

```powershell
python scripts/cloudflare_temp_email.py config
python scripts/cloudflare_temp_email.py settings
python scripts/cloudflare_temp_email.py new-address --prefix "test" --register-local
python scripts/cloudflare_temp_email.py mails --address "test@temp.example.test"
python scripts/cloudflare_temp_email.py mail --address "test@temp.example.test" --mail-id "<id>"
python scripts/cloudflare_temp_email.py sync-addresses
python scripts/cloudflare_temp_email.py admin-users
python scripts/cloudflare_temp_email.py admin-mails
```

`MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES` 用逗号分隔已有地址；`sync-addresses` 会把这些地址作为 `TempEmail` 账号同步到 `~/.config/mailbox/mailbox.sqlite` 和 `settings.json`。地址密码/JWT 不写入代码；创建地址时返回的 `jwt` 会立即写入 Windows Credential Manager。当前 Worker 禁用了地址密码登录，邮件列表优先使用已保存的 `temp_email_jwt`。

## 可用邮箱探测

- IMAP/SMTP 授权邮箱：从 Windows Credential Manager 读取授权码，执行只读 IMAP 登录、能力查询、文件夹列表与只读 INBOX 选择。SMTP 登录和自发自收由下方选项显式请求并受账户策略约束。
- Exchange：使用对应沙箱端点与凭据执行 EWS 探测。
- Cloudflare 临时邮箱：从 `MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES` 或本地 `TempEmail` 账号读取地址，通过 `settings.json` 中的 Worker API 配置和 keyring 中的地址 JWT 拉取邮件列表。

产品侧账户添加分两步：`account_prepare_add` 只保存非敏感 server config 到 `~/.config/mailbox/mailbox.sqlite` 并把账户置为 `NeedsAuth`；`account_validate_prepared` 接收一次性传入的用户名与密码/授权码，先执行真实 IMAP 登录和可选 SMTP 登录，成功后才把 `imap_password` / `smtp_password` 写入 keyring 并激活账户。

`account_validate_prepared` 的 SMTP 路径检查连接与认证。实际投递在沙箱中单独验收。

`compose_send` 可发送普通附件。附件 DTO 接受暂存附件标识或 base64 内容，保存发件副本时维护附件 blob、元数据与搜索索引。

`compose_save_draft` 不触发 SMTP 发送；它把撰写状态保存为本地 Drafts snapshot，附件进入 blob/metadata，普通活跃账户会写入 `append_draft` outbox 操作等待服务端 Drafts 追加。只读账户和未激活账户只保存本地草稿，不自动执行服务端写操作。

大附件当前不接云存储 provider。`LargeAttachmentPolicy` 先提供直发阈值防护：超过提示阈值可向 UI 报 warning，超过硬上限时 `compose_send` 返回 `LARGE_ATTACHMENT_TRANSFER_REQUIRED`，避免构造无法投递的大 MIME。草稿保存仍可保留正文和附件，后续接 provider 后再生成公网下载链接。

定时发送服务保存冻结快照并登记 `scheduled_sends`，由 outbox worker 认领到期任务。含发送行为的验收应使用经授权的协议沙箱。

签名在本地库维护。身份通过 `signature_id` 关联默认签名。普通草稿保存原始编辑内容，发送和冻结定时快照时按身份追加签名。

已读回执请求是 MIME 构建能力：`ComposeSendRequestDto.request_read_receipt=true` 时，SMTP raw message 会加入 `Disposition-Notification-To`，指向发信身份地址；默认 false，不额外泄露阅读行为。收到他人回执请求的响应策略当前只落 core 模型，默认 `AskEveryTime`，不得在阅读邮件时自动发送 MDN。

邮件模板是本地撰写辅助能力：`mail_templates` 存储主题、纯文本正文与可选 HTML 正文；`template_render` 使用 `{{key}}` 变量替换，无法解析的变量保留原占位并返回 `unresolved_variables`，由 UI 提示补全。

群发单显当前只实现计划展开：`compose_bulk_single_plan` 会把 To/Cc/Bcc 中的每个收件人展开为独立草稿，每个草稿只保留一个 To 并清空 Cc/Bcc；该命令不连接 SMTP、不写 Sent、不入 outbox。真实批量发送 worker 后续必须逐收件人记录成功/失败并支持失败项重试。

```powershell
python scripts/protocol_account_probe.py list
python scripts/protocol_account_probe.py probe --all-readable
python scripts/protocol_account_probe.py probe --account "sandbox@example.test" --smtp
python scripts/protocol_account_probe.py probe-exchange --account "exchange@example.test"
python scripts/protocol_account_probe.py probe-temp
```

账号级服务器覆盖变量放在 `.env`，邮箱转变量名规则为“非字母数字替换为下划线并转大写”：

```text
MAILBOX_ACCOUNT_USER_EXAMPLE_COM_IMAP_HOST=imap.example.com
MAILBOX_ACCOUNT_USER_EXAMPLE_COM_IMAP_PORT=993
MAILBOX_ACCOUNT_USER_EXAMPLE_COM_SMTP_HOST=smtp.example.com
MAILBOX_ACCOUNT_USER_EXAMPLE_COM_SMTP_PORT=465
MAILBOX_ACCOUNT_USER_EXAMPLE_COM_USERNAME=domain\user
MAILBOX_ACCOUNT_USER_EXAMPLE_COM_EXCHANGE_HOST=mail.example.com
MAILBOX_ACCOUNT_USER_EXAMPLE_COM_EXCHANGE_PORT=443
```

`scripts/env_update.py` 会根据 `.env.example` 刷新标准键，并保留账号级覆盖这类额外本地变量，避免后续更新 `.env.example` 时丢失本机服务器配置。

账号级连接可指定安全模式：

```text
MAILBOX_ACCOUNT_USER_EXAMPLE_COM_IMAP_SECURITY=ssl
MAILBOX_ACCOUNT_USER_EXAMPLE_COM_SMTP_SECURITY=starttls
```

当前支持值为 `ssl` 与 `starttls`。

探针脚本的内置服务商参数来自 Rust core 共享 catalog：`crates/core/providers/mail_providers.json`。已知域名（QQ、163/126/yeah/139、Gmail、Outlook/Hotmail、SJTU）优先由该数据文件解析；`.env` 中的账号级 host/port/security 仍可覆盖 catalog。

国内授权码型服务商使用 `auth_hint=app_password`，解析结果额外携带 `auth_secret_label` 和可选 `auth_help_url`。产品 UI 必须把输入框文案标为授权码/客户端授权密码；`account_validate_prepared` 在这类账号鉴权失败时会追加“不要填网页登录密码”的提示。

产品配置引擎的网络回退顺序为 Mozilla autoconfig、DNS SRV、Microsoft POX Autodiscover。Microsoft 路径只向 `https://autodiscover.<domain>/autodiscover/autodiscover.xml` POST 无凭据 XML 请求，并解析响应中的 IMAP/POP3 与 SMTP `Protocol` 配置；它不会提交密码或授权码。

## 原生应用服务

- GPUI 的账户接入由 `mailbox_service::account` 提供。OAuth2 的 PKCE、授权码交换与 XOAUTH2 由 core 和账户服务协作。先配置对应 provider 的 client ID，token 持久化至系统凭据库。
- IMAP 增量拉取与 UID 对账由 `crates/sync` 编排。真实会话使用 `AsyncImapClient`，批量提交信封、UID 映射及游标。自动任务与 IDLE 由 `mailbox_service::runtime` 调度，状态提交后通过 `AppEvent::SyncCompleted` 通知 GPUI。
- `message_list_unified_inbox` 按页读取本地信封。正文与标准标志按真实服务器 UID 处理。移动、复制、标志和发信遵守账户策略及协议能力，必要时通过 outbox 回放。
- `account_validate_prepared` 验证账户连接与认证。测试投递请用获得授权的沙箱或策略明确允许的自发自收入口。
- `account_proxy_get`、`account_proxy_set` 与 `account_proxy_clear` 维护代理配置。代理密码进入系统凭据库。服务端目录、撰写和待发实现见 [实现参考](implementation-reference.md)。

如果已有两个临时邮箱，先写入 `.env` 并同步：

```powershell
python scripts/env_config.py MAILBOX_TEMP_EMAIL_EXISTING_ADDRESSES "a@temp.example.test,b@temp.example.test"
python scripts/cloudflare_temp_email.py sync-addresses
```
