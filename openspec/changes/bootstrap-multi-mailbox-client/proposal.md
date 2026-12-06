## Why

市面主流多邮箱客户端各有结构性短板：网易邮箱大师偏云端、本地性能与隐私弱、OAuth 受授权码设备数限制；Foxmail 重本地但无独立移动端、云同步弱、迭代保守。两者均缺乏本地库加密这一隐私能力。

我们用 Rust 构建一款**多邮箱管理桌面客户端**，以"Foxmail 级本地高性能 + 网易大师级易接入与聚合 + 两者皆无的本地加密"为差异化，功能覆盖范围不低于这两款竞品。本 change 是产品的奠基蓝图：一次性定义对标竞品的**全功能 capability 契约**，再按 P0(MVP)→P1→P2 分阶段实现。

## What Changes

- 建立 Cargo workspace 多 crate 架构：Rust core 引擎（账户/同步/存储）+ 协议后端 crate + Tauri 应用外壳（仅 Windows 首发）。
- 引入**统一协议后端抽象**（trait），覆盖 IMAP/POP3/SMTP；并为 OAuth2、Exchange/EWS(Graph 优先)、JMAP 预留后端接口（高风险项 roadmap 靠后）。
- 多账户接入与一键配置引擎、OAuth2/授权码登录、统一收件箱聚合视图；**每账户可单独配置网络代理（默认无代理）**。
- 接入 cloudflare_temp_email 临时邮箱：创建/管理一次性地址、轮询收信与验证码提取。
- 本地存储层：SQLite（元数据）+ 正文 blob + FTS5 全文索引（含中文分词），敏感场景 SQLCipher 加密；增量同步 + IMAP IDLE 推送。
- 邮件撰写发送（富文本/附件/草稿/定时/签名/模板/回执）、组织（移动/标签/会话/批量/撤回）、全文与高级搜索。
- 文件夹管理（层级/特殊文件夹/虚拟文件夹/配额）、垃圾邮箱（双信号训练/黑白名单/安全渲染）、过滤规则与自动转发（Sieve 双层/防环路/自动回复）。
- 外接 LLM 的 AI 总结（邮件/会话要点提炼），含隐私开关；响应式自适应布局与可折叠栏目。
- 联系人通讯录、日历与待办（含邮件转待办）、通知与提醒（新邮件/免打扰/VIP/重要邮件）。
- 安全隐私：凭据经 keyring 存储（禁明文落库）、本地库加密、独立口令、S/MIME 与 PGP（P2）、反钓鱼。
- Tauri 应用外壳：统一收件箱 UI、多账户切换、设置中心。

## Capabilities

### New Capabilities

- `account-management`: 账户全生命周期——添加（一键配置引擎/手动）、OAuth2 与授权码鉴权、多账户与多发信身份(identity)、账户内文件夹模型、统一收件箱聚合、账户启停与删除。
- `sync-engine`: 协议后端 trait 抽象（IMAP/POP3/SMTP/JMAP/EWS）、增量同步、IMAP IDLE 推送与退避兜底、本地存储数据层（SQLite 元数据 + blob 正文 + 离线缓存）、连接池与同步调度。
- `mail-composition`: 邮件撰写与发送——富文本/HTML 与纯文本、附件与大附件中转、草稿、定时发送、多签名库、邮件模板、已读回执、群发单显。
- `mail-organization`: 邮件组织——邮件在文件夹间移动/复制、标签/标星/置顶、会话视图(threading)、批量操作、邮件撤回。
- `folders`: 文件夹管理——增删改移与层级（NAMESPACE 分隔符）、SPECIAL-USE 特殊文件夹识别/创建、订阅与同步范围、配额、Gmail 标签模型适配、统一文件夹、本地文件夹、归档、虚拟/智能文件夹、彩色标签。
- `spam-filtering`: 垃圾邮箱——Junk 文件夹发现、标垃圾/非垃圾双信号训练($Junk/$NotJunk+移动)、黑白名单(黑优先)、误判恢复隐式加白、服务端反垃圾信号展示、垃圾箱自动清理、安全渲染、可选本地过滤。
- `rules-forwarding`: 过滤规则与自动转发——统一规则引擎、服务端 Sieve(ManageSieve/JMAP-Sieve)优先+本地兜底双层、自动转发(redirect/:copy 保留副本)、转发地址验证状态机、防环路、自动回复(vacation)。
- `search`: 搜索——全文检索(FTS5)、中文分词、高级搜索（按发件人/主题/时间/附件等多条件）、搜索结果排序与高亮。
- `contacts`: 联系人/通讯录——本地联系人管理、分组、企业地址簿同步、与邮件撰写集成、名片。
- `calendar-tasks`: 日历与待办——内置日历、会议邀请(iCalendar)、与服务端日历同步、待办事项、邮件转待办。
- `notifications`: 通知与提醒——新邮件系统通知、免打扰时段、VIP/重要联系人、重要邮件提醒。
- `security-privacy`: 安全与隐私——凭据安全存储(keyring)、本地库加密(SQLCipher)、应用独立口令、S/MIME 与 PGP 加密签名、反钓鱼与安全浏览。
- `app-shell`: 应用外壳——Tauri 前后端通信(命令/事件)、统一收件箱与账户视图、**响应式自适应布局与可折叠/可转 tab 栏目、面板缩小**、设置中心、core 与 UI 解耦（为远期多端 FFI/RPC 预留）。
- `ai-assistant`: AI 助手——外接 LLM（OpenAI 兼容接口，可配置网关/模型），提供单封邮件与会话线程的 AI 总结，并为智能撰写/回复、智能分类辅助预留；含隐私开关（默认不外发正文）。
- `temp-email`: 临时邮箱——接入并管理基于 cloudflare_temp_email 的一次性邮箱（创建随机/自定义地址、轮询收信与验证码提取、独立分区管理、用完即弃），用于注册验证等场景。

### Modified Capabilities

<!-- 无：这是项目奠基 change，openspec/specs/ 当前为空。 -->

## Impact

- **新增代码**：全新 Cargo workspace（core/backends/storage/app crate）+ Tauri 前端工程，当前仓库为空，无既有代码冲突。
- **依赖**：`tauri`、`tokio`、`mail-parser`/`mail-builder`/`mail-send`/`mail-auth`(Stalwart 系)、`lettre`、`async-imap`(或 `imap-client`/`imap-next`)、`rusqlite`+`sqlcipher`、`oauth2`、`keyring`；`jieba-rs` 中文分词组件。
- **外部系统**：邮件服务商 OAuth2（Google/Microsoft）、Microsoft Graph API（M365）、Windows Credential Manager；测试用 GreenMail/Dovecot/Stalwart 沙箱。
- **许可合规**：仅借鉴 GPL/AGPL 项目(meli/Mailspring/himalaya/Stalwart)架构思路，不复制代码；依赖优先 MIT/Apache-2.0。
- **平台范围**：首发仅 Windows；core 平台无关设计，移动端/Mac/Linux 列为远期。
