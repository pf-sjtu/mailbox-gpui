## ADDED Requirements

### Requirement: 过滤规则引擎
系统 SHALL 提供统一的过滤规则模型：条件（发件人/收件人/主题/正文/大小/header/envelope）+ all/any 组合 + 匹配类型（is/contains/matches 通配），动作（移动到文件夹、打标/标已读、删除、转发、停止）。规则 MUST 按列表顺序求值（顺序即优先级），MUST 支持"匹配后停止后续规则"（对齐 Outlook stop processing）。规则数量与单规则条件数 SHALL 有合理上限（默认 100 / 10）。【P0】

#### Scenario: 条件组合求值
- **WHEN** 规则含多个条件并选择 all（AND）或 any（OR）
- **THEN** 系统按所选逻辑求值，仅整体为真时执行动作

#### Scenario: 顺序优先级与停止
- **WHEN** 一封邮件匹配多条规则且某高优先级规则启用"匹配后停止"
- **THEN** 系统按列表顺序执行至该规则后停止，不再评估更低优先级规则

#### Scenario: 通配匹配
- **WHEN** 规则使用 matches 匹配类型与 `*`/`?` 通配
- **THEN** 系统按通配语义匹配，区分于 contains/is

#### Scenario: 动作执行失败隔离
- **WHEN** 某规则动作（如移动到目标文件夹）执行失败
- **THEN** 系统记录并跳过该动作继续后续处理并上报，不丢失邮件

### Requirement: 服务端 Sieve 规则（ManageSieve 优先）
系统 SHALL 在服务端 advertise ManageSieve（RFC 5804）或 JMAP-Sieve（RFC 9661）能力时，将统一规则模型编译为 Sieve 脚本（RFC 5228：fileinto/keep/discard/redirect/stop + imap4flags 打标），经 PUTSCRIPT/SETACTIVE 推送并激活。服务端规则的价值是"投递时执行、客户端离线也生效、跨设备一致"。推送前 MUST 经 CHECKSCRIPT/PUTSCRIPT 校验，避免无效脚本。【P0】

#### Scenario: 编译并推送 Sieve
- **WHEN** 服务端支持 ManageSieve 且用户保存规则
- **THEN** 系统将规则编译为 Sieve 脚本，校验通过后 PUTSCRIPT 并 SETACTIVE

#### Scenario: 离线仍生效
- **WHEN** 客户端离线期间有新邮件到达且已部署服务端 Sieve 规则
- **THEN** 规则在服务端投递时执行（如归类/转发），客户端上线后看到结果

#### Scenario: 脚本校验失败
- **WHEN** 编译出的 Sieve 脚本未通过服务端校验
- **THEN** 系统不激活该脚本并向用户报告具体错误，保留上一个可用脚本

#### Scenario: JMAP-Sieve 通道
- **WHEN** 账户为 JMAP 且支持 RFC 9661
- **THEN** 系统经 JMAP Sieve 数据模型管理脚本，语义与 ManageSieve 一致

### Requirement: 客户端本地规则（兜底，不可降级）
系统 SHALL 提供客户端本地规则引擎，在服务端不支持 Sieve/ManageSieve 时作为主力承载规则，并用于纯本地动作（移动到本地文件夹、本地通知）。系统 MUST 经能力探测决定规则承载层，并在 UI 明示每条规则"离线是否生效"。【P0】

#### Scenario: 无 Sieve 走本地引擎
- **WHEN** 服务端不支持 ManageSieve/JMAP-Sieve
- **THEN** 系统以本地规则引擎在收信/手动运行时执行规则，并提示"离线不生效"

#### Scenario: 纯本地动作
- **WHEN** 规则动作为"移动到本地文件夹"或"本地通知"
- **THEN** 系统在本地执行，不依赖服务端

#### Scenario: 离线生效标识
- **WHEN** 用户查看某条规则
- **THEN** UI 明确标识其由服务端 Sieve 承载（离线生效）还是本地承载（仅在线生效）

### Requirement: 规则手动运行与追溯
系统 SHALL 支持对指定文件夹的现有邮件手动运行规则（追溯应用，对齐 Gmail/Outlook）。【P1】

#### Scenario: 对现有邮件运行规则
- **WHEN** 用户对某文件夹选择"对现有邮件运行规则"
- **THEN** 系统对该文件夹已有邮件评估并执行匹配规则的动作

### Requirement: 自动转发与保留副本
系统 SHALL 支持规则驱动的自动转发：服务端用 Sieve `redirect`，并以 `:copy`（RFC 3894）实现"转发并保留收件箱副本"（不取消隐式 keep）。是否保留副本 MUST 由用户选择（默认保留）。客户端本地承载转发时 MUST 仅在客户端在线时执行并明示该限制。【P0】

#### Scenario: 自动转发并保留副本
- **WHEN** 用户配置"符合条件的邮件转发到某地址并保留副本"
- **THEN** 系统生成 `redirect :copy`（服务端）或本地转发+保留，原件仍留收件箱

#### Scenario: 转发不保留副本
- **WHEN** 用户选择转发后不保留
- **THEN** 系统执行 redirect（不加 :copy），原件按规则处理

#### Scenario: 本地转发离线限制
- **WHEN** 转发由客户端本地承载且客户端离线
- **THEN** 转发暂不执行，上线后补发，UI 已明示该限制

### Requirement: 转发地址验证状态机
系统 SHALL 对自动转发的目标地址实施验证状态机（对齐 Gmail）：新增转发目标进入"待验证"，向目标发送验证、用户确认后转"已激活"，未验证 MUST NOT 实际转发。【P1】

#### Scenario: 新增转发目标待验证
- **WHEN** 用户新增一个自动转发目标地址
- **THEN** 系统将其置为"待验证"并触发验证流程，未验证前不转发

#### Scenario: 验证通过激活
- **WHEN** 目标地址完成验证确认
- **THEN** 系统将其置为"已激活"，此后匹配邮件方实际转发

#### Scenario: 企业禁止外部转发
- **WHEN** 账户策略禁止外部自动转发
- **THEN** 系统提示该限制并不创建外部转发规则

### Requirement: 转发防环路
系统 SHALL 对自动转发实施防环路：为缺失 Message-ID 的邮件生成 ID；基于 message-id 去重（默认周期 12 小时）；注入并检查转发标记头（如 `X-Mailbox-Redirected-From`）；设置最大转发跳数上限（默认 4，可禁用）。系统 MUST 跳过 `Auto-Submitted`、`List-Id`、MAILER-DAEMON 等系统/列表邮件，避免环路与风暴。【P0】

#### Scenario: 跳数上限阻断环路
- **WHEN** 一封邮件的转发跳数达到上限
- **THEN** 系统停止再次转发，避免无限环路

#### Scenario: 去重阻断重复转发
- **WHEN** 同一 message-id 在去重周期内再次触发转发
- **THEN** 系统判定为重复并不再转发

#### Scenario: 跳过系统/列表邮件
- **WHEN** 待转发邮件带 `Auto-Submitted` 或 `List-Id` 头
- **THEN** 系统不自动转发该邮件

### Requirement: 转发鉴权友好性提示
系统 SHALL 提示自动转发会破坏 SPF/DMARC 对齐（转发方 IP 不在原域 SPF、改动致 DKIM 断）。客户端自身承担转发时 MUST 不修改正文以尽量保全 DKIM；服务端转发依赖 MTA（可借助 SRS/ARC）。【P1】

#### Scenario: 转发鉴权风险提示
- **WHEN** 用户配置自动转发
- **THEN** 系统提示转发可能导致下游 SPF/DMARC 校验失败及缓解说明

#### Scenario: 客户端转发保全 DKIM
- **WHEN** 由客户端自身执行转发（redirect 语义）
- **THEN** 系统不修改原正文与 DKIM 签名头，以尽量保全 DKIM

### Requirement: 自动回复（vacation）
系统 SHALL 支持自动回复（Sieve vacation，RFC 5230）：可设回复正文、主题、有效起止、回复间隔（`:days`/`:seconds`）。系统 MUST 按 sender + handle 去重避免重复打扰，MUST 跳过 `Auto-Submitted`/`List-Id`/MAILER-DAEMON 等，并仅在自己位于 To/Cc 时回复。服务端支持时经 Sieve vacation，否则需客户端常驻并明示限制。【P1】

#### Scenario: 设置假期自动回复
- **WHEN** 用户配置一段时间的自动回复
- **THEN** 系统部署 vacation（服务端）或本地常驻，对符合条件来信自动回复一次

#### Scenario: 去重避免轰炸
- **WHEN** 同一发件人在回复间隔内多次来信
- **THEN** 系统在间隔内仅回复一次

#### Scenario: 跳过系统与列表邮件
- **WHEN** 来信为列表邮件或系统自动邮件
- **THEN** 系统不发送自动回复

#### Scenario: 仅本地承载的限制
- **WHEN** 服务端不支持 vacation 而由客户端承载
- **THEN** 系统明示仅客户端在线时才会自动回复
