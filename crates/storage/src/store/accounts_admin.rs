use crate::*;

impl MailboxStore {
    /// 新增或更新账户服务器配置。该配置不包含密码、授权码或 token。
    ///
    /// # Errors
    ///
    /// 当所属账户不存在或写入失败时返回 `AppError::Storage`。
    pub fn upsert_account_server_config(&self, config: &AccountServerConfig) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO account_server_configs (
                    account_id, source, domain,
                    incoming_host, incoming_port, incoming_security,
                    outgoing_host, outgoing_port, outgoing_security,
                    auth_hint, incoming_username, outgoing_username, updated_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, CURRENT_TIMESTAMP)
                ON CONFLICT(account_id) DO UPDATE SET
                    source = excluded.source,
                    domain = excluded.domain,
                    incoming_host = excluded.incoming_host,
                    incoming_port = excluded.incoming_port,
                    incoming_security = excluded.incoming_security,
                    outgoing_host = excluded.outgoing_host,
                    outgoing_port = excluded.outgoing_port,
                    outgoing_security = excluded.outgoing_security,
                    auth_hint = excluded.auth_hint,
                    incoming_username = excluded.incoming_username,
                    outgoing_username = excluded.outgoing_username,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    config.account_id.to_string(),
                    &config.source,
                    &config.domain,
                    &config.incoming.host,
                    i64::from(config.incoming.port),
                    socket_security_as_str(config.incoming.security),
                    &config.outgoing.host,
                    i64::from(config.outgoing.port),
                    socket_security_as_str(config.outgoing.security),
                    &config.auth_hint,
                    config.incoming_username.as_deref(),
                    config.outgoing_username.as_deref(),
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 读取账户服务器配置。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn account_server_config(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Option<AccountServerConfig>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT
                    source, domain,
                    incoming_host, incoming_port, incoming_security,
                    outgoing_host, outgoing_port, outgoing_security,
                    auth_hint, incoming_username, outgoing_username
                FROM account_server_configs
                WHERE account_id = ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query([account_id.to_string()])
            .map_err(|error| storage_error(&error))?;
        if let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            Ok(Some(AccountServerConfig {
                account_id,
                source: row.get(0).map_err(|error| storage_error(&error))?,
                domain: row.get(1).map_err(|error| storage_error(&error))?,
                incoming: mailbox_core::MailServerPreset {
                    host: row.get(2).map_err(|error| storage_error(&error))?,
                    port: read_port(row, 3)?,
                    security: parse_socket_security(
                        row.get::<_, String>(4)
                            .map_err(|error| storage_error(&error))?
                            .as_str(),
                    )?,
                },
                outgoing: mailbox_core::MailServerPreset {
                    host: row.get(5).map_err(|error| storage_error(&error))?,
                    port: read_port(row, 6)?,
                    security: parse_socket_security(
                        row.get::<_, String>(7)
                            .map_err(|error| storage_error(&error))?
                            .as_str(),
                    )?,
                },
                auth_hint: row.get(8).map_err(|error| storage_error(&error))?,
                incoming_username: row.get(9).map_err(|error| storage_error(&error))?,
                outgoing_username: row.get(10).map_err(|error| storage_error(&error))?,
            }))
        } else {
            Ok(None)
        }
    }

    /// 新增或更新账户级代理配置。代理密码不进入数据库。
    ///
    /// # Errors
    ///
    /// 当所属账户不存在或写入失败时返回 `AppError::Storage`。
    pub fn upsert_account_proxy_config(&self, config: &AccountProxyConfig) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO account_proxy_configs (
                    account_id, proxy_kind, host, port, username, updated_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)
                ON CONFLICT(account_id) DO UPDATE SET
                    proxy_kind = excluded.proxy_kind,
                    host = excluded.host,
                    port = excluded.port,
                    username = excluded.username,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    config.account_id.to_string(),
                    config.kind.as_str(),
                    &config.host,
                    i64::from(config.port),
                    config.username.as_deref(),
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 读取账户级代理配置；缺失代表直连。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn account_proxy_config(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Option<AccountProxyConfig>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT proxy_kind, host, port, username
                FROM account_proxy_configs
                WHERE account_id = ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query([account_id.to_string()])
            .map_err(|error| storage_error(&error))?;
        if let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            Ok(Some(AccountProxyConfig {
                account_id,
                kind: parse_proxy_kind(
                    row.get::<_, String>(0)
                        .map_err(|error| storage_error(&error))?
                        .as_str(),
                )?,
                host: row.get(1).map_err(|error| storage_error(&error))?,
                port: read_port(row, 2)?,
                username: row.get(3).map_err(|error| storage_error(&error))?,
            }))
        } else {
            Ok(None)
        }
    }

    /// 清除账户级代理配置，后续连接回到直连或全局默认策略。
    ///
    /// # Errors
    ///
    /// 当删除失败时返回错误；配置不存在视为成功。
    pub fn delete_account_proxy_config(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<()> {
        self.conn
            .execute(
                "DELETE FROM account_proxy_configs WHERE account_id = ?1",
                [account_id.to_string()],
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 收集账户下的全部 blob 引用，用于删除账户前清理文件。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn account_blob_refs(&self, account_id: mailbox_core::AccountId) -> AppResult<Vec<String>> {
        let mut refs = Vec::new();
        {
            let mut statement = self
                .conn
                .prepare(
                    "
                    SELECT body_ref
                    FROM messages
                    WHERE account_id = ?1 AND body_ref IS NOT NULL
                    ",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map([account_id.to_string()], |row| row.get::<_, String>(0))
                .map_err(|error| storage_error(&error))?;
            refs.extend(
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|error| storage_error(&error))?,
            );
        }
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT attachments.blob_ref
                FROM attachments
                JOIN messages ON messages.id = attachments.message_id
                WHERE messages.account_id = ?1
                UNION ALL
                SELECT recovery.snapshot_ref
                FROM compose_send_recovery recovery
                JOIN compose_send_attempts attempt ON attempt.id = recovery.attempt_id
                WHERE attempt.account_id = ?1 AND recovery.snapshot_ref IS NOT NULL
                UNION ALL
                SELECT public_material_ref FROM crypto_keys WHERE account_id = ?1 AND public_material_ref != ''
                UNION ALL
                SELECT private_material_ref FROM crypto_keys WHERE account_id = ?1 AND private_material_ref != ''
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], |row| row.get::<_, String>(0))
            .map_err(|error| storage_error(&error))?;
        refs.extend(
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| storage_error(&error))?,
        );
        refs.sort();
        refs.dedup();
        Ok(refs)
    }

    /// 删除账户；不存在时返回 `Ok(false)`，便于删除 journal 重放。
    ///
    /// # Errors
    ///
    /// 当删除失败且不是「账户不存在」时返回错误。
    pub fn delete_account_if_present(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<bool> {
        match self.delete_account(account_id) {
            Ok(()) => Ok(true),
            Err(AppError::NotFound { code, .. }) if code == "ACCOUNT_NOT_FOUND" => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// 删除账户及其 `SQLite` 元数据；外部应先清理 keyring 和 blob。
    ///
    /// # Errors
    ///
    /// 当账户不存在或删除失败时返回错误。
    pub fn delete_account(&self, account_id: mailbox_core::AccountId) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        tx.execute(
            "
            DELETE FROM search_message_rows
            WHERE message_id IN (SELECT id FROM messages WHERE account_id = ?1)
            ",
            [account_id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        let changed = tx
            .execute(
                "DELETE FROM accounts WHERE id = ?1",
                [account_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(account_not_found(account_id));
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 返回账户数量。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn account_count(&self) -> AppResult<u32> {
        self.count_rows("accounts")
    }

    pub(crate) fn folder_account_id(
        &self,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<mailbox_core::AccountId> {
        self.conn
            .query_row(
                "SELECT account_id FROM folders WHERE id = ?1",
                [folder_id.to_string()],
                |row| parse_uuid_column(row, 0),
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => folder_not_found(folder_id),
                other => storage_error(&other),
            })
    }
}
