use super::*;

/// 把一条规则编译为 Sieve 脚本片段（RFC 5228 + fileinto/imap4flags/copy）。
///
/// 仅生成本客户端支持映射的动作；`Stop` 映射为 `stop;`。
#[must_use]
pub fn compile_rule_to_sieve(rule: &MailRule) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "# rule: {}", sieve_comment(&rule.name));
    let tests: Vec<String> = rule
        .conditions
        .iter()
        .map(condition_to_sieve_test)
        .collect();
    let combinator = match rule.match_kind {
        RuleMatchKind::All => "allof",
        RuleMatchKind::Any => "anyof",
    };
    let condition = if tests.is_empty() {
        "true".to_owned()
    } else {
        format!("{combinator} ({})", tests.join(", "))
    };
    let _ = writeln!(out, "if {condition} {{");
    for action in &rule.actions {
        if let Some(line) = action_to_sieve(action) {
            let _ = writeln!(out, "    {line}");
        }
    }
    if rule.stop_after_match {
        out.push_str("    stop;\n");
    }
    out.push_str("}\n");
    out
}

/// 把多条规则编译为完整 Sieve 脚本（含 require 头）。
#[must_use]
pub fn compile_rules_to_sieve(rules: &[MailRule]) -> String {
    let actions = || {
        rules
            .iter()
            .filter(|rule| rule.enabled)
            .flat_map(|rule| &rule.actions)
    };
    let mut requires = Vec::new();
    if actions().any(|action| {
        matches!(
            action.kind,
            RuleActionKind::MoveToFolder | RuleActionKind::CopyToFolder
        )
    }) {
        requires.push("fileinto");
    }
    if actions()
        .any(|a| a.kind == RuleActionKind::CopyToFolder || a.kind == RuleActionKind::Forward)
    {
        requires.push("copy");
    }
    if actions().any(|a| {
        matches!(
            a.kind,
            RuleActionKind::AddLabel | RuleActionKind::Flag | RuleActionKind::MarkRead
        )
    }) {
        requires.push("imap4flags");
    }
    let mut out = if requires.is_empty() {
        String::new()
    } else {
        format!(
            "require [{}];\n\n",
            requires
                .iter()
                .map(|r| format!("\"{r}\""))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let mut ordered: Vec<&MailRule> = rules.iter().filter(|r| r.enabled).collect();
    ordered.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.name.cmp(&b.name))
    });
    for rule in ordered {
        out.push_str(&compile_rule_to_sieve(rule));
        out.push('\n');
    }
    out
}

pub(crate) fn condition_to_sieve_test(condition: &RuleCondition) -> String {
    let match_type = match condition.op {
        ConditionOp::Contains | ConditionOp::NotContains => ":contains",
        ConditionOp::Equals => ":is",
        ConditionOp::StartsWith | ConditionOp::EndsWith => ":matches",
    };
    let value = match condition.op {
        ConditionOp::StartsWith => format!("{}*", sieve_string(&condition.value)),
        ConditionOp::EndsWith => format!("*{}", sieve_string(&condition.value)),
        _ => sieve_string(&condition.value),
    };
    let header = match &condition.field {
        ConditionField::From => "\"from\"".to_owned(),
        ConditionField::To => "\"to\"".to_owned(),
        ConditionField::Cc => "\"cc\"".to_owned(),
        ConditionField::Subject => "\"subject\"".to_owned(),
        ConditionField::Header(name) => format!("\"{}\"", sieve_string(&sieve_comment(name))),
    };
    let test = format!("header {match_type} {header} \"{value}\"");
    if condition.op == ConditionOp::NotContains {
        format!("not {test}")
    } else {
        test
    }
}

pub(crate) fn action_to_sieve(action: &RuleAction) -> Option<String> {
    let arg = sieve_string(&action.argument);
    match action.kind {
        RuleActionKind::MoveToFolder => Some(format!("fileinto \"{arg}\";")),
        RuleActionKind::CopyToFolder => Some(format!("fileinto :copy \"{arg}\";")),
        RuleActionKind::AddLabel => Some(format!("addflag \"{arg}\";")),
        RuleActionKind::MarkRead => Some("addflag \"\\\\Seen\";".to_owned()),
        RuleActionKind::Flag => Some("addflag \"\\\\Flagged\";".to_owned()),
        RuleActionKind::Delete => Some("discard;".to_owned()),
        RuleActionKind::Forward => Some(format!("redirect :copy \"{arg}\";")),
        RuleActionKind::Stop => Some("stop;".to_owned()),
        RuleActionKind::MarkJunk
        | RuleActionKind::SetCategory
        | RuleActionKind::SkipNotification => None,
    }
}

/// 转义 Sieve 双引号字符串内容。
pub(crate) fn sieve_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 注释/头名去除换行，避免破坏脚本。
pub(crate) fn sieve_comment(value: &str) -> String {
    value.replace(['\n', '\r'], " ")
}
