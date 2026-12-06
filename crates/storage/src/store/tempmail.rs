use crate::*;

impl MailboxStore {
    /// 列出本地登记的临时邮箱地址，按创建时间倒序。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_temp_addresses(&self) -> AppResult<Vec<TempMailLocalAddress>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, address, domain, remote_id, label, created_epoch_secs
                 FROM temp_addresses ORDER BY created_epoch_secs DESC",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map([], temp_address_from_row)
            .map_err(|error| storage_error(&error))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| storage_error(&error))?;
        Ok(rows)
    }

    /// 写入/更新一个临时邮箱地址（按 address 唯一）。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn upsert_temp_address(&self, address: &TempMailLocalAddress) -> AppResult<()> {
        self.conn
            .execute(
                "INSERT INTO temp_addresses
                    (id, address, domain, remote_id, label, created_epoch_secs)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(address) DO UPDATE SET
                    remote_id = excluded.remote_id,
                    label = excluded.label",
                params![
                    address.id.to_string(),
                    address.address,
                    address.domain,
                    address.remote_id,
                    address.label,
                    address.created_epoch_secs,
                ],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 删除一个本地临时邮箱地址（用完即弃）。返回是否删除了记录。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn delete_temp_address(&self, id: mailbox_core::TempMailAddressId) -> AppResult<bool> {
        let changed = self
            .conn
            .execute("DELETE FROM temp_addresses WHERE id = ?1", [id.to_string()])
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }
}
