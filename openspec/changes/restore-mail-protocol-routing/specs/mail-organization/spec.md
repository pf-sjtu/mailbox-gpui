## Purpose

在 Exchange 邮件下载正文、移动或复制后持续保持正确的账户级远端身份，支持旧数据恢复和稳定的服务端写回。

## ADDED Requirements

### Requirement: Exchange 远端身份独立于正文缓存

Exchange 的写回 MUST 使用经过确认的远端 ItemId。缓存读写、外部已读事件及移动后的旧事件不得改错该映射。

#### Scenario: 下载正文后仍可操作原邮件

- **WHEN** 用户读取一封已同步的 Exchange 邮件并缓存其正文
- **THEN** 后续标记、移动、复制和删除准备继续取得同一封邮件的已确认服务端身份

#### Scenario: MoveItem 或 CopyItem 返回新身份

- **WHEN** 服务器返回已确认的新 ItemId
- **THEN** 应用关联正确的本地记录，保留其已下载正文，并将后续服务端事件解析到同一记录
- **AND** 未确认复制件不以来源邮件的 ID 发起写回

#### Scenario: 升级旧数据

- **WHEN** 旧库有能通过初始 ID 或已完成操作确认的 Exchange 占位
- **THEN** 迁移恢复无歧义的对应并保留本地内容
- **AND** 有歧义的候选保持未确认，等待可核证的服务端信息
