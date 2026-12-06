## 1. 已落地（本轮）

- [x] 1.1 阅读器保存成功发 toast（`mail.attachmentSaved`）并保留路径行；已保存态禁用重复点击并显示 ✓。
- [x] 1.2 附件按钮 `aria-label` 含文件名与大小，同名项附位置；远端附件改用 `encoded_size` 显示大小。
- [x] 1.3 保存中显示不确定进度条（`role=progressbar`）并保留取消入口，减少大附件静默等待。
- [x] 1.4 远端附件列表失败清空旧条目并给出重试按钮。
- [x] 1.5 写作侧统一大小格式、显示「附件合计 X / 上限 25 MB」、删除按钮带具名 `aria-label`。
- [x] 1.6 修正未定义 token `--text-secondary` → `var(--muted)`；附件 chip 窄栏下名称可截断、大小与状态不被挤压。
- [x] 1.7 后端 `sanitize_filename` 拒绝全点名、剥结尾点/空格、改写 Windows 保留名，并补单测。
- [x] 1.8 门禁：前端 437 项与生产构建通过；Rust fmt/严格 Clippy/全工作区测试通过。

## 2. 性能后续（需单独变更）

- [x] 2.1 `message_attachment_bytes` 改为只解码目标附件：复用 `open_verified_read_stream` + `copy_verified_attachment`，峰值从「96 MiB 整封 + 全解析」降为「附件本身」；骨架不可用或格式超出扫描器能力时退回有界完整解析。
- [ ] 2.2 正文渲染期解码：核实结论是 mail-parser 0.11 在 `parse()` 阶段已把各 part 解码进 `PartType`，`contents()` 只是只读视图，故「渲染期不做解码」在本库实现下不可达；可做的替代是（a）正文缓存直接缓存渲染结果而不每次重解析，（b）对超大正文改按需解析。需实测决定。
- [ ] 2.3 发送侧消除附件全量 `clone()`：`compose_attachment::read_completed` 当前返回 `Vec<u8>` 的克隆，`OutboundAttachment.content` 改动为 `Arc<[u8]>` 可省一次全量拷贝（约 15 处构造/借用点需同步）；raw MIME 仍是整封 base64（+33%），彻底解决需把小节直接写入 SMTP 数据流的 writer。
- [ ] 2.4 远端附件优化分三步：①应用层按消息缓存清单（TTL 30 s，LRU 32）避免重复点击触发再次 BODYSTRUCTURE；②远端保存加每账户并发闸门 2；③会话复用与断点续传需在 `AsyncImapClient` 暴露「用现成会话取 part」的接口，并要求真实 IMAP 账户验证 SELECT/UIDVALIDITY 失效路径，风险最高，单独变更。
- [ ] 2.5 附件去重：现状是附件随完整正文 blob 存储、无内容寻址。方案是按 `blake3(附件字节)` 分桶写 `attachments/<h[0..2]>/<h>`，消息目录只留引用；需 `blob_ref` 引用计数与逐出联动改造（现有 `blob_fs`/`evict_body_cache`），属存储 schema 变更，须单独变更与迁移测试。

## 3. 产品决策后续

- [ ] 3.1 是否改用系统「另存为」对话框（含目录选择与覆盖确认），停止每次保存自动弹出资源管理器。
- [ ] 3.2 危险扩展名（`.exe`/`.bat`/`.cmd`）保存策略与 RTL 欺骗字符过滤。
- [ ] 3.3 是否为历史附件提供本地缓存（当前只随完整正文 blob 存留，并随正文逐出）。
