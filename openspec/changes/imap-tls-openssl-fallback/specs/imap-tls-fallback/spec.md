## Purpose

让只接受 PKCS#1 RSA 签名算法的老旧 IMAP 网关也能收信，同时不改变默认信任链与安全边界。

## ADDED Requirements

### Requirement: 系统 TLS 优先，握手失败才回退 OpenSSL

IMAP 连接 MUST 先使用系统 TLS（Windows 为 Schannel）。只有当 TLS 或 STARTTLS 升级阶段因握手失败返回 `IMAP_TLS_FAILED` / `IMAP_STARTTLS_UPGRADE_FAILED` 时，才允许用 OpenSSL 重连一次；凭据、代理、超时与其它网络错误 MUST NOT 触发 TLS 栈切换。

#### Scenario: 老网关只接受 PKCS#1 时收信恢复
- **WHEN** 账户端口为隐式 SSL 的 IMAP 网关在系统 TLS 下返回 `IMAP_TLS_FAILED`
- **THEN** 客户端用 OpenSSL 重连同一主机端口，握手成功后继续正常收信，错误码不再上报 `IMAP_TLS_FAILED`

#### Scenario: 凭据错误不换 TLS 栈
- **WHEN** 连接建立但登录返回 `IMAP_XOAUTH2_FAILED` 或密码错误
- **THEN** 不再尝试 OpenSSL 回退，直接把凭据错误返回给调用方

### Requirement: 回退路径沿用系统根证书

OpenSSL 回退连接 MUST 使用系统根存储作为信任源（读取系统根证书并导入 OpenSSL 证书库），不得新增忽略证书或接受任意主机名的路径；`insecure-tls-sandbox` 之外不得放开校验。

#### Scenario: 证书无效时回退同样失败
- **WHEN** 目标证书链无法用系统根证书验证通过
- **THEN** OpenSSL 回退同样返回 TLS 失败，不建立不校验的连接
