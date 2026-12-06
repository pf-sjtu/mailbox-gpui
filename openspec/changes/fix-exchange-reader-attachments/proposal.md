## Why

示例公司相关 Exchange 邮件标有附件，抽查 10 封时只读接口均返回空附件列表，其中一封还留有 CID 图片引用。当前 EWS 正文请求只缓存正文和地址，完整 MIME 中的图片和文件没有进入阅读、下载链路。

## What Changes

- Exchange 邮件需要附件或 CID 图片时，按当前 `ItemId` 获取完整 MIME。
- 已经缓存过正文的历史邮件在重开时按需补齐，离线或回源失败时保留已有正文。
- 阅读器提供内嵌图片原文件保存，附件与图片复用现有 MIME 索引、应用锁和安全写盘机制。
- 原生阅读器可以显示符合既有格式和像素校验、大小不超过 512 KiB 的内嵌 PNG/JPEG。
- 用隔离的真实示例公司样本验收回源、缓存命中及保存，并记录脱敏结果。

## Capabilities

### New Capabilities

- `exchange-reader-attachments`：Exchange 邮件的附件读取、CID 显示、保存和历史缓存恢复。

### Modified Capabilities

## Impact

涉及 EWS 后端、服务层正文读取、SQLite 缓存发布、GPUI 阅读器和本机 Agent 附件入口。沿用项目的 `ItemId` 身份约定、附件大小及预览校验策略。
