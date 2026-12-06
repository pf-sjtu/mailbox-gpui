## ADDED Requirements

### Requirement: Web Mock 规则中心数据结构修复

`src/api/mock/rules.ts` 中的 `mail_rule_list` 与 `mail_rule_upsert` MUST 返回符合 `MailRuleDto` 契约的数组形式 `conditions` 与 `actions` 及有效 `match_kind`，使规则中心在 Web Mock 模式下零报错渲染并支持新增/切换/删除。

#### Scenario: 在 Web Mock 模式打开规则中心
- **WHEN** 调用 `mail_rule_list` 并渲染规则列表
- **THEN** 返回规则的 `conditions` 为条件对象数组，无 `conditions.map is not a function` 运行时异常

### Requirement: 生产构建彻底剥离 Web Mock 模块

`src/api/core.ts` MUST 使用静态可折叠条件 `import.meta.env.DEV || import.meta.env.VITE_ENABLE_MOCK === "1"` 门控动态 `import("./mock")`，使默认生产构建 `dist/assets/` 不含 `mock-*.js`，而设置 `VITE_ENABLE_MOCK=1` 构建时保留 mock chunk 供 Web 走查。

#### Scenario: 默认生产构建产物校验
- **WHEN** 未设置 `VITE_ENABLE_MOCK=1` 执行生产构建
- **THEN** `dist/assets/` 中不包含任何 `mock-*.js` chunk

#### Scenario: 开启 VITE_ENABLE_MOCK=1 构建产物校验
- **WHEN** 设置 `VITE_ENABLE_MOCK=1` 执行构建
- **THEN** `dist/assets/` 包含按需加载的 `mock-*.js` chunk

### Requirement: 全视口响应式排版与空态对齐修复

在 `390×844` (`sm`) 视口下，`.reader-header` MUST 采用双行流式排列保证标题与元数据标签不发生单字竖排折行，`.mobile-top-nav` SHALL 提供完整视图切换与撰写入口；在 `900×560` (`md`) 视口下折叠侧栏导轨与折叠控制柄 MUST 清晰可见且列表区提供快捷操作入口；`.tempmail-empty-config` MUST 呈现垂直居中紧凑卡片，`.setting-row` MUST 在桌面宽屏保持文字与控件紧凑对齐。

#### Scenario: 窄屏 390×844 下查看阅读器头部
- **WHEN** 视口处于 `sm` 断点（390×844）
- **THEN** 返回按钮与操作栏居首行，邮件标题块占满次行全宽且不出现单字竖排折行
