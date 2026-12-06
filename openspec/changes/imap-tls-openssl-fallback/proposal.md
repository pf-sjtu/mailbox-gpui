## Why

2026-11-23 原生收信诊断发现 `user@alumni.example.com`（IMAP + 应用密码）稳定返回 `IMAP_TLS_FAILED`，界面出现「收信失败」徽标，而同一端点用 OpenSSL 可正常握手。

定位结果：`mail.alumni.example.com:993` 只接受 **PKCS#1 RSA** 签名算法。客户端仅提供 PSS 时服务器返回 `illegal_parameter(47)`；Windows Schannel（当前 `native-tls` 后端）握手失败，OpenSSL 在 TLS 1.2 下成功协商 `ECDHE-RSA-AES128-GCM-SHA256`。证书链本身有效（TrustAsia 交叉链，有效期至 2026-12-05），不是证书过期或代理拦截。

## What Changes

- IMAP TLS 默认仍使用系统 TLS（Windows 为 Schannel），行为不变。
- 仅在 **TLS/STARTTLS 握手失败**（`IMAP_TLS_FAILED`、`IMAP_STARTTLS_UPGRADE_FAILED`）时，用 OpenSSL 重连一次；凭据失败、代理失败与超时不触发回退，避免无意义重连与降级掩盖。
- OpenSSL 回退的根证书来自系统根存储（`rustls-native-certs` 读取后导入），与 Schannel 信任面一致，不新增「忽略证书」路径；`insecure-tls-sandbox` 之外不放开校验。
- STARTTLS 升级阶段沿用独立错误码，回退路径同样适用。

## Outcome（2026-11-23 复验）

- 回退机制按设计生效并保留：默认系统 TLS，仅握手失败换 TLS 栈，系统根证书，TLS 1.2 上限。
- 但该网关在 vendored OpenSSL（3.6.3 与 3.5.5）下同样被断开，只有 msys OpenSSL 3.5.4 CLI 能连通，属上游构建/工具链差异。因此该账户仍无法收信，需要改用其它 TLS 实现（如可用的 rustls 构建）或接受该账户不可用。

## Capabilities

### New Capabilities

- `imap-tls-fallback`：IMAP 传输层的系统 TLS 优先与 OpenSSL 握手回退。

### Modified Capabilities

无。
