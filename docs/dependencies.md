# 依赖与许可核对

本项目优先使用 MIT / Apache-2.0 许可依赖，禁止复制 GPL / AGPL 项目源码。

## 主要 Rust 依赖

| 依赖 | 用途 | 当前版本来源 |
| --- | --- | --- |
| `gpui-kit` | GPUI 原生窗口与组件 | 工作区锁定 `=0.11.0`，传递依赖见 `Cargo.lock` |
| `html5ever`、`ammonia` | HTML 邮件解析与净化 | 工作区 `Cargo.toml`、`Cargo.lock` |
| `tokio` | 异步运行时 | `cargo search tokio` |
| `rusqlite` | SQLite 存储 | `cargo search rusqlite`；当前钉到 `0.37`，规避 Windows ARM stable 上 `libsqlite3-sys 0.38` 的构建问题 |
| `openssl` | 历史 `MBX1` 的分段 AES-GCM 认证与重放 | `Cargo.lock` 固定 `0.10.81`，随 `sqlcipher` 启用 |
| `mail-parser` | MIME 解析 | `cargo search mail-parser` |
| `mail-builder` | MIME 构建 | `cargo search mail-builder` |
| `lettre` | SMTP 发送 | `cargo search lettre` |
| `async-imap` | IMAP PoC 候选 | `cargo search async-imap` |
| `oauth2` | OAuth2 + PKCE | `cargo search oauth2` |
| `keyring` | Windows Credential Manager | `cargo search keyring` |
| `jieba-rs` | 中文搜索预分词 | `cargo search jieba-rs`；`cargo info jieba-rs` 显示 `0.10.1` 为 MIT |

后续引入协议实现前，需要用 `cargo info <crate>` 或 `cargo-deny` 补齐精确 license 审计。

## SQLCipher feature 备注

`mailbox-storage` 的 `sqlcipher` feature 启用 `rusqlite/bundled-sqlcipher-vendored-openssl` 和 Rust `openssl` 封装，两者共用 vendored OpenSSL。Windows ARM 本机验证需要可用 Perl 环境构建 vendored OpenSSL。未启用该 feature 的库构建继续使用原有 MBX1 完整认证路径。

本机已通过 MSYS2 安装 ARM64 Perl：

```powershell
& "C:\msys64\usr\bin\bash.exe" -lc "pacman --noconfirm -S mingw-w64-clang-aarch64-perl"
```

验证 SQLCipher feature 时需要显式指定 `PERL`，因为 `openssl-src` 通过可执行文件查找 `perl`，不会使用 `.cmd` shim：

```powershell
$env:PERL="C:\msys64\clangarm64\bin\perl.exe"
cargo test -p mailbox-storage --no-default-features --features sqlcipher --test encryption
```

未启用 SQLCipher 的库构建会在加密请求上返回 `SQLCIPHER_UNAVAILABLE`。桌面应用默认启用 SQLCipher。

## 本地验证备注

历史 ARM64 实测中，`llvm-profdata merge` 曾报 `malformed instrumentation profile data: symbol name is empty`。CI 在 `windows-latest` 上单独执行 `mailbox-core`、`mailbox-backends`、`mailbox-storage` 的 80% 行覆盖率门禁。`mailbox-service` 与 `mailbox-gpui` 参加全工作区测试，这两个 crate 的覆盖率回执仍待补测。标准 ARM64 发布构建在 `windows-11-arm` 执行。

## 存储性能验证

海量数据验证通过 ignored 测试运行：

```powershell
cargo test -p mailbox-storage --test performance -- --ignored --nocapture
```

2026-06-08 本机 100,000 封邮件结果：批量信封插入约 1.24s，FTS5 索引约 6.41s，首页列表分页约 52ms，中文搜索约 0.86ms。批量新邮件索引用 `insert_new_message_documents`，避免在空库导入时对 FTS5 `message_id UNINDEXED` 字段逐条 `DELETE` 扫描；大批量导入后调用 `optimize_search_index`。
