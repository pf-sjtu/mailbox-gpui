use crate::*;

impl MailboxStore {
    /// 写入本地专用目录和它的标记，避免同步看到未标记的目录。
    ///
    /// # Errors
    ///
    /// 目录冲突或数据库写入失败时返回错误。
    pub fn insert_local_folder(&self, folder: &Folder) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        self.insert_folder(folder)?;
        self.upsert_folder_local_meta(&FolderLocalMeta {
            folder_id: folder.id,
            color: None,
            local_only: true,
            sort_order: None,
        })?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 新增文件夹元数据。
    ///
    /// # Errors
    ///
    /// 当所属账户不存在、路径冲突或写入失败时返回 `AppError::Storage`。
    pub fn insert_folder(&self, folder: &Folder) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO folders (id, account_id, name, path, special_use, subscribed, parent_id)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ",
                (
                    folder.id.to_string(),
                    folder.account_id.to_string(),
                    &folder.name,
                    &folder.path,
                    folder.special_use.map(special_use_as_str),
                    i64::from(folder.subscribed),
                    folder.parent_id.map(|id| id.to_string()),
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 新增或更新文件夹元数据；按 `(account_id, path)` 保持服务端路径稳定。
    ///
    /// # Errors
    ///
    /// 当所属账户不存在或写入失败时返回 `AppError::Storage`。
    pub fn upsert_folder(&self, folder: &Folder) -> AppResult<Folder> {
        self.conn
            .execute(
                "
                INSERT INTO folders (id, account_id, name, path, special_use, subscribed, parent_id)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ON CONFLICT(account_id, path) DO UPDATE SET
                    name = excluded.name,
                    special_use = excluded.special_use,
                    subscribed = excluded.subscribed,
                    parent_id = excluded.parent_id
                ",
                (
                    folder.id.to_string(),
                    folder.account_id.to_string(),
                    &folder.name,
                    &folder.path,
                    folder.special_use.map(SpecialUse::as_str),
                    i64::from(folder.subscribed),
                    folder.parent_id.map(|id| id.to_string()),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        self.conn
            .query_row(
                "
                SELECT id, account_id, name, path, special_use, subscribed, parent_id
                FROM folders
                WHERE account_id = ?1 AND path = ?2
                ",
                (folder.account_id.to_string(), &folder.path),
                folder_from_row,
            )
            .map_err(|error| storage_error(&error))
    }

    /// 写入发现的远端目录。旧本地专用目录占用相同路径时，仅为它更换内部路径。
    ///
    /// # Errors
    ///
    /// 查询或更新失败时返回存储错误。
    pub fn upsert_remote_folder(&self, folder: &Folder) -> AppResult<Folder> {
        self.folder_transaction(
            |error| error,
            || self.upsert_remote_folder_in_transaction(folder),
        )
    }

    pub(super) fn upsert_remote_folder_in_transaction(&self, folder: &Folder) -> AppResult<Folder> {
        let local_id: Option<String> = self
            .conn
            .query_row(
                "SELECT f.id FROM folders f JOIN folder_local_meta m ON m.folder_id = f.id
                 WHERE f.account_id = ?1 AND f.path = ?2 AND m.local_only = 1",
                (folder.account_id.to_string(), &folder.path),
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| storage_error(&error))?;
        let Some(local_id) = local_id else {
            return self.upsert_folder(folder);
        };
        self.conn
            .execute(
                "UPDATE folders SET path = ?1 WHERE id = ?2 AND path = ?3",
                (
                    format!("local:{}", uuid::Uuid::new_v4()),
                    local_id,
                    &folder.path,
                ),
            )
            .map_err(|error| storage_error(&error))?;
        self.upsert_folder(folder)
    }

    /// 原子提交目录改动及其本地附属写入。已有事务内的目录操作共享外层提交边界。
    ///
    /// # Errors
    ///
    /// 事务或操作任一步失败时返回错误，外层调用负责传播错误。
    pub fn folder_transaction<T, E>(
        &self,
        map_error: impl Fn(AppError) -> E,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        if !self.conn.is_autocommit() {
            return operation();
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| map_error(storage_error(&error)))?;
        let result = operation()?;
        tx.commit()
            .map_err(|error| map_error(storage_error(&error)))?;
        Ok(result)
    }

    /// 列出指定账户的文件夹，供账户侧栏和同步范围决策使用。
    ///
    /// # Errors
    ///
    /// 当查询失败、UUID 或特殊用途字段非法时返回错误。
    pub fn list_folders(&self, account_id: mailbox_core::AccountId) -> AppResult<Vec<Folder>> {
        self.list_folders_scoped(account_id, true)
    }

    /// 列出可用于 IMAP、Exchange 等远端目录同步的缓存记录。
    ///
    /// # Errors
    ///
    /// 查询失败或持久目录字段非法时返回错误。
    pub fn list_remote_folders(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<Folder>> {
        self.list_folders_scoped(account_id, false)
    }

    fn list_folders_scoped(
        &self,
        account_id: mailbox_core::AccountId,
        include_local: bool,
    ) -> AppResult<Vec<Folder>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, name, path, special_use, subscribed, parent_id
                FROM folders
                WHERE account_id = ?1
                    AND (?2 OR NOT EXISTS (
                        SELECT 1 FROM folder_local_meta m WHERE m.folder_id = folders.id AND m.local_only = 1
                    ))
                ORDER BY
                    CASE special_use
                        WHEN 'inbox' THEN 0
                        WHEN 'sent' THEN 1
                        WHEN 'drafts' THEN 2
                        WHEN 'junk' THEN 3
                        WHEN 'trash' THEN 4
                        WHEN 'archive' THEN 5
                        ELSE 6
                    END,
                    path COLLATE NOCASE,
                    name COLLATE NOCASE
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((account_id.to_string(), include_local), folder_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 仅取受影响账户的 Inbox ID，避免同步完成后解码整棵文件夹树。
    ///
    /// # Errors
    ///
    /// 当数据库读取失败或 Inbox ID 无效时返回错误。
    pub fn inbox_folder_ids_for_accounts(
        &self,
        accounts: &[mailbox_core::AccountId],
    ) -> AppResult<Vec<mailbox_core::FolderId>> {
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT id FROM folders WHERE account_id = ?1 AND special_use = 'inbox'",
            )
            .map_err(|error| storage_error(&error))?;
        let mut ids = Vec::new();
        for account in accounts {
            let rows = statement
                .query_map([account.to_string()], |row| parse_uuid_column(row, 0))
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                ids.push(row.map_err(|error| storage_error(&error))?);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }

    /// 统计某账户每个文件夹的未读邮件数（仅含有未读的文件夹）。
    ///
    /// # Errors
    ///
    /// 当查询失败或 UUID 非法时返回错误。
    pub fn unread_counts_by_account(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<(mailbox_core::FolderId, u32)>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT m.folder_id, COUNT(*)
                FROM messages m
                JOIN folders f ON m.folder_id = f.id
                WHERE f.account_id = ?1 AND m.seen = 0
                GROUP BY m.folder_id
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], |row| {
                let folder_id: String = row.get(0)?;
                let count: i64 = row.get(1)?;
                Ok((folder_id, count))
            })
            .map_err(|error| storage_error(&error))?;
        let mut out = Vec::new();
        for row in rows {
            let (folder_id, count) = row.map_err(|error| storage_error(&error))?;
            let folder_id =
                uuid::Uuid::parse_str(&folder_id).map_err(|error| AppError::Storage {
                    code: "INVALID_FOLDER_ID".to_owned(),
                    message: error.to_string(),
                    retryable: false,
                })?;
            out.push((folder_id, u32::try_from(count).unwrap_or(u32::MAX)));
        }
        Ok(out)
    }

    /// 根据本地文件夹 ID 读取文件夹。
    ///
    /// # Errors
    ///
    /// 当查询失败、UUID 或特殊用途字段非法时返回错误；文件夹不存在时返回 `NotFound`。
    pub fn folder_by_id(&self, folder_id: mailbox_core::FolderId) -> AppResult<Folder> {
        self.conn
            .query_row(
                "
                SELECT id, account_id, name, path, special_use, subscribed, parent_id
                FROM folders
                WHERE id = ?1
                ",
                [folder_id.to_string()],
                folder_from_row,
            )
            .map_err(|error| {
                if matches!(error, rusqlite::Error::QueryReturnedNoRows) {
                    folder_not_found(folder_id)
                } else {
                    storage_error(&error)
                }
            })
    }

    /// 更新文件夹订阅状态。取消订阅仅影响本地同步范围与默认视图，不删除缓存。
    ///
    /// # Errors
    ///
    /// 当文件夹不存在或写入失败时返回错误。
    pub fn update_folder_subscription(
        &self,
        folder_id: mailbox_core::FolderId,
        subscribed: bool,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE folders SET subscribed = ?1 WHERE id = ?2",
                (i64::from(subscribed), folder_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(folder_not_found(folder_id));
        }
        Ok(())
    }

    /// 手动指定或清除文件夹特殊用途。
    ///
    /// # Errors
    ///
    /// 当文件夹不存在或写入失败时返回错误。
    pub fn set_folder_special_use(
        &self,
        folder_id: mailbox_core::FolderId,
        special_use: Option<SpecialUse>,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE folders SET special_use = ?1 WHERE id = ?2",
                (special_use.map(SpecialUse::as_str), folder_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(folder_not_found(folder_id));
        }
        Ok(())
    }

    /// 读取文件夹本地元数据（彩色标签、仅本地标记、本地排序）。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn folder_local_meta(
        &self,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<Option<FolderLocalMeta>> {
        self.conn
            .query_row(
                "SELECT folder_id, color, local_only, sort_order
                 FROM folder_local_meta WHERE folder_id = ?1",
                [folder_id.to_string()],
                folder_local_meta_from_row,
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 批量读取账户内已配置的目录元数据。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn list_folder_local_metadata(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<std::collections::HashMap<mailbox_core::FolderId, FolderLocalMeta>> {
        let mut query = self
            .conn
            .prepare(
                "SELECT m.folder_id, m.color, m.local_only, m.sort_order
                 FROM folder_local_meta m
                 INNER JOIN folders f ON f.id = m.folder_id
                 WHERE f.account_id = ?1",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = query
            .query_map([account_id.to_string()], folder_local_meta_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.map(|row| {
            let meta = row.map_err(|error| storage_error(&error))?;
            Ok((meta.folder_id, meta))
        })
        .collect()
    }

    /// 写入/更新文件夹本地元数据。
    ///
    /// # Errors
    ///
    /// 当文件夹不存在或写入失败时返回错误。
    pub fn upsert_folder_local_meta(&self, meta: &FolderLocalMeta) -> AppResult<()> {
        self.conn
            .execute(
                "INSERT INTO folder_local_meta (folder_id, color, local_only, sort_order)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(folder_id) DO UPDATE SET
                    color = excluded.color,
                    local_only = excluded.local_only,
                    sort_order = excluded.sort_order",
                params![
                    meta.folder_id.to_string(),
                    meta.color,
                    i64::from(meta.local_only),
                    meta.sort_order,
                ],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 按同步范围筛选文件夹：`subscribed_only` 仅返回已订阅文件夹，否则全部。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn folders_in_sync_scope(
        &self,
        account_id: mailbox_core::AccountId,
        subscribed_only: bool,
    ) -> AppResult<Vec<Folder>> {
        let folders = self.list_folders(account_id)?;
        Ok(if subscribed_only {
            folders.into_iter().filter(|f| f.subscribed).collect()
        } else {
            folders
        })
    }
}
