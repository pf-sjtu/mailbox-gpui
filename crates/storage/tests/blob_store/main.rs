#![allow(clippy::wildcard_imports)]
//! 正文与附件 blob 存储测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
};
use mailbox_storage::{BlobStore, MailboxStore};
use uuid::Uuid;

fn account() -> Account {
    Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    }
}

mod part1;
mod part2;
