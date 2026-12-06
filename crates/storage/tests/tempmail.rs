//! 临时邮箱（16）存储层测试：本地地址登记 CRUD。

use mailbox_core::TempMailLocalAddress;
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn temp_address_crud_and_unique_address() {
    let store = MailboxStore::open(":memory:").expect("opens");
    let first = TempMailLocalAddress {
        id: Uuid::new_v4(),
        address: "abc123@temp.example.com".to_owned(),
        domain: "temp.example.com".to_owned(),
        remote_id: Some(42),
        label: Some("注册用".to_owned()),
        created_epoch_secs: 1_000,
    };
    let second = TempMailLocalAddress {
        id: Uuid::new_v4(),
        address: "xyz789@temp.example.com".to_owned(),
        domain: "temp.example.com".to_owned(),
        remote_id: None,
        label: None,
        created_epoch_secs: 2_000,
    };
    store.upsert_temp_address(&first).expect("first inserts");
    store.upsert_temp_address(&second).expect("second inserts");

    let listed = store.list_temp_addresses().expect("list");
    assert_eq!(listed.len(), 2);
    // 按创建时间倒序：second 在前。
    assert_eq!(listed[0].id, second.id);
    assert_eq!(listed[1], first);

    // 同地址 upsert 走 ON CONFLICT(address)，更新 label/remote_id，不新增行。
    let relabel = TempMailLocalAddress {
        id: Uuid::new_v4(),
        label: Some("改名".to_owned()),
        ..first.clone()
    };
    store.upsert_temp_address(&relabel).expect("relabel");
    let listed = store.list_temp_addresses().expect("list");
    assert_eq!(listed.len(), 2);

    assert!(store.delete_temp_address(first.id).expect("delete"));
    assert!(!store.delete_temp_address(first.id).expect("idempotent"));
    assert_eq!(store.list_temp_addresses().expect("list").len(), 1);
}
