## Purpose

打通分级分类 Tab、列表一键复制验证码、VIP 标识与存为联系人、非阻塞 AI 总结抽屉、侧栏智能文件夹（`saved_search_*`）、规则中心多结构防崩与动作扩展，以及通知粒度/免打扰 UI 闭环。

## ADDED Requirements

### Requirement: 分级分类 Tab 与一键复制验证码 / VIP 标识

`MessageList.header.tsx` MUST 在收件箱视图提供分类 Tab（`全部`、`重要`、`待办`、`通知与验证码`、`订阅`、`待审`），`src/api/message.ts` MUST 支持向 `message_list_unified_inbox` 与 `message_list_folder` 透传可选 `category` 参数并在客户端基于 `category_bucket` / `sub_kind` / `extracted_code` / `is_vip` 做兜底匹配；`MessageRow` 当 `extracted_code` 非空时 MUST 渲染不触发行选中的 `[复制验证码 XXX]` 一键复制按钮，当 `is_vip` 为真时展示 VIP 金星标记。

#### Scenario: 列表直接复制验证码与按分类 Tab 筛选
- **WHEN** 邮件列表存在 `extracted_code: "482910"` 且 `is_vip: true` 的邮件，用户点击 `[复制验证码 482910]` 或切换「通知与验证码」Tab
- **THEN** 剪贴板写入 `482910` 并弹出成功提示而不改变当前选中邮件，切换 Tab 后列表筛选对应分类邮件

### Requirement: 阅读器存为联系人/VIP 与非阻塞 AI 总结抽屉

`MessageReader.tsx` 头部 MUST 提供「存为联系人」与「设为 VIP」操作（调用 `contactAddSenderFromMessage` / `contactUpsert`），并提供可切换的「AI 总结抽屉」使 AI 摘要在右侧/抽屉面板展示（联动 `MessageReader.aiPanel.tsx` / `AiSummaryPane.tsx`）而不阻塞或遮挡邮件正文滚动阅读。

#### Scenario: 切换 AI 总结抽屉与存为 VIP
- **WHEN** 用户在阅读器点击「AI 总结抽屉」按钮或「设为 VIP」按钮
- **THEN** AI 摘要在独立可折叠抽屉区显示且正文区域持续可读，点击「设为 VIP」调用联系人接口将该发件人标记为 VIP

### Requirement: 侧栏智能文件夹（Saved Searches）

`Sidebar.tsx` MUST 接入 `src/api/savedSearch.ts`（`saved_search_list` / `saved_search_upsert` / `saved_search_delete`）展示「智能文件夹」分区，预置常用智能视图（如未读、星标、含附件、已延后），支持点击筛选、创建自定义查询智能文件夹及删除用户自定义智能文件夹；所有文件夹展示名称 MUST 经 `folderPresentation` 渲染，禁直接暴露 `path` 或 UUID。

#### Scenario: 展示并点击智能文件夹筛选邮件
- **WHEN** 侧栏加载完成并展示「智能文件夹」列表，用户点击其中一项或新建自定义智能文件夹
- **THEN** 系统保存或触发对应搜索条件筛选邮件列表，且所有文件夹标签均经 `folderPresentation` 规范展示

### Requirement: 规则多形态防崩与通知粒度/免打扰接线

`rules.helpers.ts`、`rules.controller.ts` 与 `rules.tsx` MUST 提供 `normalizeRuleConditions` 以兼容条件数组与 `{ all: [...] }` / `{ any: [...] }` 对象形态防止渲染崩溃，支持多条件增删与分类/标签/移动/转发动作；`src/api/notifications.ts` 与 `src/settings/notifications.tsx` MUST 接入 `notification_preference_list` / `upsert` / `clear`（账户默认与文件夹覆盖：`off`/`banner`/`count_only` + 提示音）以及 `do_not_disturb_get` / `upsert`（含跨午夜时段与 VIP 穿透开关）。

#### Scenario: 规则条件为 `{ all: [...] }` 对象时不崩溃且可切换通知粒度
- **WHEN** 后端或 Mock 返回 `conditions: { all: [{ field: "subject", op: "contains", value: "验证码" }] }`，且用户在设置→通知修改某账户/文件夹的通知模式为 `count_only`
- **THEN** 规则列表正常渲染条件摘要而不抛出运行时异常，通知偏好调用 `notification_preference_upsert` 完成持久化
