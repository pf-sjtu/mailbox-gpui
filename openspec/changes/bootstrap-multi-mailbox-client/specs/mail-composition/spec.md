## ADDED Requirements

### Requirement: 邮件撰写界面与收件人处理
系统 SHALL 提供邮件撰写界面，支持收件人(To)/抄送(Cc)/密送(Bcc)、主题、富文本(HTML)与纯文本正文，并按 RFC 5322 规范构建地址头。地址输入 MUST 支持逗号/分号分隔、联系人自动补全、非法地址校验。【P0】

当前阶段 SHALL 将撰写器作为右侧内嵌工作区而非大 modal；空白撰写、回复、回复全部和转发均复用同一工作区状态。发送仍由用户显式点击触发，草稿保存、附件、默认签名、已读回执和 AI 草稿建议入口在该工作区内呈现。

当前 `MessageEnvelope` 只持久化发件人地址，尚未持久化原邮件 To/Cc、Message-ID、References/In-Reply-To 等完整头字段；因此回复全部只能在可取得完整头字段后补全所有原收件人，未取得时 MUST 降级为回复发件人，不得伪造或猜测收件人列表。后续同步层补齐原始头字段后，回复 MUST 写入标准 `In-Reply-To` / `References` 头。

#### Scenario: 多收件人混合输入
- **WHEN** 用户在 To 输入 2 个地址、Cc 输入 1 个地址、Bcc 输入 1 个地址并发送
- **THEN** 系统构建合规 To/Cc 头，且 Bcc 地址 MUST NOT 出现在投递给任一收件人的邮件头中
- **AND** 已发送副本中可保留 Bcc 记录供用户回溯

#### Scenario: 非法收件人地址拦截
- **WHEN** 用户输入不符合 addr-spec 的地址（如缺少 @ 或含非法字符）并尝试发送
- **THEN** 系统阻止发送、定位高亮该地址并提示具体错误，不丢失已填写内容

#### Scenario: 收件人为空的边界
- **WHEN** 用户未填写任何 To/Cc/Bcc 收件人即点击发送
- **THEN** 系统拒绝发送并提示"至少需要一个收件人"

#### Scenario: 国际化地址与显示名编码
- **WHEN** 收件人含非 ASCII 显示名（如中文姓名）或 IDN 域名
- **THEN** 显示名 MUST 按 RFC 2047 编码、域名按需 punycode 处理，确保头部合规

### Requirement: SMTP 发送与 MIME 合规构建
系统 SHALL 经 SMTP（lettre，或对应后端）发送邮件，出站邮件 MUST 经 mail-builder 构建为符合 RFC 5322/2045 的 MIME 报文。纯文本与富文本并存时 MUST 生成 multipart/alternative；含内联资源时 MUST 生成 multipart/related。【P0】

#### Scenario: 富文本邮件生成 multipart/alternative
- **WHEN** 用户以富文本模式撰写并发送
- **THEN** 系统生成 multipart/alternative，同时包含 text/plain 降级版本与 text/html 版本
- **AND** 成功后将邮件追加到"已发送"文件夹并同步服务端

#### Scenario: 头部与编码合规
- **WHEN** 构建邮件
- **THEN** 系统 MUST 设置 Date、Message-ID、From、MIME-Version 等必需头，正文按内容选择 quoted-printable 或 base64 传输编码，字符集统一 UTF-8

#### Scenario: SMTP 鉴权或网络失败
- **WHEN** SMTP 发送因鉴权失败、连接超时或服务端 5xx 拒绝
- **THEN** 系统保留草稿、记录失败原因（含 SMTP 响应码），并提示用户重试，MUST NOT 丢失用户内容

#### Scenario: 发送中途断网的离线排队
- **WHEN** 发送时本地网络不可用
- **THEN** 邮件进入离线待发队列，网络恢复后自动重试发送，重试 MUST 有上限（默认 5 次）与指数退避，超限后转为发送失败提示

### Requirement: 纯文本与富文本降级规则
系统 SHALL 支持纯文本/富文本模式切换，并对富文本→纯文本提供确定性降级。降级 MUST 保留可读语义：链接转为"文本(URL)"、列表转为 - 前缀、段落保留换行、图片转为占位说明。【P0 切换 / P1 智能降级】

#### Scenario: 切换为纯文本模式
- **WHEN** 用户在含格式的富文本正文上切换为纯文本模式
- **THEN** 系统提示格式将丢失并执行降级，发送时仅含 text/plain，不含 HTML 标记

#### Scenario: 富文本自动生成纯文本备选
- **WHEN** 用户以富文本发送但收件人客户端不支持 HTML
- **THEN** multipart/alternative 中的 text/plain 备选 MUST 由降级规则自动生成，保证基本可读

#### Scenario: 粘贴外部富文本的净化
- **WHEN** 用户从浏览器/Word 粘贴含脚本或外部样式的富文本
- **THEN** 系统 MUST 净化 HTML（移除 script/事件属性/危险标签），仅保留白名单格式

### Requirement: 内联图片与 cid 引用
系统 SHALL 支持正文内联图片，内联资源 MUST 以 Content-ID(cid) 在 multipart/related 内引用，HTML 中 `src` 使用 `cid:` 协议而非外链。【P1】

#### Scenario: 插入内联图片发送
- **WHEN** 用户在富文本正文中插入一张本地图片并发送
- **THEN** 图片作为 multipart/related 的一个 part，分配唯一 Content-ID，HTML 中以 `cid:<id>` 引用

#### Scenario: 内联图片与普通附件区分
- **WHEN** 同一封邮件既有内联图片又有作为附件的文件
- **THEN** 内联图片置于 multipart/related，普通附件作为独立 attachment part，二者 MUST NOT 混淆

#### Scenario: 内联资源缺失的容错
- **WHEN** 发送时某内联图片源文件已被删除或不可读
- **THEN** 系统提示该资源缺失并允许用户移除占位或取消发送，不构建出引用悬空的 cid

### Requirement: 普通附件添加与 MIME 类型
系统 SHALL 支持添加普通附件，每个附件 MUST 推断正确的 Content-Type（基于扩展名+魔术字节，未知时回退 application/octet-stream），文件名按 RFC 2231 编码以支持非 ASCII。【P0】

#### Scenario: 添加附件并正确标注类型
- **WHEN** 用户添加一个 PDF 与一个中文名 docx 附件
- **THEN** 各附件作为独立 MIME part，Content-Type 分别为 application/pdf 与对应 docx 类型，中文文件名按 RFC 2231 编码

#### Scenario: 单封附件总量阈值
- **WHEN** 用户添加附件使邮件总大小接近账户/服务端限制（默认提示阈值 25MB，硬上限取服务端 SIZE 能力）
- **THEN** 系统在超过提示阈值时给出警告，超过硬上限时阻止直接发送并建议改用大附件中转

#### Scenario: 危险附件类型提示
- **WHEN** 用户添加可执行类附件（如 .exe/.bat/.scr）
- **THEN** 系统给出安全提示，仍允许用户确认后发送

### Requirement: 大附件云中转
系统 SHALL 对超过服务端大小限制的附件提供云中转：上传至中转存储后在正文插入带有效期的下载链接，替代直接 MIME 内嵌。【P1】

当前阶段不绑定具体云存储 provider；系统 SHALL 先实现大附件直发策略：超过提示阈值时给出 warning，超过直发硬上限时阻止 `compose_send` 直接发送，并允许用户保存草稿以保留正文和附件。真实下载链接生成依赖后续 provider 选择与接入。

#### Scenario: 超限附件转云中转
- **WHEN** 用户添加的附件超过服务端硬上限
- **THEN** 系统提示改用大附件中转，上传成功后在正文插入下载链接并标注有效期

#### Scenario: 未配置中转 provider 时阻止直发
- **WHEN** 用户添加的附件总量超过直发硬上限且尚未配置中转 provider
- **THEN** 系统拒绝直接发送，返回需要大附件中转的错误，并保留草稿保存路径

#### Scenario: 中转上传失败处理
- **WHEN** 大附件上传中转存储失败（网络中断或存储服务报错）
- **THEN** 系统保留草稿与待传附件、提示失败原因并提供重试，不发送残缺链接

#### Scenario: 中转上传进度与取消
- **WHEN** 大附件正在上传且用户点击取消
- **THEN** 系统中止上传、清理已传分片，邮件回到可编辑状态

### Requirement: 草稿自动保存与冲突处理
系统 SHALL 自动保存撰写中的草稿并支持手动保存，自动保存间隔默认 30 秒或在显著变更后触发；草稿 SHALL 同步至服务端草稿文件夹（若协议支持），并处理多端编辑冲突。【P0】

#### Scenario: 定时自动保存
- **WHEN** 用户撰写超过自动保存间隔或关闭撰写窗口
- **THEN** 系统将当前完整内容（收件人/主题/正文/附件引用）保存为草稿，不丢失

#### Scenario: 继续编辑草稿还原
- **WHEN** 用户从草稿文件夹打开一封草稿
- **THEN** 撰写界面还原全部内容供继续编辑，富文本格式与内联资源一并恢复

#### Scenario: 多端草稿冲突
- **WHEN** 同一草稿在另一端被修改导致本地与服务端版本不一致
- **THEN** 系统检测冲突并保留双方版本（不静默覆盖），提示用户选择保留版本或另存为副本

#### Scenario: 自动保存写入失败
- **WHEN** 自动保存因本地存储错误或服务端同步失败而未成功
- **THEN** 系统在界面给出未保存状态指示并在下次间隔重试，避免用户误以为已保存

### Requirement: 定时发送
系统 SHALL 支持定时发送：用户指定将来某时间发送，到点后自动发出，触发精度 MUST 在 ±60 秒内。【P1】

当前阶段先实现本地定时队列：前端 SHALL 调用 `compose_schedule` 保存草稿并记录计划发送时间，`compose_cancel_scheduled` SHALL 在发送前取消任务，storage SHALL 支持查询已到期 pending 任务供后续 worker 触发发送。后台 worker 未接线前，UI 与文档 MUST NOT 声称已经具备服务端离线排程或到点自动发送保障。

#### Scenario: 设置定时发送
- **WHEN** 用户为一封邮件设置在指定将来时间发送
- **THEN** 邮件进入本地定时队列，并返回 `scheduled_send_id` 与草稿 ID
- **AND** 若后台 worker 已接线，到达时间时（误差 ≤60 秒）自动发送并归入已发送

#### Scenario: 查询到期定时任务
- **WHEN** 客户端启动或定时 worker tick 到来
- **THEN** 系统查询 `scheduled_sends` 中已到期且仍为 pending 的任务，作为后续发送执行输入

#### Scenario: 取消定时发送
- **WHEN** 用户在发送时间到达前取消定时
- **THEN** 邮件退回草稿，不再自动发送

#### Scenario: 客户端关闭时的到点行为
- **WHEN** 定时时间到达时客户端处于关闭状态（纯客户端无服务端排程）
- **THEN** 后续 worker 接线后，系统在下次启动时检测到已过期的定时邮件并补发，同时告知用户实际发送时间晚于计划

#### Scenario: 定时时间设置在过去
- **WHEN** 用户设置的定时时间早于当前时间
- **THEN** 系统拒绝该设置并提示选择将来时间，或询问是否立即发送

### Requirement: 多签名库与签名插入
系统 SHALL 支持多签名库，可按账户/身份配置默认签名并在撰写时手动切换，签名支持富文本与纯文本两种呈现。【P1】

当前阶段 SHALL 提供签名库持久化、身份默认签名关联，并在 `compose_send` / `compose_save_draft` / `compose_schedule` 生成出站草稿时自动追加默认签名。撰写中可视化替换区域与回复引用位置策略可在 UI 编辑器落地时继续细化。

#### Scenario: 按身份套用默认签名
- **WHEN** 用户以某身份新建邮件
- **THEN** 该身份的默认签名自动附加到正文末尾（富文本模式插入 HTML 签名，纯文本模式插入纯文本签名）

#### Scenario: 撰写中切换签名
- **WHEN** 用户在撰写中从签名库选择另一个签名
- **THEN** 系统替换原签名区域而不破坏用户正文内容

#### Scenario: 回复时签名位置
- **WHEN** 用户回复邮件且引用了原文
- **THEN** 签名按用户偏好插入在回复正文之后、引用原文之前或之后

### Requirement: 邮件模板与变量替换
系统 SHALL 支持邮件模板（保存常用主题/正文快速套用），模板可含变量占位（如 {{收件人姓名}}/{{日期}}），套用时按上下文替换。【P2】

当前阶段 SHALL 提供本地模板库、模板列表、模板渲染 IPC 和变量替换策略。未知变量保留原占位并返回 unresolved 列表供 UI 提示补全；模板编辑器的可视化插入体验后续在 UI 任务中实现。

#### Scenario: 套用模板预填充
- **WHEN** 用户选择一个已保存模板新建邮件
- **THEN** 撰写界面以模板主题与正文预填充

#### Scenario: 模板变量替换
- **WHEN** 模板含变量占位且上下文可提供对应值
- **THEN** 套用时自动替换为实际值；无法解析的变量保留原占位并提示用户补全

### Requirement: 已读回执与隐私
系统 SHALL 支持请求已读回执（Disposition-Notification-To），并在收到他人回执请求时按用户隐私设置决定是否、如何响应。【P1】

当前阶段 SHALL 在出站 `OutboundMessage` 和 `compose_send` 中支持显式请求回执，并由 SMTP MIME 构建写入 `Disposition-Notification-To`；收到他人回执请求的处理先落隐私策略模型，默认每次询问，不自动发送 MDN。

#### Scenario: 请求已读回执
- **WHEN** 用户撰写时勾选"请求已读回执"并发送
- **THEN** 邮件头包含 Disposition-Notification-To 字段，指向发信身份地址

#### Scenario: 收到回执请求的隐私控制
- **WHEN** 用户阅读一封请求回执的来信
- **THEN** 系统按用户设置（始终发送/始终不发送/每次询问，默认每次询问）处理，MUST NOT 在用户不知情下自动回执

#### Scenario: 回执默认隐私保护
- **WHEN** 用户未显式配置回执策略
- **THEN** 系统默认采用"每次询问"，保护用户阅读行为隐私

### Requirement: 群发单显
系统 SHALL 支持群发单显：每个收件人收到的邮件中仅看到自己为唯一收件人，收件人之间互不可见。【P2】

当前阶段 SHALL 提供群发单显计划展开能力：把 To/Cc/Bcc 中每个收件人拆成独立草稿，每封仅一个 To 且清空 Cc/Bcc。真实批量发送 worker 与逐收件人状态/重试后续单独实现，避免当前阶段误触发批量真实发送。

#### Scenario: 群发单显发送
- **WHEN** 用户对多个收件人启用群发单显发送
- **THEN** 系统为每个收件人分别构建并发送独立邮件，每封 To 仅含该收件人

#### Scenario: 群发单显部分失败
- **WHEN** 群发单显过程中对部分收件人发送失败
- **THEN** 系统记录每个收件人的成功/失败状态，提供对失败项的单独重试，不重复发送已成功项
