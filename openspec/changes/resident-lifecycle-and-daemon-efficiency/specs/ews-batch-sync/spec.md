# ews-batch-sync Specification

## ADDED Requirements

### Requirement: EWS 批同步到期文件夹与单次发现复用
`ews_sync` SHALL 支持非空 `job.folder_ids` 过滤仅同步到期夹，并在单轮批同步中仅执行一次 `find_folders` 发现流程后将多个已同步文件夹的邮件变更合并写入数据库。

#### Scenario: 仅同步 folder_ids 指定的到期夹并合并落库
- **WHEN** 传入包含两个夹 ID 的非空 `folder_ids` 进行 EWS 批同步
- **THEN** 仅调用一次 `find_folders`，只同步列表内的到期夹，并将拉取的邮件变更在合并写事务中写入存储

### Requirement: EWS 账户级与文件夹级错误严格区分
系统 SHALL 将 HTTP `401` / `ERROR_ACCESS_DENIED` 等账户级凭证失败归类为账户鉴权失败（触发 `NeedsAuth` 与 60 分钟退避），而将单夹 `403` / `ErrorFolderNotFound` 归类为文件夹级错误（`scope = "folder"`），继续同步其余文件夹且前端不得覆盖 Inbox 正常徽标。

#### Scenario: 单夹 403 或 ErrorFolderNotFound 不触发账户级退避
- **WHEN** 某非收件箱文件夹同步返回 `HTTP 403 Forbidden` 或 `ErrorFolderNotFound`
- **THEN** `authentication_rejected` 返回 `false`，批同步继续处理其余夹并记录该夹错误，前端 `scope = "account"` 且 `inboxStatus = null` 时不覆盖 Inbox 正常状态

#### Scenario: 账户级 401 或 ERROR_ACCESS_DENIED 中止批次并进入退避
- **WHEN** 发现夹或同步夹返回 `401 Unauthorized` 或 `ERROR_ACCESS_DENIED`
- **THEN** `authentication_rejected` 返回 `true`，批同步返回错误并由调度层归类为 `NeedsAuth`（60 分钟退避）
