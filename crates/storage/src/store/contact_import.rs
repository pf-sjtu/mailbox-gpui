use crate::*;

impl MailboxStore {
    /// 导入企业地址簿联系人缓存。
    ///
    /// # Errors
    ///
    /// 当数据库查询或写入失败时返回错误。
    pub fn import_enterprise_contacts(
        &self,
        account_id: mailbox_core::AccountId,
        records: &[ContactRecord],
    ) -> AppResult<ContactImportResult> {
        let mut result = empty_import_result();
        for source in records {
            let mut record = source.clone();
            record.contact.account_id = account_id;
            record.contact.source = ContactSource::Enterprise;
            let mut conflict = false;
            let email_addresses = record
                .emails
                .iter()
                .map(|email| email.address.clone())
                .collect::<Vec<_>>();
            for address in email_addresses {
                if let Some(existing_id) = self.contact_id_by_email(&address)? {
                    let existing = self.contact_by_id(existing_id)?;
                    if existing.contact.source == ContactSource::Enterprise {
                        record.contact.id = existing_id;
                        for item in &mut record.emails {
                            item.contact_id = existing_id;
                        }
                        for item in &mut record.phones {
                            item.contact_id = existing_id;
                        }
                    } else {
                        conflict = true;
                    }
                }
            }
            if conflict {
                result.skipped_conflict_count = result.skipped_conflict_count.saturating_add(1);
                continue;
            }
            match self.upsert_contact(&record) {
                Ok(()) => result.imported_count = result.imported_count.saturating_add(1),
                Err(error) => {
                    result.failed_count = result.failed_count.saturating_add(1);
                    result.failures.push(error.to_string());
                }
            }
        }
        Ok(result)
    }

    /// 导入 vCard 3.0/4.0 联系人。
    ///
    /// # Errors
    ///
    /// 当数据库查询或写入失败时返回错误。
    pub fn import_vcard_contacts(
        &self,
        account_id: mailbox_core::AccountId,
        input: &str,
    ) -> AppResult<ContactImportResult> {
        let mut result = empty_import_result();
        for parsed in parse_vcard_records(account_id, input) {
            match parsed {
                Ok(record) => {
                    let conflict = record.emails.iter().any(|email| {
                        self.contact_id_by_email(&email.address)
                            .ok()
                            .flatten()
                            .is_some()
                    });
                    if conflict {
                        result.skipped_conflict_count =
                            result.skipped_conflict_count.saturating_add(1);
                        continue;
                    }
                    match self.upsert_contact(&record) {
                        Ok(()) => {
                            result.imported_count = result.imported_count.saturating_add(1);
                            result.imported_ids.push(record.contact.id);
                        }
                        Err(error) => {
                            result.failed_count = result.failed_count.saturating_add(1);
                            result.failures.push(error.to_string());
                        }
                    }
                }
                Err(error) => {
                    result.failed_count = result.failed_count.saturating_add(1);
                    result.failures.push(error);
                }
            }
        }
        Ok(result)
    }

    /// 导出联系人为 vCard 3.0 文本。
    ///
    /// # Errors
    ///
    /// 当联系人不存在或查询失败时返回错误。
    pub fn export_vcard_contacts(
        &self,
        contact_ids: &[mailbox_core::ContactId],
    ) -> AppResult<String> {
        let mut output = String::new();
        for contact_id in contact_ids {
            let record = self.contact_by_id(*contact_id)?;
            output.push_str(&render_vcard_record(&record));
        }
        Ok(output)
    }
}
