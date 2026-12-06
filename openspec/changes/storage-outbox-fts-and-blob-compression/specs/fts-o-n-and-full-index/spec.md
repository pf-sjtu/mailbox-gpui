## ADDED Requirements

### Requirement: O(N) 线性复杂度分词去重

`crates/storage/src/mappers/tokenize.rs` MUST 使用 `HashSet<String>` 在保持词元首次出现顺序的前提下执行 O(1) 均摊去重，消除 `Vec::contains` 导致的 O(N²) 分词退化。

#### Scenario: 长正文分词保持词序去重且呈线性耗时

- **WHEN** 对包含数万字符及大量重复/不重复中英文词元的正文执行 `tokenize_search_text`
- **THEN** 返回与既有去重语义一致的有序空格分隔词元串，且不在去重阶段执行线性扫描

### Requirement: 基于 search_message_rows 索引定位与全文文档增强写入

`MailboxStore::reindex_missing_search_from_envelopes` 与 `search_hit_fields_from_index_rows` MUST 通过索引表 `search_message_rows` 反查与关联 `search_index`，不得对 `UNINDEXED` 的 `search_index.message_id` 执行全虚表扫描。`MailboxStore` MUST 提供 `pub fn upsert_search_document_full(&self, account_id: AccountId, message_id: MessageId, to_cc: &str, body_text: &str, attachment_names: &str) -> AppResult<()>`，按 UTF-8 字符边界截断正文前 64 KiB 分词入库，并更新或保留既有索引列。

#### Scenario: 正文全文入库后可按收件人、正文与附件名检索并保留主题发件人

- **WHEN** 信封已入库且索引了主题与发件人，随后调用 `upsert_search_document_full` 写入 `to_cc`、超过 64 KiB 的 `body_text` 与 `attachment_names`
- **THEN** 正文按前 64 KiB UTF-8 安全截断并分词写入 `search_index` 与 `search_message_rows`，原有主题/发件人索引保留不丢失，且后续可通过收件人、截断前正文词元与附件名检索命中

#### Scenario: 补齐缺失索引跳过已索引邮件

- **WHEN** 调用 `reindex_missing_search_from_envelopes`
- **THEN** 通过 `search_message_rows` 识别未入库信封并批量补齐索引，已索引邮件不被重复写入
