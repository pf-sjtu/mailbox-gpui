use crate::*;

impl MailboxStore {
    /// 按排序值与名称列出保存搜索，保留不可用的历史账户标识。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_saved_searches(&self) -> AppResult<Vec<SavedSearch>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, COALESCE(account_id, unavailable_account_id), name, query, color, sort_order
                 FROM saved_searches ORDER BY sort_order, name, id",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map([], saved_search_from_row)
            .map_err(|error| storage_error(&error))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| storage_error(&error))?;
        Ok(rows)
    }

    /// 写入/更新一个保存搜索。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn upsert_saved_search(&self, search: &SavedSearch) -> AppResult<()> {
        self.conn
            .execute(
                "INSERT INTO saved_searches (id, account_id, name, query, color, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                    account_id = excluded.account_id,
                    unavailable_account_id = NULL,
                    name = excluded.name,
                    query = excluded.query,
                    color = excluded.color,
                    sort_order = excluded.sort_order",
                params![
                    search.id.to_string(),
                    search.account_id.map(|id| id.to_string()),
                    search.name,
                    search.query,
                    search.color,
                    search.sort_order,
                ],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 删除一个保存搜索。返回是否删除了记录。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn delete_saved_search(&self, id: mailbox_core::SavedSearchId) -> AppResult<bool> {
        let changed = self
            .conn
            .execute("DELETE FROM saved_searches WHERE id = ?1", [id.to_string()])
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// 列出适用于某账户的发件人过滤规则（账户级 + 全局 `account_id IS NULL`）。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_sender_filters(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<SenderFilter>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, account_id, kind, scope, pattern FROM sender_filters
                 WHERE account_id = ?1 OR account_id IS NULL
                 ORDER BY created_at",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map([account_id.to_string()], sender_filter_from_row)
            .map_err(|error| storage_error(&error))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| storage_error(&error))?;
        Ok(rows)
    }

    /// 写入/更新一条发件人过滤规则。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn upsert_sender_filter(&self, filter: &SenderFilter) -> AppResult<()> {
        // 不能仅靠 ON CONFLICT：SQLite UNIQUE 约束中 NULL≠NULL，全局规则(account_id=NULL)
        // 永不冲突会产生重复行。改为 null-safe 的先删后插，对账户级/全局规则都幂等。
        let account_id = filter.account_id.map(|id| id.to_string());
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        tx.execute(
            "DELETE FROM sender_filters
             WHERE account_id IS ?1 AND kind = ?2 AND scope = ?3 AND pattern = ?4",
            params![
                account_id,
                filter.kind.as_str(),
                filter.scope.as_str(),
                filter.pattern
            ],
        )
        .map_err(|error| storage_error(&error))?;
        tx.execute(
            "INSERT INTO sender_filters (id, account_id, kind, scope, pattern)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                filter.id.to_string(),
                account_id,
                filter.kind.as_str(),
                filter.scope.as_str(),
                filter.pattern,
            ],
        )
        .map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 删除一条发件人过滤规则。返回是否删除了记录。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn delete_sender_filter(&self, id: uuid::Uuid) -> AppResult<bool> {
        let changed = self
            .conn
            .execute("DELETE FROM sender_filters WHERE id = ?1", [id.to_string()])
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }
}
