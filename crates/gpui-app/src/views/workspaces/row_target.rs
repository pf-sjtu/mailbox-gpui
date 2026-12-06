//! 工具行的稳定作用对象。菜单入口可以使用与行内操作相同的范围。

mod menu;

use gpui_kit::{Div, InteractiveElement, Role, Stateful, StatefulInteractiveElement};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::views) enum ToolObject {
    Contact,
    ContactGroup,
    Task,
    LocalRule,
    SieveScript,
    CleanupMessage,
    SummaryMessage,
    TempAddress,
    TempInboxMail,
    TempSentMail,
    TempAdminMail,
    UnsubscribeCandidate,
    ActivityDay,
    ActivitySender,
    ActivityDomain,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::views) struct ToolTarget {
    pub object: ToolObject,
    pub id: String,
    pub parent: Option<String>,
}

impl ToolTarget {
    pub(in crate::views) fn new(
        object: ToolObject,
        id: impl Into<String>,
        parent: Option<String>,
    ) -> Self {
        Self {
            object,
            id: id.into(),
            parent,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::views) struct ToolRowScope {
    pub trigger: ToolTarget,
    pub selected: Vec<ToolTarget>,
}

impl ToolRowScope {
    pub(in crate::views) fn single(trigger: ToolTarget) -> Self {
        Self {
            trigger,
            selected: Vec::new(),
        }
    }

    #[allow(dead_code, reason = "B4 菜单接入使用的激活范围")]
    pub(in crate::views) fn targets(&self) -> &[ToolTarget] {
        if self.selected.contains(&self.trigger) {
            &self.selected
        } else {
            std::slice::from_ref(&self.trigger)
        }
    }
}

/// 行内动作与 B4 的菜单触发器共用的边界和无障碍选中状态。
pub(in crate::views) fn anchor(row: Div, scope: &ToolRowScope) -> Stateful<Div> {
    let target = &scope.trigger;
    row.id(format!(
        "tool-row-{:?}-{}-{}",
        target.object,
        target.parent.as_deref().unwrap_or_default(),
        target.id,
    ))
    .role(Role::ListItem)
    .aria_selected(scope.selected.contains(target))
}

#[cfg(test)]
mod tests {
    use super::{ToolObject, ToolRowScope, ToolTarget};

    #[test]
    fn unselected_row_cannot_apply_another_rows_selection() {
        let trigger = ToolTarget::new(ToolObject::Task, "same-id", Some("business".to_owned()));
        let selected = ToolTarget::new(ToolObject::Task, "same-id", Some("personal".to_owned()));
        let scope = ToolRowScope {
            trigger: trigger.clone(),
            selected: vec![selected],
        };
        assert_eq!(scope.targets(), &[trigger]);
    }

    #[test]
    fn a_trigger_in_the_selection_keeps_the_whole_selection() {
        let first = ToolTarget::new(ToolObject::UnsubscribeCandidate, "first", None);
        let second = ToolTarget::new(ToolObject::UnsubscribeCandidate, "second", None);
        let scope = ToolRowScope {
            trigger: second.clone(),
            selected: vec![first.clone(), second.clone()],
        };
        assert_eq!(scope.targets(), &[first, second]);
    }
}
