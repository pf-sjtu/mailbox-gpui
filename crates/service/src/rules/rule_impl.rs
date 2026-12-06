// rules/rule_impl 子领域的 helper 函数，从 rules.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

pub(crate) fn build_mail_rule(
    request: MailRuleUpsertRequestDto,
) -> Result<mailbox_core::MailRule, String> {
    let MailRuleUpsertRequestDto {
        id,
        account_id,
        name,
        enabled,
        priority,
        match_kind,
        conditions,
        actions,
        stop_after_match,
    } = request;
    let id = id
        .map(|raw| Uuid::parse_str(&raw))
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_else(Uuid::new_v4);
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let match_kind = mailbox_core::RuleMatchKind::parse(&match_kind)
        .ok_or_else(|| format!("invalid match kind: {match_kind}"))?;
    let conditions = conditions
        .into_iter()
        .map(|c| {
            Ok(mailbox_core::RuleCondition {
                field: mailbox_core::ConditionField::parse(&c.field)
                    .ok_or_else(|| format!("invalid condition field: {}", c.field))?,
                op: mailbox_core::ConditionOp::parse(&c.op)
                    .ok_or_else(|| format!("invalid condition op: {}", c.op))?,
                value: c.value,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let actions = actions
        .into_iter()
        .map(|a| {
            Ok(mailbox_core::RuleAction {
                kind: mailbox_core::RuleActionKind::parse(&a.kind)
                    .ok_or_else(|| format!("invalid action kind: {}", a.kind))?,
                argument: a.argument,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(mailbox_core::MailRule {
        id,
        account_id,
        name,
        enabled,
        priority,
        match_kind,
        conditions,
        actions,
        stop_after_match,
    })
}
