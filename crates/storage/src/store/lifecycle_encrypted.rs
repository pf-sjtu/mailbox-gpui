use crate::*;

impl MailboxStore {
    /// 以只读连接验证现有密文数据库与口令，不创建文件、不执行迁移。
    ///
    /// # Errors
    ///
    /// `SQLCipher` 不可用、口令不匹配或文件无法读取时返回错误。
    pub fn verify_encrypted_database(path: impl AsRef<Path>, passphrase: &str) -> AppResult<()> {
        Self::open_read_only_encrypted(path, passphrase).map(|_| ())
    }

    /// 用 `SQLCipher` passphrase 打开或创建数据库，并执行基础迁移。
    ///
    /// # Errors
    ///
    /// 未启用 `sqlcipher` feature、口令为空、SQLCipher 不可用、口令错误或迁移失败时返回错误。
    #[cfg(feature = "sqlcipher")]
    pub fn open_encrypted(path: impl AsRef<Path>, passphrase: &str) -> AppResult<Self> {
        let conn =
            mailbox_sqlite_vacuum::open(path.as_ref()).map_err(|error| storage_error(&error))?;
        let store = Self::from_keyed_connection(conn, passphrase)?;
        store
            .conn
            .busy_timeout(DEFAULT_BUSY_TIMEOUT)
            .map_err(|error| storage_error(&error))?;
        let schema_current = store.is_schema_current()?;
        store
            .conn
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(|error| storage_error(&error))?;
        enable_foreign_keys(&store.conn)?;
        let _ = store.conn.pragma_update(None, "cache_size", -20_000i64);
        if !schema_current {
            store.migrate()?;
        }
        Ok(store)
    }

    /// 用 `SQLCipher` passphrase 打开或创建数据库，并执行基础迁移。
    ///
    /// # Errors
    ///
    /// 未启用 `sqlcipher` feature 时返回 `SQLCIPHER_UNAVAILABLE`。
    #[cfg(not(feature = "sqlcipher"))]
    pub fn open_encrypted(_path: impl AsRef<Path>, _passphrase: &str) -> AppResult<Self> {
        Err(sqlcipher_unavailable_error())
    }

    /// 文件头是标准 `SQLite format 3` 时视为明文库。
    #[must_use]
    pub fn looks_like_plaintext_sqlite(path: impl AsRef<Path>) -> bool {
        let Ok(mut file) = std::fs::File::open(path.as_ref()) else {
            return false;
        };
        let mut header = [0u8; 16];
        file.read_exact(&mut header).is_ok() && header == *b"SQLite format 3\0"
    }

    #[cfg(feature = "sqlcipher")]
    pub(crate) fn open_read_only_encrypted(
        path: impl AsRef<Path>,
        passphrase: &str,
    ) -> AppResult<Self> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| storage_error(&error))?;
        let store = Self::from_keyed_connection(conn, passphrase)?;
        store
            .conn
            .busy_timeout(DEFAULT_BUSY_TIMEOUT)
            .map_err(|error| storage_error(&error))?;
        let _ = store.conn.pragma_update(None, "cache_size", -8_000i64);
        store.is_schema_current()?;
        Ok(store)
    }

    #[cfg(not(feature = "sqlcipher"))]
    pub(crate) fn open_read_only_encrypted(
        _path: impl AsRef<Path>,
        _passphrase: &str,
    ) -> AppResult<Self> {
        Err(sqlcipher_unavailable_error())
    }

    /// 修改已打开 `SQLCipher` 数据库的 passphrase。
    ///
    /// # Errors
    ///
    /// 未启用 `sqlcipher` feature、口令为空或改密失败时返回错误。
    #[cfg(feature = "sqlcipher")]
    pub fn rekey_database(&self, new_passphrase: &str) -> AppResult<()> {
        validate_passphrase(new_passphrase)?;
        self.conn
            .execute_batch(&format!(
                "PRAGMA rekey = {};",
                sqlite_string_literal(new_passphrase)
            ))
            .map_err(|error| storage_error(&error))?;
        verify_database_readable(&self.conn)
    }

    /// 修改已打开 `SQLCipher` 数据库的 passphrase。
    ///
    /// # Errors
    ///
    /// 未启用 `sqlcipher` feature 时返回 `SQLCIPHER_UNAVAILABLE`。
    #[cfg(not(feature = "sqlcipher"))]
    pub fn rekey_database(&self, _new_passphrase: &str) -> AppResult<()> {
        Err(sqlcipher_unavailable_error())
    }
}
