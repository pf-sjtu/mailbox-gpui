//! 后端 trait 契约测试。

use async_trait::async_trait;
use mailbox_backends::{
    AppendReceipt, BackendCapabilities, BackendFeatureSet, FlagCapability, FlagPatch,
    FolderCapability, MailBackend, MoveCapability, MoveReceipt, OutboundMessage, PushCapability,
    SendCapability, SendReceipt, expand_bulk_single_recipient,
};
use mailbox_core::{AppResult, EmailAddress, Folder, FolderId, MessageEnvelope, MessageId};
use mailbox_core::{ProtocolKind, SpecialUse};
use uuid::Uuid;

#[tokio::test]
async fn backend_trait_covers_core_mail_operations() {
    let backend = ContractBackend;
    let folder_id = Uuid::new_v4();
    let message_id = Uuid::new_v4();
    let target_folder_id = Uuid::new_v4();

    assert_eq!(backend.list_folders().await.expect("folders list").len(), 1);
    assert_eq!(
        backend
            .fetch_envelopes(folder_id, 0, 50)
            .await
            .expect("envelopes fetch")
            .len(),
        1
    );
    backend
        .set_flags(
            message_id,
            FlagPatch {
                seen: Some(true),
                flagged: Some(false),
                custom_keywords: vec!["$Junk".to_owned()],
                remove_custom_keywords: vec![],
            },
        )
        .await
        .expect("flags set");
    assert_eq!(
        backend
            .append_message(folder_id, outbound_message())
            .await
            .expect("message appends")
            .folder_id,
        folder_id
    );
    assert_eq!(
        backend
            .move_message(message_id, target_folder_id)
            .await
            .expect("message moves")
            .target_folder_id,
        target_folder_id
    );
    assert_eq!(
        backend
            .send_message(outbound_message())
            .await
            .expect("message sends")
            .message_id,
        "<sent@example.com>"
    );
}

#[test]
fn bulk_single_recipient_expansion_hides_other_recipients() {
    let mut draft = outbound_message();
    draft.cc = vec![EmailAddress {
        display_name: Some("Bob".to_owned()),
        address: "bob@example.com".to_owned(),
    }];
    draft.bcc = vec![EmailAddress {
        display_name: Some("Carol".to_owned()),
        address: "carol@example.com".to_owned(),
    }];

    let expanded = expand_bulk_single_recipient(&draft);

    assert_eq!(expanded.len(), 3);
    assert_eq!(expanded[0].to[0].address, "alice@example.com");
    assert_eq!(expanded[1].to[0].address, "bob@example.com");
    assert_eq!(expanded[2].to[0].address, "carol@example.com");
    for item in expanded {
        assert_eq!(item.to.len(), 1);
        assert!(item.cc.is_empty());
        assert!(item.bcc.is_empty());
    }
}

struct ContractBackend;

#[async_trait]
impl MailBackend for ContractBackend {
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            protocol: ProtocolKind::ImapSmtp,
            features: BackendFeatureSet {
                folders: FolderCapability::Server,
                flags: FlagCapability::Server,
                move_messages: MoveCapability::Native,
                push: PushCapability::Realtime,
                send: SendCapability::Smtp,
            },
        }
    }

    async fn list_folders(&self) -> AppResult<Vec<Folder>> {
        Ok(vec![Folder {
            id: Uuid::new_v4(),
            account_id: Uuid::new_v4(),
            name: "Inbox".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        }])
    }

    async fn fetch_envelopes(
        &self,
        folder_id: FolderId,
        _page: u32,
        _page_size: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        Ok(vec![MessageEnvelope {
            id: Uuid::new_v4(),
            account_id: Uuid::new_v4(),
            folder_id,
            from: EmailAddress {
                display_name: Some("Alice".to_owned()),
                address: "alice@example.com".to_owned(),
            },
            subject: "Hello".to_owned(),
            snippet: "body".to_owned(),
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
        }])
    }

    async fn fetch_message_body(&self, _message_id: MessageId) -> AppResult<Vec<u8>> {
        Ok(b"body".to_vec())
    }

    async fn set_flags(&self, _message_id: MessageId, _patch: FlagPatch) -> AppResult<()> {
        Ok(())
    }

    async fn append_message(
        &self,
        folder_id: FolderId,
        _message: OutboundMessage,
    ) -> AppResult<AppendReceipt> {
        Ok(AppendReceipt {
            folder_id,
            uid: Some(1),
        })
    }

    async fn move_message(
        &self,
        message_id: MessageId,
        target_folder_id: FolderId,
    ) -> AppResult<MoveReceipt> {
        Ok(MoveReceipt {
            message_id,
            target_folder_id,
            new_uid: Some(2),
        })
    }

    async fn send_message(&self, _draft: OutboundMessage) -> AppResult<SendReceipt> {
        Ok(SendReceipt {
            message_id: "<sent@example.com>".to_owned(),
        })
    }
}

fn outbound_message() -> OutboundMessage {
    OutboundMessage {
        from: EmailAddress {
            display_name: Some("User".to_owned()),
            address: "user@example.com".to_owned(),
        },
        to: vec![EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Hello".to_owned(),
        text_body: "body".to_owned(),
        html_body: None,
        attachments: Vec::new(),
        request_read_receipt: false,
        extra_headers: Vec::new(),
    }
}
