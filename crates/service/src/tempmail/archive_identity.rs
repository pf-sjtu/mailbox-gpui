use mailbox_backends::tempmail::TempMailMessage;
use mailbox_core::{AppError, AppResult, MessageEnvelope};
use mailbox_storage::{BlobStore, MailboxStore};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub(super) fn version_from_fields(fields: &[&str]) -> Uuid {
    let mut hash = Sha256::new();
    for field in fields {
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field.as_bytes());
    }
    Uuid::new_v5(&Uuid::NAMESPACE_OID, &hash.finalize())
}

pub(super) fn inbox_version(mail: &TempMailMessage) -> Uuid {
    version_from_fields(&[
        &mail.created_at,
        &mail.source,
        &mail.address,
        &mail.subject,
        &mail.raw,
    ])
}

pub(super) struct LegacyMail {
    pub(super) envelope: MessageEnvelope,
    body: Option<String>,
}

impl LegacyMail {
    pub(super) fn matches_body(&self, blobs: &BlobStore, body: Option<&[u8]>) -> bool {
        match (self.body.as_deref(), body) {
            (Some(reference), Some(body)) => blobs
                .read_complete_bounded(reference, body.len())
                .is_ok_and(|old| old == body),
            (None, None) => true,
            _ => false,
        }
    }
}

pub(super) fn legacy_mail(store: &MailboxStore, legacy_id: Uuid) -> AppResult<Option<LegacyMail>> {
    match store.message_envelope(legacy_id) {
        Ok(envelope) => Ok(Some(LegacyMail {
            envelope,
            body: store.message_body_ref(legacy_id)?,
        })),
        Err(AppError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

/// 仅在能够确认正文相同（或双方都无正文且信封一致）时沿用旧数字 UUID。
pub(super) fn inbox_identity(
    blobs: &BlobStore,
    legacy_id: Uuid,
    legacy: Option<LegacyMail>,
    mail: &TempMailMessage,
) -> (Uuid, bool) {
    if let Some(legacy) = legacy
        && legacy.envelope.subject == mail.subject
        && legacy.envelope.from == super::parse_from_address(&mail.source)
        && legacy.matches_body(blobs, (!mail.raw.is_empty()).then_some(mail.raw.as_bytes()))
    {
        return (legacy_id, legacy.body.is_some());
    }
    (
        Uuid::new_v5(&legacy_id, inbox_version(mail).as_bytes()),
        false,
    )
}
