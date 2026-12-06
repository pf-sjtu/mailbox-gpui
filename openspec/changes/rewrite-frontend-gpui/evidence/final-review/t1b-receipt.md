# Mailbox 应用层缺陷修复与覆盖率回执

## 缺陷与存储改动

- **撰写收件人补全。** 新资料目录导入 vCard 后，`contacts::recipient_autocomplete` 从 `DbService` 的只读连接调用了 `ensure_recipient_history_table`。新增命令回归在修复前复现 `attempt to write a readonly database`，修复后验证保存联系人、历史发件人及已发送收件人三类补全。存储 schema 更新至 v52，由写连接的迁移事务建表。两个收件人历史读取入口都移除 DDL。升级前的缺表资料库继续使用联系人和邮件发件人，已有的收件人历史及命中次数随升级保留。v50 定时发送迁移测试保留了待核验状态断言，版本终点改为 `SCHEMA_VERSION`。 失败日志（本地验收产物，未随仓库发布） · 修复日志（本地验收产物，未随仓库发布） · 旧库迁移测试（本地验收产物，未随仓库发布）
- **分诊缺日期候选。** `list_ai_missing_date_candidates` 在普通 SQL 字符串内使用 `{BODY_NETWORK_MAX_ATTEMPTS}`，SQLite 无法准备该语句，分诊将读错误当作空候选。回环回归修复前返回 `(1, 0)`，修复后返回 `(3, 1)`。改用绑定参数保留瞬时失败的重试预算。测试核对当前正文预取、同夹和跨夹日期回填、原 UID、一封失配的 `BODY:` 失败，以及冷却期立即复跑。 失败日志（本地验收产物，未随仓库发布） · 修复日志（本地验收产物，未随仓库发布）
- **同类审计。** 检索 `crates/app/src` 的 `with_db_read`、`with_db_read_async`、`DbService::read` 及 `crates/storage/src/store` 的 `ensure_*`、`CREATE TABLE`、`CREATE INDEX`、`ALTER TABLE`，回溯剩余 DDL。`thread_references::backfill_thread_references` 只由写连接迁移调用，`ensure_columns`、`ensure_column` 及 EWS 版本整理同属迁移入口。其余同名 `ensure_*` 为应用锁、任务或表外状态验证，或同步写入入口。此次发现的只读 DDL 均位于上述两个收件人历史查询入口。
- **仅测试使用的 eager 脱敏入口。** `rg -n 'deid_session_begin\b|deid_session_begin_within\b' crates --glob '*.rs'` 的定义外引用全部位于 `ai/deid/tests.rs`、`ai/jev/rank/tests.rs`、`ai/jev/rank/tests/isolation.rs`。两个 helper 因此改为 `#[cfg(test)]`，其共用的等待、脱敏和懒加载生产路径继续正常编译。覆盖率统计仍包含这些 helper 的单元测试映射。

生产改动限于 `crates/storage/src/lib.rs`、`schema/part_core.sql`、`schema/part_ai.sql`、`store/autocomplete.rs`、`store/ai_candidates.rs` 和 `crates/app/src/ai/deid/session.rs` 的上述改动。其他改动为测试、夹具和本回执。

## 行为测试

| 位置 | 验证 |
|---|---|
| `tests/service_flows/contacts.rs` | 新资料目录导入 vCard 后立即补全，来信与发送历史按真实记录返回。 |
| `storage/tests/contacts/part2.rs` | 缺表的 v51 只读查询不建表。升级创建表，原有历史与命中数保留。 |
| `ai/triage/body_loopback_tests.rs` | 通过 GreenMail 预取正文、同夹及跨夹补齐旧日期和 UID、保留缺失记录的冷却。 |
| `tests/service_flows/greenmail.rs` | 超过 1 MiB 的回环邮件先渲染轻正文，远端附件按令牌保存原始字节，显式读取升级完整缓存，失效令牌拒绝发布。新增文件夹及草稿写回、UID COPY、明确拒绝后的重试。既有发读回环增加错误口令及恢复后的账户重验证。 |
| `tests/service_flows/accounts.rs` | 身份、签名和模板按账户持久化，模板报告缺失变量，身份删除保留最后一个身份。 |
| `tests/service_flows/folders.rs`、`messages.rs` | 发件人过滤归一化、贝叶斯训练隔离、移出垃圾箱、跨账户标签匹配和合并。 |
| `message/compose_attachment/picker.rs` | 从真实文件分块导入，检查进度、原始暂存和拒绝项，取消后释放暂存。 |
| `ai/deid/tests.rs` | 真实回环 HTTP 健康及合成样本检测、令牌清理、无归档写入。 |
| `protocol_probe.rs` | 真实 TCP 上的多行 EHLO、STARTTLS 明确拒绝和断连分类。 |

命令级用例使用进程隔离的临时资料目录和真实 SQLite、SQLCipher 或 blob 文件。协议测试绑定 `127.0.0.1`，用合成邮件和内存凭据。GreenMail 由测试进程启动并回收，POP3 TLS 和 IMAPS IDLE 通过本机夹具测试。脱敏配置测试发送应用内置的合成样本到回环服务。生产账户探测、真实资料目录、真实凭据、外部模型和正式 Release 不在本轮执行范围。

## 最终覆盖率

| 口径 | 上轮默认 | 本轮默认 | 本轮含本机协议专项 |
|---|---:|---:|---:|
| 全部映射的 `crates/app` 源文件 | 36,213 / 50,596（71.57%） | 37,267 / 50,978（73.10%） | 40,208 / 52,107（77.16%） |
| 排除独立测试文件及命名为测试的模块 | 22,903 / 35,936（63.73%） | 23,669 / 36,029（65.69%） | 25,863 / 36,403（71.05%） |

两组统计沿用上轮 LLVM 行汇总规则。辅助口径仍包含生产文件中的内联测试。扩展测量启用 `pop3-loopback-fixture`，运行该构建的默认测试，再显式执行三个 GreenMail 服务场景、分诊回环和 IMAPS IDLE 重连。重用 F1 已校验的 ARM64 MSVC profile 和 PE 名称区恢复脚本，在副本上合并并导出。默认与扩展分别验证了 47 和 54 份原始 profile。

全量逐文件数据：默认 JSON（本地验收产物，未随仓库发布） · 默认 CSV（本地验收产物，未随仓库发布） · 扩展 JSON（本地验收产物，未随仓库发布） · 扩展 CSV（本地验收产物，未随仓库发布） · 采集脚本（本地验收产物，未随仓库发布） · 恢复脚本（历史路径，当前快照未收录）

| 主要文件 | 上轮默认 | 本轮默认 | 本轮含专项 | 扩展未覆盖 |
|---|---:|---:|---:|---:|
| `ai/triage/body_stage.rs` | 143 / 525 | 143 / 525 | 431 / 525 | 94 |
| `sync_commands/attachment/remote.rs` | 34 / 343 | 34 / 343 | 277 / 343 | 66 |
| `sync_commands/body_preview.rs` | 149 / 433 | 149 / 433 | 348 / 433 | 85 |
| `sync_commands/body.rs` | 372 / 648 | 372 / 648 | 505 / 648 | 143 |
| `outbox_worker/exec_imap.rs` | 14 / 244 | 14 / 244 | 117 / 244 | 127 |
| `outbox_worker/exec_imap_prep.rs` | 0 / 187 | 0 / 187 | 89 / 187 | 98 |
| `outbox_worker/replay.rs` | 163 / 339 | 163 / 339 | 166 / 339 | 173 |
| `sync_commands/archive.rs` | 27 / 276 | 27 / 276 | 238 / 276 | 38 |
| `sync_commands/revalidate.rs` | 80 / 248 | 80 / 248 | 136 / 248 | 112 |
| `sync_commands/creds.rs` | 123 / 381 | 123 / 381 | 204 / 381 | 177 |
| `runtime/idle.rs` | 209 / 392 | 209 / 392 | 243 / 392 | 149 |
| `contacts.rs` | 162 / 246 | 179 / 246 | 179 / 246 | 67 |
| `protocol_probe.rs` | 0 / 148 | 146 / 195 | 146 / 195 | 49 |
| `ai/deid/commands.rs` | 53 / 261 | 201 / 261 | 201 / 261 | 60 |
| `message/compose_attachment/picker.rs` | 103 / 291 | 251 / 337 | 251 / 337 | 86 |

**80% 尚未达到。** 默认分母需命中 40,783 行，差 3,516 行。扩展分母需命中 41,686 行，差 1,478 行。按当前分母，表内前十个协议文件的剩余行全部命中时，默认与扩展口径的理论上限分别为 78.05% 和 79.30%。扩展口径在这十个文件以外仍需额外覆盖至少 365 行。

可用的本机夹具已覆盖正文预取、日期修复、附件读取、草稿和副本写回、明确拒绝和重试。更广的协议故障注入、归档诊断和无 UID 回执恢复仍有缺口。扩展报告中 `runtime/diagnostics.rs` 剩 230 行，`rules/forward.rs` 剩 213 行，`sync_commands/reader_diagnostic.rs` 剩 213 行，`outbox_worker/exec_ews.rs` 剩 192 行，`notifications/native.rs` 剩 176 行。涉及真实账户、外部模型或生产资料的五个测试文件 `prod_a.rs`、`prod_b.rs`、`prod_c.rs`、`jev_real.rs`、`real_copy_search.rs` 合计仍有 1,048 行未命中。仅假设这五个文件的缺口固定，扩展分母的数学上限为 97.99%。97.99% 仅是固定分母和固定排除项的算术上限，79.30% 是本轮优先文件范围的算术上限。

## 最终门禁

| 检查 | 结果 |
|---|---|
| `cargo fmt --all --check` | 退出 0。日志（本地验收产物，未随仓库发布） |
| `cargo clippy --offline -p mailbox-app -p mailbox-storage --all-targets -- -D warnings` | 退出 0。日志（本地验收产物，未随仓库发布） |
| `cargo test --offline -p mailbox-app -p mailbox-storage` | 退出 0。769 通过、0 失败、25 忽略。日志（本地验收产物，未随仓库发布） |
| 默认 LLVM 插桩与导出 | 463 通过、0 失败、18 忽略。导出退出 0。测试（本地验收产物，未随仓库发布） · 导出（本地验收产物，未随仓库发布） |
| 本机协议扩展 LLVM 插桩与导出 | 469 通过、0 失败，含三项 GreenMail 专项、分诊回环和 IMAPS IDLE。POP3 TLS 随扩展默认测试通过。导出退出 0。扩展测试（本地验收产物，未随仓库发布） · GreenMail（本地验收产物，未随仓库发布） · 分诊（本地验收产物，未随仓库发布） · IDLE（本地验收产物，未随仓库发布） · 导出（本地验收产物，未随仓库发布） |

GreenMail 2.1.8 在删除另一会话刚 `EXAMINE` 的文件夹时发生服务端异常，因此成功删除用例选用未被选中的空文件夹。专项串行运行，避免并行 Java 冷启动超时。底层 IMAP `LIST` 没有订阅状态，测试以已回放的订阅意图及本地状态为证。Rust 链接仍报告上游 OpenSSL 静态库缺失 `ossl_static.pdb` 的 `LNK4099`，与上一轮一致。
