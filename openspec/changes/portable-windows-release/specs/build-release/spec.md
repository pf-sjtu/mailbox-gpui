## Purpose

保证 Mailbox Windows 标准 Release 可复制运行，普通启动无需打开命令行，并从实际移动后的产物验证界面和通知。

## ADDED Requirements

### Requirement: Windows 标准 Release 交付

Windows ARM64 正式交付 MUST 为内嵌生产前端的标准 Tauri exe，默认流程停止生成附带脱敏运行时的便携版。目标系统使用 Windows 11 Evergreen WebView2。用户资料和 Windows 凭据按现有约定管理。

#### Scenario: 从新目录首次启动

- **WHEN** 用户仅将正式 exe 复制到含空格的空目录，并从该处启动
- **THEN** 应用加载生产界面，初始化本地资料，并可连接已配置的邮箱
- **AND** 普通启动不触发运行时下载，且无需从旧目录读取应用文件

#### Scenario: 在新目录启用本地脱敏

- **WHEN** 用户在符合脱敏硬件条件的环境启用本地脱敏
- **THEN** 应用使用旁置或显式配置的独立运行时，并沿用现有的凭据、策略及故障关闭行为
- **AND** 运行时缺失、损坏或硬件不可用时报告可理解的失败，不回退到明文外发

#### Scenario: 在新目录接收系统通知

- **WHEN** 用户允许 Mailbox 系统通知并从新目录运行应用
- **THEN** 通知使用稳定的 Mailbox 身份，点击时可回到新路径运行的应用及相应邮件
- **AND** 从不含通知激活标识的历史自管快捷方式升级时，保留 Mailbox 身份并补齐协议型通知所需的稳定标识

### Requirement: Windows 普通启动无控制台

普通发布进程 MUST 使用 GUI 子系统。普通启动、托盘启动以及本地脱敏服务的托管检查在 Windows 上 MUST 不弹出控制台或启动命令解释器、进程及网络命令行工具。显式 Debug 构建可使用控制台输出诊断。

#### Scenario: 普通启动和托盘启动

- **WHEN** 从资源管理器启动发布 exe，或 Windows 调用其开机启动入口
- **THEN** 主进程及启动进程树不创建命令行窗口，也不启动 `cmd`、PowerShell、`tasklist`、`taskkill` 或 `netstat` 等命令工具

#### Scenario: 显式开发调试

- **WHEN** 以专用 Debug 构建或开发调试入口启动
- **THEN** 控制台可用于查看调试输出
