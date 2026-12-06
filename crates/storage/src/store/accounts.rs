use crate::*;

impl MailboxStore {
    /// 是否明确将账户设为仅收信。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn is_account_receive_only(&self, account_id: mailbox_core::AccountId) -> AppResult<bool> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM account_receive_only WHERE account_id = ?1)",
                [account_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))
    }

    /// 事务化地保存账户连接配置，并在最后发布已激活状态。
    ///
    /// # Errors
    ///
    /// 账户正处于删除流程，或任一写入失败时返回错误。
    pub fn activate_prepared_account(
        &self,
        config: &AccountServerConfig,
        receive_only: bool,
    ) -> AppResult<()> {
        let account_id = config.account_id;
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        if self.account_status(account_id)? == AccountStatus::PendingCleanup {
            return Err(AppError::validation(
                "ACCOUNT_PENDING_CLEANUP",
                "账户正在删除",
            ));
        }
        self.upsert_account_server_config(config)?;
        tx.execute(
            if receive_only {
                "INSERT OR IGNORE INTO account_receive_only (account_id) VALUES (?1)"
            } else {
                "DELETE FROM account_receive_only WHERE account_id = ?1"
            },
            [account_id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        self.update_account_status(account_id, AccountStatus::Active)?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 按邮箱去重，并将账户、初始配置和默认身份一次写入。
    ///
    /// # Errors
    ///
    /// 邮箱已存在或写入失败时返回错误。
    pub fn insert_prepared_account(
        &self,
        account: &Account,
        config: &AccountServerConfig,
        identity: &Identity,
    ) -> AppResult<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM accounts WHERE email = ?1 COLLATE NOCASE)",
                [&account.email],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        if exists {
            return Err(AppError::validation(
                "ACCOUNT_EMAIL_EXISTS",
                "该邮箱已存在，请在账户设置中继续授权或重新连接",
            ));
        }
        self.insert_account(account)?;
        self.upsert_account_server_config(config)?;
        self.insert_identity(identity)?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 当前构建是否包含 `SQLCipher` 支持。
    #[must_use]
    pub const fn sqlcipher_available() -> bool {
        cfg!(feature = "sqlcipher")
    }

    /// 新增账户元数据。凭据不进入数据库。
    ///
    /// # Errors
    ///
    /// 当账户主键冲突或写入失败时返回 `AppError::Storage`。
    pub fn insert_account(&self, account: &Account) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO accounts (id, email, display_name, protocol, auth_type, status)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ",
                (
                    account.id.to_string(),
                    &account.email,
                    &account.display_name,
                    format!("{:?}", account.protocol),
                    format!("{:?}", account.auth_type),
                    account.status.as_str(),
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 读取全部账户元数据。
    ///
    /// # Errors
    ///
    /// 当查询失败或数据库中枚举值未知时返回错误。
    pub fn list_accounts(&self) -> AppResult<Vec<Account>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, email, display_name, protocol, auth_type, status
                FROM accounts
                ORDER BY COALESCE(sort_order, 2147483647), created_at, rowid
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([], account_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 主键定点读取单个账户；不需要全量 `list_accounts` 的命令路径使用。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。账户不存在时返回 `Ok(None)`。
    pub fn account_by_id(&self, account_id: mailbox_core::AccountId) -> AppResult<Option<Account>> {
        self.conn
            .query_row(
                "
                SELECT id, email, display_name, protocol, auth_type, status
                FROM accounts
                WHERE id = ?1
                ",
                [account_id.to_string()],
                account_from_row,
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 按给定顺序重排账户（侧栏显示顺序，`sort_order` 0..n-1）。
    ///
    /// 只更新列表中出现的账户；未出现的保持 `NULL`（排在末尾）。
    ///
    /// # Errors
    ///
    /// 写入失败时返回错误。
    pub fn reorder_accounts(
        &self,
        ordered_account_ids: &[mailbox_core::AccountId],
    ) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        for (index, account_id) in ordered_account_ids.iter().enumerate() {
            let sort_order = i64::try_from(index).unwrap_or(i64::MAX);
            tx.execute(
                "UPDATE accounts SET sort_order = ?2 WHERE id = ?1",
                params![account_id.to_string(), sort_order],
            )
            .map_err(|error| storage_error(&error))?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 更新账户展示名与鉴权类型。
    ///
    /// # Errors
    ///
    /// 当账户不存在或写入失败时返回错误。
    pub fn update_account_profile(
        &self,
        account_id: mailbox_core::AccountId,
        display_name: &str,
        auth_type: mailbox_core::AuthType,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE accounts SET display_name = ?1, auth_type = ?2 WHERE id = ?3",
                (
                    display_name,
                    format!("{auth_type:?}"),
                    account_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(account_not_found(account_id));
        }
        Ok(())
    }

    /// 更新账户状态。
    ///
    /// # Errors
    ///
    /// 当账户不存在或写入失败时返回 `AppError::Storage`。
    pub fn update_account_status(
        &self,
        account_id: mailbox_core::AccountId,
        status: AccountStatus,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE accounts SET status = ?1 WHERE id = ?2 AND (status != ?3 OR ?1 = ?3)",
                (
                    status.as_str(),
                    account_id.to_string(),
                    AccountStatus::PendingCleanup.as_str(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            if self
                .account_status(account_id)
                .is_ok_and(|current| current == AccountStatus::PendingCleanup)
            {
                return Err(AppError::validation(
                    "ACCOUNT_PENDING_CLEANUP",
                    "账户正在删除",
                ));
            }
            return Err(AppError::NotFound {
                code: "ACCOUNT_NOT_FOUND".to_owned(),
                message: format!("account not found: {account_id}"),
            });
        }
        Ok(())
    }

    /// 读取账户状态。
    ///
    /// # Errors
    ///
    /// 当账户不存在、状态值未知或读取失败时返回错误。
    pub fn account_status(&self, account_id: mailbox_core::AccountId) -> AppResult<AccountStatus> {
        let status: String = self
            .conn
            .query_row(
                "SELECT status FROM accounts WHERE id = ?1",
                [account_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        parse_account_status(&status)
    }
}
