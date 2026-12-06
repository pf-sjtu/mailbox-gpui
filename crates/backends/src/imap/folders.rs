use super::*;

impl AsyncImapClient {
    /// 登录并列举服务端 mailbox。
    ///
    /// # Errors
    ///
    /// 当连接、TLS、认证或 LIST 命令失败时返回错误。
    pub async fn list_folders(&self, username: &str, secret: &str) -> AppResult<Vec<Folder>> {
        self.list_folders_with_kind(username, secret, ImapAuthKind::Password)
            .await
    }

    /// 登录并列举服务端 mailbox（支持 OAuth XOAUTH2）。
    ///
    /// # Errors
    ///
    /// 当连接、TLS、认证或 LIST 命令失败时返回错误。
    pub async fn list_folders_with_kind(
        &self,
        username: &str,
        secret: &str,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<Folder>> {
        let mut session = self.login(username, secret, kind).await?;
        let result = self.list_folders_on_session(&mut session).await;
        logout_quietly(session).await;
        result
    }

    /// 在现有已认证连接上列出服务端文件夹。
    ///
    /// # Errors
    ///
    /// LIST 命令失败或超时时返回错误。
    pub async fn list_folders_on_session(
        &self,
        session: &mut ImapSession,
    ) -> AppResult<Vec<Folder>> {
        Ok(self
            .list_folder_entries_on_session(session)
            .await?
            .into_iter()
            .map(|(folder, _)| folder)
            .collect())
    }

    /// LIST 结果及各条目的服务器层级分隔符，NIL 表示没有层级。
    ///
    /// # Errors
    ///
    /// LIST 命令失败或超时时返回错误。
    pub async fn list_folder_entries_on_session(
        &self,
        session: &mut ImapSession,
    ) -> AppResult<Vec<(Folder, Option<char>)>> {
        folders_on_session(session, self.config.account_id).await
    }

    /// 从 `LIST "" ""` 读取服务器默认命名空间的层级分隔符。
    ///
    /// # Errors
    ///
    /// 当连接、认证或 LIST 失败时返回错误。
    pub async fn discover_separator(
        &self,
        username: &str,
        secret: &str,
    ) -> AppResult<Option<char>> {
        let mut session = self.login(username, secret, ImapAuthKind::Password).await?;
        let names = session
            .list(Some(""), Some(""))
            .await
            .map_err(imap_command_error)?
            .try_collect::<Vec<_>>()
            .await
            .map_err(imap_command_error)?;
        let separator = names
            .iter()
            .find_map(|name| name.delimiter().and_then(|d| d.chars().next()));
        logout_quietly(session).await;
        Ok(separator)
    }

    /// 在服务端创建 mailbox。
    ///
    /// # Errors
    ///
    /// 当连接、认证或 CREATE 失败时返回错误。
    pub async fn create_folder(
        &self,
        username: &str,
        secret: &str,
        path: &str,
        kind: ImapAuthKind,
    ) -> AppResult<()> {
        let mut session = self.login(username, secret, kind).await?;
        session.create(path).await.map_err(imap_command_error)?;
        // 创建后默认订阅，便于客户端默认可见。
        let _ = session.subscribe(path).await;
        logout_quietly(session).await;
        Ok(())
    }

    /// 在服务端删除 mailbox。
    ///
    /// # Errors
    ///
    /// 当连接、认证或 DELETE 失败时返回错误。
    pub async fn delete_folder(
        &self,
        username: &str,
        secret: &str,
        path: &str,
        kind: ImapAuthKind,
    ) -> AppResult<()> {
        let mut session = self.login(username, secret, kind).await?;
        session.delete(path).await.map_err(imap_command_error)?;
        logout_quietly(session).await;
        Ok(())
    }

    /// 在服务端重命名 mailbox（子层级由服务端自动迁移）。
    ///
    /// # Errors
    ///
    /// 当连接、认证或 RENAME 失败时返回错误。
    pub async fn rename_folder(
        &self,
        username: &str,
        secret: &str,
        from: &str,
        to: &str,
        kind: ImapAuthKind,
    ) -> AppResult<()> {
        let mut session = self.login(username, secret, kind).await?;
        session.rename(from, to).await.map_err(imap_command_error)?;
        logout_quietly(session).await;
        Ok(())
    }

    /// 在服务端订阅/退订 mailbox。
    ///
    /// # Errors
    ///
    /// 当连接、认证或 SUBSCRIBE/UNSUBSCRIBE 失败时返回错误。
    pub async fn set_subscription(
        &self,
        username: &str,
        secret: &str,
        path: &str,
        subscribed: bool,
        kind: ImapAuthKind,
    ) -> AppResult<()> {
        let mut session = self.login(username, secret, kind).await?;
        if subscribed {
            session.subscribe(path).await.map_err(imap_command_error)?;
        } else {
            session
                .unsubscribe(path)
                .await
                .map_err(imap_command_error)?;
        }
        logout_quietly(session).await;
        Ok(())
    }

    /// 查询 mailbox 所属配额根（RFC 2087 `GETQUOTAROOT`）。
    ///
    /// 返回该 mailbox 涉及的全部配额资源（通常含 `STORAGE`）。服务端不支持 QUOTA
    /// 时返回空列表。
    ///
    /// # Errors
    ///
    /// 当连接、认证或命令读取失败时返回错误。
    pub async fn folder_quota(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
    ) -> AppResult<Vec<mailbox_core::FolderQuota>> {
        use async_imap::imap_proto::Response;
        let mut session = self.login(username, secret, ImapAuthKind::Password).await?;
        let command = format!("GETQUOTAROOT {}", quote_mailbox(mailbox));
        let request_id = session
            .run_command(&command)
            .await
            .map_err(imap_command_error)?;
        let mut quotas = Vec::new();
        loop {
            let Some(response) =
                session
                    .read_response()
                    .await
                    .map_err(|error| AppError::Network {
                        code: "IMAP_QUOTA_READ".to_owned(),
                        message: format!("read quota response: {error}"),
                        retryable: true,
                    })?
            else {
                break;
            };
            match response.parsed() {
                Response::Quota(quota) => {
                    for resource in &quota.resources {
                        quotas.push(mailbox_core::FolderQuota {
                            root: quota.root_name.to_string(),
                            resource: quota_resource_name(&resource.name),
                            usage: resource.usage,
                            limit: resource.limit,
                        });
                    }
                }
                Response::Done { tag, .. } if *tag == request_id => break,
                _ => {}
            }
        }
        logout_quietly(session).await;
        Ok(quotas)
    }
}

type ListedMailbox = (String, Option<char>, Vec<String>);

async fn folders_on_session<T>(
    session: &mut async_imap::Session<T>,
    account_id: AccountId,
) -> AppResult<Vec<(Folder, Option<char>)>>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    let capabilities = imap_command_with_deadline("CAPABILITY", session.capabilities()).await?;
    let extended = capabilities.has_str("SPECIAL-USE");
    let xlist = capabilities.has_str("XLIST");
    let commands = [
        extended.then_some(r#"LIST "" "*" RETURN (SPECIAL-USE)"#),
        xlist.then_some(r#"XLIST "" "*""#),
        Some(r#"LIST "" "*""#),
    ];
    for command in commands.into_iter().flatten() {
        let response =
            tokio::time::timeout(IMAP_COMMAND_DEADLINE, list_with_status(session, command))
                .await
                .map_err(|_| {
                    timeout_error("IMAP_LIST_TIMEOUT", "LIST exceeded 30 seconds".to_owned())
                })??;
        if let Some(names) = response {
            return Ok(classify_folders(account_id, names));
        }
    }
    Err(AppError::validation(
        "IMAP_LIST_REJECTED",
        "The server rejected the folder list.",
    ))
}

async fn list_with_status<T>(
    session: &mut async_imap::Session<T>,
    command: &str,
) -> AppResult<Option<Vec<ListedMailbox>>>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    use async_imap::imap_proto::{MailboxDatum, Response, Status};
    let request = session
        .run_command(command)
        .await
        .map_err(imap_command_error)?;
    let mut entries = Vec::new();
    while let Some(response) = session
        .read_response()
        .await
        .map_err(|error| imap_command_error(error.into()))?
    {
        match response.parsed() {
            Response::Done { tag, status, .. } if *tag == request => {
                return Ok((*status == Status::Ok).then_some(entries));
            }
            Response::MailboxData(MailboxDatum::List {
                name,
                delimiter,
                name_attributes,
            }) => {
                entries.push((
                    name.to_string(),
                    delimiter.as_deref().and_then(|value| value.chars().next()),
                    name_attributes
                        .iter()
                        .map(name_attribute_as_string)
                        .collect(),
                ));
            }
            _ => {}
        }
    }
    Err(AppError::Network {
        code: "IMAP_LIST_INCOMPLETE".to_owned(),
        message: "The folder list ended without confirmation.".to_owned(),
        retryable: true,
    })
}

fn classify_folders(
    account_id: AccountId,
    entries: Vec<ListedMailbox>,
) -> Vec<(Folder, Option<char>)> {
    let ids: std::collections::HashMap<_, _> = entries
        .iter()
        .map(|(path, _, _)| (path.clone(), Uuid::new_v4()))
        .collect();
    entries
        .into_iter()
        .map(|(path, delimiter, attributes)| {
            let explicit = mailbox_core::special_use_from_imap_attributes(
                attributes.iter().map(String::as_str),
            );
            let parent = delimiter.and_then(|delimiter| path.rsplit_once(delimiter));
            (
                Folder {
                    id: ids[&path],
                    account_id,
                    name: mailbox_core::decode_imap_utf7(parent.map_or(&path, |(_, name)| name)),
                    special_use: mailbox_core::imap_folder_role(&path, delimiter, explicit, true),
                    subscribed: true,
                    parent_id: parent.and_then(|(path, _)| ids.get(path).copied()),
                    path,
                },
                delimiter,
            )
        })
        .collect()
}

#[cfg(test)]
#[path = "folder_role_tests.rs"]
mod role_tests;
