//! B4 场景的数据库布置和既有菜单约定。
use crate::{actions::catalog::ActionId as Id, harness::Scenario, views::Shell};

pub(in crate::harness) fn seed(
    store: &mailbox_service::ui_harness::MailboxStore,
    scenario: Scenario,
    primary: uuid::Uuid,
    secondary: uuid::Uuid,
) -> mailbox_core::AppResult<()> {
    let id = match scenario.id.trim_end_matches("-dark") {
        "b4-contact-menu" => "workspace-contacts",
        "b4-task-menu" => "workspace-tasks",
        "b4-cleanup-menu" => {
            let scenario = Scenario {
                id: "b3-ai-main",
                ..scenario
            };
            return crate::harness::b3::seed(store, scenario, primary, secondary);
        }
        "b4-label-menu" => {
            return store.replace_message_labels(
                crate::harness::fixtures::MARKETING,
                &["待复核".to_owned()],
            );
        }
        "empty-trash-local" => {
            use crate::harness::fixtures::{MARKETING, PLAIN_MAIL, REMOTE, TRASH};
            store.upsert_folder_local_meta(&mailbox_core::FolderLocalMeta {
                folder_id: TRASH,
                local_only: true,
                ..mailbox_core::FolderLocalMeta::default()
            })?;
            let folder = store.folder_by_id(TRASH)?;
            store
                .set_user_empty_folder_role(&folder, Some((mailbox_core::SpecialUse::Trash, 0)))?;
            for id in [MARKETING, PLAIN_MAIL, REMOTE] {
                store.copy_message_to_folder(id, uuid::Uuid::new_v4(), TRASH)?;
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    crate::harness::audit::seed_workspaces(store, Scenario { id, ..scenario }, primary, secondary)
}

pub(in crate::harness) fn verify_legacy_menu(scenario: &str, shell: &Shell) -> bool {
    let ids: &[Id] = match scenario.trim_end_matches("-dark") {
        "menu-folder" => &[
            Id::MarkFolderRead,
            Id::NewSubfolder,
            Id::RenameFolder,
            Id::DeleteFolder,
        ],
        "menu-reader" => &[Id::CopyText, Id::SelectBody],
        "menu-reader-link" => &[Id::CopyText, Id::SelectBody, Id::CopyLink],
        "menu-attachment" => &[Id::OpenAttachment, Id::SaveAttachmentAs, Id::SaveAttachment],
        "menu-reader-address" => &[Id::CopyAddress, Id::WriteAddress, Id::SaveContact],
        "menu-row" | "menu-row-multi" | "menu-row-cross-account" => &[
            Id::OpenMail,
            Id::Reply,
            Id::ReplyAll,
            Id::Forward,
            Id::MarkRead,
            Id::AddStar,
            Id::Snooze,
            Id::Move,
            Id::Archive,
            Id::Label,
            Id::DeleteMail,
        ],
        _ => return true,
    };
    let Some((title, items)) = shell.harness_menu_signature() else {
        return false;
    };
    let valid = items.len() == ids.len()
        && ids.iter().zip(&items).all(|(id, (label, _))| {
            let alternate = match id {
                Id::MarkRead => Some(Id::MarkUnread),
                Id::AddStar => Some(Id::RemoveStar),
                _ => None,
            };
            *label == id.spec().label(shell.i18n)
                || alternate.is_some_and(|id| *label == id.spec().label(shell.i18n))
        });
    if valid {
        println!("UI_B4_MENU {scenario} {title:?} {items:?}");
    } else {
        eprintln!("UI_ERROR {scenario} 菜单迁移后与矩阵不符: {items:?}");
    }
    valid
}
