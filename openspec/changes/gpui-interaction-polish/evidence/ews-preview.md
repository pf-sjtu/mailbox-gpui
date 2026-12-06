# EWS 列表预览接入草案

EWS `upsert_ews_item_with_delivery` 目前在信封写入时创建空 `snippet`。待 Exchange 附件变更合入后，在协议兼容的环境中验证 `item:Preview`，把服务器已有的纯文本预览放进同一信封写入链路。

- 在 `crates/backends/src/ews/item_req.rs` 的 `FindItem` `ItemShape` 里加入 `AdditionalProperties` 和 `FieldURI FieldURI="item:Preview"`。同一轮还应验证 `sync_items.rs` 的 `SyncFolderItems` 请求是否支持该字段。以服务端能力或相应的无效属性错误决定是否回退原有属性集，保持分页和同步状态不变。
- 在 `crates/backends/src/ews/types.rs` 为 `EwsItem` 增加可缺省的 `preview`，在 `item_resp.rs` 解析消息级 `Preview`，对特殊条目、空元素和 XML 实体保留现有错误处理。
- 在 `crates/service/src/ews_sync/items.rs` 用该字段生成有限长度的纯文本 `snippet`。已存在的 EWS 邮件只更新空摘要，按当前 ItemId 映射校验身份并同步搜索索引。没有服务器预览时由完整正文缓存后的回填逻辑处理。
- 先测 FindItem 请求与解析、字段缺失、旧版拒绝回退、增量同步游标、已存在邮件回填和已移动邮件身份；再在隔离的 EWS 端点核对展示和请求次数。

微软文档确认两种请求均可指定 `ItemShape` 的额外属性，`SyncFolderItems` 对能返回的属性另有限制。此处的 `item:Preview` 与服务端版本组合仍以隔离端点实测为准。 [FieldURI](https://learn.microsoft.com/en-us/exchange/client-developer/web-service-reference/fielduri) · [SyncFolderItems](https://learn.microsoft.com/en-us/exchange/client-developer/web-service-reference/syncfolderitems-operation)

待合入的请求和模型形状草稿

```diff
 <m:ItemShape><t:BaseShape>Default</t:BaseShape>
+  <t:AdditionalProperties><t:FieldURI FieldURI="item:Preview"/></t:AdditionalProperties>
 </m:ItemShape>

 pub struct EwsItem {
+    pub preview: Option<String>,
 }

-let snippet = String::new();
+let snippet = item.preview.as_deref().map(normalize_preview).unwrap_or_default();
```

## 第二轮实现

- `FindItem` 和 `SyncFolderItems` 均请求 `item:Preview`。按操作分别记住已拒绝该字段的客户端能力。HTTP SOAP Fault 或响应中的明确属性错误只重试同一页，保持文件夹、页大小、偏移和同步状态。鉴权及其他网络错误沿用现有路径。
- 只读取邮件条目直属的预览元素，解码 XML 字符引用和 CDATA。落库前折叠空白并截到 160 个 Unicode 字符。
- 新邮件沿用信封插入和索引路径。已有邮件在同一事务核对账户和当前 `ItemId`，仅补原有空摘要。索引缺失则创建，索引的正文为空则补预览，已有全文和其他索引字段保留。
- 回环覆盖字段受支持、HTTP 500 Schema Fault、增量属性拒绝以及重试前后的请求等价性。存储测试覆盖旧 `ItemId` 拒绝、当前摘要补写、非空摘要保护和已有全文索引保护。环境为本机合成账户，云端版本矩阵留待实际环境验证。
