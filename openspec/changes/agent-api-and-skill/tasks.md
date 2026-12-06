# Agent 接口与技能实施清单

- [x] 按已确认提案实现回环接口、默认关闭、令牌轮换、方法表和无正文审计。
- [x] 接入邮件查询、组织、草稿、附件、同步和窗口确认后的发送及删除。
- [x] 提供独立 CLI 入口及技能模板，设置页支持接口开关和全局技能目录管理。
- [x] 为设置页与确认卡加入隔离 UI harness 场景。
- [x] 补充接口文档及两个 ARM64 产物的发布核验。
- [x] 通过严格 Clippy 和全工作区测试，记录新增代码覆盖率。
- [x] 在隔离 UI harness 运行设置页及确认卡场景。
- [x] 重建并核验 ARM64 Release 候选产物。
- [x] 在现有实例释放文件后替换默认 Release 路径（主线程按 PID 结束旧实例后重建）。
- [x] 主线程按提案完成真实配置的只读、拒绝与保存草稿验收，并经用户授权完成自发自收。

## 当前证据

- 旧配置兼容性测试先观察到缺少 `agent_api.enabled` 的失败，随后实现默认关闭。
- `cargo fmt --all --check` 通过。新增集成测试使用真实回环监听器、CLI 子进程、Windows Junction 和临时资料目录。

- 私有桌面确认卡通过默认拒绝焦点、单键拦截和批准按钮 Enter 断言，见 本地验收产物，未随仓库发布。1024×768 设置页见 本地验收产物，未随仓库发布。两个成功轮次均使用内存凭据、禁用网络、退出后回收资料目录。
- 服务端 `agent_api`、CLI 与共用文件夹显示模块的 LLVM 行覆盖率为 84.62%（1,772/2,094）。回执为 `artifacts/reliability/agent-api-coverage.json`。该口径排除服务测试文件，GPUI 通过独立原生场景验收。因旧覆盖率对象含空符号名，导出时只读取本轮测试对象及 profile。
- `python scripts/verify_reliability.py release` 默认路径被运行中的 Mailbox 占用，Windows 返回 os error 32。以 `--target-dir target/agent-api-candidate` 构建同规格 ARM64 Release，独立运行 GUI `--self-test` 与 CLI `--version`，二者均退出 0。
- 候选回执位于 `target/agent-api-candidate/verification/release-assets.json`。应用 58,032,640 字节，SHA-256 `730333ff5626d1942a37d28a7f7af4c4ad77ab1ca5da8150e7ef00425642b258`。CLI 2,656,768 字节，SHA-256 `7258dd1ac749d412b0795b903a68852ec175d5a1d14922e7574a7d755d4d9702`。

- 最终 Rust 门禁均退出 0。全仓测试 1,345 通过、0 失败、46 忽略，见 `artifacts/reliability/rust-receipt.json`。旧缓存维护用例曾受并行负载影响，定向与最终全仓复跑均通过。完整测试日志保留第三方构建的 MSVC `LNK4098` 和 `LNK4099` 链接诊断。

## 改动文件

| 范围 | 新增 | 修改 |
| --- | --- | --- |
| core | — | `crates/core/src/config/app_config.rs` |
| storage | — | `crates/storage/src/store/messages_read.rs`、`messages_write.rs` |
| service | `crates/service/src/agent_api/mod.rs`、`confirm.rs`、`methods.rs`、`methods/{compose,read,write}.rs`、`methods/compose/frozen.rs`、`skills.rs`、`skills/tests.rs`、`transport.rs`、`transport/{profile_tests,tests}.rs`、`crates/service/src/folder/presentation.rs` | `crates/service/Cargo.toml`、`src/{lib,platform,tray}.rs`、`src/folder/mod.rs`、`src/message/compose_cmds.rs`、`src/message/compose/{draft_snapshot,sent}.rs`、`src/sync_commands/attachment.rs`、`src/system/app_lock.rs` |
| agent-cli | `crates/agent-cli/Cargo.toml`、`src/main.rs`、`tests/loopback.rs` | — |
| gpui-app | `crates/gpui-app/src/views/agent_confirmation.rs`、`src/views/settings/agents.rs` | `crates/gpui-app/src/catalog.json`、`src/harness/{mod,window}.rs`、`src/state/folder_presentation.rs`、`src/views/{command_palette,mod,shell,shell_data,shell_security}.rs`、`src/views/settings/{mod,navigation,search}.rs`、`tests/workspace.rs` |
| 构建、技能、文档 | `skills/mailbox/SKILL.md`、`docs/agent-api.md`、本清单 | `Cargo.toml`、`Cargo.lock`、`README.md`、`AGENTS.md`、`docs/{api-reference,engineering-workflow}.md`、`scripts/{release_identity,ui_loop,verify_release_assets,verify_reliability}.py` |

## 主线程复核整改与真实验收（2026-12-04）

独立复核（Codex Sol）判定首版不可交付，主线程整改：

- **对端身份**：`/v1/health?nonce=` 返回 `base64url(sha256(token ":" nonce))`，CLI 校验通过才发送令牌与参数；过期端点文件返回退出码 3。
- **Junk 视同删除**：`messages.move` 目标为 Trash 或 Junk 一律返回 `CONFIRMATION_REQUIRED`。
- **幂等范围**：仅“批准并执行”的结果占用幂等键；拒绝、超时、存为草稿、执行前失败可原样重试并重新弹窗。新增 `rejected_request_can_be_confirmed_again_with_same_key`。
- **Skill 更新留档**：覆盖带标记的旧文件前写 `SKILL.md.bak`，卸载遇非空目录拒绝删除。
- **CLI 退出码**：`INVALID_PARAMS`、`METHOD_NOT_FOUND` 归入 2。
- **探测路径**：除 Claude 正本外只列 skills 目录真实存在的目标，补 Antigravity（`~/.gemini/antigravity/skills`、`antigravity-cli/skills`）与 Gemini `~/.gemini/config/skills`。
- **附件保存不再由服务层打开资源管理器**：`reveal_in_file_manager` 改由 GUI 阅读器在保存成功后调用（ui-harness 跳过），服务流测试与 Agent `attachments.save` 不再弹出指向已删除临时目录的资源管理器。
- 未整改、记为已知：在途读请求跨越“锁定→解锁”仍可返回（持有合法令牌方，风险低）；标签仅写本地，远端回放未消费 `labels`（既有 `message_update_flags` 行为）。

门禁：fmt、`clippy --workspace --all-targets -D warnings` 通过；全仓 1,346 通过、0 失败；`verify_reliability.py release` 通过（应用 `0xAA64`/GUI，CLI `0xAA64`/控制台）。

真实配置验收（默认 Release 路径）：

| 项 | 结果 |
| --- | --- |
| 接口默认关闭 | `status` 退出 3 并提示启用 |
| 用户在设置页启用 + 全部安装 Skill | 正本 `~/.claude/skills/mailbox` 生效，Claude 会话可见 `mailbox` skill |
| `status`/`accounts`/`list`/`search`/`folders` | 均退出 0（14 账户、132 文件夹） |
| `read` 未读邮件 | 返回正文与截断标记，前后 `seen=false` |
| 参数错误 | 退出 2 |
| 发送 → 用户拒绝 | `rejected`，退出 5 |
| 同 requestId 原样重试 → 存为草稿 | 重新弹窗，`saved_draft` |
| 按 draftId 发送 → 用户批准 | `sent`；同 requestId 再试 177 ms 返回原结果、无弹窗无重发 |
| 自发自收 | 收件箱与已发送均可检索到验收邮件 |
> 注：上文 本地验收产物，未随仓库发布 与 `target/agent-api-candidate` 为临时证据，提交前已按项目约定清理；最终产物以默认 Release 路径的 `verify_reliability.py release` 回执为准。
