use super::archive_identity::{LegacyMail, version_from_fields};
use super::{
    parse_temp_created_at_epoch, parse_temp_mail_body, strip_simple_html, temp_mail_sent_message_id,
};
use mailbox_backends::tempmail::TempMailSentMessage;
use mailbox_core::{AppError, AppResult, EmailAddress, MessageEnvelope};
use mailbox_storage::{BlobStore, MailboxStore};
use uuid::Uuid;

pub(super) fn version(mail: &TempMailSentMessage) -> Uuid {
    version_from_fields(&[
        mail.created_at.trim(),
        &mail.to_mail,
        mail.to_name.as_deref().unwrap_or_default(),
        &mail.subject,
        if mail.is_html.unwrap_or(false) {
            "html"
        } else {
            "plain"
        },
        mail.content.as_deref().unwrap_or_default(),
    ])
}

fn subject(mail: &TempMailSentMessage) -> &str {
    if mail.subject.trim().is_empty() {
        "(无主题)"
    } else {
        &mail.subject
    }
}

fn formatted_body(mail: &TempMailSentMessage) -> Option<String> {
    let content = mail
        .content
        .as_deref()
        .filter(|content| !content.is_empty())?;
    let kind = if mail.is_html.unwrap_or(false) {
        "html"
    } else {
        "plain"
    };
    Some(format!(
        "Content-Type: text/{kind}; charset=utf-8\r\n\r\n{content}"
    ))
}

fn matches_legacy(
    blobs: &BlobStore,
    legacy: &LegacyMail,
    account_email: &str,
    mail: &TempMailSentMessage,
    body: Option<&str>,
) -> bool {
    legacy.envelope.subject == subject(mail)
        && legacy
            .envelope
            .from
            .address
            .eq_ignore_ascii_case(account_email)
        && legacy.envelope.date_epoch == parse_temp_created_at_epoch(&mail.created_at)
        && legacy.matches_body(blobs, body.map(str::as_bytes))
}

pub(super) fn matches_legacy_checkpoint(
    blobs: &BlobStore,
    legacy: &LegacyMail,
    account_email: &str,
    mail: &TempMailSentMessage,
) -> bool {
    formatted_body(mail)
        .is_some_and(|body| matches_legacy(blobs, legacy, account_email, mail, Some(&body)))
}

pub(super) struct SentArchiveTarget<'a> {
    pub(super) account_id: Uuid,
    pub(super) folder_id: Uuid,
    pub(super) temp_address_id: Uuid,
    pub(super) account_email: &'a str,
}

impl SentArchiveTarget<'_> {
    pub(super) fn legacy_id(&self, remote_id: i64) -> Uuid {
        temp_mail_sent_message_id(self.account_id, self.temp_address_id, remote_id)
    }

    pub(super) fn prepare(
        &self,
        blobs: &BlobStore,
        mail: &TempMailSentMessage,
        legacy: Option<&LegacyMail>,
    ) -> AppResult<PreparedSentArchive> {
        let body = formatted_body(mail);
        let same_legacy = legacy.is_some_and(|legacy| {
            matches_legacy(blobs, legacy, self.account_email, mail, body.as_deref())
        });
        let legacy_id = self.legacy_id(mail.id);
        let id = if same_legacy {
            legacy_id
        } else {
            Uuid::new_v5(&legacy_id, version(mail).as_bytes())
        };
        let content = mail.content.as_deref().unwrap_or_default();
        let text = if mail.is_html.unwrap_or(false) {
            strip_simple_html(content)
        } else {
            let (text, _) = parse_temp_mail_body(content);
            if text.is_empty() {
                content.to_owned()
            } else {
                text
            }
        };
        let snippet = if text.trim().is_empty() {
            subject(mail)
        } else {
            &text
        };
        let envelope = MessageEnvelope {
            id,
            account_id: self.account_id,
            folder_id: self.folder_id,
            from: EmailAddress {
                display_name: None,
                address: self.account_email.to_owned(),
            },
            subject: subject(mail).to_owned(),
            snippet: snippet.chars().take(220).collect(),
            seen: true,
            flagged: false,
            pinned: false,
            has_attachment: false,
            date_epoch: parse_temp_created_at_epoch(&mail.created_at),
            thread_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            snoozed_until_epoch: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            is_vip: false,
        };
        let body_ref = body
            .filter(|_| !same_legacy)
            .map(|body| blobs.put_message_body(id, body.as_bytes()))
            .transpose()?;
        Ok(PreparedSentArchive { envelope, body_ref })
    }
}

pub(super) struct PreparedSentArchive {
    pub(super) envelope: MessageEnvelope,
    body_ref: Option<String>,
}

impl PreparedSentArchive {
    pub(super) fn commit(self, store: &MailboxStore) -> AppResult<bool> {
        let inserted = match store.message_envelope(self.envelope.id) {
            Ok(_) => false,
            Err(AppError::NotFound { .. }) => {
                store.insert_message_envelope(&self.envelope)?;
                true
            }
            Err(error) => return Err(error),
        };
        if let Some(body_ref) = self.body_ref
            && store.message_body_ref(self.envelope.id)?.is_none()
        {
            store.set_message_body_ref(self.envelope.id, &body_ref)?;
        }
        Ok(inserted)
    }
}
