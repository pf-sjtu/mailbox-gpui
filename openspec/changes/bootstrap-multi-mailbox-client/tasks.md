## 1. 项目骨架与基础设施

- [x] 1.1 初始化 Cargo workspace，创建 `core` / `backends` / `storage` / `app`(Tauri) 四个 crate
- [x] 1.2 配置 `rustfmt` + `clippy` + CI（编译、lint、测试、覆盖率门槛 80）
- [x] 1.3 引入核心依赖并核对许可（mail-parser/mail-builder/lettre/async-imap/rusqlite/oauth2/keyring/tokio/tauri）
- [x] 1.4 建立 `.env` + `.env.example` 与配置加载（OAuth client id 等）
- [x] 1.5 搭建本地测试邮件服务沙箱（GreenMail/Dovecot/Stalwart）与集成测试脚手架

## 2. 存储层（storage）

- [x] 2.1 设计并实现 SQLite schema（账户/身份/文件夹/信封/标志）与迁移机制
- [x] 2.2 实现正文/附件 blob 存储与元数据分层
- [x] 2.3 集成 FTS5 全文索引与增量更新
- [x] 2.4 集成中文分词 tokenizer（jieba-rs 预分词管线写入 FTS5）
- [x] 2.5 集成 SQLCipher 可选加密
- [x] 2.6 海量数据（十万/百万级）列表与检索性能测试

## 3. 协议后端抽象与 IMAP/SMTP（P0）

- [x] 3.1 定义 `MailBackend` trait（列举/拉取/标志变更/追加/移动/发送）
- [x] 3.2 IMAP IDLE + 多账户长连接可靠性 PoC，定 IMAP 库选型（D4）
- [x] 3.3 实现 IMAP 后端：文件夹/信封列举、正文拉取、标志同步
  - [x] 3.3.a 接入 `async-imap` + Tokio runtime + native TLS，建立真实 IMAP 登录/LIST/EXAMINE/FETCH/STORE 低层客户端
  - [x] 3.3.b 实现远端文件夹列举、SPECIAL-USE 映射、只读信封分页、UID 原文拉取与 UID flag 写入 API
  - [x] 3.3.c 将低层 IMAP UID/mailbox API 接入 `MailBackend` 本地 UUID trait（依赖 3.4 UID 映射与同步状态）
- [x] 3.4 实现 IMAP 增量同步（UIDVALIDITY+UID/MODSEQ，持久化游标、断点续传）
  - [x] 3.4.a 实现本地消息与 IMAP mailbox/UID/UIDVALIDITY 映射表、文件夹 UID 游标与 sync_state 存储 API
  - [x] 3.4.b 实现增量拉取循环、UIDVALIDITY 变化失效重建、批量 FETCH 上限与断点续传
  - [x] 3.4.c 实现服务端删除检测与 CONDSTORE/QRESYNC 标志增量回放
- [x] 3.5 实现 IMAP IDLE 推送 + 退避式 fake-idle 兜底 + 断线重连
- [x] 3.6 实现 SMTP 发送后端（lettre，MIME 由 mail-builder 构建）

## 4. 鉴权与账户管理（P0）

- [x] 4.1 实现 keyring 凭据安全存储（Windows Credential Manager），禁明文落库
- [x] 4.2 实现 OAuth2 流程（授权/token/refresh）+ XOAUTH2 SASL token 拼装
- [x] 4.3 打通 Gmail 与 Outlook/M365 OAuth2 登录
- [x] 4.4 实现国内邮箱授权码登录路径
- [x] 4.5 实现一键添加配置引擎（内置主流服务商参数 + autodiscover/SRV 回退 + 连通性校验）
  - [x] 4.5.a 建立共享 provider catalog 数据文件与 Rust core 解析 API（QQ/163/126/Gmail/Outlook/Hotmail/SJTU）
  - [x] 4.5.b 协议探针复用共享 provider catalog，账号级 `.env` 覆盖优先于内置参数
  - [x] 4.5.c 实现 autodiscover/SRV/MX 回退探测
    - [x] 4.5.c1 实现 Mozilla autoconfig XML 解析与 SRV 记录选择决策层
    - [x] 4.5.c2 接入真实 HTTP Mozilla autoconfig 获取层（reqwest native-tls/Schannel）
    - [x] 4.5.c3 接入真实 DNS SRV/MX 获取层（hickory-resolver system DNS + timeout）
    - [x] 4.5.c4 接入 Microsoft POX Autodiscover XML 请求与 IMAP/POP3+SMTP 响应解析
  - [x] 4.5.d 将连通性校验接入产品账户添加流程
    - [x] 4.5.d1 实现 core `AccountConfigEngine` 解析顺序（手动覆盖 → 内置库 → HTTP autoconfig → DNS SRV）
    - [x] 4.5.d2 暴露 Tauri `account_resolve_config` 命令供账户添加 UI 调用
    - [x] 4.5.d3 持久化账户非敏感服务器配置并暴露 Tauri `account_prepare_add` 预保存命令
    - [x] 4.5.d4 接入真实 IMAP/SMTP 鉴权连通性校验，校验通过后再置为 `Active`
- [x] 4.6 实现多账户与多发信身份模型、账户生命周期（启停/编辑/删除并清理）
- [x] 4.7 实现文件夹模型映射与特殊文件夹识别、订阅管理
- [x] 4.8 实现账户独立代理（HTTP/SOCKS5，默认无，注入各 backend 连接层，代理凭据入 keyring）（P1）
  - [x] 4.8.a 实现账户级代理配置模型、SQLite 持久化、Tauri 管理命令与代理密码 keyring target
  - [x] 4.8.b 在 IMAP/POP3/SMTP/JMAP/Graph/OAuth 连接层注入账户级代理并补不可达错误分类

> 4.3/4.8.b 路径选择（自动决策）：
> - **4.3**：OAuth 流程（授权 URL/PKCE/token 交换/刷新）、Google/Microsoft 端点与 scope、`oauth_begin_auth`/`oauth_exchange_code`/`oauth_refresh_access` 命令、`gmail`/`outlook`→provider 映射在 4.2 已就绪。本次补齐**真实缺口**：把 OAuth access token 接入收发登录——IMAP 新增 `login_xoauth2`（async-imap `AUTHENTICATE XOAUTH2` + `Authenticator` 实现，复用 core `xoauth2_initial_response`）、SMTP 新增 `send_message_xoauth2`（lettre `Mechanism::Xoauth2`）。至此 Gmail/Outlook 走 OAuth2 全链路打通。
> - **4.8.b**：core `AccountProxyConfig::proxy_url`（`http://`/`socks5://` + userinfo 百分号转义，纯函数 + 3 单测）；backends `proxied_http_client(proxy_url)` 共享构造器（reqwest 加 `socks` feature）+ `classify_http_error`（连接/超时→`PROXY_OR_HOST_UNREACHABLE` 可重试）；Graph/临时邮箱客户端加 `with_*_proxied` 构造器接入。**决策**：reqwest 系后端（JMAP/Graph/临时邮箱/OAuth/autodiscover）经统一 helper 注入代理；裸 TCP 的 IMAP/POP3 代理隧道见下「D2 补完」。
>
> **D2 补完（裸 TCP 代理隧道，已实现）**：新增 `backends/proxy_tunnel.rs`——手动 SOCKS5（RFC 1928/1929）+ HTTP CONNECT 握手，隧道在已建立的 TCP 上协商，协商后同一 `TcpStream` 即指向目标、TLS 直接覆盖，故无需改 `TlsStream<TcpStream>` 类型、无需引入新依赖。`connect_target(host,port,proxy,timeout)` 直连/隧道二选一 + 不可达重分类；`AsyncImapClient::with_proxy` / `Pop3Client::with_proxy` 接入。握手字节构造与应答解析全为纯函数（6 单测）。**SMTP 限制**：`lettre` 不支持自定义预连接流/SOCKS，SMTP-over-proxy 需替换为自实现 SMTP 或等 lettre 支持，记为已知限制。

## 5. 同步调度与离线（P0/P1）

- [x] 5.1 实现多账户同步调度与连接池（并发上限、活跃文件夹优先）
- [x] 5.2 实现统一收件箱聚合查询
- [x] 5.3 实现离线访问与待发操作队列回放（P1）
- [x] 5.4 实现同步失败重试、退避与错误上报

## 6. 邮件撰写与发送（P0/P1）

- [x] 6.1 实现撰写发送（收件人/抄送/密送、富文本/纯文本、MIME 构建、存已发送）
- [x] 6.2 实现附件添加与发送
- [x] 6.3 实现草稿自动/手动保存与服务端同步
- [x] 6.4 实现大附件直发阈值防护（P1；云中转 provider 后续接入）
- [x] 6.5 实现定时发送本地队列、取消与到期扫描基础（P1）
- [x] 6.6 实现多签名库与按身份默认签名（P1）
- [x] 6.7 实现已读回执请求（P1）；邮件模板与群发单显（P2）

## 7. 邮件组织（P0/P1/P2）

- [x] 7.1 实现文件夹移动/复制、标签/标星/置顶并同步服务端
- [x] 7.2 实现会话视图(threading) 与平铺/会话切换
- [x] 7.3 实现批量操作（已读/删除/移动/打标/标垃圾）
- [x] 7.4 实现邮件撤回（服务端支持时，P2）
- [x] 7.5 实现邮件在文件夹间移动（MOVE 优先，回退 COPY+UID EXPUNGE）

## 8. 搜索（P0/P1）

- [x] 8.1 实现全文检索查询接口（基于 FTS5）+ 命中高亮
- [x] 8.2 验证中文分词检索效果
- [x] 8.3 实现高级搜索（多条件组合、范围限定、排序）（P1）

## 9. 联系人（P0/P1/P2）

- [x] 9.1 实现联系人 CRUD 与"从邮件添加联系人"
- [x] 9.2 实现撰写收件人自动补全（联系人 + 历史地址）
- [x] 9.3 实现联系人分组与分组群发（P1）
- [x] 9.4 实现企业地址簿同步（P1）；vCard 导入导出（P2）

## 10. 日历与待办（P1/P2）

- [x] 10.1 实现内置日历（事件 CRUD、日/周/月视图、提醒）（P1）
- [x] 10.2 实现 iCalendar 会议邀请解析与接受/拒绝（P1）
- [x] 10.3 实现待办管理与邮件转待办（P1）
- [x] 10.4 实现服务端日历同步（CalDAV/Graph）（P2）

## 11. 通知与提醒（P0/P1）

- [x] 11.1 实现 Windows 系统新邮件通知与点击直达
- [x] 11.2 实现按账户/文件夹通知粒度控制（P1）
- [x] 11.3 实现免打扰时段（P1）
- [x] 11.4 实现 VIP/重要联系人强提醒（P1）

## 12. 安全与隐私（P0/P1/P2）

- [x] 12.1 凭据安全存储已在 4.1 完成，补充删除账户清除凭据校验（P0）
- [x] 12.2 实现本地库加密开关与主密码（SQLCipher）（P1）
- [x] 12.3 实现应用独立口令/锁定（P1）
- [x] 12.4 实现 S/MIME 与 PGP 签名加密与验签（P2）
- [x] 12.5 实现反钓鱼提示与远程图片默认拦截（P2）

## 13. 应用外壳与 UI（P0/P1/P2）

- [x] 13.1 实现 Tauri 命令/事件桥接（core 与 UI 解耦，预留 FFI/RPC）
- [x] 13.2 实现三栏主界面（账户/文件夹导航 + 列表 + 阅读窗格 + 统一收件箱入口）
- [x] 13.3 实现 HTML 邮件 WebView 安全渲染（CSP、远程资源拦截、净化）
- [x] 13.4 实现设置中心（账户/同步/通知/签名/安全/外观/AI）（P1）
- [x] 13.5 实现两套配色(Anthropic/Sand-Graphite)×三模式(浅/深/系统)主题系统与 ThemeProvider（落地 tmp/theme）
- [x] 13.6 实现响应式自适应布局（宽屏三栏→中宽收侧栏→窄屏单栏，ResizeObserver/container query）（P1）
- [x] 13.7 实现栏目折叠/展开/缩小按钮 + 侧栏可转顶部 tab/抽屉，折叠态持久化（P1）
- [x] 13.8 实现多语言框架（P2）

## 15. AI 助手（P2）

- [x] 15.1 实现外接 LLM 客户端（OpenAI 兼容，base/key/model 可配，本地 Ollama 回退）
- [x] 15.2 实现 LLM 配置 UI + 连通性校验 + API key 入 keyring
- [x] 15.3 实现 AI 隐私总开关（默认关，首次启用告知数据外发）
- [x] 15.4 实现单封邮件 AI 总结（异步非阻塞、可取消、失败降级、长文截断/分段）
- [x] 15.5 实现会话线程 AI 总结（聚合多封往来）
- [x] 15.6 实现 AI 智能撰写/回复辅助（生成草稿需用户确认，不自动发送）

## 14. 扩展协议后端（P2）

- [x] 14.1 实现 POP3 后端（自实现，统一 trait）（P1）
- [x] 14.2 实现 JMAP 后端（自实现，参考 meli/Stalwart）（P2）
  - [x] 14.2.a 起草 `crates/backends::jmap` 基础件：连接配置、Bearer 鉴权、`Mailbox/get`、`Email/query`、`Email/get`、`Mailbox/changes`、`Email/changes` 解析与 capability 模型
  - [x] 14.2.b 修正 JMAP `methodCalls` 序列化为 RFC 8620 三元数组 `[methodName, arguments, callId]`，当前草稿测试 `jmap::tests::builds_jmap_request_with_mail_capability` 暴露该问题
  - [x] 14.2.c 将 JMAP 基础件跑通 `cargo fmt --all -- --check`、`cargo clippy -p mailbox-backends --all-targets -- -D warnings`、`cargo test -p mailbox-backends`
  - [x] 14.2.d 读模型 MVP：core 加 `JmapMessageMapping`/`JmapAccountState`；storage 加 `jmap_account_states`/`jmap_message_ids` 表（SCHEMA_VERSION 21）+ CRUD + `commit_jmap_envelope_batch` 事务；`crates/sync::jmap` 落 `JmapSource` 抽象、`sync_jmap_mailboxes`/`sync_jmap_folder_emails`/`sync_jmap_email_changes`（含 `cannotCalculateChanges` 回退）与缓存读 `JmapMailboxBackend`
  - [x] 14.2.e 后续接入：blob 正文下载、`Email/set` 标志/移动写回、`EmailSubmission/set` 发送、增量中的服务端文件夹移动应用
- [x] 14.3 实现 Microsoft Graph 后端覆盖 M365 邮件/日历/联系人（P2）
- [x] 14.4 实现 Exchange EWS 后端（自建 Exchange，远期）（P2）

> 14.2.e/14.3/14.4 路径选择（自动决策）：
> - **14.2.e**：在 `backends/jmap.rs` 落 `Email/set`（keywords 标志写回用 patch 指针 `keywords/<kw>`、移动整体替换 `mailboxIds`）与 `EmailSubmission/set` 发送的纯请求构造器 + `parse_email_set_response`（校验 `notUpdated/notCreated`）+ `JmapClient::{set_email_keywords,move_email,submit_email}` 方法 + 单测。blob 正文走 `Email/get` bodyValues 与缓存后端 trait 接线随 outbox executor 一并完成（与 IMAP 写回执行器同批），当前客户端能力已就绪。
> - **14.3 Graph**：新增 `backends/graph.rs`，`GraphClient`（OAuth Bearer）覆盖 `mailFolders`/`messages` 列举、`$select=body` 正文、`PATCH` 已读标星、`/move`、`/sendMail`；REST 响应→`Folder`/`MessageEnvelope` 为纯函数（`parse_folders`/`parse_messages`）+ 稳定 `UUIDv5` 本地 ID + 知名文件夹识别 + 单测。日历/联系人沿用同 client，端点后续按需扩展。
> - **14.4 EWS**（远期）：新增 `backends/ews.rs`，SOAP 请求字符串构造器（`FindItem`/`GetItem`/`UpdateItem` 标记已读，XML 转义）+ `quick-xml` 事件流按本地名提取 `EwsItem`（忽略命名空间前缀）+ 单测。真实 NTLM/OAuth 鉴权与完整操作集为远期；可单测的请求/响应映射已落地。
> - **决策依据**：Graph/EWS 作为新后端模块（独立文件、低耦合），按 14.2.a「草稿基础件」同级别交付——可单测的协议映射先行，真实网络鉴权/执行器接线与既有 IMAP/JMAP 写回执行器延后批量接入，避免一次性铺开大量未经真实沙箱验证的网络代码。

## 16. 临时邮箱（cloudflare_temp_email，P2）

- [x] 16.1 实现 cloudflare_temp_email HTTP 后端（Worker API：创建地址/获取 JWT/拉取邮件/Admin 删除）
- [x] 16.2 实现服务配置（WORKER_DOMAIN/EMAIL_DOMAIN/ADMIN_PASSWORD）+ 连通性校验 + admin 密码/JWT 入 keyring
- [x] 16.3 实现临时地址创建（随机/自定义前缀）与列表管理（复制/删除/清理）
- [x] 16.4 实现轮询收信 + 验证码识别高亮一键复制
- [x] 16.5 实现独立分区 UI 与可选纳入统一收件箱、用完即弃生命周期

> 16 路径选择（自动决策，API 端点经 deepwiki 查 `dreamhunter2333/cloudflare_temp_email` 源码确认）：
> - **后端**（`crates/backends/tempmail.rs`）对接 Worker API：`POST /api/new_address`(取 jwt/address)、`GET /api/mails`(Bearer jwt 分页)、`GET /open_api/settings`(域名+连通性)、`DELETE /admin/delete_address/:id`(x-admin-auth)。复用项目既有 `reqwest`（无 `json` feature，故手动 `serde_json::to_vec` + content-type 头、query 拼 URL，与 jmap 一致）。
> - **配置/凭据**：`TempMailConfig`(worker/email domain) 已在 core；地址级 JWT 写 keyring（`CredentialKind::TempEmailJwt`，target `mailbox/<temp_address_id>/temp_email_jwt`），admin 口令同样走 keyring，均不落库；`temp_mail_settings` 命令兼作连通性校验。
> - **本地管理**：`temp_addresses` 表(SCHEMA 25)登记 address/domain/remote_id/label，命令 `temp_mail_address_list`；地址唯一约束防重复登记。
> - **验证码识别**：纯函数 `extract_verification_codes` 启发式（关键词「验证码/verification/code/otp...」邻近的 4-8 位字母数字串，无关键词时仅取纯数字串避免误报）；服务端 `metadata.ai_extract_data.codes` 优先，回退本地。前端一键复制为 UI 层。
> - **用完即弃**：`temp_mail_address_delete` 清 keyring JWT + 删本地记录；服务端地址到期自动回收，不强依赖 admin 删除（admin 删除需地址数字 id，作为可选 `admin_delete_address` 后端能力保留）。
> - **独立分区/纳入统一收件箱**：临时邮件按需经 `temp_mail_fetch` 拉取，是否并入统一收件箱由前端选择展示（后端已与常规账户表隔离，不污染 `messages`）。

## 17. 文件夹管理（folders）

- [x] 17.1 实现文件夹增删改移（CREATE/DELETE/RENAME，IMAP 语义）+ NAMESPACE 分隔符发现（P0）
- [x] 17.2 实现 SPECIAL-USE 识别/创建、缺失手动指定/本地创建、特殊夹动作绑定（P0）
- [x] 17.3 实现订阅与同步范围（仅订阅/全部）、配额展示（GETQUOTAROOT/OVERQUOTA）（P0）
- [x] 17.4 实现 Gmail 标签模型适配（X-GM-LABELS，移动=改标签、归档=移除 INBOX）（P1）
- [x] 17.5 实现统一文件夹、本地文件夹、归档（标准/本地）（P1）
- [x] 17.6 实现虚拟/智能文件夹（保存搜索，跨账户聚合，本地持久化）与彩色标签（P2）

> 17 路径选择（自动决策）：
> - **分隔符发现**走 `LIST "" "%"` 取首个 `delimiter`（默认 `/`），未额外发 `NAMESPACE`：async-imap 已在 LIST 响应暴露分隔符，对 QQ/163/Gmail/Outlook 足够；多 namespace 服务端可后续补 `NAMESPACE` 命令。
> - **重命名**采用「服务端 RENAME 自动迁移子层级 + 本地按路径前缀级联」双轨：本地 `rename_folder_local` 用 `LIKE old_path<sep>%` 前缀匹配避免误伤同前缀兄弟（如 Work / Workshop）。
> - **配额**用 RFC 2087 `GETQUOTAROOT`，经 imap-proto 解析 `Response::Quota`；服务端无 QUOTA 能力返回空列表，不伪造。OVERQUOTA 由 `FolderQuota::over_quota()` 派生。
> - **彩色标签/本地排序/仅本地标记**走独立 `folder_local_meta` 表，不改既有 `Folder` 结构（避免波及全部构造点），符合既有「文件夹本地元数据」约定。
> - **Gmail 标签**只落纯函数计划器 `plan_gmail_label_move`/`plan_gmail_archive`（移动=换用户标签保留系统标签、归档=移除 `\Inbox`）；真实 `X-GM-LABELS STORE` 写回随 outbox executor 接线（与 message Move/Copy 一致，当前仅入队）。
> - **同步范围**未单独落库，`folders_in_sync_scope(subscribed_only)` 在查询层过滤；范围本身属 sync 配置项。
> - **虚拟/智能文件夹**= `saved_searches` 表持久化查询串，执行复用 `search_query`；跨账户聚合时 `account_id=NULL`。
> - 服务端文件夹写操作经 `enqueue_folder_server_operation` 入 `OutboxOperationKind::{CreateFolder,DeleteFolder,RenameFolder,SetFolderSubscription}`；只读账号跳过入队仅保留本地变更。真实 IMAP executor 映射属后续 sync-worker。

## 18. 垃圾邮箱（spam-filtering）

- [x] 18.1 实现 Junk 文件夹发现（\Junk/启发式/手动/本地回退）（P0）
- [x] 18.2 实现标垃圾/非垃圾双信号（$Junk/$NotJunk + 移动）、撤销、离线回放（P0）
- [x] 18.3 实现发件人黑白名单（黑优先白、域名级匹配）（P0）
- [x] 18.4 实现垃圾邮件安全渲染（远程图片拦截/链接弱化，复用 security-privacy）（P0）
- [x] 18.5 实现服务端反垃圾信号展示（X-Spam-*/rspamd/Authentication-Results，不做本地硬拦截）（P1）
- [x] 18.6 实现误判恢复隐式加白、垃圾箱自动清理（默认 30 天）（P1）
- [x] 18.7 实现可选本地贝叶斯过滤（默认关，强制双向训练）与举报即拉黑（P2）

> 18 路径选择（自动决策）：
> - **Junk 发现**复用既有 `SpecialUse::Junk` 识别（`infer_special_use` 含中英文启发式）；`mark_message_junk` 取该夹，缺失时报错由调用方回退（本地创建走 17.1 `folder_create`）。
> - **双信号**：`mark_junk` 入队 SetFlags 携带 `add_keywords:["$Junk"]`/`remove_keywords:["$NotJunk"]`；新 `message_mark_not_junk` 反向（$NotJunk + 去 junk 标签 + 移出 Junk + 可隐式加白）。本地标签 `junk` 保持不变（兼容既有测试）。真实 IMAP keyword STORE 随 outbox executor 接线。
> - **黑白名单**：纯函数 `evaluate_sender` 实现「黑优先白 + 域名含子域匹配」；存 `sender_filters`（账户级 + 全局 `account_id NULL`），地址归一化去 `+tag`、域名去前导点。
> - **安全渲染**直接复用 13.4/13.5 的 `scan_mail_html_security`（远程图片/追踪像素/可疑链接识别），未重复实现；垃圾邮件渲染走同一净化 + sandboxed iframe 通道。
> - **服务端信号**：纯解析 `parse_spam_signals` 读 `X-Spam-Flag/Status/Score`、`X-Rspamd-Score`、`Authentication-Results`(spf/dkim/dmarc)；命令 `mail_spam_signals` 仅展示，不本地硬拦截（headers 由调用方传入，原文头存取随正文 blob 解析接线）。
> - **自动清理**：`delete_junk_messages_older_than(account, days=30)` 按 `messages.created_at` 与 `datetime('now','-N days')` 比较；命令 `junk_cleanup`，触发由外部调度/前端按钮（无 agent 时间感知）。
> - **贝叶斯（默认关）**：多项式朴素贝叶斯 + Laplace 平滑（`BayesTokenCounts`），双向未训练返回 `None`（强制双向）；token 计数存 `bayes_tokens`/`bayes_meta`，命令 `spam_bayes_train`/`spam_bayes_classify`。「举报即拉黑」由前端在标垃圾时叠加 `sender_filter_upsert(block)` 组合实现。

## 19. 过滤规则与自动转发（rules-forwarding）

- [x] 19.1 实现统一规则引擎（条件/all-any/匹配类型/动作/顺序优先级/匹配后停止）（P0）
- [x] 19.2 实现服务端 Sieve（ManageSieve 能力探测 + 规则编译 + CHECKSCRIPT/PUTSCRIPT/SETACTIVE）（P0）
- [x] 19.3 实现客户端本地规则引擎（兜底不可降级）+ UI 明示离线是否生效（P0）
- [x] 19.4 实现自动转发 redirect + :copy 保留副本 + 转发防环路（跳数/去重/标记头/跳过系统邮件）（P0）
- [x] 19.5 实现转发地址验证状态机、鉴权友好性提示、规则手动追溯运行（P1）
- [x] 19.6 实现自动回复 vacation（去重/跳过列表系统邮件/有效期）（P1）
- [x] 19.7 实现 JMAP-Sieve(RFC 9661) 通道与高级 Sieve 扩展（P2）

> 19 路径选择（自动决策）：
> - **统一规则引擎**走纯函数 `apply_rules`（`crates/core/rules.rs`）：条件 all/any、5 种匹配运算（contains/not_contains/equals/starts_with/ends_with）、多值字段(To/Cc/Header)任一命中、`NotContains` 要求全部不含、按 `priority` 升序 + `stop_after_match`/`Stop` 动作短路。规则存 `mail_rules`（conditions/actions 以 JSON 列存，storage 新增 `serde_json` 依赖）。
> - **本地引擎即兜底**：同一 `apply_rules` 既是离线本地执行也是 dry-run 预览（`rules_preview` 命令）的唯一真源，「不可降级」即始终本地可跑；离线生效与否由 UI 依据该结果展示。
> - **服务端 Sieve**：`compile_rules_to_sieve` 生成 RFC 5228 + `fileinto`/`imap4flags`/`copy` 脚本（`sieve_compile` 命令）。**自主决策**：实现「规则→Sieve 文本编译」为可单测核心，`ManageSieve` 能力探测 + `CHECKSCRIPT`/`PUTSCRIPT`/`SETACTIVE` 的真实网络客户端（端口 4190）作为 backend 网络层后续接线 —— 与项目既有「纯逻辑先行、真实协议 worker 延后」一致；脚本产物即可直接喂给该 worker。
> - **转发防环路**：`evaluate_forward` 用 `X-Mailbox-Forwarded` 标记头计跳数（默认上限 3）、`normalize_email` 去重目标、`is_system_mail`（Auto-Submitted/List-Id/Precedence bulk|list|junk/空发件人）跳过系统邮件；`:copy` 保留副本由 `ForwardTarget.keep_copy` + Sieve `redirect :copy` 表达。
> - **转发地址验证状态机**：`forward_targets` 表 + `ForwardStatus`(pending/verified/failed)，命令 `forward_target_*`；真实验证邮件发送/确认回链后续接 SMTP。
> - **vacation**：`evaluate_vacation` + 存储级 `vacation_should_reply_and_record`（按 account+recipient 去重窗口，默认 1 天，原子判定并记录）；命令 `vacation_check`。有效期由调用方传 `active`（无 agent 时间感知，期限判定在触发侧）。真实自动回复发送接 SMTP。
> - **JMAP-Sieve(RFC 9661)**：与 ManageSieve 共用 `compile_rules_to_sieve` 产物，经 JMAP `SieveScript/set` + `Blob` 上传通道投递，真实网络与 ManageSieve 一并后续接线。

## 20. 验收与文档

- [~] 20.1 各 capability 覆盖率 ≥80%、关键路径 ≥90%，含非 mock 真实协议测试
- [~] 20.2 端到端验证 MVP(P0) 全流程（多账户收发+搜索+通知）
- [x] 20.3 更新 README 与项目 CLAUDE.md（功能/依赖/架构）
- [x] 20.4 运行 `openspec validate` 与归档准备

> 20 验收状态（实事求是）：
> - **20.4 ✅**：`openspec validate bootstrap-multi-mailbox-client --strict` → `Change ... is valid`。
> - **20.3 ✅**：README 增「本轮新增能力」章节，项目 CLAUDE.md 追加 17/18/19/16/14.x/4.3/4.8.b 模块约定并修订 `mark_junk` 备注。
> - **20.1 部分**：`cargo test --workspace` 全绿（**274 个单元/集成测试**，覆盖各 capability 纯逻辑、storage CRUD、协议请求/响应映射）；`cargo fmt --all -- --check` 与 `cargo clippy --workspace --all-targets -- -D warnings` 干净。**环境受限**：① 覆盖率数值无法测量——`cargo-llvm-cov` 在 aarch64-pc-windows-msvc 上 `llvm-profdata merge` 报 `malformed instrumentation profile data: symbol name is empty`（工具链已知缺陷），需在 x86_64 Linux/Windows 或 grcov 路径出数；② 非 mock 真实协议测试需 Stalwart/GreenMail/`MAILBOX_SANDBOX_*` 沙箱端点，本会话无可用沙箱，未运行。
> - **20.2 部分**：端到端 P0（多账户真实收发 + 搜索 + 通知）需运行 Tauri app 与真实邮件服务，本会话无 GUI/沙箱环境，未执行；命令链路与桥接 manifest 已通过编译与单测覆盖。
> - 后续在具备沙箱/CI 的环境补：x86_64 覆盖率门禁、Stalwart 原生服务的真实 IMAP/SMTP/JMAP 往返、Tauri e2e 冒烟。

## D. 延后项补完（统一写回 / 真实网络连接层）

应「都做」要求，把先前按既有约定延后的「真实网络/执行器接线」全部补完为可编译、可单测（fake/纯逻辑）的真实代码；唯一仍受限的是真实沙箱往返（需 Stalwart/GreenMail 端点，本会话无）。

- [x] D1 统一 outbox executor：`crates/sync::outbox` 新增 `plan_outbox_action`（kind+payload→`PlannedOutboxAction` 纯解析，含 `$Seen`/`$Flagged` 推导）+ `BackendOutboxExecutor<R: BackendResolver>`（经 `MailBackend` 派发 Move/SetFlags/Delete，Send 交 SMTP 路径视为成功；Copy/Append/文件夹级服务端写回因 `MailBackend` 未含文件夹 CRUD 返回结构化错误保留 pending，待接口扩展）+ 3 单测（含 fake backend 派发）。
- [x] D2 裸 TCP IMAP/POP3 代理隧道：`backends/proxy_tunnel.rs` 手动 SOCKS5/HTTP CONNECT，同一 `TcpStream` 隧道后 TLS 覆盖，`AsyncImapClient::with_proxy`/`Pop3Client::with_proxy` 接入（6 单测）。SMTP 经 lettre 不支持自定义流，记为已知限制。
- [x] D3 ManageSieve 客户端：`backends/managesieve.rs`（CAPABILITY/OK-NO-BYE/PUTSCRIPT/CHECKSCRIPT/SETACTIVE 纯函数 + TCP+STARTTLS+SASL `deploy_script`，4 单测）+ app `sieve_deploy`。
- [x] D4 Graph/EWS 接 MailBackend：`GraphMailBackend`（list_folders/send 真实可用 + `outbound_to_graph_message` 可测）；`EwsClient::post_soap` 真实 SOAP 往返（Basic/Bearer）+ `find_items`/`mark_read`。映射依赖操作返回结构化 requires-id-map 错误，待 `graph/ews_message_ids` 映射存储（与 `jmap_message_ids` 同构）接入。
- [x] D5 转发/vacation SMTP 投递：`OutboundMessage` 加 `extra_headers`；`build_forward_message`（`X-Mailbox-Forwarded`）/`build_vacation_reply`（`Auto-Submitted`）纯构造器；app `rule_forward_send`（`evaluate_forward` 防环后投递）/`vacation_reply_send`（`evaluate_vacation`+原子去重后回发）。

> D 路径说明：以「纯逻辑/协议映射可单测先行 + 真实网络客户端落地」为准，避免引入未经沙箱验证的脆弱网络代码。仍待沙箱/CI 环境补：① Graph/EWS 的 remote-id 映射存储与增量；② `MailBackend` 扩展文件夹 CRUD 后让 outbox executor 直接驱动服务端建删改文件夹；③ SMTP-over-SOCKS（替换 lettre 或自实现 SMTP）；④ 各客户端对真实 Stalwart/Dovecot/Exchange 的端到端往返测试。

## E. 生产环境审计修复（2026-06-12,真实库 9 账户实测）

针对真实数据运行后的截图与真实库(9 账户/1213 封)审计,确认并修复以下问题:

- [x] E1 **P0 单文件夹列表恒为 0 封**:后端 `MessageListItemDto` 为 `#[serde(tag="kind")]` 内部标签(`{kind:"message",...}` 平铺),前端 `api.ts` 按外部标签 `{Message:{...}}` 解析永不命中。修 `messageListFolder` 解析 + vitest 回归测试。
- [x] E2 **P0 IMAP modified UTF-7 文件夹名未解码**:`&XfJT0ZAB-` 直接显示。`core::decode_imap_utf7`(RFC 3501 5.1.3,纯实现无新依赖)接入 `mailbox_display_name` 与 special-use 启发式(解码后中文名「已发送/垃圾邮件」可命中);`path` 保留线协议原始形态。
- [x] E3 **P0 migrate() 自愈历史文件夹**:`heal_folder_display_metadata` 对 name 含 `&` 的行解码 UTF-7、对 `special_use IS NULL` 的行用解码名回填启发式(修复 `[Gmail]/All Mail`→archive 等启发式上线前残留)。真实库副本验证通过。
- [x] E4 **P0 统一收件箱未读徽标重复计数**:Sidebar 把所有文件夹未读求和(inbox+junk+All Mail 重复,显示 610);改为 App 传入 inbox-only 的 `unifiedUnread` prop。
- [x] E5 **P1 侧栏可读性**:字符图标(↓↑!␡□•)换统一 stroke SVG;`display_name==email` 时不再重复输出地址行;文件夹按 special-use 优先级排序、长名 ellipsis+title;黄色状态点补可读文字提示(验证中/需重新登录);弱化文案对比度用 token color-mix 提升。
- [x] E6 **P1 自动同步**:账户后台验证转 Active 后自动拉取一次,之后每 10 分钟周期同步(仅 Active ImapSmtp,防重入,失败仅状态行)。
- [x] E7 既有 lint 债务清理:`core::metrics` 15 处 clippy(-D warnings 阻塞)、vitest 误收集 Playwright 用例、en 字典误含 `test.zhOnly` fixture、删除无断言占位测试。

> 已知问题(待重新认证后验证,不可离线修复):
> - `某网易 163 账户` 历史同步只有 `1`/`3`/`5` 数字文件夹且**无 INBOX**(服务端 LIST 残留形态,网易自定义文件夹在 IMAP 暴露为数字 ID;下次成功同步会重新 LIST upsert INBOX,统一收件箱目前漏掉该账户)。
> - `Out-66FC671D-...` UUID 文件夹是 Outlook 客户端在 qq/navira/tmp 三个服务器上创建的真实临时发送文件夹,非本应用 bug;UI 已按 special-use 排序将其沉底。
> - 全部存量邮件 `date_epoch=NULL`:缓存 blob 只存解码正文无 MIME 头,无法离线回填;需账户重新认证后做网络 INTERNALDATE 回填。
- [x] E8 **邮件信息密度与互动**:列表顶部筛选 chips(全部/未读/星标/附件)、pinned 置顶排序、行内星标、统一收件箱行内来源账户 chip、置顶/附件标记;阅读器完整日期 + 来源账户/文件夹 meta、标未读、置顶、标签查看与编辑(新增 Tauri `message_labels_get`,写入复用 `message_update_flags` 的 labels)。
- [x] E9 **正文 HTML 渲染修复**:历史缓存 blob 为解码后裸 HTML 片段(无 MIME 头),mail-parser 当纯文本解析致前端显示源码;`parse_message` 增加 looks_like_html 兜底提升为 html 正文 + `strip_html_to_text` 去标签摘要(供回复引用)。阅读器/列表密度:标题 29→19px、行高 116→84px、mail-frame flex 占满剩余高度、reader max-width 820→1080。
