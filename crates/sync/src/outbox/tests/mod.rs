#![allow(clippy::wildcard_imports)]
mod plan;
mod replay;

#[allow(unused_imports)]
use super::*;

use async_trait::async_trait;
use mailbox_backends::{
    AppendReceipt, BackendCapabilities, BackendFeatureSet, FlagCapability, FolderCapability,
    MailBackend, MoveCapability, MoveReceipt, OutboundMessage, PushCapability, SendCapability,
    SendReceipt,
};
use mailbox_core::{
    Account, AccountStatus, AppResult, AuthType, OutboxOperation, OutboxOperationKind,
    OutboxOperationStatus, ProtocolKind,
};
use mailbox_core::{Folder, FolderId, MessageEnvelope, MessageId};
use mailbox_storage::MailboxStore;
use std::sync::Mutex;
use uuid::Uuid;

fn outbox_operation(account_id: Uuid, kind: OutboxOperationKind) -> OutboxOperation {
    OutboxOperation {
        id: Uuid::new_v4(),
        account_id,
        kind,
        payload_json: "{}".to_owned(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    }
}

fn op_with_payload(
    account_id: Uuid,
    kind: OutboxOperationKind,
    payload: &serde_json::Value,
) -> OutboxOperation {
    OutboxOperation {
        id: Uuid::new_v4(),
        account_id,
        kind,
        payload_json: payload.to_string(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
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

#[derive(Default)]
struct RecordingBackend {
    moved: Mutex<Vec<(MessageId, FolderId)>>,
    flagged: Mutex<Vec<MessageId>>,
}

#[async_trait]
impl MailBackend for RecordingBackend {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            protocol: ProtocolKind::ImapSmtp,
            features: BackendFeatureSet {
                folders: FolderCapability::Server,
                flags: FlagCapability::Server,
                move_messages: MoveCapability::Native,
                push: PushCapability::Poll,
                send: SendCapability::Smtp,
            },
        }
    }
    async fn list_folders(&self) -> AppResult<Vec<Folder>> {
        Ok(Vec::new())
    }
    async fn fetch_envelopes(
        &self,
        _folder_id: FolderId,
        _page: u32,
        _page_size: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        Ok(Vec::new())
    }
    async fn fetch_message_body(&self, _message_id: MessageId) -> AppResult<Vec<u8>> {
        Ok(Vec::new())
    }
    async fn set_flags(
        &self,
        message_id: MessageId,
        _patch: mailbox_backends::FlagPatch,
    ) -> AppResult<()> {
        self.flagged.lock().unwrap().push(message_id);
        Ok(())
    }
    async fn append_message(
        &self,
        folder_id: FolderId,
        _message: OutboundMessage,
    ) -> AppResult<AppendReceipt> {
        Ok(AppendReceipt {
            folder_id,
            uid: None,
        })
    }
    async fn move_message(
        &self,
        message_id: MessageId,
        target_folder_id: FolderId,
    ) -> AppResult<MoveReceipt> {
        self.moved
            .lock()
            .unwrap()
            .push((message_id, target_folder_id));
        Ok(MoveReceipt {
            message_id,
            target_folder_id,
            new_uid: None,
        })
    }
    async fn send_message(&self, _draft: OutboundMessage) -> AppResult<SendReceipt> {
        Ok(SendReceipt {
            message_id: String::new(),
        })
    }
}

struct SingleBackendResolver(Arc<RecordingBackend>);
impl BackendResolver for SingleBackendResolver {
    fn backend_for(&self, _account_id: Uuid) -> Option<Arc<dyn MailBackend>> {
        Some(self.0.clone())
    }
}
