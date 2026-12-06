//! 将规则字段和动作渲染为界面文案。

use crate::{
    i18n::I18n,
    state::folder_presentation::{self, FolderPresentation},
};
use mailbox_core::{ConditionField, ConditionOp, RuleActionKind};
use mailbox_service::dtos::FolderDto;
use std::collections::HashMap;

pub(super) fn field_text(i18n: I18n, field: &str) -> String {
    let key = match ConditionField::parse(field) {
        Some(ConditionField::From) => "native.rules.from",
        Some(ConditionField::To) => "native.rules.to",
        Some(ConditionField::Cc) => "native.rules.cc",
        Some(ConditionField::Subject) => "native.rules.subject",
        Some(ConditionField::Header(name)) => {
            return i18n.text("native.rules.header").replace("{value}", &name);
        }
        None => "native.rules.unknownField",
    };
    i18n.text(key).to_owned()
}

pub(super) fn condition_text(i18n: I18n, field: &str, op: &str, value: &str) -> String {
    let key = match ConditionOp::parse(op) {
        Some(ConditionOp::Contains) => "native.rules.contains",
        Some(ConditionOp::NotContains) => "native.rules.notContains",
        Some(ConditionOp::Equals) => "native.rules.equals",
        Some(ConditionOp::StartsWith) => "native.rules.starts",
        Some(ConditionOp::EndsWith) => "native.rules.ends",
        None => "native.rules.unknownOp",
    };
    format!("{} {} {value}", field_text(i18n, field), i18n.text(key))
}

pub(super) fn action_text(
    i18n: I18n,
    kind: &str,
    value: &str,
    folders: &[FolderDto],
    names: &HashMap<String, FolderPresentation>,
) -> String {
    let action = RuleActionKind::parse(kind);
    let mut value = value.to_owned();
    let key = match action {
        Some(RuleActionKind::MoveToFolder | RuleActionKind::CopyToFolder) => {
            let argument = value.trim();
            let target_id = argument.parse::<uuid::Uuid>();
            value = folders
                .iter()
                .find(|folder| {
                    if let Ok(id) = target_id {
                        folder.folder_id.parse().ok() == Some(id)
                    } else {
                        folder.path.eq_ignore_ascii_case(argument)
                            || folder.name.eq_ignore_ascii_case(argument)
                    }
                })
                .and_then(|folder| names.get(&folder.folder_id))
                .map_or_else(
                    || folder_presentation::unavailable(i18n).to_owned(),
                    FolderPresentation::label,
                );
            if action == Some(RuleActionKind::MoveToFolder) {
                "native.rules.move"
            } else {
                "native.rules.copy"
            }
        }
        Some(RuleActionKind::AddLabel) => "native.rules.label",
        Some(RuleActionKind::MarkRead) => "native.rules.read",
        Some(RuleActionKind::Flag) => "native.rules.flag",
        Some(RuleActionKind::MarkJunk) => "native.rules.junk",
        Some(RuleActionKind::Delete) => "native.rules.delete",
        Some(RuleActionKind::Forward) => "native.rules.forward",
        Some(RuleActionKind::SetCategory) => {
            value = match value.as_str() {
                "priority" => i18n.text("mail.tab.priority").to_owned(),
                "action" => i18n.text("mail.tab.action").to_owned(),
                "transactional" => i18n.text("mail.tab.transactional").to_owned(),
                "newsletter" => i18n.text("mail.tab.newsletter").to_owned(),
                "screener" => i18n.text("mail.tab.screener").to_owned(),
                _ => value,
            };
            "native.rules.category"
        }
        Some(RuleActionKind::SkipNotification) => "native.rules.quiet",
        Some(RuleActionKind::Stop) => "native.rules.stop",
        None if kind.eq_ignore_ascii_case("vacation") => "native.rules.vacation",
        None => "native.rules.unknownAction",
    };
    i18n.text(key).replace("{value}", &value)
}
