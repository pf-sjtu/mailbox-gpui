## 1. OpenSpec 立项与基线确认

- [x] 1.1 确认工作区基于 `feat/flagship-evolution-2026-11`，完成依赖就绪与基线 `tsc` / `vitest` 验证。
- [x] 1.2 建立 `.openspec.yaml`、`proposal.md`、`design.md`、`tasks.md` 与 4 个 capability specs，运行 `openspec validate polish-message-list-density-and-empty-states` 通过并提交 Phase A。

## 2. 列表头、单行分类 Tab 与次层过滤

- [x] 2.1 创建 `src/components/MessageList.icons.tsx` 提供列表专用统一描边 SVG 图标（AI 总结、清理、同步、搜索、状态、空态插画图标）。
- [x] 2.2 重构 `src/components/MessageList.header.tsx`：标题与计数同行显示、多选模式显露全选框、AI 总结/清理低分收为带 tooltip 紧凑图标按钮、主按钮「立即同步」窄容器自适应收缩、分类 Tab 单行横向可滚且选中态为清晰下划线。
- [x] 2.3 优化 `src/components/MessageList.categories.ts` 与 `MessageList.tsx` 中的分类计数及搜索/过滤两级视觉结构（4/8px 栅格）。

## 3. 邮件行层级、防跳动复选框与五态视觉

- [x] 3.1 重构 `src/components/MessageList.row.tsx`：层级调整为「发件人+时间 / 主题 / 可选预览 / 次要 chip」；无真实摘要时不渲染预览行；账户 chip 仅在多账户跨账户视图渲染且弱化紧凑；未读点与复选框共用左侧 18px 槽位。
- [x] 3.2 优化 `src/components/VirtualMessageRows.tsx` 与 `src/components/MessageBatchBar.tsx`：适配更新后的行高估算与批操作工具栏视觉一致性。
- [x] 3.3 编写 `src/styles/app/polish-list.css` 并在 `src/styles/app.css` 末尾导入：实现浅/深色五态（未读/已读/选中/hover/`inset` focus-visible）、兼容 `data-importance`、触控目标 ≥32px（窄屏 ≥40px）、容器查询与 `prefers-reduced-motion`。

## 4. 上下文空态、同步状态条与骨架屏防闪烁

- [x] 4.1 创建 `src/components/MessageList.empty.tsx` 与补充 `src/i18n/{zh,en}/superhuman_ux.ts` key：为已延后（含按 Z 提示）、未读、星标、含附件、自定义智能文件夹、快捷筛选、分类 Tab、搜索、无账户与真收件箱提供精准空态。
- [x] 4.2 创建 `src/components/MessageList.syncStatus.tsx`：将「部分文件夹同步未完成，将按退避计划重试」收为温和紧凑可折叠（查看详情）可关闭的状态条，同步成功自动消隐。
- [x] 4.3 创建 `src/components/MessageList.skeleton.tsx` 并在 `MessageList.tsx` 接入防闪烁加载门控与列表入场动画覆盖。

## 5. 测试、真机视口截图迭代与提交验收

- [x] 5.1 新增/更新 Vitest 测试覆盖列表头布局语义、单行分类 Tab、无预览隐藏、账户 chip 多账户门控、上下文空态（已延后/搜索/筛选）、同步状态条展开关闭与自动消隐、骨架屏加载态。
- [x] 5.2 运行 `tsc --noEmit`、`vitest run`、`VITE_ENABLE_MOCK=1` 构建 + `vite preview` + Playwright 截图（`1440×900` 浅/深、`900×560`、`390×844`）并逐张 `read_file` 自查迭代至无缺陷；结束后清理 preview 进程并执行 clean `pnpm build`。
- [x] 5.3 验证全部改动文件 ≤400 行、无越界文件、`openspec validate` 通过、勾选 `tasks.md`，提交代码与 `git notes` 后向 `@verifier-polish` 汇报。
