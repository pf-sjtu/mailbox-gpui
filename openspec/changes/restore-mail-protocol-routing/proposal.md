## Why

第 53 项审计发现，界面展示的收信能力与原生路径存在错配。POP3/JMAP 同步和阅读可能进入错误路径，Exchange 读取正文还可能改变后续服务端操作使用的身份。

## What Changes

- 恢复 POP3、JMAP 的手动账户级同步和按需正文下载。界面按各协议的实际能力展示文件夹刷新和历史补拉。
- 原生收信诊断覆盖 POP3 和 JMAP，返回实际收信或失败结果。
- 独立持久化 Exchange 邮件的服务端 ItemId。读取、移动和复制后维持本地邮件与最新远端身份的对应。
- Exchange 正文读取将服务端提供的 To/Cc 送入已有的收件人索引。
- 后台分批补齐历史 Exchange 缓存的收件人索引，仅向 EWS 查询本地缺失的 To/Cc。
- 来源账户无法发信时，回复或转发要求明确选择可发信账户，并保护离开时的未保存编辑。

## Capabilities

### New Capabilities

沿用现有变更中的能力路径，补充第 53 项审计确认的行为。

- `sync-engine` — 协议专用连接、按需读取和缓存。
- `app-shell` — 手动同步范围与界面入口一致。
- `mail-organization` — Exchange 写回身份及旧库迁移。
- `mail-composition` — 回复和转发的发件账户选择。

### Modified Capabilities

本提案以新增行为要求记录。现有能力合同可继续使用。

## Impact

涉及同步、正文读取、POP3 会话、Exchange 存储迁移、出站回放、应用菜单及撰写状态。原生验收覆盖本机账户的只读 Exchange，以及提供实际协议会话的隔离 POP3/TLS 和 JMAP 服务。
