## ADDED Requirements

### Requirement: 文件夹增删改与移动
系统 SHALL 支持创建、删除、重命名文件夹，移动文件夹通过重命名父路径实现（IMAP 无独立 move folder 命令）。删除 MUST 遵守 IMAP 语义：不可删除 INBOX；MUST NOT 连带删除下级层级；删除有下级的非 `\Noselect` 文件夹后该节点变为 `\Noselect` 占位节点。重命名有下级的文件夹 MUST 连同下级一起改名。【P0】

#### Scenario: 创建文件夹
- **WHEN** 用户创建一个新文件夹
- **THEN** 系统经 IMAP CREATE 创建并在本地树展示；缺失的上级层级按服务端能力自动建立

#### Scenario: 重命名连带下级
- **WHEN** 用户重命名一个含子文件夹的文件夹
- **THEN** 系统经 RENAME 改名，子文件夹路径一并更新

#### Scenario: 移动文件夹（改父路径）
- **WHEN** 用户将文件夹拖到另一父节点下
- **THEN** 系统以 RENAME 改变其父路径实现移动

#### Scenario: 删除非空文件夹
- **WHEN** 用户删除一个含下级的文件夹
- **THEN** 系统按 IMAP 语义删除且不连带删除下级，必要时该节点保留为占位

#### Scenario: 禁止删除 INBOX
- **WHEN** 用户尝试删除 INBOX
- **THEN** 系统拒绝并提示 INBOX 不可删除

### Requirement: 层级与命名空间
系统 SHALL 通过 IMAP `NAMESPACE`（RFC 2342）获取 personal/other-users/shared 命名空间的前缀与层级分隔符，缺失时回退从 LIST 响应读取分隔符。系统 MUST NOT 硬编码分隔符，路径拼接 MUST 使用发现到的分隔符与前缀。【P0】

#### Scenario: 通过 NAMESPACE 取分隔符
- **WHEN** 账户连接后
- **THEN** 系统经 NAMESPACE 获取分隔符（如 `/`、`.`）与命名空间前缀用于路径拼接

#### Scenario: 回退 LIST 分隔符
- **WHEN** 服务端不支持 NAMESPACE
- **THEN** 系统从 LIST 响应中的分隔符字段获取层级分隔符

#### Scenario: 不同分隔符服务端
- **WHEN** 服务端使用非 `/` 的分隔符（如 `.`）
- **THEN** 系统正确按该分隔符解析与拼接层级，不产生错误层级

### Requirement: 特殊文件夹识别与创建
系统 SHALL 用 `LIST RETURN (SPECIAL-USE)`（RFC 6154 + LIST-EXTENDED）识别 `\Sent`/`\Drafts`/`\Trash`/`\Junk`/`\Archive`/`\All`/`\Flagged` 特殊文件夹（INBOX 经 NAMESPACE/LIST 识别）。支持 `CREATE-SPECIAL-USE` 时 SHALL 以 `CREATE name (USE (\X))` 创建；声明失败 MUST 不创建并报错。特殊文件夹缺失时 MUST 允许用户手动指定，再回退本地创建。发送/存草稿/删除/归档动作 MUST 绑定到对应特殊文件夹。【P0】

#### Scenario: 自动识别特殊文件夹
- **WHEN** 账户首次同步且服务端声明 SPECIAL-USE
- **THEN** 系统识别 Sent/Drafts/Trash/Junk/Archive 并绑定相应动作

#### Scenario: 缺失时手动指定
- **WHEN** 服务端未声明某特殊用途
- **THEN** 系统允许用户手动指定一个现有文件夹充当该特殊用途

#### Scenario: 缺失时本地创建
- **WHEN** 既无声明也未手动指定且账户为 POP3/本地类
- **THEN** 系统在本地创建对应特殊文件夹（如本地草稿/已发送）

#### Scenario: 创建特殊用途失败
- **WHEN** 服务端不支持 CREATE-SPECIAL-USE 而用户尝试按特殊用途创建
- **THEN** 系统报错且不创建半成品文件夹

### Requirement: 文件夹订阅与同步范围
系统 SHALL 支持文件夹订阅/取消订阅（SUBSCRIBE/UNSUBSCRIBE），并提供"仅同步已订阅文件夹"与"同步全部"两种范围模式。默认 SHALL 同步已订阅集合 + INBOX + 特殊文件夹。【P0】

#### Scenario: 仅同步已订阅
- **WHEN** 用户选择"仅同步已订阅文件夹"
- **THEN** 系统仅对订阅集合 + INBOX + 特殊夹做后台同步

#### Scenario: 取消订阅不删数据
- **WHEN** 用户取消订阅某文件夹
- **THEN** 该文件夹退出后台同步并从默认视图隐藏，本地已缓存内容保留

### Requirement: 邮件在文件夹间移动
系统 SHALL 支持将邮件移动/复制到目标文件夹，移动优先使用 IMAP `MOVE`（RFC 6851），服务端不支持时回退 `COPY` + 标 `\Deleted` + `EXPUNGE`（UIDPLUS 下用 `UID EXPUNGE` 精确删除避免误删）。【P0】

#### Scenario: 使用 MOVE 移动
- **WHEN** 服务端支持 MOVE 且用户移动邮件
- **THEN** 系统以 MOVE 原子移动，本地与服务端一致

#### Scenario: 回退 COPY+EXPUNGE
- **WHEN** 服务端不支持 MOVE
- **THEN** 系统以 COPY + 标删 + UID EXPUNGE 实现移动，仅删除被移动的邮件

### Requirement: 配额展示
系统 SHALL 通过 `GETQUOTAROOT`（RFC 9208）发现邮箱所属 quota root 并展示 STORAGE 已用/上限（账户级或 INBOX quota root）。写操作（APPEND/COPY/MOVE）遇 `OVERQUOTA` 时 MUST 向用户明确提示超额。【P0】

#### Scenario: 展示存储配额
- **WHEN** 账户支持 QUOTA
- **THEN** 系统展示该账户的已用/上限存储

#### Scenario: 超额提示
- **WHEN** 写操作触发 OVERQUOTA 响应
- **THEN** 系统提示存储已满及建议（清理/扩容），不静默失败

### Requirement: Gmail 标签模型适配
系统 SHALL 在检测到 `X-GM-EXT-1` 能力时按 Gmail 标签语义处理：用 `X-GM-LABELS` 读取邮件多标签，"移动到文件夹"映射为"移除当前标签 + 添加目标标签"、"归档"映射为移除 INBOX 标签；对一封邮件出现在多个文件夹的情形 MUST 去重显示并展示其所属标签。【P1】

#### Scenario: 移动即改标签
- **WHEN** Gmail 账户用户将邮件移动到某文件夹
- **THEN** 系统移除原标签并添加目标标签，而非物理搬移

#### Scenario: 归档移除 INBOX 标签
- **WHEN** 用户对 Gmail 邮件执行归档
- **THEN** 系统移除其 INBOX 标签，邮件仍存于 All Mail

#### Scenario: 多标签去重显示
- **WHEN** 一封 Gmail 邮件带多个标签因而出现在多个文件夹
- **THEN** 系统在聚合视图中去重为一条并展示其所属标签

### Requirement: 统一文件夹（跨账户聚合）
系统 SHALL 提供统一文件夹，将各账户的同类特殊文件夹（收件箱/已发送/草稿/垃圾）聚合为单一视图。新增账户时其特殊文件夹 MUST 自动并入对应统一文件夹的聚合范围。【P1】

#### Scenario: 统一收件箱聚合
- **WHEN** 存在多个账户
- **THEN** 统一收件箱聚合各账户 INBOX 内容，标识每封所属账户

#### Scenario: 新账户自动并入
- **WHEN** 用户新增一个账户
- **THEN** 其特殊文件夹自动纳入对应统一文件夹，无需手动配置

### Requirement: 本地文件夹
系统 SHALL 提供不映射服务端的纯本地文件夹（本地账户），用于本地归档、离线草稿与跨账户移动暂存。本地文件夹数据 MUST 持久化于本地且不参与服务端同步。【P1】

#### Scenario: 创建本地文件夹
- **WHEN** 用户在本地文件夹区创建文件夹
- **THEN** 该文件夹仅存于本地，不在任何服务端创建

#### Scenario: 归档到本地
- **WHEN** 用户将服务端邮件移动到本地归档文件夹
- **THEN** 邮件复制保存到本地，可选从服务端删除以释放空间

### Requirement: 邮件归档
系统 SHALL 提供归档动作：标准 IMAP 移动到 `\Archive` 特殊文件夹；Gmail 账户移除 INBOX 标签；可选归档到本地文件夹（Foxmail 式本地备份）。【P1】

#### Scenario: 标准归档到 Archive
- **WHEN** 用户对支持 \Archive 的账户邮件执行归档
- **THEN** 邮件移动到 Archive 文件夹

#### Scenario: 无 Archive 的归档回退
- **WHEN** 账户无 Archive 文件夹
- **THEN** 系统提示创建 Archive 或归档到本地文件夹

### Requirement: 虚拟/智能文件夹
系统 SHALL 支持虚拟文件夹（保存的搜索）：按用户定义的查询条件跨一个或多个真实文件夹（可跨账户）动态聚合，不物理存储邮件。虚拟文件夹定义 MUST 本地持久化（标识、范围 folder 列表、查询条件、是否在线搜索）。智能文件夹为按特殊夹类型自动维护聚合范围的虚拟文件夹子类。【P2】

#### Scenario: 创建保存的搜索
- **WHEN** 用户将一组搜索条件保存为虚拟文件夹
- **THEN** 系统持久化其定义，点击时按条件动态聚合匹配邮件

#### Scenario: 跨账户虚拟聚合
- **WHEN** 虚拟文件夹范围包含多个账户的文件夹
- **THEN** 系统聚合所有范围内匹配邮件，标识来源

#### Scenario: 范围随账户变化维护
- **WHEN** 新增账户且其特殊夹属于某智能文件夹类型
- **THEN** 系统自动将该特殊夹并入对应智能文件夹范围

### Requirement: 标签系统
系统 SHALL 提供带颜色的标签（多对多，一封邮件可多标签）。对 Gmail 用 `X-GM-LABELS`，对支持 IMAP 自定义关键字的服务端用 keyword 实现，均不支持时用本地标签。【P2】

#### Scenario: 打多个彩色标签
- **WHEN** 用户给一封邮件打多个标签
- **THEN** 邮件同时关联这些标签，列表以对应颜色展示

#### Scenario: 标签后端适配
- **WHEN** 账户为非 Gmail 且支持自定义关键字
- **THEN** 系统以 IMAP keyword 持久化标签；不支持时退化为本地标签
