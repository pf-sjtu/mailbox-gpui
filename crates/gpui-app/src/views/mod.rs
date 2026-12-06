//! GPUI 工作区路由及 Wave 3 视图接入点。

mod agent_confirmation;
mod appearance;
mod command_palette;
mod compose;
mod compose_actions;
mod compose_footer;
mod compose_options;
mod compose_session;
mod compose_widgets;
mod context_actions;
mod drag_mail;
mod drag_rules;
mod folder_actions;
mod folder_tree;
#[cfg(feature = "ui-harness")]
mod harness_b1;
#[cfg(feature = "ui-harness")]
#[path = "../harness/b3_shell.rs"]
mod harness_b3;
#[cfg(feature = "ui-harness")]
pub(crate) mod harness_contracts;
pub(crate) mod icons;
mod mail_search;
mod message_labels;
mod message_list;
mod message_row;
mod move_feedback;
mod operations;
mod outbox_actions;
mod outbox_detail;
pub(crate) mod outbox_rules;
mod outbox_view;
mod overlays;
mod reader;
mod reader_ai;
mod reader_cards;
mod reader_context;
mod reader_toolbar;
mod reader_tools;
mod reader_widgets;
mod remote_view;
pub mod settings;
mod shell;
mod shell_chrome;
mod shell_data;
mod shell_layout;
mod shell_security;
mod shell_tools;
mod sidebar;
pub(crate) mod ui;
pub mod workspaces;

pub use shell::Shell;

use crate::i18n::{I18n, Locale};

/// 主壳向子视图同步的轻量账户摘要。
#[derive(Clone, Debug)]
pub struct AccountSummary {
    /// 账户唯一标识。
    pub account_id: String,
    /// 显示名称。
    pub display_name: String,
    /// 邮箱地址。
    pub email: String,
    /// 协议（imap / pop3 / ews / jmap）。
    pub protocol: String,
    /// 认证方式。
    pub auth_type: String,
    /// 当前状态。
    pub status: String,
    /// 是否策略只读。
    pub policy_read_only: bool,
    /// 是否仅收信。
    pub receive_only: bool,
}

impl From<&mailbox_service::dtos::AccountDto> for AccountSummary {
    fn from(dto: &mailbox_service::dtos::AccountDto) -> Self {
        Self {
            account_id: dto.account_id.clone(),
            display_name: dto.display_name.clone(),
            email: dto.email.clone(),
            protocol: dto.protocol.clone(),
            auth_type: dto.auth_type.clone(),
            status: dto.status.clone(),
            policy_read_only: dto.policy_read_only,
            receive_only: dto.receive_only,
        }
    }
}

/// 顶级工作区。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WorkspaceRoute {
    /// 邮件。
    #[default]
    Mail,
    /// 临时邮箱。
    TempMail,
    /// 规则中心。
    Rules,
    /// AI 分诊与清理。
    AiCenter,
    /// 联系人。
    Contacts,
    /// 待办。
    Tasks,
    /// 工具目录。
    Tools,
    /// 邮件活动。
    MailActivity,
    /// 退订助手。
    Unsubscribe,
    /// 设置目录。
    SettingsHome,
    /// 指定的设置页。
    Settings(SettingsTab),
}

impl WorkspaceRoute {
    /// 工作区导航顺序。
    pub const ALL: [Self; 10] = [
        Self::Mail,
        Self::Tools,
        Self::TempMail,
        Self::Rules,
        Self::AiCenter,
        Self::Contacts,
        Self::Tasks,
        Self::MailActivity,
        Self::Unsubscribe,
        Self::Settings(SettingsTab::Accounts),
    ];

    /// 本地化工作区名称。
    #[must_use]
    pub fn label(self, i18n: I18n) -> &'static str {
        match self {
            Self::Mail => tr(i18n, "邮件", "Mail"),
            Self::TempMail => tr(i18n, "临时邮箱", "Temporary mail"),
            Self::Rules => tr(i18n, "规则中心", "Rules"),
            Self::AiCenter => tr(i18n, "AI 分诊与清理", "AI triage and cleanup"),
            Self::Contacts => tr(i18n, "联系人", "Contacts"),
            Self::Tasks => tr(i18n, "待办", "Tasks"),
            Self::Tools => tr(i18n, "工具", "Tools"),
            Self::MailActivity => tr(i18n, "邮件活动", "Mail activity"),
            Self::Unsubscribe => tr(i18n, "退订助手", "Unsubscribe assistant"),
            Self::SettingsHome | Self::Settings(_) => tr(i18n, "设置", "Settings"),
        }
    }

    pub(super) fn is_settings(self) -> bool {
        matches!(self, Self::SettingsHome | Self::Settings(_))
    }
}

/// 设置工作区标签。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsTab {
    /// 账户。
    Accounts,
    /// 同步。
    Sync,
    /// 通知。
    Notifications,
    /// 签名。
    Signatures,
    /// 安全。
    Security,
    /// 外观。
    Appearance,
    /// AI。
    Ai,
    /// AI 接口与技能。
    Agents,
    /// 临时邮箱。
    TempMail,
    /// 统计。
    Stats,
    /// 退订。
    Unsubscribe,
}

impl SettingsTab {
    pub(super) fn route(self) -> WorkspaceRoute {
        match self {
            Self::Stats => WorkspaceRoute::MailActivity,
            Self::Unsubscribe => WorkspaceRoute::Unsubscribe,
            _ => WorkspaceRoute::Settings(self),
        }
    }
    /// 设置页导航顺序。
    pub const ALL: [Self; 11] = [
        Self::Accounts,
        Self::Sync,
        Self::Notifications,
        Self::Signatures,
        Self::Security,
        Self::Appearance,
        Self::Ai,
        Self::Agents,
        Self::TempMail,
        Self::Stats,
        Self::Unsubscribe,
    ];

    /// 本地化设置名称。
    #[must_use]
    pub fn label(self, i18n: I18n) -> &'static str {
        let (zh, en) = match self {
            Self::Accounts => ("账户", "Accounts"),
            Self::Sync => ("同步", "Sync"),
            Self::Notifications => ("通知", "Notifications"),
            Self::Signatures => ("签名", "Signatures"),
            Self::Security => ("安全", "Security"),
            Self::Appearance => ("外观", "Appearance"),
            Self::Ai => ("AI", "AI"),
            Self::Agents => return i18n.get("agent.tab").unwrap_or("Agents & skills"),
            Self::TempMail => ("临时邮箱", "Temporary mail"),
            Self::Stats => ("统计", "Statistics"),
            Self::Unsubscribe => ("退订", "Unsubscribe"),
        };
        tr(i18n, zh, en)
    }
}

pub(crate) fn tr(i18n: I18n, zh: &'static str, en: &'static str) -> &'static str {
    if i18n.locale() == Locale::ZhCn {
        zh
    } else {
        en
    }
}

/// 三栏标识。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pane {
    /// 导航侧栏。
    Sidebar,
    /// 邮件列表。
    List,
    /// 阅读器。
    Reader,
}

/// 三栏布局及窄屏选中栏。
pub struct Layout {
    widths: [f32; 2],
    collapsed: [bool; 3],
    /// 窄屏当前可见栏。
    pub narrow: Pane,
    /// 后端移动导航偏好。
    pub mobile_navigation: String,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            widths: [284., 420.],
            collapsed: [false; 3],
            narrow: Pane::List,
            mobile_navigation: "tabs".to_owned(),
        }
    }
}

impl Layout {
    /// 0 为窄屏，1 为中屏，2 为宽屏。
    #[must_use]
    pub fn breakpoint(width: f32) -> u8 {
        u8::from(width >= 900.) + u8::from(width >= 1200.)
    }

    /// 固定区宽度，阅读器使用剩余空间。
    #[must_use]
    pub fn width(&self, pane: Pane) -> f32 {
        self.widths.get(pane as usize).copied().unwrap_or_default()
    }

    /// 按可读范围调整栏宽。
    pub fn resize(&mut self, pane: Pane, width: f32) {
        match pane {
            Pane::Sidebar => self.widths[0] = width.clamp(200., 360.),
            Pane::List => self.widths[1] = width.clamp(280., 560.),
            Pane::Reader => {}
        }
    }

    /// 查询是否折叠。
    #[must_use]
    pub const fn collapsed(&self, pane: Pane) -> bool {
        self.collapsed[pane as usize]
    }

    /// 切换折叠且始终保留列表、阅读器至少之一。
    pub fn toggle(&mut self, pane: Pane) {
        self.collapsed[pane as usize] = !self.collapsed(pane);
        if self.collapsed(Pane::List) && self.collapsed(Pane::Reader) {
            self.collapsed[if pane == Pane::List {
                Pane::Reader
            } else {
                Pane::List
            } as usize] = false;
        }
    }

    pub(crate) fn load(&mut self, dto: &mailbox_core::LayoutPreferenceDto) {
        self.collapsed = [
            dto.sidebar_collapsed,
            dto.list_collapsed,
            dto.reader_collapsed && !dto.list_collapsed,
        ];
        self.mobile_navigation.clone_from(&dto.mobile_navigation);
    }

    pub(crate) fn preference(&self) -> mailbox_core::LayoutPreferenceDto {
        mailbox_core::LayoutPreferenceDto {
            sidebar_collapsed: self.collapsed(Pane::Sidebar),
            list_collapsed: self.collapsed(Pane::List),
            reader_collapsed: self.collapsed(Pane::Reader),
            mobile_navigation: self.mobile_navigation.clone(),
        }
    }
}
