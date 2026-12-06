# Mailbox Round 2 独立评审

**82/100 · P0 0 条 · P1 5 条 · P2 9 条。未满足停止条件。** 浅深标题区、窄屏写邮件、草稿发送态和远图授权文案的修复已经可见。仍需处理常规纯文本引用、键盘行操作、英文分类、最小窗正文空间和图标按钮规格。

逐张查看第 2 轮 33 个场景、已有的 480×420 发件账户补拍及总览。复算 33 张清单图的 SHA-256，并用相同 SHA-256 的采集二进制补拍 6 个 480×420 场景。补拍使用 `--skip-build`，前后真实资料目录的清单元数据相同。坐标以对应 PNG 左上角为原点，数值为近似像素。截图验证可见状态，源码佐证注明适用范围。Windows 拖动、贴靠、缩放、UIA、跟随系统的主题切换与 Anthropic 配色缺独立实测。 第 2 轮采集清单（本地验收产物，未随仓库发布） · 480 补拍清单（本地验收产物，未随仓库发布）

## 七维评分

| 维度 | 得分 | 扣分依据 |
| --- | ---: | --- |
| 几何完整与自适应 | 17/20 | 七档主路径均可打开，设置和更多菜单可收纳。最小窗阅读首屏偏短，撰写正文仅约 86px 高，身份和附件依赖滚动。 |
| 层级与焦点 | 13/15 | 主次色面比上一轮清楚。列表焦点路径依赖快捷键知识，宽屏撰写同时强调写邮件和发送。 |
| 图标与控件一致性 | 12/15 | 星、皇冠、引用和安全授权语义有改善。行内与阅读栏图标按钮规格分叉，面板状态和 VIP 动作仍费辨认。 |
| 信息密度与扫读 | 11/15 | 安全拦截与摘要层级顺序有所改善。矮窗阅读、常规纯文本引用及长块查找仍影响扫读。 |
| 主题与对比度 | 14/15 | 浅深顶区统一，暗色分段边线清楚。默认深色写邮件按钮的主次色面差异偏弱。 |
| 对齐与节奏 | 8/10 | 账户操作列稳定，设置页头统一。1920 阅读器工具边界与内容轴仍差半级间距，规则动作行偏重。 |
| 文案与 i18n | 7/10 | 英文收件箱的可见中文是夹具内容。英文分类六项都需要猜缩写，窄设置下完整账户地址缺直接入口。 |
| **合计** | **82/100** | |

## Round 1 权威清单复核

| 项 | 裁定 | 证据 |
| --- | --- | --- |
| L1 原生标题栏、DWM 明暗与颜色联动 | 达成 | `light-titlebar` 顶部 y0–65 与应用工具栏同为 `#f0ece6`，`inbox-dark` 同为 `#000000`。同一窗口深转浅由采集逻辑触发。Shell 创建及应用主题变更调用 Win32 桥设置明暗、背景和前景。 [桥接](../../../../../../crates/gpui-app/src/views/shell_chrome.rs#L164) · [DWM 属性](../../../../../../crates/windows-events/src/titlebar.rs#L13) |
| C1 P1-02 窄列表写邮件与导航区分 | 达成 | `narrow` x678–759、y33–61 可见主色写邮件。左上打开文件夹为左侧面板图标，`narrow-compose-account`、`min-reader` 切换为左箭头。源码给出独立 tooltip 和名称。480 列表补拍也可见写邮件。 [窄屏导航](../../../../../../crates/gpui-app/src/views/shell_chrome.rs#L27) |
| C1 P1-03 星标、提示与 VIP 图标 | 达成 | `inbox-light` x1055、y84 是空心星，`reader-plain` 同位置为警示色实心星；`starred-hover` x675、y269 同为实心。常驻皇冠与 VIP 徽标可见。星标 tooltip 与非常窄阅读菜单的状态由源码确认。 [行操作](../../../../../../crates/gpui-app/src/views/message_row.rs#L259) · [阅读器工具](../../../../../../crates/gpui-app/src/views/reader_toolbar.rs#L88) |
| C1 P1-04 面板开关一致与当前状态 | 达成 | `inbox-light` x1350–1438、y33–61 三枚按钮有选中底色。同一 `pane_button` 用于顶栏和折叠轨，命名随状态变化并暴露展开态。保留三枚独立入口，辨认成本见 P2-03。 [面板按钮](../../../../../../crates/gpui-app/src/views/shell_layout.rs#L193) |
| C1 P1-05 历史引用的图标和键盘展开 | 部分 | `reader-plain` x778–891、y515–545 有 Chevron 按钮；`reader-quote-keyboard` 同位置有焦点环、向下 Chevron 和展开正文。夹具通过焦点顺序加 Enter 执行。常规纯文本正文无法据此验收，见 P1-01。 [采集键盘路径](../../../../../../crates/gpui-app/src/harness/window.rs#L54) · [引用按钮](../../../../../../crates/gpui-app/src/html_view/render.rs#L281) |
| C1 P1-06 分段选中态 | 达成 | `inbox-dark` x340–438、y106–132 有亮边线、加粗字和选中底；`inbox-light` 同区为浅色浮面。默认深色边线对选中底约 5.55:1，文字约 10.16:1。 [分段样式](../../../../../../crates/gpui-app/src/views/ui.rs#L190) |
| C1 P1-07 远图授权作用域 | 达成 | `reader-remote-blocked` x1155–1417、y204–228 两项分别写明本邮件和本次会话。 `min-reader` x403–457、y187–217 分别是图片与盾牌，源码共用完整 tooltip 和无障碍名称，窄授权 hover 与 UIA 未实拍。 [授权控件](../../../../../../crates/gpui-app/src/views/remote_view.rs#L67) |
| C1 P1-08 空草稿发送禁用和说明 | 达成 | `compose-empty` x829、y146 有收件人提示，x757–832、y863–892 发送及下拉均禁用，保存草稿正常。480 账户浮层图上也可见字段提示。 [字段说明](../../../../../../crates/gpui-app/src/views/compose_widgets.rs#L43) · [发送组](../../../../../../crates/gpui-app/src/views/compose_footer.rs#L116) |
| C1 P1-09 规则摘要与文件夹名 | 达成 | `workspace-rules` x67–320、y277–625 展示「主题 包含」「移至 归档」「加星标」「添加标签 Project」。英文规则截图缺失，源码用双语目录和 `folder_presentation`。 [动作摘要](../../../../../../crates/gpui-app/src/views/workspaces/rules/render/summary.rs#L25) |
| C1 P1-10 矮窗安全带和正文 | 部分 | `min-reader` x60–463、y187–217 安全带完整，正文从约 y235 起；AI 摘要进入正文滚动尾部，解决原先被夹在两块滚动区的问题。正文可用面积仍低于 §4 的 60%，高元数据压力未覆盖。见 P1-04。 [矮窗阅读布局](../../../../../../crates/gpui-app/src/views/reader_widgets.rs#L186) |
| L2 图标在前、文字在后 | 达成 | `inbox-light` 的写邮件、回复组，`settings-accounts` 的添加账户和 `compose` 的添加附件均正确。 |
| L3 与 C1 P2-6 行状态分离和双「全部」 | 部分 | `inbox-light` 第一行有左竖条，Riley 的重要度用尾部点；`list-hover` 第二行仅染浅底并显示复选框，没遮主题。中文「所有分类」完整，`en-US` 一整行缩写，键盘无焦点显露路径，见 P1-02、P1-03。 |
| L4 发件账户前景和写邮件主色 | 达成 | `compose` 左侧写邮件保持主色，既有草稿固定账户为普通前景文本。 `compose-account`、`narrow-compose-account` 和既有 480 补拍的发件账户是正常前景，菜单五项完整。 |
| C1 P2-7 账户操作列与提示 | 达成 | `settings-accounts` x1008–1190，首尾上下移空位固定，停用为 PowerOff，重验为旋转图标。源码在操作提示里附完整邮箱。 [账户操作](../../../../../../crates/gpui-app/src/views/settings/accounts/rows.rs#L61) |
| C1 P2-8 与 L5 设置页头 | 达成 | `settings-accounts`、`settings-appearance` 页标题约 y140 起，卡片约 y178 起。 `resp-1920-settings` 添加账户右缘与卡片同在 x1358，外观页分段随内容收缩。 |
| C1 P2-5 远图就地占位 | 达成 | `reader-remote-blocked` x764–1423、y353–451，有 alt 的显示图标和「Collection desk map」，无 alt 的只显示小框，正文无重复域名横幅。 [图片占位](../../../../../../crates/gpui-app/src/html_view/render.rs#L419) |
| C1 P2-9 撰写伸展、抄密送、附件和发送下拉 | 达成 | `compose` 主编辑区 y382–801；`min-compose` 空密送折起，预填抄送仍见，编辑区 y259–345。宽窗附件回形针和发送下拉可见；撤销式与定时选项由源码确认。矮窗可用性见 P2-01。 [发送下拉](../../../../../../crates/gpui-app/src/views/compose_footer.rs#L124) |
| C1 P2-2 1920 阅读同轴 | 部分 | `resp-1920` 邮件头和正文从 x953 起，工具左侧从 x944 起，三段同一居中列但可见起点仍差约 9px。见 P2-05。 |
| C1 P2-1 中宽栏宽和名称 tooltip | 达成 | `resp-1024` 分隔约 x267、604，`resp-reader-narrow` 约 x285、652。阅读区由约 420 增至 448。侧栏截断地址有完整名称 tooltip 的源码证据。 [连续栏宽](../../../../../../crates/gpui-app/src/views/shell_layout.rs#L160) · [账户名称提示](../../../../../../crates/gpui-app/src/views/sidebar.rs#L223) |
| C1 P2-3 快捷回复入口或提示 | 达成 | 回复组源码在宽窄两种形式都加 R、A、F，功能来自工作区快捷键；截图中悬停提示的对象是查找，回复提示未单独实拍。 [回复提示](../../../../../../crates/gpui-app/src/views/reader_toolbar.rs#L139) |
| C1 P2-10 规则操作视觉一致 | 达成 | `workspace-rules` x170–276 顺序及删除采用方向图标和红色删除；首末禁用态正确。仍有动作密度问题，见 P2-06。 |
| C1 P2-4 查找计数、上下处和关闭 | 部分 | `reader-find`、`reader-find-next` x1318–1412、y111–133 计数从 1/7 到 2/7、高亮移动、唯一关闭 X。定位只到正文块，输入内无 Enter/Shift+Enter 跳转，见 P2-02。 |
| C1 P2-11 空态去重 | 达成 | `inbox-compact` 和 `list-hover` 只保留选择邮件主句；`workspace-rules-empty` 只保留该账户无规则及一个 CTA；`workspace-ai` 保留生成摘要的用途说明和 CTA。 |
| Harness 用状态或控件定位 | 部分 | 正文、草稿和查找由状态驱动；更多、账户和查找工具从组件 canvas 取中心点。两种悬停仍按列表布局与行号推算位置；`starred-hover` 先按邮件 ID 求行号。见 P2-09。 [场景驱动](../../../../../../crates/gpui-app/src/harness/window.rs#L225) · [行位置计算](../../../../../../crates/gpui-app/src/harness/window.rs#L329) |
| Harness 新增 6 个场景 | 达成 | `min-reader`、`min-compose`、`narrow-compose-account`、`compose-empty`、`starred-hover`、`light-titlebar` 图像齐全。 `list-hover` 与 `starred-hover` 哈希相同，因为当前两场景都悬停夹具第二封星标邮件。浅色图含系统标题栏。 |

## Findings

### P0 · 0 条

已查截图未见固定工具栏或非滚动按钮被截断、相互覆盖或溢出。 `min-compose` 的第三行、窄规则列表下一卡片，以及 1100/1280 列表最末可见行，均在滚动视口底缘，源码有对应的滚动容器。未用截图推断滚动到末尾的实测结果。

### P1 · 5 条

1. **常规纯文本邮件绕过已验收的引用折叠。** `reader-plain`、`reader-quote-keyboard`，x764–1130、y487–635。夹具中纯文本 `>` 引用能正常折叠并用 Enter 展开。常规服务调用 `body_html(0)`，会把纯文本合成含 `<br/>` 的 HTML；只有离线 harness 将其清为 `None`。阅读器优先调用 HTML 解析，而 HTML 引用识别依赖结构或标记，因此原有纯文本引用无法获得相同控件。期望保留原始 MIME 类型或显式记录是否为合成 HTML，并用常规服务路径验收同一邮件的收起、展开及键盘操作。 [正文 DTO](../../../../../../crates/service/src/sync_commands/parse.rs#L57) · [阅读器选路](../../../../../../crates/gpui-app/src/views/reader.rs#L107) · [HTML 引用识别](../../../../../../crates/gpui-app/src/html_view/parser.rs#L169)
2. **1440 英文分类没有一个标签完整可读。** `en-US`，x338–734、y138–165。六项渲染为 `All catego...`、`Prior...`、`To...`、`Alerts...`、`Subscripti...`、`Scree...`，其中 To-Do 也被省略，分类依赖逐项鼠标悬停识别。中文邮件主题、发件人和账户名来自夹具。期望短标签在默认英文列表宽度完整，宽度不足时优先保留当前分类和有明示名称的溢出入口，键盘也能得知选项全名。根因是单行六项同步压缩，且完整文字只在名称和 tooltip。 [分类布局](../../../../../../crates/gpui-app/src/views/message_list.rs#L163) · [标签截断与提示](../../../../../../crates/gpui-app/src/views/ui.rs#L217)
3. **邮件行的独立批选与快操作依赖鼠标悬停。** `inbox-compact`、`list-hover`、`narrow`，以 1440 的 x339–352、x639–736、y258–299 为例。空批选时复选框隐藏，快操作始终只随鼠标出现；邮件本体只绑定点击，隐藏节点不进入 GPUI 当帧的 Tab 注册。J/K 或方向键可打开邮件，X 可对当前阅读对象批选，但无法用这条路径在打开前选中一行，窄屏还会先切去阅读面板。期望有可聚焦的行锚点，行焦点显露复选框与操作组，可在列表中用 Space 或可发现的按键批选，并验收 Tab、Shift+Tab 和焦点回归。 [行控件可见条件](../../../../../../crates/gpui-app/src/views/message_row.rs#L90) · [行打开与鼠标组](../../../../../../crates/gpui-app/src/views/message_row.rs#L238) · [键盘选中路径](../../../../../../crates/gpui-app/src/views/command_palette.rs#L80)
4. **480×420 阅读正文低于首屏 60% 门槛，开启查找时更紧。** `min-reader`，阅读面板 y63–420，正文视口约从 y219 开始，占约 56%；首字到 y235 才出现。 `reader-find` 的 480 补拍中，查找 y100–134，加两行主题和发件行后正文首字约 y260。当前标题、日期、收件人、头像和安全栏仍分层固定占高，元数据可到自身 48% 滚动上限。期望矮窗精简头像及收件人/日期行，把安全带、正文和查找状态放在同一清晰阅读流程，保持可读授权范围；再用长主题、安全提示和无查找/有查找分别复测。 [阅读器元数据](../../../../../../crates/gpui-app/src/views/reader_widgets.rs#L77) · [正文与查找层级](../../../../../../crates/gpui-app/src/views/reader_widgets.rs#L199)
5. **同一组高频图标操作有两种有效区域规格。** `list-hover` x639–736、y257–280 与 `reader-plain` x984–1098、y71–98，标读、星标、归档、删除的矢量语义一致，列表用 24px 目标，阅读栏用 28px，列表四枚连排且无组内间距。按 §4 同类控件规格不一致判 P1。期望同一操作保持一致有效目标，靠列表预留区或收纳作适配；实测相邻命中、焦点边框完整性和标题不被遮挡。 [列表 24px 覆盖](../../../../../../crates/gpui-app/src/views/message_row.rs#L313) · [通用 28px 规格](../../../../../../crates/gpui-app/src/views/ui.rs#L123) · [阅读工具入口](../../../../../../crates/gpui-app/src/views/reader_toolbar.rs#L181)

### P2 · 9 条

1. **最小窗撰写界面正文仍偏短。** `min-compose` x53–470、y259–345，夹具第三行「谢谢！」处在编辑器滚动边缘，视口下方先显示发件账户，身份和附件要下滚，发送栏固定在 y380–419。 `compose-account-480` 的菜单向上覆盖输入区属于浮层行为，五项完整。期望在短窗口把抄密送和格式控件收成更低的可展开组，并让带附件的草稿在发送前能扫到附件状态。 [撰写布局](../../../../../../crates/gpui-app/src/views/compose_widgets.rs#L22)
2. **正文查找缺输入内跳转与长块行级定位。** `reader-find`、`reader-find-next`，查找栏 x761–1425、y105–139。上下按钮可用，但输入的 Enter/Shift+Enter 未接步进；滚动只到正文块，超长正文块下方的匹配可能不进入视口，收起的引用也未参与匹配。期望和桌面查找习惯一致，跳到当前高亮所在行，并显示有几处命中在折叠引用中。 [查找栏](../../../../../../crates/gpui-app/src/views/reader_widgets.rs#L236) · [块级定位](../../../../../../crates/gpui-app/src/html_view/render.rs#L74)
3. **布局开关靠辨认三枚近似小图，窄窗命令标签也只露前半。** `inbox-light` x1350–1438、y33–61；`narrow` 的 480 补拍与英文 480 补拍 x165–327、y32–60。顶条 PanelLeft、Columns2、PanelRight 在 15px 尺寸下差异细，窄窗「搜索或运行…」及 `Search or ru...` 主要靠 Ctrl+K 识别。期望保持直达能力并改善图形分辨率，或提供一个有名称的布局控件；极窄命令入口使用明确短标签或完整提示。 [顶栏工具](../../../../../../crates/gpui-app/src/views/shell_chrome.rs#L47) · [面板语义](../../../../../../crates/gpui-app/src/views/shell_layout.rs#L202)
4. **480 设置的账户地址缺直接展开路径。** 480 补拍 `settings-accounts`，x125–256、y279–383。已显示 `studio@papertrail.inva...` 和 `design@mountain.inv...`，完整邮箱可以通过操作按钮的 tooltip 间接获得，身份文本自身只有截断。期望地址支持悬停和键盘可发现的完整名称，或把低频操作收进菜单以给身份信息腾宽。 [账户身份行](../../../../../../crates/gpui-app/src/views/settings/accounts/rows.rs#L141)
5. **1920 阅读工具和文本仍差 9px，工具组距离偏大。** `resp-1920`，工具从 x944 起；主题、头像与正文从 x953 起；右端查找约 x1724，日期右缘约 x1806。期望共用内容内边距与右边界，组间用可见间距表达归属。源码工具栏左右 8px，邮件头 16px，正文列另外有 760px 上限。 [工具栏](../../../../../../crates/gpui-app/src/views/reader_toolbar.rs#L319) · [邮件头](../../../../../../crates/gpui-app/src/views/reader_widgets.rs#L77) · [正文列](../../../../../../crates/gpui-app/src/html_view/render.rs#L122)
6. **规则的列表态层级偏平。** `workspace-rules` x67–277、y333–664，每卡都有五枚同层按钮，卡片在 1440 拉到 x1426；480 补拍账户选项把 Dispatch 独占第二行，规则首张卡约 y252 才出现。期望保留编辑和最常用切换，降低连续重复操作的视觉重量，窄窗用有标签的账户选择器或更紧凑的账户栏。 [规则页布局](../../../../../../crates/gpui-app/src/views/workspaces/rules/render.rs#L86) · [卡片操作](../../../../../../crates/gpui-app/src/views/workspaces/rules/render.rs#L253)
7. **默认深色写邮件的色面层级偏弱。** `inbox-dark` x53–316、y73–107。主 CTA 使用 `#3a3a3a`，对侧栏 `#0d0d0d` 约 1.71:1，文字约 10.16:1；在同一侧栏与选中底的屏幕观感接近。期望将主 CTA 与选中导航分开表达，并复测固定深色、浅色和副配色。 [主按钮配方](../../../../../../crates/gpui-app/src/views/ui.rs#L34) · [色板](../../../../../../crates/gpui-app/src/theme/palettes.rs#L28)
8. **徽标和动作还有两处语义噪声。** `inbox-light` x690–734、y282–302 皇冠与 VIP 文字并排，`reader-more` x979–1083、y228–250 只写「切换 VIP」，没表达本次操作方向；同一行悬停时星标动作和常驻星同时显示。期望 VIP 根据当前对象明确写设置或取消，并用稳定布局减少同一行重复状态符号。 [行徽标](../../../../../../crates/gpui-app/src/views/message_row.rs#L29) · [VIP 菜单](../../../../../../crates/gpui-app/src/views/reader_toolbar.rs#L252)
9. **列表悬停证据仍有盲区。** `list-hover` 和 `starred-hover` 同为 x331–744、y249–331 的星标行，像素和哈希相同。源码虽按星标夹具 ID 找行，鼠标位置仍用布局公式推算。期望分开采已星标与未星标（各含一种窄窗口），把悬停目标也绑到实际行边界，并留下一张能看清状态化 tooltip 的图。 [悬停场景](../../../../../../crates/gpui-app/src/harness/window.rs#L225) · [行位置计算](../../../../../../crates/gpui-app/src/harness/window.rs#L329)

## 最该优先做的 5 件事

1. 在常规正文服务路径保留真实纯文本类型，用同一封 `>` 引用邮件验收折叠和键盘展开。
2. 让邮件行能在打开邮件前获得焦点、批选和显露操作，统一行内与阅读栏的高频图标点击目标。
3. 调整英文分类的默认显示与溢出收纳，重点复测 1024 和 1440 列表实际可用宽度。
4. 压缩 480 阅读器元数据，保留完整安全带与更多正文，用长标题加查找场景证明正文首屏达到门槛。
5. 复测 480 撰写、查找精确定位、双向星标提示和 Windows 原生窗口键盘/UIA，补齐本轮缺少的交互证据。

**停止裁定：继续迭代。** 82 分低于 90，且 5 条 P1 未清。与上一轮独立评审 77 分相比提高 5 分，也没有触发连续两轮增幅不足 2 分的收敛条件。
