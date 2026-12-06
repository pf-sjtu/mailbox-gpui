## ADDED Requirements

### Requirement: 自适应高度单一滚动 HTML 邮件沙箱

`MailHtmlFrame` MUST 根据净化后 HTML 文档实际内容高度自适应调整 iframe 高度（受合理最小/最大高度边界与防抖约束），并响应容器宽度变化及图片加载事件复测高度，使阅读器外层 `.reader` 成为唯一纵向滚动容器；在加载中与未完成首帧测量前 MUST 展示骨架占位而非空圆角框。

#### Scenario: 邮件正文加载与图片尺寸变化后自适应更新高度
- **WHEN** `MailHtmlFrame` 加载 HTML 邮件正文或内嵌图片加载完成引起高度变化
- **THEN** iframe 高度同步更新为内容实际高度，iframe 自身不出现纵向滚动条，短邮件下方不产生大片空框

### Requirement: 无缝背景与非遮挡主题切换条

`MailHtmlFrame` 在暗色与浅色模式下 MUST 读取宿主阅读器 `--surface` 与 `--foreground` 色值使邮件底面与外层卡片无缝融合（无「框中框」突兀边界），同时 MUST 严格保持 `sandbox="allow-same-origin"`（禁止 `allow-scripts`）、CSP `script-src 'none'` 与 `nodeType === 1` 跨 realm DOM 判定；暗色模式下的「原始白底 / 暗色适配」开关 MUST 位于独立非遮挡控制条中，绝不浮在正文内容之上。

#### Scenario: 暗色模式下开关不遮挡正文且保持安全不变量
- **WHEN** 应用处于暗色模式并渲染 HTML 邮件
- **THEN** 「原始白底」按钮位于 iframe 上方独立控制栏不遮挡邮件正文，iframe 保持 `sandbox="allow-same-origin"` 与 `script-src 'none'`，背景与阅读器表面融合

### Requirement: 纯文本邮件舒适阅读排版

当邮件无 HTML 正文仅以纯文本呈现时，阅读器 MUST 将文本行宽限制在 `68ch–76ch` 舒适区间、行高 `1.6`，并优雅区分普通段落、引用块 `>`、签名分隔线 `-- ` 及等宽代码块。

#### Scenario: 纯文本邮件包含引用与签名块
- **WHEN** 阅读器渲染含 `>` 引用行与 `-- ` 签名分隔符的纯文本正文
- **THEN** 引用行以左侧引导线和弱化色块渲染，签名分隔符渲染为分割线且签名内容视觉弱化
