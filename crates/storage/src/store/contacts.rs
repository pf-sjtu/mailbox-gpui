use crate::*;

impl MailboxStore {
    /// 新增或更新联系人聚合记录。
    ///
    /// # Errors
    ///
    /// 当必填校验、邮箱格式、邮箱重复或数据库写入失败时返回错误。
    pub fn upsert_contact(&self, record: &ContactRecord) -> AppResult<()> {
        validate_contact_record(record)?;
        for email in &record.emails {
            if let Some(existing_id) = self.contact_id_by_email(&email.address)?
                && existing_id != record.contact.id
            {
                return Err(AppError::validation(
                    "CONTACT_EMAIL_ALREADY_EXISTS",
                    format!("contact email already exists: {}", email.address),
                ));
            }
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        tx.execute(
            "
            INSERT INTO contacts (
                id, account_id, display_name, family_name, given_name, sort_key,
                source, organization, title, notes, vip, is_deleted, rev
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
            ON CONFLICT(id) DO UPDATE SET
                account_id = excluded.account_id,
                display_name = excluded.display_name,
                family_name = excluded.family_name,
                given_name = excluded.given_name,
                sort_key = excluded.sort_key,
                source = excluded.source,
                organization = excluded.organization,
                title = excluded.title,
                notes = excluded.notes,
                vip = excluded.vip,
                is_deleted = excluded.is_deleted,
                rev = contacts.rev + 1,
                updated_at = CURRENT_TIMESTAMP
            ",
            (
                record.contact.id.to_string(),
                record.contact.account_id.to_string(),
                record.contact.display_name.as_str(),
                record.contact.family_name.as_deref(),
                record.contact.given_name.as_deref(),
                contact_sort_key(&record.contact),
                record.contact.source.as_str(),
                record.contact.organization.as_deref(),
                record.contact.title.as_deref(),
                record.contact.notes.as_deref(),
                sqlite_bool(record.contact.vip),
                sqlite_bool(record.contact.is_deleted),
                record.contact.rev,
            ),
        )
        .map_err(|error| storage_error(&error))?;
        tx.execute(
            "DELETE FROM contact_emails WHERE contact_id = ?1",
            [record.contact.id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        tx.execute(
            "DELETE FROM contact_phones WHERE contact_id = ?1",
            [record.contact.id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        insert_contact_emails(&tx, record)?;
        insert_contact_phones(&tx, record)?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 列出账户联系人。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_contacts(
        &self,
        account_id: mailbox_core::AccountId,
        include_deleted: bool,
    ) -> AppResult<Vec<ContactRecord>> {
        let mut sql = "
            SELECT id, account_id, display_name, family_name, given_name, sort_key,
                source, organization, title, notes, vip, is_deleted, rev
            FROM contacts
            WHERE account_id = ?1
        "
        .to_owned();
        if !include_deleted {
            sql.push_str(" AND is_deleted = 0");
        }
        sql.push_str(" ORDER BY sort_key COLLATE NOCASE, display_name COLLATE NOCASE");
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], contact_from_row)
            .map_err(|error| storage_error(&error))?;
        let mut records = Vec::new();
        for contact in rows {
            records.push(self.contact_record(contact.map_err(|error| storage_error(&error))?)?);
        }
        Ok(records)
    }

    /// 按账户、分组和搜索词读取联系人页；只展开页内的联系方式。
    ///
    /// # Errors
    /// 查询失败时返回错误。
    pub fn list_contact_page(
        &self,
        account_id: mailbox_core::AccountId,
        group_id: Option<mailbox_core::ContactGroupId>,
        query: &str,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<ContactRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT id, account_id, display_name, family_name, given_name, sort_key,
                source, organization, title, notes, vip, is_deleted, rev
             FROM contacts c
             WHERE c.account_id=?1 AND c.is_deleted=0
                 AND (?2 IS NULL OR EXISTS (SELECT 1 FROM contact_group_members g WHERE g.group_id=?2 AND g.contact_id=c.id))
                 AND (?3='' OR instr(lower(c.display_name), ?3)>0 OR EXISTS (
                     SELECT 1 FROM contact_emails e WHERE e.contact_id=c.id AND instr(e.normalized_address, ?3)>0))
             ORDER BY c.sort_key COLLATE NOCASE, c.display_name COLLATE NOCASE, c.id
             LIMIT ?4 OFFSET ?5",
        ).map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (
                    account_id.to_string(),
                    group_id.map(|id| id.to_string()),
                    query.trim().to_lowercase(),
                    limit.clamp(1, 101),
                    offset,
                ),
                contact_from_row,
            )
            .map_err(|error| storage_error(&error))?;
        rows.map(|row| self.contact_record(row.map_err(|error| storage_error(&error))?))
            .collect()
    }

    /// 撤销尚未编辑的指定 vCard 导入项。
    ///
    /// # Errors
    /// ID 序列化或事务失败时返回错误。
    pub fn undo_vcard_import(
        &self,
        account_id: mailbox_core::AccountId,
        ids: &[mailbox_core::ContactId],
    ) -> AppResult<usize> {
        let ids = serde_json::to_string(ids)
            .map_err(|error| AppError::validation("CONTACT_IMPORT_IDS", error.to_string()))?;
        self.conn
            .execute(
                "UPDATE contacts SET is_deleted=1, rev=rev+1, updated_at=CURRENT_TIMESTAMP
             WHERE account_id=?1 AND source='imported' AND is_deleted=0 AND rev=1
                 AND id IN (SELECT value FROM json_each(?2))",
                (account_id.to_string(), ids),
            )
            .map_err(|error| storage_error(&error))
    }

    /// 读取单个联系人。
    ///
    /// # Errors
    ///
    /// 当查询失败或联系人不存在时返回错误。
    pub fn contact_by_id(&self, contact_id: mailbox_core::ContactId) -> AppResult<ContactRecord> {
        let contact = self
            .conn
            .query_row(
                "
                SELECT id, account_id, display_name, family_name, given_name, sort_key,
                    source, organization, title, notes, vip, is_deleted, rev
                FROM contacts
                WHERE id = ?1
                ",
                [contact_id.to_string()],
                contact_from_row,
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => contact_not_found(contact_id),
                other => storage_error(&other),
            })?;
        self.contact_record(contact)
    }

    /// 根据邮箱查找联系人 ID。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn contact_id_by_email(&self, address: &str) -> AppResult<Option<mailbox_core::ContactId>> {
        let normalized = normalize_contact_email(address)?;
        let mut statement = self
            .conn
            .prepare("SELECT contact_id FROM contact_emails WHERE normalized_address = ?1")
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query([normalized])
            .map_err(|error| storage_error(&error))?;
        if let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            Ok(Some(
                parse_uuid_column(row, 0).map_err(|error| storage_error(&error))?,
            ))
        } else {
            Ok(None)
        }
    }

    /// 软删除联系人。
    ///
    /// # Errors
    ///
    /// 当联系人不存在或更新失败时返回错误。
    pub fn soft_delete_contact(&self, contact_id: mailbox_core::ContactId) -> AppResult<()> {
        update_contact_deleted(&self.conn, contact_id, true)
    }

    /// 恢复软删除联系人。
    ///
    /// # Errors
    ///
    /// 当联系人不存在或更新失败时返回错误。
    pub fn restore_contact(&self, contact_id: mailbox_core::ContactId) -> AppResult<()> {
        update_contact_deleted(&self.conn, contact_id, false)
    }

    /// 将邮件发件人保存为联系人；若邮箱已存在则返回既有联系人。
    ///
    /// # Errors
    ///
    /// 当消息不存在、邮箱非法或写入失败时返回错误。
    pub fn add_sender_as_contact(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<ContactRecord> {
        let message = self.message_envelope(message_id)?;
        self.add_email_address_as_contact(message.account_id, &message.from)
    }

    /// 将任意邮箱地址保存为联系人；若邮箱已存在则返回既有联系人。
    ///
    /// # Errors
    ///
    /// 当邮箱非法或写入失败时返回错误。
    pub fn add_email_address_as_contact(
        &self,
        account_id: mailbox_core::AccountId,
        address: &mailbox_core::EmailAddress,
    ) -> AppResult<ContactRecord> {
        if let Some(contact_id) = self.contact_id_by_email(&address.address)? {
            return self.contact_by_id(contact_id);
        }
        let display_name = address
            .display_name
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(&address.address)
            .to_owned();
        let contact_id = uuid::Uuid::new_v4();
        let record = ContactRecord {
            contact: Contact {
                id: contact_id,
                account_id,
                sort_key: display_name.to_ascii_lowercase(),
                display_name,
                family_name: None,
                given_name: None,
                source: ContactSource::Manual,
                organization: None,
                title: None,
                notes: None,
                vip: false,
                is_deleted: false,
                rev: 1,
            },
            emails: vec![ContactEmail {
                id: uuid::Uuid::new_v4(),
                contact_id,
                address: address.address.clone(),
                kind: ContactEmailKind::Other,
                is_primary: true,
            }],
            phones: Vec::new(),
        };
        self.upsert_contact(&record)?;
        self.contact_by_id(contact_id)
    }

    pub(crate) fn contact_record(&self, contact: Contact) -> AppResult<ContactRecord> {
        Ok(ContactRecord {
            emails: self.contact_emails(contact.id)?,
            phones: self.contact_phones(contact.id)?,
            contact,
        })
    }

    pub(crate) fn contact_emails(
        &self,
        contact_id: mailbox_core::ContactId,
    ) -> AppResult<Vec<ContactEmail>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, contact_id, address, kind, is_primary
                FROM contact_emails
                WHERE contact_id = ?1
                ORDER BY is_primary DESC, address COLLATE NOCASE
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([contact_id.to_string()], contact_email_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    pub(crate) fn contact_phones(
        &self,
        contact_id: mailbox_core::ContactId,
    ) -> AppResult<Vec<ContactPhone>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, contact_id, number, kind
                FROM contact_phones
                WHERE contact_id = ?1
                ORDER BY number
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([contact_id.to_string()], contact_phone_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }
}
