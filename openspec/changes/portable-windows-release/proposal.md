## Why

Mailbox 的正式版已内嵌界面，完整使用本地脱敏仍依赖旁置运行时。开机启动旧接口只检查登记状态，移动程序后难以判断入口是否过期，脱敏托管也会调用额外的命令行工具。

## What Changes

- 正式交付为标准 Windows ARM64 Tauri exe，界面内嵌。日常收发和阅读使用该 exe，本地脱敏需要独立运行时。历史内嵌运行时便携版已停产。
- 普通启动使用 GUI 子系统，启动链路和脱敏托管使用 Windows 原生接口。显式 Debug 构建提供控制台。
- 设置页显示当前及可识别的历史开机启动登记。程序移动后可更新 Mailbox 自己的入口，外部入口存在冲突时显示来源和处理状态。
- 用实际移动后的发布产物验收资源、启动、通知身份及开机启动迁移。优先从后台或隔离环境验证。

## Capabilities

### New Capabilities

当前无已归档的主规格，沿用在途变更中的能力路径补充独立要求。

- `build-release` — 标准 Release、普通启动以及实际移动的验收标准。
- `app-shell` — 开机启动登记盘点、路径更新、去重和反馈。

### Modified Capabilities

暂无主规格条目需要直接修改。

## Impact

- 历史依据为 `polish-release-readiness`、`bootstrap-multi-mailbox-client` 和 `ai-deid-gateway`。在途规格要求继续适用。
- 涉及 ARM64 发布脚本、脱敏托管、Windows 通知与开机启动登记、同步设置界面。
- 程序文件与用户资料分开。设置、数据库及缓存继续使用用户目录，凭据继续保存在 Windows 凭据管理器。更换系统账户或电脑后的资料恢复仍使用各自的原有流程。
