use crate::*;

impl MailboxStore {
    /// 按 path 精确设置 parent（EWS 用 `ews:{id}` 映射）。
    ///
    /// # Errors
    ///
    /// 更新失败时返回错误。
    pub fn set_folder_parent(
        &self,
        folder_id: mailbox_core::FolderId,
        parent_id: Option<mailbox_core::FolderId>,
    ) -> AppResult<()> {
        self.conn
            .execute(
                "UPDATE folders SET parent_id = ?1 WHERE id = ?2",
                (parent_id.map(|id| id.to_string()), folder_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 判断 `maybe_descendant_id` 是否为 `ancestor_id` 自身或其子孙（沿 `parent_id` 上行）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn folder_is_self_or_descendant(
        &self,
        ancestor_id: mailbox_core::FolderId,
        maybe_descendant_id: mailbox_core::FolderId,
    ) -> AppResult<bool> {
        if ancestor_id == maybe_descendant_id {
            return Ok(true);
        }
        let mut current = Some(maybe_descendant_id);
        // 防御环：最多走账户文件夹数上限。
        for _ in 0..10_000 {
            let Some(id) = current else {
                return Ok(false);
            };
            if id == ancestor_id {
                return Ok(true);
            }
            let parent: Option<String> = self
                .conn
                .query_row(
                    "SELECT parent_id FROM folders WHERE id = ?1",
                    [id.to_string()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|error| storage_error(&error))?
                .flatten();
            current = parent
                .as_deref()
                .and_then(|raw| uuid::Uuid::parse_str(raw).ok());
        }
        Ok(false)
    }

    /// 同账户下是否已存在给定 path（可排除自身）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn folder_path_exists(
        &self,
        account_id: mailbox_core::AccountId,
        path: &str,
        exclude_folder_id: Option<mailbox_core::FolderId>,
    ) -> AppResult<bool> {
        let count: i64 = if let Some(exclude) = exclude_folder_id {
            self.conn
                .query_row(
                    "SELECT COUNT(*) FROM folders
                     WHERE account_id = ?1 AND path = ?2 AND id != ?3",
                    params![account_id.to_string(), path, exclude.to_string()],
                    |row| row.get(0),
                )
                .map_err(|error| storage_error(&error))?
        } else {
            self.conn
                .query_row(
                    "SELECT COUNT(*) FROM folders WHERE account_id = ?1 AND path = ?2",
                    params![account_id.to_string(), path],
                    |row| row.get(0),
                )
                .map_err(|error| storage_error(&error))?
        };
        Ok(count > 0)
    }

    /// 列出账户内文件夹的本地排序值（无 meta 则不出现在 map 中）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn list_folder_sort_orders(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<std::collections::HashMap<mailbox_core::FolderId, i64>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT m.folder_id, m.sort_order
                 FROM folder_local_meta m
                 INNER JOIN folders f ON f.id = m.folder_id
                 WHERE f.account_id = ?1 AND m.sort_order IS NOT NULL",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map([account_id.to_string()], |row| {
                let id_raw: String = row.get(0)?;
                let order: i64 = row.get(1)?;
                Ok((id_raw, order))
            })
            .map_err(|error| storage_error(&error))?;
        let mut map = std::collections::HashMap::new();
        for row in rows {
            let (id_raw, order) = row.map_err(|error| storage_error(&error))?;
            if let Ok(id) = uuid::Uuid::parse_str(&id_raw) {
                map.insert(id, order);
            }
        }
        Ok(map)
    }

    /// 将同一父级下的兄弟按给定顺序写入 `sort_order`（0..n-1）。
    ///
    /// `parent_id = None` 表示账户根。只更新列表中出现的文件夹；调用方应传入完整兄弟序。
    ///
    /// # Errors
    ///
    /// 写入失败时返回错误。
    pub fn reorder_folder_siblings(
        &self,
        ordered_folder_ids: &[mailbox_core::FolderId],
    ) -> AppResult<()> {
        self.folder_transaction(
            |error| error,
            || {
                for (index, folder_id) in ordered_folder_ids.iter().enumerate() {
                    let sort_order = i64::try_from(index).unwrap_or(i64::MAX);
                    self.conn.execute(
                "INSERT INTO folder_local_meta (folder_id, color, local_only, sort_order)
                 VALUES (?1, NULL, 0, ?2)
                 ON CONFLICT(folder_id) DO UPDATE SET sort_order = excluded.sort_order",
                params![folder_id.to_string(), sort_order],
            )
            .map_err(|error| storage_error(&error))?;
                }
                Ok(())
            },
        )
    }

    /// 列出同账户、同一 `parent_id` 下的文件夹（根用 `None`）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn list_folder_children(
        &self,
        account_id: mailbox_core::AccountId,
        parent_id: Option<mailbox_core::FolderId>,
    ) -> AppResult<Vec<Folder>> {
        let folders = self.list_folders(account_id)?;
        Ok(folders
            .into_iter()
            .filter(|folder| folder.parent_id == parent_id)
            .collect())
    }

    /// 收集文件夹自身及全部后代 id（同账户、基于 `parent_id` 树）。
    ///
    /// # Errors
    ///
    /// 当文件夹不存在或查询失败时返回错误。
    pub fn folder_ids_with_descendants(
        &self,
        root_folder_id: mailbox_core::FolderId,
    ) -> AppResult<Vec<mailbox_core::FolderId>> {
        let root = self.folder_by_id(root_folder_id)?;
        let folders = self.list_folders(root.account_id)?;
        let mut by_parent: std::collections::HashMap<
            Option<mailbox_core::FolderId>,
            Vec<mailbox_core::FolderId>,
        > = std::collections::HashMap::new();
        for folder in &folders {
            by_parent
                .entry(folder.parent_id)
                .or_default()
                .push(folder.id);
        }
        let mut out = Vec::new();
        let mut stack = vec![root_folder_id];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            out.push(id);
            if let Some(children) = by_parent.get(&Some(id)) {
                for child in children {
                    stack.push(*child);
                }
            }
        }
        Ok(out)
    }
}
