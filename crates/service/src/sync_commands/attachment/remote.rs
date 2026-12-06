//! 远端附件的列表与选择。

use super::{
    AttachmentSaveResult, SaveControl, SaveTarget, StreamError, attachment_tempfile,
    attachment_unavailable, publish_to, save_io, saved_attachment, stream_error,
};
use crate::sync_commands::{
    AsyncImapClient, ResolvedImapCredentials, build_imap_client, load_account,
    load_or_infer_server_config, login_username, resolve_imap_credentials_fresh,
};
use mailbox_backends::ImapRemoteAttachment;
use mailbox_core::{AppError, AppResult, ImapMessageUid, ProtocolKind};
use mailbox_storage::MailboxStore;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, BufWriter, Write},
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

const GRANT_LIFETIME: Duration = Duration::from_mins(20);
const GRANT_CAPACITY: usize = 2048;
const LIST_LIMIT: usize = 256;
static GRANTS: LazyLock<Mutex<GrantRegistry>> =
    LazyLock::new(|| Mutex::new(GrantRegistry::default()));

#[derive(Debug, Clone, PartialEq, Eq)]
struct Location {
    mapping: ImapMessageUid,
    mailbox: String,
}

#[derive(Clone)]
struct Grant {
    location: Arc<Location>,
    part: ImapRemoteAttachment,
}

#[derive(Default)]
struct GrantRegistry {
    grants: VecDeque<(Uuid, Instant, Grant)>,
}

impl GrantRegistry {
    fn insert(&mut self, grant: Grant, now: Instant) -> Uuid {
        let existing = self.grants.iter().position(|(_, expires, existing)| {
            *expires > now && existing.location == grant.location && existing.part == grant.part
        });
        let id = existing
            .and_then(|index| self.grants.remove(index))
            .map_or_else(Uuid::new_v4, |(id, _, _)| id);
        while self.grants.len() >= GRANT_CAPACITY {
            self.grants.pop_front();
        }
        self.grants.push_back((id, now + GRANT_LIFETIME, grant));
        id
    }

    fn get(&mut self, message: Uuid, id: Uuid, now: Instant) -> AppResult<Grant> {
        self.grants.retain(|(_, expires, _)| *expires > now);
        self.grants
            .iter()
            .find(|(stored_id, _, grant)| {
                *stored_id == id && grant.location.mapping.message_id == message
            })
            .map(|(_, _, grant)| grant.clone())
            .ok_or_else(|| {
                AppError::validation(
                    "ATTACHMENT_REMOTE_EXPIRED",
                    "远端附件列表已失效，请刷新附件列表",
                )
            })
    }
}

/// 远端附件请求参数。
#[derive(Deserialize)]
pub struct RemoteAttachmentRequest {
    /// 邮件标识。
    pub message_id: String,
}

/// 远端附件列表。
#[derive(Serialize)]
pub struct RemoteAttachmentList {
    /// `attachments`。
    pub attachments: Vec<RemoteAttachmentDto>,
    /// 是否需要完整。
    pub requires_full: bool,
}

/// 远端附件数据。
#[derive(Serialize)]
pub struct RemoteAttachmentDto {
    /// 远端附件标识。
    pub remote_attachment_id: Uuid,
    /// 文件名。
    pub filename: String,
    /// MIME类型。
    pub mime_type: String,
    /// `encoded`大小。
    pub encoded_size: u32,
}

/// 列出邮件附件。
///
/// # Errors
///
/// 附件标识、应用锁、内容或存取过程无法通过校验时返回结构化业务错误。
pub async fn message_attachment_list(
    request: RemoteAttachmentRequest,
) -> AppResult<RemoteAttachmentList> {
    ensure_unlocked()?;
    let message = parse_message_id(&request.message_id)?;
    let db = crate::database::service()?;
    let Some(location) = db.read(move |store| locate(store, message)).await? else {
        return Ok(RemoteAttachmentList {
            attachments: Vec::new(),
            requires_full: true,
        });
    };
    let _foreground = crate::runtime::acquire_foreground(location.mapping.account_id)
        .await
        .map_err(|_| unavailable())?;
    let connection = prepare_connection(&location).await?;
    let listing = connection
        .client
        .list_remote_attachments_checked(
            &connection.username,
            &connection.credentials.secret,
            &location.mailbox,
            location.mapping.uid,
            connection.credentials.secret_kind,
            location.mapping.uid_validity,
        )
        .await?;
    ensure_unlocked()?;
    let expected = location.clone();
    db.read(move |store| require_current(store, &expected))
        .await?;

    let location = Arc::new(location);
    let now = Instant::now();
    let mut grants = GRANTS.lock().map_err(|_| unavailable())?;
    let requires_full = listing.requires_full || listing.attachments.len() > LIST_LIMIT;
    let attachments = listing
        .attachments
        .into_iter()
        .take(LIST_LIMIT)
        .map(|part| {
            let filename = part.filename.clone();
            let mime_type = part.mime_type.clone();
            let encoded_size = part.encoded_size;
            let remote_attachment_id = grants.insert(
                Grant {
                    location: Arc::clone(&location),
                    part,
                },
                now,
            );
            RemoteAttachmentDto {
                remote_attachment_id,
                filename,
                mime_type,
                encoded_size,
            }
        })
        .collect();
    ensure_unlocked()?;
    Ok(RemoteAttachmentList {
        attachments,
        requires_full,
    })
}

pub(super) async fn save(
    message: &str,
    remote_id: &str,
    control: &Arc<SaveControl>,
    target: SaveTarget,
) -> AppResult<AttachmentSaveResult> {
    save_inner(message, remote_id, control, target).await
}

pub(super) async fn diagnostic_save(
    message: Uuid,
    directory: PathBuf,
    control: &Arc<SaveControl>,
) -> AppResult<AttachmentSaveResult> {
    let listing = message_attachment_list(RemoteAttachmentRequest {
        message_id: message.to_string(),
    })
    .await?;
    if listing.requires_full || listing.attachments.len() != 1 {
        return Err(AppError::validation(
            "DIAGNOSTIC_ATTACHMENT_COUNT",
            "附件诊断要求完整清单中恰有一个附件",
        ));
    }
    save_inner(
        &message.to_string(),
        &listing.attachments[0].remote_attachment_id.to_string(),
        control,
        SaveTarget::Directory(directory),
    )
    .await
}

async fn save_inner(
    message: &str,
    remote_id: &str,
    control: &Arc<SaveControl>,
    target: SaveTarget,
) -> AppResult<AttachmentSaveResult> {
    ensure_unlocked()?;
    control.check().map_err(stream_error)?;
    let message = parse_message_id(message)?;
    let id = Uuid::parse_str(remote_id)
        .map_err(|_| AppError::validation("ATTACHMENT_SELECTOR_INVALID", "远端附件标识无效"))?;
    let grant = GRANTS
        .lock()
        .map_err(|_| unavailable())?
        .get(message, id, Instant::now())?;
    let foreground = tokio::select! {
        biased;
        () = control.changed.notified() => return Err(stream_error(StreamError::Cancelled)),
        result = crate::runtime::acquire_foreground(grant.location.mapping.account_id) => result.map_err(|_| unavailable())?,
    };
    control.check().map_err(stream_error)?;
    let connection = prepare_connection(&grant.location).await?;
    let (target, dir, mut staged) = tokio::task::spawn_blocking(move || {
        let dir = target.directory()?;
        let staged = attachment_tempfile(&dir).map_err(|error| save_io(&error))?;
        Ok::<_, AppError>((target, dir, staged))
    })
    .await
    .map_err(|_| unavailable())??;
    transfer(&connection, &grant, staged.as_file_mut(), control).await?;
    drop(foreground);
    let staged = tokio::task::spawn_blocking(move || {
        staged
            .as_file()
            .sync_all()
            .map_err(|error| save_io(&error))?;
        Ok::<_, AppError>(staged)
    })
    .await
    .map_err(|_| unavailable())??;

    let name = grant.part.filename;
    let control = Arc::clone(control);
    let original = name.clone();
    let path = crate::database::service()?
        .write(move |store| {
            store.publish_imap_attachment(&grant.location.mapping, &grant.location.mailbox, || {
                control.begin_publish().map_err(stream_error)?;
                publish_to(&target, &dir, &original, staged)
            })
        })
        .await?;
    Ok(saved_attachment(&path, &name))
}

async fn transfer(
    connection: &Connection,
    grant: &Grant,
    file: &mut File,
    control: &SaveControl,
) -> AppResult<()> {
    let mut output = RemoteWriter::new(file, control, super::SAVE_LIMIT);
    let current = &grant.location;
    let result = tokio::select! {
        biased;
        () = control.changed.notified() => return Err(stream_error(StreamError::Cancelled)),
        result = connection.client.download_remote_attachment_checked(
            &connection.username, &connection.credentials.secret, &current.mailbox,
            current.mapping.uid, connection.credentials.secret_kind, current.mapping.uid_validity,
            &grant.part, &mut output,
        ) => result,
    };
    if let Some(error) = output.failure.take() {
        return Err(stream_error(error));
    }
    result?;
    output.flush().map_err(|error| save_io(&error))?;
    control.check().map_err(stream_error)
}

struct RemoteWriter<'a> {
    buffer: BufWriter<&'a mut File>,
    control: &'a SaveControl,
    remaining: usize,
    failure: Option<StreamError>,
}

impl<'a> RemoteWriter<'a> {
    fn new(file: &'a mut File, control: &'a SaveControl, limit: usize) -> Self {
        Self {
            buffer: BufWriter::with_capacity(64 * 1024, file),
            control,
            remaining: limit,
            failure: None,
        }
    }
}

impl Write for RemoteWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Err(error) = self.control.check() {
            self.failure = Some(error);
            return Err(io::Error::other("attachment save stopped"));
        }
        if bytes.len() > self.remaining {
            self.failure = Some(StreamError::AttachmentLimit);
            return Err(io::Error::other("attachment save limit exceeded"));
        }
        let written = self.buffer.write(bytes)?;
        self.remaining -= written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.buffer.flush()
    }
}

struct Connection {
    client: AsyncImapClient,
    username: String,
    credentials: ResolvedImapCredentials,
}

async fn prepare_connection(location: &Location) -> AppResult<Connection> {
    ensure_unlocked()?;
    let expected = location.clone();
    let (client, username, account) = crate::database::service()?
        .write(move |store| {
            require_current(store, &expected)?;
            let account_id = expected.mapping.account_id;
            let account = load_account(store, account_id).map_err(|_| unavailable())?;
            let config = load_or_infer_server_config(store, &account).map_err(|_| unavailable())?;
            let client =
                build_imap_client(account_id, &config, store).map_err(|_| unavailable())?;
            Ok((client, login_username(&account, &config), account))
        })
        .await?;
    let credentials = tokio::task::spawn_blocking(move || {
        resolve_imap_credentials_fresh(account.id, &account).map_err(|_| {
            AppError::validation(
                "ATTACHMENT_ACCOUNT_AUTH",
                "无法使用此账户的 IMAP 凭据，请检查账户连接",
            )
        })
    })
    .await
    .map_err(|_| unavailable())??;
    ensure_unlocked()?;
    Ok(Connection {
        client,
        username,
        credentials,
    })
}

fn locate(store: &MailboxStore, message: Uuid) -> AppResult<Option<Location>> {
    let account_id = store.message_envelope(message)?.account_id;
    let account = load_account(store, account_id).map_err(|_| unavailable())?;
    if account.protocol != ProtocolKind::ImapSmtp {
        return Ok(None);
    }
    let mapping = store
        .imap_uid_by_message_id(message)?
        .ok_or_else(remote_changed)?;
    let folder = store.folder_by_id(mapping.folder_id)?;
    let validity = store
        .imap_folder_state(account_id, mapping.folder_id)?
        .and_then(|state| state.uid_validity);
    if mapping.account_id != account_id
        || folder.account_id != account_id
        || validity != Some(mapping.uid_validity)
    {
        return Err(remote_changed());
    }
    Ok(Some(Location {
        mapping,
        mailbox: folder.path,
    }))
}

fn require_current(store: &MailboxStore, expected: &Location) -> AppResult<()> {
    if locate(store, expected.mapping.message_id)?.as_ref() == Some(expected) {
        Ok(())
    } else {
        Err(remote_changed())
    }
}

fn remote_changed() -> AppError {
    AppError::validation(
        "ATTACHMENT_REMOTE_CHANGED",
        "邮件位置已变化，请先同步文件夹，再重新查看附件",
    )
}

fn ensure_unlocked() -> AppResult<()> {
    crate::require_app_unlocked().map_err(|_| attachment_unavailable("APP_LOCKED"))
}

fn unavailable() -> AppError {
    attachment_unavailable("ATTACHMENT_UNAVAILABLE")
}

fn parse_message_id(raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw).map_err(|_| AppError::validation("INVALID_MESSAGE_ID", "邮件标识无效"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_writer_checks_decoded_limit_and_cancel_before_writing() {
        let request = Uuid::new_v4().to_string();
        let registration = super::super::SaveRegistration::new(Some(&request)).unwrap();
        let mut file = tempfile::tempfile().unwrap();
        let mut output = RemoteWriter::new(&mut file, &registration.control, 4);
        output.write_all(b"ab").unwrap();
        assert!(output.write_all(b"def").is_err());
        assert!(matches!(
            output.failure.take(),
            Some(StreamError::AttachmentLimit)
        ));
        assert!(super::super::cancel::cancel_request(&request).unwrap());
        assert!(output.write_all(b"c").is_err());
        assert!(matches!(output.failure, Some(StreamError::Cancelled)));
    }
}
