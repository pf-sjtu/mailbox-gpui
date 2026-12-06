//! 命令面板、快捷键帮助和 GPUI 绑定共享一个动作目录。

use gpui_kit::{Action, App, KeyBinding, actions};

pub(crate) mod catalog;

actions!(
    mailbox_reader,
    [
        /// 复制阅读器的纯文本选区。
        CopyReaderText,
        /// 全选当前阅读器的正文。
        SelectReaderBody,
    ]
);

pub(crate) const READER_BODY_CONTEXT: &str = "MailboxReaderBody";
pub(crate) const READER_HEADER_CONTEXT: &str = "MailboxReaderHeader";
pub(crate) const CONFIRMATION_FOCUS_CONTEXT: &str = "MailboxConfirmation";
pub(crate) const PALETTE_CONTEXT: &str = "MailboxPalette";
pub(crate) const TOOL_DIRECTORY_CONTEXT: &str = "MailboxToolDirectory";
pub(crate) const AI_CLEANUP_CONTEXT: &str = "MailboxAiCleanup";

actions!(
    mailbox_cleanup,
    [
        /// 将当前清理候选移入已删除。
        CleanupTrash,
        /// 保留当前清理候选。
        CleanupKeep,
        /// 跳过当前清理候选。
        CleanupSkip,
        /// 撤销上一项清理操作。
        CleanupUndo,
    ]
);

pub(crate) fn bind_cleanup_shortcuts(cx: &mut App) {
    use catalog::ActionId as Id;
    let scope = Some("MailboxAiCleanup && !Input");
    cx.bind_keys([
        KeyBinding::new(local_binding(Id::CleanupTrash), CleanupTrash, scope),
        KeyBinding::new(local_binding(Id::CleanupKeep), CleanupKeep, scope),
        KeyBinding::new(local_binding(Id::CleanupSkip), CleanupSkip, scope),
        KeyBinding::new(local_binding(Id::CleanupUndo), CleanupUndo, scope),
    ]);
}

fn local_binding(id: catalog::ActionId) -> &'static str {
    id.local_key().expect("local action has a default key")
}

actions!(
    mailbox_tool_directory,
    [
        /// 定位到下一个工具。
        NextTool,
        /// 定位到上一个工具。
        PrevTool,
        /// 定位到第一个工具。
        FirstTool,
        /// 定位到最后一个工具。
        LastTool,
    ]
);

actions!(
    mailbox_palette,
    [
        /// 在命令结果中选中下一项。
        NextPaletteResult,
        /// 在命令结果中选中上一项。
        PrevPaletteResult,
    ]
);

actions!(
    mailbox_confirmation,
    [
        /// 在确认框中移到下一个焦点。
        NextConfirmationFocus,
        /// 在确认框中移到上一个焦点。
        PrevConfirmationFocus,
    ]
);

/// 阅读工作区、输入和弹层使用各自的 GPUI 键位上下文。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyContext {
    /// 主壳范围内的组合键。
    Shell,
    /// 仅空闲阅读或列表焦点允许单键动作。
    Workspace,
    /// 文本输入或 IME 持有焦点。
    TextInput,
    /// 弹层有独立的 Escape 行为。
    Overlay,
}

impl KeyContext {
    /// 用于 `key_context` 的上下文名。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Shell => "MailboxShell",
            Self::Workspace => "MailboxWorkspace",
            Self::TextInput => "MailboxTextInput",
            Self::Overlay => "MailboxOverlay",
        }
    }

    const fn predicate(self) -> &'static str {
        match self {
            Self::Workspace => {
                "MailboxWorkspace && !MailboxTextInput && !MailboxOverlay && !MailboxQuickFilters && !Input"
            }
            _ => self.name(),
        }
    }
}

macro_rules! catalog {
    ($($action:ident, $doc:literal, $context:ident, $key:literal, [$($stroke:literal),*];)*) => {
        actions!(mailbox, [$(#[doc = $doc] $action),*]);

        /// 与 GPUI 动作一一对应的语义命令。
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Command {
            $(#[doc = $doc] $action),*
        }

        impl Command {
            /// 转为 GPUI 派发动作。
            #[must_use]
            pub fn action(self) -> Box<dyn Action> {
                match self { $(Self::$action => Box::new($action)),* }
            }

            fn binding(self, key: &'static str, context: &str) -> KeyBinding {
                match self { $(Self::$action => KeyBinding::new(key, $action, Some(context))),* }
            }
        }

        /// 默认快捷键及双语标签的唯一来源。
        pub const SHORTCUTS: &[Shortcut] = &[
            $(Shortcut {
                command: Command::$action,
                context: KeyContext::$context,
                label_key: $key,
                keys: &[$($stroke),*],
            }),*
        ];
    };
}

/// 快捷键目录项。
#[derive(Clone, Copy, Debug)]
pub struct Shortcut {
    /// 语义命令。
    pub command: Command,
    /// GPUI 键位作用域。
    pub context: KeyContext,
    /// 翻译键。
    pub label_key: &'static str,
    /// 可绑定的 GPUI 按键。
    pub keys: &'static [&'static str],
}

catalog! {
    CommandPalette, "打开命令面板。", Shell, "native.shell.commandPalette", ["ctrl-k"];
    NextMessage, "后一封邮件。", Workspace, "shortcuts.next", ["j", "down"];
    PrevMessage, "前一封邮件。", Workspace, "shortcuts.prev", ["k", "up"];
    Reply, "回复。", Workspace, "shortcuts.reply", ["r"];
    ReplyAll, "回复全部。", Workspace, "shortcuts.replyAll", ["a"];
    Forward, "转发。", Workspace, "shortcuts.forward", ["f"];
    Archive, "归档。", Workspace, "shortcuts.archive", ["e"];
    MoveMessage, "移到文件夹。", Workspace, "native.actions.move", ["v"];
    LabelMessage, "应用标签。", Workspace, "native.actions.label", ["l"];
    SnoozeMessage, "稍后提醒。", Workspace, "native.actions.snooze", ["z"];
    DeleteMessage, "移除邮件。", Workspace, "shortcuts.delete", ["delete"];
    ToggleStar, "切换星标。", Workspace, "shortcuts.star", ["s"];
    ToggleRead, "切换已读。", Workspace, "shortcuts.toggleRead", ["u"];
    ComposeNew, "撰写新邮件。", Workspace, "shortcuts.compose", ["c"];
    FindInMessage, "查找当前邮件正文。", Shell, "native.reader.search", ["ctrl-f"];
    FocusSearch, "聚焦搜索。", Workspace, "shortcuts.search", ["/"];
    ShowShortcuts, "查看快捷键。", Workspace, "shortcuts.help", ["?"];
    ToggleSelect, "切换当前行选中状态。", Workspace, "native.actions.select", ["x"];
    DismissOverlay, "关闭弹层。", Overlay, "native.shell.dismiss", ["escape"];
    SyncNow, "立即同步。", Shell, "native.actions.sync", ["ctrl-r"];
    LockApp, "锁定应用。", Shell, "native.actions.lock", ["ctrl-shift-l"];
    ToggleSidebar, "显示或隐藏侧栏。", Shell, "native.actions.sidebar", ["ctrl-b"];
    ToggleDensity, "切换紧凑模式。", Shell, "native.actions.density", [];
}

/// 按目录安装原生键位。输入区不应挂载带 Workspace 上下文的焦点句柄。
pub fn bind_shortcuts(cx: &mut App) {
    use catalog::ActionId as Id;
    cx.bind_keys(SHORTCUTS.iter().flat_map(|entry| {
        entry
            .keys
            .iter()
            .map(move |stroke| entry.command.binding(stroke, entry.context.predicate()))
    }));
    cx.bind_keys([
        KeyBinding::new("down", NextPaletteResult, Some(PALETTE_CONTEXT)),
        KeyBinding::new("up", PrevPaletteResult, Some(PALETTE_CONTEXT)),
        KeyBinding::new(
            local_binding(Id::ToolNext),
            NextTool,
            Some(TOOL_DIRECTORY_CONTEXT),
        ),
        KeyBinding::new(
            local_binding(Id::ToolPrev),
            PrevTool,
            Some(TOOL_DIRECTORY_CONTEXT),
        ),
        KeyBinding::new(
            local_binding(Id::ToolFirst),
            FirstTool,
            Some(TOOL_DIRECTORY_CONTEXT),
        ),
        KeyBinding::new(
            local_binding(Id::ToolLast),
            LastTool,
            Some(TOOL_DIRECTORY_CONTEXT),
        ),
        KeyBinding::new("ctrl-a", SelectReaderBody, Some(READER_BODY_CONTEXT)),
        KeyBinding::new("ctrl-c", CopyReaderText, Some(READER_BODY_CONTEXT)),
        KeyBinding::new("ctrl-c", CopyReaderText, Some(READER_HEADER_CONTEXT)),
        KeyBinding::new(
            "tab",
            NextConfirmationFocus,
            Some(CONFIRMATION_FOCUS_CONTEXT),
        ),
        KeyBinding::new(
            "shift-tab",
            PrevConfirmationFocus,
            Some(CONFIRMATION_FOCUS_CONTEXT),
        ),
    ]);
}

/// 将 GPUI 按键拼写转成面向读者的快捷键形式。
#[must_use]
pub fn display_keys(entry: &Shortcut) -> String {
    entry
        .keys
        .iter()
        .map(|key| display_key(key))
        .collect::<Vec<_>>()
        .join(" / ")
}

fn display_key(key: &str) -> String {
    key.split('-')
        .map(|part| match part {
            "ctrl" => "Ctrl".to_owned(),
            "shift" => "Shift".to_owned(),
            "delete" => "Delete".to_owned(),
            "escape" => "Esc".to_owned(),
            "up" => "↑".to_owned(),
            "down" => "↓".to_owned(),
            "home" => "Home".to_owned(),
            "end" => "End".to_owned(),
            _ => part.to_uppercase(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::{Command, KeyContext, SHORTCUTS, display_keys};

    #[test]
    fn no_duplicate_keys_within_a_scope() {
        let mut used = std::collections::HashSet::new();
        for entry in SHORTCUTS {
            for key in entry.keys {
                assert!(
                    used.insert((entry.context.name(), *key)),
                    "duplicate key {key}"
                );
            }
        }
        for (scope, actions) in [
            (super::AI_CLEANUP_CONTEXT, super::catalog::CLEANUP_ACTIONS),
            (
                super::TOOL_DIRECTORY_CONTEXT,
                super::catalog::TOOL_DIRECTORY_ACTIONS,
            ),
        ] {
            for action in actions {
                let key = super::local_binding(action);
                assert!(used.insert((scope, key)), "duplicate key {key} in {scope}");
            }
        }
    }

    #[test]
    fn platform_key_parser_accepts_the_catalog() {
        for entry in SHORTCUTS {
            for key in entry.keys {
                let _ = entry.command.binding(key, entry.context.predicate());
            }
        }
    }

    #[test]
    fn help_keys_match_platform_bindings_and_action_identity() {
        for (command, expected) in [
            (Command::CommandPalette, "Ctrl+K"),
            (Command::NextMessage, "J / ↓"),
            (Command::PrevMessage, "K / ↑"),
            (Command::DeleteMessage, "Delete"),
            (Command::DismissOverlay, "Esc"),
            (Command::LockApp, "Ctrl+Shift+L"),
            (Command::ToggleDensity, ""),
        ] {
            let entry = SHORTCUTS
                .iter()
                .find(|entry| entry.command == command)
                .unwrap();
            assert_eq!(display_keys(entry), expected);
            for key in entry.keys {
                let binding = command.binding(key, entry.context.predicate());
                assert_eq!(binding.action().name(), command.action().name());
            }
        }
        assert_ne!(KeyContext::TextInput.name(), KeyContext::Workspace.name());
    }
}
