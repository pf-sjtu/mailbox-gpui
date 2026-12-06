use crate::*;

impl MailboxStore {
    /// 重命名本地专用目录的显示名称，避免级联修改旧共享路径前缀。
    ///
    /// # Errors
    ///
    /// 文件夹不存在或不再是本地专用目录时返回错误。
    pub fn rename_local_folder_display_name(
        &self,
        folder_id: mailbox_core::FolderId,
        name: &str,
    ) -> AppResult<()> {
        let changed = self.conn.execute(
            "UPDATE folders SET name = ?2 WHERE id = ?1 AND EXISTS (
                SELECT 1 FROM folder_local_meta m WHERE m.folder_id = folders.id AND m.local_only = 1
            )",
            (folder_id.to_string(), name),
        ).map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(folder_not_found(folder_id));
        }
        Ok(())
    }

    /// IMAP 风格换父：更新 path（级联子树）并设置 `parent_id`。
    ///
    /// `new_path` 为源文件夹在新父下的完整 path；`separator` 用于子树前缀替换。
    ///
    /// # Errors
    ///
    /// 不存在、目标 path 冲突或写入失败时返回错误。
    pub fn reparent_folder_imap(
        &self,
        folder_id: mailbox_core::FolderId,
        new_parent_id: Option<mailbox_core::FolderId>,
        new_path: &str,
        separator: char,
    ) -> AppResult<usize> {
        let folder = self.folder_by_id(folder_id)?;
        if self.folder_path_exists(folder.account_id, new_path, Some(folder_id))? {
            return Err(AppError::validation(
                "FOLDER_PATH_CONFLICT",
                format!("folder path already exists: {new_path}"),
            ));
        }
        if let Some(parent_id) = new_parent_id {
            if self.folder_is_self_or_descendant(folder_id, parent_id)? {
                return Err(AppError::validation(
                    "FOLDER_MOVE_CYCLE",
                    "cannot move folder into itself or its descendant",
                ));
            }
            let parent = self.folder_by_id(parent_id)?;
            if parent.account_id != folder.account_id {
                return Err(AppError::validation(
                    "FOLDER_MOVE_CROSS_ACCOUNT",
                    "cannot move folder across accounts",
                ));
            }
            if parent
                .path
                .starts_with(&format!("{}{separator}", folder.path))
            {
                return Err(AppError::validation(
                    "FOLDER_MOVE_CYCLE",
                    "cannot move folder into its descendant path",
                ));
            }
        }
        self.rewrite_imap_folder(
            &folder,
            &folder.name,
            new_path,
            Some(separator),
            new_parent_id,
        )
    }

    /// EWS 风格换父：只改 `parent_id`，不改 `path`（path 为 `ews:{FolderId}`）。
    ///
    /// # Errors
    ///
    /// 环、跨账户或不存在时返回错误。
    pub fn reparent_folder_ews(
        &self,
        folder_id: mailbox_core::FolderId,
        new_parent_id: Option<mailbox_core::FolderId>,
    ) -> AppResult<()> {
        let folder = self.folder_by_id(folder_id)?;
        if let Some(parent_id) = new_parent_id {
            if self.folder_is_self_or_descendant(folder_id, parent_id)? {
                return Err(AppError::validation(
                    "FOLDER_MOVE_CYCLE",
                    "cannot move folder into itself or its descendant",
                ));
            }
            let parent = self.folder_by_id(parent_id)?;
            if parent.account_id != folder.account_id {
                return Err(AppError::validation(
                    "FOLDER_MOVE_CROSS_ACCOUNT",
                    "cannot move folder across accounts",
                ));
            }
        }
        self.set_folder_parent(folder_id, new_parent_id)
    }

    /// 本地重命名文件夹：更新自身 name/path，并级联更新所有子文件夹路径前缀。
    ///
    /// `separator` 为服务端层级分隔符（如 `/` 或 `.`）。返回受影响的文件夹总数
    /// （含自身）。服务端重命名由 outbox 回放完成，本方法只改本地缓存。
    ///
    /// # Errors
    ///
    /// 当文件夹不存在、目标路径冲突或写入失败时返回错误。
    pub fn rename_folder_local(
        &self,
        folder_id: mailbox_core::FolderId,
        new_name: &str,
        new_path: &str,
        separator: Option<char>,
    ) -> AppResult<usize> {
        let folder = self.folder_by_id(folder_id)?;
        self.rewrite_imap_folder(&folder, new_name, new_path, separator, folder.parent_id)
    }

    fn rewrite_imap_folder(
        &self,
        folder: &Folder,
        new_name: &str,
        new_path: &str,
        separator: Option<char>,
        parent_id: Option<mailbox_core::FolderId>,
    ) -> AppResult<usize> {
        self.folder_transaction(
            |error| error,
            || {
                let mut affected = self
                    .conn
                    .execute(
                        "UPDATE folders SET name = ?1, path = ?2, parent_id = ?3 WHERE id = ?4",
                        params![
                            new_name,
                            new_path,
                            parent_id.map(|id| id.to_string()),
                            folder.id.to_string()
                        ],
                    )
                    .map_err(|error| storage_error(&error))?;
                if let Some(separator) = separator.filter(|_| folder.path != new_path) {
                    affected += rewrite_imap_descendant_paths(
                        &self.conn,
                        &folder.account_id.to_string(),
                        &folder.path,
                        new_path,
                        separator,
                    )?;
                }
                Ok(affected)
            },
        )
    }

    /// 本地删除文件夹（含其下邮件，依赖 FK 级联）。返回删除的文件夹数。
    ///
    /// 服务端删除由 outbox 回放完成；只读账号的服务端删除应在调用方拦截。
    /// 磁盘 blob 请用 [`Self::delete_folder_local_collect_orphaned_blobs`]。
    ///
    /// # Errors
    ///
    /// 当文件夹不存在或写入失败时返回错误。
    pub fn delete_folder_local(&self, folder_id: mailbox_core::FolderId) -> AppResult<usize> {
        let (n, _) = self.delete_folder_local_collect_orphaned_blobs(folder_id)?;
        Ok(n)
    }

    /// 删除本地文件夹并返回可清理的 orphan blob refs。
    ///
    /// # Errors
    ///
    /// 文件夹不存在或写入失败时返回错误。
    pub fn delete_folder_local_collect_orphaned_blobs(
        &self,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<(usize, Vec<String>)> {
        let candidates = self.folder_message_blob_refs(folder_id)?;
        let changed = self
            .conn
            .execute("DELETE FROM folders WHERE id = ?1", [folder_id.to_string()])
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(folder_not_found(folder_id));
        }
        let orphans = self.filter_orphaned_blob_refs(&candidates)?;
        Ok((changed, orphans))
    }

    /// 收集文件夹内全部邮件的 blob 引用。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn folder_message_blob_refs(
        &self,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<Vec<String>> {
        let mut refs = Vec::new();
        {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT body_ref FROM messages
                     WHERE folder_id = ?1 AND body_ref IS NOT NULL AND body_ref != ''",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map([folder_id.to_string()], |row| row.get::<_, String>(0))
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                refs.push(row.map_err(|error| storage_error(&error))?);
            }
        }
        {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT a.blob_ref FROM attachments a
                     INNER JOIN messages m ON m.id = a.message_id
                     WHERE m.folder_id = ?1",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map([folder_id.to_string()], |row| row.get::<_, String>(0))
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                refs.push(row.map_err(|error| storage_error(&error))?);
            }
        }
        refs.sort();
        refs.dedup();
        Ok(refs)
    }
}

pub(super) fn rewrite_imap_descendant_paths(
    conn: &rusqlite::Connection,
    account: &str,
    from: &str,
    to: &str,
    delimiter: char,
) -> AppResult<usize> {
    let prefix = format!("{from}{delimiter}");
    let replacement = format!("{to}{delimiter}");
    conn.execute(
        "UPDATE folders SET path = ?1 || substr(path, length(?2) + 1)
         WHERE account_id = ?3 AND substr(path, 1, length(?2)) = ?2 AND EXISTS (
            SELECT 1 FROM protocol_folder_sync_states AS list
            WHERE list.account_id = folders.account_id AND list.folder_id = folders.id
              AND list.kind = ?4 AND list.state = ?5)",
        (
            replacement,
            prefix,
            account,
            super::protocol_sync_state::IMAP_HIERARCHY,
            delimiter.to_string(),
        ),
    )
    .map_err(|error| storage_error(&error))
}
