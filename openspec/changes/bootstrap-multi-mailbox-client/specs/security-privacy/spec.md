## ADDED Requirements

### Requirement: 凭据安全存储与 keyring 条目生命周期
系统 SHALL 将账户密码、IMAP/SMTP/POP3 授权码、OAuth2 access/refresh token、LLM API key 等敏感凭据经 Windows Credential Manager（通过 `keyring` crate）保存，禁止以明文写入 SQLite、配置文件、日志或崩溃转储。keyring 条目命名 MUST 采用稳定且可枚举的规约：service 固定为 `mailbox`，target 形如 `mailbox/<account_id>/<credential_kind>`（`credential_kind` 取值 `imap_password`/`smtp_password`/`oauth_refresh`/`oauth_access`/`db_passphrase`/`app_lock`/`llm_api_key`）。条目随账户/功能的创建、改密、删除完成对应的写入、覆盖、清除。【P0】

当前阶段 SHALL 通过 core `CredentialTarget` / `CredentialKind` / `SecretStore` 与 `NativeCredentialStore` 使用 Windows Credential Manager，Tauri `account_remove` 在删除 SQLite 元数据和 blob 前枚举并清除账户关联凭据。账户级清理覆盖 `imap_password` / `smtp_password` / `oauth_refresh` / `oauth_access` / `db_passphrase` / `app_lock` / `llm_api_key` / `temp_email_jwt` / `proxy_password`，测试通过注入 `SecretStore` 校验删除后不可读取，避免触碰真实系统凭据。

#### Scenario: 凭据不落明文
- **WHEN** 用户保存一个账户的密码、授权码或 OAuth token
- **THEN** 凭据按规约命名写入 Windows Credential Manager
- **AND** 本地数据库、配置文件与日志中不含任何明文凭据，仅保存条目引用键（target 字符串）

#### Scenario: 删除账户清除全部关联条目
- **WHEN** 用户删除某账户
- **THEN** 系统枚举并删除该 `account_id` 名下所有 keyring 条目（imap/smtp/oauth 等）
- **AND** 删除后再次读取这些条目返回不存在

#### Scenario: 改密时覆盖旧条目
- **WHEN** 用户更新某账户的密码或 token
- **THEN** 系统以同一 target 覆盖写入新值，不留下旧值副本

#### Scenario: keyring 不可用降级
- **WHEN** Credential Manager 调用失败（系统服务异常/权限不足/条目损坏）
- **THEN** 系统向用户报告凭据存取失败与具体原因，禁止回退为明文落库
- **AND** 受影响账户标记为需重新鉴权，不静默丢弃凭据

#### Scenario: 孤儿条目清理
- **WHEN** 检测到 keyring 中存在 `mailbox/*` 条目但对应 `account_id` 已不存在于数据库
- **THEN** 系统在维护流程中清除该孤儿条目并记录审计日志（不含凭据值）

### Requirement: 本地库 SQLCipher 加解密
系统 SHALL 提供本地邮件数据库的可选加密（SQLCipher）。开启后本地缓存的邮件元数据、正文 blob 与 FTS5 索引在静态时加密；数据库主口令派生的密钥 MUST 经 KDF（PBKDF2/Argon2，迭代次数不低于库默认）处理，明文口令不驻留磁盘。【P1】

当前阶段 SHALL 提供 storage `open_encrypted` / `rekey_database` / `sqlcipher_available`，以及 Tauri `database_encryption_status` / `database_encryption_set`。开关状态写入 `~/.config/mailbox/settings.json`，主口令写入 keyring 的 app-level `db_passphrase` target（当前以 nil UUID 表示应用级凭据），不进入配置或 SQLite。默认构建未启用 SQLCipher 时，启用请求 MUST 返回 `SQLCIPHER_UNAVAILABLE`，且不得写入口令或开启配置；启用 `mailbox-storage/sqlcipher` 构建后可复用同一命令保存主口令并开启配置。

#### Scenario: 启用本地库加密
- **WHEN** 用户启用本地加密并设置数据库主口令
- **THEN** 系统以 SQLCipher 对数据库执行加密迁移（`PRAGMA rekey` 或导出重建）
- **AND** 无正确口令时打开数据库返回错误，磁盘文件头不含可识别的明文 SQLite 标识

#### Scenario: 解锁已加密库
- **WHEN** 应用启动且数据库已加密
- **THEN** 系统提示输入主口令，校验通过（`PRAGMA key` 后可读 schema）方继续加载
- **AND** 口令错误时不解密、不写入，给出可重试提示

#### Scenario: 加密迁移中断回滚
- **WHEN** 启用加密的迁移过程中发生崩溃或断电
- **THEN** 重启后系统检测到迁移未完成并回滚到迁移前状态（保留原库或临时库二选一完整可用）
- **AND** 不产生半加密、无法打开的损坏库

#### Scenario: 大库加密性能约束
- **WHEN** 对十万级以上邮件的本地库执行加密迁移
- **THEN** 迁移以可中断的后台任务执行并展示进度，不冻结主界面

### Requirement: 数据库主口令更改流程
系统 SHALL 支持更改数据库主口令（改密），流程 MUST 原子化：校验旧口令成功后以新口令重加密，失败时保持旧口令有效。【P1】

#### Scenario: 成功改密
- **WHEN** 用户提供正确旧口令与合规新口令并确认
- **THEN** 系统执行 `PRAGMA rekey` 重加密
- **AND** 改密完成后旧口令失效、新口令可解锁，对应 keyring `db_passphrase` 条目同步更新

#### Scenario: 旧口令错误拒绝改密
- **WHEN** 用户提供的旧口令校验失败
- **THEN** 系统拒绝改密并保持原口令不变，不触碰数据库密钥

#### Scenario: 新口令不合规
- **WHEN** 新口令为空或不满足最小强度（长度低于配置下限）
- **THEN** 系统拒绝并提示口令强度要求，不执行重加密

### Requirement: 应用独立口令与自动锁定
系统 SHALL 支持为应用设置独立口令/锁定，启动或唤醒时需验证方可访问邮件。系统 SHALL 支持自动锁定超时（空闲达到 `MAILBOX_AUTOLOCK_TIMEOUT_SECS` 后自动锁定），并对连续失败尝试设置上限与退避。独立口令与数据库主口令为彼此独立的两套凭据。【P1】

当前阶段 SHALL 提供 `AppConfig.app_lock`、Tauri `app_lock_status` / `app_lock_set` / `app_lock_unlock` / `app_lock_lock` / `app_lock_record_activity`，以及进程内 `AppLockRuntimeState`。独立口令写入 keyring 的 app-level `app_lock` target（当前以 nil UUID 表示应用级凭据），配置文件仅保存启用状态、自动锁定秒数与失败上限。后端负责锁定状态、解锁校验、失败计数与空闲自动锁定判定；具体遮罩 UI、启动/唤醒时机和后台同步可见性由 app-shell 接线。

#### Scenario: 锁定后需口令
- **WHEN** 应用处于锁定状态且用户尝试访问邮件
- **THEN** 系统要求输入正确独立口令后才解锁
- **AND** 锁定期间不在界面渲染任何邮件内容预览

#### Scenario: 空闲自动锁定
- **WHEN** 用户无操作时长达到自动锁定超时阈值
- **THEN** 系统自动切换为锁定状态并清除界面上的敏感视图
- **AND** 后台同步可按配置继续，但不向锁定的界面推送可读正文

#### Scenario: 失败尝试退避
- **WHEN** 用户连续输入错误独立口令达到上限（默认 5 次）
- **THEN** 系统进入退避（递增等待）或临时禁止再次尝试，并提示等待时间

#### Scenario: 超时取值边界
- **WHEN** 自动锁定超时配置为 0 或未设置
- **THEN** 系统视为不自动锁定（仅手动锁定/启动时锁定），并在设置中明示该行为

### Requirement: S/MIME 与 PGP 密钥导入与信任管理
系统 SHALL 支持导入 S/MIME 证书（PKCS#12/.p12）与 OpenPGP 密钥（私钥/公钥/公钥环），管理密钥的信任状态，并将私钥保护口令经安全存储或仅驻留内存处理。导入 MUST 校验密钥格式、有效期与用途位（key usage）。【P2】

当前阶段 SHALL 提供 core `CryptoKeyRecord` / `CryptoKeyKind` / `CryptoTrustLevel`，SQLite `crypto_keys`，storage `upsert_crypto_key` / `list_crypto_keys` / `update_crypto_key_trust` / `recipient_crypto_capability`，以及 Tauri `crypto_key_*` / `recipient_crypto_capability` 命令。该基础层只保存经外部解析后的密钥/证书元数据、blob 引用、用途位与信任级别，不保存私钥口令；真实 PKCS#12/OpenPGP 解析、私钥解锁、签名、加密、解密与验签 provider 后续接入。

#### Scenario: 导入 PGP 私钥
- **WHEN** 用户导入受口令保护的 OpenPGP 私钥
- **THEN** 系统校验密钥格式并要求解锁口令，导入成功后关联到对应身份(identity)
- **AND** 私钥口令不以明文落库

#### Scenario: 导入证书失败
- **WHEN** 导入的证书已过期、格式损坏或缺少签名/加密用途位
- **THEN** 系统拒绝导入并指明失败原因（过期/格式/用途不符）

#### Scenario: 设置公钥信任级别
- **WHEN** 用户对某联系人公钥设置信任级别（信任/不信任/未验证）
- **THEN** 系统持久化该信任标记并在后续验签与加密决策中引用

### Requirement: 加密与签名邮件的发送
系统 SHALL 支持对出站邮件按 S/MIME 或 OpenPGP 进行签名、加密或签名加密，发送前 MUST 校验收件人加密能力（是否具备可用公钥/证书）。【P2】

#### Scenario: 发送签名邮件
- **WHEN** 用户以配置好的证书/密钥对邮件签名并发送
- **THEN** 邮件携带有效数字签名，收件方可验证发件人真实性

#### Scenario: 收件人缺少加密公钥
- **WHEN** 用户选择加密发送但某收件人无可用公钥/证书
- **THEN** 系统在发送前提示无法对该收件人加密，并提供取消或仅签名/明文发送的明确选项，不静默降级为明文

#### Scenario: 私钥不可用
- **WHEN** 签名所需私钥已被删除或解锁口令错误
- **THEN** 系统中止发送并提示需重新导入/解锁密钥，不发送未签名的伪装邮件

### Requirement: 收到邮件的验签与结果状态
系统 SHALL 对收到的带签名/加密邮件执行验签与解密，并以明确状态展示验证结果：有效、无效、签名者不可信、密钥过期、无法解密（缺私钥）。【P2】

#### Scenario: 验证有效签名
- **WHEN** 收到一封带有效数字签名且签名者可信的邮件
- **THEN** 系统展示"签名有效"状态及签名者标识

#### Scenario: 签名无效或被篡改
- **WHEN** 邮件正文与签名不匹配（内容被篡改）
- **THEN** 系统展示"签名无效"醒目警告，不将其呈现为可信邮件

#### Scenario: 缺私钥无法解密
- **WHEN** 收到一封加密邮件但本地无对应私钥
- **THEN** 系统展示"无法解密（缺少私钥）"状态并保留密文，不报未知错误崩溃

#### Scenario: 签名者证书过期
- **WHEN** 签名密码学校验通过但签名者证书/密钥已过期
- **THEN** 系统展示"签名有效但密钥已过期"的区分状态，不等同于完全可信

### Requirement: 远程图片与追踪像素拦截
系统 SHALL 在 HTML 邮件中默认不自动加载远程资源（图片/CSS/字体/iframe），以阻断追踪像素与读信回执；用户可对单封邮件或按发件人白名单手动允许加载。被拦截的疑似追踪像素（1×1 或零尺寸远程图）MUST 单独标识。【P1】

当前阶段 SHALL 提供 core `scan_mail_html_security` 与 Tauri `mail_security_scan`，扫描 HTML 中的远程图片、CSS/字体 URL、iframe、追踪像素，以及可疑链接风险，返回结构化 `MailSecurityScanResult` 供阅读窗格展示与后续 WebView 策略消费。实际 HTML 改写、CSP 注入、WebView 网络拦截、发件人远程内容白名单持久化与外链打开审计由 app-shell 13.3/13.4 接线完成。

#### Scenario: 远程图片默认不加载
- **WHEN** 打开一封含远程图片的邮件
- **THEN** 远程图片默认被拦截并以占位提示替代，用户可手动选择加载

#### Scenario: 追踪像素标识
- **WHEN** 邮件含 1×1 或零尺寸的远程图片
- **THEN** 系统将其识别为疑似追踪像素并在拦截提示中单独标注，加载它需用户显式确认

#### Scenario: 发件人白名单
- **WHEN** 用户将某发件人加入"始终加载远程内容"白名单
- **THEN** 该发件人后续邮件的远程资源自动加载，白名单可在设置中查看与移除

#### Scenario: 手动加载后不持久外发
- **WHEN** 用户对单封邮件点击"加载远程内容"
- **THEN** 仅本次本封加载，不默认改变全局策略，也不对其他邮件生效

### Requirement: 可疑链接检测
系统 SHALL 对邮件中的链接进行风险检测，在用户点击前提示真实目标地址与潜在风险。检测规则 MUST 至少覆盖：显示文本与实际 href 不符、显示文本为某域名但实际指向另一域名、使用 IDN/Punycode 同形字、链接指向 IP 地址、使用已知短链服务、超长/混淆 URL。【P2】

当前阶段 SHALL 通过 `scan_mail_html_security` 识别显示域名与 href host 不一致、IP host、punycode host、已知短链域名、非法 percent 编码和超长/高编码 URL，并把每个链接的 `display_text`、`href`、`target_host` 与风险原因返回给 UI。点击前弹窗、外部浏览器打开和点击审计由 app-shell/浏览器策略接线完成。

#### Scenario: 显示文本与地址不符
- **WHEN** 邮件含一个显示为某网址但实际 href 指向不同域名的链接
- **THEN** 系统在点击前弹出提示，展示真实目标地址并标记为可疑

#### Scenario: 同形字域名
- **WHEN** 链接域名包含 Punycode/IDN 同形字（如混入西里尔字母）
- **THEN** 系统展示其 ASCII/Punycode 形式并警告可能为仿冒域名

#### Scenario: 用户坚持访问
- **WHEN** 用户在风险提示后仍选择访问
- **THEN** 系统经默认浏览器外部打开该链接（不在邮件 WebView 内导航），并记录该次外链打开

#### Scenario: 链接解析失败
- **WHEN** 链接为畸形 URL 无法解析
- **THEN** 系统标记为不可识别链接并默认阻止打开

### Requirement: 发件人真实性与反钓鱼（SPF/DKIM/DMARC）
系统 SHALL 利用收到邮件的认证结果（通过 `mail-auth` 解析或服务端 Authentication-Results 头）展示 SPF/DKIM/DMARC 校验状态，并对认证失败、伪装显示名、回复地址与发件地址不一致等情形给出钓鱼/伪装风险提示。【P2】

#### Scenario: 展示认证结果
- **WHEN** 打开一封邮件
- **THEN** 系统展示该邮件 SPF/DKIM/DMARC 的 pass/fail/none 结果摘要

#### Scenario: DMARC 失败警示
- **WHEN** 邮件 DMARC 校验为 fail 且声称来自知名域
- **THEN** 系统展示醒目的"发件人可能被伪装"警告

#### Scenario: 显示名仿冒
- **WHEN** 邮件显示名与实际发件地址域不一致（如显示名含某机构名但地址为陌生域）
- **THEN** 系统提示显示名与真实地址不符的风险

#### Scenario: 认证信息缺失
- **WHEN** 邮件不含可用认证结果且无法本地校验
- **THEN** 系统展示"认证状态未知"中性状态，不误报为安全或钓鱼

### Requirement: 敏感数据与日志卫生
系统 SHALL 保证日志、遥测、错误上报与崩溃转储不含明文凭据、邮件正文、口令与解密密钥。诊断信息 MUST 在记录前脱敏。【P1】

#### Scenario: 日志脱敏
- **WHEN** 系统记录鉴权或同步相关日志
- **THEN** 凭据、token、口令字段以掩码或省略呈现，不出现明文

#### Scenario: 错误上报不外发正文
- **WHEN** 发生错误并生成诊断报告
- **THEN** 报告不包含邮件正文与凭据，外发前需用户确认（若存在上报机制）
