//! 编辑多条件和多动作规则，启用外发前显式确认。

use gpui_kit::{Context, Window};
use mailbox_service::dtos::{
    MailRuleActionDto, MailRuleConditionDto, MailRuleDto, MailRuleUpsertRequestDto,
};
use std::rc::Rc;

use super::{
    WorkspacesView,
    widgets::{FieldSpec, optional},
};

pub(super) fn rule_request(rule: &MailRuleDto) -> MailRuleUpsertRequestDto {
    MailRuleUpsertRequestDto {
        id: Some(rule.id.clone()),
        account_id: rule.account_id.clone(),
        name: rule.name.clone(),
        enabled: rule.enabled,
        priority: rule.priority,
        match_kind: rule.match_kind.clone(),
        stop_after_match: rule.stop_after_match,
        conditions: rule
            .conditions
            .iter()
            .map(|c| MailRuleConditionDto {
                field: c.field.clone(),
                op: c.op.clone(),
                value: c.value.clone(),
            })
            .collect(),
        actions: rule
            .actions
            .iter()
            .map(|a| MailRuleActionDto {
                kind: a.kind.clone(),
                argument: a.argument.clone(),
            })
            .collect(),
    }
}

impl WorkspacesView {
    pub(super) fn edit_rule(
        &mut self,
        existing: Option<MailRuleUpsertRequestDto>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account_id) = self.rule.account.clone() else {
            return;
        };
        let request = existing.unwrap_or_else(|| MailRuleUpsertRequestDto {
            id: None,
            account_id,
            name: String::new(),
            enabled: true,
            priority: self
                .rule
                .rows
                .last()
                .map_or(0, |r| r.priority.saturating_add(1)),
            match_kind: "all".to_owned(),
            conditions: Vec::new(),
            actions: Vec::new(),
            stop_after_match: false,
        });
        let conditions = request
            .conditions
            .iter()
            .map(|c| format!("{} | {} | {}", c.field, c.op, c.value))
            .collect::<Vec<_>>()
            .join("\n");
        let actions = request
            .actions
            .iter()
            .map(|a| format!("{} | {}", a.kind, a.argument))
            .collect::<Vec<_>>()
            .join("\n");
        let fields = vec![
            FieldSpec::line(self.text("名称", "Name"), &request.name),
            FieldSpec::line(
                self.text("匹配方式（all / any）", "Match (all / any)"),
                &request.match_kind,
            ),
            FieldSpec::line(
                self.text("命中后停止（yes / no）", "Stop after matching (yes / no)"),
                if request.stop_after_match {
                    "yes"
                } else {
                    "no"
                },
            ),
            FieldSpec::area(
                self.text(
                    "条件，每行：字段 | 操作符 | 值",
                    "One condition per line: field | operator | value",
                ),
                conditions,
            ),
            FieldSpec::area(
                self.text(
                    "动作，每行：类型 | 参数",
                    "One action per line: kind | argument",
                ),
                actions,
            ),
        ];
        let instructions = self.text(
            "示例：subject | contains | newsletter。动作：mark_read、move_to_folder、add_label、forward。文件夹参数可填名称。",
            "Example: subject | contains | newsletter. Actions include mark_read, move_to_folder, add_label, forward. A folder name is accepted.");
        self.form(
            self.text("编辑本地规则", "Edit local rule"),
            instructions,
            self.text("保存", "Save"),
            fields,
            move |this, values, w, cx| {
                let Some(saved) = parse_rule(&request, values) else {
                    this.tell(
                        this.text(
                            "请检查名称、匹配方式和每一行的条件与动作",
                            "Check the name, match mode, and each condition or action",
                        ),
                        true,
                        cx,
                    );
                    return;
                };
                if saved.enabled
                    && saved
                        .actions
                        .iter()
                        .any(|a| matches!(a.kind.as_str(), "forward" | "vacation"))
                {
                    this.confirm_rule_outbound(saved, w, cx);
                } else {
                    this.save_rule(saved, w, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn confirm_rule_outbound(
        &mut self,
        request: MailRuleUpsertRequestDto,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = Rc::new(request);
        let scope = format!(
            "{} · {}",
            request.name,
            self.text(
                "启用后，命中的邮件可能自动对外转发或触发自动回复。",
                "Matching mail may be automatically forwarded or trigger an automatic reply."
            )
        );
        self.form(
            self.text("确认规则外发", "Confirm outbound rule"),
            scope,
            self.text("确认保存", "Confirm and save"),
            vec![],
            move |this, _, w, cx| this.save_rule(copy_request(&request), w, cx),
            window,
            cx,
        );
    }
}

fn copy_request(request: &MailRuleUpsertRequestDto) -> MailRuleUpsertRequestDto {
    MailRuleUpsertRequestDto {
        id: request.id.clone(),
        account_id: request.account_id.clone(),
        name: request.name.clone(),
        enabled: request.enabled,
        priority: request.priority,
        match_kind: request.match_kind.clone(),
        conditions: request
            .conditions
            .iter()
            .map(|c| MailRuleConditionDto {
                field: c.field.clone(),
                op: c.op.clone(),
                value: c.value.clone(),
            })
            .collect(),
        actions: request
            .actions
            .iter()
            .map(|a| MailRuleActionDto {
                kind: a.kind.clone(),
                argument: a.argument.clone(),
            })
            .collect(),
        stop_after_match: request.stop_after_match,
    }
}

fn parse_rule(
    base: &MailRuleUpsertRequestDto,
    values: &[String],
) -> Option<MailRuleUpsertRequestDto> {
    let name = optional(&values[0])?;
    let match_kind = values[1].trim().to_ascii_lowercase();
    if !matches!(match_kind.as_str(), "all" | "any") {
        return None;
    }
    let stop_after_match = match values[2].trim().to_ascii_lowercase().as_str() {
        "yes" => true,
        "no" => false,
        _ => return None,
    };
    let conditions = values[3]
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut fields = line.splitn(3, '|').map(str::trim);
            Some(MailRuleConditionDto {
                field: optional(fields.next()?)?,
                op: optional(fields.next()?)?,
                value: fields.next()?.to_owned(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let actions: Vec<_> = values[4]
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (kind, argument) = line.split_once('|').unwrap_or((line, ""));
            MailRuleActionDto {
                kind: kind.trim().to_owned(),
                argument: argument.trim().to_owned(),
            }
        })
        .collect();
    if actions.is_empty() {
        return None;
    }
    Some(MailRuleUpsertRequestDto {
        id: base.id.clone(),
        account_id: base.account_id.clone(),
        name,
        enabled: base.enabled,
        priority: base.priority,
        match_kind,
        conditions,
        actions,
        stop_after_match,
    })
}
