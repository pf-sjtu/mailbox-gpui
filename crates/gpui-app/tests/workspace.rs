//! 原生邮件工作区的状态和路由契约。

use mailbox_core::{Folder, SpecialUse};
use mailbox_gpui::{
    state::{Generation, MailQuery, QuickFilter, folder_presentation::present},
    views::{Layout, Pane, SettingsTab, WorkspaceRoute},
};
use uuid::Uuid;

#[test]
fn lock_or_switch_rejects_previous_result() {
    let mut generation = Generation::default();
    let reading = generation.advance();
    assert!(generation.accepts(reading));
    generation.advance();
    assert!(!generation.accepts(reading));
}

#[test]
fn search_preserves_advanced_syntax_and_filters() {
    let mut query = MailQuery::default();
    query.submit("  from:alice@example.org subject:\"quarterly report\"  ");
    query.quick = QuickFilter::Attachment;
    assert_eq!(
        query.search_text(),
        Some("from:alice@example.org subject:\"quarterly report\"")
    );
    query.submit(" ");
    assert_eq!(query.search_text(), None);
    assert_eq!(query.quick, QuickFilter::Attachment);
}

#[test]
fn responsive_layout_preserves_an_open_content_pane() {
    let mut layout = Layout::default();
    assert!((layout.width(Pane::Sidebar) - 284.).abs() < f32::EPSILON);
    assert!((layout.width(Pane::List) - 420.).abs() < f32::EPSILON);
    layout.resize(Pane::Sidebar, 500.);
    assert!((layout.width(Pane::Sidebar) - 360.).abs() < f32::EPSILON);
    layout.toggle(Pane::List);
    layout.toggle(Pane::Reader);
    assert!(!layout.collapsed(Pane::List));
    assert!(layout.collapsed(Pane::Reader));
    assert_eq!(Layout::breakpoint(899.), 0);
    assert_eq!(Layout::breakpoint(900.), 1);
    assert_eq!(Layout::breakpoint(1200.), 2);
}

#[test]
fn folder_display_uses_special_names_and_only_disambiguates_duplicate_leaves() {
    let account = Uuid::new_v4();
    let folder = |name: &str, special_use, parent_id| Folder {
        id: Uuid::new_v4(),
        account_id: account,
        name: name.to_owned(),
        path: String::new(),
        special_use,
        subscribed: true,
        parent_id,
    };
    let projects = folder("Projects", None, None);
    let personal = folder("Personal", None, None);
    let folders = [
        folder("Provider Inbox", Some(SpecialUse::Inbox), None),
        folder("Log", None, Some(projects.id)),
        folder("Log", None, Some(personal.id)),
        projects,
        personal,
    ];
    let names = present(&folders, mailbox_gpui::i18n::I18n::default());
    assert_eq!(names[&folders[0].id].name, "收件箱");
    assert_eq!(names[&folders[1].id].parent.as_deref(), Some("Projects"));
    assert_eq!(names[&folders[2].id].parent.as_deref(), Some("Personal"));
}

#[test]
fn appearance_and_agents_are_settings_routes() {
    assert_eq!(SettingsTab::ALL.len(), 11);
    assert!(SettingsTab::ALL.contains(&SettingsTab::Appearance));
    assert!(SettingsTab::ALL.contains(&SettingsTab::Agents));
    assert_ne!(
        WorkspaceRoute::Mail,
        WorkspaceRoute::Settings(SettingsTab::Appearance)
    );
}

#[test]
fn locking_clears_mail_and_label_state() {
    use mailbox_gpui::state::MailState;
    let mut state = MailState::default();
    state.checked.insert("selected".to_owned());
    state.unread.insert("private-folder".to_owned(), 42);
    state
        .labels
        .insert("message".to_owned(), vec!["private-label".to_owned()]);
    state.navigation_error = Some("private address".to_owned());
    state.clear_sensitive();
    assert!(state.checked.is_empty() && state.unread.is_empty() && state.labels.is_empty());
    assert!(state.navigation_error.is_none());
}
