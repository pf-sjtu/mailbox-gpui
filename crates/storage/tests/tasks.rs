//! 待办管理与邮件转待办测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
    SpecialUse, TaskItem, TaskPriority, TaskStatus,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn upserts_lists_completes_and_reopens_tasks() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let task = task_item(account.id, "Submit report");

    store.upsert_task(&task).expect("task upserts");

    let tasks = store.list_tasks(account.id, false).expect("tasks list");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "Submit report");
    assert_eq!(tasks[0].priority, TaskPriority::High);

    store.complete_task(task.id, 2_000).expect("task completes");
    let completed = store.task_by_id(task.id).expect("task reads");
    assert_eq!(completed.status, TaskStatus::Completed);
    assert_eq!(completed.completed_at_epoch_secs, Some(2_000));

    store.reopen_task(task.id).expect("task reopens");
    let reopened = store.task_by_id(task.id).expect("task reads");
    assert_eq!(reopened.status, TaskStatus::Open);
    assert_eq!(reopened.completed_at_epoch_secs, None);
}

#[test]
fn creates_task_from_message_with_backlink() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let folder = seed_folder(&store, account.id);
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: Some("Sender".to_owned()),
            address: "sender@example.com".to_owned(),
        },
        subject: "Invoice follow-up".to_owned(),
        snippet: "Please follow up".to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: None,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let task = store
        .create_task_from_message(message.id, Some(3_000), TaskPriority::Normal)
        .expect("task creates");

    assert_eq!(task.title, "Invoice follow-up");
    assert_eq!(task.source_account_id, Some(account.id));
    assert_eq!(task.source_message_id, Some(message.id));
    assert_eq!(task.due_at_epoch_secs, Some(3_000));
}

fn task_item(account_id: Uuid, title: &str) -> TaskItem {
    TaskItem {
        id: Uuid::new_v4(),
        account_id,
        title: title.to_owned(),
        description: Some("Quarterly report".to_owned()),
        due_at_epoch_secs: Some(1_000),
        reminder_at_epoch_secs: Some(900),
        priority: TaskPriority::High,
        status: TaskStatus::Open,
        completed_at_epoch_secs: None,
        source_account_id: None,
        source_message_id: None,
        rev: 1,
    }
}

fn seed_account(store: &MailboxStore) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account
}

fn seed_folder(store: &MailboxStore, account_id: Uuid) -> Folder {
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&folder).expect("folder inserts");
    folder
}
