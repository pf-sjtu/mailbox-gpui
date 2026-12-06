## ADDED Requirements

### Requirement: 收信批提交原子性

单批同步拉到的信封入库 MUST 与对应的 UID 映射、游标推进、新邮件通知 intent、全文索引写入在同一个 `SQLite` 事务内提交；不得出现「信封已入库但全文索引未写」的中间态。

#### Scenario: 批提交后索引立即可查

- **WHEN** 一次文件夹同步拉取并入库 100 封新信封
- **THEN** 提交完成后无需等待后台补索引，`search_index` 中即可命中全部新邮件，且整个批只产生常数级事务数（不随邮件数线性增长）

#### Scenario: 崩溃不留下未索引信封

- **WHEN** 批事务提交前进程崩溃
- **THEN** 该批信封与索引要么全部存在、要么全部不存在；重启后搜索不出现「邮件在列表可见但长期搜索不到」的状态

### Requirement: 批内信封去重集合化

同步消费器对一批信封的本地存在性判定 MUST 使用常数次查询（如一次 `uid IN (...)`），不得按信封逐条查询 `imap_message_uids`。

#### Scenario: 重复信封跳过且不产生重复行

- **WHEN** 一批信封中部分 UID 已有本地映射
- **THEN** 已存在 UID 被跳过计入 `skipped_existing`，新 UID 正常入库，`imap_message_uids` 不产生重复映射

### Requirement: 单文件夹同步单会话

生产 IMAP 后端在一次文件夹同步内 MUST 复用同一条已认证连接完成 EXAMINE 预检与分批 UID FETCH；不得为「预检状态」与「信封拉取」分别建立 TCP/TLS/LOGIN 会话。对账（删除检测 + flag 回放）同理 MUST 在一条连接内完成。

#### Scenario: 例行增量同步只建一条连接

- **WHEN** 对某文件夹执行一次例行增量同步
- **THEN** 后端日志/桩统计显示只发生一次 connect+authenticate，EXAMINE 与全部 UID FETCH 复用该会话

#### Scenario: 预检与拉取之间 UIDVALIDITY 变化

- **WHEN** 同一会话内 EXAMINE 得到的 UIDVALIDITY 与本地游标不一致
- **THEN** 同步按既有 UIDVALIDITY 重置语义处理（purge 重建或返回可重试错误），不得静默写错映射

### Requirement: 热路径连接复用

Tauri 命令的本地库读写 MUST 优先复用进程内共享的 `DbService`（一写两读 worker），不得为每条命令新建 `SQLite` 连接；只读命令 MUST 走只读连接，写命令 MUST 走写 worker。

#### Scenario: 连续命令不重复打开数据库

- **WHEN** 前端连续触发 20 次邮件操作命令
- **THEN** 进程内 `SQLite` 连接数保持稳定，不出现每命令一次 `open`+pragma 初始化

### Requirement: 单账户定点解析

只需要单个账户的命令路径 MUST 使用主键定点查询获取账户，不得为解析一个账户而加载全量账户列表。

#### Scenario: 批量操作中的账户解析

- **WHEN** 一次批量操作处理 1000 条同账户邮件
- **THEN** 账户与文件夹元数据解析次数为常数级（按批次缓存），不随邮件数线性增长
