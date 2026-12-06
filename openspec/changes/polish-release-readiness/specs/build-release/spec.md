## ADDED Requirements

### Requirement: 发布构建优化

release profile MUST 启用链接期优化、单 codegen unit 与调试信息剥离；MUST 保持 unwind panic 策略。

#### Scenario: 构建 release
- **WHEN** 执行 `cargo build --release`
- **THEN** 使用 thin LTO、codegen-units=1、strip debuginfo 配置

### Requirement: 前端生产包不含预览 Mock

生产包 MUST 仅在非 Tauri、非测试环境按需加载 Web Mock；Mock 模块 MUST NOT 位于主入口 chunk；第三方运行时 SHALL 拆分为独立 vendor chunk。

#### Scenario: 生产构建
- **WHEN** 执行 `pnpm build`
- **THEN** 主入口 chunk 不含 mock handler 代码且无 >500KB chunk 警告

### Requirement: 依赖升级受测试门禁约束

依赖升级 MUST 在 `pnpm test`、`pnpm build`、`cargo test` 全绿后保留；大版本升级失败时 MUST 回退并记录原因。

#### Scenario: 大版本升级失败
- **WHEN** 大版本升级导致测试或构建失败且无法小改修复
- **THEN** 回退到原版本并在 tasks 中记录
