## ADDED Requirements

### Requirement: Junk 文件夹发现与映射
系统 SHALL 通过 IMAP `LIST RETURN (SPECIAL-USE)`（RFC 6154）自动识别服务端 Junk/Spam 文件夹（`\Junk` 属性）；无 SPECIAL-USE 能力时按常见命名（垃圾邮件/Junk/Spam 多语言别名）启发式识别；均失败时 MUST 允许用户手动指定一个文件夹充当 Junk，或回退使用本地垃圾箱。【P0】

#### Scenario: 通过 SPECIAL-USE 识别 Junk
- **WHEN** 账户服务端声明 `\Junk` special-use
- **THEN** 系统将该文件夹映射为垃圾箱，标垃圾的邮件投递至此

#### Scenario: 启发式识别
- **WHEN** 服务端无 SPECIAL-USE 但存在名为"垃圾邮件"或"Junk"的文件夹
- **THEN** 系统按命名启发式识别其为 Junk

#### Scenario: 无 Junk 文件夹手动指定/本地回退
- **WHEN** 既无 special-use 也无可识别命名
- **THEN** 系统提示用户手动指定 Junk 文件夹，或使用本地垃圾箱并告知标记不会同步服务端

### Requirement: 标记垃圾与非垃圾的双信号训练
系统 SHALL 在用户标记垃圾时**同时**设置 `$Junk` 关键字（RFC 8621/IANA keyword）**并**将邮件移动到 Junk 文件夹；标记非垃圾时设置 `$NotJunk` 关键字并移出 Junk 回到收件箱。两个信号 MUST 都发出以兼容不同服务端的训练机制（移动训练或关键字训练）。标记操作 MUST 可撤销，离线时进入待发队列回放。【P0】

#### Scenario: 标记为垃圾发双信号
- **WHEN** 用户将一封邮件标记为垃圾
- **THEN** 系统设置 `$Junk` 关键字并将邮件移动到 Junk 文件夹（服务端支持关键字时一并同步）

#### Scenario: 标记非垃圾恢复
- **WHEN** 用户将 Junk 中一封邮件标记为非垃圾
- **THEN** 系统设置 `$NotJunk` 并将邮件移回收件箱

#### Scenario: 服务端不支持关键字
- **WHEN** 服务端 PERMANENTFLAGS 不含自定义关键字
- **THEN** 系统至少完成文件夹移动以传达训练信号，并记录关键字未同步

#### Scenario: 标记撤销
- **WHEN** 用户标垃圾后立即撤销
- **THEN** 系统恢复邮件原位置与原关键字状态

#### Scenario: 离线标记回放
- **WHEN** 用户离线标记垃圾后恢复联网
- **THEN** 系统按队列回放关键字设置与移动，幂等不重复

### Requirement: 发件人黑白名单
系统 SHALL 支持发件人/域名级白名单(allow list)与黑名单(block list)。白名单发件人的邮件 MUST NOT 被判为垃圾且其远程图片可按设置加载；黑名单发件人来信 MUST 自动归入 Junk。**黑白名单冲突时黑名单优先**（同一发件人同时在两表则按黑名单处理）。名单默认本地维护，服务端支持时可同步。【P0】

#### Scenario: 白名单豁免
- **WHEN** 收到白名单发件人的邮件
- **THEN** 该邮件不进 Junk，且远程内容按白名单策略允许

#### Scenario: 黑名单自动归类
- **WHEN** 收到黑名单发件人的邮件
- **THEN** 系统自动将其归入 Junk

#### Scenario: 黑白冲突黑名单优先
- **WHEN** 某发件人同时存在于白名单与黑名单
- **THEN** 系统按黑名单处理，将其来信归入 Junk

#### Scenario: 域名级匹配
- **WHEN** 黑/白名单中配置的是域名（如 `@example.com`）
- **THEN** 该域名下所有发件地址按对应名单规则处理

### Requirement: 误判恢复与隐式加白
系统 SHALL 在用户从 Junk 恢复邮件为非垃圾时，提供"今后不再将此发件人判为垃圾"的一键加入白名单选项（参考 Gmail 体验），降低重复误判。【P1】

#### Scenario: 恢复并加白
- **WHEN** 用户从 Junk 恢复一封邮件并选择"不再判为垃圾"
- **THEN** 系统将该发件人加入白名单，后续其邮件不再进 Junk

#### Scenario: 仅恢复不加白
- **WHEN** 用户仅恢复邮件未选择加白
- **THEN** 系统只移回该邮件，不修改白名单

### Requirement: 服务端反垃圾信号展示
系统 SHALL 解析并展示服务端反垃圾信号（SpamAssassin 的 `X-Spam-Status`/`X-Spam-Score`/`X-Spam-Level`、rspamd 的 `X-Spam`/`X-Spamd-Result`、以及 `Authentication-Results` 的 SPF/DKIM/DMARC 结果），以轻量指示（如分数条/图标）呈现。系统 MUST NOT 用这些信号在客户端做硬性拦截（识别决策归服务端），仅用于提示与可选排序。【P1】

#### Scenario: 展示垃圾分数
- **WHEN** 邮件含 `X-Spam-Score` 或 rspamd 结果头
- **THEN** 系统以轻量指示展示其垃圾可能性，不据此自行隐藏邮件

#### Scenario: 认证失败提示
- **WHEN** `Authentication-Results` 显示 SPF/DKIM/DMARC 失败
- **THEN** 系统在邮件上提示发件人未通过验证，辅助钓鱼判断

#### Scenario: 无信号中性处理
- **WHEN** 邮件不含任何反垃圾/认证头
- **THEN** 系统不展示垃圾指示，亦不误判为安全

### Requirement: 垃圾箱自动清理
系统 SHALL 提供垃圾箱邮件的可配置保留期（默认 30 天），到期自动清理；清理前 SHOULD 可提示，清理为可在近端撤销窗口内恢复。【P1】

#### Scenario: 到期自动清理
- **WHEN** Junk 中邮件超过保留期
- **THEN** 系统按设置自动清理（或提示后清理）

#### Scenario: 保留期可配置
- **WHEN** 用户将保留期改为其他天数或关闭自动清理
- **THEN** 系统按新设置执行，关闭时不自动删除

### Requirement: 垃圾邮件安全渲染
系统 SHALL 对 Junk 及未知发件人邮件采用更严格的安全渲染：远程图片默认拦截（见 `security-privacy`）、对其中链接弱化一键打开并强提示，结合认证失败给出钓鱼警告。【P0】

#### Scenario: Junk 邮件远程图片拦截
- **WHEN** 用户打开一封 Junk 邮件含远程图片
- **THEN** 远程图片默认被拦截，加载需显式确认

#### Scenario: Junk 链接弱化与警告
- **WHEN** Junk 邮件含外链
- **THEN** 系统对链接弱化点击并在点击前展示真实地址与风险提示

### Requirement: 本地补充过滤（可选）
系统 MAY 提供本地补充过滤（贝叶斯/规则）作为服务端反垃圾的补充，默认关闭。若启用，系统 MUST 强制双向训练（同时学习垃圾与非垃圾），仅单向标记 MUST 给出准确率下降的告知。【P2】

#### Scenario: 默认关闭
- **WHEN** 用户未启用本地过滤
- **THEN** 系统完全依赖服务端反垃圾与黑白名单，不在本地做内容识别

#### Scenario: 启用强制双向训练
- **WHEN** 用户启用本地贝叶斯过滤
- **THEN** 系统引导同时提供垃圾与非垃圾样本训练，仅训练垃圾时提示准确率风险

### Requirement: 举报垃圾合并拉黑（可选）
系统 SHALL 提供一个可选的"标记垃圾的同时将发件人加入黑名单"合并动作（参考网易），默认不启用，由用户在标记时选择是否同时拉黑。【P2】

#### Scenario: 举报即拉黑
- **WHEN** 用户标记垃圾并勾选"同时拉黑发件人"
- **THEN** 系统在标垃圾的同时将该发件人加入黑名单
