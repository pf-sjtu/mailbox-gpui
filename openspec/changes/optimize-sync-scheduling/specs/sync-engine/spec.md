## ADDED Requirements

### Requirement: 后台收信调度节奏

自动同步的每文件夹下次到期时间 MUST 按范围区分：Inbox 使用 `poll_interval_minutes`；其他文件夹使用 `max(600s, poll_interval_minutes)`，不得出现「非 Inbox 文件夹比 Inbox 同步更频繁」的倒挂。

#### Scenario: 用户调大轮询间隔

- **WHEN** `poll_interval_minutes = 30` 且一个普通文件夹自动同步成功
- **THEN** 该文件夹的下次到期时间不早于 30 分钟后，且不早于 Inbox 的下次到期

#### Scenario: 默认短间隔保持原状

- **WHEN** `poll_interval_minutes = 1` 且一个普通文件夹自动同步成功
- **THEN** 该文件夹下次到期为 10 分钟后（与原行为一致）

### Requirement: 同步失败退避

自动同步失败后 MUST 按错误性质区分退避：瞬时错误沿用 15s 起步的指数退避（封顶 300s）；`authentication_rejected` 判定为认证失败的错误 MUST 使用 60 分钟退避，不在账户需要用户重新认证期间反复尝试登录。

#### Scenario: 认证失败不刷登录

- **WHEN** 一次自动同步因凭据失效返回认证错误
- **THEN** 账户状态转为 `NeedsAuth`，同账户下次自动到期为 60 分钟后，期间不产生失败登录请求

#### Scenario: 瞬时网络错误仍快速退避

- **WHEN** 一次自动同步因网络超时失败
- **THEN** 退避为 15s×2^n（封顶 300s），不触发 60 分钟长退避

## ADDED Requirements

### Requirement: 调度器惰性扫描

周期性调度循环在无到期任务时 MUST 跳过配置文件读取与账户/文件夹数据库扫描；纯内存的到期判定每 tick 执行，完整扫描至少每 60 秒兜底执行一次。

#### Scenario: 稳态零 I/O

- **WHEN** 所有账户的下次到期时间都在未来且 60s 内已做过完整扫描
- **THEN** 本次 tick 不读取 `settings.json`、不查询 `accounts`/`folders` 表

#### Scenario: 新账户及时拾取

- **WHEN** 运行中新增一个可同步账户
- **THEN** 最迟 60s 后的完整扫描发现该账户并按 Inbox 优先入队

### Requirement: 通知派发事件驱动

`notification_intents` 的消费 MUST 以进程内唤醒事件为主：同步产生新邮件 intents 后立即触发派发；固定周期 tick 仅作兜底，间隔不短于 30s。

#### Scenario: 新邮件即时派发

- **WHEN** 一次同步提交产生 pending notification intents
- **THEN** 同步完成后的进程内唤醒立即触发一次 dispatch，不等兜底 tick

#### Scenario: 空闲零查询

- **WHEN** 长时间无同步活动且无 pending intents
- **THEN** 通知循环每小时对 `notification_intents` 的查询次数不超过 120 次（30s 兜底）
