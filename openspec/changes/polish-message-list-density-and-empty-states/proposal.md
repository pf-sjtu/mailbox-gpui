## Why

基于真机与多视口走查截图反馈，邮件列表栏存在九类直接影响可读性、信息密度与日常交互效率的 UI/UX 缺陷：

1. **列表头拥挤与标题截断**：「统一收件箱」被「AI 总结」「清理低分」「立即同步」三个文本按钮挤压成「统一…」，「100 封邮件」强制换行。
2. **分类 Tab 折行孤悬**：「全部 / 重要 / 待办 / 通知与验证码 / 订阅 / 待审」折为两行，「待审」孤悬第二行，缺乏单行横向滚动/清晰下划线选中态。
3. **两层筛选视觉层级打架**：搜索框下方的「全部 / 未读 / 星标 / 附件」chip 与上方分类 Tab 均为圆角胶囊，层级主次不清且间距未严格对齐 4/8px 栅格。
4. **行内噪声与信息层级倒置**：每行无摘要时重复渲染「无正文预览」占高；非多账户或常规视图下账户 chip 过大过重；行内首行放主题而非「发件人（未读加粗）+ 时间 / 主题 / 预览 / 次要 chip」。
5. **常驻复选框挤压主题**：每行左侧常驻复选框占宽，导致主题被截断；缺少 hover/键盘焦点/多选模式才显现且与未读点共用槽位的防跳动设计。
6. **选中态过重与五态层级不清**：选中行左侧黑条与重灰底过重，未读/已读/选中/hover/focus-visible 在浅色与深色主题下的层次与内嵌焦点环协调性不足。
7. **智能视图空态文案错误**：「已延后」等智能视图、快捷筛选、分类 Tab、搜索结果空态混用收件箱的「点击右上角立即同步拉取历史邮件 / 同步更多历史邮件」引导。
8. **同步状态横幅常驻抢占重点**：「部分文件夹同步未完成，将按退避计划重试」长期占据整行且形似报错，缺少人性化语气、查看详情折叠、手动关闭与成功后自动消隐。
9. **切夹/加载闪烁**：切换文件夹或加载更多时立即卸载列表显示居中转圈且行项附带 460ms `rise` 动画，缺乏尊重 `prefers-reduced-motion` 的 shimmer 骨架屏与防闪烁门控。

## What Changes

- **重构列表头与单行分类 Tab**（`MessageList.header.tsx`、`MessageList.categories.ts`、`polish-list.css`）：标题与弱化小字计数同行显示并保障标题不被截断；次要动作（AI 总结 / 清理低分）收为带 tooltip 的 32px（窄屏 40px）紧凑图标按钮，保留主按钮「立即同步」并在极窄容器下自适应收缩；分类 Tab 固定单行不折行（横向可滚 + 清晰下划线指示），与下层次级过滤 chip 明确区分主次层级。
- **降噪邮件行与共用复选框槽位**（`MessageList.row.tsx`、`VirtualMessageRows.tsx`、`MessageBatchBar.tsx`、`polish-list.css`）：重排信息层级为「发件人 + 状态图标 + 时间 / 主题 / 可选预览 / 次要 chip」；无真实摘要时不渲染预览行；账户 chip 仅在跨账户多账户视图显示且极简弱化；左侧 18px 固定槽位由未读圆点与复选框共用，复选框仅在 hover / `focus-within` / 已勾选 / 多选模式显形；重构浅深色五态与 `inset` `focus-visible` 环。
- **上下文空态、可折叠同步状态条与防闪烁骨架屏**（新增 `MessageList.empty.tsx`、`MessageList.syncStatus.tsx`、`MessageList.skeleton.tsx`、`MessageList.icons.tsx` 及对应 i18n key）：按视图上下文（已延后 / 未读 / 星标 / 含附件 / 自定义智能文件夹 / 快捷筛选 / 分类 / 搜索 / 无账户 / 真收件箱）展示精准文案与引导；将局部警告收为紧凑可折叠（带「查看详情」）且可关闭的温和提示条，同步成功后自动消隐；加载态使用尊重 `prefers-reduced-motion` 的 shimmer 骨架屏并禁用列表行重渲染入场闪烁。

## Capabilities

### New Capabilities

- `list-header-and-tabs`: 单行自适应列表头（标题+同行弱化计数+图标化次要动作）、单行横向可滚分类 Tab 与次层过滤 chip 的两级筛选视觉体系。
- `row-hierarchy-and-states`: 发件人优先的四层邮件行信息结构、无预览降噪、多账户极简徽标、未读点/复选框共用防跳动槽位与浅深色五态层级。
- `contextual-empty-states`: 按智能文件夹（含已延后按 Z 提示）、快捷筛选、分类 Tab、搜索、无账户与真收件箱区分的上下文空态，以及防闪烁 shimmer 骨架屏。
- `sync-status-banner`: 紧凑、温和、可展开「查看详情」、可关闭并在同步成功后自动消隐的同步状态条。

## Impact

- 严格限定改动范围：`src/components/{MessageList.tsx,MessageList.header.tsx,MessageList.row.tsx,MessageList.categories.ts,MessageBatchBar.tsx,VirtualMessageRows.tsx}` 及新增 `src/components/MessageList.{icons,empty,skeleton,syncStatus}.tsx`、`src/styles/app/polish-list.css`、`src/styles/app.css` 末尾导入一行、`src/i18n/{zh,en}/superhuman_ux.ts` 新增 key 及 Vitest 测试文件。
- 严禁修改 `MessageReader*`、`MailHtmlFrame`、`Sidebar*`、`settings*`、`tokens.css`、`primitives/*`、`SyncStatusBar.tsx`、`MessageActionModals.tsx`；所有新建与修改文件保持 ≤400 行，不新增硬编码业务色或 `<11px` 字号。
