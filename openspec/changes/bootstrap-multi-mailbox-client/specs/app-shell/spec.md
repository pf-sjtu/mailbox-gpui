## ADDED Requirements

### Requirement: Tauri 命令接口契约
系统 SHALL 通过 Tauri command 暴露 core 能力，UI 仅经命令访问 core，不直接接触协议/存储细节。命令命名 MUST 采用 `snake_case` 动宾规约（如 `list_folders`、`fetch_envelopes`、`fetch_message_body`、`send_message`、`set_flags`、`search_messages`、`add_account`）。每个命令 MUST 定义明确的参数结构与返回结构（serde 可序列化），错误以结构化错误类型（含 `code` + `message` + 可选 `detail`）传播至前端，禁止以裸字符串吞掉错误。【P0】

当前阶段 SHALL 提供 Tauri `app_bridge_manifest`，返回已注册 command 名称、事件名称、标准错误 DTO 形状和 core/app DTO 边界说明；app crate 继续作为唯一 Tauri 适配层，core 不依赖 Tauri。`AppCommandErrorDto` SHALL 从 core `AppError` 保留 `code`、`category`、`message` 与 `retryable`。既有命令仍有部分返回 `Result<T, String>`，后续触达时 SHALL 逐步迁移为结构化错误 DTO，不再新增裸字符串错误契约。

#### Scenario: UI 调用 core 拉取邮件列表
- **WHEN** 前端调用 `fetch_envelopes` 请求某文件夹邮件列表
- **THEN** 命令经 core 返回信封数据结构，前端不直接接触协议/存储细节

#### Scenario: 命令参数校验失败
- **WHEN** 前端传入非法参数（如不存在的 `account_id` 或 `folder_id`）
- **THEN** 命令返回结构化错误（含错误码），前端据码呈现可读提示，不导致进程崩溃

#### Scenario: 命令执行失败传播
- **WHEN** core 在执行命令时遇到协议/存储错误
- **THEN** 错误以统一结构化类型返回前端，保留可区分的错误码用于分支处理

### Requirement: Tauri 事件推送契约
系统 SHALL 通过 Tauri event 由 core 向 UI 推送状态变更，事件名 MUST 采用 `domain://action` 或稳定命名空间规约（如 `mail://new`、`sync://progress`、`sync://error`、`account://state`）。每个事件 MUST 携带结构化 payload，前端据此局部更新而非全量轮询。【P0】

当前阶段 SHALL 在 `app_bridge_manifest` 中声明事件命名空间：`mail://new`、`sync://progress`、`sync://error`、`account://state`、`outbox://flushed`、`security://risk`。真实后台 worker 尚未常驻推送时，事件 payload 结构由各能力的 DTO 与 manifest 约束，13.2/后续 worker 接线时复用这些名称。

#### Scenario: core 推送新邮件事件
- **WHEN** core 同步到新邮件
- **THEN** 通过 `mail://new` 事件携带账户/文件夹/邮件标识通知前端，列表实时更新无需轮询

#### Scenario: 同步进度事件
- **WHEN** core 正在执行长时间同步
- **THEN** 通过 `sync://progress` 周期性推送进度 payload，前端展示进度而不阻塞交互

#### Scenario: 事件监听器解绑
- **WHEN** 前端视图卸载
- **THEN** 对应事件监听器被解绑，不产生重复回调与内存泄漏

### Requirement: Core 与 UI 解耦边界
系统 SHALL 保持 Rust core 不依赖 Tauri：core crate 不引用任何 UI/Tauri 类型，命令/事件桥接层（app crate）作为唯一适配层。接口设计 MUST 为远期多端（FFI/JSON-RPC）预留，DTO 与领域类型分离，不在 UI 层耦合协议细节。【P0】

#### Scenario: core 不引用 Tauri
- **WHEN** 编译 core crate
- **THEN** core 不依赖 tauri，桥接逻辑全部位于 app crate

#### Scenario: 桥接层 DTO 转换
- **WHEN** 命令返回数据给前端
- **THEN** core 领域类型经桥接层转换为前端 DTO，core 内部模型不直接外泄到前端契约

### Requirement: 统一收件箱与账户视图
系统 SHALL 提供主界面：左侧账户/文件夹导航（含统一收件箱入口）、中部邮件列表、右侧/独立的邮件阅读窗格，支持账户与文件夹间快速切换，并保持各区域选中状态一致。【P0】

当前阶段 SHALL 提供 React 三栏主界面：左侧展示账户、文件夹、状态和统一收件箱入口，中部展示当前选择的邮件列表与基础筛选按钮，右侧工作区展示阅读、内嵌撰写、设置、临时邮箱和规则中心。界面 SHALL 在宽屏展示三栏，在中宽收窄侧栏，在窄屏退化为单栏列表。生产环境数据源为 Tauri `account_list` / `folder_list` / `message_list_unified_inbox` / `message_list_folder`，仅 Web 预览在无 Tauri 环境时使用 mock 降级。

#### Scenario: 三栏主界面浏览
- **WHEN** 用户选择某文件夹并点击一封邮件
- **THEN** 邮件列表展示该文件夹邮件，阅读窗格展示所选邮件正文与附件

#### Scenario: 统一收件箱聚合
- **WHEN** 用户点击统一收件箱入口
- **THEN** 列表聚合展示各账户收件箱邮件，每封可见所属账户标识

#### Scenario: 空文件夹与空账户
- **WHEN** 选中的文件夹无邮件或账户尚未同步
- **THEN** 列表展示空状态/加载占位，不显示残留的上一选择内容

### Requirement: HTML 邮件 WebView 安全渲染
系统 SHALL 在隔离的 WebView 上下文中渲染 HTML 邮件正文，应用严格 CSP 与沙箱：禁用脚本执行、默认禁止远程资源加载、禁止表单提交与顶层导航、链接默认外部浏览器打开。HTML MUST 在渲染前净化（移除 `<script>`、事件处理属性、危险标签）。【P0】

当前阶段 SHALL 在阅读窗格中通过 sandboxed iframe 渲染净化后的 HTML 邮件正文：`sanitizeMailHtml` 移除 `<script>`、表单、iframe/object/embed/base/meta、事件处理属性与 `srcset`，删除或弱化远程图片、远程 link、CSS `url(...)` 背景和外链 href，并生成带 CSP meta 的 `srcDoc`。iframe `sandbox=""` 不开放脚本、表单、同源或顶层导航；外链以文本形式展示真实目标，不在 iframe 内直接导航。CID/data 图片作为本地/内嵌资源保留给后续附件映射。真实 Tauri 外部浏览器打开、单封放行和发件人白名单仍在设置/浏览器策略接线中完成。

#### Scenario: HTML 邮件安全渲染
- **WHEN** 阅读一封 HTML 邮件
- **THEN** 正文在 WebView 中渲染并应用 CSP（`default-src 'none'`，按需放开 `img`），脚本被隔离不执行，远程资源默认不加载

#### Scenario: 内嵌脚本被净化
- **WHEN** 邮件 HTML 含 `<script>` 或 `onclick` 等事件属性
- **THEN** 这些内容在渲染前被净化移除，不在 WebView 内执行

#### Scenario: 阻止顶层导航与表单
- **WHEN** 邮件 HTML 含 `<form>` 提交或试图导航顶层框架
- **THEN** WebView 阻止该提交/导航，链接改由默认浏览器外部打开

#### Scenario: 内嵌 cid 资源
- **WHEN** 邮件引用 `cid:` 内嵌附件图片
- **THEN** 系统从本地附件解析渲染（属内嵌而非远程），不触发远程加载拦截

### Requirement: 响应式自适应布局
系统 SHALL 按容器宽度三档断点自适应三栏布局：`lg`（宽屏，默认阈值 ≥1200px）三栏并列；`md`（中宽，约 768–1199px）将侧栏收为图标条、保留列表与阅读两栏；`sm`（窄屏，<768px）退化为单栏，列表与阅读视图间以返回/前进导航切换。断点经 `ResizeObserver`/CSS container query 驱动以避免频繁重排，布局变化 MUST 平滑且不丢失当前选中状态。断点阈值 MAY 在设置中调整。【P1】

当前阶段 SHALL 通过 `ResizeObserver` 观测 app 容器宽度并写入 `data-layout-breakpoint=lg|md|sm`：`lg` 使用三栏，`md` 使用 84px 图标侧栏 + 列表 + 阅读两栏，`sm` 隐藏侧栏并以 `data-mobile-pane=list|reader` 在邮件列表与阅读窗格间切换。窄屏点击邮件进入阅读 pane，阅读窗格提供返回列表按钮；切换账户/文件夹或进入设置时回到列表 pane。设置中心在窄屏下仍按分类与详情上下堆叠。当前断点阈值固定在前端常量，后续 13.7/设置持久化再开放用户自定义。

#### Scenario: 宽屏三栏并列
- **WHEN** 容器宽度达到 lg 阈值
- **THEN** 侧栏、邮件列表、阅读窗格三栏并列展示

#### Scenario: 中宽收侧栏为图标条
- **WHEN** 容器宽度处于 md 区间
- **THEN** 侧栏收为图标条，列表与阅读窗格保留两栏，悬停图标条可临时展开导航

#### Scenario: 窄屏退化为单栏
- **WHEN** 容器宽度低于 sm 阈值
- **THEN** 界面退化为单栏，列表与阅读视图间通过返回/前进导航切换，当前选中邮件不丢失

#### Scenario: 断点切换不丢状态
- **WHEN** 用户在阅读某邮件时拖动窗口跨越断点
- **THEN** 当前选中邮件、滚动位置与撰写中的草稿不丢失，布局平滑过渡无明显闪烁

### Requirement: 可折叠与可转 tab/抽屉的栏目
系统 SHALL 支持栏目（侧栏/列表/阅读窗格）的折叠与展开，每个可折叠栏目 MUST 提供缩小/折叠按钮；在空间不足（md/sm 档）时，侧栏导航 SHALL 可转换为顶部 tab 或抽屉式呈现，功能不丢失。折叠/转换状态 SHALL 被持久化。【P1】

当前阶段 SHALL 提供前端布局偏好模型：侧栏、列表、阅读窗格均有折叠/展开控件；侧栏折叠为 84px 图标栏，列表或阅读折叠为 44px 可展开 rail；系统 MUST 阻止列表与阅读窗格同时折叠。窄屏导航支持顶部标签与抽屉两种模式，外观设置可切换并即时生效。折叠态和窄屏导航模式暂存 `localStorage`，损坏或版本不识别时回退默认值；后续 settings 接线完成后 SHALL 迁移到 `~/.config/mailbox/settings.json`。

#### Scenario: 折叠侧栏
- **WHEN** 用户点击侧栏的缩小/折叠按钮
- **THEN** 侧栏折叠（隐藏或收为图标条），主区域相应扩展，重启后保持折叠状态

#### Scenario: 侧栏转为顶部 tab 或抽屉
- **WHEN** 空间不足且侧栏被配置为 tab/抽屉模式
- **THEN** 原侧栏导航以顶部 tab 或抽屉形式呈现，所有账户/文件夹入口可达，功能不丢失

#### Scenario: 展开已折叠栏目
- **WHEN** 用户点击已折叠栏目的展开控件
- **THEN** 栏目恢复展开并还原其内容与之前的滚动位置

#### Scenario: 全部栏目折叠的下限保护
- **WHEN** 用户尝试折叠所有栏目
- **THEN** 系统保证至少保留一个可交互区域可见，不出现完全空白无法操作的界面

### Requirement: 布局与界面状态持久化
系统 SHALL 持久化界面状态：栏目折叠/转换状态、各栏宽度、选中账户/文件夹、主题与配色偏好、断点偏好，存储于 localStorage 或配置文件。持久化 MUST 在版本不兼容或数据损坏时安全回退到默认值。【P1】

#### Scenario: 重启恢复布局
- **WHEN** 用户调整栏宽并重启应用
- **THEN** 应用恢复上次的栏宽与折叠状态

#### Scenario: 持久化数据损坏回退
- **WHEN** 持久化的布局数据损坏或版本不识别
- **THEN** 系统回退到默认布局，不崩溃，并丢弃损坏数据

### Requirement: 主题系统（两配色 × 三模式）
系统 SHALL 通过 CSS 变量 token 提供两套配色（Anthropic 暖陶土 / Sand-Graphite 黑白灰）与三模式（浅色/深色/跟随系统）的组合切换，由 React ThemeProvider 驱动。交互态（hover/选中/按钮/聚焦环）底色与字色 MUST 经 `color-mix` + 每模式 `--shade` 自动联动，跟随系统模式 MUST 实时响应系统主题变化。【P2】

当前阶段 SHALL 在前端提供 `ThemeProvider`、主题偏好解析模块与 CSS token：根节点写入 `data-theme-palette` 和 `data-theme-mode`，外观设置可即时切换 Sand-Graphite / Anthropic 与浅色 / 深色 / 跟随系统；跟随系统通过 `prefers-color-scheme` 监听实时更新；主题偏好暂存 `localStorage`，损坏或未知版本回退默认值。后续 `settings_get/settings_set` 接线完成后 SHALL 将主题偏好迁移到 `~/.config/mailbox/settings.json`，并保留 localStorage 到配置文件的一次性迁移或安全回退。

#### Scenario: 切换配色与模式
- **WHEN** 用户切换配色方案或浅/深模式
- **THEN** 界面即时应用对应 token，交互态底色字色随之联动，无需重启

#### Scenario: 跟随系统模式
- **WHEN** 用户选择"跟随系统"且系统主题在深浅间切换
- **THEN** 应用实时切换浅/深模式

#### Scenario: 主题持久化
- **WHEN** 用户设定配色与模式后重启
- **THEN** 应用恢复所选配色与模式

### Requirement: 键盘可达性与可访问性
系统 SHALL 保证核心操作可经键盘完成：栏目间 Tab 焦点流转、列表上下键浏览与回车打开、撰写发送快捷键、Esc 关闭弹层/返回。交互元素 MUST 具备可见焦点环与适当 ARIA 角色/标签，焦点 MUST 不被陷在弹层之外。【P1】

#### Scenario: 键盘浏览邮件列表
- **WHEN** 焦点位于邮件列表且用户按上下方向键与回车
- **THEN** 选中项随方向键移动，回车在阅读窗格打开该邮件

#### Scenario: 焦点环可见
- **WHEN** 用户经 Tab 在交互元素间移动
- **THEN** 当前聚焦元素显示清晰焦点环，符合当前主题对比度

#### Scenario: 弹层焦点陷阱
- **WHEN** 打开模态弹层（如确认对话框）
- **THEN** Tab 焦点循环限制在弹层内，Esc 关闭弹层并将焦点归还触发元素

### Requirement: 设置中心
系统 SHALL 提供集中设置界面，覆盖账户管理、同步周期、通知、签名、安全（加密/口令）、外观（配色/模式）、AI 与外接 LLM 等配置项。设置变更 MUST 持久化并即时或在保存后生效。【P1】

当前阶段 SHALL 提供 React 设置中心工作区：在主界面中可打开设置视图，分类覆盖账户、同步、通知、签名、安全、外观与 AI；右侧详情提供对应的 select、checkbox、number、text、textarea 等基础控件，窄屏可通过列表头部设置按钮进入并向下滚动查看详情。AI 面板已接 `llm_config_*` 并写 `settings.json`/keyring，外观和布局偏好即时生效并暂存；未接线设置项不得伪持久化，真实 `settings_get/settings_set`、keyring 写入和账户修改由后续任务逐项接入。

#### Scenario: 修改同步周期
- **WHEN** 用户在设置中调整轮询/同步周期并保存
- **THEN** 同步调度按新配置生效

#### Scenario: 非法配置拒绝保存
- **WHEN** 用户输入非法配置（如同步周期为负值）
- **THEN** 系统校验失败并提示，不保存非法值

### Requirement: 外观与多语言
系统 SHALL 界面文案默认简体中文并预留多语言（i18n）框架，文案集中管理可切换，不在组件内硬编码可翻译文本。【P2】

当前阶段 SHALL 提供前端 i18n 框架：`src/i18n.ts` 集中管理简体中文与英文框架文案，`I18nProvider` 读取 `localStorage` locale、设置 `document.documentElement.lang`，并提供 `t(key)` 翻译函数；外观设置可切换语言并即时生效。缺失翻译 MUST 回退默认中文。当前已接入导航、设置分类、主要按钮和外观设置文案；邮件示例数据、部分长描述和业务内容仍作为 fixture/业务文本保留，后续真实数据绑定或文案清理时 SHALL 继续迁移到字典。

#### Scenario: 默认简体中文
- **WHEN** 首次启动应用
- **THEN** 界面文案以简体中文呈现

#### Scenario: 缺失翻译回退
- **WHEN** 某语言缺少特定文案键
- **THEN** 系统回退到默认语言文案，不显示空白或键名
