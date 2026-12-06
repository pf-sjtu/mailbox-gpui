## Why

在 2026-11 浏览器全视口走查与代码审计中，前端存在五类直接影响日常可用性与发布质量的问题：

1. **切信闪烁与列表刷新抖动**：`useMessageList` 在切换邮件时即便 `bodyCache` 已命中，仍先执行 `setBodyLoading(true)` 与 `setMessageBody(null)` 卸载 `MailHtmlFrame` 并触发全局 loading；后台 `quiet` 刷新使用全对象 `JSON.stringify` 比对且缺少虚拟列表滚动锚定。
2. **虚拟列表性能瀑布与触底断档**：`VirtualMessageRows` 在 ref 回调中同步调用 `setRevision` 引发回流瀑布；缺乏行级 `ResizeObserver` 帧合并、顶部插入滚动锚定、底部 300px 自动触底加载以及 `listbox` / `aria-activedescendant` 无障碍语义。
3. **暗色模式 HTML 邮件刺眼反差与原生控件白框**：`sandbox.ts` 硬编码亮色 `#fffdf8` / `#2b2c28`，`tokens.css` 缺少 `color-scheme: dark` 导致原生 checkbox 反白，且部分样式存在 `<11px` 字号与硬编码 `#hex`。
4. **Web Mock 规则中心 P0 崩溃与生产包体积污染**：`src/api/mock/rules.ts` 返回 `{ all: [...] }` 与前端数组消费契约冲突导致白屏报错；`src/api/core.ts` 无条件引用 `./mock` 导致 `dist/assets/mock-*.js` 残留于桌面生产包。
5. **窄屏与中屏响应式布局截断**：`390×844` 下 `.reader-header` 三列 Grid 挤压标题至竖排单字折行，`.mobile-top-nav` 缺少规则/撰写入口；`900×560` 下折叠侧栏快捷入口与折叠手柄可见性不足；临时邮箱未配置空态留白过大、设置行宽屏对齐松散。

## What Changes

- **极速缓存切信与静默对账**：`App.messages.ts` 同步读取 `bodyCache.get(id)` 立即填充正文（零骨架闪烁）；重构 `bodyCache.ts` 为 O(1) 字节统计 LRU；后台 `quiet` 刷新改用关键字段逐项比对，内容一致时复用数组引用；分离 `globalLoading` 与局部 `bodyLoading` / `loadingMore` 语义并优化 `App.panes.tsx` memo 边界。
- **虚拟列表帧合并与滚动锚定**：`VirtualMessageRows.tsx` 使用共享 `ResizeObserver` + 单次 `requestAnimationFrame` 批量写入行高；容器设置 `overflow-anchor: none`；`scrollTop > 24` 且头部新增邮件时精确补偿 `scrollTop`；底部 `300px` 哨兵 `IntersectionObserver` 自动触发 `onLoadMore`；补全 `role="listbox"` / `aria-activedescendant` 与键盘焦点同步。
- **暗色 HTML 邮件自适应沙箱与主题控件**：`mailSecurity/sandbox.ts` 提供暗色自适应样式注入与 `applySandboxTheme`（保持 `sandbox="allow-same-origin"` 与 `script-src 'none'` 零放宽，图像不反相）；`MailHtmlFrame.tsx` 监听 `document.documentElement` 主题属性并在暗色模式下提供右上角「原始白底 / 暗色适配」开关（支持外部 `forceOriginalLight`）；`tokens.css` 声明 `color-scheme: dark` 并清理 `<11px` 字号与硬编码 `#hex`。
- **Mock 规则修复与生产包裁剪**：修复 `src/api/mock/rules.ts` 为数组结构并支持有状态 upsert/delete；`src/api/core.ts` 与 `vite.config.ts` 用 `import.meta.env.DEV || import.meta.env.VITE_ENABLE_MOCK === "1"` 静态门控动态加载 `./mock`，生产构建彻底剥离 `mock-*.js`。
- **全视口响应式精修**：修复 `390×844` `.reader-header` 双行流式排列与 `.mobile-top-nav`；增强 `900×560` 侧栏折叠/快捷入口可见性；优化 `.tempmail-empty-config` 居中卡片与 `.setting-row` 桌面紧凑对齐。

## Capabilities

### New Capabilities

- `instant-reader-and-virtual-list`: 同步正文缓存秒开切换、局部加载解耦、静默列表合并、rAF 帧合并虚拟列表、顶部插入滚动锚定、300px 哨兵自动分页与 listbox ARIA 焦点同步。
- `dark-mode-adaptive-mail-sandbox`: 严格保持 `allow-same-origin` 与 `script-src 'none'` 的暗色 HTML 自适应沙箱、右上角「原始白底 / 暗色适配」逃生开关、`color-scheme: dark` 原生控件适配与视觉 token 清理。
- `responsive-layout-and-prod-tree-shake`: 390×844 / 900×560 响应式头栏与空态/设置行排版修复、Web Mock 规则数据结构修复，以及基于环境变量的 Mock 生产构建 Tree-Shake 裁剪。

## Impact

- 受影响文件严格限定于：`vite.config.ts`、`src/api/{core.ts, mock/rules.ts}`、`src/mailSecurity/sandbox.ts`、`src/components/{MailHtmlFrame.tsx, VirtualMessageRows.tsx}`、`src/{App.messages.ts, App.panes.tsx, bodyCache.ts, tempmail.listPane.tsx}` 及 `src/styles/{tokens.css, app/app-column.css, app/heatmap-unsub.css, app/stats-reader.css, app/tempmail-compose.css, app/audit-ux.css, primitives/folder-account.css}`。
- 严格保持 `App.messages.ts`、`App.panes.tsx`、`VirtualMessageRows.tsx`、`MailHtmlFrame.tsx` 既有导出符号与必填 props/返回值向后兼容，新增参数与 props 均为可选。
- 不修改 Rust 后端、不放宽安全沙箱策略、不修改 `App.tsx` / `MessageList.tsx` / `MessageReader.tsx` / `src/api/message.ts`。
