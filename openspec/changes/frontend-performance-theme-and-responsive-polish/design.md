## Context

本变更对应 Track 5（前端性能、暗色邮件沙箱、Mock 裁剪与响应式排版精修），在冻结的契约底座 `b87da54` 上实施，严守文件独占边界与向后兼容契约。

## Goals / Non-Goals

- **Goals**：
  - 缓存命中切信实现零骨架闪烁与零全局 loading 触发；后台 `quiet` 刷新不触发不必要的对象序列化与列表重渲。
  - 虚拟列表消除 ref 同步重排瀑布，具备 `ResizeObserver` + `rAF` 批测量、头部新信滚动锚定、底部 300px 哨兵自动分页及 `listbox` 无障碍语义。
  - 暗色模式下沙箱邮件具备高可读暗色基础排版（图像不反相）且保留「原始白底」一键切换；绝不放宽 `sandbox="allow-same-origin"` 与 CSP `script-src 'none'`。
  - Web Mock 规则中心无崩溃；`pnpm build` 生产构建 `dist/assets/` 不含 `mock-*.js`，`VITE_ENABLE_MOCK=1` 保留可用。
  - `390×844` 与 `900×560` 视口及临时邮箱/设置页无折行挤压、空白洞与横向溢出。
- **Non-Goals**：
  - 不修改独占边界外文件（`App.tsx`、`MessageList.tsx`、`MessageReader.tsx`、`src/api/message.ts`、`src/mailSecurity/sanitize.ts` 等）。
  - 不新增外部虚拟滚动库依赖，保持零新增依赖轻量化。

## Decisions

### D1：同步缓存命中与局部 loading 解耦（`bodyCache.ts`, `App.messages.ts`, `App.panes.tsx`）

- `MessageBodyCache` 在 `set` 中维护递增式 `totalBytes`（O(1) 容量淘汰），保留 `get(id)` / `set(id, body)` / `load(id, factory)` / `clear()` 契约并提供可选 `peek(id)`。
- `useMessageList` 在 `selectedMessageId` 变更 effect 内先同步调用 `bodyCacheRef.current.get(selectedMessageId)`：若命中，立即 `setMessageBody(cached)`、`setBodyLoading(false)`、`setBodyError("")`，不置 `null`、不进 loading 态；未命中时才进入 `setBodyLoading(true)`。
- `useMessageList` 返回值完整保留既有字段（包括 `bodyLoading` / `loadingMore`），并额外导出 `globalLoading: messagesLoading`（供外层集成时仅将首屏/切夹加载绑定到顶栏全局进度条）。
- `quiet` 列表刷新改用 `isSameMessageEnvelope(a, b)` 对比 `MessageEnvelopeDto` 关键字段，全等时保留原对象与原数组引用。
- `App.panes.tsx` 的 `MobileNav`、`ListSection`、`SidebarSection` 使用 `React.memo` 包装以阻断无关状态抖动传导，保持组件签名与导出完全兼容。

### D2：帧合并虚拟列表与锚点滚动（`VirtualMessageRows.tsx`）

- 行节点通过单一共享 `ResizeObserver` 观察尺寸变动，写入待提交 Map 后合并到单次 `requestAnimationFrame` 批量更新 `heightsRef` 并触发一次 `revision` 递增；列表切换时清理过期 ID 缓存，防止内存无界增长。
- 滚动容器设置 `overflowAnchor: "none"` 禁用浏览器隐式锚定，改由 `useLayoutEffect` 在 `items` 头部发生新邮件插入且 `element.scrollTop > 24` 时按新增行高度精确补偿 `element.scrollTop += addedHeight`；当 `scrollTop <= 24` 时不补偿，确保用户位于顶部时新邮件立即可见。
- 底部 `300px` 哨兵配合 `IntersectionObserver`（`rootMargin: "0px 0px 300px 0px"`）在 `hasMore && !loadingMore && onLoadMore` 时自动触发分页；保留 `footer` 插槽兼容手动「加载更多」按钮。
- 支持可选 `activeMessageId`（兼容既有 `activeId`）、容器 `role="listbox"`、`aria-activedescendant` 与行 `role="option"` / `aria-selected`，在焦点位于列表内时同步聚焦当前激活项并滚入视口。

### D3：暗色模式自适应邮件沙箱（`mailSecurity/sandbox.ts`, `MailHtmlFrame.tsx`, `tokens.css`）

- 由于 `src/mailSecurity/sanitize.ts` 与 `src/App.reader.tsx` 在边界外，`mailSecurity/sandbox.ts` 在保留 `buildSandboxDocument(body, allowRemoteImages, mailStyleSheets, options?)` 签名向后兼容的同时，导出 `DARK_ADAPTIVE_STYLE_ID`、`buildDarkAdaptiveCss()` 与 `applySandboxTheme(documentHtml, theme, forceOriginalLight)` 纯函数。
- 暗色主题下（且未强制原始白底）注入柔和暗色基础样式：深色画布 `#161a22`、浅色文字 `#e6eaf2`、高对比链接 `#7aa2f7`，针对常见纯白/近白内联背景与 `bgcolor` 表格温和收敛至 `#1c212b`，针对纯黑/深灰内联文字收敛至 `#e6eaf2`，对 `img`/`svg`/`video` 禁用反相滤镜保持原色。
- `MailHtmlFrame.tsx` 通过 `MutationObserver` 监听 `document.documentElement` 的 `data-theme-mode` 与 `data-theme`（并支持可选 `theme` / `forceOriginalLight` / `onForceOriginalLightChange` props），在暗色模式下通过 `applySandboxTheme` 生成 `srcDoc` 并在外层壳体右上角渲染轻巧切换按钮「原始白底 / 暗色适配」。严守 `sandbox="allow-same-origin"` 与 CSP `script-src 'none'`。
- `tokens.css` 在 `:root` 声明 `color-scheme: light`，在 `:root[data-theme-mode="dark"], :root[data-theme="dark"]` 声明 `color-scheme: dark`，修复原生表单/滚动条反白问题。

### D4：Mock 修复与生产包裁剪（`api/mock/rules.ts`, `api/core.ts`, `vite.config.ts`）

- `api/mock/rules.ts` 将 `mail_rule_list` 的 `conditions` 修正为 `MailRuleDto` 要求的数组形态 `[{ field, op, value }]` 并补齐 `match_kind`；在内存维护规则列表使 `mail_rule_upsert`（兼容规范化数组或 `{ all }` 输入）与 `mail_rule_delete` 状态一致；修复 `recipient_autocomplete` 块级作用域与大小写匹配。
- `api/core.ts` 使用构建期静态可折叠常量 `import.meta.env.DEV || import.meta.env.VITE_ENABLE_MOCK === "1"` 门控 `import("./mock")`，配合 `vite.config.ts` 确保 `pnpm build` 彻底消除 `mock-*.js` chunk，而 `VITE_ENABLE_MOCK=1 pnpm build` 与 `pnpm dev` 保留按需 mock chunk。

### D5：全视口响应式与视觉规范清理（`src/styles/*`, `tempmail.listPane.tsx`, `App.panes.tsx`）

- `390×844` (`sm`)：`.reader-header` 改为两行 flex 流式布局（首行 `[返回] + [操作栏]`，次行 `100%` 宽 `.reader-title-block`），彻底杜绝标题/徽标竖排单字折行；`.mobile-top-nav` 补充「规则中心」与可选「撰写」入口并支持平滑换行/滚动。
- `900×560` (`md`)：收紧 `md` 断点三栏轨宽（避免 `768–900px` 横向溢出），提升 `.layout-rail` 边栏与 `.column-collapse-handle` 可见度，并在侧栏折叠态下于 `ListSection` 顶部提供快捷入口（撰写/设置）。
- `.tempmail-empty-config`：增加 `.tempmail-empty-card` 居中卡片容器，消除上下分裂与大面积死黑留白；`.setting-row` 在桌面非堆叠态下使 checkbox 与窄控件右对齐紧凑排布；清理 `heatmap-unsub.css` / `stats-reader.css` 的 `10px` 字号为 `var(--text-xs)`，清理 `folder-account.css` / `app-column.css` 的硬编码 `#hex`。

## Risks / Trade-offs

- 由于禁止修改 `App.tsx`，`App.tsx:205` 中的 `isGlobalLoading` 仍会读取 `useMessageList` 返回的 `bodyLoading || loadingMore`，需在交付 `[INTEGRATION HOOK]` 中提示由 `App.tsx` 负责方改接 `globalLoading`；不过同步缓存命中时 `bodyLoading` 已恒为 `false`，已消除切信时顶栏闪烁。
- 复杂营销 HTML 邮件若含非标准浅色背景图+深色字，暗色适配可能局部对比度下降；通过右上角一键「原始白底」开关提供无损逃生路径。
