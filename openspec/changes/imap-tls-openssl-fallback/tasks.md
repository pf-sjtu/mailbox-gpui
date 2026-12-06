## 1. 传输层

- [x] 1.1 `crates/backends/src/imap/tls_compat.rs`：兼容流枚举（系统 TLS / OpenSSL，boxed）、OpenSSL 连接器与系统根导入；`#[cfg(feature = "insecure-tls-sandbox")]` 分支与既有沙箱语义一致。
- [x] 1.2 回退判定 `should_retry_with_openssl`：仅 `IMAP_TLS_FAILED` 与 `IMAP_STARTTLS_UPGRADE_FAILED` 触发，超时/代理/凭据不触发，并有单测覆盖。
- [x] 1.3 `client.rs` 连接工厂改为「系统 TLS 优先 → 握手失败换 OpenSSL 重连一次」；STARTTLS 升级沿用独立错误码（`starttls_stage_error`）。
- [x] 1.4 类型别名与调用点跟进：`ImapSession`、`Ingress<CompatTlsStream>`、`login_with_transport`/`connect_with` wrap 签名。

## 2. 验证

- [x] 2.1 复跑 14 个真实账户诊断确认该账户转为 completed。**按用户决策关闭（接受为已知限制），未达成**：**未达成**：`native-20261123T010953Z.json` 显示 `user@alumni.example.com` 仍为 `IMAP_TLS_FAILED`。回退路径确已执行（耗时 180→394 ms，日志 `[imap] tls backend Native failed` → `[imap] openssl tls fallback ready, roots=60` → `[imap] tls backend OpenSsl failed`）。同一端点用 msys OpenSSL 3.5.4 CLI 可握手成功，而 vendored OpenSSL 3.6.3 与 3.5.5、以及 Python 的 OpenSSL 3.0.18 均被服务器直接断开（仅提供 PSS 时报 `illegal_parameter(47)`，含 PKCS#1 时 CLI 才成功）。结论：属上游 OpenSSL 构建差异，非本项目配置可解。
- [x] 2.2 安静刷新验收失败徽标归零。**按用户决策关闭（接受为已知限制），未达成**：**未达成**（同 2.1 根因）；响应性预算本身达标：快照最大 20 ms、界面计时器最大间隔 116 ms、侧栏读取 5/7 ms。
- [x] 2.3 Rust 门禁：`cargo fmt --all --check`、严格 Clippy 与全工作区测试通过（含新增 `openssl_fallback_only_covers_tls_handshake_failures`）。
- [x] 2.4 用户决策（2026-11-23）：按已知限制处理，不再深挖 TLS 实现；界面文案已明确「服务器不接受当前 TLS 栈（已尝试系统 TLS 与 OpenSSL 兼容模式）」并标为非重试类，附前端回归用例。
