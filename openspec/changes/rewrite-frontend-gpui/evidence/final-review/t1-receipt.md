# T1 应用层测试回执

## 覆盖率

Windows ARM64，沿用 F1 的 LLVM 文件行汇总与 MSVC 原始 profile 恢复方法。基线单独运行 `cargo llvm-cov -p mailbox-app`，结果与 F1 的组合测试完全一致。原命令的 MSVC 合并报 `symbol name is empty`。沿用 F1 的原始计数和 PE 名称区恢复脚本，在副本上校验名称哈希并恢复导出。

| 口径 | 基线 | 第一轮 | 第二轮 | 第三轮 | 第四轮 | 最终 |
|---|---:|---:|---:|---:|---:|---:|
| 所有映射的 `crates/app` 源文件 | 25,546 / 47,956（53.27%） | 29,792 / 48,861（60.97%） | 32,733 / 49,669（65.90%） | 35,550 / 50,289（70.69%） | 35,936 / 50,477（71.19%） | 36,213 / 50,596（71.57%） |
| 按文件路径排除独立测试文件及命名为测试的模块 | 14,966 / 35,919（41.67%） | 18,215 / 35,936（50.69%） | 20,349 / 35,936（56.63%） | 22,547 / 35,936（62.74%） | 22,745 / 35,936（63.29%） | 22,903 / 35,936（63.73%） |

第二行仅为辅助口径，仍含生产文件中的内联测试。第一行保留 F1 的原分母规则与未运行的生产探测文件。

| 基线未覆盖行 | 文件 |
|---:|---|
| 442 | `src/ai/jobs/exec.rs` |
| 438 | `src/sync_commands/body.rs` |
| 422 | `src/runtime/jobs_run.rs` |
| 392 | `src/message/compose_cmds.rs` |
| 389 | `src/sync_commands/sync_now.rs` |
| 382 | `src/ai/triage/body_stage.rs` |
| 381 | `src/message/list.rs` |
| 380 | `src/tests/prod_a.rs` |
| 358 | `src/maintenance.rs` |
| 346 | `src/tempmail/commands_account.rs` |
| 325 | `src/sync_commands/body_preview.rs` |
| 322 | `src/ai/inbox/run.rs` |
| 313 | `src/outbox_worker/replay.rs` |
| 309 | `src/sync_commands/attachment/remote.rs` |
| 306 | `src/tempmail/commands_mail.rs` |

基线统计（本地验收产物，未随仓库发布） · 首轮统计（本地验收产物，未随仓库发布） · 第二轮统计（本地验收产物，未随仓库发布） · 第三轮统计（本地验收产物，未随仓库发布） · 第四轮统计（本地验收产物，未随仓库发布）

| 主要文件 | 基线命中 / 可统计 | 最终命中 / 可统计 |
|---|---:|---:|
| `message/list.rs` | 0 / 381 | 344 / 381 |
| `ai/jobs/exec.rs` | 34 / 476 | 386 / 476 |
| `runtime/jobs_run.rs` | 19 / 441 | 335 / 458 |
| `sync_commands/sync_now.rs` | 98 / 487 | 234 / 487 |
| `sync_commands/body.rs` | 210 / 648 | 372 / 648 |
| `message/compose_cmds.rs` | 65 / 457 | 255 / 457 |
| `outbox_worker/replay.rs` | 26 / 339 | 163 / 339 |
| `maintenance.rs` | 57 / 415 | 262 / 415 |
| `tempmail/commands_account.rs` | 0 / 346 | 286 / 346 |
| `tempmail/commands_mail.rs` | 0 / 306 | 183 / 306 |
| `contacts.rs` | 14 / 246 | 162 / 246 |
| `ews_sync/sync.rs` | 131 / 290 | 251 / 290 |
| `outbox_worker/exec_ews.rs` | 0 / 273 | 81 / 273 |
| `rules/forward.rs` | 0 / 290 | 77 / 290 |
| `rules/sieve.rs` | 35 / 323 | 181 / 323 |
| `sync_commands/revalidate.rs` | 17 / 248 | 80 / 248 |
| `ai/triage/body_stage.rs` | 143 / 525 | 143 / 525 |

最终覆盖率仍低于 80%。以当前分母需命中至少 40,477 行，差 4,264 行。分诊正文的回环 IMAP 批量抓取和历史日期修复、轻量阅读器和 IMAP 写入的协议成功与错误分支仍需要扩展夹具。ManageSieve 已覆盖编译和本地预检，STARTTLS、脚本上传和恢复仍未测。默认测量保留 18 项忽略的真实环境探测所映射的行，其中 `prod_a.rs`、`prod_b.rs` 和 `prod_c.rs` 合计未命中 861 行。按任务边界未运行这些探测。GreenMail 与 POP3 TLS 专项独立运行，未合并到默认测量。这些限制无法解释全部 4,264 行，仍需补测可安全本地复现的分支。

最终覆盖率 JSON（本地验收产物，未随仓库发布） · 最终恢复日志与未覆盖文件清单（本地验收产物，未随仓库发布）

## 测试内容

新增 35 个默认命令级场景、1 个同步预算单元测试和 1 个 GreenMail 专项。每个命令级场景在独立子进程运行，`USERPROFILE`、`HOME` 和 Windows 应用数据目录指向独占临时目录，使用真实的 SQLite、FTS5、SQLCipher 或 blob 文件。子进程采用应用已有的观察模式，避免解锁后独立启动的修复与测试进程退出交错。此外启用既有 SQLCipher 附件用例，核对缺失、错误与正确的内存密钥以及同名附件索引。

[集成测试入口](../../../../../crates/service/tests/service_flows.rs) · [同步预算测试](../../../../../crates/service/src/runtime/jobs_run.rs#L132) · [SQLCipher 附件测试](../../../../../crates/service/src/sync_commands/attachment/keyring_tests.rs#L108)

| 测试文件 | 场景数 | 断言 |
|---|---:|---|
| [accounts.rs](../../../../../crates/service/tests/service_flows/accounts.rs) | 3 | 连接失败仍保留手动端点。移除账户只清其凭据和非共享文件。代理编辑保留原密码，删除时清除。 |
| [calendar.rs](../../../../../crates/service/tests/service_flows/calendar.rs) | 1 | 本地日历提醒只触发一次。 |
| [compose.rs](../../../../../crates/service/tests/service_flows/compose.rs) | 1 | 定时草稿保持冻结。取消后可恢复附件。 |
| [config.rs](../../../../../crates/service/tests/service_flows/config.rs) | 4 | 偏好读写保留工作区设置。加密数据库重设密钥需要迁移。偏好迁移幂等。应用锁阻断探测并保留密钥。 |
| [contacts.rs](../../../../../crates/service/tests/service_flows/contacts.rs) | 2 | 联系人分组尊重软删除和单次导入撤销。由邮件生成的任务在完成和重开后保留来源。 |
| [exchange.rs](../../../../../crates/service/tests/service_flows/exchange.rs) | 1 | EWS 增量同步、正文缓存、标记回写、移动、复制、永久删除和重新校验依据当前远端 ItemId 和 ChangeKey。 |
| [folders.rs](../../../../../crates/service/tests/service_flows/folders.rs) | 2 | 文件夹命令一致维护子路径和离线意图。已保存搜索原位更新并按标识删除。 |
| [jev.rs](../../../../../crates/service/tests/service_flows/jev.rs) | 1 | Jev 隐私开关控制回环模型探测和持久化分数。 |
| [messages.rs](../../../../../crates/service/tests/service_flows/messages.rs) | 4 | FTS 游标作用域与失效、共享正文和索引清理、只读批操作、邮件会话及分页。 |
| [model.rs](../../../../../crates/service/tests/service_flows/model.rs) | 1 | 使用缓存输入处理摘要和草稿。脱敏失败时停止派发。 |
| [notifications.rs](../../../../../crates/service/tests/service_flows/notifications.rs) | 1 | 文件夹覆盖账户偏好，免打扰支持跨天。 |
| [outbox.rs](../../../../../crates/service/tests/service_flows/outbox.rs) | 2 | 锁定保留队列和重试计数，只读策略拒绝远端派发。人工核验校验账户且写入各自终态。 |
| [reader.rs](../../../../../crates/service/tests/service_flows/reader.rs) | 2 | 读信、MIME 导出和同名附件落盘不隐式标已读。维护清理按入库时间并保留共享正文。 |
| [rules.rs](../../../../../crates/service/tests/service_flows/rules.rs) | 3 | 预览无副作用，执行只改变匹配邮件。Sieve 脚本使用协议路径并识别本地规则。转发目标与自动回复去重按账户隔离。 |
| [scheduler.rs](../../../../../crates/service/tests/service_flows/scheduler.rs) | 1 | 真实 TCP 握手中验证同步去重、取消、许可回收和完成事件。 |
| [sieve.rs](../../../../../crates/service/tests/service_flows/sieve.rs) | 1 | 拒绝账户以外的端点、过期脚本、非 IMAP 账户、空脚本和缺少凭据。 |
| [statistics.rs](../../../../../crates/service/tests/service_flows/statistics.rs) | 1 | 刷新统计使用当前 Inbox 和日汇总。 |
| [tempmail.rs](../../../../../crates/service/tests/service_flows/tempmail.rs) | 2 | 回环服务读写和发送幂等。管理端搜索只持久化明确引入的地址。 |
| [triage.rs](../../../../../crates/service/tests/service_flows/triage.rs) | 1 | 队列候选、重试冷却与清理审核持久化。 |
| [unsubscribe.rs](../../../../../crates/service/tests/service_flows/unsubscribe.rs) | 1 | 本地扫描优先使用协议头，并遵守正文链接排除规则。 |

测试使用隔离的资料目录、合成邮件和本机协议端点。应用测试开发依赖启用 `test-secret-store`，凭据只在内存中。回环协议都绑定 `127.0.0.1`。GreenMail 由测试启动独立 Java 进程，使用项目已有 jar，按子进程回收。在本机验证 SMTPS、IMAPS、远端附件、UID 映射归档恢复和已读、标星回写。项目的 POP3 TLS fixture 也已专项通过。

GreenMail 专项日志（本地验收产物，未随仓库发布） · POP3 TLS 专项日志（本地验收产物，未随仓库发布）

## 额外发现与边界

- 在新建的 SQLite 资料目录，导入 vCard 后通过 `contacts::recipient_autocomplete` 搜索命中的前缀，返回 `SQLITE_ERROR: attempt to write a readonly database`。该命令走只读 DB 服务，收件人历史查询调用 `ensure_recipient_history_table`。保留具体失败日志，交主线程处理。 复现日志（本地验收产物，未随仓库发布）
- `ai/deid/session.rs` 的 eager helper `deid_session_begin` 与 `deid_session_begin_within` 当前检索到的调用均为测试。可由主线程判断是否改为仅测试编译。`execute_inbox_summary` 有诊断调用。
- 中途 GPUI 清单临时引入缺失的离线依赖，应用测试曾在临时复用源码的 app-only 工作区验证。该 feature 撤回后，测量和门禁已切回原仓库。
- 生产代码改动为 0。正式应用的 Release 交付由主线程负责。

## 最终门禁

| 检查 | 结果 |
|---|---|
| `cargo fmt --all --check` | 退出 0 |
| `cargo clippy -p mailbox-app --all-targets -- -D warnings` | 退出 0 |
| `cargo test -p mailbox-app` | 退出 0。456 通过，0 失败，18 忽略 |
| F1 口径默认插桩 | 456 通过，0 失败，18 忽略。原生 MSVC 合并报错，41 份 profile 校验后导出退出 0 |
| GreenMail 专项 | 1 通过，0 失败 |
| POP3 TLS 专项 | 1 通过，0 失败 |

测试链接器仍报告上游 OpenSSL 静态库缺少 `ossl_static.pdb` 的 `LNK4099`，与 F1 一致。

格式检查（本地验收产物，未随仓库发布） · Clippy（本地验收产物，未随仓库发布） · 完整默认测试（本地验收产物，未随仓库发布） · 最终插桩运行（本地验收产物，未随仓库发布）
