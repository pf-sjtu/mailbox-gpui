## 1. OpenSpec 立项与基线确认

- [x] 1.1 确认工作区基于 spine commit `b87da54`，建立 `node_modules` 联接并跑通基线测试。
- [x] 1.2 编写 `.openspec.yaml`、`proposal.md`、`design.md`、`tasks.md` 及 3 个 capability specs，通过 `openspec validate`。

## 2. 秒开缓存切换与静默列表合并

- [x] 2.1 优化 `src/bodyCache.ts` 字节统计与 `peek` 能力，确保 LRU 淘汰复杂度为 O(1)。
- [x] 2.2 更新 `src/App.messages.ts`：选中邮件先同步读取 `bodyCache.get(id)` 立即写入 `messageBody` 且保持 `bodyLoading=false`；`quiet` 刷新改用关键字段对比避免不必要数组引用替换；导出 `globalLoading` 语义供外层解耦。
- [x] 2.3 优化 `src/App.panes.tsx` memo 边界与兼容扩展，避免无关状态传导重渲染。

## 3. 虚拟列表帧合并、滚动锚定与触底加载

- [x] 3.1 重构 `src/components/VirtualMessageRows.tsx`：共享 `ResizeObserver` + 单次 `requestAnimationFrame` 批量写入行高，容器设 `overflow-anchor: none`。
- [x] 3.2 实现顶部新增邮件且 `scrollTop > 24` 时的滚动锚点补偿（`scrollTop <= 24` 时不补偿）。
- [x] 3.3 新增底部 `300px` 哨兵 `IntersectionObserver` 自动触发可选 `onLoadMore`（仅当 `hasMore && !loadingMore`）。
- [x] 3.4 支持可选 `activeMessageId`、`role="listbox"`、`aria-activedescendant` 与键盘焦点滚入视口。

## 4. 暗色模式 HTML 邮件自适应沙箱与原生控件适配

- [x] 4.1 更新 `src/mailSecurity/sandbox.ts`：支持暗色柔和样式（`#161a22` 背景、`#e6eaf2` 文字、`#7aa2f7` 链接、纯黑文字/白底表格温和覆盖、图片不反相）与 `applySandboxTheme`，严守 `script-src 'none'`。
- [x] 4.2 更新 `src/components/MailHtmlFrame.tsx`：监听 `document.documentElement` 主题状态，暗色下默认应用暗色适配并在右上角提供「原始白底 / 暗色适配」开关（支持可选 `forceOriginalLight` / `theme` props），严守 `sandbox="allow-same-origin"`。
- [x] 4.3 更新 `src/styles/tokens.css` 与样式文件：暗色模式声明 `color-scheme: dark`，清理硬编码 `#hex` 与 `< 11px` 极小字号。

## 5. Mock 崩溃修复、生产剔除与全视口响应式修复

- [x] 5.1 修复 `src/api/mock/rules.ts` 中 `conditions` 数组形态与有状态 CRUD，消除规则中心白屏崩溃。
- [x] 5.2 更新 `src/api/core.ts` 与 `vite.config.ts`：用 `DEV || VITE_ENABLE_MOCK === "1"` 静态门控动态加载 `./mock`，验证 `pnpm build` 剥离 `mock-*.js` 且 `VITE_ENABLE_MOCK=1` 保留。
- [x] 5.3 修复 `390×844` `.reader-header` 双行流式排列与 `.mobile-top-nav`、`900×560` 中屏侧栏折叠/快捷入口可见性、`.tempmail-empty-config` 居中卡片与 `.setting-row` 紧凑对齐。

## 6. 测试与构建验收

- [x] 6.1 补充单元测试覆盖缓存零闪烁切信、静默刷新引用复用、虚拟列表帧合并/锚定/哨兵分页、暗色沙箱开关、Mock 规则修复。
- [x] 6.2 运行 `tsc --noEmit`、`vitest run`、生产 `vite build`（校验无 `mock-*.js`）与 `VITE_ENABLE_MOCK=1` 构建（校验有 `mock-*.js`），全修改文件 <= 400 行并提交。
