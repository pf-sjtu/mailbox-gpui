//! L0 毫秒级确定性邮件分类引擎。

use super::otp::extract_otp_code;
use super::types::{CategoryBucket, CategorySource, ClassificationResult, ClassifyInput, SubKind};

const SECURITY_KEYWORDS: &[&str] = &[
    "异地登录",
    "异常登录",
    "安全告警",
    "安全提醒",
    "新设备登录",
    "密码已更改",
    "密码已重置",
    "重置密码",
    "两步验证",
    "风险提示",
    "security alert",
    "unusual sign-in",
    "suspicious login",
    "new sign-in",
    "password changed",
    "password reset",
    "two-factor",
    "account locked",
    "unauthorized access",
    "login attempt",
];

const CALENDAR_KEYWORDS: &[&str] = &[
    "会议邀请",
    "日程邀请",
    "邀请：",
    "invitation:",
    "updated invitation:",
    "canceled event:",
    "calendar invite",
    "meeting request",
    ".ics",
];

const ACTION_KEYWORDS: &[&str] = &[
    "请审批",
    "待审批",
    "待办",
    "请确认",
    "请尽快处理",
    "请签字",
    "截止日期",
    "action required",
    "approval required",
    "please review",
    "signature required",
    "deadline",
    "due by",
];

const BILL_KEYWORDS: &[&str] = &[
    "电子发票",
    "发票",
    "账单",
    "对账单",
    "扣款",
    "付款成功",
    "支付成功",
    "收据",
    "还款",
    "invoice",
    "receipt",
    "billing statement",
    "payment due",
    "payment received",
    "statement ready",
];

const SHIPPING_KEYWORDS: &[&str] = &[
    "已发货",
    "物流通知",
    "快递",
    "运单",
    "正在派送",
    "已签收",
    "包裹",
    "shipped",
    "tracking number",
    "out for delivery",
    "package delivered",
    "shipment",
];

const TRANSACTIONAL_KEYWORDS: &[&str] = &[
    "订单确认",
    "订单通知",
    "预订成功",
    "机票",
    "行程单",
    "order confirmation",
    "booking confirmation",
    "itinerary",
];

const NEWSLETTER_KEYWORDS: &[&str] = &[
    "unsubscribe",
    "退订",
    "取消订阅",
    "weekly digest",
    "newsletter",
    "限时优惠",
    "促销",
    "优惠券",
];

/// 运行确定性 L0 分类引擎。
///
/// 硬优先级顺序（高于 `List-Unsubscribe`）：
/// 1. OTP / 验证码 (`transactional` + `otp`)
/// 2. Security / 安全告警 (`priority` + `security`)
/// 3. VIP 联系人 (`priority`)
/// 4. 同线程往返回复 (`priority`)
/// 5. 常规特征：日历/待办 -> 账单/物流/订单 -> 退订头/订阅 -> 陌生发件人筛选/直邮
#[must_use]
pub fn classify_message_l0(input: &ClassifyInput<'_>) -> ClassificationResult {
    let body_text = match input.body_preview {
        Some(body) if !body.trim().is_empty() => format!("{}\n{}", input.snippet, body),
        _ => input.snippet.to_owned(),
    };
    let lower_subject = input.subject.to_ascii_lowercase();
    let lower_body = body_text.to_ascii_lowercase();
    let lower_from = input.from_address.to_ascii_lowercase();

    if let Some(res) =
        classify_hard_priority(input, &body_text, &lower_subject, &lower_body, &lower_from)
    {
        return res;
    }
    classify_soft_rules(input, &lower_subject, &lower_body)
}

fn l0_result(
    category_bucket: CategoryBucket,
    sub_kind: Option<SubKind>,
    extracted_code: Option<String>,
    hard_priority: bool,
    reason: &str,
) -> ClassificationResult {
    ClassificationResult {
        category_bucket,
        sub_kind,
        extracted_code,
        source: CategorySource::L0,
        hard_priority,
        reason: reason.to_owned(),
    }
}

fn classify_hard_priority(
    input: &ClassifyInput<'_>,
    body_text: &str,
    lower_subject: &str,
    lower_body: &str,
    lower_from: &str,
) -> Option<ClassificationResult> {
    // 1. 验证码硬优先：即使带有 List-Unsubscribe 也不降级为 newsletter。
    if let Some(code) = extract_otp_code(input.subject, body_text) {
        return Some(l0_result(
            CategoryBucket::Transactional,
            Some(SubKind::Otp),
            Some(code),
            true,
            "otp_code",
        ));
    }
    // 2. 安全告警硬优先。
    let security_sender = lower_from.contains("security")
        && contains_any(
            lower_subject,
            lower_body,
            &["alert", "登录", "密码", "verify"],
        );
    if contains_any(lower_subject, lower_body, SECURITY_KEYWORDS) || security_sender {
        return Some(l0_result(
            CategoryBucket::Priority,
            Some(SubKind::Security),
            None,
            true,
            "security_alert",
        ));
    }
    // 3. VIP 联系人硬优先。
    if input.is_vip {
        let sub = (input.has_calendar_invite
            || contains_any(lower_subject, lower_body, CALENDAR_KEYWORDS))
        .then_some(SubKind::Calendar);
        return Some(l0_result(
            CategoryBucket::Priority,
            sub,
            None,
            true,
            "vip_sender",
        ));
    }
    // 4. 同线程往返回复硬优先（用户曾回复该线程或显式携带 In-Reply-To）。
    if input.has_user_replied_in_thread || input.in_reply_to.is_some() {
        return Some(l0_result(
            CategoryBucket::Priority,
            None,
            None,
            true,
            "same_thread_reply",
        ));
    }
    None
}

fn classify_soft_rules(
    input: &ClassifyInput<'_>,
    lower_subject: &str,
    lower_body: &str,
) -> ClassificationResult {
    let has_unsubscribe = has_header(input.headers, "list-unsubscribe");
    let has_bulk = has_bulk_headers(input.headers);

    if input.has_calendar_invite || contains_any(lower_subject, lower_body, CALENDAR_KEYWORDS) {
        return l0_result(
            CategoryBucket::Action,
            Some(SubKind::Calendar),
            None,
            false,
            "calendar_invite",
        );
    }
    if contains_any(lower_subject, lower_body, BILL_KEYWORDS) {
        return l0_result(
            CategoryBucket::Transactional,
            Some(SubKind::Bill),
            None,
            false,
            "bill_statement",
        );
    }
    if contains_any(lower_subject, lower_body, SHIPPING_KEYWORDS) {
        return l0_result(
            CategoryBucket::Transactional,
            Some(SubKind::Shipping),
            None,
            false,
            "shipping_update",
        );
    }
    if contains_any(lower_subject, lower_body, TRANSACTIONAL_KEYWORDS) {
        return l0_result(
            CategoryBucket::Transactional,
            None,
            None,
            false,
            "transactional_receipt",
        );
    }
    if !has_unsubscribe && !has_bulk && contains_any(lower_subject, lower_body, ACTION_KEYWORDS) {
        return l0_result(CategoryBucket::Action, None, None, false, "action_required");
    }
    if has_unsubscribe || has_bulk || contains_any(lower_subject, lower_body, NEWSLETTER_KEYWORDS) {
        let reason = if has_unsubscribe {
            "list_unsubscribe"
        } else {
            "newsletter_bulk"
        };
        return l0_result(CategoryBucket::Newsletter, None, None, false, reason);
    }
    if !input.is_known_contact {
        return l0_result(
            CategoryBucket::Screener,
            None,
            None,
            false,
            "unknown_sender_screener",
        );
    }
    l0_result(
        CategoryBucket::Priority,
        None,
        None,
        false,
        "known_contact_direct",
    )
}

fn contains_any(subject_lower: &str, body_lower: &str, keywords: &[&str]) -> bool {
    keywords
        .iter()
        .any(|kw| subject_lower.contains(kw) || body_lower.contains(kw))
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case(name) && !v.trim().is_empty())
}

fn has_bulk_headers(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(k, v)| {
        if k.eq_ignore_ascii_case("list-id") && !v.trim().is_empty() {
            return true;
        }
        if k.eq_ignore_ascii_case("precedence") {
            let lower = v.trim().to_ascii_lowercase();
            return matches!(lower.as_str(), "bulk" | "list" | "junk");
        }
        if k.eq_ignore_ascii_case("auto-submitted") {
            let lower = v.trim().to_ascii_lowercase();
            return lower == "auto-generated" || lower == "auto-replied";
        }
        false
    })
}
