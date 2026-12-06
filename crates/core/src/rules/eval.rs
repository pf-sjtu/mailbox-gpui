use super::*;

pub(crate) fn op_matches(op: ConditionOp, haystack: &str, needle: &str) -> bool {
    let haystack = haystack.to_ascii_lowercase();
    let needle = needle.to_ascii_lowercase();
    match op {
        ConditionOp::Contains => haystack.contains(&needle),
        ConditionOp::NotContains => !haystack.contains(&needle),
        ConditionOp::Equals => haystack == needle,
        ConditionOp::StartsWith => haystack.starts_with(&needle),
        ConditionOp::EndsWith => haystack.ends_with(&needle),
    }
}

/// 评估单条条件是否命中（多值字段任一命中即命中；`NotContains` 要求全部不含）。
#[must_use]
pub fn condition_matches(condition: &RuleCondition, ctx: &MessageMatchContext) -> bool {
    let values = ctx.field_values(&condition.field);
    if values.is_empty() {
        // 字段缺失：NotContains 视为成立，其余不成立。
        return condition.op == ConditionOp::NotContains;
    }
    match condition.op {
        ConditionOp::NotContains => values
            .iter()
            .all(|value| op_matches(condition.op, value, &condition.value)),
        _ => values
            .iter()
            .any(|value| op_matches(condition.op, value, &condition.value)),
    }
}

/// 评估整条规则是否命中（按 `match_kind` 组合，无条件视为不命中）。
#[must_use]
pub fn rule_matches(rule: &MailRule, ctx: &MessageMatchContext) -> bool {
    if rule.conditions.is_empty() {
        return false;
    }
    match rule.match_kind {
        RuleMatchKind::All => rule.conditions.iter().all(|c| condition_matches(c, ctx)),
        RuleMatchKind::Any => rule.conditions.iter().any(|c| condition_matches(c, ctx)),
    }
}

/// 按优先级顺序对一封邮件应用规则，返回应执行的动作序列。
///
/// 跳过 `enabled=false` 的规则；命中后若 `stop_after_match` 或动作含 `Stop` 则停止。
#[must_use]
pub fn apply_rules(rules: &[MailRule], ctx: &MessageMatchContext) -> Vec<RuleAction> {
    apply_rules_with_headers(rules, ctx, true)
}

/// 规则预览和执行共享的匹配状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleOutcome {
    /// 当前可用字段足以确认命中。
    Matched,
    /// 当前可用字段足以排除。
    Unmatched,
    /// 邮件头未完整缓存，需要延后判断。
    WaitingForHeaders,
}

/// 按执行顺序求值，有可能阻断后续规则的未知规则先保留。
#[must_use]
pub fn trace_rules<'a>(
    rules: &'a [MailRule],
    ctx: &MessageMatchContext,
    headers_available: bool,
) -> Vec<(&'a MailRule, RuleOutcome)> {
    let mut ordered: Vec<&MailRule> = rules.iter().filter(|r| r.enabled).collect();
    ordered.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut trace = Vec::with_capacity(ordered.len());
    for rule in ordered {
        let outcome = match_with_headers(rule, ctx, headers_available);
        trace.push((rule, outcome));
        let stops = rule.stop_after_match
            || rule
                .actions
                .iter()
                .any(|action| action.kind == RuleActionKind::Stop);
        if stops && outcome != RuleOutcome::Unmatched {
            break;
        }
    }
    trace
}

fn match_with_headers(
    rule: &MailRule,
    ctx: &MessageMatchContext,
    headers_available: bool,
) -> RuleOutcome {
    if headers_available {
        return if rule_matches(rule, ctx) {
            RuleOutcome::Matched
        } else {
            RuleOutcome::Unmatched
        };
    }
    let mut pending = false;
    for condition in &rule.conditions {
        if matches!(
            condition.field,
            ConditionField::To | ConditionField::Cc | ConditionField::Header(_)
        ) {
            pending = true;
            continue;
        }
        let matched = condition_matches(condition, ctx);
        match (rule.match_kind, matched) {
            (RuleMatchKind::All, false) => return RuleOutcome::Unmatched,
            (RuleMatchKind::Any, true) => return RuleOutcome::Matched,
            _ => {}
        }
    }
    if pending {
        RuleOutcome::WaitingForHeaders
    } else if rule.match_kind == RuleMatchKind::All && !rule.conditions.is_empty() {
        RuleOutcome::Matched
    } else {
        RuleOutcome::Unmatched
    }
}

/// 执行已确定匹配的规则。邮件头未知时，不把未知字段视为空字段。
#[must_use]
pub fn apply_rules_with_headers(
    rules: &[MailRule],
    ctx: &MessageMatchContext,
    headers_available: bool,
) -> Vec<RuleAction> {
    trace_rules(rules, ctx, headers_available)
        .into_iter()
        .filter(|(_, outcome)| *outcome == RuleOutcome::Matched)
        .flat_map(|(rule, _)| &rule.actions)
        .filter(|action| action.kind != RuleActionKind::Stop)
        .cloned()
        .collect()
}

/// 判断是否应执行一次自动转发，防止环路与重复。
///
/// - 统计 `FORWARD_MARKER_HEADER` 出现次数作为跳数，达到 `max_hops` 即阻止；
/// - `Auto-Submitted`(非 no) / `List-Id` / `Precedence: bulk|list|junk` 视为系统邮件跳过；
/// - `already_forwarded_to` 命中目标地址则去重跳过。
#[must_use]
pub fn evaluate_forward(
    ctx: &MessageMatchContext,
    target: &str,
    max_hops: u32,
    already_forwarded_to: &[String],
) -> ForwardDecision {
    if is_system_mail(ctx) {
        return ForwardDecision::SkippedSystemMail;
    }
    let hops = ctx
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(FORWARD_MARKER_HEADER))
        .count();
    if u32::try_from(hops).unwrap_or(u32::MAX) >= max_hops {
        return ForwardDecision::BlockedHopLimit;
    }
    let target_norm = crate::normalize_email(target);
    if already_forwarded_to
        .iter()
        .any(|addr| crate::normalize_email(addr) == target_norm)
    {
        return ForwardDecision::SkippedDuplicate;
    }
    ForwardDecision::Allow
}

/// 是否为系统/自动邮件（不应触发转发或自动回复）。
#[must_use]
pub fn is_system_mail(ctx: &MessageMatchContext) -> bool {
    for (name, value) in &ctx.headers {
        let lname = name.to_ascii_lowercase();
        let lvalue = value.trim().to_ascii_lowercase();
        match lname.as_str() {
            "auto-submitted" if lvalue != "no" && !lvalue.is_empty() => return true,
            "precedence" if matches!(lvalue.as_str(), "bulk" | "list" | "junk") => return true,
            "list-id" | "list-unsubscribe" | "x-auto-response-suppress" => return true,
            _ => {}
        }
    }
    // 空发件人（MAILER-DAEMON 退信）跳过。
    ctx.from.trim().is_empty() || ctx.from.eq_ignore_ascii_case("<>")
}

/// 判断是否应向某发件人发送 vacation 自动回复。
///
/// - 期限：`active` 为 false 时直接 `OutOfWindow`（期限由调用方按当前时间判定）；
/// - 系统/列表邮件跳过；
/// - `replied_within_dedup_window` 为 true 表示去重期内已回复过，跳过。
#[must_use]
pub fn evaluate_vacation(
    ctx: &MessageMatchContext,
    active: bool,
    replied_within_dedup_window: bool,
) -> VacationDecision {
    if !active {
        return VacationDecision::OutOfWindow;
    }
    if is_system_mail(ctx) {
        return VacationDecision::SkippedSystemMail;
    }
    if replied_within_dedup_window {
        return VacationDecision::AlreadyReplied;
    }
    VacationDecision::Reply
}
