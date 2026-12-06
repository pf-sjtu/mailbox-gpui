## ADDED Requirements

### Requirement: 搜索结果命中字段批量解析

一页搜索结果的命中字段（subject/body/sender/recipients/attachment_name）MUST 用常数次查询批量解析，不得按结果逐条读取 `search_index`。

#### Scenario: 一页 50 条结果

- **WHEN** 一次全文搜索返回 50 条命中
- **THEN** 命中字段标注所需 SQL 查询数为常数级（不随结果数线性增长），且返回的 `hit_fields` 内容与逐条解析等价

### Requirement: 缺失索引自愈批式写入

启动后台的「为未索引信封补 FTS」任务 MUST 使用批量插入（单事务多条 + 分词缓存），不得为每封待补邮件各起一个事务。缺失判定对 `search_index` 的集合扫描 MUST 每轮至多一次（`message_id` 为 FTS5 UNINDEXED 列，无法索引，物化集合一次比逐行相关子查询更优）。

#### Scenario: 全量已索引时的覆盖检查

- **WHEN** 索引已覆盖全部信封时执行一轮缺失检查
- **THEN** 不写入任何行，且单轮检查只物化一次 `search_index` 的 `message_id` 集合

#### Scenario: 补写百封缺失邮件

- **WHEN** 一轮检查找到 100 封未索引信封
- **THEN** 100 条 `search_index` 写入在单个事务内完成，且分词结果在批内缓存复用
