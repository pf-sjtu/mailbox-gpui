## 1. OpenSpec 立项与工作区基线

- [x] 1.1 基于 `feat/flagship-evolution-2026-11` 建好 `node_modules` junction 并确认工具链可用。
- [x] 1.2 创建 `polish-reader-toolbar-and-content-flow` 规范文档（`.openspec.yaml`、`proposal.md`、`design.md`、`tasks.md` 及 4 个 capability specs）并通过 `openspec validate`。

## 2. 阅读器头部、工具条溢出菜单与标签行重构

- [x] 2.1 新建 `src/components/MessageReader.icons.tsx` 与 `src/components/MessageReader.toolbar.tsx`：实现主/次操作分组、单行 `ResizeObserver` 溢出计算、键盘可达「更多 ⋯」菜单（`ArrowUp/ArrowDown/Home/End/Escape`）及并入工具条的 AI 抽屉开关。
- [x] 2.2 更新 `src/components/MessageReader.tsx`：重构头部三层层级（主题 2 行省略 → 弱化 meta → 单行工具条）及按需展开的紧凑标签 chip 行（保留 `[data-reader-label-input='true']` 快捷键聚焦契约）。

## 3. 阅读器卡片节奏、折叠记忆与纯文本排版

- [x] 3.1 更新 `src/components/MessageReader.tsx` 与 `src/components/MessageReader.aiPanel.tsx`：统一安全横幅、附件条、AI 总结卡圆角/边框/内边距；为远程资源横幅增加「始终信任此发件人」本地持久化信任机制；AI 总结支持卡片内与工具条双向折叠且持久化状态；优化 `0..5` 重要度徽标克制配色。
- [x] 3.2 新建 `src/components/MessageReader.plainText.tsx`：实现 `72ch` 行宽、`1.6` 行高、引用块 `>`、签名分隔 `-- ` 与等宽代码块排版；接入 `MessageReader.tsx`。

## 4. 单一滚动自适应 HTML 沙箱与无缝深色适配

- [x] 4.1 更新 `src/mailSecurity/sandbox.ts`：保持 `script-src 'none'` 与既有暗色契约，新增可选 `surfaceBackground` / `surfaceColor` 注入及 `html, body { height: auto !important; overflow-y: hidden }` 防双滚动条规则。
- [x] 4.2 更新 `src/components/MailHtmlFrame.tsx`：保持 `sandbox="allow-same-origin"` 与 `nodeType === 1` 跨 realm 校验；实现 `load` / `ResizeObserver` / `MutationObserver` / 图片加载防抖自适应高度；添加加载骨架态；将「原始白底 / 暗色适配」按钮移至非遮挡独立顶条并动态匹配宿主 `--surface`。
- [x] 4.3 检查 `src/App.reader.tsx` 与 `src/components/AiSummaryPane.tsx`，确保透传属性与骨架加载/窄屏语义完整衔接。

## 5. 样式系统精修与窄屏 390×844 适配

- [x] 5.1 更新 `src/styles/app/stats-reader.css` 与新建 `src/styles/app/polish-reader.css`，在 `src/styles/app.css` 末尾追加 `@import "./app/polish-reader.css";`（严守无硬编码业务色、字号 `>= 11px`、4px 栅格、120–200ms 动效及 `prefers-reduced-motion`、桌面触控 `>= 32px`、窄屏 `>= 40px`）。
- [x] 5.2 实现 `sm`（390×844）窄屏单行头部工具条、返回按钮与底部粘性「回复」主操作栏。

## 6. 测试、浏览器截图自查与收尾

- [x] 6.1 编写 `src/components/MessageReader.polish.test.tsx`（覆盖自适应高度防抖更新、更多菜单溢出与键盘导航、标签按需展开、AI 折叠记忆、信任发件人、纯文本排版、安全不变量）。
- [x] 6.2 运行 `tsc --noEmit`、`pnpm test` 全部通过；使用 `$env:VITE_ENABLE_MOCK="1"; pnpm build` + `pnpm preview` + Playwright 在 1440×900 浅/深、900×560、390×844 截图自查并 `read_file` 看图迭代；停 preview 并跑 clean `pnpm build` 确认产物无 `mock-*.js`。
- [x] 6.3 确认改动文件均 `<= 400` 行且无越界修改，更新 `tasks.md` 复选框，`openspec validate` 通过并提交附 `git notes`。
