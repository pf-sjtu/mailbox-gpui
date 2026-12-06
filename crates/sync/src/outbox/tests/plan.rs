use super::*;
use crate::outbox::*;

#[test]
fn plans_move_and_setflags_actions() {
    let account = Uuid::new_v4();
    let message = Uuid::new_v4();
    let folder = Uuid::new_v4();
    let move_op = op_with_payload(
        account,
        OutboxOperationKind::Move,
        &serde_json::json!({"message_id": message, "target_folder_id": folder}),
    );
    assert_eq!(
        plan_outbox_action(&move_op).unwrap(),
        PlannedOutboxAction::Move {
            message_id: message,
            target_folder_id: folder
        }
    );
    let copy_id = Uuid::new_v4();
    let copy_op = op_with_payload(
        account,
        OutboxOperationKind::Copy,
        &serde_json::json!({
            "source_message_id": message,
            "target_folder_id": folder,
            "new_message_id": copy_id
        }),
    );
    assert_eq!(
        plan_outbox_action(&copy_op).unwrap(),
        PlannedOutboxAction::Copy {
            source_message_id: message,
            target_folder_id: folder,
            new_message_id: Some(copy_id)
        }
    );
    let flag_op = op_with_payload(
        account,
        OutboxOperationKind::SetFlags,
        &serde_json::json!({
            "message_id": message,
            "add_keywords": ["$Seen", "junk"],
            "remove_keywords": ["$Flagged"]
        }),
    );
    let PlannedOutboxAction::SetFlags { patch, .. } = plan_outbox_action(&flag_op).unwrap() else {
        panic!("expected setflags");
    };
    assert_eq!(patch.seen, Some(true));
    assert_eq!(patch.flagged, Some(false));
    assert_eq!(patch.custom_keywords, vec!["junk".to_owned()]);
    assert!(patch.remove_custom_keywords.is_empty());
    let labels = op_with_payload(
        account,
        OutboxOperationKind::SetFlags,
        &serde_json::json!({
            "message_id": message,
            "add_labels": ["later", "receipt"]
        }),
    );
    let PlannedOutboxAction::SetFlags { patch, .. } = plan_outbox_action(&labels).unwrap() else {
        panic!("expected setflags from add_labels");
    };
    assert_eq!(
        patch.custom_keywords,
        vec!["later".to_owned(), "receipt".to_owned()]
    );
    let not_junk = op_with_payload(
        account,
        OutboxOperationKind::SetFlags,
        &serde_json::json!({
            "message_id": message,
            "add_keywords": ["$NotJunk"],
            "remove_keywords": ["$Junk"]
        }),
    );
    let PlannedOutboxAction::SetFlags { patch, .. } = plan_outbox_action(&not_junk).unwrap() else {
        panic!("expected setflags");
    };
    assert_eq!(patch.custom_keywords, vec!["$NotJunk".to_owned()]);
    assert_eq!(patch.remove_custom_keywords, vec!["$Junk".to_owned()]);
}

#[test]
fn plans_setflags_from_boolean_payload() {
    // UI/批量主路径写布尔 seen/flagged（非 keyword），必须能正确解析。
    let op = op_with_payload(
        Uuid::new_v4(),
        OutboxOperationKind::SetFlags,
        &serde_json::json!({"message_id": Uuid::new_v4(), "seen": true, "flagged": false}),
    );
    let PlannedOutboxAction::SetFlags { patch, .. } = plan_outbox_action(&op).unwrap() else {
        panic!("expected setflags");
    };
    assert_eq!(patch.seen, Some(true));
    assert_eq!(patch.flagged, Some(false));
    assert!(patch.custom_keywords.is_empty());
}

#[test]
fn plans_folder_actions() {
    let account = Uuid::new_v4();
    let rename = op_with_payload(
        account,
        OutboxOperationKind::RenameFolder,
        &serde_json::json!({"folder_id": Uuid::new_v4(), "from": "A", "to": "B"}),
    );
    assert_eq!(
        plan_outbox_action(&rename).unwrap(),
        PlannedOutboxAction::RenameFolder {
            from: "A".to_owned(),
            to: "B".to_owned()
        }
    );
    let move_folder = op_with_payload(
        account,
        OutboxOperationKind::MoveFolder,
        &serde_json::json!({
            "remote_folder_id": "FID1",
            "to_parent_kind": "folder",
            "to_parent_remote_id": "PARENT"
        }),
    );
    assert_eq!(
        plan_outbox_action(&move_folder).unwrap(),
        PlannedOutboxAction::MoveFolder {
            remote_folder_id: "FID1".to_owned(),
            to_parent_kind: "folder".to_owned(),
            to_parent_remote_id: Some("PARENT".to_owned()),
        }
    );
    let subscribe = op_with_payload(
        account,
        OutboxOperationKind::SetFolderSubscription,
        &serde_json::json!({"path": "Lists", "subscribed": false}),
    );
    assert_eq!(
        plan_outbox_action(&subscribe).unwrap(),
        PlannedOutboxAction::SetFolderSubscription {
            path: "Lists".to_owned(),
            subscribed: false,
        }
    );
}

#[test]
fn plans_delete_action_with_remote_coordinates() {
    let account = Uuid::new_v4();
    let message = Uuid::new_v4();
    let op = op_with_payload(
        account,
        OutboxOperationKind::Delete,
        &serde_json::json!({
            "message_id": message,
            "mailbox_path": "Junk",
            "uid": 42,
            "ews_item_id": "AAMk"
        }),
    );
    assert_eq!(
        plan_outbox_action(&op).unwrap(),
        PlannedOutboxAction::Delete {
            message_id: message,
            mailbox_path: Some("Junk".to_owned()),
            uid: Some(42),
            ews_item_id: Some("AAMk".to_owned()),
        }
    );
}
