use crate::*;
use uuid::Uuid;

// 旧版本把名称推断写进同一证据；旧记录不能授权永久删除。
const IMAP_FOLDER_ROLE: &str = "imap_server_folder_role";
pub(super) const IMAP_HIERARCHY: &str = "imap_list_hierarchy";
const USER_EMPTY_ROLE: &str = "user_empty_folder_role";

impl MailboxStore {
    /// 以完整 LIST 的结果更新该账户的角色证据，过期路径不再匹配。
    ///
    /// # Errors
    ///
    /// 查询或写入失败时返回存储错误。
    pub fn persist_imap_folder_roles(&self, account_id: Uuid, folders: &[Folder]) -> AppResult<()> {
        let entries: Vec<_> = folders
            .iter()
            .cloned()
            .map(|folder| (folder, None))
            .collect();
        self.persist_imap_list(account_id, &entries, false)
    }

    /// 持久化完整 LIST 中各路径对应的分隔符及角色。
    pub fn persist_imap_folder_discovery(
        &self,
        account_id: Uuid,
        folders: &[(Folder, Option<char>)],
    ) -> AppResult<()> {
        self.persist_imap_list(account_id, folders, true)
    }

    fn persist_imap_list(
        &self,
        account_id: Uuid,
        folders: &[(Folder, Option<char>)],
        has_hierarchy: bool,
    ) -> AppResult<()> {
        let by_path: HashMap<_, _> = folders
            .iter()
            .map(|(folder, delimiter)| ((folder.path.as_str(), *delimiter), folder.id))
            .collect();
        let mut roles = Vec::with_capacity(folders.len());
        let mut ids = HashMap::with_capacity(folders.len());
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        for (folder, delimiter) in folders {
            let mut row = folder.clone();
            row.parent_id = None;
            let persisted = self.upsert_remote_folder_in_transaction(&row)?;
            ids.insert(folder.id, persisted.id);
            let parent = if has_hierarchy {
                delimiter.and_then(|delimiter| {
                    let (parent, _) = folder.path.rsplit_once(delimiter)?;
                    by_path.get(&(parent, Some(delimiter))).copied()
                })
            } else {
                folder.parent_id
            };
            roles.push((
                persisted.id,
                parent,
                *delimiter,
                format!(
                    "{}:{}",
                    folder.special_use.map_or("", SpecialUse::as_str),
                    persisted.path
                ),
            ));
        }
        tx.execute(
            "DELETE FROM protocol_folder_sync_states
             WHERE account_id=?1 AND (kind=?2 OR (?3 AND kind=?4))",
            (
                account_id.to_string(),
                IMAP_FOLDER_ROLE,
                has_hierarchy,
                IMAP_HIERARCHY,
            ),
        )
        .map_err(|error| storage_error(&error))?;
        for (id, parent, delimiter, state) in roles {
            self.set_folder_parent(id, parent.and_then(|parent| ids.get(&parent).copied()))?;
            self.set_protocol_folder_sync_state(account_id, id, IMAP_FOLDER_ROLE, &state)?;
            if has_hierarchy {
                self.set_imap_folder_hierarchy(account_id, id, delimiter)?;
            }
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 最近一次 LIST 中的层级证据，内层为空表示服务器报告 NIL。
    pub fn imap_folder_hierarchy(&self, folder: &Folder) -> AppResult<Option<Option<char>>> {
        let state =
            self.protocol_folder_sync_state(folder.account_id, folder.id, IMAP_HIERARCHY)?;
        Ok(state.as_deref().and_then(|state| {
            let mut chars = state.chars();
            let delimiter = chars.next();
            chars.as_str().is_empty().then_some(delimiter)
        }))
    }

    /// 保存 LIST 提供的层级，或新建目录沿用的命名空间证据。
    pub fn set_imap_folder_hierarchy(
        &self,
        account_id: Uuid,
        folder_id: Uuid,
        delimiter: Option<char>,
    ) -> AppResult<()> {
        self.set_protocol_folder_sync_state(
            account_id,
            folder_id,
            IMAP_HIERARCHY,
            &delimiter.map_or_else(String::new, |delimiter| delimiter.to_string()),
        )
    }

    /// 当前文件夹在最近一次 LIST 中报告的层级分隔符。
    pub fn imap_folder_delimiter(&self, folder: &Folder) -> AppResult<Option<char>> {
        Ok(self.imap_folder_hierarchy(folder)?.flatten())
    }

    /// 最近一次完整 LIST 中针对当前路径的角色。外层为空表示待重新发现。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn imap_folder_role(&self, folder: &Folder) -> AppResult<Option<Option<SpecialUse>>> {
        let state =
            self.protocol_folder_sync_state(folder.account_id, folder.id, IMAP_FOLDER_ROLE)?;
        Ok(state
            .as_deref()
            .and_then(|state| state.split_once(':'))
            .filter(|(_, path)| *path == folder.path)
            .map(|(role, _)| SpecialUse::parse(role)))
    }

    /// 返回当前路径上由用户指定的清空角色和 IMAP 身份。
    pub fn user_empty_folder_role(&self, folder: &Folder) -> AppResult<Option<(SpecialUse, u64)>> {
        let state =
            self.protocol_folder_sync_state(folder.account_id, folder.id, USER_EMPTY_ROLE)?;
        Ok(state.as_deref().and_then(|state| {
            if let Some(encoded) = state.strip_prefix("v2:") {
                let (role, validity, path, name, parent): (
                    String,
                    u64,
                    String,
                    String,
                    Option<Uuid>,
                ) = serde_json::from_str(encoded).ok()?;
                let role = SpecialUse::parse(&role)?;
                return (path == folder.path
                    && name == folder.name
                    && parent == folder.parent_id
                    && matches!(role, SpecialUse::Trash | SpecialUse::Junk))
                .then_some((role, validity));
            }
            if folder.path.starts_with("ews:") {
                return None;
            }
            let mut parts = state.splitn(3, ':');
            let role = SpecialUse::parse(parts.next()?)?;
            let validity = parts.next()?.parse().ok()?;
            let path = parts.next()?;
            (path == folder.path && matches!(role, SpecialUse::Trash | SpecialUse::Junk))
                .then_some((role, validity))
        }))
    }

    /// 保存或撤销用户指定，记录当时的路径与 UIDVALIDITY。
    pub fn set_user_empty_folder_role(
        &self,
        folder: &Folder,
        role: Option<(SpecialUse, u64)>,
    ) -> AppResult<()> {
        if let Some((role, validity)) = role {
            let identity = serde_json::json!([
                role.as_str(),
                validity,
                folder.path,
                folder.name,
                folder.parent_id
            ]);
            return self.set_protocol_folder_sync_state(
                folder.account_id,
                folder.id,
                USER_EMPTY_ROLE,
                &format!("v2:{identity}"),
            );
        }
        self.conn
            .execute(
                "DELETE FROM protocol_folder_sync_states
             WHERE account_id=?1 AND folder_id=?2 AND kind=?3",
                (
                    folder.account_id.to_string(),
                    folder.id.to_string(),
                    USER_EMPTY_ROLE,
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 判断远端项目是否仍属于此夹，且当前没有其本地优先操作。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn protocol_remote_message_change_allowed(
        &self,
        account_id: Uuid,
        folder_id: Uuid,
        message_id: Uuid,
        delete: bool,
    ) -> AppResult<bool> {
        self.conn.query_row(
            "SELECT EXISTS(
               SELECT 1 FROM messages m WHERE m.account_id=?1 AND m.folder_id=?2 AND m.id=?3
               AND NOT EXISTS(SELECT 1 FROM outbox_operations o
                   WHERE o.account_id=m.account_id AND o.status NOT IN ('done','failed_reconciliation')
                   AND instr(o.payload_json, m.id)>0)
               AND (?4=0 OR (
                   m.pinned=0 AND NOT EXISTS(SELECT 1 FROM message_labels l WHERE l.message_id=m.id)
                   AND NOT EXISTS(SELECT 1 FROM message_ai_summaries s WHERE s.message_id=m.id
                       AND (s.reviewed!=0 OR s.importance_adjust>0))
                   AND NOT EXISTS(SELECT 1 FROM scheduled_sends ss WHERE ss.draft_message_id=m.id
                       AND ss.status IN ('pending','sending'))
               ))
             )",
            (account_id.to_string(), folder_id.to_string(), message_id.to_string(), delete),
            |row| row.get(0),
        ).map_err(|error| storage_error(&error))
    }

    /// 读取某协议在指定文件夹的持久同步状态。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn protocol_folder_sync_state(
        &self,
        account_id: Uuid,
        folder_id: Uuid,
        kind: &str,
    ) -> AppResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT state FROM protocol_folder_sync_states
                 WHERE account_id = ?1 AND folder_id = ?2 AND kind = ?3",
                (account_id.to_string(), folder_id.to_string(), kind),
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 在对应邮件页提交后持久化协议游标。
    ///
    /// # Errors
    ///
    /// 文件夹与账户不匹配或数据库写入失败时返回错误。
    pub fn set_protocol_folder_sync_state(
        &self,
        account_id: Uuid,
        folder_id: Uuid,
        kind: &str,
        state: &str,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "INSERT INTO protocol_folder_sync_states(account_id, folder_id, kind, state)
             SELECT account_id, id, ?3, ?4 FROM folders WHERE account_id = ?1 AND id = ?2
             ON CONFLICT(account_id, folder_id, kind) DO UPDATE SET state = excluded.state",
                (account_id.to_string(), folder_id.to_string(), kind, state),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(AppError::validation(
                "SYNC_FOLDER_STATE_MISMATCH",
                "同步状态所属账户或文件夹无效",
            ));
        }
        Ok(())
    }
}
