## Context

Tauri 正式构建已将生产 UI 内嵌。现有本地脱敏通过受监督的 `deid-server.exe` 和静态模型提供，旧版开机启动借助 Tauri 插件登记 HKCU `Run` 中的 `Mailbox`。兼容这些既有行为是移动和更新场景的前提。

## Goals / Non-Goals

- 目标是保留标准 Tauri 构建，使正式包的完整性、实际运行情况及 Windows 开机启动结果均可追溯。
- 用户资料仍在现行应用目录中管理，现有数据库与凭据可继续使用。开机启动仅操作当前用户明确授权的 Mailbox 自管入口。

## Decisions

1. 标准 `pnpm build:app` 构建并校验 ARM64 正式产物。取消日常发布时附加模型和推理库的便携打包，保留历史打包工具与验收记录。
2. 本地脱敏使用独立运行时，显式配置的服务路径优先。历史便携版仍可按内容摘要校验并恢复其内嵌运行时的缓存。
3. 将已确认节点的进程身份、终止和 TCP 监听确认为 Windows 原生调用。沿用正式 GUI 和显式 `debug-console` 开发构建。通知采用稳定 Mailbox 身份，协议回调目标应跟随当前实际路径。资料显式关闭系统通知时，普通启动跳过刷新既有回调登记。
4. Windows 设置页读取 HKCU/HKLM 可访问的启动登记与可识别的 Startup 快捷方式。以旧版已知的 `Mailbox` 值为自管入口，同名更新前核对原目标是否可确认归属。系统或第三方入口只报告，入口不存在或被停用时按实际状态呈现。

协议型 Windows 通知为 Mailbox 自管快捷方式补齐固定的 `ToastActivatorCLSID` 属性，不注册额外 COM 激活服务。移动后保持相同通知身份。旧快捷方式升级和未归属记录保护在临时文件中验证。真实投递和点击需有独立的 Windows 登录会话，以免改变日常会话的通知中心。 [Microsoft Win32 通知激活文档](https://github.com/MicrosoftDocs/windows-dev-docs/blob/2e559c1c7064af00d993650b1eb2f380a7153c94/hub/apps/design/shell/tiles-and-notifications/toast-desktop-apps.md#alternative-option---no-com--stub-clsid)

## Risks / Trade-offs

- 使用标准 Release 可减小日常文件体积。需要本地脱敏的环境须部署独立运行时。
- Windows 可能缺少 Evergreen WebView2，设备也可能缺少支持脱敏的驱动。实测记录环境和返回错误，首次启动无需下载安装脚本。
- 计划任务通过本机 Task Scheduler COM 接口只读枚举，在打开设置或启用开机启动时执行。匹配当前路径和已知历史 exe 文件名，只接受开机或登录触发器及可识别的直接执行目标。任务和至少一个相关触发器均开启时才视为生效。局部读取失败保留可读记录，提示盘点不完整并允许重查。任务保持外部归属。2026-11-22 本机只读对照中，195 个可读任务有 49 个含开机或登录触发，未发现引用已知 Mailbox exe 的直接或包装命令。 [Windows Task Scheduler 触发器](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskschedulerschema-triggers-tasktype-element)

## Migration Plan

用户可以运行新位置的 exe 并使用原本机资料。开机启动仅在用户点击更新时覆盖原自管记录。运行时缓存按内容隔离，切回旧 exe 时仍可读取原有配置和数据。稳定通知身份须在移动后单独验收。
