## ADDED Requirements

### Requirement: 单文件夹同步单会话

生产 IMAP 后端在一次文件夹例行同步内 MUST 复用同一条已认证连接完成 EXAMINE 预检、分批 UID FETCH **与 flags 对账拉取**；不得为信封拉取与删除检测/flag 回放分别建立 TCP/TLS/LOGIN 会话。

#### Scenario: 例行同步+对账一条连接

- **WHEN** 对某文件夹执行一次例行增量同步并随后对账
- **THEN** 全过程只发生一次 connect+authenticate；EXAMINE、UID FETCH 信封、`UID FETCH FLAGS`（含可选 CHANGEDSINCE）复用该会话

#### Scenario: 会话中途断开

- **WHEN** 会话在信封拉取后对账拉取前被服务端断开
- **THEN** 该文件夹报告可重试错误，不写入半成品对账状态；下次同步重连重来

## ADDED Requirements

### Requirement: 同账户多文件夹共享会话

同一账户一次同步运行内处理多个文件夹时，生产后端 MUST 在单条已认证会话上逐夹 `EXAMINE`+拉取+对账；单夹失败 MUST 触发重连隔离后继续其余文件夹，不得中止整轮或污染后续文件夹。

#### Scenario: N 夹到期一轮一条连接

- **WHEN** 某账户有 N 个文件夹在同一轮自动同步到期
- **THEN** 该轮至多建立 1+重试次数 条连接，而非每夹 3 条

#### Scenario: 单夹失败不拖累后续

- **WHEN** 共享会话上第 k 个文件夹同步失败（如 mailbox 被删）
- **THEN** 该夹计入错误报告，会话重建后其余文件夹正常同步

#### Scenario: fake source 兼容

- **WHEN** 测试使用仅实现 `ImapSource` 基础方法的 fake
- **THEN** 多文件夹路径自动回退为逐夹旧调用，语义不变
