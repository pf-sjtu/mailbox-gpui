## ADDED Requirements

### Requirement: 暗色模式 HTML 邮件自适应沙箱

HTML 邮件沙箱在暗色主题下 MUST 注入柔和暗色基础样式（深色表面 `#161a22`、浅色文字 `#e6eaf2`、高对比链接 `#7aa2f7`），温和收敛纯黑内联文字与白色/透明表格背景，且 MUST 保持 `img` / `svg` / `video` 不反相；沙箱 iframe MUST 严格保持 `sandbox="allow-same-origin"`（绝无 `allow-scripts`）与 CSP `script-src 'none'`。

#### Scenario: 暗色主题下渲染纯白背景 HTML 邮件
- **WHEN** 应用处于暗色模式且未开启原始白底模式
- **THEN** 沙箱文档注入暗色自适应样式表，CSP 仍包含 `script-src 'none'`，iframe `sandbox` 仍为 `allow-same-origin`

### Requirement: 阅读器原始白底与暗色适配切换开关

`MailHtmlFrame` MUST 自动监听 `document.documentElement` 主题属性并在暗色模式下于右上角提供轻巧切换按钮「原始白底 / 暗色适配」，同时支持外部可选 `forceOriginalLight` 与 `theme` prop 控制。

#### Scenario: 暗色模式下点击「原始白底」切换按钮
- **WHEN** 用户在暗色模式下点击 `MailHtmlFrame` 右上角「原始白底」按钮
- **THEN** 移除暗色自适应样式覆盖恢复邮件原始浅色纸面排版，按钮文案切换为「暗色适配」

### Requirement: 原生暗色控件声明与视觉 token 清理

`tokens.css` MUST 在暗色主题根选择器上声明 `color-scheme: dark`，且相关样式文件 MUST 清理 `< 11px` 极小字号与冗余硬编码 `#hex` 业务色。

#### Scenario: 暗色主题根选择器声明 color-scheme
- **WHEN** 页面激活暗色模式（`data-theme-mode="dark"` 或 `data-theme="dark"`）
- **THEN** 根元素具备 `color-scheme: dark`，原生 checkbox 与滚动条随暗色渲染
