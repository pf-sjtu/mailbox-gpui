## ADDED Requirements

### Requirement: 渲染错误隔离

系统 MUST 以错误边界包住应用根与工作区：组件渲染异常时显示可重试的降级面板（不含邮件内容），MUST NOT 整窗白屏；工作区崩溃时侧栏导航仍可用。

#### Scenario: 阅读区组件抛错
- **WHEN** 工作区某组件渲染时抛出异常
- **THEN** 工作区显示错误摘要与「重试」，侧栏与列表仍可操作，点击重试后重新挂载

### Requirement: Toast 关闭回调恰好一次

Toast 的 `onDismiss` MUST 在每次关闭时恰好调用一次，包括 StrictMode 开发模式。

#### Scenario: 超时关闭
- **WHEN** 带 onDismiss 的 toast 到期或被 Esc 关闭
- **THEN** onDismiss 被调用一次

### Requirement: 撰写主操作常驻可见

撰写工作区的发送操作栏 MUST 在默认桌面窗口（≥1280×720）中无需滚动即可见。

#### Scenario: 1400×860 打开撰写
- **WHEN** 打开空白撰写
- **THEN** 「发送」按钮完整位于视口内

### Requirement: 邮件键盘快捷键

系统 SHALL 提供可关闭的全局邮件快捷键（导航、回复/转发、归档、删除、星标、未读、撰写、搜索、帮助）；输入控件聚焦、带系统修饰键、对话框打开或应用锁定时 MUST NOT 触发。

#### Scenario: 输入框中按 j
- **WHEN** 焦点位于搜索框或撰写正文并按下 `j`
- **THEN** 不切换邮件，字符正常输入

#### Scenario: 列表中按 j
- **WHEN** 邮件工作区无输入焦点并按下 `j`
- **THEN** 打开可见列表中当前选中项的下一封

### Requirement: HTML 正文阅读内边距

沙箱正文文档 MUST 为 body 提供阅读内边距，邮件自带样式仍可覆盖。

#### Scenario: 渲染无样式 HTML
- **WHEN** 渲染无内联样式的 HTML 邮件
- **THEN** 文字不紧贴容器边框
