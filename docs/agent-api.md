# Mailbox Agent 接口与技能

在 Mailbox 中打开「设置 → AI 接口与 Skill」，启用本机接口。将同目录中的 `mailbox-agent.exe` 路径交给 Agent，或从设置页安装全局 Mailbox 技能。Agent 下一次载入技能目录时可发现它。

## 命令行

在 PowerShell 中调用以下命令。将示例路径替换成设置页显示的实际路径。

```powershell
$mailboxAgent = 'C:\apps\Mailbox\mailbox-agent.exe'
& $mailboxAgent status
& $mailboxAgent methods
& $mailboxAgent list --params '{"unified":true,"unreadOnly":true,"limit":20}'
& $mailboxAgent search --params '{"query":"from:alice@example.test"}'
& $mailboxAgent call messages.get --params-file 'C:\work\read.json'
& $mailboxAgent draft save '@C:\work\draft.json'
& $mailboxAgent send --params-file 'C:\work\send.json'
```

`call <method>` 与别名都支持 `--params JSON`、`--params-file PATH` 或 `@PATH`。文件使用 UTF-8。每次调用在 stdout 输出一段 JSON，成功为 `{"ok":true,"data":...}`，失败为 `{"ok":false,"error":{"code":"...","message":"..."}}`。`status` 验证对端身份后返回 `{"ok":true,"version":1}`。批量写入要检查每个条目的 `ok`。

| 退出码 | 含义 |
| --- | --- |
| 0 | 成功 |
| 1 | 其他错误 |
| 2 | 用法、JSON 或方法参数错误（含 `INVALID_PARAMS`、`METHOD_NOT_FOUND`） |
| 3 | Mailbox 未运行、接口未启用，或端点文件过期（对端无法证明持有令牌） |
| 4 | 鉴权失败 |
| 5 | 用户拒绝 |
| 6 | 等待确认超时 |
| 7 | Mailbox 已锁定 |

## 方法表

标识均为 Mailbox UUID，字段使用 camelCase。分页默认 `limit:50`、`offset:0`，单页最多 200。批量邮件操作每次接受最多 200 个 ID。

| 方法 | 别名 | 参数与行为 |
| --- | --- | --- |
| `methods` | `methods` | 返回方法、参数、示例及是否需要确认 |
| `accounts.list` | `accounts` | 列出账户地址、协议、状态与只读标志 |
| `folders.list` | `folders` | `accountId?`、`locale?`。沿用界面显示规则，默认简体中文，可传 `en-US` |
| `messages.list` | `list` | 提供 `folderId` 或 `unified:true`，可加 `unreadOnly`、`limit`、`offset` |
| `messages.search` | `search` | `query`、`accountId?`、`folderId?`、`limit?`、`offset?`。使用 [高级搜索语法](api/search.md) |
| `messages.thread` | `thread` | `threadId`、`limit?`、`offset?` |
| `messages.get` | `read` | `messageId`、`format?`、`maxChars?`。默认读纯文本，另支持 `html` 或 `both`。不改变已读状态。正文达到上限时标记 `truncated` |
| `attachments.save` | `save-attachment` | `messageId`、`attachmentId`（阅读返回的下标）、`path`（已存在父目录下的绝对本地文件路径）。目标存在时报错 |
| `messages.mark` | `mark` | `messageIds` 与 `seen`、`flagged` 中至少一个 |
| `messages.move` | `move` | `messageIds`、`targetFolderId`。目标为「已删除」或「垃圾邮件」时拒绝（`CONFIRMATION_REQUIRED`），删除请用 `messages.delete` |
| `messages.archive` | `archive` | `messageIds`。每封按其账户的归档目录执行 |
| `messages.label` | `label` | `messageIds`、`add?`、`remove?`。以字符串数组增删标签。标签为 Mailbox 本地数据，暂不回写服务器 |
| `drafts.list` | `draft list` | `accountId?`、`limit?`、`offset?` |
| `drafts.save` | `draft save` | `draftId?`、`accountId`、`identityId?`、`to?`、`cc?`、`bcc?`、`subject?`、`textBody?`、`replyToMessageId?`、`forwardMessageId?`。更新时保留省略字段与已有附件。地址可用字符串或 `{address,displayName}` |
| `sync.now` | `sync` | `accountId?`。返回运行 ID，进度由 Mailbox 显示 |
| `messages.send` | `send` | 提供 `draftId` 或撰写字段，另可传 `timeoutSec`、`requestId`。显示账户、所有收件人、正文和附件，经窗口确认后发送 |
| `messages.delete` | `delete` | `messageIds`、`timeoutSec?`、`requestId?`。经窗口确认后移入「已删除」，账户没有目标时逐项报错 |

确认等待默认为 300 秒，可设为 1 至 900 秒。用户可以批准、拒绝，或在发送卡中保存为草稿。结果状态为 `sent`、`queued`、`saved_draft`、`rejected` 或 `timeout`。相同接口会话中，**已批准并执行**的请求用相同 `requestId`（或省略时相同参数）重试会复用原结果，不会重复发送或删除；被拒绝、超时或存为草稿的请求不会被缓存，原样重试会重新弹出确认卡。改变既有 `requestId` 对应的内容会收到冲突。只有明确需要另一笔操作时才使用新 ID。连接中断或结果待核验时，先在 Mailbox 中核对发送回执。

## 本机安全边界

- 监听地址为 `127.0.0.1`，端口由系统分配。启用后原子发布 `~/.config/mailbox/agent-api.json`，其中有版本、端口、随机令牌和进程 ID。关闭或正常退出会移除文件。
- `GET /v1/health?nonce=<16-128 字符>` 返回版本与 `proof = base64url(sha256(token ":" nonce))`。CLI 每次调用前先校验 proof，确认对端持有同一令牌后才发送令牌与参数，防止残留端点文件把令牌交给占用同端口的其他进程。`POST /v1/call` 接收 `{method,params}`，要求 Bearer 令牌。请求体上限 8 MiB。任何 Origin 及非回环 Host 都被拒绝。
- 令牌限当前本机用户资料目录共享。任何能读取该文件的本机进程都能使用普通读写方法。令牌可以在设置中重置。观察模式拒绝写操作，应用锁定时撤销所有待确认请求并锁住邮件方法。账户策略仍由 Mailbox 服务校验。
- 调用审计保留最近 200 条时间、方法和结果，生命周期为应用进程。审批入口仅存在于桌面进程内。
- 关闭应用或长时间中断后，先通过 Mailbox 核对结果。邮件、附件和联系人视为敏感数据，Agent 应仅在任务需要时读取和传递。
