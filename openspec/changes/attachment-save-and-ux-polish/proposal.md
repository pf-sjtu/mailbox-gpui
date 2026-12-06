## Why

2026-11-23 对附件系统做了一次机制/性能/UIUX 审计，发现三类问题：

- **机制与安全**：`sanitize_filename` 允许全点文件名（`..`）与 Windows 保留名（`CON`/`NUL`/`COM1`），撰写附件名经 `put_attachment` 可写到父目录或直接被系统拒绝；远端附件每次保存都新建 IMAP 会话并重复拉 BODYSTRUCTURE，取消窗口仅 30 秒。
- **性能**：`message_attachment_bytes` 名义流式，实际按 96 MiB 上限整封载入再复制解码结果；正文渲染只为取附件大小就对每个附件做 base64 解码，缓存命中路径还会重放；发送侧附件多次全量 clone 再整封 base64（+33%），25 MiB 附件峰值约 110 MiB。
- **UIUX**：保存成功无 toast；保存中只有一句文字、无进度、内嵌 base64 附件不可取消；远端附件不显示大小；同类附件共用回形针图标、`aria-label` 不含文件名；已保存项仍可再次点击并静默生成「(1)」副本；列表获取失败无重试且残留旧条目；写作侧大小格式与阅读器不一致、无合计用量、删除按钮无 `aria-label`；`--text-secondary` token 未定义；窄阅读栏下附件 chip 会挤压文件名。

## What Changes

本轮先落地「零风险、可测、用户可感知」的一批：

- 保存成功发 toast（复用 `mail.attachmentSaved`）并保留路径行；已保存项禁用并显示 ✓，避免静默生成同名副本。
- 附件按钮 `aria-label` 带文件名与大小（同名项再带位置）；远端附件显示真实 `encoded_size`；保存中显示不确定进度条并保留取消入口。
- 远端附件列表获取失败清空旧条目并提供重试按钮。
- 写作侧统一大小格式、显示「附件合计 X / 上限 25 MB」、删除按钮带具名 `aria-label`。
- 阅读器 `.attachment-download-status` 改用已定义的 `var(--muted)`；附件 chip 在窄栏下名称可截断、大小与状态不被挤压。
- 后端 `sanitize_filename` 拒绝全点文件名、剥掉结尾点/空格、改写 Windows 保留名，并补单测。

## Capabilities

### New Capabilities

- `attachment-experience`：附件保存反馈、无障碍命名、重复下载抑制与文件名安全。

### Modified Capabilities

无。性能类改造（流式 IPC、避免渲染期解码、发送侧零拷贝、远端会话复用与续传、附件去重、系统另存为对话框）在 tasks 中列为后续项，避免与本轮行为改动混在一起。
