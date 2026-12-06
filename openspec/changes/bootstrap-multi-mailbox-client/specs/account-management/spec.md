## ADDED Requirements

### Requirement: 一键添加账户（预置配置匹配）
系统 SHALL 提供一键添加邮箱账户能力：用户仅输入邮箱地址（及鉴权凭据），系统 MUST 首先以邮箱域名精确匹配内置配置库推断服务商、协议与服务器参数（IMAP/POP3/SMTP 主机、端口、加密方式）。内置配置库 MUST 覆盖主流服务商（网易 163/126/yeah、QQ/腾讯企业邮、Gmail、Outlook/M365、阿里、139 等），匹配命中时 MUST 不发起任何网络探测即可填充全部服务器参数。【P0】

#### Scenario: 已知服务商精确命中
- **WHEN** 用户输入 `user@163.com` 并提供凭据
- **THEN** 系统从内置库直接填入 163 的 IMAP（`imap.163.com:993` SSL）与 SMTP（`smtp.163.com:465` SSL）参数
- **AND** 不触发 autodiscover/SRV/MX 探测，配置耗时 ≤ 100ms

#### Scenario: 子域名与别名归一化
- **WHEN** 用户输入的域名是已知服务商的别名或子域（如企业邮自定义域指向腾讯/网易企业邮 MX）
- **THEN** 系统按归一化映射命中对应预置参数；无法归一化时进入自动探测流程

#### Scenario: 内置库版本与可更新
- **WHEN** 内置配置库需要新增或修正某服务商参数
- **THEN** 配置库 MUST 以可独立更新的数据文件（非硬编码）形式提供，更新后无需重新编译核心逻辑

### Requirement: Autodiscover 与 SRV 自动探测
当邮箱域名未命中内置配置库时，系统 SHALL 按固定优先级自动探测服务器配置：依次尝试 Mozilla autoconfig（`autoconfig.<domain>/mail/config-v1.1.xml` 及 ISPDB `autoconfig.thunderbird.net`）、DNS SRV 记录（`_imaps._tcp`/`_imap._tcp`/`_submission._tcp`/`_pop3s._tcp`）、Microsoft Autodiscover（`autodiscover.<domain>`，仅在 SRV 与 autoconfig 失败时）。每项探测 MUST 设置 ≤ 5 秒超时，整体探测 MUST 在 ≤ 15 秒内收敛。【P1】

#### Scenario: SRV 记录命中
- **WHEN** 域名无内置配置但存在 `_imaps._tcp.<domain>` SRV 记录
- **THEN** 系统采用 SRV 返回的主机与端口（优先 SSL/TLS 端口），并以 STARTTLS/SSL 顺序校验连通性

#### Scenario: autoconfig XML 命中
- **WHEN** SRV 缺失但 `autoconfig.<domain>` 返回有效 autoconfig XML
- **THEN** 系统解析 XML 中的 incoming/outgoing 服务器、端口、socketType、authentication 并填充配置

#### Scenario: 所有探测超时或失败回退手动
- **WHEN** autoconfig、SRV、Autodiscover 三类探测均超时或返回无效结果
- **THEN** 系统在总耗时 ≤ 15 秒内停止探测并提示用户手动输入服务器参数，错误信息区分「探测超时」与「无可用记录」

#### Scenario: 探测结果安全校验
- **WHEN** 探测返回的服务器主机域名与用户邮箱域名不同源（潜在劫持）
- **THEN** 系统 MUST 在保存前向用户明示该主机来源与差异并要求确认，不得静默采用

### Requirement: 配置连通性校验
系统 SHALL 在保存账户前实际连接 IMAP/POP3 与 SMTP 服务器验证鉴权与收发可达性。校验 MUST 分别报告收件与发件结果，且对每类连接 MUST 设置 ≤ 30 秒超时。失败时 MUST 返回可区分的错误分类（DNS 解析失败/连接被拒/TLS 证书错误/鉴权失败/超时）。【P0】

#### Scenario: 收发均通过
- **WHEN** 账户参数填写完成并提交，IMAP 与 SMTP 均鉴权成功
- **THEN** 系统标记账户为可用并保存配置

#### Scenario: 仅发件失败
- **WHEN** IMAP 鉴权成功但 SMTP 因端口被封锁连接失败
- **THEN** 系统提示账户可收不可发，并定位到 SMTP 配置项供用户修正，IMAP 配置保留

#### Scenario: 公司邮箱仅允许自发自收校验
- **WHEN** 账户策略为 `read_only=true`、`allow_write_tests=false` 且 `allow_self_send_tests=true`
- **THEN** 系统 MAY 执行只读收信校验和收件人为自身的发信通道校验
- **AND** 系统 MUST 拒绝对外收件人、删除、标记、移动、归档等其他服务端写操作

#### Scenario: TLS 证书不可信
- **WHEN** 服务器证书过期、自签名或主机名不匹配
- **THEN** 系统拒绝静默接受，向用户展示证书指纹与具体问题，由用户显式选择是否信任（默认不信任）

### Requirement: OAuth2 授权登录
系统 SHALL 支持 OAuth2 授权登录（Gmail、Outlook/M365），采用 Authorization Code + PKCE 流程，回调 MUST 走本地回环（loopback `127.0.0.1` 随机端口）或自定义 scheme，禁用隐式流。access/refresh token MUST 经安全存储（见 `security-privacy`），禁止明文落库。授权请求 MUST 申请收发所需最小 scope（Gmail 邮件读写 + 发送；Microsoft Graph Mail.ReadWrite + Mail.Send + offline_access）。【P0】

#### Scenario: OAuth2 授权登录 Gmail
- **WHEN** 用户选择以 OAuth2 登录 Gmail
- **THEN** 系统打开系统浏览器的 Google 授权页，用户授权后经本地回环回调获取 access/refresh token 并安全存储，账户进入可用状态

#### Scenario: 用户拒绝授权
- **WHEN** 用户在授权页点击拒绝或关闭授权窗口
- **THEN** 系统捕获 `access_denied` 或回调超时（≤ 5 分钟），不创建账户并提示授权未完成，允许重试

#### Scenario: scope 不足
- **WHEN** 返回的 token 缺少发送或读写所需 scope
- **THEN** 系统检测 scope 缺失，提示需要的权限项并引导用户重新授权，不以不完整权限创建账户

#### Scenario: PKCE / state 校验失败
- **WHEN** 回调返回的 `state` 与发起请求不一致或 PKCE 校验失败
- **THEN** 系统判定为潜在 CSRF/中间人攻击，丢弃该回调并报错，不交换 token

### Requirement: OAuth2 Token 自动续期与失效处理
系统 SHALL 在 access token 过期前或收到 401/invalid_token 时使用 refresh token 自动续期，对用户透明。续期 MUST 串行化（同一账户并发请求共享单次刷新，避免刷新风暴）。refresh token 失效（被撤销/过期/账户改密）时，系统 MUST 将账户标记为「需重新授权」并暂停其同步，不得反复无效重试。【P0】

#### Scenario: access token 过期自动续期
- **WHEN** 同步或收发时检测到 access token 过期
- **THEN** 系统使用 refresh token 续期并以新 token 重试原操作，对用户无感

#### Scenario: 并发请求共享刷新
- **WHEN** 多个并发同步任务同时遭遇 token 过期
- **THEN** 系统仅发起一次 refresh，其余任务等待该结果复用新 token，不产生重复刷新请求

#### Scenario: refresh token 失效
- **WHEN** refresh 请求返回 `invalid_grant`（token 被撤销或过期）
- **THEN** 系统停止重试，将账户标记为需重新授权并在 UI 上以可操作入口提示用户重新登录

### Requirement: 服务商授权码鉴权
系统 SHALL 支持以服务商授权码（QQ/163/126/139 等）作为 IMAP/POP3/SMTP 的鉴权密码完成登录。系统 MUST 针对要求授权码的服务商在 UI 中明示「此处填授权码而非登录密码」并提供获取授权码的帮助链接。【P0】

#### Scenario: 授权码登录国内邮箱
- **WHEN** 用户为 QQ 邮箱选择授权码方式并输入授权码
- **THEN** 系统以授权码作为 IMAP/SMTP 密码完成鉴权并安全存储

#### Scenario: 校友邮箱服务端口覆盖
- **WHEN** 用户配置 `user@alumni.example.com`
- **THEN** 系统 MUST 支持账户级覆盖 IMAP/SMTP host、port、security 与 username
- **AND** 当前验证配置为 IMAP `mail.alumni.example.com:993` SSL、SMTP `mail.alumni.example.com:465` SSL

#### Scenario: 误填登录密码
- **WHEN** 用户在需授权码的服务商处填入登录密码导致鉴权失败
- **THEN** 系统识别该服务商的授权码要求，提示「请改用授权码」并附获取指引，而非仅报通用鉴权失败

#### Scenario: 网易设备数上限提示
- **WHEN** 网易邮箱授权码因默认设备数上限被拒绝
- **THEN** 系统识别该错误并明确提示用户该服务商存在设备数限制及处理建议，区别于密码错误

### Requirement: 多账户管理
系统 SHALL 支持管理多个邮箱账户，账户数量 MUST 不设人为上限（不绑定设备数）。每个账户 MUST 独立维护其连接、同步游标与本地缓存，单个账户的异常 MUST 不影响其他账户的同步与可用性。【P0】

#### Scenario: 添加多个账户
- **WHEN** 用户已添加一个账户并继续添加第二个不同服务商账户
- **THEN** 两个账户并存，各自独立同步，账户列表分别展示

#### Scenario: 单账户故障隔离
- **WHEN** 某账户因鉴权失效进入异常状态
- **THEN** 其余账户继续正常同步与收发，UI 仅在该故障账户上标记异常

#### Scenario: 重复添加同一账户
- **WHEN** 用户尝试添加一个已存在的邮箱地址（同协议）
- **THEN** 系统检测重复并提示已存在，提供「编辑现有账户」入口而非创建副本

### Requirement: 发信身份与签名绑定
系统 SHALL 支持在每个账户内配置多个发信身份(identity)，每个身份 MUST 可独立设置显示名、回复地址(Reply-To)、关联签名。撰写邮件时系统 MUST 允许选择身份，所选身份 MUST 联动发件人显示名、Reply-To 与签名。账户 MUST 指定一个默认身份。【P0】

#### Scenario: 账户内多身份发信
- **WHEN** 用户在一个账户下配置了多个发信身份并撰写邮件
- **THEN** 用户可选择以任一身份发送，发件人显示名、Reply-To 与签名随所选身份变化

#### Scenario: 默认身份回退
- **WHEN** 用户未显式选择身份即发送
- **THEN** 系统以该账户默认身份发送

#### Scenario: 删除身份的引用处理
- **WHEN** 用户删除某个仍被默认设置或草稿引用的身份
- **THEN** 系统阻止或回退到默认身份，不产生指向已删除身份的悬空引用

### Requirement: 统一收件箱聚合视图
系统 SHALL 提供统一收件箱，将所有启用账户的收件邮件聚合为单一时间线视图，按邮件日期(Date/INTERNALDATE)倒序排序，并保留按账户/文件夹分别查看的能力。每封邮件 MUST 标识所属账户。聚合列表 MUST 支持分页/虚拟滚动，不一次性加载全部正文。【P0】

#### Scenario: 聚合展示多账户新邮件
- **WHEN** 多个账户均有新邮件
- **THEN** 统一收件箱按日期倒序聚合展示全部新邮件，每封标识所属账户

#### Scenario: 切换到单账户视图
- **WHEN** 用户在账户列表选择某一账户
- **THEN** 视图过滤为仅展示该账户的邮件与文件夹

#### Scenario: 时区与缺失日期排序
- **WHEN** 部分邮件缺失或携带异常 Date 头
- **THEN** 系统以服务端 INTERNALDATE 作为排序回退，统一归一化到本地时区，避免乱序

### Requirement: 统一收件箱跨账户去重
系统 SHALL 对统一收件箱中因抄送/同一邮件投递到多个本地账户而产生的重复邮件进行识别与折叠，去重判据 MUST 基于 Message-ID（辅以发件人+主题+日期的相似度兜底）。折叠后 MUST 仍可展开查看每个副本所属账户。【P1】

#### Scenario: 同一邮件投递到多个账户
- **WHEN** 一封邮件同时发往用户的两个本地账户并各自被同步
- **THEN** 统一收件箱按 Message-ID 折叠为单条目，标识其存在于多个账户

#### Scenario: Message-ID 缺失的兜底
- **WHEN** 邮件缺失 Message-ID 头
- **THEN** 系统以发件人+主题+发送时间窗口相似度作为兜底去重，相似度不足时不折叠（宁可不去重也不误并）

### Requirement: 账户启停与编辑
系统 SHALL 支持账户的启用/停用与编辑配置。停用账户 MUST 停止其后台同步与 IDLE 连接但保留本地数据并仍可查看。编辑服务器参数或鉴权方式后 MUST 重新执行连通性校验。【P1】

#### Scenario: 停用账户暂停同步
- **WHEN** 用户停用某账户
- **THEN** 系统停止该账户的后台同步与 IDLE 连接，本地已缓存邮件仍可查看

#### Scenario: 编辑后重新校验
- **WHEN** 用户修改了账户的 IMAP 主机或鉴权方式
- **THEN** 系统在保存前重新执行连通性校验，校验通过才生效

### Requirement: 账户数据彻底删除
系统 SHALL 在删除账户时彻底清理其全部本地痕迹：SQLite 元数据、正文/附件 blob、FTS5 索引条目、同步游标、keyring 中的凭据(密码/授权码/OAuth token)、缓存文件与该账户的待发队列项。删除 MUST 在事务内完成，部分失败 MUST 可重试至完全清理，删除后统一收件箱 MUST 不再展示其任何邮件。【P1】

#### Scenario: 删除账户清理数据
- **WHEN** 用户确认删除某账户
- **THEN** 系统删除该账户的本地邮件缓存、blob、FTS5 索引、同步游标与 keyring 凭据，统一收件箱不再展示其邮件

#### Scenario: keyring 凭据撤销失败
- **WHEN** 删除过程中 keyring 凭据删除失败（如系统凭据库不可用）
- **THEN** 系统将该账户标记为「待清理」并在下次启动重试，不残留可被读取的凭据于明文配置

#### Scenario: 删除中断的可恢复性
- **WHEN** 删除大量本地缓存过程中应用崩溃
- **THEN** 重启后系统检测到未完成的删除标记并继续清理，不留下半删除的脏数据

### Requirement: 文件夹模型映射
系统 SHALL 将服务端文件夹结构映射到本地账户模型，自动识别特殊用途文件夹（收件箱/已发送/草稿/垃圾/已删除），优先依据 IMAP SPECIAL-USE 标志(\Sent/\Drafts/\Junk/\Trash/\Archive)，缺失时按服务商常见命名启发式识别。系统 MUST 支持文件夹层级展示与订阅/取消订阅。【P1】

#### Scenario: 同步服务端文件夹层级
- **WHEN** 账户首次同步
- **THEN** 系统拉取并展示服务端完整文件夹层级，依据 SPECIAL-USE 标志识别 Sent/Drafts/Trash/Junk/Archive

#### Scenario: SPECIAL-USE 缺失的启发式识别
- **WHEN** 服务端不返回 SPECIAL-USE 标志（如部分国内邮箱）
- **THEN** 系统按常见命名（已发送/Sent、草稿箱/Drafts、垃圾邮件/Junk 等多语言别名）启发式映射特殊文件夹

#### Scenario: 取消订阅文件夹
- **WHEN** 用户取消订阅某个不常用文件夹
- **THEN** 该文件夹不再参与后台同步且从默认视图隐藏，本地已缓存内容保留

### Requirement: 账户独立代理
系统 SHALL 允许为每个账户单独配置网络代理（HTTP/HTTPS/SOCKS5），**默认无代理（直连）**。所配代理 MUST 应用于该账户的全部网络连接（IMAP/POP3/SMTP/JMAP/Graph/OAuth 授权与刷新、附件与大附件传输）；该代理 MUST 仅作用于该账户，不影响其他账户与应用其余网络。代理若需鉴权，其用户名/密码 MUST 经安全存储，不明文落库。【P1】

#### Scenario: 为账户配置 SOCKS5 代理
- **WHEN** 用户为某账户配置 `socks5://127.0.0.1:10808`
- **THEN** 该账户的 IMAP/SMTP/OAuth 等全部连接经此代理建立，其余账户不受影响

#### Scenario: 默认直连
- **WHEN** 用户未为账户配置代理
- **THEN** 该账户所有连接直连，不经任何代理

#### Scenario: 代理不可达
- **WHEN** 账户所配代理服务器不可达或拒绝连接
- **THEN** 系统将该账户同步标记为「代理连接失败」（错误类别区分于鉴权/邮件服务器错误），并按退避重试，不影响其他账户

#### Scenario: 代理隔离
- **WHEN** 账户 A 配置了代理而账户 B 未配置
- **THEN** A 经代理、B 直连，二者互不影响

#### Scenario: 带鉴权的代理
- **WHEN** 用户配置需用户名/密码鉴权的代理
- **THEN** 系统使用该凭据连接代理，凭据经安全存储保存，配置与日志中不含明文
