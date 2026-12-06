## Context

本设计为 Rust 多邮箱管理桌面客户端的奠基蓝图，技术选型基于对开源社区的实际调研（结论见下）。当前仓库为空，无历史包袱。

**关键约束**：首发仅 Windows；GUI 用 Tauri；全功能 spec 但分阶段实现；目标协议覆盖 IMAP/POP3/SMTP + OAuth2 + Exchange/EWS + JMAP。

**调研结论摘要**：
- Rust 邮件生态中，**解析/构建/SMTP** 极成熟（Stalwart 系 `mail-parser`/`mail-builder` + `lettre`），可直接复用；**IMAP async 客户端**有两条路线（`async-imap` 稳 / `imap-client`+`imap-next` 新且 sans-IO）；**POP3 客户端、JMAP 客户端、Exchange/EWS** 是生态空白。
- 架构最佳范本：Delta Chat 的"Rust core 单点 + 薄绑定（FFI/JSON-RPC）" + Mailspring 的"sync engine 独立进程" + himalaya `email-lib` 的"多协议后端 trait 抽象" + meli 的"SQLite + FTS5 本地缓存与搜索"。
- 许可：参考项目多为 GPL/AGPL（meli/Mailspring/himalaya/Stalwart），**仅借鉴架构、不复制代码**；依赖优先 MIT/Apache-2.0。

## Goals / Non-Goals

**Goals:**
- 建立可演进的 Cargo workspace 架构：core 引擎平台无关、协议层可插拔、UI 解耦。
- 定义覆盖竞品（网易邮箱大师 + Foxmail）全功能的 capability 契约。
- MVP（P0）可独立交付：多账户 IMAP/SMTP 收发 + OAuth2 + 本地存储 + 统一收件箱 + 搜索 + 通知。
- 本地高性能（百万级邮件）与隐私加密作为差异化基线。

**Non-Goals:**
- 首期不做移动端/Mac/Linux（core 保持平台无关以便远期扩展）。
- 首期不做自建 Exchange Server 的完整 EWS（先用 Graph API 覆盖 M365）。
- 不做服务端（纯客户端，依赖既有邮件服务商）。
- 不内置 AI 大模型（增值功能如翻译走在线 API，非本 change 范围）。

## Decisions

### D1: GUI 用 Tauri 2.x（而非 egui/Slint/iced）
HTML 邮件渲染是邮件客户端硬需求，WebView 天然胜任；Tauri 生态成熟、体积远小于 Electron、Rust 后端一体。纯 Rust GUI（egui/Slint/iced）在富文本/HTML 渲染上弱，不适合。**代价**：前端需 Web 技术栈、需做 WebView 安全加固（防 HTML 邮件 XSS/远程追踪）。

### D2: Cargo workspace 多 crate
- `core`：账户模型、同步引擎、调度、领域逻辑（平台无关）。
- `backends`：协议后端实现（imap/pop3/smtp/jmap/ews），实现 core 定义的后端 trait。
- `storage`：SQLite 数据层、FTS5 索引、blob 存储、迁移。
- `app`（Tauri）：命令/事件桥接 + 前端工程。
保持 core 不依赖 Tauri，为远期 FFI/JSON-RPC 多端预留（借鉴 Delta Chat）。

### D3: 协议后端 trait 抽象（借鉴 himalaya email-lib）
定义统一 `MailBackend` trait（列举文件夹/信封、拉取正文、变更标志、追加/移动、发送）。IMAP/SMTP 先行，POP3/JMAP/EWS 后续以同一接口接入。**备选**：直接面向 IMAP 编码——否决，无法满足多协议目标且难演进。

### D4: IMAP 库选型先 PoC 再定
`async-imap`（稳、Delta Chat 在用、IDLE 验证充分）vs `imap-client`/`imap-next`（sans-IO、解耦优雅但较新）。**决策**：先做 IDLE 可靠性 + 多账户长连接 PoC，再固化。倾向 `async-imap` 作为 MVP，保留切换空间。

2026-06-08 沙箱脚手架补充：项目已采用“无 Docker”真实协议测试入口，`.env.example` 定义 `MAILBOX_SANDBOX_*`，`scripts/sandbox_probe.py` 做 IMAP/SMTP banner 探测，`crates/backends/tests/tour_protocol_sandbox.rs` 提供 ignored 集成测试。推荐后端仍是 Stalwart Windows 原生、GreenMail standalone(JRE) 或外部 IMAP+SMTP 沙箱端点。

2026-06-08 IMAP IDLE PoC 补充：MVP 选型定为 `async-imap`，接入时需在 crate 侧关闭默认 async-std 并启用 `runtime-tokio`，TLS 继续走 Windows Schannel/native-tls 路线。backends 先落 `ImapIdlePolicy` 纯调度 PoC：单账户有限 IDLE 连接优先分配给 active folder，其次特殊文件夹，再是订阅文件夹；未分配文件夹回退轮询；默认 10 分钟主动续约，低于 RFC 推荐 29 分钟上限。真实 IMAP LIST/FETCH/IDLE 网络接线分别在 3.3/3.5 完成。

2026-06-08 IMAP 后端实现补充：backends 已接入 `async-imap` 0.11.2（`runtime-tokio`，禁默认 async-std）和 `async-native-tls` native TLS。`AsyncImapClient` 提供真实 TLS 登录、`LIST "*"`, `EXAMINE` + `FETCH (UID FLAGS ENVELOPE)` 信封分页、`UID FETCH BODY.PEEK[]` 原文拉取、`UID STORE +/-FLAGS.SILENT` 标志写入。当前接口以 remote mailbox path + UID 为主；现有 `MailBackend` trait 使用本地 `FolderId/MessageId`，完整适配需等 3.4 建立 UIDVALIDITY/UID 与本地 UUID 的同步映射后完成。

2026-06-08 IMAP 同步存储补充：core 定义 `ImapMessageUid` 与 `ImapFolderState`；storage schema v4 增加 `imap_message_uids`，约束 `(account_id, folder_id, uid_validity, uid)` 唯一且 `message_id` 唯一；storage 提供 `upsert_imap_message_uid`、`message_id_by_imap_uid`、`imap_uid_by_message_id`、`upsert_imap_folder_state`、`imap_folder_state`。这解决本地 UUID 与 IMAP UID 的持久映射；实际增量同步循环和 UIDVALIDITY 失效重建仍在 3.4.b。

2026-06-08 同步编排实现补充：新增 `crates/sync`，依赖 core/backends/storage，避免把同步引擎绑进 Tauri app。`sync_imap_folder_incremental` 通过 `ImapSource` 抽象读取 `EXAMINE` 状态，基于本地 `uid_next` 计算 `UID FETCH` 范围，按 `DEFAULT_IMAP_BATCH_LIMIT=500` 分批拉取新信封，跳过已映射 UID，并用 storage `commit_imap_envelope_batch` 在同一事务提交消息、UID 映射与游标。UIDVALIDITY 变化时从 UID 1 重建映射范围。服务端删除检测、CONDSTORE/QRESYNC 标志增量仍保留为 3.4.c/后续任务。

2026-06-08 IMAP `MailBackend` 适配补充：`crates/sync` 增加 `ImapMailboxBackend`，通过 `Arc<Mutex<MailboxStore>>` 读取本地缓存与 UID 映射，避免 `backends` 反向依赖 storage。该适配器实现 `MailBackend`：`list_folders` / `fetch_envelopes` 读取本地 SQLite 缓存，`fetch_message_body` / `set_flags` 根据 `MessageId` 查 `imap_message_uids` 与 `Folder.path` 后调用低层 UID API。当前只覆盖 IMAP 邮箱读取与标准 flag 同步；APPEND、MOVE、SMTP send 继续由后续 3.6/7.x/17.x 任务实现。

2026-06-08 IMAP 对账补充：低层 `AsyncImapClient` 增加 `UID FETCH (UID FLAGS)` 与可选 CONDSTORE `CHANGEDSINCE` 查询；`reconcile_imap_folder_changes` 先完整拉取 UID/FLAGS 集合发现服务端已删除 UID，并删除对应本地消息与 UID 映射，再在本地和远端均有 `HIGHESTMODSEQ` 且远端更高时触发 `CHANGEDSINCE` flag 回放，最后推进文件夹同步状态。当前 QRESYNC/VANISHED 作为未来高效路径保留：删除检测已由全量 UID 集合比对实现，尚未解析服务器 VANISHED 响应。

2026-06-08 IMAP IDLE 实现补充：`AsyncImapClient::idle_wait_once` 已用 `async-imap` `Session::idle()` 实现单次真实 IDLE wait，收到 `NewData` 返回后由上层退出 IDLE 并触发增量同步；`sync_imap_folder_from_idle_trigger` 把 IDLE/fake-idle 触发桥接到 `sync_imap_folder_incremental`。`ImapIdlePolicy` 扩展了主动续约判断、未分配文件夹 fake-idle 轮询、断线指数退避（1s 起、300s 上限、调用方注入 ±20% jitter）与成功后 reset。当前是 3.5 的基础件，5.1 会把它接入多账户常驻调度与连接池。

2026-06-08 SMTP 后端实现补充：`crates/backends::smtp` 增加 `SmtpClient` / `SmtpBackend`。MIME 由 `mail-builder` 构建 raw message；SMTP 投递由 `lettre` `SmtpTransport::send_raw` 执行，支持 SSL 与 STARTTLS 配置、AUTH 凭据运行期注入、Bcc 只进 envelope 不进邮件头。`SmtpBackend` 实现统一 `MailBackend::send_message`，读取类能力返回 unsupported。附件、已发送副本 APPEND、草稿和离线发送队列仍在 6.x/5.3 继续实现。

### D5: 本地存储 SQLite + FTS5 + blob 三分层（借鉴 meli/Stalwart）
- SQLite 存元数据（信封、标志、文件夹、账户）。
- 正文与附件存 blob（SQLite blob 或文件系统），列表查询不加载正文。
- FTS5 建全文索引；**中文用 jieba-rs 预分词写入与查询归一化**（FTS5 默认不支持中文，必须解决；当前全局禁止 unsafe，避免接入 SQLite C ABI 自定义 tokenizer）。
- 敏感场景启用 SQLCipher 加密。
**备选**：himalaya 的 sled——否决（长期 beta、非桌面海量场景验证不足）。

### D6: 鉴权与凭据
OAuth2 用 `oauth2` crate；XOAUTH2 SASL token 自拼（lettre/async-imap 均不内置）。凭据一律经 `keyring` 存 Windows Credential Manager，禁止明文落库。国内邮箱走授权码路径。

2026-06-08 OAuth2 基础实现补充：core 提供 provider-agnostic 的 Authorization Code + PKCE URL 生成、token exchange、refresh token 与 XOAUTH2 初始响应拼装；`oauth2` crate 关闭默认特性，只用于 PKCE/state 辅助，避免默认 `reqwest/rustls/ring` 在 Windows ARM 上触发 clang/native 构建链。HTTP token 请求复用项目 `reqwest` native-tls 配置。Tauri 暴露 `oauth_begin_auth`、`oauth_exchange_code`、`oauth_refresh_access`，交换/刷新后的 token 只写入 keyring，不返回给前端。

### D7: Exchange/M365 用 Graph API 优先
Rust 无成熟 EWS crate。M365 经 Microsoft Graph API（OAuth2）覆盖邮件/日历/联系人；自建 Exchange 的 EWS SOAP 列为远期。**风险高、roadmap 靠后**。

2026-06-08 本机验证补充：公司邮箱 `exampleuser@example.com` 的自建 Exchange 端点 `mail.example.com:443` 仅公布 NTLM 鉴权，Basic EWS 会返回 `WWW-Authenticate: NTLM`。协议沙箱脚本可用 Python `requests_ntlm` 完成 EWS `GetFolder(inbox)` 与受限自发自收测试；产品实现仍优先 Graph/M365，企业自建 Exchange/EWS 后端继续按 P2/远期推进。公司邮箱策略必须保持 `read_only=true, allow_write_tests=false, allow_self_send_tests=true`，只允许发给自己做通道验证。

### D8: 同步策略
增量同步（IMAP UIDVALIDITY+UID/MODSEQ；JMAP state 游标，持久化断点）+ IMAP IDLE 实时推送 + 退避式 fake-idle 兜底（Delta Chat 范本）+ 离线待发队列回放。

## Risks / Trade-offs

- **OAuth2 各家差异（最高风险）** → MVP 先打通 Gmail + Outlook 两家标准 OAuth2 + 国内授权码；其余服务商配置引擎渐进扩充；`keyring` 在 Windows 上逐项验证。
- **Exchange/EWS、JMAP 生态空白** → 列入后期 roadmap，先用统一后端 trait 占位；M365 走 Graph 而非 EWS 降低成本。
- **中文全文搜索分词** → MVP 即纳入 jieba-rs 预分词管线，避免后期返工（搜索是 P0）。
- **IMAP 多账户长连接稳定性** → 先做 IDLE/连接池 PoC；连接数上限 + 退避重连 + 失败上报。
- **SQLCipher Windows ARM 构建链** → `rusqlite/bundled-sqlcipher-vendored-openssl` 需要完整 Perl 环境构建 vendored OpenSSL；本机使用 MSYS2 `mingw-w64-clang-aarch64-perl`，验证时显式设置 `PERL=MSYS2/clangarm64/bin\perl.exe`。
- **HTML 邮件渲染安全（XSS/远程追踪）** → WebView 强 CSP、默认拦截远程资源、净化 HTML、脚本隔离。
- **许可传染** → 不复制 GPL/AGPL 代码，依赖优先 MIT/Apache-2.0，复用 Stalwart 系库前逐一核对许可。
- **海量邮件性能** → 元数据/正文分层 + 分页 + 索引；以十万/百万级数据集做性能测试。

## Migration Plan

无既有系统迁移（绿地项目）。分阶段交付：

- **阶段一 / P0（MVP）**：workspace 骨架 + IMAP/SMTP 后端 + OAuth2(Gmail/Outlook)+授权码 + SQLite/FTS5 存储 + 多账户与统一收件箱 + 撰写发送 + 基础组织（文件夹/标星/会话/批量/反垃圾）+ 全文搜索（含中文）+ 联系人基础 + 新邮件通知 + 凭据安全存储 + Tauri 三栏 UI。
- **阶段二 / P1**：POP3 后端、过滤规则、大附件中转、定时发送、多签名、回执、日历与待办、企业地址簿、免打扰/VIP、本地库加密、独立口令、高级搜索、设置中心。
- **阶段三 / P2**：JMAP 与 Exchange/Graph 后端、S/MIME 与 PGP、邮件撤回、模板、群发单显、服务端日历同步、反钓鱼、主题/多语言、AI 增值（翻译等）。

回滚策略：各阶段以 feature 分支推进，per-capability 可独立合并/回退。

### D9: 前端 React + Vite（已定）
前端框架定为 **React + Vite + TypeScript**。配色采用 CSS 变量 token 系统（shadcn 风格：`--background`/`--foreground`/`--primary`/`--accent`/`--ring` 等），框架无关，由 React `ThemeProvider` 驱动。提供两套配色（Anthropic 暖陶土 / Sand-Graphite 黑白灰）× 三模式（浅色/深色/跟随系统），交互态（hover/选中/按钮）底色与字色用 `color-mix` + 每模式 `--shade` 自动联动。

### D10: 中文分词 jieba-rs（已定）
全文搜索中文分词定为 **`jieba-rs`**，在索引写入和查询解析前执行预分词，并把 jieba 搜索模式词元、英文词元、中文 1-4 字 N-gram 写入 FTS5 `unicode61` 索引。此方案替代 ICU 与 SQLite 自定义 tokenizer：项目全局 `unsafe_code = "forbid"`，不引入 `fts5_api` C ABI 注册面，后续若确有高亮 offset 或 ranking 需求，再单独评估是否开小范围 unsafe。

### D11: AI 总结走外接 LLM（OpenAI 兼容）
AI 总结/助手统一面向 **OpenAI 兼容接口**（base URL + API key + model 可配置），不绑定特定厂商，可换任意兼容网关（含本地 Ollama 回退）。配置经 `.env`（`MAILBOX_LLM_*`，结构复用自 meeting-sec 的要点提炼配置），API key 入 keyring 安全存储。**隐私优先**：AI 总开关默认关闭，仅用户显式开启后才外发邮件正文，首次启用须告知。调用 MUST 异步非阻塞 + 可取消 + 失败降级（不影响阅读）。属 P2。
**备选**：绑定单一厂商 SDK——否决，丧失可换性与本地回退能力。

### D13: 账户独立代理（每账户隔离）
每个账户 SHALL 可单独配置网络代理（HTTP/HTTPS/SOCKS5），**默认无代理直连**。代理应用在**协议后端的连接建立层**（统一注入到该账户所有 backend 的 TCP/TLS 连接：IMAP/POP3/SMTP/JMAP/Graph + OAuth HTTP 客户端），与账户绑定，互不影响。Rust 侧 SOCKS5/HTTP 代理可经 `tokio-socks` / reqwest proxy / 自建连接器实现；代理鉴权凭据入 keyring。错误归入 `AppError::Network`（细分代理连接失败）。account.proxy_config 入库（仅代理凭据走 keyring）。

### D14: 临时邮箱（cloudflare_temp_email）集成
临时邮箱 SHALL 作为**独立 HTTP 后端**接入（非 IMAP/SMTP）：对接 cloudflare_temp_email 的 Worker API——创建地址获取地址级用户 JWT、轮询收信、读取单封详情、使用远端发送通道发送/回复、读取 sendbox、删除地址。配置 `WORKER_DOMAIN`/`EMAIL_DOMAIN`/`ADMIN_PASSWORD` 持久化到 `~/.config/mailbox/settings.json` 与 keyring，admin password 与各地址 JWT 入 keyring。作为独立账户类别，默认不混入常规统一收件箱；只有用户执行 pin 后才提升为正式本地信封并进入统一收件箱。属 P2。
**备选**：把临时邮箱当普通 IMAP 账户——否决，cloudflare_temp_email 仅提供 HTTP API、且语义为一次性，独立后端更贴合。

2026-06-08 本机验证补充：实际 Worker API 域名为 `cf-mail-api.example.com`，邮箱地址域名为 `cf-mail.example.com`。当前服务返回 `enableAddressPassword=false`，地址密码登录会返回 `Password login is disabled`；因此创建地址时返回的 `jwt` 是后续读取 `/api/mails?limit=...&offset=...` 的关键凭据，必须立即写入 keyring（当前凭据 kind 为 `temp_email_jwt`），不能依赖事后 `/api/address_login`。Admin 列表接口与普通邮件列表接口均要求分页参数。

### D15: 过滤规则与转发——Sieve 双层架构
统一规则模型 →（a）服务端支持 ManageSieve(RFC 5804)/JMAP-Sieve(RFC 9661) 时编译为 Sieve(RFC 5228 + `:copy`/3894、imap4flags/5232、vacation/5230) 推送，**离线也生效、跨设备一致**；（b）否则走客户端本地引擎（兜底，纯本地动作）。**关键风险**：大量国内 IMAP/企业 Exchange 不支持 ManageSieve，本地引擎从兜底变主力——故"能力探测 + 双层降级"为硬约束，本地引擎不可降级，UI 须明示每条规则"离线是否生效"。自动转发强制防环路（跳数上限默认 4 + message-id 去重默认 12h + 转发标记头 + 跳过 Auto-Submitted/List-Id），转发目标走验证状态机（对齐 Gmail）。客户端自身转发不改正文以保 DKIM。

### D16: 垃圾邮件——服务端识别为主，客户端做信号中继
识别主责在服务端（SpamAssassin/rspamd/服务商），客户端核心价值：(1) 标垃圾/非垃圾**双信号**（`$Junk`/`$NotJunk` keyword + 移动 Junk，兼容不同训练机制）；(2) 黑白名单（**黑名单优先白名单**）；(3) 解析展示 `X-Spam-*`/rspamd/`Authentication-Results` 信号但**不做本地硬拦截**；(4) 安全渲染。本地贝叶斯为 P2 可选且必须强制双向训练。Junk 文件夹经 RFC 6154 `\Junk` 识别。

### D17: 文件夹模型——三源统一 + 不硬编码分隔符
folder（物理）/label（Gmail 多对多）/virtual（保存的搜索）抽象为统一"视图源"。分隔符与前缀经 NAMESPACE(RFC 2342) 发现，**禁止硬编码**。特殊文件夹经 `LIST RETURN (SPECIAL-USE)`(RFC 6154) 识别，创建用 CREATE-SPECIAL-USE，缺失则手动指定/本地创建。移动邮件优先 MOVE(RFC 6851) 回退 COPY+UID EXPUNGE。配额经 GETQUOTAROOT(RFC 9208)。虚拟/智能文件夹本地持久化 {标识, 范围(folder 列表,可跨账户), 查询, 在线/离线}。

### D12: 响应式布局与可折叠栏目（React）
前端用 **容器宽度断点 + CSS Grid 动态模板** 实现三栏自适应：宽屏三栏并列 → 中宽收侧栏为图标条 → 窄屏退化单栏（列表/阅读经返回导航切换）。各栏目（侧栏/列表/阅读）支持折叠按钮与缩小；空间不足时侧栏可转顶部 tab/抽屉。折叠与布局偏好持久化（localStorage / 配置）。用 `ResizeObserver` 或 CSS container query 驱动断点，避免 JS 频繁重排（防假死）。

### D18: 真实协议沙箱禁止 Docker
测试邮件服务不得依赖 Docker。Windows 本地优先顺序为：**Stalwart 原生 Windows 服务**（协议覆盖广，后续 IMAP/SMTP/JMAP/ManageSieve/反垃圾 PoC 可复用）→ **GreenMail standalone**（轻量 IMAP/SMTP/POP3，需 JRE，适合短期收发集成测试）→ **外部/局域网 IMAP+SMTP 沙箱端点**（通过 `.env` 的 `MAILBOX_SANDBOX_*` 指向）。Dovecot 只保留为非 Windows 或远程 Linux 沙箱选项，不作为 Windows 11 ARM 本机默认路线。

普通 `cargo test` 只跑纯本地单元/集成测试；真实协议测试放在 `tour` 类测试中并默认 `#[ignore]`，必须显式提供端点并运行 `--ignored`。这样既满足"非 mock 真实协议环境测试"要求，也避免开发机没有本地邮件服务时阻塞基础 CI。

2026-06-08 真实账号沙箱现状：QQ `qq-user@example.com` 已通过 IMAP 只读、SMTP 登录与自发自收；SJTU `user@alumni.example.com` 实测收信应使用 `mail.alumni.example.com:993` SSL，发信使用 `mail.alumni.example.com:465` SSL，二者已通过（用户原先提供的 933 端口 TLS 握手超时）；公司 Exchange 已通过 EWS NTLM 只读与自发自收；Cloudflare 临时邮箱已通过创建地址、JWT 入 keyring 与 HTTP 读信。以上均为开发机协议证据，不替代产品内正式后端实现。

### D19: 设置与数据目录统一到 `~/.config/mailbox`
应用设置 SHALL 从 `~/.config/mailbox/settings.json` 加载和修改；SQLite DB 默认路径为 `~/.config/mailbox/mailbox.sqlite`；正文/附件 blob 默认根目录为 `~/.config/mailbox/blobs/`。`.env` 不再承载应用设置，只保留开发/测试沙箱变量。敏感凭据继续走 keyring，不写入 settings 或 DB。

账号策略中额外使用 `allow_self_send_tests` 区分“完整写入测试”与“仅允许发给自己”。普通可测个人邮箱可同时开启 `allow_write_tests` 与 `allow_self_send_tests`；公司只读邮箱必须关闭 `allow_write_tests`，仅在用户授权时开启 `allow_self_send_tests`；临时邮箱走 HTTP API，不录入 IMAP/SMTP 凭据，地址 JWT 入 keyring。

### D20: 一键配置 provider catalog 数据化
内置服务商参数 SHALL 以共享数据文件 `crates/core/providers/mail_providers.json` 维护，Rust core 通过 `ProviderCatalog` 解析，脚本探针复用同一份 JSON。账号级 host/port/security 覆盖仅作为本机调试与特殊账号修正入口，优先级高于内置 catalog；未知域名在 autodiscover/SRV 完成前必须显式提供完整手动配置，不静默猜测。国内授权码型服务商在 catalog 中使用 `auth_hint=app_password`，并携带 `auth_secret_label` 与可选 `auth_help_url`，供 UI 明示“授权码/客户端授权密码”而非网页登录密码。

自动发现分两层实现：core 先提供纯解析/决策层（Mozilla autoconfig XML → 统一配置、DNS SRV 记录候选 → 统一配置、Microsoft POX Autodiscover XML → 统一配置），真实 HTTP/DNS 获取层在独立函数中接入并加超时。HTTP autoconfig 与 Microsoft Autodiscover 使用 `reqwest` 的 `native-tls`/Windows Schannel 路线，避免 `aws-lc`、OpenSSL 或 Perl 构建链；DNS SRV/MX 使用 `hickory-resolver` 读取系统 DNS 配置，不启用 DNS-over-TLS/QUIC 以避免额外加密 provider 和 native 构建风险。单元测试不依赖公网 DNS，真实协议探针再覆盖网络路径。

`AccountConfigEngine` 负责产品侧一键添加的配置解析顺序：完整手动覆盖优先，其次内置 provider catalog，再尝试 HTTP Mozilla autoconfig、DNS SRV、Microsoft POX Autodiscover。Microsoft 路径仅向 `https://autodiscover.<domain>/autodiscover/autodiscover.xml` POST 不含凭据的标准 Autodiscover XML，并只解析响应中的 IMAP/POP3 与 SMTP `Protocol` 参数。该引擎只产出服务器配置与来源，不保存账户、不写凭据；账户添加流程仍必须在保存前执行 IMAP/SMTP 连通性校验并按账号策略限制写操作。

Tauri 暴露 `account_resolve_config` 命令作为 UI 入口：输入邮箱与可选 host/port/security 覆盖，返回解析来源、协议、鉴权提示和收发服务器参数。该命令不执行真实登录、不保存账户，后续保存流程必须串接连通性校验。

`account_prepare_add` 只创建 `NeedsAuth` 账户并保存非敏感 server config（`account_server_configs`，schema v2），不写密码/授权码/token，也不把账户标记为 `Active`。`account_validate_prepared` 读取该 server config，使用一次性传入的 username 与 secret 执行真实 IMAP 登录和可选 SMTP 登录；校验通过后才写入 `imap_password` / `smtp_password` keyring target，并把账户置为 `Active`。SMTP 校验只做认证，不发送邮件；真实发信测试仍必须走账户策略限制。

2026-06-08 授权码路径实现补充：`account_resolve_config` / `account_prepare_add` 返回 `auth_secret_label` 和 `auth_help_url`，`account_validate_prepared` 对 `auth_hint=app_password` 的鉴权失败追加“请使用授权码/客户端授权密码”的错误提示。QQ、163、126、yeah.net、139、SJTU 当前均按授权码型服务商处理。

2026-06-08 账户生命周期实现补充：storage 提供账户列表、状态/资料更新、身份 upsert/list/delete、账户 blob refs 收集与账户删除；Tauri 暴露 `account_list`、`account_update_profile`、`account_set_status`、`account_remove`、`identity_list`、`identity_upsert`、`identity_delete`。`account_prepare_add` 默认创建一个发信身份；身份删除禁止删掉最后一个，删除默认身份时自动提升另一个身份。`account_remove` 是本地删除：先清 keyring，再删 blob 文件与 SQLite 元数据，不执行任何服务端删除、标记或移动。

2026-06-08 文件夹模型实现补充：core 提供 `infer_special_use` / `special_use_from_imap_attributes` / `special_use_from_mailbox_name`，识别顺序为 IMAP SPECIAL-USE 属性优先，其次按末级路径和展示名做常见中英文命名启发式。storage 提供 `upsert_folder`、`list_folders`、`update_folder_subscription`、`set_folder_special_use`；Tauri 暴露 `folder_list`、`folder_upsert`、`folder_set_subscription`、`folder_set_special_use`。当前 4.7 只落本地模型与订阅范围标记，不执行服务端 SUBSCRIBE/UNSUBSCRIBE 或文件夹增删改移；这些服务端写操作保留给 17.x。

2026-06-08 账户代理实现补充：core 定义 `ProxyKind` / `AccountProxyConfig` 与 `CredentialKind::ProxyPassword`；storage 增加 `account_proxy_configs`（只存 kind/host/port/username，密码不入库）；Tauri 暴露 `account_proxy_get`、`account_proxy_set`、`account_proxy_clear`。`account_proxy_set` 可写入或清除代理密码 keyring target，`account_proxy_get` 只返回 `has_password`。当前实现为本地配置面，真实协议/OAuth 连接层代理注入仍等待各 backend 连接抽象落地。

### D21: 回执/模板/群发单显的阶段性边界
6.7 选择先落“协议与本地能力基础”，不做独立模板编辑器和批量真实发送 worker。已读回执请求直接映射为 `Disposition-Notification-To`，只在用户显式请求时写入；收到回执请求的响应策略默认 `AskEveryTime`，当前不自动发送 MDN。模板落本地 `mail_templates` 表与 `render_mail_template` 纯函数，撰写工作区可选择模板并调用 `template_render` 预填主题/正文；未知变量保留占位并返回 unresolved 列表。群发单显落 `expand_bulk_single_recipient` / `compose_bulk_single_plan`，只生成每收件人独立草稿计划，不连接 SMTP。

备选方案：直接实现批量发送 worker 可更接近完整 P2，但会放大误发风险，并且需要逐收件人状态、幂等重试和公司账号策略复核；推迟 worker 更安全。回执响应也可立即实现自动 MDN，但隐私风险高，默认询问更符合邮件客户端基线。

### D22: 邮件组织 7.1 先本地后协议
7.1 选择先实现本地组织状态和 outbox 入队：`messages.pinned` 为纯本地排序字段，`message_labels` 为本地标签集合，`message_move` / `message_copy` / `message_update_flags` 先更新 SQLite，再写入 `move` / `copy` / `set_flags` outbox payload。真实 IMAP MOVE、COPY+UID EXPUNGE、PERMANENTFLAGS 能力探测、服务端 UID 重映射和失败回滚放到 7.5/17.x 的协议执行器。这样可以让 UI 和离线队列先有可测试契约，同时避免在缺少 MOVE/UIDPLUS 能力探测时实现半套服务端写入。

备选方案：直接在 7.1 调用 IMAP MOVE/COPY，但当前 `ImapMailboxBackend::move_message` 仍明确 unsupported，强接会绕过 UID 映射和失败回滚边界；先落本地与队列更稳。

### D23: 会话视图 7.2 先物化本地线程
7.2 选择先在本地缓存层物化 `messages.thread_id`：core 提供 `ThreadingMode`、`ThreadSummary`、`normalize_thread_subject` 与 `compute_thread_id`；storage schema v11 增加 `messages.thread_id` 和 `(account_id, thread_id, created_at)` 索引，历史信封迁移时回填 thread_id；Tauri 增加 `message_list_folder(mode=flat|conversation)` 与 `message_list_thread`。会话摘要以当前文件夹为入口，但统计同账户下同一 thread_id 的跨文件夹邮件，支持分页加载会话内邮件。

阶段性选择：现有信封模型尚未持久化 RFC `Message-ID` / `References` / `In-Reply-To` / `Date`，因此本阶段以“账户 + 规范化主题 + 发件人地址”生成稳定 UUID v5 线程 ID。优点是查询快、重启/重复同步稳定、误并概率低；缺点是多人往来的同主题会话召回不足，且不能完成真正的引用链归并。备选方案是现在扩展同步解析全部头字段并重写入库路径，但会扩大 7.2 范围并和 3.x 同步层耦合。当前选择是先落 UI/存储契约，后续在同步层补齐头字段后把线程计算升级为 References/In-Reply-To 优先、主题+参与者+时间窗兜底。

### D24: 批量操作 7.3 采用逐项执行与逐项 outbox
7.3 选择在 Tauri 层实现 `message_batch` 编排，支持 `mark_read` / `mark_unread` / `delete` / `move` / `add_labels` / `mark_junk`。默认分批上限 1000，命令内部按 chunk 顺序逐项执行，单项失败不阻断后续项，返回 `requested_count`、`attempted_count`、`success_count`、`failure_count`、`queued_sync_operation_ids` 和逐项错误。每个成功项继续复用现有 `set_flags` / `move` / `delete` outbox operation，而不是新增批量 outbox 类型。

备选方案：新增 `OutboxOperationKind::Batch` 可减少队列条目，但会要求协议回放器处理部分失败、幂等拆分和重试粒度，复杂度会提前扩散到 sync 层。当前逐项 outbox 更容易复用 7.1/5.3 基础，也更适合报告部分失败。阶段性不足是没有实时进度事件、取消剩余批次和删除撤销窗口；这些需要前端任务与后台 worker 状态机继续补。标垃圾当前只做本地 Junk 文件夹移动 + `junk` 标签，真实 `$Junk/$NotJunk` 双信号训练留给 18.2。

安全边界：`message_batch` 对 `read_only` 且未开启 `allow_write_tests` 的账户直接逐项失败；`exampleuser@example.com` 即使未配置策略也按只读组织操作处理，避免批量标记/删除/移动进入服务端 outbox。

### D25: 邮件撤回 7.4 先做能力探测与明确不支持
7.4 选择先实现产品契约而非私有协议：Tauri 暴露 `message_recall_capability` 与 `message_recall`，基于本地消息、Sent 文件夹、账号写操作策略和可选 `sent_at_epoch_secs` / `recall_window_secs` 判断是否可请求。当前 IMAP/SMTP 路径统一返回 `unsupported`；超过窗口返回 `expired`；只读账号返回 `blocked`。这样 UI 可以隐藏或禁用撤回入口，并给出明确原因。

备选方案：直接逆向腾讯/网易企业邮撤回接口，但该能力高度服务商私有、鉴权与审计风险高，而且当前协议后端尚无 provider-specific recall 分发器。先实现能力探测和结构化降级，可以防止误导用户“可撤回”，并为未来 provider 插件保留入口。真正的逐收件人撤回结果、服务商有效期和审计日志需要在确认具体 provider API 后单独接入。

### D26: IMAP 移动采用安全回退，不做普通 EXPUNGE
7.5 选择在低层 `AsyncImapClient::move_uid_message` 实现真实服务端移动：先探测 `MOVE` 与 `UIDPLUS` capability；支持 `MOVE` 时执行 `UID MOVE`；不支持 `MOVE` 但支持 `UIDPLUS` 时执行 `UID COPY`、`UID STORE +FLAGS.SILENT (\Deleted)` 和 `UID EXPUNGE`。若两者都不支持，返回 `IMAP_MOVE_REQUIRES_MOVE_OR_UIDPLUS`，不继续做服务端写入。

关键取舍：普通 `EXPUNGE` 可以在没有 UIDPLUS 时完成 COPY+删除的表面效果，但它会清理当前选中 mailbox 中所有已标记 `\Deleted` 的邮件，可能误删其他客户端或用户此前标记待删的邮件。考虑到项目有公司邮箱只读/谨慎测试边界，当前宁可报告能力不足，也不使用 broad EXPUNGE。备选路径是“允许用户显式开启危险 EXPUNGE 回退”，但这会增加误删风险与 UI 策略复杂度，暂不实现。

`async-imap` 0.11.2 的 `uid_mv` / `uid_copy` 高层 API 当前不暴露 COPYUID 响应码，因此移动成功后不能可靠得到目标 mailbox 新 UID。当前选择是：远端移动成功后先更新本地 `messages.folder_id`，再清除旧 `imap_message_uids` 映射，后续目标文件夹增量/对账同步会重建映射。备选方案是自行解析 IMAP response code 或替换到更底层 sans-IO 客户端，但会扩大实现面并影响已验证的 `async-imap` 路线。

### D27: 搜索结果先返回结构化高亮 span
8.1 在已有 FTS5 索引基础上扩展 storage `search_message_results` 和 Tauri `search_query`。结果包含分页信封、FTS5 rank、命中字段和主题/列表摘要的高亮 span。高亮不返回 HTML，而是 `{ text, highlighted }` 结构，UI 只能按纯文本渲染，避免把邮件内容或搜索词拼接成可信 HTML。

阶段性选择：当前 FTS5 表只保存分词后的 token 文本，正文原文在 blob/正文层，列表信封只保存 `snippet`。因此 8.1 不在查询时同步读取正文 blob 生成上下文摘要，避免搜索接口把“大量正文 I/O”引入本地列表首屏路径。备选方案是使用 FTS5 `snippet()`，但它只能基于 token 化后的索引文本，中文分词和 N-gram 会导致展示文本不自然；直接读 blob 可提供更好摘要，但需要正文缓存、截断、HTML 转文本和异步取消策略，留给后续搜索结果摘要增强。

### D28: 中文检索验证采用固定矩阵，暂不启用隐式模糊扩展
8.2 通过 storage `search_index` 测试矩阵验证 jieba-rs 预分词 + 中文 N-gram 回退：`电子发票`、`PDF发票`、`报销 审批`、`星舰票据`、`付款凭证` 等查询均可召回预期邮件，`不存在词` 不误召回。字段命中还覆盖附件名，证明 8.1 的 `hit_fields` 对中文 token 生效。

阶段性选择：连续中文串仍按相邻词元/短语理解，不把 `六月发票` 自动拆成 `六月 AND 发票` 去跨词召回 `六月电子发票`。备选方案是对所有中文查询做更宽松的 token OR/AND 扩展，但会提高误召回，尤其是短词和人名/项目名。当前选择把“组合条件”交给空格显式表达（如 `六月 发票`），后续 8.3 高级搜索或独立 fuzzy 模式再提供更宽松召回。

### D29: 高级搜索先落本地缓存可验证字段
8.3 扩展 storage `AdvancedSearchQuery` 和 Tauri `search_query`，支持搜索框字段语法 `from:`、`subject:`、`has:attachment`、`is:unread/read/flagged/starred`，并通过请求体限定 `account_id` / `folder_id`、本地 `created_at` 范围和排序。普通全文仍走 FTS5；结构化过滤直接作用于 `messages` 表；有全文时相关度默认按 FTS5 rank，无全文时回退为本地入库时间倒序。

取舍：当前消息信封没有持久化 RFC Date、To/Cc/Bcc 结构化列和完整收件人索引，所以时间范围先使用本地 `messages.created_at`，收件人字段语法暂不实现。备选方案是立刻扩展 schema 和同步解析头字段，但这会和后续联系人/完整 MIME 头持久化耦合，范围超过 8.3。当前实现优先交付可验证的本地缓存过滤与 UI 可用入口；真正的邮件日期、收件人结构化搜索和保存搜索留给后续同步/联系人任务。

### D30: 联系人 CRUD 先落三表聚合，不提前做合并/分组
9.1 增加 core `ContactRecord` 与 SQLite `contacts` / `contact_emails` / `contact_phones`。storage 提供 upsert/list/get/soft delete/restore/email lookup/from-message-sender；Tauri 暴露 `contact_list`、`contact_upsert`、`contact_delete`、`contact_restore`、`contact_add_sender_from_message`。邮箱归一规则为小写、去首尾空白、去 `+tag`，并在 `contact_emails.normalized_address` 上全库唯一，避免从邮件重复保存同一邮箱。

取舍：spec 的完整联系人模型包含地址、生日、头像、etag、分组引用、合并撤销和企业只读源；这些会牵涉 UI、blob、同步冲突与分组表。当前先落 CRUD 和“从发件人保存”，保证撰写自动补全前有稳定本地联系人基础。由于现有 `MessageEnvelope` 只持久化发件人，不持久化 To/Cc/Bcc，因此“任一收件人添加到联系人”暂不实现，等待同步层补齐完整收件人字段。

### D31: 收件人自动补全先合并本地联系人与历史发件人
9.2 增加 core `ContactAutocompleteSuggestion`、storage `autocomplete_recipients` 和 Tauri `recipient_autocomplete`。候选限制最多 8 条，空查询不触发；匹配作用于显示名、完整邮箱和邮箱本地部分。排序先看前缀匹配，再看联系人/VIP/企业来源权重，最后叠加本地历史次数与最近往来时间。同一规范化邮箱只返回一条，联系人记录覆盖裸历史地址，但保留历史统计字段供 UI 展示。

取舍：完整 spec 要求企业地址簿和历史发件/收件共同参与。当前不扩展 `messages` schema 存 To/Cc/Bcc，也不提前接 LDAP/Graph，因为这会和后续同步头字段、企业目录游标和冲突模型耦合。企业目录先通过 `source=enterprise` 联系人参与排序；历史地址先基于 `messages.from_*`，等头字段入库后再把 To/Cc/Bcc 纳入同一聚合管线。

### D32: 联系人分组先展开主邮箱，不直接批量发送
9.3 将 SQLite schema 升至 v13，新增 `contact_groups` 和 `contact_group_members`。storage 提供分组 upsert/list/delete、成员替换/列表和 `expand_contact_group_recipients`；Tauri 暴露 `contact_group_list`、`contact_group_upsert`、`contact_group_delete`、`contact_group_set_members`、`contact_group_members`、`contact_group_expand`。群发展开跳过软删除联系人，按规范化邮箱去重，超过阈值（默认 50）返回 `requires_confirmation`。

取舍：分组成员展开选择每个联系人的主邮箱，避免一个联系人多邮箱时被发送多份；如无主邮箱则取排序后的第一条。备选方案是展开联系人所有邮箱，但 UI 二次确认和收件人级别选择尚未落地，风险高于收益。当前只生成撰写收件人列表，不自动发送；真实批量发送仍应走已有 `compose_bulk_single_plan`/后续 worker 的逐收件人状态与重试模型。

### D33: 企业地址簿先落缓存导入，vCard 先落核心字段
9.4 增加 `ContactImportResult`、storage `import_enterprise_contacts` / `import_vcard_contacts` / `export_vcard_contacts`，并通过 Tauri 暴露 `contact_enterprise_import`、`contact_vcard_import`、`contact_vcard_export`。企业导入把调用方已获取的目录条目写为 `source=enterprise` 联系人，供自动补全排序复用。vCard 导入支持 3.0/4.0、折行和 `FN/N/EMAIL/TEL/ORG/TITLE/NOTE`；导出固定为 vCard 3.0。

取舍：当前 `contact_emails.normalized_address` 是全库唯一索引，不支持同邮箱本地联系人和企业联系人同时存在。备选方案是重做唯一约束并让自动补全展示多源同邮箱，但会影响 9.1 去重语义和所有邮箱 lookup。当前选择遇到非企业联系人同邮箱时跳过企业条目并返回冲突计数，不覆盖用户本地联系人。LDAP/Graph 真连接、delta token、每日调度留给协议 provider 任务；`ADR/BDAY/PHOTO` 因联系人 schema 尚未有地址/生日/头像字段，暂不持久化。

### D34: 日历先落本地事件与提醒，重复规则只持久化
10.1 将 SQLite schema 升至 v14，新增 `calendar_events`、`calendar_event_attendees`、`calendar_reminders`。core 增加 `CalendarEvent` / `CalendarReminder`；storage 提供事件 upsert、范围查询、删除、到期提醒查询和提醒已触发标记；Tauri 暴露 `calendar_event_upsert`、`calendar_event_list`、`calendar_event_delete`、`calendar_reminders_due`、`calendar_reminder_mark_triggered`。

取舍：日/周/月视图先由时间窗口相交查询支撑，UI 自行选择窗口粒度。提醒到期按 `start_epoch_secs + offset_minutes * 60 <= now` 判断，并通过 `triggered` 防止重复触发。RRULE 当前只保存原始字符串，不展开重复实例；完整 RRULE/EXDATE/RECURRENCE-ID 惰性展开需要独立规则引擎，留给后续 10.x/会议邀请任务。

### D35: iCalendar 邀请先解析单 VEVENT，RSVP 只返回待发送状态
10.2 增加 `CalendarInviteResponse` / `CalendarInviteResult`、storage `handle_calendar_invite` 和 Tauri `calendar_invite_handle`。当前解析 `METHOD:REQUEST` 中单个 `VEVENT` 的 `UID/SUMMARY/DTSTART/DTEND/LOCATION/DESCRIPTION/ATTENDEE`，UTC `YYYYMMDDTHHMMSSZ` 时间写入本地日历。接受和暂定会 upsert 本地事件，拒绝只返回 `PARTSTAT=DECLINED`，不入库。

取舍：当前不生成和发送 `METHOD:REPLY` 邮件，只返回 `rsvp_reply_required=true` 供后续发送路径处理；也不解析 VTIMEZONE、复杂 TZID、多个 VEVENT、CANCEL 删除或 SEQUENCE 更新冲突。备选是一次性接完整 iCalendar 引擎，但会牵涉时区库、重复事件和邮件发送策略，超过 10.2 的本地闭环范围。

### D36: 待办先落本地任务和邮件回链
10.3 将 SQLite schema 升至 v15，新增 `tasks` 表。core 增加 `TaskItem`、`TaskPriority`、`TaskStatus`；storage 提供 upsert/list/get/complete/reopen/create-from-message；Tauri 暴露 `task_upsert`、`task_list`、`task_complete`、`task_reopen`、`task_from_message`。邮件转待办使用邮件主题作为标题、snippet 作为描述，并保存 `source_account_id` / `source_message_id`。

取舍：当前只持久化 `reminder_at_epoch_secs`，不直接触发通知；通知调度在 11.x 统一处理。原邮件回跳仅保存稳定引用，不在 storage 层判断消息是否仍可访问，UI 路由接入时做优雅降级提示。

### D37: 服务端日历同步先落本地同步基础设施
10.4 将 SQLite schema 升至 v16，新增 `calendar_sync_states`、`calendar_sync_operations`、`calendar_sync_conflicts`。core 增加 `CalendarSyncProviderKind`、`CalendarSyncState`、`CalendarSyncOperation`、`CalendarSyncConflict`；storage 提供日历同步游标 upsert/get、待上传操作 enqueue/list/mark done、冲突 record/list/resolve；Tauri 暴露 `calendar_sync_state_*`、`calendar_sync_operation_*`、`calendar_sync_conflict_*` 命令。

取舍：本次没有直接实现真实 CalDAV/Graph 网络 provider。路径 A 是立即接 CalDAV `sync-collection` 与 Microsoft Graph `delta`，优点是更贴近最终产品，缺点是需要同时解决 OAuth/代理注入、远端事件 JSON/ICS 映射、etag/SEQUENCE 冲突策略和后台 worker 错误恢复，范围会跨 10.4、14.3、4.8 与 13.x。路径 B 是先建立本地游标、操作队列和冲突日志，优点是可用纯本地测试验证断点续传与冲突审计，且不会提前绑定 provider 细节；缺点是尚不能真实连 CalDAV/Graph 拉取/上传。当前选择路径 B，后续 provider worker 只需把远端增量结果写入这些表并复用冲突日志。

### D38: Windows 新邮件通知先落通知载荷与投递记录
11.1 将 SQLite schema 升至 v17，新增 `mail_notification_deliveries`；core 增加 `NewMailNotification`；storage 提供 `new_mail_notification_candidate`、`record_mail_notification_delivered`、`mail_notification_already_delivered`；Tauri 暴露 `notification_new_mail_candidate` 与 `notification_mark_delivered`。候选只对 `SpecialUse::Inbox` 且 `is_new_delivery=true` 的邮件生成，主题空值显示「(无主题)」，超长主题截断并保留点击路由 JSON。

取舍：路径 A 是立刻引入 `tauri-plugin-notification` 或 WinRT toast crate 并在 Rust 命令内发送系统 Toast，优点是端到端更完整；缺点是需要同时处理 Tauri capability 权限、前端点击回调、窗口前置、系统权限禁用降级和 app-shell 路由，而 13.x UI 壳尚未落地。路径 B 是先生成可验证的通知载荷并记录投递状态，真实 Windows Toast 由 app-shell/plugin 接线消费，优点是可用 storage/app 单元测试稳定验证过滤、主题展示和点击定位；缺点是当前还不能直接弹出 Windows 通知。当前选择路径 B，避免在 UI 生命周期未定时把通知插件行为写死。

### D39: 通知粒度控制先用账户默认 + 文件夹覆盖
11.2 将 SQLite schema 升至 v18，新增 `notification_preferences`；core 增加 `NotificationMode` 与 `NotificationPreference`；storage 提供偏好 upsert/list/effective/clear；Tauri 暴露 `notification_preference_upsert`、`notification_preference_list`、`notification_preference_effective`、`notification_preference_clear`。账户默认偏好使用空 `folder_id` 存储，文件夹级偏好使用具体 `FolderId` 并校验归属账户；未配置时默认 `banner` 且 `sound=true`。

取舍：路径 A 是做完整多维规则（账户、文件夹、特殊用途、VIP、DND、声音样式、聚合窗口）统一策略表，优点是一次建模完整；缺点是会提前耦合 11.3/11.4 的 DND/VIP 和 13.4 设置 UI。路径 B 是先落账户默认 + 文件夹覆盖，优点是能满足 11.2 的核心粒度且模型简单，后续 DND/VIP 可作为额外策略层叠加；缺点是当前没有声音文件选择、Toast 样式和仅计数 UI。当前选择路径 B。

### D40: 免打扰用全局分钟窗口，VIP 穿透先预留布尔策略
11.3 将 SQLite schema 升至 v19，新增 `do_not_disturb_schedule` 单行全局配置；core 增加 `DoNotDisturbSchedule`；storage 提供 DND upsert/get/active 判定；Tauri 暴露 `do_not_disturb_upsert`、`do_not_disturb_get`、`do_not_disturb_active`。时间用本地一天内分钟数 `0..=1440` 存储，支持 `start_minute > end_minute` 的跨午夜窗口。

取舍：路径 A 是直接建时区感知、按工作日/节假日/账户差异的复杂 DND 日历，优点是最终更强；缺点是会引入时区库、设置 UI 和日历规则复杂度。路径 B 是全局分钟窗口，优点是覆盖当前 spec 的跨午夜主路径，且与通知 worker 的本地时间判定简单稳定；缺点是暂不支持多时段、工作日和按账户 DND。当前选择路径 B，并用 `suppress_vip` 预留 11.4 的 VIP 穿透/完全免打扰策略。

### D41: VIP 强提醒先做本地决策层，不做智能重要邮件分类
11.4 增加 core `NotificationPriority` 与 `NewMailNotificationDecision`；storage 提供 `new_mail_notification_decision`，在 11.1 通知候选基础上匹配同账户、未删除、`vip=true` 联系人的邮箱地址，并叠加 11.3 的 DND 判定；Tauri 暴露 `notification_new_mail_decision`。决策返回 `priority`、`strong_reminder` 与 `suppressed_by_dnd`，前端/通知 worker 据此选择强提醒样式、声音或静默。

取舍：路径 A 是一次性实现完整重要邮件识别，包括用户手动标重要、规则/AI 分类、强提醒 Toast 样式和声音策略，优点是产品闭环更完整；缺点是会跨 11.4、13.x UI、15.x AI 和规则引擎，且在 app-shell 未落地前无法可靠验证真实 Toast 行为。路径 B 是先复用联系人 VIP 显式标记，形成稳定可测试的通知决策层，优点是能立即验证 VIP 穿透普通 DND 与完全 DND 静默；缺点是还没有智能重要邮件分类、强提醒视觉/声音实现和用户可调样式。当前选择路径 B，`NotificationPriority::Important` 仅作为后续 P2 扩展点。

### D42: 删除账户凭据清理用 SecretStore 注入校验，生产仍走原生 keyring
12.1 复用 4.1 的 `CredentialTarget`、`CredentialKind`、`SecretStore` 与 `NativeCredentialStore`，在 `account_remove` 删除账户时先枚举账户级凭据 target 并调用 `delete_secret`，再删除 blob 与 SQLite 元数据。清理列表覆盖 IMAP/SMTP/OAuth/DB/AppLock/LLM/临时邮箱 JWT/代理密码，返回已删除的 kind 片段供 UI 审计展示。

取舍：路径 A 是在集成测试中写入并删除真实 Windows Credential Manager 条目，优点是最接近生产；缺点是会污染用户系统凭据、受桌面权限和 keyring 后端状态影响，且 CI/本地并行测试不稳定。路径 B 是把删除逻辑抽成 `delete_account_credentials_with_store(&impl SecretStore, account_id)`，用内存 fake store 验证所有稳定 target 都被删除且删除后读不到；生产路径仍由 `NativeCredentialStore` 执行。当前选择路径 B，同时保留人工/真实环境 smoke 测试空间。

### D43: 数据库加密开关 fail-closed，主口令只进 keyring
12.2 在 `AppConfig` 增加 `database_encryption.enabled`，Tauri 暴露 `database_encryption_status` 与 `database_encryption_set`；主口令写入 `CredentialKind::DbPassphrase`，配置文件只保存布尔开关。storage 既有 `open_encrypted`、`rekey_database` 与 `sqlcipher_available`，默认非 SQLCipher 构建中启用请求返回 `SQLCIPHER_UNAVAILABLE`，不会保存口令或打开开关。

取舍：路径 A 是立即完成明文库到 SQLCipher 的在线导出迁移、进度回调和崩溃回滚，优点是用户可直接把现有库转加密；缺点是需要 SQLCipher 运行时、临时库、备份/恢复和 UI 进度协作，超出当前 headless 后端测试范围。路径 B 是先落设置开关、主口令 keyring 生命周期和 SQLCipher feature 门控，优点是 fail-closed、可测试且不误导默认构建已经加密；缺点是已有明文库的在线迁移和启动时自动选择 encrypted open 仍需后续 app-shell 启动流程接线。当前选择路径 B。由于 `CredentialTarget` 现为账户级结构，app-level 数据库口令暂用 nil UUID 作为 target，占位路径为 `mailbox/00000000-0000-0000-0000-000000000000/db_passphrase`；若后续凭据范围增多，应新增 `CredentialScope` 替代该约定。

### D44: 应用锁定先做后端状态机，遮罩与唤醒接线留给 app-shell
12.3 增加 `AppConfig.app_lock`，保存启用状态、自动锁定超时与失败上限；独立口令写入 keyring `CredentialKind::AppLock`，同样暂用 nil UUID 表示应用级 target。Tauri 暴露 `app_lock_status`、`app_lock_set`、`app_lock_unlock`、`app_lock_lock`、`app_lock_record_activity`；进程内 `AppLockRuntimeState` 保存 locked、failed_attempts、last_activity_epoch_secs。解锁成功重置失败计数并刷新活动时间，错误口令累加失败计数，达到上限返回 `APP_LOCK_MAX_ATTEMPTS`，空闲超过配置秒数自动回到 locked。

取舍：路径 A 是一次性做完整前端遮罩、启动/唤醒 hook、后台同步内容红线和多窗口锁态广播，优点是用户可直接体验完整锁屏；缺点是会跨 13.x app-shell 与前端状态管理，当前后端测试无法可靠验证窗口生命周期。路径 B 是先落可测试的后端状态机和 Tauri 命令，优点是口令不落盘、失败上限和自动锁定语义明确；缺点是 UI 仍需在 app-shell 中调用这些命令并在 locked 状态下隐藏邮件内容。当前选择路径 B。

### D45: S/MIME/PGP 先落密钥注册表与信任状态
12.4 将 SQLite schema 升至 v20，新增 `crypto_keys`；core 增加 `CryptoKeyRecord`、`CryptoKeyKind`、`CryptoTrustLevel`；storage 提供密钥 upsert/list/trust update 和收件人加密能力查询；Tauri 暴露 `crypto_key_upsert`、`crypto_key_list`、`crypto_key_set_trust`、`recipient_crypto_capability`。记录只保存邮箱、类型、指纹、有效期、用途位、信任级别和公/私钥材料 blob 引用，不保存私钥保护口令。

取舍：路径 A 是立即引入 OpenPGP 与 PKCS#12/S/MIME 解析、私钥解锁、MIME 签名/加密/解密/验签完整链路，优点是 P2 功能端到端；缺点是密码学库选型、密钥 UX、MIME 结构、证书用途位校验和错误展示都会大幅扩张，并需要真实样本库。路径 B 是先落本地密钥注册表、信任状态和发送前收件人能力查询，优点是能支撑 UI/导入流程和发送前阻断逻辑，并可用 SQLite 单测验证；缺点是当前不解析真实密钥、不执行加解密/验签。当前选择路径 B。

### D46: 反钓鱼与远程资源先落结构化扫描，WebView 强制执行后移
12.5 增加 core `scan_mail_html_security`，返回 `MailSecurityScanResult`，覆盖远程资源候选（图片、样式、CSS `url(...)`、iframe）、1x1/零尺寸追踪像素、可疑链接（显示域名与 href host 不一致、IP host、punycode、短链、非法 percent 编码、超长/混淆 URL）。Tauri 暴露 `mail_security_scan`，前端阅读窗格可据此显示默认拦截提示、链接风险和真实目标地址。

取舍：路径 A 是在 12.5 同时实现 HTML 净化、CSP、WebView 网络请求拦截、外链点击审计和发件人白名单持久化，优点是安全闭环完整；缺点是强依赖 13.2/13.3 阅读窗格、Tauri WebView 生命周期和设置中心，当前 headless 测试只能覆盖很少行为，容易把 UI 策略写死。路径 B 是先做无副作用的结构化扫描与 IPC，优点是可测试、可被 Junk 安全渲染和未来 WebView 拦截复用，并避免误称已真正阻断网络请求；缺点是当前还不会改写 HTML 或拦截 WebView 请求。当前选择路径 B，13.3 必须消费该扫描结果并完成 CSP/净化/拦截，13.4 再落发件人白名单与单封临时放行设置。

### D47: Tauri 桥接先用 manifest 固化契约，结构化错误分阶段迁移
13.1 增加 `app_bridge_manifest`，由 app crate 暴露已注册 command 名称、稳定事件名称、标准错误 DTO 形状和“core 不依赖 Tauri，app 负责 DTO 映射”的边界说明；同时增加 `AppCommandErrorDto::from_app_error`，保留 core `AppError` 的 `code/category/message/retryable`。事件命名空间先固化为 `mail://new`、`sync://progress`、`sync://error`、`account://state`、`outbox://flushed`、`security://risk`，供 13.2 之后的 UI 和后台 worker 复用。

取舍：路径 A 是一次性把现有所有 Tauri command 的 `Result<T, String>` 重构为统一 `Result<T, AppCommandErrorDto>`，优点是完全满足最终 IPC 错误契约；缺点是会触及数十个已验证命令，带来大面积机械 diff 和回归风险，且部分底层错误目前仍来自第三方字符串。路径 B 是先建立可测试的 manifest 与错误 DTO 映射，新命令禁止再新增裸字符串契约，后续每次触达旧命令时就地迁移；优点是先锁定前端可依赖的契约和事件命名，避免阻塞 13.2 UI；缺点是短期仍存在旧命令返回字符串。当前选择路径 B，并在 app-shell spec 明确旧命令迁移规则。

### D48: 三栏主界面先落可交互静态壳，后端数据绑定后移
13.2 在根前端工程实现 React 主界面：账户/文件夹导航栏、邮件列表栏、右侧工作区和基础工具栏。布局在宽屏为三栏，中宽收窄侧栏，窄屏退化为单栏列表；生产环境挂载即通过 `account_list` / `folder_list` / `message_list_unified_inbox` 读取真实本地数据，Web 预览仅在无 Tauri 环境时进入 mock 降级。右侧工作区承载阅读、内嵌撰写、设置、临时邮箱和规则中心。

取舍：路径 A 是立即把 UI 绑定到 Tauri `account_list` / `folder_list` / `message_list_*`，优点是更接近真实产品；缺点是当前阅读正文命令、后台同步事件和前端错误处理仍未完整串联，直接绑定会把大量加载/空态/错误态和锁屏/安全渲染问题混进 13.2。路径 B 是先落可交互静态壳和响应式布局，优点是能用 `pnpm build` 与浏览器快照稳定验证产品骨架，并为 13.3/13.4 留出清晰挂载点；缺点是当前 UI 使用本地示例数据，不能代表真实账户状态。当前选择路径 B，后续数据绑定时必须替换为 Tauri command + event 驱动，不保留示例数据作为生产源。

### D49: HTML 邮件先用 sandboxed iframe 承载净化结果
13.3 增加前端 `sanitizeMailHtml`，在阅读窗格把 HTML 邮件渲染到 `sandbox=""` 的 `iframe srcDoc`。净化步骤移除脚本、表单、嵌入框架、对象、base/meta、事件属性和 `srcset`；远程图片移除 `src` 并记录 `data-blocked-src`，远程样式 link 删除，CSS `url(http...)` 替换为 `none`，外链去掉 `href` 并用 `data-safe-href` 展示真实目标。生成的 srcDoc 自带 CSP：`default-src 'none'`，只允许 data/cid 图片与 inline style，不允许脚本、网络连接、frame、表单和 base-uri。

取舍：路径 A 是在 Tauri 主 WebView 级别实现请求拦截、外链打开和 CSP，同时把邮件 HTML 直接注入主 DOM，优点是更接近最终桌面运行环境；缺点是主 DOM 一旦净化遗漏就会污染应用上下文，且真实请求拦截 API 与前端路由要在 13.4/设置中心一起处理。路径 B 是先用 sandboxed iframe 隔离邮件正文并在 srcDoc 内应用 CSP，优点是没有同源权限、脚本和表单默认关闭，浏览器验证可确认远程请求未发出；缺点是后续 cid 附件映射、外部浏览器打开审计和用户放行策略还要单独接线。当前选择路径 B。

### D50: 设置中心进入主工作区，持久化逐项接入
13.4 在主工作区中加入设置中心入口，分类包括账户、同步、通知、签名、安全、外观与 AI；详情区使用 select、checkbox、number、text、textarea 等控件覆盖当前 spec 要求的主要设置面。窄屏下侧栏隐藏时，列表头部按钮可进入设置中心，分类和详情上下排列。AI 面板已接 `llm_config_*` 并写 `settings.json`/keyring，外观与布局偏好即时生效并暂存；仍未接线的设置项不得伪持久化。

取舍：路径 A 是一次性把所有设置控件绑定到 Rust/Tauri 命令、settings.json 和 keyring，优点是用户立即可保存真实设置；缺点是会跨账户生命周期、通知策略、签名库、安全口令、主题系统和 AI keyring，且其中部分能力仍在 13.5/15.x 等后续任务。路径 B 是先完成可访问、响应式的设置中心信息架构和控件面，后续每个能力接入时替换具体保存逻辑；优点是 UI 骨架不阻塞后续主题/AI/安全接线，缺点是当前保存按钮不持久化。当前选择路径 B，并在 spec 中明确真实持久化后续逐项接入。

### D51: 主题系统先用前端偏好持久化，配置文件迁移后续统一接线
13.5 增加 `src/theme.ts` 纯 TypeScript 主题偏好模块、React `ThemeProvider` 与 CSS token。主题组合为 Sand-Graphite / Anthropic 两套配色乘以浅色 / 深色 / 跟随系统三种模式；Provider 根据 `prefers-color-scheme` 解析 system 模式，并把最终结果写到根节点 `data-theme-palette` / `data-theme-mode`。CSS 只在主题变量定义处保留色值，组件样式统一消费 `--background`、`--surface`、`--foreground`、`--primary`、`--accent`、`--border`、`--shade` 等 token，hover/选中/按钮/安全横幅等交互态用 `color-mix` 推导。外观设置 select 已变成受控组件并即时应用主题。

取舍：路径 A 是立刻新增 Tauri `theme_set` / `settings_set` 命令，把主题偏好写入 `~/.config/mailbox/settings.json`，优点是完全符合最终配置目录策略；缺点是 13.4 其他设置仍未接入真实保存，单独为主题引入命令会形成一套临时前后端契约，并可能在 13.6/13.7 布局持久化时再重构。路径 B 是先把主题作为纯前端偏好存入 `localStorage`，优点是能马上验证即时切换、系统模式监听和损坏数据回退，避免阻塞 UI 主题落地；缺点是偏好尚未进入 `~/.config/mailbox/settings.json`。当前选择路径 B，并在 app-shell spec 明确后续 settings 接线完成后需要做 localStorage 到配置文件的一次性迁移或安全回退。

### D52: 响应式布局先固定三档断点，用户自定义随布局持久化一起做
13.6 增加 `src/layout.ts` 断点决策模块和 React `useResponsiveLayout`，用 `ResizeObserver` 观测 `.app-shell` 容器宽度并写入 `data-layout-breakpoint`。CSS 不再依赖视口 media query 作为主要状态源，而是消费 `data-layout-breakpoint=lg|md|sm`：lg 为侧栏/列表/阅读三栏，md 为 84px 图标侧栏 + 列表 + 阅读，sm 为单栏。窄屏邮件视图新增 `data-mobile-pane=list|reader`，点击邮件进入阅读 pane，阅读窗格返回按钮恢复列表；切换文件夹或打开设置时回到列表，避免状态卡在不可见阅读窗格。设置中心在 sm 下保持分类和详情上下堆叠。

取舍：路径 A 是立即实现可配置断点阈值、栏宽、滚动位置与草稿状态的完整布局状态持久化，优点是更贴近最终 P1；缺点是会与 13.7 的栏目折叠/抽屉和设置持久化强耦合，容易先写出两套布局偏好模型。路径 B 是先固定 1200/768 三档断点并完成容器观测和窄屏 pane 导航，优点是覆盖当前 spec 的核心响应式行为，可用纯函数测试和浏览器三档检查验证；缺点是断点阈值和滚动位置尚未持久化。当前选择路径 B，13.7 接栏目折叠时统一设计布局偏好结构并迁移到 `~/.config/mailbox/settings.json`。

### D53: 栏目折叠先落前端布局偏好，栏宽拖拽与配置文件迁移后续合并
13.7 扩展 `src/layout.ts`，新增 `LayoutPreference`、`resolveLayoutPreference`、`normalizeLayoutPreference` 与 `serializeLayoutPreference`。偏好包含侧栏折叠、列表折叠、阅读折叠和窄屏导航模式；规范化逻辑强制列表与阅读不能同时折叠，避免界面没有主要交互区。React `LayoutProvider` 读取和写入 `localStorage`，根节点写 `data-sidebar-collapsed`、`data-list-collapsed`、`data-reader-collapsed`、`data-mobile-navigation`。侧栏折叠为 84px 图标栏，列表/阅读折叠为 44px 展开 rail；窄屏导航可在外观设置中切换顶部 tabs 或抽屉。

取舍：路径 A 是同时实现三栏拖拽宽度、滚动位置恢复、侧栏抽屉内完整账户/文件夹树和 `settings.json` 持久化，优点是布局体验完整；缺点是会把 13.7 扩大成窗口管理和设置系统重构，且真实账户/文件夹数据尚未绑定，抽屉完整树会复用静态 fixture。路径 B 是先完成折叠按钮、展开 rail、窄屏 tabs/drawer 形态和防全折叠逻辑，优点是立即满足栏目可达性与状态恢复主路径，并由单测/浏览器验证；缺点是栏宽拖拽、滚动位置、完整抽屉树和配置文件迁移仍待后续。当前选择路径 B，settings 接线完成后将 `mailbox.layout.v1` localStorage 迁移到 `~/.config/mailbox/settings.json`。

### D54: 多语言先落字典与 Provider，不一次性清空全部硬编码业务文本
13.8 增加 `src/i18n.ts` 与 `I18nProvider`。字典集中管理简体中文和英文的框架文案，提供 `resolveLocale`、`translate` 和缺失键回退默认中文；Provider 从 `localStorage` 读取 locale，设置 `document.documentElement.lang`，并在外观设置中提供语言切换。当前已把主导航、设置分类、主要按钮、布局 aria、外观设置标签迁移到 `t(key)`。邮件 fixture 内容、账户名、文件夹名、部分长描述仍保留为业务/示例文本，不作为框架文案处理。

取舍：路径 A 是立即把所有 JSX 可见字符串、示例邮件、设置描述、账户/文件夹 fixture 和错误文案全部迁入字典，优点是静态 UI 表面接近完全可切换；缺点是会生成大量低价值机械 diff，且真实 Tauri 数据绑定后这些 fixture 会被删除或由后端/用户数据提供。路径 B 是先建立可测试的 i18n 框架、locale 持久化、默认中文和缺失回退，并迁移导航/设置/按钮这类稳定框架文案；优点是后续功能接入有统一入口，缺点是当前不是完整双语产品。当前选择路径 B，并在 spec 中明确后续真实文案清理时继续迁移到字典。

### D55: LLM 客户端先落 core 基础件，配置 UI 与 keyring 写入分到 15.2
15.1 增加 `crates/core/src/llm.rs`：`LlmClientConfig::from_app_config` 从 `AppConfig.llm` 生成 OpenAI-compatible endpoint、模型和超时；未配置 base/model 时回退本地 Ollama `http://127.0.0.1:11434/v1` 与 `llama3.2`。`LlmChatRequest` / `LlmChatMessage` 构造 `/chat/completions` payload，`send_llm_chat_completion` 在运行期接收 API key 并作为 Bearer token 发送，`parse_llm_chat_completion_response` 提取首个 assistant content。API key 不进入 `AppConfig`、settings 或日志。由于 `AppError` 当前未实际包含 `Ai` 分类，15.1 先映射到现有 `Auth` / `Network` / `Validation` / `Internal`；后续是否补 `Ai` category 需要统一迁移错误 DTO。

取舍：路径 A 是在 15.1 同时实现 Tauri `llm_config_set`、Windows Credential Manager 写入、连通性校验和设置 UI，优点是用户立即可配置真实 LLM；缺点是会和 15.2、15.3 的 UI/keyring/隐私总开关边界重叠，并且当前设置中心保存体系尚未整体接入 `~/.config/mailbox/settings.json`。路径 B 是先落可测试的 core 客户端和请求/响应契约，15.2 再做 UI、keyring 和连通性校验，15.3 再做外发隐私门控；优点是避免绕过隐私总开关直接暴露 AI 功能，缺点是当前没有产品 UI 可调用。当前选择路径 B。

### D56: LLM 设置接线先采用 app-level keyring 与“测试并保存”
15.2 增加 Tauri `llm_config_get` / `llm_config_set` / `llm_config_test`，并把 AI 设置面板接到真实 IPC。非敏感字段继续写 `AppConfig.llm` 并落到 `~/.config/mailbox/settings.json`；API key 写入 app-level `CredentialKind::LlmApiKey` target，当前用 nil UUID 表示应用级凭据：`mailbox/00000000-0000-0000-0000-000000000000/llm_api_key`。读取状态只返回 `has_api_key` 和 `requires_api_key`，不回显 secret。保存启用配置时默认先执行一次无邮件正文的最小 chat completion 测试，成功后才保存配置和 key；单独“测试连接”命令可使用临时输入的 key，但不持久化。

取舍：路径 A 是为每个邮箱账户单独保存 LLM API key，优点是未来可按账户隔离模型与预算；缺点是当前 AI 设置是应用级能力，账户级 key 会和后续总结/撰写的权限模型提前耦合，并增加账户删除时的凭据迁移语义。路径 B 是使用 app-level keyring target，优点是契合当前全局 AI 设置、状态读取简单且不会泄露 key；缺点是未来若要账户级模型策略，需要新增 target 迁移。当前选择路径 B。连通性校验路径也有两种：models list 更轻但 OpenAI-compatible 兼容性不稳定；最小 chat completion 更接近真实调用但会消耗一次请求。当前选择最小 chat completion，并强制使用合成提示词，避免 15.2 在隐私开关前发送邮件内容。

### D57: AI 隐私开关复用 `AppConfig.llm.enabled`，首次告知单独记账
15.3 将 `AppConfig.llm.enabled` 明确为“允许邮件正文外发到 LLM”的总开关，新增 `privacy_notice_acknowledged` 布尔字段，使用 serde default 兼容旧 `settings.json`。Tauri `llm_config_set` 在持久化启用状态前检查 `acknowledge_privacy_notice`；未确认时返回 `AI_PRIVACY_NOTICE_REQUIRED` 且不保存。前端 AI 设置面板在首次启用保存前用确认框展示目标 base URL；确认后把标志传给后端。关闭开关不清除确认记录，后续重新开启不重复打扰。

取舍：路径 A 是单独新增 `ai_privacy_get` / `ai_privacy_set` 命令，优点是配置校验和隐私开关分离；缺点是当前 AI 面板的保存流程已经需要同时处理 LLM 配置、连通性和启用状态，拆成两条 IPC 容易出现“隐私开关已开但 LLM 配置未保存”的中间态。路径 B 是在 `llm_config_set` 内强制隐私确认，优点是保存启用状态与可用配置同事务落盘，缺点是后续若要在邮件阅读窗格提供独立隐私开关，需要复用同一 helper 或新增薄命令。当前选择路径 B。

### D58: 单封总结先用进程内 job registry，持久化审计后移
15.4 增加进程内 `AI_JOBS` registry 与 Tauri `ai_summarize_message` / `ai_job_status` / `ai_cancel`。启动命令解析本地 `MessageId` 后立即返回 `job_id`，后台任务读取 `~/.config/mailbox/mailbox.sqlite` 中的 `body_ref`，再从 `~/.config/mailbox/blobs` 读取正文；正文按 `AppConfig.llm.summarize_max_input_chars` 截断，隐私开关关闭、正文缺失或空正文均进入 failed 状态，不调用 LLM。前端阅读窗格提供 AI 总结按钮、加载态、取消按钮、失败信息和截断提示。

取舍：路径 A 是引入持久化 AI job/audit 表、事件推送和可中断 HTTP 句柄，优点是重启后可恢复状态，并能直接服务 15.5/15.6 与审计；缺点是会把 15.4 扩成存储迁移、事件总线和任务调度重构。路径 B 是先用进程内 job registry 和轮询查询，优点是能验证非阻塞启动、隐私门控、截断、失败降级和用户取消主语义；缺点是应用重启后 job 状态丢失，取消是协作式取消，底层 HTTP 已发出时不会强行 abort，但完成回调会尊重 cancelled 状态。当前选择路径 B，15.5/15.6 或 AI 调用审计任务再决定是否引入持久化 job/audit 表。

### D59: 会话总结复用线程列表与 AI job，前端入口等待真实线程数据
15.5 增加 Tauri `ai_summarize_thread`，复用 15.4 的 `AI_JOBS`、`ai_job_status` 和 `ai_cancel`。后台任务使用 storage `list_thread_messages(thread_id, 500, 0)` 按时间正序读取线程邮件，逐封读取正文 blob，缺失、空白或读取失败的邮件计入 skipped；可读正文聚合后继续按 `summarize_max_input_chars` 截断，并在 LLM prompt 和最终结果中提示 skipped 数量。

取舍：路径 A 是同步实现前端会话视图按钮、thread_id 真实状态流和线程级加载/取消 UI，优点是用户能直接从 UI 触发；缺点是当前前端仍使用静态 fixture，尚未接 Tauri `message_list_thread` 的真实 thread 数据，强行加入口会产生不可用或伪造的产品路径。路径 B 是先完成后端命令和 job 语义，等真实会话视图绑定本地数据时再展示入口；优点是避免 fixture 驱动的假入口，缺点是 15.5 暂无可点击 UI。当前选择路径 B。

### D60: 智能撰写只返回建议文本，不碰草稿与发送状态
15.6 增加 Tauri `ai_draft_reply`，复用 `AI_JOBS`。命令接收用户要点、可选原邮件 `message_id` 与语气；后台任务先检查 AI 隐私开关，若有原邮件则读取正文 blob 并按 `summarize_max_input_chars` 截断作为上下文，再调用 LLM 生成可编辑草稿。结果只写入 job `result`，不写 compose draft、不入 outbox、不触发发送。

取舍：路径 A 是立即接入完整撰写器 UI，提供“接受/丢弃/插入正文/覆盖确认”工作流，优点是用户路径完整；缺点是当前撰写器仍主要是 Tauri 命令和静态壳，没有真实前端草稿状态管理，直接接入容易覆盖用户未保存内容。路径 B 是先暴露后端生成建议文本的 job API，并在 prompt 中明确不自动发送；优点是满足安全边界和后续 compose UI 可复用，缺点是当前没有可点击的撰写辅助 UI。当前选择路径 B。

### D61: POP3 后端以单 INBOX 读信接入，发送继续由 SMTP 承担
14.1 在 `crates/backends::pop3` 增加自实现 POP3 客户端与 `Pop3Backend`。客户端直接基于 Tokio TCP 与 `async-native-tls`，实现 greeting、USER/PASS、STAT、UIDL、LIST、RETR、QUIT 和可选 STLS 的协议骨架；多行响应解析处理 dot-stuffing。统一 trait 侧暴露单个合成 `INBOX` 文件夹，`MessageId` 由 account/folder/UIDL 派生，拉取正文时通过当前 UIDL 列表反查会话内序号后 `RETR`。能力模型固定为 `protocol=Pop3Smtp`、`folders=none`、`flags=local_only`、`move_messages=none`、`push=poll`、`send=none`；SMTP 发送仍由独立 `SmtpBackend` 暴露。

取舍：路径 A 是把 POP3 包装成类似 IMAP 的多文件夹/远端标志模型，优点是上层少写降级分支；缺点是 POP3 协议没有服务端文件夹、移动、持久标志或 IDLE，伪装完整能力会导致 UI 误调用不可实现操作。路径 B 是显式暴露单收件箱、轮询和本地标志，优点是忠于协议边界、错误更早暴露，并与 sync-engine 的 capability 降级要求一致；缺点是 POP3 用户无法获得服务端文件夹、已读同步和移动能力。当前选择路径 B。路径 C 是引入外部 POP3 crate，优点是少写协议解析；缺点是 Rust POP3 客户端生态较弱，且连接层后续要接账户级代理、超时和 Windows native TLS，直接自实现更可控。当前选择自实现。

### D62: JMAP 先落 Mail 基础件，当前处于未完成交接状态
14.2 当前工作树已起草 `crates/backends::jmap`，目标是先提供 JMAP Mail 基础件而非一次性完整同步器：`JmapConnectionConfig` 保存 `api_url` 与服务端 `accountId`，Bearer access token 运行期注入；低层客户端构造 `Mailbox/get`、`Email/query`、`Email/get`、`Mailbox/changes`、`Email/changes` 请求，解析 mailbox/email/changes 响应，并提供 `JmapBackend` 的统一 `MailBackend` 壳。能力模型暂定为 `protocol=Jmap`、`folders=server`、`flags=server`、`move_messages=native`、`push=poll`、`send=none`，因为当前只接 Mail 读模型，`Email/set`、`Blob/download`、`EmailSubmission/set` 和 push/event source 尚未接线。

取舍：路径 A 是直接实现完整 JMAP sync + blob 下载 + 发送，优点是 14.2 一步到位；缺点是会跨 `backends`、`sync`、`storage` 与 OAuth/token refresh，多模块爆炸，不利于交接。路径 B 是先把 JMAP request/response、capability 与本地 UUID 映射放在 `backends`，优点是纯单元测试可覆盖协议 JSON 形状，后续 sync/storage 可复用；缺点是当前 `fetch_message_body`、`set_flags`、`move_message`、`send_message` 仍返回未接线错误。当前选择路径 B。

交接状态（14.2.a/b/c/d 完成）：`JmapMethodCall` 手写 `Serialize`/`Deserialize` 为 RFC 8620 三元数组 `[methodName, arguments, callId]`，解析端 `first_response_by_call_id` 按 `methodResponses` 三元数组匹配 call id。

读模型 MVP 数据流（14.2.d）：UUID 派生与对象映射的单一真源在 `backends::jmap`（`jmap_folder_id`/`jmap_message_id`/`jmap_mailbox_to_folder`/`jmap_email_to_envelope`，确定性 UUIDv5，供 sync 复用避免漂移）。core 新增 `JmapMessageMapping`（account+email_id 唯一，folder 记当前归属）与 `JmapAccountState`（账户级 `mailbox_state`/`email_state`，区别于 IMAP 文件夹级 `UIDNEXT`）。storage `SCHEMA_VERSION=21`，新增 `jmap_account_states`、`jmap_message_ids` 两表与 CRUD；`commit_jmap_envelope_batch` 在单事务内提交信封+映射+state，state 字段用 `COALESCE(excluded, 现值)` 只推进提供的 state、`error_json` 用覆盖语义。`crates/sync::jmap` 提供 `JmapSource` 网络抽象（生产 `JmapNetworkSource` 包 `JmapClient`+token，测试用 fake）、`sync_jmap_mailboxes`（mailbox→folder upsert）、`sync_jmap_folder_emails`（`Email/query`分页+`Email/get`，分页提交不前移游标、全量后再以 `email_state()` 持久化，崩溃安全）、`sync_jmap_email_changes`（created 入库/updated 回放标志/destroyed 删除/原子前移 state，`cannotCalculateChanges` 不前移并返回标志由调用方触发全量重建）与缓存读 `JmapMailboxBackend`。`cargo fmt`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（225 passed）全过。

后续 14.2.e：blob 正文下载（`fetch_message_body` 当前返回未接线错误）、`Email/set` 标志/移动写回、`EmailSubmission/set` 发送、以及增量中服务端文件夹移动对 `messages.folder_id` 的应用（当前 `updated` 仅回放 seen/flagged，移动待全量同步纠正）。

## Open Questions

- IMAP 库（async-imap vs imap-client）——待 IDLE PoC 结果定（D4）。
- 大附件中转的存储方案（自建对象存储 vs 复用服务商网盘 API）——当前先实现直发阈值防护，不接云存储；真实 provider 后续单独定。
- 本地加密默认是否开启（安全 vs 性能/易用）——倾向默认关闭、引导开启。
- Windows ARM 上 Stalwart 官方 Windows 包目前文档主推 `x86_64-pc-windows-msvc`，若无 arm64 原生包，需要确认 x64 模拟运行或改用外部沙箱端点。

## 数据模型（核心实体）

本地 SQLite 的核心表（字段为关键项，非完整 DDL；实现期细化迁移脚本）：

- **account**：`id, email, display_name, protocol(imap|pop3|jmap|ews), auth_type(password|oauth2|app_password), server_config(json), proxy_config(json: {type:none|http|socks5, host, port, auth_ref?})——默认 none, status(active|disabled|error), created_at`。凭据与代理鉴权**不入库**，仅存 keyring 引用键。
- **identity**：`id, account_id, display_name, reply_to, signature_id, is_default`。一个 account 可多 identity。
- **folder**：`id, account_id, name, path, special_use(inbox|sent|drafts|trash|junk|archive|null), subscribed, uid_validity, uid_next, highest_modseq, parent_id`。
- **message**：`id, account_id, folder_id, uid, message_id, thread_id, from, to(json), cc(json), subject, snippet, date, flags(json: seen/flagged/answered/draft), has_attachment, size, body_ref(blob 引用), in_reply_to, references(json)`。元数据与正文分离：正文/附件存 **blob 存储**（文件系统或 sqlite blob），message 仅持引用。
- **attachment**：`id, message_id, filename, mime_type, size, blob_ref, is_inline, content_id`。
- **contact**：`id, display_name, emails(json), phones(json), org, groups(json), source(local|server), vcard_uid, updated_at`。
- **rule**（过滤规则）：`id, account_id, name, conditions(json), actions(json), priority, stop_processing, enabled, carrier(sieve|local)`。规则可编译为 Sieve 推送服务端，或本地执行。
- **sieve_script**：`account_id, name, body, is_active`。经 ManageSieve/JMAP-Sieve 管理的服务端脚本镜像。
- **forward_target**（转发目标验证）：`id, account_id, address, status(pending|active|rejected), verified_at`。
- **spam_list**（黑白名单）：`id, account_id, pattern(地址或@域名), type(allow|block), created_at`。黑名单优先白名单。
- **virtual_folder**：`id, name, scope(json: folder URI 列表,可跨账户), query(json), search_online(bool), smart_flag(inbox|sent|...|null)`。本地持久化的保存搜索/智能文件夹。
- **folder** 扩展：增 `special_use, gmail_labels(json,可选), quota_root`。
- **calendar_event** / **task**：`id, account_id, ...iCalendar 字段..., rrule, reminder, source`。
- **search_index**：FTS5 虚表（jieba-rs 预分词 token 文本），索引 subject/body/from/to/attachment_name。
- **outbox**（离线待发队列）：`id, op_type(send|flag|move|delete), payload(json), status, retry_count, created_at`。
- **sync_state**：`account_id, folder_id, cursor(json), last_synced_at, error(json)`。
- **temp_mailbox**（临时邮箱，cloudflare_temp_email）：`id, address, prefix, email_domain, token_ref(keyring 引用), include_in_unified(bool, 默认 false), created_at, last_polled_at, status(active|expired)`。其邮件复用 message 表但标记来源为临时，默认不进长期归档。

## Tauri IPC 接口面（command / event 契约）

UI(React) ↔ core 经 Tauri 通信，**所有命令异步、返回 `Result<T, AppError>`**。命名约定 `<domain>_<verb>`：

- **command（UI→core，请求/响应）**：`account_prepare_add / account_validate_prepared / account_list / account_update / account_remove / account_revalidate`；`folder_list / folder_unread_counts / folder_*`；`message_list_unified_inbox / message_list_folder(mode=flat|conversation) / message_list_thread / message_get_body / message_update_flags / message_move / message_batch`；`compose_send / compose_save_draft / compose_schedule / compose_cancel_scheduled / template_list / template_render`；`search_query(query, scope, page)`；`contact_* / calendar_* / task_*`；`mail_rule_* / rules_preview / sieve_compile / forward_target_*`；`temp_mail_*`；`ai_summarize_message / ai_summarize_thread / ai_draft_reply / ai_cancel / llm_config_*`；`settings_get / settings_set`；`theme_set(palette, mode)`。
- **event（core→UI，推送）**：`mail:new(account_id, folder_id, count)`、`sync:progress(account_id, state)`、`sync:error(account_id, error)`、`ai:chunk(job_id, delta)`（流式）、`ai:done(job_id, result)`、`outbox:flushed(op_id)`。
- 列表类命令 MUST 分页（默认 page_size=50），避免一次性传海量数据冻结 UI（防假死）。
- 长任务（同步/AI）经 event 推进，command 立即返回 job_id，可 cancel。

## 错误码体系（AppError）

统一错误枚举，跨 IPC 序列化为 `{ code, category, message, retryable }`：

- 类别：`Network`（超时/断连，retryable）、`Auth`（鉴权失败/token 失效/需重新授权）、`Protocol`（协议解析/不支持/UIDVALIDITY 变更）、`RateLimited`（服务端限流，带重试退避）、`Storage`（DB/blob 错误）、`Crypto`（加解密/口令错误）、`Ai`（LLM 调用失败/超时/未配置/隐私未开启）、`Validation`（输入非法）、`NotFound`、`Internal`。
- 每类定义稳定 `code`（如 `AUTH_TOKEN_EXPIRED`），UI 据此本地化提示与决定是否提供"重新授权/重试"动作。
- `retryable` 标志驱动自动退避重试（指数退避，上限封顶）。

## 非功能性需求（NFR）与验收基线

- **性能**：邮件列表分页加载首屏 < 200ms（本地缓存命中）；十万级邮件文件夹滚动不掉帧；全文搜索（本地索引）< 300ms 返回首页结果；启动到可交互 < 2s。
- **稳定性**：单账户同步失败不影响其他账户；IDLE 断线自动恢复；崩溃后同步可断点续传；任何后台任务不阻塞 UI 线程（防假死硬性要求）。
- **资源**：常驻内存目标 < 300MB（多账户中等规模）；连接池并发上限可配（默认每账户 ≤ 3 连接）。
- **安全**：凭据零明文落库；本地库加密开启后无主密码不可读；HTML 邮件默认不加载远程资源、脚本隔离；AI 默认不外发正文。
- **可访问性**：全键盘可操作；焦点可见(focus-visible ring)；浅/深色对比度达 WCAG AA。
- **覆盖率**：单元+集成 ≥ 80%，关键路径（同步/收发/鉴权/加密）≥ 90%，含非 mock 真实协议测试。

## 术语表

- **identity（身份）**：同一账户下的发信身份（显示名/回复地址/签名），一账户可多身份。
- **统一收件箱**：跨账户聚合的收件视图。
- **IDLE**：IMAP 长连接推送机制；**fake-idle** 为不支持时的退避轮询兜底。
- **MODSEQ/CONDSTORE/QRESYNC**：IMAP 增量同步扩展，用于高效拉取变更。
- **blob 存储**：邮件正文/附件的二进制存储层，与元数据库分离。
- **后端(backend)**：实现统一 `MailBackend` trait 的协议适配层（IMAP/POP3/JMAP/EWS）。
