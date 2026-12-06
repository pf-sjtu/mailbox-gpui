## ADDED Requirements

### Requirement: 全文检索与索引范围
系统 SHALL 提供本地全文检索，索引邮件主题、正文、发件人/收件人显示名与地址、附件文件名（可选附件正文）。检索 MUST 基于 SQLite FTS5。【P0】

当前阶段 SHALL 提供 storage `search_message_results` 与 Tauri `search_query`：查询基于 FTS5 rank 排序并分页返回本地信封、命中字段、主题高亮和列表摘要高亮。命中字段按 token 级别标注 `subject/body/sender/recipients/attachment_name`，整体召回仍由 FTS5 `MATCH` 控制。高亮以结构化 span 返回，不返回 HTML，避免 UI 注入风险。由于正文原文不持久化在 FTS5 表中，当前正文命中只标注字段，正文上下文摘要后续结合正文 blob/片段缓存补齐。

#### Scenario: 关键词全文搜索
- **WHEN** 用户输入关键词搜索
- **THEN** 系统从 FTS5 索引返回主题或正文命中该关键词的邮件，按相关度或时间排序

#### Scenario: 跨字段命中
- **WHEN** 关键词同时可能出现在主题、正文与附件名
- **THEN** 系统在所有已索引字段中匹配并去重返回邮件，标注命中字段

#### Scenario: 附件正文索引开关
- **WHEN** 用户开启附件正文索引（默认关闭以控成本）
- **THEN** 系统对可提取文本的附件（如 txt/pdf/docx）抽取内容加入索引；不可解析者仅索引文件名

#### Scenario: 空查询或纯符号查询
- **WHEN** 用户提交空字符串或仅含被分词器丢弃的符号
- **THEN** 系统返回空结果或提示输入有效关键词，不报错

### Requirement: FTS5 索引增量更新与一致性
系统 SHALL 在邮件同步、移动、删除时增量维护 FTS5 索引，新邮件索引更新时延 MUST ≤2 秒；并提供索引一致性校验与重建机制。【P0】

#### Scenario: 新邮件增量入索引
- **WHEN** 新邮件被同步到本地
- **THEN** 其内容在 2 秒内加入全文索引，随即可被搜索到

#### Scenario: 删除邮件清理索引
- **WHEN** 邮件被永久删除
- **THEN** 系统从 FTS5 索引移除对应条目，搜索不再返回该邮件

#### Scenario: 索引重建
- **WHEN** 用户触发索引重建或系统检测到索引损坏
- **THEN** 系统从元数据/正文源重建 FTS5 索引，重建期间搜索可用（基于旧索引或提示进度），完成后切换

#### Scenario: 索引与正文不一致检测
- **WHEN** 一致性校验发现索引条目与正文存储不匹配
- **THEN** 系统标记并对受影响邮件触发局部重新索引，不需全量重建

### Requirement: 中文分词与混合语言检索
系统 SHALL 通过 jieba-rs 预分词管线维护 FTS5 中文检索 token，MUST 支持中英文混合文本、中文按词与按字回退、英文前缀匹配。【P0】

当前阶段 SHALL 以 `crates/storage/tests/search_index.rs` 的中文检索矩阵验证：中文词（`电子发票`）、无空格中英混排（`PDF发票`）、空格 AND 组合（`报销 审批`、`六月 发票`）、专有未登录词（`星舰票据`）、附件名命中（`付款凭证`）与负例（`不存在词`）。连续中文串默认按相邻词元/短语处理，不自动扩展为跨词模糊 AND；用户或 UI 可用空格表达组合条件，后续高级搜索可再加显式模糊模式。

#### Scenario: 中文词检索
- **WHEN** 用户搜索中文词语（如"发票"）
- **THEN** 系统正确分词并返回正文含该词的邮件，而非整串精确匹配失败

#### Scenario: 中英文混合查询
- **WHEN** 用户搜索"PDF 发票"等中英混合关键词
- **THEN** 系统对中文段用 jieba 分词、英文段按词元处理，返回同时相关的邮件

#### Scenario: 未登录词回退按字
- **WHEN** 查询含分词词典未收录的新词或专有名词
- **THEN** 系统回退到按字/N-gram 匹配，尽量召回相关结果

#### Scenario: 英文前缀匹配
- **WHEN** 用户搜索英文前缀（如 "invo*"）
- **THEN** 系统返回以该前缀开头的词命中的邮件

### Requirement: 高级搜索字段语法与组合
系统 SHALL 支持多条件组合的高级搜索：按发件人、收件人、主题、时间范围、是否含附件、所在文件夹/账户、是否未读/标星等条件组合过滤，并支持字段语法（如 `from:` `subject:` `has:attachment` `is:unread`）。【P1】

当前阶段 SHALL 提供 storage `parse_advanced_search_syntax` / `search_message_results_advanced` 与 Tauri `search_query` 统一入口。搜索框语法支持 `from:`、`subject:`、`has:attachment`、`has:no-attachment`、`is:unread`、`is:read`、`is:flagged` / `is:starred`、`is:unflagged` / `is:unstarred`；请求体支持 `account_id`、`folder_id`、`sort=relevance|created_desc|created_asc`、`created_after`、`created_before`。无法识别或空值字段作为普通全文关键词保留。时间范围当前基于本地 `messages.created_at`，不是邮件 RFC Date。

#### Scenario: 多条件组合搜索
- **WHEN** 用户搜索"发件人=X 且 时间在最近一周 且 含附件"
- **THEN** 系统返回同时满足全部条件的邮件

#### Scenario: 字段语法解析
- **WHEN** 用户输入 `from:alice subject:报销 is:unread`
- **THEN** 系统解析各字段限定符并以 AND 组合求值，返回匹配邮件

#### Scenario: 非法字段语法容错
- **WHEN** 用户输入无法识别的限定符或残缺语法（如 `from:` 后为空）
- **THEN** 系统忽略非法部分或将其作为普通关键词处理，并提示已识别的有效条件，不报错中断

#### Scenario: 时间范围边界
- **WHEN** 用户指定的结束时间早于开始时间
- **THEN** 系统提示时间范围非法并请求修正

### Requirement: 搜索范围与权限隔离
系统 SHALL 允许用户限定搜索范围（全部账户/指定账户/指定文件夹），搜索 MUST NOT 跨越账户隔离边界返回未授权账户的结果。【P1】

当前阶段 SHALL 在 `search_query` 请求体中通过 `account_id` / `folder_id` 限定范围，并由 SQL WHERE 条件在本地缓存层隔离结果。

#### Scenario: 按文件夹/账户限定范围
- **WHEN** 用户将搜索范围限定为某账户的收件箱
- **THEN** 结果仅来自该范围

#### Scenario: 加密库锁定时的搜索
- **WHEN** 本地库处于加密锁定状态（未解锁）
- **THEN** 系统不返回受保护内容的搜索结果，并提示需先解锁

#### Scenario: 统一收件箱全局搜索
- **WHEN** 用户在统一收件箱视图执行不限范围的搜索
- **THEN** 系统聚合所有已启用账户的命中结果，并标注每条结果所属账户

### Requirement: 大结果集分页与排序
系统 SHALL 对搜索结果分页返回，默认每页 50 条，支持加载更多/翻页，并支持按相关度或时间排序；大结果集 MUST 不一次性加载全部正文。【P1】

当前阶段 SHALL 通过 `limit` / `offset` 分页；全文查询默认按 FTS5 rank 排序，非全文过滤查询默认按本地 `created_at DESC` 排序；可显式切换 `created_desc` / `created_asc`。搜索结果只加载信封元数据与 FTS5 索引，不预载正文 blob。

#### Scenario: 分页加载
- **WHEN** 搜索命中结果超过单页数量
- **THEN** 系统先返回首页（默认 50 条），用户滚动或翻页时按需加载后续页

#### Scenario: 排序切换
- **WHEN** 用户将排序从相关度切换为时间
- **THEN** 系统重新排序结果，分页状态相应重置

#### Scenario: 超大结果集性能
- **WHEN** 搜索命中数万封邮件
- **THEN** 系统列表仅加载信封元数据、不预载全部正文，保持滚动流畅

#### Scenario: 搜索过程取消
- **WHEN** 用户在搜索仍在执行时修改查询或取消
- **THEN** 系统中止当前查询、丢弃过期结果，仅呈现最新查询结果

### Requirement: 搜索结果命中高亮
系统 SHALL 对搜索结果中的命中关键词进行高亮，并在结果片段中展示上下文摘要(snippet)。【P1】

当前阶段 SHALL 对信封主题与已有列表摘要返回结构化高亮 span；正文命中字段会被标注，但正文上下文摘要暂不从 blob 读取。UI MUST 将 span 当纯文本渲染，不把其拼接为可信 HTML。

#### Scenario: 命中高亮
- **WHEN** 搜索结果展示
- **THEN** 主题与正文摘要片段中命中的关键词以高亮标识

#### Scenario: 中文分词高亮对齐
- **WHEN** 命中为中文分词结果
- **THEN** 高亮 MUST 覆盖匹配到的完整词元而非错位的单字，与分词边界对齐

#### Scenario: 无可展示摘要的回退
- **WHEN** 命中字段无适合展示的文本片段（如仅附件名命中）
- **THEN** 系统展示命中来源说明（如"附件名匹配"）替代正文摘要
