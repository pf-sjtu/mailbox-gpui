use crate::*;

impl MailboxStore {
    /// 新增或更新联系人分组。
    ///
    /// # Errors
    ///
    /// 当分组名称为空、重复或数据库写入失败时返回错误。
    pub fn upsert_contact_group(&self, group: &ContactGroup) -> AppResult<()> {
        validate_contact_group(group)?;
        self.conn
            .execute(
                "
                INSERT INTO contact_groups (id, account_id, name, color, sort_order, rev)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(id) DO UPDATE SET
                    account_id = excluded.account_id,
                    name = excluded.name,
                    color = excluded.color,
                    sort_order = excluded.sort_order,
                    rev = contact_groups.rev + 1,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    group.id.to_string(),
                    group.account_id.to_string(),
                    group.name.trim(),
                    group.color.as_deref(),
                    group.sort_order,
                    group.rev,
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 列出账户联系人分组。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_contact_groups(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<ContactGroup>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, name, color, sort_order, rev
                FROM contact_groups
                WHERE account_id = ?1
                ORDER BY sort_order, name COLLATE NOCASE
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], contact_group_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 删除联系人分组。
    ///
    /// # Errors
    ///
    /// 当分组不存在或删除失败时返回错误。
    pub fn delete_contact_group(&self, group_id: mailbox_core::ContactGroupId) -> AppResult<()> {
        let affected = self
            .conn
            .execute(
                "DELETE FROM contact_groups WHERE id = ?1",
                [group_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        if affected == 0 {
            return Err(contact_group_not_found(group_id));
        }
        Ok(())
    }

    /// 替换联系人分组成员。
    ///
    /// # Errors
    ///
    /// 当分组不存在、联系人不存在或写入失败时返回错误。
    pub fn set_contact_group_members(
        &self,
        group_id: mailbox_core::ContactGroupId,
        members: &[ContactGroupMember],
    ) -> AppResult<()> {
        self.contact_group_by_id(group_id)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        tx.execute(
            "DELETE FROM contact_group_members WHERE group_id = ?1",
            [group_id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        for member in members {
            if member.group_id != group_id {
                return Err(AppError::validation(
                    "CONTACT_GROUP_MEMBER_GROUP_MISMATCH",
                    "member group_id does not match target group",
                ));
            }
            tx.execute(
                "
                INSERT OR IGNORE INTO contact_group_members (group_id, contact_id)
                VALUES (?1, ?2)
                ",
                (member.group_id.to_string(), member.contact_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 列出联系人分组成员。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_contact_group_members(
        &self,
        group_id: mailbox_core::ContactGroupId,
    ) -> AppResult<Vec<ContactGroupMember>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT group_id, contact_id
                FROM contact_group_members
                WHERE group_id = ?1
                ORDER BY contact_id
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([group_id.to_string()], contact_group_member_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 将联系人分组展开为可放入撰写栏的收件人。
    ///
    /// # Errors
    ///
    /// 当分组不存在或查询失败时返回错误。
    pub fn expand_contact_group_recipients(
        &self,
        group_id: mailbox_core::ContactGroupId,
        confirmation_threshold: u32,
    ) -> AppResult<ContactGroupExpansion> {
        self.contact_group_by_id(group_id)?;
        let skipped_deleted_count = self.deleted_group_member_count(group_id)?;
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT contacts.id, contacts.display_name, contact_emails.address
                FROM contact_group_members
                JOIN contacts ON contacts.id = contact_group_members.contact_id
                JOIN contact_emails ON contact_emails.contact_id = contacts.id
                WHERE contact_group_members.group_id = ?1
                    AND contacts.is_deleted = 0
                ORDER BY contacts.display_name COLLATE NOCASE,
                    contact_emails.is_primary DESC,
                    contact_emails.address COLLATE NOCASE
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([group_id.to_string()], |row| {
                Ok((
                    parse_uuid_column(row, 0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| storage_error(&error))?;
        let mut seen_contacts = std::collections::HashSet::new();
        let mut seen_addresses = std::collections::HashSet::new();
        let mut deduplicated_count = 0_u32;
        let mut recipients = Vec::new();
        for row in rows {
            let (contact_id, display_name, address) = row.map_err(|error| storage_error(&error))?;
            if !seen_contacts.insert(contact_id) {
                continue;
            }
            let normalized = normalize_contact_email(&address)?;
            if !seen_addresses.insert(normalized) {
                deduplicated_count = deduplicated_count.saturating_add(1);
                continue;
            }
            recipients.push(mailbox_core::EmailAddress {
                display_name: Some(display_name),
                address,
            });
        }
        Ok(ContactGroupExpansion {
            group_id,
            requires_confirmation: u32::try_from(recipients.len()).unwrap_or(u32::MAX)
                > confirmation_threshold,
            recipients,
            skipped_deleted_count,
            deduplicated_count,
        })
    }

    pub(crate) fn contact_group_by_id(
        &self,
        group_id: mailbox_core::ContactGroupId,
    ) -> AppResult<ContactGroup> {
        self.conn
            .query_row(
                "
                SELECT id, account_id, name, color, sort_order, rev
                FROM contact_groups
                WHERE id = ?1
                ",
                [group_id.to_string()],
                contact_group_from_row,
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => contact_group_not_found(group_id),
                other => storage_error(&other),
            })
    }

    pub(crate) fn deleted_group_member_count(
        &self,
        group_id: mailbox_core::ContactGroupId,
    ) -> AppResult<u32> {
        let count = self
            .conn
            .query_row(
                "
                SELECT COUNT(*)
                FROM contact_group_members
                JOIN contacts ON contacts.id = contact_group_members.contact_id
                WHERE contact_group_members.group_id = ?1
                    AND contacts.is_deleted = 1
                ",
                [group_id.to_string()],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|error| storage_error(&error))?;
        i64_to_u32(count)
    }
}
