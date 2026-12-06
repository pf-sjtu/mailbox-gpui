## ADDED Requirements

### Requirement: 联系人数据模型
系统 SHALL 为每个联系人维护结构化数据模型，至少包含以下字段：稳定主键 `contact_id`（UUID）、显示名 `display_name`、姓 `family_name`、名 `given_name`、拼音/排序键 `sort_key`、多条邮箱（每条含 `address` + `type`（work/home/other）+ `is_primary`）、多条电话（含 `number` + `type`）、所属账户 `account_id`、来源 `source`（manual/imported/auto_from_mail/enterprise）、组织 `organization`、职位 `title`、地址、生日、备注、头像 blob、是否 VIP、创建/更新时间戳、软删除标记 `is_deleted` 与 `etag/rev`（用于同步冲突检测）。多值字段（邮箱/电话/地址）MUST 以独立子表存储以支持任意条数。【P0】

当前阶段 SHALL 提供 core `ContactRecord` 聚合模型、SQLite `contacts` / `contact_emails` / `contact_phones` 三表、storage CRUD API 和 Tauri `contact_list` / `contact_upsert` / `contact_delete` / `contact_restore` / `contact_add_sender_from_message` 命令。邮箱按小写且移除 `+tag` 归一后全库唯一；保存时确保主邮箱唯一，未显式主邮箱则第一条邮箱为主。地址、生日、头像 blob、etag 与分组关系尚未落表。

#### Scenario: 创建含多邮箱联系人
- **WHEN** 用户新建联系人并填写两个邮箱（一个标记为主邮箱）与一个电话
- **THEN** 系统持久化该联系人及其全部子记录，`is_primary` 唯一落在被标记的邮箱上，`contact_id` 与时间戳自动生成

#### Scenario: 必填校验失败
- **WHEN** 用户保存联系人时显示名为空且未填写任何邮箱/电话
- **THEN** 系统拒绝保存并提示「至少需要显示名或一个邮箱」，不写入数据库

#### Scenario: 非法邮箱格式
- **WHEN** 用户填写的邮箱不符合 RFC 5322 基本语法（如缺少 `@`）
- **THEN** 系统在保存前标红该字段并阻止保存，已合法字段保留输入

### Requirement: 联系人增删改与软删除
系统 SHALL 支持新增、编辑、删除联系人；删除采用软删除（保留 `is_deleted` 标记与墓碑 `rev`）以便与服务端同步，并提供回收站在 30 天内恢复，超期由后台清理任务硬删除。【P0】

当前阶段 SHALL 软删除/恢复联系人并递增 `rev`；回收站 UI、30 天后台硬删除和分组成员清理将在分组任务接入后补齐。

#### Scenario: 编辑后撰写联动
- **WHEN** 用户编辑某联系人的主邮箱并保存
- **THEN** 更新持久化，且后续撰写邮件时该联系人的自动补全与展示使用新主邮箱

#### Scenario: 软删除与恢复
- **WHEN** 用户删除一个联系人，随后在回收站点击恢复
- **THEN** 该联系人 `is_deleted` 置回有效，原有子记录与分组归属一并恢复

#### Scenario: 删除正在被分组引用的联系人
- **WHEN** 用户删除的联系人仍属于某个分组
- **THEN** 系统同时移除该分组的成员引用，分组本身保留，不产生悬空引用

### Requirement: 从邮件添加联系人
系统 SHALL 支持在阅读邮件时将发件人或任一收件人「添加到联系人」，自动带入显示名与邮箱。【P0】

当前阶段 SHALL 支持 `contact_add_sender_from_message` 将邮件发件人保存为联系人；邮箱已存在时返回既有联系人，不创建重复条目。由于当前信封模型尚未持久化 To/Cc/Bcc，任一收件人的快捷保存需等待完整收件人元数据入库。

#### Scenario: 从邮件添加发件人
- **WHEN** 用户在一封邮件中对发件人选择「添加到联系人」
- **THEN** 系统以该发件人的显示名与邮箱预填新建表单供确认保存，`source` 记为 manual

#### Scenario: 添加已存在邮箱的发件人
- **WHEN** 待添加发件人的邮箱已存在于某联系人
- **THEN** 系统不创建重复条目，而是提示「该联系人已存在」并提供「打开/合并」入口

### Requirement: 联系人去重与合并
系统 SHALL 检测重复联系人并支持合并。判重主键为规范化后的邮箱（小写、去除 `+tag`、去首尾空白）；其次为「显示名 + 任一电话」精确匹配。合并 MUST 保留并集字段（多邮箱/多电话取并集去重），单值字段冲突时按优先级 `manual > enterprise > imported > auto_from_mail`，同级取最近更新者，VIP 标记取「或」，并保留所有分组归属。合并为可撤销操作（保留一次撤销快照）。【P1】

#### Scenario: 自动检测重复并提示合并
- **WHEN** 新增联系人的规范化邮箱与已有联系人一致
- **THEN** 系统提示存在重复并展示字段差异对照供用户选择合并或保留两条

#### Scenario: 合并多邮箱取并集
- **WHEN** 用户合并两个分别持有不同邮箱的同名联系人
- **THEN** 合并结果包含两个邮箱（去重），主邮箱取优先级更高来源的那条，其余设为非主

#### Scenario: 单值字段冲突按来源优先级
- **WHEN** 合并时两条联系人的组织字段不同，一条来源为 enterprise、一条为 auto_from_mail
- **THEN** 合并结果的组织字段取 enterprise 来源的值

#### Scenario: 撤销合并
- **WHEN** 用户在合并完成后立即选择「撤销」
- **THEN** 系统恢复合并前的两条独立联系人及其原始字段

### Requirement: 撰写集成与收件人自动补全
系统 SHALL 在撰写邮件输入收件人时提供自动补全。候选来源为本地联系人、企业地址簿与历史往来地址（含历史发件/收件，含未入库地址）。候选 SHALL 按综合权重排序：往来频率（次数）+ 最近往来时间（时间衰减）+ 来源权重（联系人/VIP 优先于裸历史地址）；前缀匹配优先于子串匹配。单次下拉候选数 MUST 限制为不超过 8 条，输入需达到至少 1 个字符方触发，匹配同时作用于显示名与邮箱本地部分。【P0】

当前阶段 SHALL 提供 storage `autocomplete_recipients` 与 Tauri `recipient_autocomplete`，合并有效联系人邮箱和本地历史发件人地址；同一规范化邮箱联系人覆盖裸历史地址，但保留历史次数与最近往来时间用于排序。企业地址簿在同步任务落地前先复用 `source=enterprise` 联系人参与补全；历史收件人（To/Cc/Bcc）需等待信封/头字段持久化后接入。

#### Scenario: 前缀输入返回排序候选
- **WHEN** 用户在收件人栏输入 2 个字符
- **THEN** 系统展示不超过 8 条按频率与最近时间加权排序的匹配候选，前缀匹配排在子串匹配之前

#### Scenario: 高频联系人优先
- **WHEN** 两个候选都匹配输入，但其中一个近 30 天往来明显更频繁
- **THEN** 高频候选排在前面

#### Scenario: 无匹配
- **WHEN** 用户输入的片段在联系人、企业地址簿与历史地址中均无匹配
- **THEN** 系统不显示候选下拉，且允许用户直接输入完整地址作为收件人

#### Scenario: 历史地址未入库
- **WHEN** 匹配命中的是一个仅来自历史往来、尚未保存为联系人的地址
- **THEN** 该候选仍可被选用，并在候选项上标注「未保存」且提供快捷「保存为联系人」

### Requirement: 联系人分组与群发
系统 SHALL 支持将联系人归入一个或多个分组（标签式，多对多），支持分组的增删改，并支持选择分组作为收件人群发。群发展开成员数超过阈值（默认 50）时 MUST 二次确认；展开时 MUST 对成员邮箱去重。【P1】

当前阶段 SHALL 提供 SQLite `contact_groups` / `contact_group_members`、storage 分组 CRUD/成员替换/群发展开 API，以及 Tauri `contact_group_*` 命令。群发展开选择每个有效成员的主邮箱（无主邮箱时取排序后的第一条邮箱），跳过软删除联系人，超过默认 50 人时返回 `requires_confirmation=true` 供 UI 二次确认；当前不自动发送批量邮件。

#### Scenario: 分组群发展开
- **WHEN** 用户选择某分组作为收件人
- **THEN** 撰写时自动展开为该分组全部有效成员的邮箱并去重

#### Scenario: 大分组群发二次确认
- **WHEN** 展开后的收件人数超过 50
- **THEN** 系统弹出二次确认，告知实际收件人数后方可发送

#### Scenario: 分组含已删除成员
- **WHEN** 群发展开的分组中包含已被软删除的联系人
- **THEN** 系统跳过已删除成员，仅展开有效成员

### Requirement: 企业地址簿同步
系统 SHALL 在账户为企业邮且服务端提供目录服务（LDAP / Microsoft Graph 目录）时，同步企业地址簿用于搜索与自动补全。同步 SHALL 优先增量（LDAP 用 paged result / Graph 用 delta token 持久化游标），首次为全量；企业目录条目标记 `source=enterprise` 且默认只读（不可在本地编辑后回写，除非服务端支持写入）。同步频率默认每日一次并支持手动触发。【P1】

当前阶段 SHALL 提供 `import_enterprise_contacts` 与 Tauri `contact_enterprise_import`，用于把已获取的企业目录条目写入本地联系人缓存并标记 `source=enterprise`。若企业条目邮箱与本地非企业联系人冲突，当前阶段 SHALL 跳过企业条目并返回冲突计数，不覆盖本地联系人；LDAP/Graph 真实拉取、delta 游标和每日调度留给 provider 接入任务。

#### Scenario: 首次全量同步
- **WHEN** 企业账户首次启用地址簿同步
- **THEN** 系统全量拉取目录成员，标记为 enterprise 只读，并持久化同步游标

#### Scenario: 增量同步
- **WHEN** 已存在同步游标且发起再次同步
- **THEN** 系统仅拉取自上次游标以来的新增/变更/删除条目，不重复全量

#### Scenario: 本地与企业条目冲突
- **WHEN** 同一邮箱同时存在本地手动联系人与企业目录条目
- **THEN** 系统不互相覆盖，搜索/补全各自可见，企业字段以只读形式呈现且本地编辑不影响企业源

#### Scenario: 目录服务不可达
- **WHEN** 同步时 LDAP/Graph 服务连接失败或鉴权过期
- **THEN** 系统保留上次成功同步的缓存数据，记录错误并提示，下次按退避重试，不清空已有企业联系人

### Requirement: vCard 导入导出
系统 SHALL 支持 vCard 3.0 与 4.0 的导入与导出（`.vcf`）。导入 MUST 解析 `FN`/`N`/`EMAIL`(含 TYPE)/`TEL`/`ORG`/`TITLE`/`ADR`/`BDAY`/`PHOTO`/`NOTE` 字段并映射到数据模型；导出默认 vCard 3.0（兼容性最广），可选 4.0。导入时对每条 vCard 套用去重判定。【P2】

当前阶段 SHALL 提供 storage `import_vcard_contacts` / `export_vcard_contacts` 与 Tauri `contact_vcard_import` / `contact_vcard_export`。导入支持 vCard 3.0/4.0 的折行、`FN` / `N` / `EMAIL` / `TEL` / `ORG` / `TITLE` / `NOTE` 核心字段；导出固定为 vCard 3.0。当前联系人 schema 尚未落地址、生日、头像 blob，因此 `ADR` / `BDAY` / `PHOTO` 暂不持久化。

#### Scenario: 导入多联系人 vCard
- **WHEN** 用户导入一个含多张名片的 `.vcf` 文件（3.0 或 4.0）
- **THEN** 系统逐条解析并加入联系人库，字段按映射表落入对应字段，返回成功/跳过/失败计数

#### Scenario: 导入时命中去重
- **WHEN** 导入的某张名片邮箱与已有联系人重复
- **THEN** 系统按去重规则提示合并或跳过，不静默产生重复

#### Scenario: 导出为 vCard 3.0
- **WHEN** 用户选择联系人导出
- **THEN** 系统生成默认 3.0 版本的 `.vcf`，多邮箱/多电话各输出为独立 `EMAIL`/`TEL` 行并带 TYPE

#### Scenario: 损坏或不支持版本的文件
- **WHEN** 导入的文件非合法 vCard 或为不支持的版本（如 2.1 缺失关键字段）
- **THEN** 系统跳过无法解析的条目、不中断整体导入，并在结果中列出失败条目与原因
