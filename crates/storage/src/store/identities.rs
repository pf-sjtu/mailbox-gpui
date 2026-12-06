use crate::*;

impl MailboxStore {
    /// 新增身份元数据。
    ///
    /// # Errors
    ///
    /// 当所属账户不存在、默认身份冲突或写入失败时返回 `AppError::Storage`。
    pub fn insert_identity(&self, identity: &Identity) -> AppResult<()> {
        let (reply_to_display_name, reply_to_address) =
            identity.reply_to.as_ref().map_or((None, None), |email| {
                (email.display_name.as_deref(), Some(email.address.as_str()))
            });
        self.conn
            .execute(
                "
                INSERT INTO identities (
                    id, account_id, display_name, reply_to_display_name,
                    reply_to_address, signature_id, is_default
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ",
                (
                    identity.id.to_string(),
                    identity.account_id.to_string(),
                    &identity.display_name,
                    reply_to_display_name,
                    reply_to_address,
                    identity.signature_id.map(|id| id.to_string()),
                    i64::from(identity.is_default),
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 新增或更新身份；若该身份为默认身份，会先取消同账户其他默认身份。
    ///
    /// # Errors
    ///
    /// 当所属账户不存在、事务写入失败或默认身份更新失败时返回错误。
    pub fn upsert_identity(&self, identity: &Identity) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        if identity.is_default {
            tx.execute(
                "UPDATE identities SET is_default = 0 WHERE account_id = ?1",
                [identity.account_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        }
        let (reply_to_display_name, reply_to_address) =
            identity.reply_to.as_ref().map_or((None, None), |email| {
                (email.display_name.as_deref(), Some(email.address.as_str()))
            });
        tx.execute(
            "
            INSERT INTO identities (
                id, account_id, display_name, reply_to_display_name,
                reply_to_address, signature_id, is_default
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                display_name = excluded.display_name,
                reply_to_display_name = excluded.reply_to_display_name,
                reply_to_address = excluded.reply_to_address,
                signature_id = excluded.signature_id,
                is_default = excluded.is_default
            ",
            (
                identity.id.to_string(),
                identity.account_id.to_string(),
                &identity.display_name,
                reply_to_display_name,
                reply_to_address,
                identity.signature_id.map(|id| id.to_string()),
                i64::from(identity.is_default),
            ),
        )
        .map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 列出指定账户的全部发信身份。
    ///
    /// # Errors
    ///
    /// 当查询失败或 UUID 非法时返回错误。
    pub fn list_identities(&self, account_id: mailbox_core::AccountId) -> AppResult<Vec<Identity>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, display_name, reply_to_display_name,
                       reply_to_address, signature_id, is_default
                FROM identities
                WHERE account_id = ?1
                ORDER BY is_default DESC, created_at, rowid
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], identity_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 删除身份；禁止删除最后一个身份，删除默认身份时自动提升另一个身份为默认。
    ///
    /// # Errors
    ///
    /// 当身份不存在、试图删除最后一个身份或写入失败时返回错误。
    pub fn delete_identity(&self, identity_id: mailbox_core::IdentityId) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let (account_id, was_default): (String, i64) = tx
            .query_row(
                "SELECT account_id, is_default FROM identities WHERE id = ?1",
                [identity_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|error| storage_error(&error))?;
        let count = tx
            .query_row(
                "SELECT COUNT(*) FROM identities WHERE account_id = ?1",
                [account_id.as_str()],
                |row| row.get::<_, u32>(0),
            )
            .map_err(|error| storage_error(&error))?;
        if count <= 1 {
            return Err(AppError::validation(
                "LAST_IDENTITY_CANNOT_BE_DELETED",
                "account must keep at least one identity",
            ));
        }
        tx.execute(
            "DELETE FROM identities WHERE id = ?1",
            [identity_id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        if was_default != 0 {
            tx.execute(
                "
                UPDATE identities
                SET is_default = 1
                WHERE id = (
                    SELECT id FROM identities
                    WHERE account_id = ?1
                    ORDER BY created_at, rowid
                    LIMIT 1
                )
                ",
                [account_id],
            )
            .map_err(|error| storage_error(&error))?;
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 新增或更新签名。
    ///
    /// # Errors
    ///
    /// 当所属账户不存在或写入失败时返回错误。
    pub fn upsert_signature(&self, signature: &Signature) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO signatures (
                    id, account_id, name, text_body, html_body
                )
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    text_body = excluded.text_body,
                    html_body = excluded.html_body,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    signature.id.to_string(),
                    signature.account_id.to_string(),
                    &signature.name,
                    &signature.text_body,
                    signature.html_body.as_deref(),
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 列出指定账户的签名库。
    ///
    /// # Errors
    ///
    /// 当查询失败或 UUID 非法时返回错误。
    pub fn list_signatures(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<Signature>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, name, text_body, html_body
                FROM signatures
                WHERE account_id = ?1
                ORDER BY created_at, rowid
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], signature_from_row)
            .map_err(|error| storage_error(&error))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 新增或更新邮件模板。
    ///
    /// # Errors
    ///
    /// 当所属账户不存在或写入失败时返回错误。
    pub fn upsert_mail_template(&self, template: &MailTemplate) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO mail_templates (
                    id, account_id, name, subject, text_body, html_body
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    subject = excluded.subject,
                    text_body = excluded.text_body,
                    html_body = excluded.html_body,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    template.id.to_string(),
                    template.account_id.to_string(),
                    &template.name,
                    &template.subject,
                    &template.text_body,
                    template.html_body.as_deref(),
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 列出指定账户的邮件模板。
    ///
    /// # Errors
    ///
    /// 当查询失败或 UUID 非法时返回错误。
    pub fn list_mail_templates(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<MailTemplate>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, name, subject, text_body, html_body
                FROM mail_templates
                WHERE account_id = ?1
                ORDER BY created_at, rowid
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], mail_template_from_row)
            .map_err(|error| storage_error(&error))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 按 ID 读取邮件模板。
    ///
    /// # Errors
    ///
    /// 当查询失败或 UUID 非法时返回错误。
    pub fn mail_template(
        &self,
        template_id: mailbox_core::MailTemplateId,
    ) -> AppResult<Option<MailTemplate>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, name, subject, text_body, html_body
                FROM mail_templates
                WHERE id = ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query_map([template_id.to_string()], mail_template_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.next()
            .transpose()
            .map_err(|error| storage_error(&error))
    }
}
