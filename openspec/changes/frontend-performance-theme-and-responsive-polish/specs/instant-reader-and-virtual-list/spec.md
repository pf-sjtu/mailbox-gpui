## ADDED Requirements

### Requirement: 同步正文缓存秒开切换与局部加载解耦

`useMessageList` 在切换选中邮件时 MUST 先同步读取 `MessageBodyCache.get(id)`，缓存命中时立即写入正文并将 `bodyLoading` 保持为 `false`，不得先置空正文或卸载 `MailHtmlFrame`；后台 `quiet` 列表刷新 MUST 使用关键字段比对，在数据无变化时复用原有数组与元素引用。

#### Scenario: 命中正文缓存切换邮件
- **WHEN** `selectedMessageId` 切换到已存在于 `MessageBodyCache` 的邮件
- **THEN** `messageBody` 在同步阶段即被填充为缓存结果且 `bodyLoading` 保持为 `false`，阅读器不闪烁加载占位

#### Scenario: 后台静默刷新无实质变化
- **WHEN** 以 `{ quiet: true }` 调用 `loadMessages` 且返回列表与当前窗口所有关键字段一致
- **THEN** `messages` 状态保持原数组引用不变，避免整列表无效重渲染

### Requirement: 虚拟列表帧合并测量与滚动锚定

`VirtualMessageRows` MUST 使用共享 `ResizeObserver` 将行高测量合并至单次 `requestAnimationFrame` 批量提交，容器 MUST 设置 `overflow-anchor: none`；当 `scrollTop > 24` 且列表头部新增邮件时 MUST 补偿 `scrollTop` 保持阅读位置稳定，当 `scrollTop <= 24` 时 SHALL 不下推滚动条以保证新邮件立即可见。

#### Scenario: 顶部插入新邮件时的滚动锚定
- **WHEN** 用户已向下滚动（`scrollTop > 24`）且列表顶部新增邮件
- **THEN** 容器 `scrollTop` 增加与新增行等值的高度，原可见首行不跳动

#### Scenario: 位于列表顶部收到新邮件
- **WHEN** 用户位于顶部（`scrollTop <= 24`）且列表顶部新增邮件
- **THEN** 不执行 `scrollTop` 下推补偿，新邮件直接出现在视口顶部

### Requirement: 虚拟列表 300px 哨兵自动分页与无障碍焦点同步

`VirtualMessageRows` MUST 在底部设置距视口 `300px` 触发的 `IntersectionObserver` 哨兵以在 `hasMore && !loadingMore` 时调用可选 `onLoadMore`，并 SHALL 暴露 `role="listbox"`、`aria-activedescendant` 与激活项滚入视口行为。

#### Scenario: 滚动接近底部自动加载更多
- **WHEN** 底部哨兵进入距滚动视口底部 `300px` 范围且 `hasMore` 为 `true`、`loadingMore` 为 `false`
- **THEN** 自动触发一次 `onLoadMore`
