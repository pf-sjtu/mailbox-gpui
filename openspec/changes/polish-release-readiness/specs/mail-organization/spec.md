## ADDED Requirements

### Requirement: 废纸篓内删除即永久删除

系统 MUST 在邮件已位于账户 Trash 文件夹（或账户没有 Trash）时把「删除」执行为永久删除：本地删除与远端 Delete 意图同事务提交；MUST NOT 入队源与目标相同的 MOVE。

#### Scenario: 在已删除文件夹中删除
- **WHEN** 用户删除一封位于 Trash 的可写账户邮件
- **THEN** 本地记录被删除、outbox 仅含一条 Delete 意图，不含 Move 意图

#### Scenario: 普通文件夹删除
- **WHEN** 用户删除一封位于 Inbox 的邮件且账户有 Trash
- **THEN** 邮件移到 Trash，前端不弹阻塞确认并提示已移到废纸篓；永久删除时仍要求确认

### Requirement: 同文件夹移动为空操作

系统 MUST 把目标文件夹等于邮件当前文件夹的单封/批量移动视为成功空操作：不修改本地记录、不写 outbox、不影响 UID 映射；只读账户仍按写操作拒绝。

#### Scenario: 拖拽到当前文件夹
- **WHEN** 移动目标与当前文件夹相同
- **THEN** 返回成功且 `queued_sync_operation_id` 为空，outbox 无新增
