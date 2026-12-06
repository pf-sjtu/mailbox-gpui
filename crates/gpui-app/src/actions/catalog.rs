//! 对象动作的文案、图标和交互元数据。

use super::{Command, SHORTCUTS, display_key, display_keys};
use crate::i18n::I18n;
use gpui_kit::assets::IconName;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Group {
    Open,
    Frequent,
    Organize,
    Manage,
    Danger,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Target {
    Mail,
    Label,
    Account,
    Folder,
    Body,
    Address,
    Contact,
    Attachment,
    Task,
    Rule,
    TempAddress,
    TempMail,
    Outbox,
    Tool,
    View,
    AiCleanup,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Scope {
    Local,
    Remote,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Availability {
    Enabled,
    Disabled(&'static str),
}

impl Availability {
    pub(crate) const fn requires(condition: bool, reason: &'static str) -> Self {
        if condition {
            Self::Enabled
        } else {
            Self::Disabled(reason)
        }
    }

    pub(crate) const fn reason(self) -> Option<&'static str> {
        match self {
            Self::Enabled => None,
            Self::Disabled(reason) => Some(reason),
        }
    }
}

pub(crate) struct ActionSpec {
    pub(crate) id: &'static str,
    pub(crate) label_key: &'static str,
    pub(crate) icon: IconName,
    pub(crate) target: Target,
    pub(crate) group: Group,
    pub(crate) scope: Scope,
    pub(crate) command: Option<Command>,
    pub(crate) local_key: Option<&'static str>,
    pub(crate) reversible: bool,
}

impl ActionSpec {
    pub(crate) fn label(&self, i18n: I18n) -> &'static str {
        i18n.text(self.label_key)
    }

    pub(crate) fn keys(&self) -> String {
        if let Some(key) = self.local_key {
            return display_key(key);
        }
        match self.id {
            "CopyText" => "Ctrl+C".into(),
            "SelectBody" => "Ctrl+A".into(),
            _ => self
                .command
                .and_then(|command| SHORTCUTS.iter().find(|entry| entry.command == command))
                .map_or_else(String::new, display_keys),
        }
    }
}

macro_rules! object_actions {
    ($($id:ident, $label:literal, $icon:ident, $target:ident, $group:ident, $scope:ident, $command:expr, $undo:literal;)*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub(crate) enum ActionId { $($id),* }

        impl ActionId {
            pub(crate) const ALL: &'static [Self] = &[$(Self::$id),*];

            pub(crate) const fn spec(self) -> ActionSpec {
                match self {
                    $(Self::$id => ActionSpec {
                        id: stringify!($id),
                        label_key: $label,
                        icon: IconName::$icon,
                        target: Target::$target,
                        group: Group::$group,
                        scope: Scope::$scope,
                        command: $command,
                        local_key: Self::$id.local_key(),
                        reversible: $undo,
                    }),*
                }
            }
        }
    };
}

object_actions! {
    CleanupTrash, "native.b4.action.CleanupTrash", Trash, AiCleanup, Danger, Remote, None, true;
    CleanupKeep, "native.b4.action.CleanupKeep", Star, AiCleanup, Frequent, Local, None, true;
    CleanupSkip, "native.b4.action.CleanupSkip", ChevronRight, AiCleanup, Frequent, Local, None, true;
    CleanupUndo, "native.b4.action.CleanupUndo", RefreshCw, AiCleanup, Organize, Local, None, false;
    ToolNext, "native.b4.action.ToolNext", ChevronDown, Tool, Frequent, Local, None, false;
    ToolPrev, "native.b4.action.ToolPrev", ChevronRight, Tool, Frequent, Local, None, false;
    ToolFirst, "native.b4.action.ToolFirst", List, Tool, Frequent, Local, None, false;
    ToolLast, "native.b4.action.ToolLast", List, Tool, Frequent, Local, None, false;
    ShowPalette, "native.shell.commandPalette", Search, View, Open, Local, Some(Command::CommandPalette), false;
    NextMail, "shortcuts.next", ChevronDown, View, Open, Local, Some(Command::NextMessage), false;
    PrevMail, "shortcuts.prev", ChevronRight, View, Open, Local, Some(Command::PrevMessage), false;
    NewMail, "shortcuts.compose", Pencil, View, Frequent, Local, Some(Command::ComposeNew), false;
    FindMailText, "native.reader.search", Search, Body, Frequent, Local, Some(Command::FindInMessage), false;
    SearchMail, "shortcuts.search", Search, View, Open, Local, Some(Command::FocusSearch), false;
    KeyboardHelp, "shortcuts.help", List, View, Open, Local, Some(Command::ShowShortcuts), false;
    SelectMail, "native.actions.select", List, Mail, Organize, Local, Some(Command::ToggleSelect), false;
    CloseOverlay, "native.shell.dismiss", X, View, Open, Local, Some(Command::DismissOverlay), false;
    SyncAll, "native.b5a.syncAll", RefreshCw, View, Frequent, Remote, Some(Command::SyncNow), false;
    Lock, "native.actions.lock", Lock, View, Manage, Local, Some(Command::LockApp), false;
    ToggleSidebar, "native.actions.sidebar", List, View, Manage, Local, Some(Command::ToggleSidebar), false;
    ChangeDensity, "native.actions.density", List, View, Manage, Local, Some(Command::ToggleDensity), false;
    OpenMail, "native.b4.action.OpenMail", MailOpen, Mail, Open, Local, None, false;
    Reply, "shortcuts.reply", Reply, Mail, Frequent, Local, Some(Command::Reply), false;
    ReplyAll, "shortcuts.replyAll", ReplyAll, Mail, Frequent, Local, Some(Command::ReplyAll), false;
    Forward, "shortcuts.forward", Forward, Mail, Frequent, Local, Some(Command::Forward), false;
    MarkRead, "native.ui.markRead", MailOpen, Mail, Organize, Remote, Some(Command::ToggleRead), true;
    MarkUnread, "native.ui.markUnread", Mail, Mail, Organize, Remote, Some(Command::ToggleRead), true;
    AddStar, "native.ui.addStar", Star, Mail, Organize, Remote, Some(Command::ToggleStar), true;
    RemoveStar, "native.ui.removeStar", StarFill, Mail, Organize, Remote, Some(Command::ToggleStar), true;
    Snooze, "native.actions.snooze", Clock, Mail, Organize, Local, Some(Command::SnoozeMessage), true;
    Move, "native.b4.action.Move", FolderInput, Mail, Organize, Remote, Some(Command::MoveMessage), true;
    Archive, "shortcuts.archive", Archive, Mail, Organize, Remote, Some(Command::Archive), true;
    Label, "native.actions.label", Tag, Mail, Organize, Remote, Some(Command::LabelMessage), false;
    RemoveLabel, "native.b4.action.RemoveLabel", Tag, Label, Organize, Remote, None, false;
    DeleteMail, "shortcuts.delete", Trash, Mail, Danger, Remote, Some(Command::DeleteMessage), true;
    SyncAccount, "native.b5a.syncAccount", RefreshCw, Account, Frequent, Remote, None, false;
    NewFolder, "native.ui.newFolder", FolderPlus, Account, Manage, Remote, None, false;
    AccountSettings, "native.b4.action.AccountSettings", Settings, Account, Manage, Local, None, false;
    MoveAccountUp, "native.ui.moveUp", ArrowUp, Account, Organize, Local, None, false;
    MoveAccountDown, "native.ui.moveDown", ArrowDown, Account, Organize, Local, None, false;
    RemoveAccount, "native.ui.removeAccount", Trash, Account, Danger, Local, None, false;
    NewSubfolder, "native.b4.action.NewSubfolder", FolderPlus, Folder, Manage, Remote, None, false;
    RenameFolder, "native.b4.action.RenameFolder", Pencil, Folder, Manage, Remote, None, false;
    MarkFolderRead, "native.b4.action.MarkFolderRead", MailOpen, Folder, Organize, Remote, None, false;
    DeleteFolder, "native.b4.action.DeleteFolder", Trash, Folder, Danger, Remote, None, false;
    EmptyFolder, "native.b4.action.EmptyFolder", Trash, Folder, Danger, Remote, None, false;
    AssignTrash, "native.folder.assignTrash", Trash, Folder, Manage, Local, None, false;
    AssignJunk, "native.folder.assignJunk", Mail, Folder, Manage, Local, None, false;
    RevokeRole, "native.folder.revokeEmptyRole", X, Folder, Manage, Local, None, false;
    CopyText, "native.b4.action.CopyText", Copy, Body, Frequent, Local, None, false;
    SelectBody, "native.b4.action.SelectBody", List, Body, Frequent, Local, None, false;
    CopyLink, "native.b4.action.CopyLink", Link, Body, Frequent, Local, None, false;
    CopyAddress, "native.b4.action.CopyAddress", Copy, Address, Frequent, Local, None, false;
    WriteAddress, "native.b4.action.WriteAddress", Mail, Address, Frequent, Local, None, false;
    SaveContact, "native.b4.action.SaveContact", UserPlus, Address, Manage, Local, None, false;
    ViewContact, "native.b4.action.ViewContact", MailOpen, Contact, Open, Local, None, false;
    EditContact, "native.b4.action.EditContact", Pencil, Contact, Manage, Local, None, false;
    ContactGroup, "native.b4.action.ContactGroup", List, Contact, Organize, Local, None, false;
    ContactVip, "native.b4.action.ContactVip", Star, Contact, Organize, Local, None, false;
    ContactUnvip, "native.b4.action.ContactUnvip", StarFill, Contact, Organize, Local, None, false;
    DeleteContact, "native.b4.action.DeleteContact", Trash, Contact, Danger, Local, None, false;
    OpenAttachment, "native.b4.action.OpenAttachment", ExternalLink, Attachment, Open, Local, None, false;
    SaveAttachmentAs, "native.b4.action.SaveAttachmentAs", Save, Attachment, Frequent, Local, None, false;
    SaveAttachment, "native.b4.action.SaveAttachment", Download, Attachment, Frequent, Local, None, false;
    OpenTaskMail, "native.b4.action.OpenTaskMail", MailOpen, Task, Open, Local, None, false;
    CompleteTask, "native.b4.action.CompleteTask", List, Task, Organize, Local, None, false;
    ReopenTask, "native.b4.action.ReopenTask", RefreshCw, Task, Organize, Local, None, false;
    EditTask, "native.b4.action.EditTask", Pencil, Task, Manage, Local, None, false;
    EditRule, "native.b4.action.EditRule", Pencil, Rule, Open, Local, None, false;
    ApplyRule, "native.b4.action.ApplyRule", RefreshCw, Rule, Frequent, Remote, None, false;
    EnableRule, "native.b4.action.EnableRule", List, Rule, Organize, Local, None, false;
    DisableRule, "native.b4.action.DisableRule", X, Rule, Organize, Local, None, false;
    MoveRuleUp, "native.b4.action.MoveRuleUp", List, Rule, Manage, Local, None, false;
    MoveRuleDown, "native.b4.action.MoveRuleDown", List, Rule, Manage, Local, None, false;
    CopyRule, "native.b4.action.CopyRule", Copy, Rule, Manage, Local, None, false;
    DeleteRule, "native.b4.action.DeleteRule", Trash, Rule, Danger, Local, None, false;
    OpenTempAddress, "native.b4.action.OpenTempAddress", MailOpen, TempAddress, Open, Remote, None, false;
    KeepTempAddress, "native.b4.action.KeepTempAddress", Save, TempAddress, Manage, Local, None, false;
    DeleteTempAddress, "native.b4.action.DeleteTempAddress", Trash, TempAddress, Danger, Remote, None, false;
    OpenTempMail, "native.b4.action.OpenTempMail", MailOpen, TempMail, Open, Remote, None, false;
    CopyCode, "native.b4.action.CopyCode", Copy, TempMail, Frequent, Local, None, false;
    ReplyTempMail, "shortcuts.reply", Reply, TempMail, Frequent, Local, None, false;
    ViewOutbox, "native.b4.action.ViewOutbox", List, Outbox, Open, Local, None, false;
    VerifyOutbox, "native.b4.action.VerifyOutbox", RefreshCw, Outbox, Frequent, Remote, None, false;
    RetryOutbox, "outbox.retry", RefreshCw, Outbox, Frequent, Remote, None, false;
    ResumeOutbox, "native.b4.action.ResumeOutbox", Pencil, Outbox, Frequent, Local, None, false;
    CancelOutbox, "native.b4.action.CancelOutbox", Clock, Outbox, Manage, Local, None, false;
    DiscardOutbox, "outbox.discard", Trash, Outbox, Danger, Local, None, false;
    OpenTool, "native.b4.action.OpenTool", ExternalLink, Tool, Open, Local, None, false;
    PinTool, "native.b4.action.PinTool", Star, Tool, Manage, Local, None, false;
    UnpinTool, "native.b4.action.UnpinTool", StarFill, Tool, Manage, Local, None, false;
}

impl ActionId {
    pub(crate) const fn local_key(self) -> Option<&'static str> {
        match self {
            Self::CleanupTrash => Some("delete"),
            Self::CleanupKeep => Some("k"),
            Self::CleanupSkip => Some("s"),
            Self::CleanupUndo => Some("u"),
            Self::ToolNext => Some("down"),
            Self::ToolPrev => Some("up"),
            Self::ToolFirst => Some("home"),
            Self::ToolLast => Some("end"),
            _ => None,
        }
    }

    pub(crate) fn for_command(command: Command) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|id| id.spec().command == Some(command))
    }
}

pub(crate) const CLEANUP_ACTIONS: [ActionId; 4] = [
    ActionId::CleanupKeep,
    ActionId::CleanupSkip,
    ActionId::CleanupTrash,
    ActionId::CleanupUndo,
];

pub(crate) const TOOL_DIRECTORY_ACTIONS: [ActionId; 4] = [
    ActionId::ToolNext,
    ActionId::ToolPrev,
    ActionId::ToolFirst,
    ActionId::ToolLast,
];

#[cfg(test)]
mod tests {
    use super::{ActionId, Availability};
    use crate::i18n::{I18n, Locale};
    use std::collections::HashSet;

    #[test]
    fn action_ids_are_unique_and_have_two_names() {
        let mut ids = HashSet::new();
        for action in ActionId::ALL {
            let spec = action.spec();
            assert!(ids.insert(spec.id), "duplicate action {}", spec.id);
            for locale in [Locale::ZhCn, Locale::EnUs] {
                assert!(
                    I18n::new(locale)
                        .get(spec.label_key)
                        .is_some_and(|label| !label.is_empty())
                );
            }
        }
        for shortcut in super::SHORTCUTS {
            assert!(ActionId::for_command(shortcut.command).is_some());
        }
    }

    #[test]
    fn availability_explains_a_disabled_action() {
        assert_eq!(Availability::requires(true, "read-only").reason(), None);
        assert_eq!(
            Availability::requires(false, "read-only").reason(),
            Some("read-only")
        );
    }
}
