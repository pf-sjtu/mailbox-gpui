# GPUI 邮件交互改造回执

## 实现与验证入口

| 需求 | 实现 | 用例 |
|---|---|---|
| 摘要与留白 | `crates/storage/src/store/imap_commit.rs:164` 消除 IMAP 批量写入的主题占位；`crates/storage/src/store/search_index.rs:5` 从已有正文回填；`crates/gpui-app/src/views/message_row.rs:20` 使用真实摘要或次要信息，标准行高 74 px，信息不足时垂直居中。 | `cached_preview_keeps_current_text_and_ignores_quotes_and_signatures`、`indexing_cached_body_persists_missing_preview_without_overwriting_protocol_preview`、`empty_and_duplicate_previews_use_metadata`、`list-empty-snippet` |
| 快速筛选 | `crates/gpui-app/src/views/sidebar.rs:156` 在可用空间足够时显示两列文字，窄侧栏显示一行四个图标。具备 RadioGroup、名称、选中状态、未读计数和方向键。 | `presets_fit_narrow_sidebar_without_forcing_a_single_row`、`quick-filters-*` |
| 右键 | `crates/gpui-app/src/views/ui/context_menu.rs:75` 使用项目主题、GPUI 锚点和统一触发；`crates/gpui-app/src/views/context_actions.rs:16` 接邮件、账户和文件夹；`crates/gpui-app/src/views/reader_context.rs:105` 接正文、链接、地址和附件已提供的动作。 | `navigation_skips_disabled_items_and_wraps`、`menu-row`、`menu-row-multi`、`menu-folder`、`menu-reader` |
| 原生选区 | `crates/gpui-app/src/html_view/render/selectable.rs:12` 将现有 `StyledText` 布局注册到 GPUI 原生选区。`crates/gpui-app/src/views/reader_context.rs:27` 接主题、地址和正文；独立键位限定正文全选范围。 | `reader-selection`、`menu-reader` |
| 三类拖放 | `crates/gpui-app/src/views/drag_mail.rs:29` 接拖动预览、用户排序和服务操作；`crates/gpui-app/src/views/drag_rules.rs:68` 判定目标；账户顺序写原生偏好，文件夹顺序用现有 SQLite 元信息；`crates/service/src/folder/move_ops.rs:173` 和 `crates/storage/src/store/folders_rollback.rs:20` 接文件夹回放与确定失败恢复。 | `account_order_round_trips_and_old_settings_default_to_server_order`、`account_order_supports_before_after_and_noop`、`folder_drop_rejects_self_descendant_system_cross_account_and_unsupported_protocol`、`message_drop_rejects_current_folder_and_mixed_accounts_as_a_group`、`confirmed_remote_folder_move_failure_restores_parent_and_imap_descendant_paths`、`drag-messages`、`drag-folder-deny`、`drag-messages-commit` |
| 其他视觉问题 | `crates/gpui-app/src/views/shell_chrome.rs` 将「布局」入口与相邻图标按钮统一，并保留 tooltip 和无障碍名。 | 桌面宽度矩阵 |

## 摘要根因与范围

- EWS 创建信封时写入空摘要。已缓存且经完整正文索引入口解析的邮件可以回填。同步阶段的 EWS `item:Preview` 留待协调，见 `openspec/changes/gpui-interaction-polish/evidence/ews-preview.md`。
- IMAP 信封转换曾写入主题占位。生产批量存储路径现在过滤占位，并使用已有正文缓存索引入口回填。`crates/sync` 转换文件超出原任务可写范围，仍保留其历史输出。尚未读取正文且服务端没有预览的邮件使用列表兜底。
- POP3 已在原始邮件解析时生成摘要，Graph 解析器已读取 `bodyPreview`。真实服务端与历史库规模未经本轮验证。
- 附件文件名和收件人兜底取已载入的阅读器元数据。未打开邮件只使用列表信封可识别的信息。读取过正文后刷新列表的入口使用现有合并刷新。

## 协议与未接入操作

- IMAP 文件夹改层级使用 `RENAME`，EWS 使用 `MoveFolder`。Graph 客户端可移动消息，当前服务没有 Graph 文件夹改层级路径。POP3、JMAP、临时邮箱的服务端改层级在投放时拒绝。本地排序继续可用；仅本地文件夹走既有本地目录规则。
- 文件夹回滚走新操作携带的快照。原父级消失、旧路径已被占用、发现新的文件夹操作或远端结果不明时，需要后续同步或核验。
- 即时清空垃圾/已删除文件夹缺少现有服务入口。附件菜单仅接入现有保存到下载目录操作，系统打开和自选路径另存为尚未接入。多封邮件回复或转发无对应的单一撰写语义，保留可见禁用项。
- D1 复用了现有 `gpui-kit::base` 原生选择引擎。`gpui-component` 在当前构建中本就启用，菜单组件直接复用会缺少本任务要求的统一键盘触发与禁用说明控制，故菜单使用 GPUI 锚点自行呈现。正式 Release 和体积差留两路变更统一编译后核算。

## 门禁及人工补验

- `cargo fmt --all --check` 退出 0，无输出。
- `cargo clippy --workspace --all-targets -- -D warnings` 退出 0。末行 ``Finished `dev` profile [unoptimized + debuginfo] target(s) in 8.66s``。
- `cargo clippy -p mailbox-gpui --all-targets --features ui-harness -- -D warnings` 退出 0。末行 ``Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.28s``。
- `cargo test --workspace --no-fail-fast` 在临时用户目录退出 0，88 个测试目标，1,359 通过、0 失败、46 忽略。末行 `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`（`mailbox_windows_events` 文档测试）。完整日志 本地验收产物，未随仓库发布。OpenSSL 静态库产生已知的 MSVC 链接警告 LNK4204 / LNK4098。
- `openspec validate gpui-interaction-polish --strict` 通过。
- 私有桌面截图第一轮 18/24、第二轮 24/24、最终轮 25/25。最终轮 本地验收产物，未随仓库发布，通过全部截图 SHA-256、ARM64 PE、无原生凭据导入、内存凭据、网络拒绝和临时配置回收复核。最终采集构建 SHA-256 `2c4892c8bd8626646e8bc19e826e333ec281ca8f28f539e899bc63e5e2c950d3`，长度 97,674,752 字节。
- 评审者应按 `gpui-ui-loop.md` 第 3 节逐张查看最终原图。实现者核对了拖动、快筛、菜单及选区关键原图；独立评分未做。GUI 覆盖率与 Release 体积未测，按主线程最后限定的 fmt/Clippy/测试与隔离采集门禁执行。
- 实际 Windows 菜单键、剪贴板、边缘自动滚动、GUI 顺序重启复跑、长 HTML 同口径性能对照及 EWS 沙箱增量往返仍待补验。人工项见 `openspec/changes/gpui-interaction-polish/evidence/manual-acceptance.md`。

## 第二轮

对照原图位于 本地验收产物，未随仓库发布，本轮原图位于 本地验收产物，未随仓库发布。下表场景均有同名 PNG 和 `-dark` 版本。

| 评审项 | 改动与验证入口 | 对照图 |
| --- | --- | --- |
| P1-1 | `crates/gpui-app/src/views/ui/context_menu.rs:85` 优先在触发行外放置菜单，空间不足时限制高度并用按键滚动。菜单题名允许两行。`row_menu_uses_space_outside_the_trigger_at_both_window_edges` 及 480×420 窗口实测。 | `menu-row`、`menu-row-multi`；补 `menu-row-edge` |
| P1-2 | `crates/gpui-app/src/views/ui/context_menu/render.rs:143` 可见原因、方向键当前位置和真实禁用节点。禁用项不注册 Click，Enter 不调用。 | `menu-folder`、`menu-row-multi` |
| P1-3 | `crates/gpui-app/src/views/drag_mail.rs:33` 和该文件的 `folder_drop_verdict` 共用拒绝原因。Esc 与非法松手场景比较文件夹、排序、待处理 outbox 的 SQLite 快照。 | `drag-folder-deny`；补 `drag-folder-deny-release` |
| P1-4 | `crates/storage/src/store/attachments.rs:9` 与 `crates/service/src/message/list.rs:25` 按页批取首个非内嵌附件名。`crates/gpui-app/src/views/message_row.rs:385` 其次显示可用收件人，最后显示跨文件夹来源。无次要信息时双行居中。`attachment_precedes_recipient_and_cross_folder_source`。 | `list-empty-snippet`；补 `list-empty-snippet-single` |
| P2-1 | `crates/gpui-app/src/views/context_actions.rs:38` 按四组组织邮件菜单，复用行内图标。仅在单封且同为当前阅读邮件时标注作用范围一致的快捷键。 | `menu-row`、`menu-row-multi` |
| P2-2 | `crates/gpui-app/src/views/sidebar.rs:229` 的快筛用间距 token 和独立未读徽标。 | `quick-filters-1440`、`quick-filters-1024`、`quick-filters-480` |
| P2-3 | `crates/gpui-app/src/views/sidebar.rs:210` 的窄布局用四个等宽槽，未读计数在本槽独立定位。 | `quick-filters-narrow` |
| P2-4 | `crates/gpui-app/src/views/drag_mail.rs:45` 在树项右侧留足空间时将浮层放在树外，否则上移到窗内上方。账户和文件夹的边缘展示插入线。 | `drag-messages`、`drag-folder-deny`；补 `drag-account-order`、`drag-folder-order` |

### 服务与行为验证

- `crates/service/src/message/empty_folder.rs:11` 校验 Junk 或 Trash 后复用永久批量删除，原子提交单封邮件本地效果与必要 outbox 操作。GPUI 的清空入口使用原确认弹层。`empty_junk_removes_its_messages_without_moving_them_to_trash` 验证垃圾和已删除分别清空及收件箱保留。
- `crates/gpui-app/src/views/reader_tools.rs:55` 使用系统默认应用打开独立临时目录中已校验的附件。允许常用文档、图片和媒体；其他文件类型可保存。另存为接 GPUI 原生路径选择器。服务复用缓存 MIME 与 IMAP 远端保存校验，保留已存在的目标文件。用例 `attachment_destinations_publish_into_the_selected_or_owned_directory` 和 `explicit_attachment_destination_never_clobbers_existing_file`。Windows 外部程序持有文件时的回收与真正弹出的原生对话框列入人工补验。
- `crates/gpui-app/src/views/reader_context.rs:59` 区分页眉复制与正文全选焦点。正文空选区不写内存剪贴板，已见预头和远图占位均未进入正文复制。快捷键夹具在搜索输入框验证 Ctrl+A 的真实输入选区与 Ctrl+C 的阅读器哨兵。系统剪贴板仍按隔离约束由人工验证。矮窗合成邮件验证地址和日期可选择与复制。
- `crates/gpui-app/src/state/native_preferences.rs:117` 使用独立目录重读启动时同一份偏好文件，验证新增账户排末、删除的 ID 忽略。真正重启进程和实机拖动手感列入人工补验。
- 附件名仅取 SQLite 已有附件元数据或当前阅读器已知名称。尚无结构化的列表收件人来源时，只使用已载入的阅读器收件人或跨夹来源。未为显示一行摘要批量读取正文，也未把 FTS 的分词内容当作收件人。

### Exchange 预览

追加实现在 `crates/backends/src/ews/preview.rs`、`crates/service/src/ews_sync/items.rs` 和 `crates/storage/src/store/ews_preview.rs`。FindItem 和 SyncFolderItems 分别试探属性支持，明确拒绝时保持同一请求的偏移、游标和批次大小重试。邮件直属 Preview 按 XML 规则解码，信封摘要最多 160 字符。已存在邮件只补空摘要，事务内核对当前 `ItemId`，保留已有完整正文索引。回环及存储用例详见 `evidence/ews-preview.md`。

### 最终验收（2026-12-04 11:37 UTC）

- `cargo fmt --all --check` 退出 0，无输出。
- `cargo clippy --workspace --all-targets -- -D warnings` 退出 0，尾部为 `Finished dev profile [unoptimized] target(s) in 36.23s`。
- `cargo clippy -p mailbox-gpui --all-targets --features ui-harness -- -D warnings` 退出 0，尾部为 `Finished dev profile [unoptimized] target(s) in 10.49s`。
- `cargo test --workspace --no-fail-fast` 在临时资料目录退出 0。88 个目标，1,370 通过，0 失败，46 忽略。末项为 `mailbox_windows_events` 文档测试，尾部为 `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`。OpenSSL 静态依赖仍有既有的 MSVC 链接警告。早期一次脱敏便携运行时测试在删除自身临时文件时返回 Windows Access Denied，定向复跑和最终全量均通过。
- `openspec validate gpui-interaction-polish --strict` 通过。
- `round-20261220` 完成 51/51。复算 51 张原图哈希均匹配，PE 为 ARM64，采集 exe 长度 98,031,104 字节，SHA-256 为 `bfcf769103cbea0088d23c4e6ba2dab1822bd1802b3bb26fe61a46bb8f35ecb3`，与 UIA 复验一致。总览 SHA-256 为 `e87bc28a543b28010e6c89be42e71879cfedcfb148e51e205b09f2ba1f91d5ab`。清单确认内存凭据、网络拒绝、按 PID 回收和资料目录回收。输入桌面前后均为 Default，私有桌面已关闭。
- `menu-row-mark-five` 和 `menu-row-outside` 调用生产邮件行菜单构建入口并用方向键及 Enter 执行动作，以 SQLite 状态验证实际作用集合。两个场景的鼠标坐标命中未复现。真实右键触发与 Shift+F10 等价由 `menu-row` 和 `menu-row-multi` 验证，边缘几何由 `menu-row-edge` 验证。
- `menu-reader-link` 验证右键菜单可复制完整 URL，左键打开确认，Esc 关闭确认，拖选不会激活链接。`reader-selection-short` 验证地址和日期可独立选择与复制。`reader-copy-remote` 验证全选省略远图占位。

- 私有桌面 UIA 复验两种场景通过。系统文件夹的「重命名 · 系统文件夹不可修改」和「删除 · 系统文件夹不可修改」均为 MenuItem，`IsEnabled=false` 且无 Invoke。窄快筛可读出四个 RadioButton 名称。初次实测在旧托管 UIA 中读不到独立 description，最终将原因纳入无障碍名称后验证成功。结果和节点摘要见 `evidence/round-20261220/`。

### OpenSpec 勾选与补验

- 新勾 2.4、3.1、4.1、4.3、4.5、5.2，保留 4.2、6.5、7.4。2.3 保留已勾选，现已附实际实现和协议回环。按评审证据撤销 1.2、6.1。当前 10/25。
- 4.4 已交付清空入口和 SQLite 行为测试，账户菜单回调仍缺针对性测试。6.2 已验证磁盘重读和新账户排末，仍待完整进程重启。EWS 沙箱已覆盖 Preview 兼容，文件夹远端改层级成功、明确失败回放及后端能力矩阵仍按原规格待验。
- 独立评分及 90 分门槛待主线程复评。GUI 覆盖率、长 HTML 同口径性能、Windows 实体菜单键和剪贴板、真实拖动及边缘自动滚动待补。Release 与体积核验由主线程统一安排。原图和核验日志按本轮任务保留。

## 第三轮

交付核验时间 **2026-12-04 12:28:30 UTC**。第三轮主矩阵、23 张第二轮对照原图和门禁日志尾部见 [round-20261234](round-20261234/)。移动补拍保存在 [move-replay](round-20261234/move-replay/)。

| 评审项 | 改动与验证入口 | 第二轮 → 第三轮原图 |
| --- | --- | --- |
| V1 边缘菜单 | `crates/gpui-app/src/views/ui/context_menu/render.rs:68` 绘制滚动条，方向键选中末项时滚至底部，项目仍为 28px 点击目标。`crates/gpui-app/src/harness/polish/checks.rs:133` 检查 480×420 窗口中末项「删除」为活动项，整行落在菜单视口内。 | `before/menu-row-edge.png`、`before/menu-row-edge-dark.png` → `menu-row-edge.png`、`menu-row-edge-last.png` 及两个深色版本。 |
| V2 矮窗正文 | `crates/gpui-app/src/views/reader_widgets.rs:63` 在矮窗内用单行主题和可展开详情。`crates/gpui-app/src/views/remote_view.rs:76` 收紧远图提示。`reader_occupancy` 以整个 GPUI 客户区为分母。远图、AI 摘要和附件夹具在 480×420 为 **66.19%**，在 1024×600 为 **76.33%**，浅色与深色一致。地址和日期仍由 `compact_header` 验证可展开、选择和复制。 | `before/reader-selection-short.png` → `reader-selection-short.png`。远图与附件合成件另见 `reader-compact-480.png`、`reader-compact-1024.png` 及各自深色版，第二轮没有同尺寸同合成件原图。 |
| F1 移动失败恢复 | `crates/service/src/message/batch/executor.rs:312` 随移动意图保存来源文件夹。`crates/storage/src/store/folders_rollback.rs:4` 在失败事务内归位，保留日期、行 ID 与后来移动。`crates/service/src/outbox_worker/replay.rs:355` 广播明确拒绝或待核验。`message_move_rejection_restores_source_success_stays_and_unknown_is_held` 与 `crates/gpui-app/src/harness/polish/replay.rs:8` 验证同账户三封邮件分别归位、留在归档和进入远端核验。拒绝画面另外断言原列表读回和失败原因。 | `before/drag-messages-commit.png` → `move-replay/drag-messages-commit.png`；第二轮缺失败与待核验画面，第三轮补 `move-replay/drag-messages-rejected.png`、`move-replay/drag-messages-unknown.png`。 |
| F2 清空范围和反馈 | `crates/service/src/message/empty_folder.rs:102` 在账户同步许可内执行远端操作，明确成功后分批清缓存。`crates/gpui-app/src/views/overlays.rs:357` 显示确认范围，`crates/gpui-app/src/views/folder_actions.rs:35` 显示进行中、完成、拒绝或待核验。`empty_folder_uses_server_uid_range_and_stops_after_store_rejection`、`ews_empty_folder_confirms_server_scope_and_propagates_rejection`、`exchange_folder_writes_change_local_state_only_as_confirmed` 验证协议范围和拒绝。 | `before/menu-trash.png` → `menu-trash.png`，并补 `empty-trash-confirm.png`、`empty-trash-denied.png`。拒绝画面由采集版网络禁用触发，协议确认成功走回环测试。第二轮缺确认和结果画面。 |
| V3 未读徽标 | `crates/gpui-app/src/views/ui.rs:220` 让计数紧跟快筛标签，格子仍等宽。`presets_fit_narrow_sidebar_without_forcing_a_single_row` 检查断点。 | `before/quick-filters-480.png` → `quick-filters-480.png`，另有两轮深色版。 |
| V4 拖放遮挡 | `crates/gpui-app/src/views/drag_mail.rs:39` 与 `crates/gpui-app/src/views/shell_layout.rs:142` 让有效候选和拒绝提示使用拖动期间的底部空间。候选树行仍就地保留高亮、插入线和禁止线。现有 harness 同时断言 Esc 取消前后的存储一致。 | `before/drag-messages.png`、`before/drag-folder-deny.png`、`before/drag-account-order.png`、`before/drag-folder-order.png` → 同名第三轮原图。 |
| V5 正文与附件菜单 | `crates/gpui-app/src/views/reader_context.rs:163`、`:291` 复用操作图标，三项以内菜单缩窄。`crates/gpui-app/src/harness/polish/checks.rs:210` 点击地址菜单并验证隔离剪贴板内容。 | `before/menu-reader.png`、`before/menu-attachment.png` → 同名第三轮原图及深色版，另补 `menu-reader-link.png`、`menu-reader-address.png`。 |
| V6 失焦选区 | `crates/gpui-app/src/html_view/render/selectable.rs:128` 保留选区，阅读焦点移开时降低填充透明度。`crates/gpui-app/src/harness/polish/input.rs:30` 核对搜索框和撰写框的实际 Ctrl+A 选区、Ctrl+C 绑定归属和阅读器剪贴板哨兵。 | `before/reader-input-shortcuts.png` → `reader-input-shortcuts.png`，另有两轮深色版和第三轮 `compose-input-shortcuts.png`。 |

### 清空的协议范围

- **IMAP** 在单个已选定的 Junk 或 Trash 会话内搜索服务器当前 UID，标记搜索范围为已删除，支持 UIDPLUS 或 IMAP4rev2 时使用 UID EXPUNGE，否则对选定文件夹使用 EXPUNGE。回环测试覆盖两种清除命令及标记被拒绝后停止。代码见 `crates/backends/src/imap/movecopy.rs:9`、`crates/backends/src/imap/write_steps.rs:88`。
- **Exchange EWS** 使用 EmptyFolder HardDelete，并将 DeleteSubFolders 设为 false。确认响应成功后清理本机缓存。已用服务回环验证明确拒绝时原缓存保留。代码见 `crates/backends/src/ews/ops.rs:9`。 [微软 EmptyFolder 协议](https://learn.microsoft.com/en-us/exchange/client-developer/web-service-reference/emptyfolder-operation)
- **其他后端与纯本地文件夹** 只清理确认时记录的本机邮件，并显示实际覆盖数量。只读策略和 Junk／Trash 校验继续适用。结果未知时保留缓存并提示等待同步核验。服务器已成功但缓存清理遇阻时，界面说明服务器已清空、本机列表等待同步。

### 门禁与采集核验

- `cargo fmt --all --check`、全工作区严格 Clippy、`ui-harness` 严格 Clippy 以及 `openspec validate gpui-interaction-polish --strict` 均通过。门禁输出见 [gates.txt](round-20261234/gates.txt)。
- `cargo test --workspace --no-fail-fast` 共 88 个目标，1,374 通过、0 失败、46 忽略。末尾 `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`。EWS Preview、缓存修复与附件保存、失败时保留旧正文的原回归均通过。OpenSSL 静态库仍有既有的 MSVC `LNK4204` PDB 警告。
- 主矩阵 33/34 成功，33 张 PNG 逐张复算哈希。移动夹具曾按账户公平查询一次取三封邮件，而该查询每账户只返回一条，主矩阵因此保留一项失败记录。补拍改为逐条认领实际待处理操作，3/3 通过并逐张复算哈希。补拍程序为 ARM64 `0xAA64`，98,309,120 字节，SHA-256 为 `8753c8a6643c5a24c7214e6738860611153679a8c5e5b360501eea63e2e745bc`。 [主矩阵](round-20261234/manifest.json) · [补拍](round-20261234/move-replay/manifest.json)
- 采集按 PID 串行启动和回收，所有归档帧的资料目录均已回收，凭据为内存后端且网络被禁用。两批的输入桌面前后均为 Default，前台窗口和鼠标位置未被采集操作改变，私有桌面已关闭。 [主矩阵隔离](round-20261234/desktop-isolation.json) · [补拍隔离](round-20261234/move-replay/desktop-isolation.json)

### 勾选与人工补验

- 新勾 **6.1、6.3、6.4**。保留 **4.3**，五封多选和三封选区外真实右键均经生产菜单改变预期的 SQLite 邮件集合。保留 **4.5**，正文、链接和地址的隔离剪贴板断言以及附件菜单场景均有证据。撤销 **5.2**，搜索和撰写框有选区时的系统剪贴板实写仍待验。当前 **12/25**。
- `account_order_reopened_from_disk_appends_new_accounts_and_ignores_deleted_ids` 由另一进程读取保存的账户排序文件，通过。**6.2** 仍需原生应用的完整重启，以及同级文件夹拖放后的重载。EWS 改层级成功和拒绝回滚已在协议沙箱验证。
- 系统鼠标拖动和边缘滚动、Windows 实体菜单键、系统剪贴板、原生附件对话框及真实服务端版本矩阵留给 [人工补验](manual-acceptance.md)。GUI 覆盖率与正式 Release 体积本轮没有测量。正式 Release 未构建或替换。独立评分与最终收敛由主线程复评，**7.1** 保持待验。
## 第四轮

本轮对应第三轮评审 A1–A8。对照基线中的 18 张第三轮原件已经按原清单复算，来源与 SHA-256 见 [基线清单](round-4/before/manifest.json)。前后原图及门禁摘要见 [第四轮证据](round-4/)。

| 发现 | 实现与验证 | 第三轮 → 第四轮 |
| --- | --- | --- |
| A1 清空普通文件夹 | `crates/backends/src/imap/folders.rs:205` 完成 LIST／XLIST 协商并检查 tagged OK。`crates/storage/src/store/protocol_sync_state.rs:12` 持久化按账户、文件夹、实际路径的证据。`crates/service/src/folder/roles.rs:9`、`crates/service/src/message/empty_folder.rs:98` 和 `crates/gpui-app/src/views/context_actions.rs:269` 共用角色检查，写入前再校验远端角色和已知 UIDVALIDITY。`list_and_xlist_resolve_roles_without_mistaking_nested_names`、`empty_folder_uses_confirmed_roles_and_rejects_legacy_nested_names`、`parses_folders_with_special_use`、`exchange_folder_writes_change_local_state_only_as_confirmed`。 | `before/menu-trash.png`、`before/empty-trash-confirm.png` → `menu-trash.png`、`empty-trash-confirm.png`。第三轮的嵌套误判来自源码，第四轮补实际嵌套菜单 `menu-ordinary-trash.png`、`menu-ordinary-junk.png`。 |
| A2 IMAP 部分成功 | `crates/backends/src/imap/write_steps.rs:91` 区分 STORE 未确认与已确认标删。`crates/service/src/message/empty_folder.rs:169` 对后者安排指定文件夹同步。`crates/gpui-app/src/views/folder_actions.rs:76` 展示部分结果、详情和重新确认入口。`empty_folder_reports_store_success_when_expunge_is_rejected_or_lost` 覆盖 tagged NO、BAD 和断线。 | `before/empty-trash-denied.png` → `empty-trash-denied.png`、`empty-trash-partial.png`。部分结果画面由隔离夹具送入同一个生产反馈入口。 |
| A3 移动反馈 | `crates/service/src/message/batch/executor.rs:53` 关联邮件与 outbox ID，`crates/service/src/outbox_worker/replay.rs:361` 发布远端结果，`crates/gpui-app/src/views/move_feedback.rs:184` 按批次显示待确认、成功、拒绝、待核验及各自的撤销期限。`crates/storage/src/store/folders_rollback.rs:4` 衔接同封邮件的连续回滚。`consecutive_moves_keep_rejection_and_confirmation_even_when_reply_arrives_first`、`consecutive_moves_of_the_same_message_preserve_success_or_restore_the_original_folder`。 | `before/drag-messages-commit.png`、`before/drag-messages-rejected.png`、`before/drag-messages-unknown.png` → 同名第四轮截图。 |
| A4 指针预览 | `crates/gpui-app/src/views/drag_mail.rs:38` 把徽标锚定在指针旁，`crates/gpui-app/src/views/shell_layout.rs:143` 用浮层显示拒绝原因。应用内场景对比 Esc 前后存储快照，并把悬停指针和实际徽标几何写进清单。 | `before/drag-messages.png`、`before/drag-folder-deny.png` → 同名图和深色图。 |
| A5 菜单滚动条 | `crates/gpui-app/src/views/ui/context_menu/render.rs:67` 用实际溢出减去内边距容差控制提示。边缘场景检查方向键选中末项与整行可见。 | `before/menu-reader.png`、`before/menu-attachment.png`、`before/menu-row-edge-last.png` → 同名图及短菜单深色图。 |
| A6 地址图标 | `crates/gpui-app/src/views/reader_context.rs:247` 用共享的复制和邮件图标。应用内地址菜单仍验证复制内容。 | `before/menu-reader-address.png` → `menu-reader-address.png`。 |
| A7 长错误 | `crates/gpui-app/src/views/folder_actions.rs:76`、`crates/gpui-app/src/views/move_feedback.rs:184` 和 `crates/gpui-app/src/views/overlays.rs:190` 把协议原因留在详情，状态行提供目标和下一步。 | `before/empty-trash-denied.png`、`before/drag-messages-rejected.png` → 同名图，另补英文 480×420 长错误详情。 |
| A8 矮窗附件 | `crates/gpui-app/src/views/reader_widgets.rs:140` 给矮窗页眉添加带附件数量提示和无障碍名称的跳转按钮。`crates/gpui-app/src/harness/polish/checks.rs:217` 实际点击并核对阅读区滚动。 | `before/reader-compact-480.png`、`before/reader-compact-480-dark.png` → 同名图及跳转后画面。 |

### 清空角色和范围

| 路径 | 角色判定 | 执行范围 |
| --- | --- | --- |
| IMAP | 完整 LIST 的 SPECIAL-USE／XLIST 角色，包括旧式 `\Spam`。服务器没有报告角色且未声明角色扩展时，才按该条目分隔符匹配根目录或 INBOX 直接子级的完整系统名。旧记录等首次角色刷新，期间保留原系统文件夹写保护。 | 在同一会话重新列举目标角色，校验已知 UIDVALIDITY 后只对确认的 mailbox 执行标删和清除。 |
| Exchange EWS | 使用内置 DistinguishedFolderId，清空接受 `deleteditems` 和 `junkemail`。普通 `ews:<FolderId>` 的显示名称和旧推断标签不赋予清空权限。 | EmptyFolder HardDelete，保留子文件夹。 |
| Microsoft Graph | 解析优先使用 `wellKnownName`，兼容已知别名 ID。整份响应没有角色证据时，顶层列表可按完整系统名回退。 | 本轮 Graph 回归覆盖角色解析。当前服务的 Exchange 清空使用 EWS。 |
| JMAP | 后端 `Mailbox.role` 映射 Junk／Trash。 | 只按确认时冻结的本机邮件范围清理。 |
| POP3、临时邮箱和纯本地文件夹 | POP3／临时邮箱的合成收件箱没有 Junk／Trash 角色。纯本地路径按已设定的 Junk／Trash 角色。 | 只按本机确认范围清理，并尊重账户只读策略。 |


### 门禁与隔离采集

- 核验时间 **2026-12-04 13:17:13 UTC**。`cargo fmt --all --check`、工作区严格 Clippy、`ui-harness` 严格 Clippy、`cargo test --workspace --no-fail-fast` 和 OpenSpec 严格校验全部退出 0。全量 88 个目标，**1,379 通过、0 失败、46 忽略**。测试尾行 `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`。构建日志仍包含 OpenSSL 静态库的既有 MSVC 链接警告。 [门禁尾部](round-4/gates.txt)
- 主批次 **29/29**。逐张复算 PNG SHA-256 和尺寸。采集程序是 ARM64 PE `0xAA64`，98,529,792 字节，SHA-256 `dcff43af8119cb82d11cb71b60335c2986c2b371b2699fba9eea4f53421d1895`。以哈希命名的原 exe 保留在 本地验收产物，未随仓库发布，与 manifest 一致。门禁重跑另包含不改变采集行为的 Clippy 整理和夹具代码拆分。 [采集清单](round-4/manifest.json) · [二进制回执](round-4/capture-binary.json) · [截图总览](round-4/contact-sheet.png)
- 合法目标浅深两图的徽标偏移均为 **(+15.00, +22.33)**，非法目标均为 **(+15.67, +22.33)**，单位为 GPUI 逻辑像素。坐标来自夹具在同一场景内派发的指针位置以及实际绘制的徽标左上角。480×420 附件跳转后附件按钮完整可见，英文详情在同尺寸换行并使用已有的滚动内容区。 [拖放和阅读器原图](round-4/)
- 每场景均断言内存凭据、网络禁用、目标进程退出和临时资料回收，采集程序通过原生凭据导入检查。输入桌面前后均为 Default，私有桌面已关闭。办公桌面发生了独立输入活动。 [私有桌面回执](round-4/desktop-isolation.json)
- EWS MIME、阅读器回源和解析、正文缓存及 ItemId 五个核心文件与并行附件变更基线逐字节一致。附件修复成功与失败保留旧正文的回归均通过。验收使用隔离 ARM64 Debug 程序。

### 勾选与补验

- **6.3、6.5** 保留勾选，分别补齐移动结果和指针跟随证据。**3.1** 因缺拖窄侧栏画面改回待验，当前 **11/25**。**4.4** 的嵌套目录安全用例已通过，账户菜单的针对性测试仍待补。**7.1** 待主线程独立复评。**7.2** 的命令门禁已通过，GUI 覆盖率未重测。正式 Release 及体积差仍由主线程统一核验。
- 实体鼠标、系统菜单键、剪贴板、边缘自动滚动、完整应用重启和真实服务器版本矩阵见 [人工补验](manual-acceptance.md)。部分清空的应用截图采用结果夹具，实际协议分支由回放测试覆盖。重同步在真实服务端对已有已标删邮件的结果尚待人工复跑。



## 第五轮

本轮接续第四轮独立复评 R4-01 至 R4-10。范围包括清空授权、移动反馈、列表排序和高级搜索。受控协议和窗口测试使用回环或合成资料。正式 Release、真实账户和凭据不在本轮操作范围内。采集产物及门禁尾部见 [第五轮证据](round-5/)。

### 问题与验证位置

| 复评或任务 | 实现与验证 |
| --- | --- |
| R4-01、R4-02、R4-03 | 清空权限与系统保护分别在 `crates/service/src/folder/roles.rs:11` 计算，共用于目录 DTO 和服务写入。IMAP 证据以新键保存，旧键可能包含名称推断。写前重新 LIST，指定绑定同步得到的 UIDVALIDITY。测试 `empty_folder_uses_confirmed_roles_and_rejects_legacy_nested_names` 和 `list_and_xlist_resolve_roles_without_mistaking_nested_names`。对应场景 `menu-empty-unconfirmed`、`empty-role-confirm`、`menu-folder` 和两处嵌套同名菜单。 |
| R4-04 | `crates/gpui-app/src/views/move_feedback.rs:204` 按批次倒序显示，默认展开最新一批并显示目标、数量；较早批次可展开。待核验详情显示邮件主题、来源和目标。测试 `four_batches_keep_latest_visible_and_names_distinct`、`consecutive_moves_keep_rejection_and_confirmation_even_when_reply_arrives_first`。对应场景 `move-four-batches`。 |
| R4-05、8.1–8.4、9.2 | `crates/storage/src/mappers/search_sql.rs:35` 和 `crates/storage/src/store/sorted_pages.rs:7` 使用与排序相同的查询键续页。日期、发件人和主题适用于文件夹与搜索，相关度只在搜索中提供。窗口偏好分两类存储，切换重新载入首页。测试 `default_search_orders_by_receipt_even_when_older_mail_is_more_relevant`、`default_search_service_orders_receipt_times_across_years`、`alternate_sort_uses_the_same_keys_on_every_page`、`list_and_search_sort_preferences_round_trip_independently`。对应场景 `sort-menu`、`search-sorted`。 |
| R4-06、9.1、9.3–9.5 | `crates/storage/src/search_query/syntax.rs` 定义解析、帮助示例和补全共用的运算符；`crates/gpui-app/src/views/mail_search.rs:136` 和 `mail_search/form.rs:138` 接入提示、诊断、补全、结果数和双向面板。范围按名称、路径、账户地址或地址的本地部分映射到 ID。同名的所有匹配与当前作用域相交。无效条件忽略并提示。测试 `advanced_scope_resolves_account_name_and_folder_name_together`、`search_keeps_the_rest_of_the_query_when_a_date_is_invalid`、`search_or_only_relaxes_adjacent_words_and_phrases_remain_contiguous`、`supported_examples_and_status_completions_share_the_parser`、`advanced_fields_preserve_query_conditions`。对应场景 `search-help`、`search-help-480`、`search-advanced`、`search-diagnostic`。 |
| R4-07、R4-08 | `crates/gpui-app/src/views/folder_actions.rs:172` 区分已入队、开始同步和入队失败，保留远端核验详情及重新确认。 `crates/gpui-app/src/views/overlays.rs:331` 提示长详情可滚动，支持 Page Up、Page Down、Home、End。对应场景 `empty-trash-partial` 和 `en-US-empty-trash-partial-details`。 |
| R4-09 | `crates/gpui-app/src/views/context_actions.rs:270` 和 `crates/gpui-app/src/views/reader_context.rs:247` 对齐常用操作图标。对应场景 `menu-folder` 和 `menu-reader-address`。 |
| R4-10 | `crates/backends/src/imap/folders.rs:283` 使用各 LIST 条目的分隔符；`crates/storage/src/store/protocol_sync_state.rs:14` 将临时父 ID 映射回已有本地 ID。测试 `list_and_xlist_resolve_roles_without_mistaking_nested_names` 和 `discovered_dot_hierarchy_preserves_local_folder_identity`。对应场景 `dot-hierarchy`。 |

### 系统保护与清空真值表

表内的「可清空」仍需要通过账户策略及最终确认。清空服务使用与界面相同的判定。

| 协议和输入 | 系统保护 | 可清空 | 依据 |
| --- | --- | --- | --- |
| IMAP LIST 显式 `\Trash` / `\Junk` | 是 | 是 | 精确路径的服务器角色，写入前再 LIST；已有 UIDVALIDITY 时校验身份。 |
| IMAP `INBOX`、`\All`、`\Archive`、`\Drafts`、`\Sent`、`\Flagged`、`\Important` 或旧 `\Spam` | 是 | 否 | 协议保留名或服务器角色。 |
| IMAP 顶层 `Trash` / `Deleted Items` / `Junk`，没有角色证据 | 是 | 否 | 名称用于保护和提供用户指定。旧证据键无授权。 |
| 同一候选已显式指定且 UIDVALIDITY 一致 | 是 | 是 | 本机记录绑定账户、文件夹、协议路径和身份；撤销或身份变更即失效。 |
| IMAP 嵌套普通同名文件夹 | 是 | 否 | 保护兼容旧名称规则。嵌套同名不显示指定入口。 |
| EWS `deleteditems` / `junkemail` | 是 | 是 | DistinguishedFolderId，远端硬删除并保留子文件夹。 |
| EWS 其他已知内置角色，或历史 `ews:<id>` 命中旧系统名 | 是 | 否 | 角色或名称用于保护。符合条件并经显式指定的根目录另行授权，远端以其具体 FolderId 定位。 |
| Graph `wellKnownName` 或有效别名 ID | 是 | 解析层仅识别明确 `deleteditems` / `junkemail` | 当前服务没有 Graph 远端清空分支。 |
| JMAP 服务角色 `trash` / `junk` | 是 | 仅本机快照 | JMAP 角色路径与存储角色一致。 |
| POP3、临时邮箱合成 Inbox；普通名称且无角色 | Inbox 受保护 | 否 | 收信协议没有对应远端清空路径。 |
| 仅本地的根级垃圾邮件候选 | 名称命中时受保护 | 指定后仅清理快照 | 时点范围及邮件数在确认框展示。 |

### 日期与排序口径

第四轮主界面搜索请求没有传排序，服务和存储随后默认选择 FTS 相关度；简单搜索也用 FTS 排名。这足以造成跨年结果交错，测试先观察到旧邮件因全文相关度排在最新邮件前。新实现改为时间倒序，持久化选中的相关度可恢复原顺序。

IMAP 信封现在优先 INTERNALDATE，头部 Date 兜底。EWS 请求、解析及存储保留 DateTimeReceived，并处理 RFC3339 时区，DateTimeSent 兜底。Graph 先读取 receivedDateTime，缺失时读取实际 Date 头。JMAP 优先 receivedAt，兼容 sentAt。POP3 仍通过邮件 Date 头获得时间，临时邮箱沿用服务返回的接收时间。回归包括各协议的日期选择和 `heal_missing_dates_backfills_from_mime_date_and_skips_bare_html`。已有缓存的缺失日期继续从完整 MIME 修复；有远端数据的邮件复用协议同步和已有的有界回填。两种时间均无法取得时，仍以 NULL 保留缺失信息，查询使用入库时间作排序回退。

搜索第一页计算命中数量。相对期限固定使用第一页的时刻，旧游标与新查询或新排序不兼容。对于以旧索引兜底的普通搜索，LIKE 返回已有的有界结果；带收件人、附件名、精确短语或 OR 的查询走全文索引，以免兜底放宽条件。



### 第五轮门禁与采集

- `cargo fmt --all --check`、工作区严格 Clippy、`ui-harness` 严格 Clippy、`cargo test --workspace --no-fail-fast`、OpenSpec 严格校验均退出 0。88 个目标，**1,393 通过、0 失败、46 忽略**。全量测试尾行是 `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`。MSVC 仍报告既有静态库和 PDB 链接警告。 [门禁尾部](round-5/gates.txt)
- 复采 **27/27**，每张原图复算 SHA-256 和 IHDR 像素，确认临时资料回收与目标退出。480×700 浅深提示场景在隔离窗口中通过 Tab、Enter、Esc 和焦点返回断言；480×420 英文详情验证 End 后到达末尾，再以 Home 回到首屏。所有场景在 UI_READY 前证明内存凭据与网络禁止。采集程序为 ARM64 PE `0xAA64`，98,940,416 字节，SHA-256 `041d2065fef19e7172bd4dcb2bdda3696b600ab58f925153b5b9c6b07da32cf7`，按哈希保存原件。格式及严格 Clippy 的最终源码另含仅影响编译的显式导入整理。 [最终清单](round-5/manifest.json) · [截图总览](round-5/contact-sheet.png) · [二进制回执](round-5/capture-binary.json) · [桌面隔离](round-5/desktop-isolation.json)
- 首次采集在 480 宽场景 UI_READY 后失败，Rust 夹具与 Python 声明尺寸不同。私有桌面关闭后验证该 PID 已退出，回收该场景的合成资料。复采统一尺寸，同时修正菜单图标列后通过。 [首次清单](round-5/initial-manifest.json)
- 并行 Exchange 附件修复的两个回环 `exchange_reader_repairs_cached_body_and_saves_attachments`、`exchange_failed_mime_repair_keeps_legacy_body_and_rejects_stale_publication` 均通过。此外 EWS Preview 回环保留接收时间属性、分页与同步游标。

### 勾选与剩余验收

本轮勾选 4.4、8.1–8.4、9.1–9.5。7.1 需要主线程安排独立复评，7.2 还需量测 GUI 覆盖率，7.3 的清理条件仍保留。真实账户的角色刷新、物理滚轮与系统读屏、真实数据迁移以及重启操作仍列入 [人工补验](manual-acceptance.md)。Graph 的远端清空仍缺服务实现。正式 Release 由主线程按工程流程处理。

## 第六轮

本轮对应第五轮评审 R5-01 至 R5-13。测试使用内存库、隔离资料目录、本机回环端点和私有桌面。正式 Release、真实邮箱和真实凭据由主线程按授权另行处理。

### P1 修复与回归

| 发现 | 根因与实现 | 修复前及修复后证据 | 截图 |
| --- | --- | --- | --- |
| R5-01 清空权限与身份 | JMAP 角色曾直接放行本地快照。现在 JMAP 需要显式指定。EWS 用户指定保存名称与父级，写前按服务端 FolderId 读取目标及邮件根并逐项比对。查到改名、改父或删除时拒绝清空并撤销旧指定。IMAP 继续用写前 LIST 路径及 SELECT UIDVALIDITY 拒绝身份变化。Graph 角色识别保留，服务未提供 Graph 远端清空。代码见 `crates/service/src/folder/roles.rs:11`、`crates/storage/src/store/protocol_sync_state.rs:99`、`crates/service/src/message/empty_folder.rs:103`、`crates/backends/src/ews/ops.rs:9`。 | `jmap_remote_role_requires_explicit_assignment_before_local_cleanup` 旧分支在未指定时成功。 `ews_explicit_empty_role_rechecks_rename_move_and_removal_before_writing` 旧分支在改名后返回 Server，新分支对改名、改父和删除只发读取，只有原名原位的文件夹收到 EmptyFolder。 | `empty-role-confirm{,-dark}.png` 前后对照。角色变化错误由回环验证。 |
| R5-02 IMAP 改层级 | 旧路径用树关系猜分隔符，并裁掉父名尾部的合法字面字符。完整 LIST 现在将分隔符绑定账户和文件夹 ID，改层级拼接服务器完整父路径及原始 modified UTF-7 叶名。未缓存层级时提示先同步，分隔符不同的命名空间拒绝移动，同级排序照常。代码见 `crates/backends/src/imap/folders.rs:53`、`crates/storage/src/store/protocol_sync_state.rs:25`、`crates/service/src/folder/move_ops.rs:111`。 | `imap_reparent_uses_list_delimiter_and_keeps_wire_names_verbatim` 旧构造得到 `Reports/项目&`，应为 `Reports./&mHl27g-&-`。修复后同时验证斜杠与点、标点字面名和 outbox 载荷。 `list_and_xlist_resolve_roles_without_mistaking_nested_names` 通过回环读取 LIST 分隔符。 | 静态树沿用第五轮 `dot-hierarchy{,-dark}.png`。本轮改动以路径及协议断言为证据，新增错误提示未单拍。 |
| R5-03 历史日期分轮 | MIME 阶段用尽条数或时间预算曾返回完成。现在只有扫描耗尽并提交重置时才完成。运行循环按持久游标继续，锁定保留进度，解锁从服务入口续跑。日志记录累计更新数和待办状态。代码见 `crates/service/src/system/db.rs:144`。 | `heal_missing_dates_continues_after_the_first_slice_budget` 旧行为只回填 1,200/1,205。修复后同次运行覆盖多轮及全部 1,205 封。保留裸 HTML 跳过和旧入库日期纠正测试。 | `search-sorted{,-dark}.png` 为日期展示对照。跨轮结果由存储断言验证。 |
| R5-04 搜索与刷新分页 | FTS 零命中时旧 LIKE 路径固定最多 20 条且无续页。复用同一组排序键和稳定行 ID，游标记录选中的查询路径。后台刷新按当前顺序重取整个已加载范围并换新游标。代码见 `crates/storage/src/store/search.rs:122`、`crates/service/src/message/list.rs:236`、`crates/gpui-app/src/views/shell_data.rs:271`。 | `legacy_search_pages_all_matches_using_the_original_order` 旧首批请求 21 条只返回 20 条。新路径按 21＋21＋1 读完 43 封，命中数一致。 `search_refresh_rebuilds_the_loaded_prefix_and_continuation_after_changes` 覆盖 325 封期间新增、删除、降序移动、跨三页重新取段和续页。 `refresh_replaces_all_loaded_pages_and_rejects_a_duplicate_continuation` 验证 GPUI 更新及拒绝重复页。 | `search-sorted{,-dark}.png`。多页和刷新由测试验证。 |
| R5-05 面板回填及提交 | 旧表单显示首值并把重复字段和相对日期附在末尾。现在按解析有效值回填，标量及日期别名按最后一个有效值生效，多个范围条件保留在输入中，提交读取当前面板。字面引号使用双引号转义。代码见 `crates/gpui-app/src/views/mail_search/form.rs:33`、`crates/storage/src/search_query.rs:156`。 | `editing_advanced_fields_replaces_duplicates_and_relative_date_aliases` 旧面板显示 first，实际查询是 last。修复后验证回填、改主题、替换原相对日期、修改多范围及内嵌引号。 `advanced_fields_preserve_query_conditions` 核对完整普通往返。 | `search-advanced{,-dark}.png`。本轮夹具加入重复主题和 `7d`，显示生效主题 review 和起始时段。 |
| R5-06 OR 与短语 | 旧解析提取所有短语后追加到 MATCH 表达式，破坏 OR 的相邻位置。现在保留正向全文条件顺序，排除短语按连续 MATCH 应用到完整正向表达式。代码见 `crates/storage/src/search_query/syntax.rs:78`、`crates/storage/src/mappers/search_sql.rs:186`。 | `search_or_binds_to_the_adjacent_phrase_and_excludes_only_exact_phrases` 旧查询返回 0 封，修复后返回两封。该测试同时验证非相邻的排除词不会误排，缺少外部 AND 条件即无匹配。 | `search-help{,-dark}.png` 显示相邻词或短语语法。 |
| R5-07 文件夹可见名 | 旧 SQL 只比原始名称和路径。服务现在复用导航的中英文名称与父级消歧，把匹配范围解析成稳定 ID，再和当前范围、账户条件求交集。代码见 `crates/service/src/message/search.rs:6`、`crates/storage/src/mappers/search_sql.rs:328`。 | `search_resolves_localized_and_disambiguated_folder_names` 旧路径的 `in:收件箱` 返回空，修复后准确返回两账户收件箱。同名目录、父级区分、账户交集和无匹配均有断言。 | `search-help{,-dark}.png` 及窄屏同场景。范围匹配由服务查询验证。 |

修复前的断言见 [回归对照](round-6/baseline-failures.txt)。R5-02、R5-07 和 R5-01 两项在同一套隔离测试中临时恢复相关旧分支复现，编译后以原字节恢复修复版源码。其余是修改前直接执行的断言输出。新测试和既有协议回归的最终输出见 [门禁](round-6/gates.txt)。

### P2 处理

| 发现 | 结果 |
| --- | --- |
| R5-08 | 角色确认曾只显示文件夹和通用按钮。现在显示账户、可用的完整路径及具体动作。EWS 普通目录用真实显示名，协议 ID 保留给服务。浅深确认图均归档。 |
| R5-09 | 搜索帮助使用共享的状态值列表，并在浮层标题下提示可滚动。480×700 浅深两图及 Tab、Enter、Esc 的原有隔离断言均保留。 |
| R5-10 | 有候选的当前词延迟诊断。提交后仍报告问题，超过三项时显示剩余数量。诊断浅深对照保留无效日期以及 `is:` 候选。 |
| R5-11 | 排序菜单实体键盘锚点和焦点返回待补验。需要在受控窗口验证真实焦点及定位，同一轮未改菜单锚点。 |
| R5-12 | 快筛或分类下明确提示标题计数的筛选口径，纯结构化查询使用有效日期排序并隐藏相关度项。旧索引回退的查询结果按稳定排序续页，快筛后的精确命中数仍由窗口现有局部过滤语义决定。 |
| R5-13 | 四批展开状态的固定收起入口和滚动可达性待处理。当前隔离帧只覆盖折叠状态，实际失败和撤销的窄窗连贯交互留在人工清单。 |

### 窗口隔离与勾选

- 前后各 12 张原图，通过 SHA-256 与 PNG 尺寸复算。后图来自私有桌面 ARM64 Debug 采集程序，PE 0xAA64，99,040,256 字节，SHA-256 `4a1b3383f9a0e4be73e87455995e0c6ff6280517d6473cbe7d251406196a0d7c`。程序按哈希保留。每场景都确认合成资料、内存凭据、网络禁用、目标退出及资料回收。输入桌面前后均为 Default，私有桌面清理完成。办公桌面期间存在独立输入活动。采集早于最终的诊断、层级证据持久化、函数拆分及夹具整理，截图对应清单记录的程序。 [采集清单](round-6/manifest.json) · [前图清单](round-6/before/manifest.json) · [桌面隔离](round-6/desktop-isolation.json) · [SHA-256 与保留位置](round-6/capture-binary.json) · [截图总览](round-6/contact-sheet.png)
- `tasks.md` 保留 21/34，勾选无变化。7.1 由主线程安排独立复评。7.2 的 GUI 覆盖率和 7.3 的全局临时区清理仍待对应交付。优先复核的人工场景见 [第六轮补验](manual-acceptance.md#第六轮补验)。


### 最终门禁

- 核验时间 **2026-12-04T22:59:02+08:00**。格式检查、全工作区严格 Clippy、ui-harness 严格 Clippy、工作区全量测试和 OpenSpec strict 均退出 0。测试覆盖 88 个目标，**1,402 通过、0 失败、46 忽略**。保留 OpenSSL 静态库的既有 MSVC 链接警告（LNK4098、LNK4099、LNK4204）。完整测试及日期分轮尾部见 [门禁回执](round-6/gates.txt)。

## 第七轮

| 发现 | 根因和实现 | 修复前及回归 |
| --- | --- | --- |
| R6-01 IMAP 本地层级 | 旧路径在移动后扫描整个账户，将 `/`、`.` 和反斜杠当成通用层级分隔符。完整 LIST 按每条路径和实际分隔符建立父级，改层级在同一事务更新父级和同命名空间的子孙路径。确认远端拒绝后用同一规则恢复。新建和重命名沿用保存的分隔符及完整原始父路径。见 `crates/storage/src/store/protocol_sync_state.rs:33`、`crates/storage/src/store/folders_lifecycle.rs:33`、`crates/storage/src/store/folders_lifecycle.rs:245`、`crates/storage/src/store/folders_rollback.rs:101`、`crates/service/src/folder/ops.rs:46` 和 `:151`。 | `imap_reparent_preserves_list_namespaces_and_rewrites_only_descendants` 在旧实现上读到错误的 `Some(parent)`，期望 `None`。新用例覆盖 `/` 下的顶层 `Reports.2024`、`.` 嵌套、`^` 嵌套、两层子孙路径及具有相同前缀的其他命名空间。另有 `folder_create_and_rename_use_list_delimiters_and_preserve_literal_punctuation` 和 `confirmed_remote_folder_move_failure_restores_parent_and_imap_descendant_paths`。 |
| R6-02 搜索叠加快筛 | 旧查询先取 80 封，渲染再过滤。空列表没有虚拟行触发续页。搜索使用同一组 SQL 条件筛选未读、星标、附件、分类和未到期提醒，条件进入游标身份并参与首屏计数。筛选切换重新请求第一页。FTS 和旧索引共用过滤条件，继续使用原查询的索引选择。见 `crates/gpui-app/src/state/actions_bridge.rs:128`、`crates/gpui-app/src/views/message_list.rs:33`、`crates/service/src/message/list.rs:242` 和 `crates/storage/src/mappers/search_sql.rs:398`。 | `search_filters_before_the_first_page_and_binds_the_cursor` 在临时旁路快筛注入时返回 80 封，期望 1 封。恢复后验证五类条件各自命中第 81 封，冲突条件返回零，切换条件拒绝旧游标，以及 FTS 与旧索引结果。 |
| R6-03 高级面板条件往返 | 旧面板按冒号分支，普通词 `12:30` 进入未知字段分支后丢失。现在按正式解析器的结果识别词、排除项、运算符和诊断。面板的「其他条件」保存不能拆开的正向表达式及原始诊断片段，提交即时读取该字段。见 `crates/gpui-app/src/views/mail_search/form.rs:34`、`:90` 和 `:238`。 | `advanced_round_trip_preserves_unrepresented_query_conditions` 在旧版中解析结果的 `text` 从 `12:30` 变为空。新版使用固定参考时刻比较整份解析结果，覆盖请求的三个输入和排除短语、无效日期，并核对编辑主题后其他条件仍生效。 |

[修复前失败日志](round-7/baseline-failures.txt)

### 分隔符代码路径清单

- GPUI 的新建与重命名曾通过 `folder_actions.rs` 和 `drag_mail.rs::folder_separator` 从父子路径推断。两个生产入口现由服务读取 LIST 证据。拖放预判通过 `drag_rules.rs` 直接读取目录 DTO 带回的分隔符。
- service 的 `folder/ops.rs` 曾扫描父名中的标点、裁掉尾部标点，并从请求参数拆分重命名源路径。现保留原始父名，子级读取父夹 LIST，根级优先使用 INBOX 命名空间证据，重命名读取源夹证据。兼容字段仍可反序列化。
- storage 的 `folders_lifecycle.rs::heal_folder_parents` 和账户全树猜测已移除。 `protocol_sync_state.rs` 根据逐条 LIST 证据建立父级， `folders_lifecycle.rs` 与 `folders_rollback.rs` 按同一证据改写及恢复子孙。
- backends 的 IMAP `discover_separator` 使用默认命名空间的 `LIST "" ""` 结果，缺返回值时保留空值。常规 LIST 使用各条服务器分隔符。sync 复用 IMAP 列举结果，未发现独立的按名字猜测分隔符的路径。

### P2

| 发现 | 处理及验证 |
| --- | --- |
| R6-04 排序锚点 | 排序按钮使用自身布局边界打开菜单。私有桌面执行 Tab、Enter、方向键和 Esc，断言锚点范围、菜单项目变更和焦点恢复。 |
| R6-05 早批可达性 | 收起按钮放到滚动区外，展开时显示滚动提示。480×700 场景实际展开四批并断言收起按钮在视口。失败、核验及按时撤销的全链仍人工补验。 |
| R6-06 投放预判 | 拖放高亮前检查源和目标的 LIST 分隔符，缺失及不同分隔符分别显示本地化理由。同级排序仍走本地路径。 |
| R6-07 旧索引排序 | 服务把回退信息传给 GPUI，相关度请求回退时按钮和菜单标记实际日期排序。服务回归分别断言 FTS 和旧索引分支。 |

### 私有桌面对照

- **2026-12-04 23:43 +08:00** 完成复拍。前图 10 张、后图 18 张，逐张复算 PNG 尺寸与 SHA-256。后图程序为 ARM64 Debug PE，99,084,288 字节，SHA-256 `5efcab9c2ef731fb01d7651bc997b6699eaa248f7e9e3c210535337ad539e523`。两版程序均按哈希保留。共同场景提供前后布局对照，后版的高级表单和目录树夹具加入专门的回归数据。 [前图清单](round-7/before/manifest.json) · [后图清单](round-7/manifest.json) · [截图总览](round-7/contact-sheet.png) · [程序保留路径与哈希](round-7/capture-binary.json)
- 快筛场景实际启动查询，确认首批 80 封，再激活「星标」，等待唯一目标出现及游标清空。高级面板两主题显示冒号词、OR 组及未知运算符。目录树同时显示点分隔的子级和斜杠命名空间的顶层 `Reports.2024`。新增浅深拖放场景分别核对缺 LIST 证据和分隔符冲突时的应用内提示。旧索引场景显示实际的日期顺序。
- 每场景记录内存凭据、网络拒绝、目标进程退出和临时资料回收。私有桌面已关闭，最终采集在 900 次采样中无前台或鼠标变化，输入桌面始终为 Default。本轮构建目标为 `ui-harness` Debug。 [最终桌面隔离](round-7/desktop-isolation.json) · [首次采集诊断](round-7/initial-manifest.json)

### 人工补验及任务勾选

更新 [第七轮人工补验](manual-acceptance.md#第七轮补验)。既有 8.3、9.4、9.5 附加第七轮证据，勾选仍为 21/34。7.1 待主线程独立复评，7.2 尚缺 GUI 覆盖率测量，7.3 暂保留截图程序和临时验收资料。

### 最终门禁

- **2026-12-04 23:45:52 +08:00** 汇总。格式检查、工作区严格 Clippy、带 `ui-harness` 的严格 Clippy、全量工作区测试及 OpenSpec 严格校验均退出 0。工作区覆盖 88 个测试目标，**1,407 通过、0 失败、46 忽略**。MSVC 仍报告已有 OpenSSL 静态库链接警告 LNK4098、LNK4099、LNK4204。 [命令尾部及回归结果](round-7/gates.txt)
- 两条并行 Exchange 正文和附件回归均通过。EWS MIME 请求、正文读取、解析、正文缓存、ItemId 和阅读诊断六个核心文件与并行工作树的 SHA-256 分别一致。


## 第八轮

### 两项 P1

- **R7-01 · 完整 LIST 原子提交。** 原先目录 upsert 已把旧子目录的父级置空，父级恢复与角色证据才另起事务。现将目录插入及更新、旧本地同路径目录让位、发现 ID 到持久 ID 的映射、父级、SPECIAL-USE 和分隔符证据都纳入一次提交。失败由 SQLite 撤销整轮改动。 [LIST 事务](../../../../crates/storage/src/store/protocol_sync_state.rs#L33) · [同路径冲突](../../../../crates/storage/src/store/folders.rs#L103)
- **R7-02 · 高级面板保持搜索语义。** 原先回填把单个解码后的范围名称当成可能的范围列表，再按引号拆开。重建还会裁剪值内首尾空白、重排部分条件，并让未闭合片段吞掉后续条件。现保留原查询和各条件对应的控件。无编辑时提交原查询，修改标量或范围时只替换该控件的条件。其余原始条件和相对顺序保留。 [回填与重建](../../../../crates/gpui-app/src/views/mail_search/form/parts.rs#L28) · [共享解析与编码](../../../../crates/storage/src/search_query.rs#L182)
- 引号内用 `""` 表示字面双引号、用 `\\` 表示字面反斜杠。单独的反斜杠保持字面值。标记含空格的值时用双引号包住整个值。解析先识别右侧闭合的引号值。缺少闭合引号时诊断并跳过其所在的空白分隔片段，后面的条件继续解析。简中和英文语法帮助均说明该规则。 [词法](../../../../crates/storage/src/search_query.rs#L221) · [诊断](../../../../crates/storage/src/search_query/syntax.rs#L80) · [语法帮助](../../../../crates/gpui-app/src/catalog.json#L19)

### 目录提交边界复核

| 路径 | 事务边界 |
| --- | --- |
| 完整 LIST 和旧本地路径碰撞 | 旧本地路径让位和新远端目录使用 LIST 的外层事务。独立远端 upsert 也有一次事务。 [远端 upsert](../../../../crates/storage/src/store/folders.rs#L96) |
| 改层级与同级排序 | 目录父级、限于命名空间的子孙路径、排序及 outbox 入队合并。排序阶段报错会撤销之前的目录和队列写入。 [移动入口](../../../../crates/service/src/folder/move_ops.rs#L3) · [排序](../../../../crates/storage/src/store/folders_tree.rs#L136) |
| 重命名及子孙路径重写 | 主目录与子孙原已同事务。现将服务层的改写和入队合并，移除入队失败后的补偿重命名。 [重命名入口](../../../../crates/service/src/folder/ops.rs#L151) · [路径改写](../../../../crates/storage/src/store/folders_lifecycle.rs#L128) · [入队](../../../../crates/storage/src/store/outbox.rs#L100) |
| 远端明确拒绝后的改层级回滚 | 父级、子孙路径、原排序及 outbox 失败状态已有共同事务。沿用该边界。 [回滚](../../../../crates/storage/src/store/folders_rollback.rs#L64) · [失败状态](../../../../crates/storage/src/store/outbox_admin.rs) |

### 回归证据

- `failed_imap_list_parent_restore_rolls_back_rows_and_evidence` 在父级恢复阶段触发 SQLite ABORT。修复前独立读连接看到旧子目录的父级变为 `None`。修复后的断言覆盖旧父级、目录名称、角色、分隔符、新目录无残留及本地同路径目录保留原路径。新增 `failed_sibling_order_rolls_back_folder_move_and_outbox` 覆盖排序失败时子孙和待执行操作一起回滚。 [目录测试](../../../../crates/storage/tests/folders/imap_transactions.rs)
- `advanced_round_trip_preserves_quoted_scopes_and_incomplete_tokens` 修复前将一个带字面引号的目录名重建成两个范围。`advanced_round_trip_matches_parser_on_seeded_queries` 修复前检出引号内首尾空白丢失。固定种子生成 1,024 组条件，每组比较完整解析结果，并编辑主题后再比较一次。另用服务测试 `search_resolves_localized_and_disambiguated_folder_names` 核对含字面引号的目录和含反斜杠的主题确实匹配预期邮件。 [表单回归](../../../../crates/gpui-app/src/views/mail_search/form/parts.rs#L211) · [服务命中对照](../../../../crates/service/tests/service_flows/messages.rs#L177) · [修复前失败](round-8/baseline-failures.txt)

R7-03、R7-04 和 R7-05 后移。遵照本轮授权使用隔离测试与 Debug 采集。

### 验收与任务状态

- 最终格式检查、workspace 严格 Clippy、带 `ui-harness` 的 GPUI 严格 Clippy、全量测试及 OpenSpec strict 均通过。全量测试 88 个目标，1,411 通过、46 忽略、0 失败。MSVC 测试链接器仍报告前轮已有的 LNK4098、LNK4099、LNK4204。 [门禁尾部](round-8/gates.txt)
- ARM64 Debug 采集通过高级面板、诊断及宽窄语法帮助的浅深主题共 8 帧，另补 1 帧 1440×1100 帮助页核对底部的转义说明。首次帮助场景未收到就绪回执，另一次深色诊断写图后未在场景时限内退出。两次私有桌面均已回收，再按较短批次使用最终二进制通过。归档逐帧校验尺寸、SHA-256、内存凭据、网络拒绝及现场退出。 [截图清单](round-8/manifest.json) · [桌面隔离](round-8/desktop-isolation.json) · [采集程序](round-8/capture-binary.json)
- 9.4 保持勾选。原样往返、编辑主题、带字面引号的目录命中和高级面板两主题截图均有证据。本轮勾选总数为 21/34。

## 第九轮

### 两项 P1 与搜索 AST

- **R8-01。** 编辑发件人或主题现在替换对应的 AST 节点，原来的未读条件、残缺引号诊断和尾部普通词保持原顺序。未知节点的诊断值经闭合引号编码，序列化后仍解析为诊断节点。新主题继续生效。 [表单替换](../../../../crates/gpui-app/src/views/mail_search/form/parts.rs#L71) · [诊断序列化](../../../../crates/storage/src/search_query/ast.rs#L250)
- **R8-02。** 账户和文件夹输入共用引号列表解码，列表只剩一个值时仍会去掉分隔引号。名称本身含双引号时，按字面值编码后继续匹配原目录。 [表单范围](../../../../crates/gpui-app/src/views/mail_search/form/parts.rs#L141) · [值列表解码](../../../../crates/storage/src/search_query/ast.rs#L196)
- `SearchAst` 按原顺序持有词、短语、排除项、OR 组、含否定标志的字段、状态、日期边界、范围及未知节点。旧文本里处于独立位置或跨结构化条件的 OR 保留连接语义。表单将 OR 组、未知节点及无对应控件的条件展示在「其他条件」。有效重复标量和日期沿用最后一项生效，编辑时在首个原位置替换本控件所拥有的节点。多值范围也保留输入顺序。 [节点](../../../../crates/storage/src/search_query/ast.rs#L23) · [解析](../../../../crates/storage/src/search_query/parse.rs#L9) · [表单回填](../../../../crates/gpui-app/src/views/mail_search/form/parts.rs#L20)
- 文本框、补全、帮助示例与表单共用 AST。搜索从 AST 投影到 `AdvancedSearchQuery`，再由现有服务解析名称、绑定 SQLite 条件。FTS 消费已解码的词和短语。相对日期仍由首页或续页的固定参考时刻换算。 [查询投影](../../../../crates/storage/src/search_query/syntax.rs#L142) · [服务入口](../../../../crates/service/src/message/list.rs#L268) · [FTS](../../../../crates/storage/src/mappers/search_sql.rs#L186)
- 统一编码器 `quote_if_needed` 按值决定包引号，使用 `""` 和 `\\` 表示引号内的字面双引号与反斜杠。需要保留普通词类型、拆开的 OR 或诊断等边界时，使用带闭合值的规范表示，例如 `~word:"..."` 或 `~unclosed:"..."`。结构不变量为 `parse(serialize(ast)) == ast`，包含重复条件、值内空白和诊断内容。 [编码与序列化](../../../../crates/storage/src/search_query/ast.rs#L186) · [类型恢复](../../../../crates/storage/src/search_query/parse.rs#L75)

### 已移除的拼接路径

| 旧路径 | 本轮入口 |
| --- | --- |
| `Source.query` 的无编辑原文返回，以及 `Source.tokens` 的未编辑原文切片拼接 | `Parts::ast` 对结构化节点替换、插入或删除，`SearchAst::serialize` 逐节点输出。 [表单 AST](../../../../crates/gpui-app/src/views/mail_search/form/parts.rs#L67) |
| 表单按单个原文词再次调用搜索解析，及 `multiple_scopes` 的单项字面值回退 | 一次解析后按节点回填，范围输入用统一的引号值列表解码。 [回填](../../../../crates/gpui-app/src/views/mail_search/form/parts.rs#L20) |
| 输入补全用原文切词、替换尾词后拼接，帮助示例直接接到搜索框原文 | 补全与示例通过 AST 序列化回写。 [补全](../../../../crates/gpui-app/src/views/mail_search.rs#L263) · [示例](../../../../crates/gpui-app/src/views/mail_search.rs#L346) |

### 回归与属性测试

- `round9_edit_keeps_unread_and_unclosed_quote` 覆盖改发件人、改主题两个变体。旧实现第一次断言实际为 `None`，期望为 `Some(true)`。`round9_edit_keeps_last_scope_without_delimiter_quotes` 覆盖文件夹、账户两个变体。旧实现第一次断言读到含字面双引号的 `"Sent Items"`，期望名称为 `Sent Items`。旧实现两个测试均断言失败，进程退出 101。 [回归源码](../../../../crates/gpui-app/src/views/mail_search/form/parts/tests.rs#L2) · [修复前失败](round-9/baseline-failures.txt)
- `round9_seeded_ast_serialization_is_invertible` 直接生成 4,096 组 AST。`round9_seeded_form_edits_preserve_untouched_ast_nodes` 生成另外 4,096 组查询和表单编辑，覆盖发件人、主题、未读、账户、文件夹及日期上下界，并逐项核对未触及节点及顺序。样本包含双引号、反斜杠、冒号、空白、中文、`OR`、`-`、`*`、`NEAR`、空值和残缺片段。`round9_completion_keeps_diagnostic_and_visible_conditions` 验证补全后同一组条件仍可解析。 [AST 样本](../../../../crates/storage/src/search_query/ast_tests.rs#L102) · [表单样本](../../../../crates/gpui-app/src/views/mail_search/form/parts/properties.rs#L185)
- `round9_ast_scopes_match_single_remaining_and_literal_quoted_names` 和 `round9_ast_field_edits_keep_unread_filter_in_service` 在隔离应用库通过公开搜索入口执行 AST 文本，分别核对普通及含引号文件夹的精确邮件 ID，以及两类字段编辑后未读邮件仍命中、同样内容的已读邮件被排除。 [服务链路](../../../../crates/service/tests/service_flows/search_ast.rs#L8)

AST 编辑也覆盖两处直接相关细节。排除框把含冒号的输入当作字面排除词，空白面板新增条件按规范示例的字段、状态、日期顺序显示。 [排除框和写入顺序](../../../../crates/gpui-app/src/views/mail_search/form/parts.rs#L71) · [规范顺序断言](../../../../crates/gpui-app/src/views/mail_search/form/parts/tests.rs#L186)

### 私有桌面与任务状态

- 浅色和深色高级面板在采图前通过程序化编辑主题与范围的断言，第三帧核对日期、残缺引号诊断与补全。三张原图均为 1440×900，独立重算了 PNG 和采集二进制的 SHA-256。ARM64 Debug 采集程序为 99,167,232 字节，PE machine 为 0xAA64。 [浅色表单](round-9/search-advanced.png) · [深色表单](round-9/search-advanced-dark.png) · [诊断](round-9/search-diagnostic.png) · [截图清单](round-9/manifest.json) · [采集程序](round-9/capture-binary.json)
- 每个场景使用临时资料、内存凭据和网络拒绝，均确认进程退出及资料回收。输入桌面采集前后均为 `Default`，303 次采样没有前台或鼠标位置变化，私有桌面已关闭。 [桌面隔离](round-9/desktop-isolation.json)
- `tasks.md` 没有新增勾选。根据原始反例、属性测试、隔离命中和两主题截图，保留 9.4，整体为 21/34。7.1–7.3 仍待主线程完成独立复评、GUI 覆盖率和统一收尾。 [任务表](../tasks.md#L59)

### 最终门禁

- **2026-12-05 01:04:39 +08:00** 核验。格式检查、工作区严格 Clippy、带 `ui-harness` 的 GPUI 严格 Clippy、工作区全量测试及 OpenSpec strict 均退出 0。88 个测试目标共 1,418 通过、0 失败、46 忽略。MSVC 测试链接仍报告已有 LNK4098、LNK4099、LNK4204。真实库烟测维持默认忽略。 [门禁尾部](round-9/gates.txt)
- 本轮采用隔离 Debug 测试和采集，正式 Release 由主线程统一构建和核验。

建议由主线程在 `design.md` 增补 D7「搜索查询 AST」，记录文本和面板共用解析、结构化节点编辑、序列化往返不变量及搜索投影。

## 第十轮 · 高级搜索字面输入与短语位置

### 两项 P1

- **R9-01**。「包含的词」误用了完整查询解析器，`to:prod` 变成收件人条件，`is:read` 可反转已选的未读条件。包含与排除输入现在只生成字面词或带引号的短语节点，经同一 AST 序列化器编码。发件人、收件人等结构化字段保留归属，跨词 OR 仍可在「其他条件」编辑。重新打开时，包含和排除字段显示字面内容。顶部搜索框和「其他条件」保留需要往返的规范诊断编码，R9-03 部分改善。 [字段归属和写入](../../../../crates/gpui-app/src/views/mail_search/form/parts.rs#L120) · [字面词列表](../../../../crates/storage/src/search_query/parse.rs#L63)
- **R9-02**。旧索引和短语查询均去重，丢失了重复次数和真实邻接关系。现有 FTS5 列保留普通词及中文 n-gram，并追加有独立前缀和列内分隔符的位置序列。英文词保留顺序和重复，基本汉字逐字占位，标点编码成位置词项。正向短语、负向短语和运算符形状的字面词用相同编码查询该序列，继续共享命中、计数和续页 SQL。普通前缀仍由搜索框提供，自由文本字段里的 `review*` 按字面内容搜索。残缺查询中的尾部引号保留原普通词投影。 [索引编码](../../../../crates/storage/src/mappers/tokenize.rs#L160) · [数据库查询](../../../../crates/storage/src/mappers/search_sql.rs#L277)

### 回归证据

- 修复前 `round10_free_text_cannot_change_other_search_conditions`、`round10_free_text_accepts_literal_words_and_quoted_phrases`、`round10_advanced_literal_words_match_mail_text` 均失败。旧表单把 `to:prod` 写成第二个收件人条件，并命中邮件 002，预期命中含字样的未读邮件 001。修后同时核对非目标节点、未读状态、往返显示和实际 SQLite 正负向结果。 [测试](../../../../crates/gpui-app/src/views/mail_search/form/parts/tests.rs#L211) · [失败原始断言](round-10/baseline-failures.txt)
- 修复前 `round10_exact_phrases_preserve_positions_in_search_count_and_pages` 误纳只出现一次 `retry` 的邮件。修后核对双词、负短语、`status pending` 重复前词、中文连续和重复短语、普通词与字段组合、实际 ID、计数、偏移及键集续页。 [测试](../../../../crates/storage/tests/search_index/phrases.rs#L4) · [失败原始断言](round-10/baseline-failures.txt)
- `round10_position_repair_resumes_without_losing_legacy_terms` 用文件型隔离库模拟 v52，覆盖过期正文引用拒绝、关闭后续跑、旧普通词继续命中、无缓存缺口和后续补全。`round10_cached_mime_supplies_body_recipient_and_attachment_positions` 从临时 blob 读取真实 MIME 并验证锁定拒绝。 [迁移测试](../../../../crates/storage/tests/search_index/phrase_repair.rs#L27) · [缓存测试](../../../../crates/service/src/system/search_positions.rs#L117)

### v53 存量索引

- v53 迁移登记持久游标，后台启动和解锁流程每批最多 16 封。写入时重新检查正文引用，同一短事务写入位置序列、剩余缺口和续跑位置，批间让出写队列。缓存读取上限 16 MiB，正文索引仍只取纯文本前 64 KiB。仅从本地恢复，来源不足时保留旧普通索引并用可用信封、摘要和附件元数据补位。 [迁移入口](../../../../crates/storage/src/store/migrate.rs#L158) · [批次提交](../../../../crates/storage/src/store/search_position_repair.rs#L101) · [后台执行](../../../../crates/service/src/system/search_positions.rs#L9)
- 采用结果页提示策略。重建期间或仍有旧字段无法重建时，界面提示短语及字面词结果可能不完整，零结果也显示。可能漏掉正向命中或保留本应排除的旧邮件。提示按库保守判断，覆盖不足的旧行在相应原文字段后续写入或邮件删除时解除。依赖位置的分页沿用数据版本失效与重读机制。普通词的 MATCH 词项保留，FTS 文档长度增长可能影响相关度分值。 [覆盖状态和续页](../../../../crates/service/src/message/list.rs#L321) · [原生提示](../../../../crates/gpui-app/src/views/mail_search.rs)
- 体积测量使用同一隔离库、256 封高重复中英合成正文，分别按旧去重表示和 v53 批次恢复。两次均执行 FTS optimize、VACUUM 和 WAL 截断检查点。FTS5 影子表由 `dbstat` 合计 **208,896 → 1,019,904 B（+388.24%）**，数据库主文件 **1,179,648 → 1,998,848 B（+69.44%）**。比例由重复密度和其他表占比决定。 [测量夹具](../../../../crates/storage/tests/search_index/phrase_repair.rs#L107)

建议主线程在 D7 记载自由文本控件的字面语法边界、两种 FTS 词项表示、v53 可续跑修复及覆盖提示的语义。涉及历史正文仅有去重词项的情况时，明确说明原词序不可逆恢复。

### 私有桌面

- 浅色和深色高级面板各 1440×900。夹具输入 `to:prod is:read` 后断言收件人条件为空、未读仍为真。820×900 窗口的零结果提示使用合成覆盖状态，迁移与缺口状态由 SQLite 回归独立验明。 [浅色](round-10/search-advanced.png) · [深色](round-10/search-advanced-dark.png) · [覆盖提示](round-10/search-positions-incomplete.png)
- 三帧的尺寸、SHA-256 和 ARM64 Debug 采集程序身份已复算。每个场景确认使用内存凭据、拒绝网络、目标退出和资料回收。输入桌面仍为 `Default`，326 次采样未观察到前台或鼠标改变，私有桌面已关闭。 [采集清单](round-10/manifest.json) · [程序身份](round-10/capture-binary.json) · [桌面隔离](round-10/desktop-isolation.json)

### 门禁与任务状态

- **2026-12-05 01:42 +08:00** 核验。fmt、工作区严格 Clippy、带 `ui-harness` 的 GPUI 严格 Clippy、工作区测试、GPUI 搜索定向测试、体积探针和 OpenSpec strict 均退出 0。88 个工作区目标共 1,423 通过、0 失败、47 忽略，12 项 GPUI 搜索测试另行通过。工作区复跑包含残缺引号兼容及并行 Exchange 附件成功与失败回环。链接仍报告既有 MSVC LNK4098、LNK4099、LNK4204。 [门禁尾部](round-10/gates.txt)
- 9.1、9.4 两项 P1 对应回归和必要截图已补齐，保留勾选，任务总数为 21/34。独立复评、GUI 覆盖率和正式 ARM64 Release 由主线程统一验收。本轮使用隔离资料和 Debug 采集程序。 [任务表](../tasks.md#L56)
## 第十一轮 · 短语元素边界、v54 全文索引与真实窄窗

### 两项 P1 及回归

- **R10-01。** v53 将多个附件名、多个收件人直接拼为空格分隔的文本，把前一个元素末尾与后一个元素开头排成连续词位。v54 将名单逐元素传递，在 FTS 位置流中用私用字符 `U+E003` 隔开相邻元素，查询编码不会生成该词位。收件人显示名与地址属于同一元素。主题、正文、发件人及名单分别留在各自 FTS 列。普通关键词仍可跨元素和字段求交。正文读取、历史 MIME、撰写后的索引与本地复制均接入。 [边界编码](../../../../crates/storage/src/mappers/tokenize.rs#L181) · [正文刷新](../../../../crates/service/src/sync_commands/body.rs#L337) · [收件人](../../../../crates/service/src/sync_commands/parse.rs#L259) · [历史 MIME](../../../../crates/service/src/system/search_positions.rs#L86)
- 修复前两个列表边界测试都多计一封，测试亦确认旧 FTS 可读出完整词位列。独立探针记录 `"pdf March"` 误返两封，以及 `documents -"pdf March"` 误排除拆分附件的邮件。修复后 `round11_phrases_do_not_cross_attachment_elements`、`round11_phrases_do_not_cross_recipient_elements`、`round11_phrases_do_not_cross_search_columns` 逐项核对普通关键词、正短语、排除短语、页、计数和续页。MIME 回归使用两个真实解析的附件段和两个收件人。 [基线失败](round-11/baseline-failures.txt) · [SQLite 回归](../../../../crates/storage/tests/search_index/round11.rs#L5)
- **R10-02。** v53 为保留重复和顺序，将扩展过的列文本保存在普通 FTS 的影子内容表。本轮采用 `detail=full, content='', contentless_delete=1`，位置、列过滤和相关度仍由 FTS5 处理。写入与部分更新所需的五列以长度前缀和 Zstd 保存于 `search_message_rows.payload`，与 FTS 行同事务维护。命中字段从当前页的列数据计算。主题和摘要高亮仍来自邮件信封。 `round11_index_does_not_persist_fts_column_text` 验证 FTS 列返回 NULL，同时保留命中字段和摘要高亮。 [表结构与写事务](../../../../crates/storage/src/store/search_fts.rs#L8) · [页内读取](../../../../crates/storage/src/store/search.rs#L292) · [回归](../../../../crates/storage/tests/search_index/round11.rs#L83)

### v54 迁移与存量覆盖

- 开库事务登记 v54，重命名旧 FTS、创建无内容表并登记任务。历史 v40 的行映射回填仍先于表切换。迁移期搜索、排除和计数汇合两张表，按稳定 rowid 返回邮件。旧名单列尚无可信边界时仅参与普通词匹配，主题、正文和发件人仍可使用已有位置。没有本地原文或附件记录时保留旧关键词、记录覆盖缺口并提示结果可能不全。
- 正文引用和游标都在写事务复核。每批同时搬迁索引列、写入缺口和推进进度。读 MIME 发生在写事务之外，每批 16 封，正文在进入待写批次前截到索引上限 64 KiB。末批移除旧索引段，SQLite 可复用释放出的页。离线导入进入兼容索引，遇到游标之后插入的小主键时从头续扫。v54 继续使用旧版开库的版本上限检查。
- `round11_v53_upgrade_resumes_and_keeps_legacy_keywords_without_false_phrases` 覆盖双表读、游标写入故障回滚、陈旧批次拒绝、重开续跑和缺口收敛。`round11_migration_wraps_to_imported_rows_behind_cursor` 覆盖小主键离线导入。沿用 v40 行映射、v52 正文引用竞争、未知版本拒开及复制与删除回归。另用 Python SQLite 3.54.1 内存库核对离线导入的写入、重复导入和启动登记。 [迁移 SQL](../../../../crates/storage/src/store/migrate.rs#L158) · [批次提交](../../../../crates/storage/src/store/search_position_repair.rs#L110) · [升级回归](../../../../crates/storage/tests/search_index/round11.rs#L116) · [离线导入](../../../../scripts/mailmaster_db.py#L178)

### 空间与延迟

使用第十轮评审的 360 封中英混合合成邮件，共 313,326 B 正文，长度分布 279 / 600 / 1,426 / 6,443 B（最小、中位、p90、最大）。每个格式执行 FTS optimize、VACUUM 与 WAL truncate checkpoint。FTS 大小为 `dbstat` 中 FTS 影子表总和，整库大小包含 v54 压缩列数据。 [测量程序](../../../../crates/storage/tests/search_index/round11_corpus.rs#L210) · [v52/v53 基线](round-11/benchmark-baseline.txt) · [v54 复测](round-11/benchmark-v54.txt)

| 格式 | FTS 影子表（B） | SQLite 整库（B） | 整库相对 v52 |
| --- | ---: | ---: | ---: |
| v52 | 1,773,568 | 2,920,448 | 基线 |
| v53 | 2,883,584 | 4,038,656 | +38.29% |
| v54 | 983,040 | 2,789,376 | −4.49% |

v54 影子表含 20,480 B 的空兼容表。模拟 v53 实际迁移后，主库在 checkpoint 后为 4,481,024 B，其中 1,617,920 B 是可复用页。整理后为 2,789,376 B。采样 WAL 峰值 4,330,152 B，16 封批次写入 p50/p95/最大值为 22.14/39.22/39.34 ms，包含末批。实际迁移沿用 SQLite 页复用，不自动执行整库 VACUUM。表格的百分比适用于三版一致整理口径。

ARM64 Debug，24 条首页与键集续页，各 100 次计时，先预热 10 次。表格单元为首页 / 续页 p50，单位 ms。原始日志另含 p95 和命中数，各版可比查询的命中数一致。

| 查询 | v52 | v53 | v54 |
| --- | ---: | ---: | ---: |
| `project` | 2.01 / 1.90 | 2.56 / 2.39 | 3.74 / 3.50 |
| `会议` | 3.06 / 2.99 | 3.36 / 3.30 | 5.38 / 5.44 |
| `filename:review` | 0.98 / 0.92 | 1.02 / 0.95 | 0.93 / 0.85 |
| `project is:unread` | 2.02 / 1.88 | 2.59 / 2.37 | 3.63 / 3.47 |
| `project sort:relevance` | 1.97 / 1.83 | 2.59 / 2.39 | 3.61 / 3.42 |
| `"The revised"` | 位置语义未覆盖 | 2.36 / 2.28 | 3.60 / 3.52 |
| `project -"The revised"` | 位置语义未覆盖 | 1.85 / 1.76 | 3.00 / 2.91 |

默认 Debug 中有内容命中标签的页面慢约 1–2 ms，中位数增幅约 39–66%。试过 4 KiB 和 3400 B 小文档直接保存，整库分别为 3,375,104 B 与 3,227,648 B，均超出 +10% 目标，交付保留全压缩方案。

补充跑同一测试构建，仅对 `zstd-sys` 设置 `opt-level=3`，与项目正式构建的原生解压优化级别一致。v54 的 `project` 首页和续页 p50 分别为 2.55 / 2.35 ms，`会议` 为 2.67 / 2.63 ms，`"The revised"` 为 2.41 / 2.33 ms。三组同一二进制对照的新旧表 p50 差额为 0.24–0.34 ms。中文续页 p95 为 5.18 ms，同一二进制重建的 v53 样本为 3.46 ms，原始 v53 为 4.49 ms。其余四组 v54 p50 均在原始 v53 的 0.12 ms 内或更快。**任务 9.1 保留勾选**，短语与空间回归通过，优化解压对照确认中位延迟处于同一量级。实际正式客户端端到端耗时留给统一 Release 验收。 [优化解压对照](round-11/benchmark-v54-optimized-decoder.txt) · [正式优化配置](../../../../Cargo.toml#L101)

### 真实 820×900 补拍

- 三场均由最终 ARM64 Debug 采集程序在非输入桌面运行。采集前读 HWND 客户区及 DPI，144 DPI 下实测 1230×1350 物理像素，即 820×900 逻辑像素。用 `PrintWindow(PW_RENDERFULLCONTENT | PW_CLIENTONLY)` 采原始客户区，并按 2/3 等比输出 820×900。逐张复算 PNG 尺寸和 SHA-256，核验 EXE 哈希、大小与 PE 机器码 `0xAA64`。 [场景及哈希](round-11/manifest.json) · [采集程序身份](round-11/capture-binary.json)
- 补拍覆盖缺口零命中提示、浅色高级搜索和深色高级搜索。两种主题下表单焦点、关闭及底部操作完整可见。提示静帧使用合成状态，真实覆盖状态由 SQLite 升级用例验证。 [缺口提示](round-11/search-positions-incomplete.png) · [浅色面板](round-11/search-advanced.png) · [深色面板](round-11/search-advanced-dark.png)
- 三场分别确认内存凭据、拒绝网络、目标 PID 退出与临时资料回收。118 次桌面采样期间输入桌面为 `Default`，前台与鼠标均无变化，私有桌面已关闭。 [隔离回执](round-11/desktop-isolation.json)

### 交付门禁

**2026-12-05 02:31:35 +08:00** 完成复跑。`cargo fmt --all --check`、工作区严格 Clippy、`ui-harness` 严格 Clippy、`cargo test --workspace --no-fail-fast`、OpenSpec strict 均退出 0。88 个工作区目标共 1,429 通过、0 失败、47 忽略。MSVC 仍报告既有 LNK4098、LNK4099、LNK4204。首轮 14 个失败来自只改版本号的旧库夹具、两个收件人编码断言及健康检查重复计数；校正夹具、断言和计数后全量复跑通过。 [最终门禁](round-11/gates.txt) · [首次门禁](round-11/gates-first-pass.txt)

### 建议写入 D8

使用 FTS5 `detail=full, content='', contentless_delete=1` 持久保留词位，在现有稳定 rowid 映射上存储按长度封装的 Zstd 列数据。新旧索引迁移时支持双读，旧名单缺来源时仅提供关键词并显式报告覆盖缺口。按元素写入位置屏障，查询端只编码可匹配的词和字面标点。旧表在游标末批事务清理，空间以相同整理后的主库计量，并另报 WAL 和可复用页。搜索延迟同时报告首页、续页及压缩列读回成本。

## 第十二轮

### P1 R11-01 · 迁移结束后回收主库空间

- v54 末批删除旧 FTS 表后，原页进入 freelist。WAL 截断只提交这些页的状态，文件的物理高水位仍然保留。现在删除、重建空兼容表、提交迁移完成进度和登记一次回收均在同一事务。维护也会识别已完成迁移、缺少回收登记的早期 v54 库。 [末批事务](../../../../crates/storage/src/store/search_position_repair.rs#L148) · [登记](../../../../crates/storage/src/store/search_fts.rs#L28) · [早期 v54 补登记](../../../../crates/storage/src/store/database_space.rs#L329)
- 自动维护走原有存储维护 worker，索引迁移到尾时唤醒。手动存储维护也走同一入口，进程内同一时间只执行一轮空间维护。延期时约 60 秒重试，应用锁定后等待解锁触发或后续维护。维护使用单独 SQLite 连接，DbService 前台读和同步写在排队时登记活动，新活动或锁代次变化通过 SQLite 进度回调取消整理。SQLite 锁等待设为 0，活跃事务或 WAL 截断争用均留待下一轮。 [调度](../../../../crates/service/src/maintenance.rs#L87) · [维护入口](../../../../crates/service/src/maintenance/database.rs#L5) · [并发协调](../../../../crates/storage/src/db_service/space_maintenance.rs#L10)
- 空间门槛为当前页数 × 页大小 × 2，同时核对数据库目录和系统临时目录的调用者可用空间。FTS 段合并结束并截断 WAL 后再检查一次。空间不足记录所需和可用字节数，保留待办。采用两份容量上限，是因为复制用临时库和原库 WAL 可能同时占用空间。Windows 的空间检查使用 `fs4` 的调用者可用字节，支持用户配额。 [预检与阶段](../../../../crates/storage/src/store/database_space.rs#L98) · [SQLite VACUUM 文档](https://sqlite.org/lang_vacuum.html) · [Windows 空间实现](https://docs.rs/crate/fs4/latest/source/src/windows.rs)
- 本轮先合并 FTS 段，再运行一次 VACUUM。早期试验只做 VACUUM，短邮件组仍为 3,280,896 B，超 v52 5.40%。合并完成及待截断 WAL 分别有持久阶段，便于在锁争用后续跑。VACUUM 前把 NONE 设为 INCREMENTAL，已有 FULL 或 INCREMENTAL 保留。常规维护对 INCREMENTAL 库每轮释放至多 256 页，并在空闲时尝试截断 WAL。明文库的 VACUUM 临时存储用文件，加密库显式用内存。SQLCipher 合成库实测仍为密文且能用原口令重开。 [回收实现](../../../../crates/storage/src/store/database_space.rs#L98) · [VACUUM 单独基线](round-12/vacuum-only-baseline.txt) · [加密回归](../../../../crates/storage/src/store/database_space_tests.rs#L361)
- Windows VFS 在其他连接保留 mmap 时可能返回截断成功。实测空闲 worker 映射让 11,083,776 B 的主库未收缩。维护前释放空闲 worker 当下的文件映射并恢复 mmap 限额。截断后核对物理长度。外部映射仍存在时保留截断阶段，下一轮通过新 WAL 提交触发物理截断，跳过再次 VACUUM。 [映射处理](../../../../crates/storage/src/store/database_space.rs#L222) · [物理检查](../../../../crates/storage/src/store/database_space.rs#L267) · [映射基线](round-12/baseline-failures.txt)

### 体积和耗时

两批合成邮件直接复用独立评审的生成规则。混合组 720 封合计 474,564 B 正文，短邮件组 720 封合计 164,406 B。v52/v53 起点整理过，升级使用真实 v54 批次入口，三态均以截断 WAL 后的主库物理长度计。每条路线 46 批，两种旧版迁移后均保留关键词计数。 [测量脚本](../../../../crates/storage/tests/search_index/round12_corpus.rs#L303) · [原始读数](round-12/vacuum-corpus.txt)

| 语料及路线 | 旧版主库 B | v54 回收前 B | v54 回收后 B | 回收后相对 v52 | v54 空闲页前 → 后 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 混合 720，v52 | 4,653,056 | 6,926,336 | 4,706,304 | +1.14% | 535 → 0 |
| 混合 720，v53 | 6,782,976 | 7,655,424 | 4,706,304 | +1.14% | 713 → 0 |
| 短邮件 720，v52 | 3,112,960 | 4,214,784 | 3,170,304 | +1.84% | 228 → 0 |
| 短邮件 720，v53 | 4,288,512 | 4,804,608 | 3,170,304 | +1.84% | 372 → 0 |
| 混合 50,000，v52 | 267,431,936 | 376,819,712 | 269,127,680 | +0.63% | 26,242 → 0 |

ARM64 Debug 单次墙钟计时。回收轮包含段合并和 checkpoint，VACUUM 列为单独整理阶段，含相邻连接设置。50,000 封正文共 32,962,639 B。该次合成升级跑了 3,126 批，约 90.725 秒，计时未加入应用后台批次间隔。迁移期间主库和 WAL 的同时采样峰值为 382,944,584 B。整理后 WAL 均为 0 B，`quick_check` 为 `ok`。50,000 封在加入映射协调前以闲置独立维护连接测时，映射处理由真实读写 worker 夹具单独验证。最终源码复测两组 720 封，三态长度、空闲页和 WAL 与前次一致。同机并行运行验证时，最终小样本的 VACUUM 为 34–168 ms，回收轮为 95–319 ms。 [完整合成库测量](round-12/vacuum-corpus.txt) · [最终源码小库复测](round-12/vacuum-final-small.txt)

| 本轮测量路线 | VACUUM ms | 整个回收轮 ms |
| --- | ---: | ---: |
| 混合 720，v52 / v53 | 62 / 69 | 142 / 147 |
| 短邮件 720，v52 / v53 | 35 / 33 | 103 / 93 |
| 混合 50,000，v52 | 4,568 | 10,086 |

### P2 R11-03 · 单条载荷损坏

FTS 命中仍随原排序和续页游标返回该邮件。受损条目在搜索页清空索引命中标签、摘要片段和摘要高亮，信封原文保存在数据库中。只读连接记录诊断并去重入队，维护复核当前正文引用和载荷，避免覆盖同步刚写成的索引。本地完整 MIME 可读时重建该邮件索引。缺少完整原文时，按信封及可用字段重建展示载荷并保留既有 FTS 词位。Zstd 声明的展开长度在分配前限在 64 MiB。修复队列在当前数据库服务进程内保留，退出后下次遇到损坏会重新登记。 [读取降级](../../../../crates/storage/src/store/search.rs#L271) · [解码限额](../../../../crates/storage/src/store/search_fts.rs#L85) · [维护修复](../../../../crates/service/src/system/search_positions.rs#L63) · [原子重建](../../../../crates/storage/src/store/search_damage.rs#L83)

### 回归证据

- `round12_last_migration_batch_registers_space_reclamation`、`round12_readonly_search_retains_both_hits_when_one_payload_is_corrupt` 修复前分别因未登记回收和 Blob 转换错误导致整页失败。 [基线失败](round-12/baseline-failures.txt)
- `round12_insufficient_space_defers_then_reclaims_and_enables_incremental` 校验空间不足原样保留、回收后物理缩小、页数与 freelist、重开确认 INCREMENTAL 和逐批 256 页。 `round12_interrupted_vacuum_keeps_original_and_retries` 在 SQLite VM 进行中断言取消，重开验证 `quick_check`、数据和待办，再重试成功。
- `round12_db_service_defers_while_sync_writer_is_active` 用真实连接持有待提交写事务。 `round12_new_foreground_read_interrupts_an_inflight_vacuum` 在 VACUUM 已运行时发起前台读取并等待读完，随后确认回收中断且待办保留。 `round12_defers_for_sqlite_writer_and_reader_then_keeps_existing_full_mode` 另测外部连接的写锁与长读，并确认 FULL 保留。
- `round12_early_v54_completed_upgrade_is_recovered` 验证早期 v54 补登记且保留 INCREMENTAL。 `round12_encrypted_database_compacts_and_reopens_with_cipher_intact` 验证 SQLCipher 文件收缩、未带口令的只读开启失败、原口令重开及数据完整。 `round12_search_worker_queues_damage_for_rebuild_without_losing_unknown_keywords` 走专用搜索读连接与写连接，分别验证只有信封时保持原有命中，以及可恢复原件时重建词位。 [存储回归源码](../../../../crates/storage/src/store/database_space_tests.rs) · [搜索回归源码](../../../../crates/storage/tests/search_index/round12.rs) · [SQLCipher 回归尾部](round-12/storage-regressions.txt)
- `round12_reclaims_physical_file_with_idle_mapped_db_workers` 检查空闲 worker 在场时物理长度与 SQLite 页数一致。 `round12_external_mapping_retries_physical_checkpoint_without_another_vacuum` 检查外部连接映射释放后仅补 checkpoint。 [映射回归](../../../../crates/storage/src/store/database_space_tests.rs#L265)

### 交付门禁

**2026-12-05 03:25:34 +08:00** 完成最终复跑。 `cargo fmt --all --check`、全仓严格 Clippy、`ui-harness` 严格 Clippy、`cargo test --workspace --no-fail-fast` 和 `openspec validate gpui-interaction-polish --strict` 全部退出 0。88 个工作区目标共 1,441 通过、0 失败、48 忽略。十二项第十二轮行为回归全部通过，忽略列表中的合成库测量已单独执行。MSVC 保有此前的 LNK4098、LNK4099 和 LNK4204。验证范围为隔离 ARM64 Debug 及合成数据库，本轮未重测覆盖率。 [最终门禁尾部](round-12/gates.txt) · [回归清单](round-12/storage-regressions.txt)

### 建议补入 D8

迁移末批事务在移除旧 FTS 后登记物理空间回收，兼容已完成且尚未登记的早期 v54。现有维护 worker 仅在数据库空闲且有足够空间时合并 FTS 段、执行一次可中断的 VACUUM 并截断 WAL。保留既有 FULL 和 INCREMENTAL，对 NONE 随 VACUUM 启用 INCREMENTAL，随后分批释放空闲页。回收和截断阶段可重试，Windows 应核对实际文件长度并释放空闲连接的映射。压缩列的单条损坏时保留 FTS 查找及续页，当前页面降级展示并记录重建待办。体积验收用同一语料的旧库、升级未回收库与回收后的物理主库长度，并另列空闲页和 WAL。

## 第十三轮

### R12-02 · 降低加密库空间整理的峰值提交内存

- 第十三轮试验给两类库的维护连接设置了 `temp_store=FILE` 和 `cache_size=-8192`，并把 SQLite 工作线程上限临时设为 0。维护退出后恢复连接设置。空间预检按原库逻辑容量的两倍检查数据库卷，并在 FTS 合并后复核。第十四轮撤销了加密连接的 FILE 设置。 [第十四轮回执](#第十四轮) · [空间预检](../../../../crates/storage/src/store/database_space.rs#L61)
- 历史 VFS 将匿名文件导向同卷的 `.mailbox-vacuum-*`，加密分支曾允许 `SQLITE_OPEN_TEMP_DB` 和 `SQLITE_OPEN_TEMP_JOURNAL`。复查锁定版源码发现，排序器也用 `SQLITE_OPEN_TEMP_JOURNAL` 打开溢出文件，旧检查因而无法证明排序器数据享有相同的静态加密。第十四轮改为拒绝加密 VACUUM 的临时文件打开请求。 [第十四轮 VFS](../../../../crates/sqlite-vacuum/src/lib.rs#L37)
- 第十三轮的独立观察从 `scratch-0.sqlite` 读到 4 KiB 非零数据，页首未见明文 SQLite 文件头。该结果仅覆盖被采样文件的一页，加密 FILE 路线的读数仅作为历史性能对照。`cipher_memory_security` 沿用原设置。 [独立观察脚本](round-13/observe_scratch.py) · [观察结果](round-13/scratch-observation.txt)

### 同机复测

2026-12-05 03:43–03:47 +08:00，Windows ARM64 Debug。明文和 SQLCipher 各生成 24,576 条、每条 3,200 B 的页载荷，删除每五条中的一条。生成和测量使用独立进程。在打开库和维护返回时读取 Windows `K32GetProcessMemoryInfo` 的私有提交量及进程峰值提交，回收后的完整性检查在峰值采样之后进行。每种配置两次，表中为两次实测区间。 复评口径（本地验收产物，未随仓库发布） · [测量脚本](round-13/measure_vacuum.py) · [Rust 夹具](round-13/vacuum_probe.rs) · [原始读数](round-13/vacuum-memory.txt)

| 库与设置 | 峰值提交 MiB | 维护返回私有提交 MiB | VACUUM ms | 整轮维护 ms |
| --- | ---: | ---: | ---: | ---: |
| 明文，改前 FILE | 46.50–46.53 | 25.54–25.56 | 1,095–1,191 | 1,125–1,228 |
| 明文，改后 FILE，8 MiB 页缓存 | 20.56–20.58 | 12.73 | 1,195–1,318 | 1,229–1,350 |
| SQLCipher，改前 MEMORY | 114.76–114.79 | 114.66–114.69 | 3,487–3,511 | 3,522–3,554 |
| SQLCipher，改后 FILE，8 MiB 页缓存 | **21.27–21.53** | 20.50–20.51 | 5,183–5,300 | 5,215–5,332 |

历史 FILE 试验把加密组峰值降到 64 MiB 以下，VACUUM 增加约 1.7–1.8 秒。明文主库从 101,715,968 B 缩到 81,641,472 B，加密主库从 101,724,160 B 缩到 81,645,568 B。两类库均保留 19,661 行，`integrity_check` 返回 `ok`，整理结束后临时目录数为 0。加密库拒绝无口令打开，原口令重开通过，`cipher_integrity_check` 返回零错误。最终库完整性与退出后目录清理无法覆盖整理期间的排序器溢出文件。 [原始读数](round-13/vacuum-memory.txt) · [中断回归](../../../../crates/storage/src/store/database_space_tests.rs#L101)

### R12-03 · 持续写入错误不阻塞后续修复

维护继续尝试同批其余项，批末报告首个写入错误。每次取一批会轮换队首，失败条目留队，后续轮仍可重试。故障注入使用 SQLite 触发器让指定行持续写错，验证后续候选可修复、失败候选仍可重试，撤下触发器后该候选成功出队。 [维护循环](../../../../crates/service/src/system/search_positions.rs#L63) · [候选轮转](../../../../crates/storage/src/store/search_damage.rs#L36) · [故障注入回归](../../../../crates/storage/tests/search_index/round13.rs#L6)

短邮件体积采用主线程裁定的混合样本 ≤ +5%、极短样本 ≤ +8%。本轮沿用既有词位及压缩列，体积结论使用第十二轮独立语料。 [D8 验收口径](../design.md#d8-精确短语索引contentless-fts5-加位置屏障2026-12-05第十十一轮)

### 交付门禁

2026-12-05 03:57:29 +08:00 完成。`cargo fmt --all --check`、全仓严格 Clippy、`ui-harness` 严格 Clippy、`cargo test --workspace --no-fail-fast` 和 `openspec validate gpui-interaction-polish --strict` 均退出 0。全仓 90 个目标合计 1,443 通过、0 失败、48 忽略，两项新增回归通过。MSVC 仍报告已有的 LNK4098、LNK4099 和 LNK4204。验证范围为隔离 ARM64 Debug 和合成数据库。 [最终门禁尾部](round-13/gates.txt)

## 第十四轮

### 按维护连接的密钥状态选择临时存储

- 成功设置并验证 SQLCipher 密钥后构造带密钥的 `MailboxStore`，供可写、只读和加密归档恢复入口复用。设密钥时即启用 MEMORY，覆盖 FTS 段合并所用的维护连接。全量整理直接按连接记录选择模式。 [连接构造](../../../../crates/storage/src/lib.rs#L79) · [密钥和默认设置](../../../../crates/storage/src/mappers/misc.rs#L57) · [加密库入口](../../../../crates/storage/src/store/lifecycle_encrypted.rs#L19) · [归档恢复](../../../../crates/storage/src/archive/recovery.rs#L188)
- 加密 VACUUM 的 VFS 拒绝匿名临时文件、临时库、临时日志和子日志等打开请求。明文路径把匿名临时文件导向库旁的独立目录。维护结束后还原 PRAGMA 和工作线程限制，关闭本轮创建的临时目录。 [维护配置](../../../../crates/storage/src/store/database_space/vacuum.rs#L9) · [VFS 临时文件检查](../../../../crates/sqlite-vacuum/src/lib.rs#L170)
- 工程文档同步记录加密和明文的临时文件策略。 [README](../../../../README.md#L29) · [项目约定](../../../../AGENTS.md#L25) · [实现参考](../../../../docs/implementation-reference.md#L44)

| 专用维护连接 | `temp_store` | `cache_size` | VACUUM 工作线程上限 | VACUUM 临时路径 |
| --- | --- | ---: | ---: | --- |
| 已设密钥 | MEMORY（2） | −8,192 KiB | 0 | VFS 拒绝临时文件打开 |
| 明文 | FILE（1） | −8,192 KiB | 0 | 数据库旁的 `.mailbox-vacuum-*`，退出时删除 |

### 峰值、耗时与文件创建

2026-12-05 04:10–04:13 +08:00，Windows ARM64 Debug。复用前轮合成语料，分别生成 24,576 条 3,200 B 页载荷并删除每五条中的一条，两种配置各跑两遍。加密样本整理前 101,724,160 B（97.01 MiB）。造库与维护分进程执行，在维护开始和返回的握手处读取 Windows `K32GetProcessMemoryInfo`。表中的峰值是进程峰值提交，维护返回读取私有提交，完整性检查在测量之后运行。 [本轮脚本](round-14/measure_vacuum.py) · [Rust 探针](round-14/vacuum_probe.rs) · [本轮原始读数](round-14/vacuum-memory.txt) · [前轮原始读数](round-13/vacuum-memory.txt)

| 版本与路线 | 峰值提交 MiB | 返回私有提交 MiB | VACUUM ms | 整轮维护 ms |
| --- | ---: | ---: | ---: | ---: |
| 第十二轮基线，明文 FILE | 46.50–46.53 | 25.54–25.56 | 1,095–1,191 | 1,125–1,228 |
| 第十三轮，明文 FILE，8 MiB | 20.56–20.58 | 12.73 | 1,195–1,318 | 1,229–1,350 |
| 第十四轮，明文 FILE，8 MiB | 20.56–20.58 | 12.70–17.50 | 1,111–1,317 | 1,138–1,349 |
| 第十二轮基线，加密 MEMORY | 114.76–114.79 | 114.66–114.69 | 3,487–3,511 | 3,522–3,554 |
| 第十三轮历史试验，加密 FILE，8 MiB | 21.27–21.53 | 20.50–20.51 | 5,183–5,300 | 5,215–5,332 |
| 第十四轮，加密 MEMORY，8 MiB | **101.70** | 101.70 | **3,378–3,402** | **3,411–3,433** |

第十二轮基线采用第十三轮同机重测数据。第十四轮明文库从 101,715,968 B 缩至 81,641,472 B，加密库从 101,724,160 B 缩至 81,645,568 B。主库各保留 19,661 行，空闲页和 WAL 均清零，`integrity_check` 为 `ok`。加密库拒绝无密钥打开，原口令重开通过，`cipher_integrity_check` 返回零错误。 [原始读数](round-14/vacuum-memory.txt)

使用 `ReadDirectoryChangesW` 递归监测隔离的数据库目录和系统临时目录，记录创建及移入事件。监测在 READY 后先确认一个瞬时创建并删除的标记，维护返回、完整性检查开始前再确认结束标记。两遍加密全量整理在该窗口均为零创建事件，且复测结束无临时文件残留。两遍明文正对照均捕获同卷目录及 `scratch-0.sqlite` 的创建。单测另在整理进度回调中比较库目录快照，通过 SQLite authorizer 记录 `temp_store` 的设置和还原，并直接查询加密连接的 PRAGMA 值为 2。回归在原实现中捕获了 `FILE` 设置，修正后 11 项空间维护测试通过。 [文件创建监测](round-14/observe_creates.py) · [文件事件](round-14/vacuum-memory.txt) · [加密回归](../../../../crates/storage/src/store/database_space_disk_tests.rs#L14) · [明文回归](../../../../crates/storage/src/store/database_space_disk_tests.rs#L45)

### 64 MiB 目标与替代路线

全量 MEMORY 处理超出 64 MiB。缩小缓存的对照在同语料的独立连接上以 MEMORY 执行 FTS 合并、VFS 保护下的 VACUUM 和 checkpoint，保留相同的页回收模式。增量对照调用现有维护入口，每批最多 256 页，数据库从造库前即启用 INCREMENTAL。旧库对照保留 NONE 并单独走相同入口。 [对照实现](round-14/vacuum_probe.rs#L74) · [对照读数](round-14/vacuum-memory.txt)

| 加密路线 | 峰值提交 MiB | VACUUM ms | 维护或全部批次 ms | 主库整理前 → 后 B | 最终空闲页 |
| --- | ---: | ---: | ---: | ---: | ---: |
| MEMORY，8 MiB 缓存，正式维护路径 | 101.70 | 3,378–3,402 | 3,411–3,433 | 101,724,160 → 81,645,568 | 0 |
| MEMORY，2 MiB 缓存，试验 | 95.11–95.12 | 3,373–3,580 | 3,607–3,832 | 101,724,160 → 81,645,568 | 0 |
| MEMORY，512 KiB 缓存，试验 | 93.35–93.36 | 3,347–3,574 | 3,576–3,820 | 101,724,160 → 81,645,568 | 0 |
| 已启用 INCREMENTAL，20 批 | 20.44–20.45 | — | 956–2,679 | 101,851,136 → 81,694,720 | 0 |
| 历史 NONE，只尝试增量 | 2.07 | — | 0 | 101,724,160 → 101,724,160 | 4,915 |

建议保留本轮的加密 MEMORY 策略。若 64 MiB 是硬上限，已启用 INCREMENTAL 的加密库可考虑采用分批回收，本样本最终只比全量整理多 49,152 B。增量只释放空闲页，页内碎片较多的库可能有更大的体积差。历史 NONE 库当前需经全量重建才能启用 INCREMENTAL。若硬上限也适用于历史库，应由主线程裁决是否延后全量整理。本样本延后会保留 20,078,592 B 本可释放的主库空间。生产维护策略本轮仍执行可中断的全量整理。

### 交付门禁

2026-12-05 04:17:57 +08:00，ARM64 Debug 隔离验证完成。格式检查、全工作区和 `ui-harness` 严格 Clippy、全工作区测试及 OpenSpec 严格校验均退出 0。全工作区 90 个目标合计 1,444 项通过、0 项失败、48 项忽略。两条本轮回归均通过。MSVC 仍报告既有的 LNK4098、LNK4099、LNK4204。 [门禁尾部](round-14/gates.txt)

## 编码与正文显示修复（2026-12-05）

记录时间 2026-12-05 10:19:35 +08:00。按第 10 组约定使用合成邮件和独立 ARM64 Debug 目录。正式版继续运行，验收沿用私有桌面、临时资料及内存凭据。

### 10.1 根因与复现

- EWS `MimeContent` 是 Base64 包装的原始 MIME。旧 `mail-parser` 配置没有启用 `full_encoding`。GB2312、GBK、GB18030 的解码分支会退回 UTF-8 有损解码。HTML 的 `<meta>` 也不参与 MIME 部件解码。两种情况都会保留 ASCII 与独立图片部件，并把中文变为 U+FFFD。
- EWS `Body`、`Preview` 在 `transport.rs` 先变为 Unicode XML，`item_resp.rs` 和 `preview.rs` 再取字段及展开实体。旧传输依据 HTTP 字符集，XML 声明没有参与选择。若服务器已生成 U+FFFD，字段或历史 UTF-8 转存里已没有对应的原始字节。
- Preview 的旧归一化只整理空白及控制字符，CID 标记和乱码一同进入摘要。旧回填只接受空摘要或标题占位，已损坏的非空摘要会留下。`body_preview.rs` 的轻正文分支为 IMAP 服务，Exchange 完整缓存由 `body.rs` 解释。
- IMAP `decode_with_charset` 已用 `encoding_rs` 解码 RFC 2047 等场景。完整正文需要先按 MIME 部件取 transfer-decoded 字节和字符集，使用现有 `mail-parser` 的部件结构、Base64/QP 解码及 `encoding_rs` 支持，避免重复拆 MIME。
- 旧解析器的独立小样本在 `cached_reader_decodes_gb2312_declared_in_html_meta` 对应的字节上断言失败，退出 101，页脚为 `����ҳ��`。修复后独立驱动上 GB2312 MIME、HTML meta、QP、Base64、未知声明，以及 Windows-1252 与 GB2312 meta 冲突六项通过。真实来信原始 MIME 未用作验证输入。

### 10.2 本地自愈

- `Cargo.toml` 与锁文件启用现有字符集能力。`sync_commands/parse/charset.rs` 处理 HTML meta、误标和缺失声明。缺失或无效声明时优先有效 UTF-8，再接受无替换字符并有连续汉字的 GB18030 探测结果。SOAP 对 BOM、HTTP 字符集和 XML 声明进行解码，避免已经转为 UTF-8 的 HTML 被陈旧 meta 二次转码。
- 新进程打开旧邮件时，从原始 MIME blob 自动重解码。`body.rs` 和存储的 `body_cache.rs`、`search_index.rs` 在当前账户、ItemId 及完整缓存引用仍匹配时，用可解码正文回填损坏摘要及索引。重解析保留原始 MIME 文件和附件序号。同步过程中收到有效的新 Preview 时，`ews_sync/items.rs` 和 `ews_preview.rs` 也能补正现有损坏预览。
- 已经把原始字节替换为 U+FFFD 且仅存转码文本的旧缓存无法离线复原。原始 MIME 或正确导出的 .eml 可供后续核实真实样本。原有按需附件补取仍依据该封邮件的附件证据执行。

### 10.3 摘要和附件

- `core/src/preview.rs` 统一清理图片占位，列表 DTO 对旧损坏摘要使用空摘要展示。正文取到 CID 位图时用内容标识匹配通过 GPUI 解析的图片，只隐藏对应 chip。无匹配的图片和普通附件继续可保存。附件大小按字节、KB 或 MB 显示，使用中英目录。

### 10.4 正文布局

- 原生 AST 让浮动或定位的图片进入正文流。`html_view/render.rs` 为已知尺寸的内嵌位图保留等比图片块像素范围并裁切越界绘制。`reader-charset` 和 `reader-charset-dark` 使用大幅 CID 图、中文页脚和正常附件，采集前核对摘要和附件结果。

### 命令结果与截图

- 10.1 的旧解析器探针退出 101，新版字符集探针 6 项通过，独立严格 Clippy 退出 0。后端 `soap_charset_keeps_body_and_preview_chinese` 通过。
- 10.2 的 `cached_reader_decodes_gb2312_declared_in_html_meta`、`cached_reader_decodes_transfer_encoding_before_charset`、`cached_related_html_decodes_quoted_printable_and_resolves_cid` 和 `exchange_cached_mime_repairs_old_preview_offline` 通过。旧缓存用例确认过期 ItemId 写入被拒绝，正常打开后中文摘要和全文索引恢复，原始 blob 字节保持一致。
- 10.3 的 `exchange_preview_omits_cid_and_image_alt_placeholders`、`removes_generated_image_alt_but_keeps_other_bracketed_text`、`only_renderable_referenced_inline_images_are_removed_from_chips` 和 `attachment_size_uses_readable_localized_units` 通过。10.4 的 `tall_image_reserves_its_scaled_aspect_ratio` 通过。
- 2026-12-05 10:59:10 +08:00 核验两张 1440×900 原图。两主题的附件条均仅显示 `survey-guide.pdf · 12 KB`，与下方完整图片顶部间隔约 11 px。图片底部约在 y=675，第一行正文约在 y=693，「中文页脚」位于下方，列表摘要没有 CID 或替换字符。
- 浅色 本地验收产物，未随仓库发布，深色 本地验收产物，未随仓库发布，清单 本地验收产物，未随仓库发布，桌面证据 本地验收产物，未随仓库发布。PNG 和 ARM64 Debug 二进制的 SHA-256 均与清单一致。
- 最终一轮的 `scripts/ui_loop.py` 退出 0。`reader-charset` 用时 11.505 s，`reader-charset-dark` 用时 8.990 s。采集前通过资料目录、内存凭据及网络拒绝检查。两进程自然退出、临时资料已回收、私有桌面关闭，办公桌面前台变化计数为 0。首轮超时曾触发采集脚本对其私有 Python worker 的默认回收，当轮没有启动 Mailbox。后续为字符集场景启用了正常退出路径。
- `cargo clippy --workspace --all-targets -- -D warnings` 退出 0，尾部 `Finished dev profile ... in 1m 23s`。`openspec validate gpui-interaction-polish --strict` 退出 0。最后一次 `cargo fmt --all --check` 退出 1，余项是 `harness/window.rs` 中并行维护的审计闭包换行。
- 受影响 crate 测试的第 10 组回归通过。最新共享全仓 `cargo test --workspace --no-fail-fast` 汇总 1,459 通过、1 失败、48 忽略，唯一失败为既有 `maintenance_accounts_for_existing_files_and_skips_missing_paths`，检查数为 `(0, 1)`，预期 `(0, 2)`。此前受影响 crate 命令遇到的并行移动恢复测试已在全仓重跑通过。
- 2026-12-05 11:09:06 +08:00 低并发复跑 `cargo test --workspace --no-fail-fast`（`RUST_TEST_THREADS=1`）退出 0，90 个目标合计 1,460 通过、0 失败、48 忽略。此前波动的缓存维护用例通过，Exchange 集成目标 66 通过，读取缓存、摘要、附件和图片布局回归均为 `ok`。末目标 `Doc-tests mailbox_windows_events` 显示 `test result: ok`。ARM64 Debug 链接仍给出既有的 OpenSSL PDB 提示。命令日志保存在 本地验收产物，未随仓库发布。本轮未重测全项目覆盖率。

### 改动文件

- 字符集和摘要涉及 `Cargo.toml`、`Cargo.lock`、`crates/backends/src/ews/transport.rs`、`crates/core/src/lib.rs`、`crates/core/src/preview.rs`、`crates/service/src/dtos/message/list.rs`、`crates/service/src/ews_sync/{items,tests}.rs`、`crates/service/src/sync_commands/{body,dto,parse,protocol_body_tests}.rs`、`crates/service/src/sync_commands/parse/charset.rs`、`crates/storage/src/store/{body_cache,ews_preview,search_index}.rs`。
- 阅读和采集涉及 `crates/gpui-app/src/catalog.json`、`crates/gpui-app/src/html_view/{mod,render,source}.rs`、`crates/gpui-app/src/views/{reader,reader_cards,reader_tools}.rs`、`crates/gpui-app/src/harness/{charset,fixtures,mod,window}.rs`、`scripts/ui_loop.py`。
- 文档更新涉及 `README.md`、`AGENTS.md`、`docs/implementation-reference.md`、本变更的 `tasks.md` 与此回执。

## 排序控件挪位（2026-12-05 用户反馈）

普通列表将 24 像素高的无边框排序按钮放在分类行右端，无分类的普通文件夹将它放在快筛右端。分类溢出沿用「更多分类」，计算可见分类之前先预留排序宽度。搜索结果将排序放在命中数右端。窗口为 480 像素或中栏进入紧凑宽度时，按钮只显示图标。双语短标签用于常态显示，完整排序名称用于 tooltip 与无障碍名称。

排序实现集中在 crates/gpui-app/src/views/mail_search/sort.rs，入口位于 crates/gpui-app/src/views/message_list.rs，按钮复用 crates/gpui-app/src/views/ui.rs 的分类 chip 样式。双语目录及回归在 crates/gpui-app/src/catalog.json 与 crates/gpui-app/src/i18n.rs。隔离场景及几何、键盘断言位于 crates/gpui-app/src/harness/polish/sort.rs、crates/gpui-app/src/harness/window.rs 和 scripts/ui_loop.py。

2026-12-05 10:28 +08:00，已目检 480×420 普通浅色截图。分类与图标同高、分类和排序完整可见，搜索框下方直接进入快筛。该场景通过 Tab、Enter、方向键、Esc 回焦和 Space 重开，使用私有桌面、临时资料与内存凭据，客户区实测 480×420 逻辑像素，源帧 720×630。截图与单场景回执位于 本地验收产物，未随仓库发布 和 本地验收产物，未随仓库发布。

2026-12-05 10:54 +08:00，补齐 1280×800 浅色搜索图 本地验收产物，未随仓库发布。实际客户区为 1280×800 逻辑像素，源帧为 1920×1200。「40 封匹配邮件」与「最新」同行，菜单包含相关度。两张 PNG 及其哈希已汇总到 本地验收产物，未随仓库发布。普通宽窗、深色和 480 搜索场景在私有桌面等待 `UI_READY` 超时，截图矩阵未验收完整。

隔离 ARM64 Debug 快照的 `mailbox-gpui` 测试合计 81 项通过、0 项失败。快照临时补齐了 EWS XML 文本解码和 outbox 助手可见性，并使用已有发件箱界面。共享工作树后来也补齐了这两处依赖，并扩展了共享按钮的发件箱分支。已核对普通列表和搜索使用的渲染分支、分类布局及短标签与快照一致。

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all --check` | 退出 1，`harness/window.rs` 的并行审计改动有两处格式差异。独立排序实现文件的定向格式检查退出 0。 |
| `cargo test -p mailbox-gpui` | 最后一轮对共享工作树执行，退出 0，合计 84 项通过、0 项失败。新增双语短标签测试通过。 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 退出 101，`crates/backends/src/ews/transport.rs` 的测试模块后仍有生产项，触发 `items_after_test_module`。 |
| `openspec validate gpui-interaction-polish --strict` | 退出 0，`Change 'gpui-interaction-polish' is valid`。 |

命令尾部保存在 本地验收产物，未随仓库发布 的 `fmt-post-integration.log`、`test-post-integration.log`、`test-snapshot-final.log` 和 `clippy-post-integration.log`。正式 Release 的 SHA-256 与变更前一致。


## 发件箱与待核实操作（2026-12-05）

### 11.1 根因

- Exchange 正常移动先读取 ChangeKey，再发出 `MoveItem`。正常响应携带新 `ItemId`，旧实现已尝试写回邮件映射。响应内容缺失、调用结果不明，或写入完成后本地记录失败，可造成队列进入待核实或遭遇错误重放。旧核对只用邮件映射里的 ID 查询 `GetItem`。移动后的旧 ID 失效时得到 `EWS_ITEM_NOT_FOUND`，之后每轮重复同一读取。微软 EWS 文档确认在邮件移动时 ItemId 可以变化。 [EWS Identifiers](https://learn.microsoft.com/en-us/exchange/client-developer/exchange-web-services/ews-identifiers-in-exchange)
- 已确认的 Move 生产者包括界面移动与归档、拖放、规则 `MoveToFolder`、Agent 移动与归档，以及部分垃圾邮件和删除处理。常规增量收信应用服务器变更，现有 AI 分诊落夹也只写本地。截图日期使用队列的 `updated_at`，只读核对同样更新它，因此当天日期不能证明操作当天入队。旧队列载荷没有可靠的提交来源字段，不能据主题、日期与错误码归因。真实资料、账户和服务器未参与本轮。
- 发件箱中的 `OUTBOX_IMAP_UID_MISSING` 来自对已读或星标写入的核对，具体是按本地邮件 ID 和账户无法取得 IMAP UID 映射。该结果发生于访问服务器之前。旧代码也将本地查询失败折叠到此代码。UID 映射可能因首次入库不全、UIDVALIDITY 变化、邮件移动或删除而不存在。截图不足以判定是哪一个事件，且旧视图的「无主题」仅说明队列表当时没有联到可展示主题。

### 11.2 核对与积压

- [EWS 回放](../../../../crates/service/src/outbox_worker/exec_ews.rs) 先把服务器返回的新 ID 记录进运行中的队列，再更新邮件映射。[只读核对](../../../../crates/service/src/outbox_worker/verify_ews.rs) 优先检查该 ID 和当前父文件夹，随后才用 [目标夹精确筛查](../../../../crates/backends/src/ews/move_identity.rs) 读取已知的 InternetMessageId。完整结果中唯一精确匹配才完成。新身份与队列状态在同一次本地事务里登记。
- 原 ID 仍在源夹、位于别处、目标夹无匹配、证据不唯一或读取失败，都维持待核实，记录相应原因。核对只发 `GetItem`、`GetFolder` 或 `FindItem` 等读取请求。对旧条目优先使用已有信封 Message-ID、同一远端 ID 同步补齐的值，或完整 MIME 缓存中的值。无可靠身份的旧条目继续保留待核实。手动重新核实可在常规冷却结束之前执行。
- IMAP 区分 UID 缺失与存储读取错误。UID 映射可用后按账户、UIDVALIDITY 和 UID 读取并复核当前标志。仍缺映射时继续待核实。未把 UID 或 UIDVALIDITY 变化当作远端写入证据。

### 11.3 视图与操作

- [发件箱列表](../../../../crates/gpui-app/src/views/outbox_view.rs)、[详情](../../../../crates/gpui-app/src/views/outbox_detail.rs)、[操作](../../../../crates/gpui-app/src/views/outbox_actions.rs) 与 [数据规则](../../../../crates/gpui-app/src/views/outbox_rules.rs) 单独实现。原列表仅保留调用。队列按发送与同步分组，主题单行省略，状态可中英文阅读，协议码展开后可见。
- [活动队列投影](../../../../crates/storage/src/store/scheduled_sends.rs) 保持原审计查询可用。放弃需确认，严格限定账户、条目和状态，只从本地活动队列移除。已进入远端发送或同步执行中的条目受现有状态门控。

### 11.4 细项

| 项目 | 实现与验收依据 |
| --- | --- |
| 排序及持久化 | 使用共享排序按钮和原生菜单。发件箱偏好独立持久化，组内采用时间、状态或账户排序。见 `sorts_filters_searches_and_limits_batch_to_eligible_checked_rows` 和原生偏好往返用例。 |
| 筛选及计数 | 全部、需处理、定时、发送中、待核实五项，计数基于当前发件箱搜索范围。见纯规则测试与 `outbox-filter` 场景。 |
| 发件箱搜索 | 复用搜索输入框，在队列中搜索主题、收件人、账户。支持 `subject:`、`to:` 和 `account:`，其他运算符给出诊断。 |
| 多选及批量 | 作用范围由选区和条目状态共同决定。失败重试限可安全回放的同步操作，未知发送保留在待核实。见纯规则测试和存储控制测试。 |
| 行右键菜单 | 复用原生上下文菜单。点到选区外时切换选区。放弃队列前要求确认。见 `outbox-menu` 场景。 |
| 阅读区 | 展示发送快照的收件人、正文预览和计划时间；取消排程后可继续编辑。同步详情展示关联邮件、源和目标、尝试次数、最近八次核对和人话原因，原始码可展开。见 `outbox-detail` 场景。 |
| 侧栏需处理计数 | 仅统计失败和待核实。后台正式完成或核对失败后发布队列变化事件。 |
| 已完成队列清理 | 已完成、已取消和已放弃条目离开活动列表；保存必要审计状态。 |

### 验证进度

- 2026-12-05 10:44 +08:00。OpenSpec 严格校验通过。Python 脚本语法与翻译键检查通过。SQLite 快速检查验证两个队列查询可解析及八条历史上限。
- `exchange::outbox_move::finds_changed_item_id_without_reissuing_move` 先观察到旧 ID 失效后条目仍被留在待核实。失败原因定位到邮件列表信封查询未返回 RFC Message-ID。改用原始标识查询后的复跑为 `1 passed; 0 failed`。首次正常回放只发一次 `MoveItem`。再次核对只读取。已有新 ID、找到新 ID、找不到、位于别处与仍在源夹均在该沙箱覆盖。
- `unmapped_imap_flag_verification_waits_for_local_identity` 通过。该回归以无 UID 夹具验证独立诊断和停止点，旧代码对此夹具返回 `OUTBOX_IMAP_UID_MISSING`。未单独构建原版本运行该断言。
- `queue_controls_are_account_scoped_and_never_replay_an_unknown_write`、发件箱排序筛选及批量作用范围用例、四种排序与收件人搜索用例、窗口偏好兼容往返均通过。
- 2026-12-05 10:55 +08:00。ARM64 Debug harness 通过构建。480×420 截图通过私有桌面采集，客户区逻辑尺寸实测 480×420，长标题单行省略。PNG SHA-256 为 `c2e0377adf8b533dfa0beea85a0a9c723c5d2394e441b06977441c4ce6612cd7`，测试进程自然退出。首轮宽窗在旧时限内未准备好，保留失败回执并改用冻结的二进制副本重试。
- 首轮全仓测试在发布 Debug 二进制时碰到同一文件被截图进程打开。截图用副本与 Cargo 目录分离后重试。首轮受影响 crate 套件有一项缓存统计失败，期望 `(0, 2)`，实得 `(0, 1)`。源码有 250 毫秒扫描预算。第二次全仓测试使用 `RUST_TEST_THREADS=2`，该项通过。全仓复跑 90 个测试结果块，合计 1,460 通过、0 失败、48 忽略。
- 2026-12-05 11:03 +08:00。严格 Clippy 的最后一次运行退出码为 0，OpenSpec 严格校验退出码为 0。整仓格式检查退出码为 1，仍报告并行场景代码 `crates/gpui-app/src/harness/window.rs` 的一处换行差异。具体命令输出保存于 本地验收产物，未随仓库发布。
- 2026-12-05 11:06 +08:00。目检预验收截图发现菜单翻译键直出，随后修正并增加译文断言。最终 ARM64 Debug 二进制 SHA-256 为 `a41e38f49196dafa721a99ac5f0e212d94e228b2cd604d82388e13db5c82da59`。排序、筛选、菜单和详情的浅深色共八张宽窗截图，另有一张 480×420 窄窗截图。九张图逐张核对截图哈希、窗口尺寸、内存凭据、网络拒绝、临时资料清理及自然退出。两轮输入桌面均保持为 `Default`，两个私有桌面均已关闭。目检最终深色菜单显示实际译文，右栏错误码按钮收为内容宽度。 最终截图清单（本地验收产物，未随仓库发布） · 浅色详情（本地验收产物，未随仓库发布） · 深色菜单（本地验收产物，未随仓库发布） · 480 宽（本地验收产物，未随仓库发布）

### 真实账户待核对

- 11.1 已记录可复现的代码路径和候选入口。截图中的实际移动发起方仍未知，保留该项待核对。真实账户补验需确认目标文件夹查询能取回实际 InternetMessageId，以及已积压条目中有多少条具备足够的身份信息。对 IMAP 条目，需要确认下一次同步是否恢复该邮件的 UID 映射。
- 11.2、11.3 和 11.4 已通过隔离验收。本轮验收使用 ARM64 Debug 和合成资料。

### 文件和最终命令记录

- 协议、同步与服务改动涉及 `backends/src/ews/{move_identity,item_resp,types,mod}.rs`、`service/src/outbox_worker/{verify_ews,executor,exec_ews,replay,mod,tests}.rs`、`service/src/outbox_worker/tests/verification.rs`、`service/src/ews_sync/{items,sync}.rs`、`service/src/message/{ops,outbox_controls,mod}.rs` 和 `service/src/platform.rs`。
- 存储与夹具改动涉及 `storage/src/store/{ews_identity,outbox_admin,outbox_controls,scheduled_sends,mod}.rs`、`storage/src/{lib,types}.rs`、`storage/tests/outbox/{main,view_controls}.rs` 和 `service/tests/service_flows/exchange{.rs,/outbox_move.rs}`。
- 界面与验收改动涉及 `gpui-app/src/views/{outbox_view,outbox_actions,outbox_rules,outbox_detail,operations,message_list,mail_search,shell,shell_data,shell_security,sidebar,overlays,reader_widgets,appearance,mod}.rs`、`gpui-app/src/views/mail_search/sort.rs`、`gpui-app/src/views/outbox_view/harness.rs`、`gpui-app/src/state/native_preferences.rs`、`gpui-app/src/catalog.json`、`gpui-app/src/harness/{mod,polish}.rs`、`scripts/ui_loop.py` 和 `tests/tour/native_acceptance/probe.py`。同步更新 `README.md`、`AGENTS.md`、`docs/interaction-guide.md` 和本变更的任务与回执。
- 整仓格式检查末尾报告 `crates/gpui-app/src/harness/window.rs:658` 的换行差异，退出码 1。严格 Clippy 末尾为 `Finished dev profile`，退出码 0。全仓测试末尾为 `workspace tests exit: 0`。最终 OpenSpec 输出 `Change 'gpui-interaction-polish' is valid`。2026-12-05 11:08 +08:00 的最终 GPUI 发件箱定向测试报告 `2 passed; 0 failed`，退出码 0。

| 场景 | 浅色 | 深色 |
| --- | --- | --- |
| 排序 | outbox-sorted.png（本地验收产物，未随仓库发布） | outbox-sorted-dark.png（本地验收产物，未随仓库发布） |
| 筛选 | outbox-filter.png（本地验收产物，未随仓库发布） | outbox-filter-dark.png（本地验收产物，未随仓库发布） |
| 菜单 | outbox-menu.png（本地验收产物，未随仓库发布） | outbox-menu-dark.png（本地验收产物，未随仓库发布） |
| 详情 | outbox-detail.png（本地验收产物，未随仓库发布） | outbox-detail-dark.png（本地验收产物，未随仓库发布） |
| 480×420 | outbox-480.png（本地验收产物，未随仓库发布） |  |

截图 manifest（本地验收产物，未随仓库发布） · 宽窗桌面隔离（本地验收产物，未随仓库发布） · 窄窗桌面隔离（本地验收产物，未随仓库发布）

## Exchange 乱码旧缓存按需重取（2026-12-05）

### 触发与结果

- 阅读器打开有 EWS ItemId 的邮件时，若旧正文含 Unicode 替换字符且只有历史转码文本，或正文已缺失且原始摘要仍含替换字符，才考虑回源。应用须解锁，账户须启用并可用，允许网络且账户策略须允许修复。Windows 局域网连接可用于内网 Exchange。仍可读的原始 MIME 继续走本地重解。
- 每次只请求这一封的 `GetItem(MimeContent)`。账户前台许可内再次检查当前缓存，并发打开共享已发布结果。失败尝试次数与重试时间保存在进程内，最多记录 256 封。沿用前台读取适用的短指数退避（15 秒起，最长 5 分钟）和认证失败 60 分钟退避。由再次打开触发重试。
- 成功后保存原始 MIME，按现有解码器重建正文与列表摘要，在同一数据库事务提交正文引用、摘要和全文索引。沿用现有 ItemId 与原引用的比较更新。原始 MIME 引用标记能避免服务器遗留附件标志再次触发相同 MIME 请求。
- 正文区以一行文案提示修复中、离线、只读、账户不可用、退避或失败，继续显示收到的旧正文。成功后在原位置替换内容并合并刷新列表。

### 改动文件

- 服务入口与实现位于 `crates/service/src/sync_commands/{body,body_preview,body_cache_tests,dto,ews_charset,mod}.rs`，`crates/service/Cargo.toml` 为现有 Windows 依赖启用连通性查询。协议沙箱位于 `crates/service/tests/service_flows/{exchange.rs,exchange/charset_repair.rs}`。
- 存储改动位于 `crates/storage/src/{mappers/blob.rs,store/body_cache.rs,store/ews_identity.rs,store/search_index.rs}`。界面和采集入口位于 `crates/gpui-app/src/{catalog.json,views/reader.rs,views/reader_widgets.rs,harness/charset.rs,harness/fixtures.rs,harness/mod.rs,harness/window.rs}` 与 `scripts/ui_loop.py`。
- 同步更新 `README.md`、`AGENTS.md` 和本变更的任务及回执。

### 验证

- 修复前，沙箱在正文断言处返回 `Fixture ����`，定向测试退出 101。修复后 6 个 EWS 环回用例通过，覆盖中文正文、摘要、旧索引词移除、原始 MIME 逐字节落盘、有原始 MIME 时零请求、并发及再次打开去重、只读和停用零请求、失败退避以及 ItemId 变化时拒绝发布。单独启用 `ui-harness` 的离线用例返回离线提示并验证零请求。离线用例在隔离子进程中安装内存凭据库。
- 2026-12-05 11:48 +08:00。ARM64 Debug 的浅色截图经私有桌面采集并目检，状态行位于正文上方，乱码旧正文仍可见。采集客户端逻辑尺寸为 1440×900，PNG SHA-256 为 `67fc724e1418d478d1e53e53413407d9d69d6e4ffdbd431c2a44d6a1fa9ced0b`。凭据后端为内存，网络拒绝，采集进程自然退出，临时资料已清理。输入桌面始终为 `Default`，58 次采样中前台窗口和鼠标位置均无变化。 浅色截图（本地验收产物，未随仓库发布） · 采集清单（本地验收产物，未随仓库发布） · 私有桌面隔离回执（本地验收产物，未随仓库发布）
- 验证使用合成资料和环回 EWS。真实账户里的具体邮件仍待核对。正式版文件未重建，运行中的正式版未干预。

| 命令 | 结果与尾部 |
| --- | --- |
| `cargo fmt --all --check` | 本次 Rust 改动通过定向格式检查。整仓检查只报告开工前已有的 `harness/window.rs` 并行审计换行，保持原样。 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 退出 0，`Finished dev profile [unoptimized] target(s) in 4.42s`。 |
| `cargo test -p mailbox-service -p mailbox-storage -p mailbox-gpui --no-fail-fast` | 退出 0，958 通过、0 失败、28 忽略。 |
| `cargo test -p mailbox-service --features ui-harness --test service_flows exchange_reader_skips_refetch_when_offline` | 退出 0，`1 passed; 0 failed`。 |
| `cargo test --workspace --no-fail-fast` | 退出 0，`RUST_TEST_THREADS=1`，90 个结果段合计 1,466 通过、0 失败、48 忽略。最后一个文档测试段为 `test result: ok`。链接器报告 MSVC `LNK4098`。 |
| `cargo build -p mailbox-gpui --bin mailbox-app --features ui-harness` | 退出 0，`Finished dev profile [unoptimized] target(s) in 1m 02s`，PE 机器码为 `0xAA64`。 |
| `python -B scripts/ui_loop.py capture --round 2026120510 --skip-build --scenarios reader-charset-refetch --ui-size 1440x900 --verify-window-size` | 退出 0，尾部为本轮 `manifest.json` 路径。 |
| `openspec validate gpui-interaction-polish --strict` | 退出 0，`Change 'gpui-interaction-polish' is valid`。 |
| 覆盖率补验 | 原始 `cargo llvm-cov` 的 6 个回归通过，ARM64 MSVC profile 合并报 `symbol name is empty`。独立重跑后，7 份测试 profile 通过名称哈希核对，在副本上恢复对齐并重新导出。尾部为 `ews_charset.rs: 233/287 lines (81.18%)`，统计范围为本次新增的服务修复模块。 |

Cargo 命令的目标目录为 `target/sol-refetch`。 严格 Clippy 日志（本地验收产物，未随仓库发布） · 离线用例日志（本地验收产物，未随仓库发布） · 全仓测试日志（本地验收产物，未随仓库发布） · 覆盖率恢复日志（本地验收产物，未随仓库发布）

### 11.1 来源确认（2026-12-05 +08:00）

用户确认，截图中「广发证券」一批 Move 操作由用户自建的规则发起，属于正常来源。根因与修复见上文，11.1 据此勾选。

