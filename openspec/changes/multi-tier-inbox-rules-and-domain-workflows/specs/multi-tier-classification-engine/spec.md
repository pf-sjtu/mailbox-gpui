# Multi-Tier Classification Engine

## Purpose

建立从确定性规则（L0）到 Jev 先验打分（L1）再到 LLM 深度分诊（L2）的多级邮件分类与跨账户中英文 OTP 验证码提取能力，同时严格保护用户手动归类覆盖。

## ADDED Requirements

### Requirement: Deterministic L0 Classification and OTP Extraction

系统 SHALL 在 `mailbox-core` 提供毫秒级无 IO 的 L0 确定性分类引擎，输出 `category_bucket`（`priority` | `action` | `transactional` | `newsletter` | `screener`）、可选 `sub_kind`（`otp` | `bill` | `shipping` | `security` | `calendar`）以及提取的验证码 `extracted_code`。

#### Scenario: Extract Chinese and English verification codes across accounts
- **WHEN** 任意账户收到的邮件主题或正文摘要中包含中英文一次性验证码（如“验证码：482910”、“动态码 7391”、“Your verification code is 904215”、“OTP: 618204”）
- **THEN** L0 分类器提取 `extracted_code`（排除年份、金额、长订单号等干扰数字），并将 `sub_kind` 设为 `otp`、`category_bucket` 设为 `transactional`。

### Requirement: Hard Priority Precedence Over List-Unsubscribe

系统 SHALL 保证高优先级个人与安全信号严格高于 `List-Unsubscribe` / 退订头营销判断，防止误归入 `newsletter`。

#### Scenario: OTP email containing List-Unsubscribe header is not downgraded
- **WHEN** 邮件同时携带 `List-Unsubscribe` 请求头和验证码正文
- **THEN** L0 分类器 MUST 输出 `sub_kind = otp` 与 `category_bucket = transactional`，禁止归类为 `newsletter`。

#### Scenario: Security alert, VIP sender, or same-thread reply overrides List-Unsubscribe
- **WHEN** 邮件包含 `List-Unsubscribe` 请求头，但满足安全告警（`security`）、发件人为 VIP 联系人（`is_vip = true`）或属于同线程往返回复（`in_reply_to` / 用户曾回复该线程）之一
- **THEN** L0 分类器 MUST 将 `category_bucket` 设为 `priority`（安全告警附带 `sub_kind = security`），禁止归类为 `newsletter`。

### Requirement: Multi-Tier Merge Respecting Manual Category Override

系统 SHALL 合并 L0/L1/L2 分类建议到数据库，但在存在用户手动覆盖时永不改写。

#### Scenario: Manual category override locks message against L0/L1/L2 recomputation
- **WHEN** 用户通过 `message_set_category` 锁定 `messages.category_override`（非 NULL）后，后台执行 L0 重算、Jev（L1）评分或 LLM（L2）摘要入库
- **THEN** 存储层 MUST 保持 `messages.category_bucket` 与用户覆盖一致，禁止任何自动分类源将其覆写。
