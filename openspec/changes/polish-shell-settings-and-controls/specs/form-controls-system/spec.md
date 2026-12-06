# Unified Form Controls System

## Purpose

消除设置中心与壳层中原生表单控件尺寸过大、风格割裂及按键/禁用态反馈缺失问题，建立与设计 token 对齐的可访问控件体系。

## ADDED Requirements

### Requirement: Accessible Custom Switch and Checkbox Controls

系统 SHALL 提供样式统一且保留原生交互与读屏语义的 `<Switch>` 与 `<Checkbox>` 组件用于布尔开关与多选框。

#### Scenario: Switch preserves role="switch", aria-checked, and keyboard interaction
- **WHEN** 在设置页面渲染 `<Switch>`（含 `SettingToggle`）
- **THEN** 底层输入具备 `role="switch"` 与准确的 `aria-checked` 状态，支持 `Tab` 聚焦（仅 `:focus-visible` 显示焦点环）和 `Space` 切换，且在 `disabled` 时阻止变更并呈现弱化视觉态；
- **AND** 通知、同步、外观、AI 与 Jev 设置页中的开关选项不再直接暴露未样式化的大尺寸原生复选框。

### Requirement: Consistent Inputs, Selects, Buttons, and Error/Disabled States

系统 SHALL 统一文本/数字/时间输入框、下拉选择框及主/次/幽灵/危险四级按钮的尺寸、箭头、过渡动效及错误/禁用态。

#### Scenario: Controls honor token heights, invalid feedback, and clean button classes
- **WHEN** 渲染下拉框、时间/数字输入框或按钮
- **THEN** 控件高度统一对齐 `--control-h` / `--control-h-sm`，原生按钮类缺失（如 `btn--primary`、无样式 `<button>`）全部修正为规范类（`.btn-primary` / `.btn-secondary` / `.btn-ghost` / `.btn-danger`），支持 `disabled` 降透明/禁用指针及 `aria-invalid="true"` 错误边框。
