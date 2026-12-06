## ADDED Requirements

### Requirement: 临时邮箱服务接入与配置
系统 SHALL 支持接入基于 cloudflare_temp_email 的临时邮箱服务，配置项包括 Worker API 域名(`WORKER_DOMAIN`)、邮箱域名(`EMAIL_DOMAIN`)与 Admin 密码。Admin 密码属敏感凭据 MUST 经安全存储（见 `security-privacy`，不明文落库）。保存配置前 MUST 校验 Worker API 连通性。【P2】

#### Scenario: 配置临时邮箱服务
- **WHEN** 用户填入 Worker 域名、邮箱域名与 Admin 密码并保存
- **THEN** 系统校验 Worker API 可达后保存配置，Admin 密码写入安全存储，临时邮箱功能变为可用

#### Scenario: Worker API 与邮箱域名分离
- **WHEN** 配置 Cloudflare 临时邮箱
- **THEN** 系统 MUST 允许 Worker API 域名与邮箱地址域名不同
- **AND** 当前验证配置为 Worker API `cf-mail-api.example.com`、邮箱域名 `cf-mail.example.com`

#### Scenario: 服务不可达
- **WHEN** Worker 域名不可达或返回非预期响应
- **THEN** 系统保存失败并提示连通性错误，不启用临时邮箱功能

#### Scenario: 未配置时禁用
- **WHEN** 未配置临时邮箱服务
- **THEN** 临时邮箱相关入口显示为未启用，不发起任何请求

### Requirement: 创建临时邮箱地址
系统 SHALL 支持在已配置的 `EMAIL_DOMAIN` 下创建临时邮箱地址，支持随机前缀与自定义前缀。创建成功后 MUST 获取并安全保存该地址对应的访问凭据（用户 JWT token），用于后续收信。同名地址已存在时 MUST 给出明确提示而非静默失败。【P2】

#### Scenario: 创建随机临时地址
- **WHEN** 用户点击"新建临时邮箱"且不指定前缀
- **THEN** 系统经 Worker API 在 `EMAIL_DOMAIN` 下创建随机前缀地址，返回地址与访问凭据并纳入管理列表

#### Scenario: 创建返回 JWT 后立即入 keyring
- **WHEN** Worker 的 `POST /api/new_address` 返回地址级 `jwt`
- **THEN** 系统 MUST 将该 `jwt` 作为该临时地址的访问凭据写入安全存储
- **AND** 后续拉取邮件 MUST 优先使用已保存的 `jwt`，不得依赖再次密码登录

#### Scenario: 创建自定义前缀地址
- **WHEN** 用户指定前缀（如 `test123`）创建
- **THEN** 系统创建 `test123@<EMAIL_DOMAIN>`，凭据安全保存

#### Scenario: 前缀已被占用
- **WHEN** 自定义前缀对应地址已存在
- **THEN** 系统提示该地址已存在并建议更换前缀，不覆盖已有地址

#### Scenario: 创建失败
- **WHEN** Worker API 因鉴权失败或网络错误未能创建
- **THEN** 系统提示创建失败与原因，不在列表中留下无效条目

### Requirement: 临时邮箱列表与管理
系统 SHALL 集中管理已创建的临时邮箱地址：列表展示地址、创建时间、收件数、已发送数、最新邮件摘要，支持复制地址、删除地址、Pin 地址为本地 `TempEmail` 账户。列表 MUST 合并新版 `temp_addresses`、历史 `TempEmail` 账号以及 Admin `/admin/address` 可见的云端地址；为降低读取次数，地址列表 SHOULD 按 `updated_at` 分页读取，并用一次 `/admin/mails` 聚合最新邮件摘要。缺少本地地址级 JWT 的云端地址 MUST 在用户打开、读取、回复、发送或 Pin 地址时通过 `/admin/show_password/:id` 延迟换取地址 JWT 并写入安全存储，不得预先批量读取所有 JWT。删除地址 MUST 同时清除其本地缓存邮件与安全存储的访问凭据。【P2】

#### Scenario: 查看与复制地址
- **WHEN** 用户打开临时邮箱管理界面
- **THEN** 系统列出本地已创建地址、历史 `TempEmail` 账号和 Admin 云端地址，可一键复制任一地址到剪贴板
- **AND** 对缺少本地地址 JWT 的云端项展示只读/需重新登录状态

#### Scenario: 删除临时地址
- **WHEN** 用户删除某临时地址
- **THEN** 系统（在服务端支持时调用 Admin API 删除）并清除该地址的本地缓存邮件与凭据，列表不再展示

#### Scenario: 凭据失效
- **WHEN** 某临时地址的访问凭据失效或被服务端清理
- **THEN** 系统标记该地址为失效并提示重新创建，不反复无效轮询

### Requirement: 临时邮箱收信与验证码提取
系统 SHALL 通过用户 API 拉取临时邮箱收到的邮件，支持手动刷新与可配置周期轮询（临时邮箱无 IMAP IDLE，MUST 用轮询）。系统 SHOULD 自动识别并高亮邮件中的验证码（数字/字母数字验证码常见模式），便于一键复制。【P2】

#### Scenario: 拉取临时邮箱邮件
- **WHEN** 用户打开某临时邮箱或触发刷新
- **THEN** 系统经用户 API 拉取该地址收件并展示发件人、主题、正文

#### Scenario: 地址密码登录被禁用
- **WHEN** Worker 配置 `enableAddressPassword=false` 或 `/api/address_login` 返回密码登录禁用
- **THEN** 系统 MUST 使用创建地址时保存的地址级 `jwt` 拉取邮件
- **AND** 邮件列表请求 MUST 带分页参数以满足 Worker API 要求

#### Scenario: 周期轮询新邮件
- **WHEN** 用户停留在某临时邮箱视图
- **THEN** 系统按可配置周期轮询新邮件，收到后即时展示，无邮件时不打扰

#### Scenario: 验证码识别
- **WHEN** 收到的邮件正文含可识别的验证码
- **THEN** 系统高亮该验证码并提供一键复制

#### Scenario: 轮询失败降级
- **WHEN** 轮询请求因网络或服务端错误失败
- **THEN** 系统保留上次已拉取邮件，提示刷新失败并按退避重试，不清空已有邮件

### Requirement: 临时邮箱详情、发送与已发送
系统 SHALL 在临时邮箱工作区提供接近正式邮箱的收件、详情、回复和已发送体验。读取详情 MUST 使用地址级 JWT 调用 `GET /api/mail/:id`；发送/回复 MUST 使用 `POST /api/send_mail`，若远端发送通道未配置、余额不足或限流，系统 MUST 返回明确错误并保留当前草稿；已发送 MUST 使用 `GET /api/sendbox` 展示，不得伪造发送成功。【P2】

#### Scenario: 读取临时邮件详情
- **WHEN** 用户点击临时邮箱收件列表中的邮件
- **THEN** 系统经 `GET /api/mail/:id` 拉取详情，展示发件人、主题、正文和验证码

#### Scenario: 使用临时邮箱回复
- **WHEN** 用户在临时邮件详情中点击回复并发送
- **THEN** 系统经 `POST /api/send_mail` 使用该临时地址 JWT 发送邮件
- **AND** 发送动作必须由用户显式点击触发

#### Scenario: 发送通道未启用
- **WHEN** Worker 未配置 Resend/SMTP/Cloudflare Email Send API 或远端返回限流/余额错误
- **THEN** 系统展示结构化错误，不把邮件标记为已发送

#### Scenario: 查看临时邮箱已发送
- **WHEN** 用户打开临时邮箱已发送视图
- **THEN** 系统经 `GET /api/sendbox` 展示真实远端 sendbox 记录

### Requirement: 临时邮箱与主界面集成
系统 SHALL 将临时邮箱作为独立的账户类别在界面中呈现（与常规 IMAP/POP3 账户区分），默认 MUST NOT 混入常规统一收件箱，避免一次性临时邮件污染主收件流；用户 MAY 选择将某临时邮箱纳入聚合视图。【P2】

#### Scenario: 临时邮箱独立分区
- **WHEN** 用户已创建临时邮箱
- **THEN** 临时邮箱在侧栏以独立分区展示，不默认出现在常规统一收件箱

#### Scenario: 可选纳入聚合
- **WHEN** 用户将某封临时邮件 pin 到正式库
- **THEN** 系统复制/提升该邮件为正式本地信封，进入统一收件箱并标识为临时邮箱来源
- **AND** 未 pin 的临时邮件仍只留在临时邮箱分区

### Requirement: 临时邮箱生命周期与隐私
系统 SHALL 将临时邮箱视为一次性、用完即弃资源：默认不长期同步、不建立长期本地归档，地址删除即清理。临时邮箱凭据与服务配置 MUST 与常规账户凭据同等受安全存储保护，且其邮件 MUST NOT 进入需长期保留的常规备份流程。【P2】

#### Scenario: 用完即弃
- **WHEN** 用户删除某临时邮箱
- **THEN** 该地址相关的本地数据与凭据被清理，不残留可读邮件

#### Scenario: 临时邮件不进长期归档
- **WHEN** 系统执行常规备份/归档
- **THEN** 临时邮箱的邮件默认不纳入长期归档范围
