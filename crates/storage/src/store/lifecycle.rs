use crate::*;

impl MailboxStore {
    /// 打开只读 `SQLite` 连接；不运行迁移，供 `DbService` 的读 worker 使用。
    pub fn open_read_only(path: impl AsRef<Path>) -> AppResult<Self> {
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )
        .map_err(|error| storage_error(&error))?;
        conn.busy_timeout(DEFAULT_BUSY_TIMEOUT)
            .map_err(|error| storage_error(&error))?;
        conn.set_prepared_statement_cache_capacity(128);
        // 读 worker 也做排序/聚合：与写连接一致把临时表放内存，并给适中页缓存；失败不影响正确性。
        let _ = conn.pragma_update(None, "cache_size", -8_000i64);
        let _ = conn.pragma_update(None, "temp_store", "MEMORY");
        let _ = conn.pragma_update(None, "mmap_size", 134_217_728i64);
        let store = Self::from_connection(conn);
        store.is_schema_current()?;
        Ok(store)
    }

    /// 打开或创建数据库，并执行基础迁移。
    ///
    /// # Errors
    ///
    /// 当数据库文件无法打开或迁移失败时返回 `AppError::Storage`。
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let conn =
            mailbox_sqlite_vacuum::open(path.as_ref()).map_err(|error| storage_error(&error))?;
        conn.busy_timeout(DEFAULT_BUSY_TIMEOUT)
            .map_err(|error| storage_error(&error))?;
        let store = Self::from_connection(conn);
        let schema_current = store.is_schema_current()?;
        let conn = &store.conn;
        // WAL：多账户并行同步时读/写互不堵死；busy_timeout 避免瞬时锁直接失败。
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|error| storage_error(&error))?;
        enable_foreign_keys(conn)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|error| storage_error(&error))?;
        // 约 20MB page cache（负值单位 KB）；每次 open 设置，与 schema 版本无关。
        conn.pragma_update(None, "cache_size", -20_000i64)
            .map_err(|error| storage_error(&error))?;
        conn.set_prepared_statement_cache_capacity(128);
        let _ = conn.pragma_update(None, "temp_store", "MEMORY");
        let _ = conn.pragma_update(None, "mmap_size", 134_217_728i64);
        let _ = conn.pragma_update(None, "wal_autocheckpoint", 1000i64);
        // 已是最新 schema 时跳过 CREATE/ensure/heal/backfill（热路径关键优化）。
        if !schema_current {
            store.migrate()?;
        }
        Ok(store)
    }

    /// 当前库是否已处于 `SCHEMA_VERSION`（可跳过 migrate）。
    ///
    /// # Errors
    ///
    /// 查询 `schema_migrations` 失败时返回错误（表不存在视为未就绪，返回 `Ok(false)`）。
    pub fn is_schema_current(&self) -> AppResult<bool> {
        if !self.table_exists("schema_migrations")? {
            return Ok(false);
        }
        let version = self.schema_version()?;
        if version > SCHEMA_VERSION {
            return Err(AppError::validation(
                "DATABASE_SCHEMA_TOO_NEW",
                format!("数据库版本 {version} 超出当前应用支持的版本 {SCHEMA_VERSION}"),
            ));
        }
        Ok(version == SCHEMA_VERSION)
    }

    /// 返回当前数据库连接是否启用了外键约束。
    ///
    /// # Errors
    ///
    /// 查询 `SQLite` 外键开关失败时返回错误。
    pub fn foreign_keys_enabled(&self) -> AppResult<bool> {
        let enabled: i64 = self
            .conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .map_err(|error| storage_error(&error))?;
        Ok(enabled == 1)
    }

    /// 从 `~/.config/mailbox/mailbox.sqlite` 对应路径打开应用数据库。
    ///
    /// 加密开关打开时：仅当 `SQLCipher` 可用且文件不是明文 `SQLite` 头才走口令打开；
    /// 已有明文库继续明文打开，避免历史安装被开关锁死。
    ///
    /// # Errors
    ///
    /// 当配置目录创建、数据库打开或迁移失败时返回错误。真正的 `SQLCipher` 库在口令缺失或错误时仍失败。
    pub fn open_app_database(paths: &AppPaths) -> AppResult<Self> {
        paths.ensure_config_dir()?;
        let encryption_enabled = if paths.settings_file().exists() {
            AppConfig::load_from_paths(paths)?
                .database_encryption
                .enabled
        } else {
            false
        };
        let db_path = paths.database_file();
        if encryption_enabled && !Self::sqlcipher_available() {
            return Err(sqlcipher_unavailable_error());
        }
        if !encryption_enabled || Self::looks_like_plaintext_sqlite(&db_path) {
            return Self::open(db_path);
        }
        let target = CredentialTarget::new(uuid::Uuid::nil(), CredentialKind::DbPassphrase);
        let passphrase = AppSecretStore.get_secret(&target)?.ok_or_else(|| {
            AppError::validation(
                "DATABASE_PASSPHRASE_MISSING",
                "database encryption is enabled but the passphrase is not configured",
            )
        })?;
        Self::open_encrypted(db_path, &passphrase)
    }

    /// 按应用加密配置打开只读连接；不执行迁移，供 `DbService` reader 使用。
    ///
    /// # Errors
    ///
    /// 配置、口令、数据库无法读取或库版本过高时返回错误。
    pub fn open_app_database_read_only(paths: &AppPaths) -> AppResult<Self> {
        Self::open_app_database_read_only_with_credentials(paths, &AppSecretStore)
    }

    /// 按应用配置打开只读连接，主口令由调用方提供的凭据存储读取。
    ///
    /// # Errors
    ///
    /// 配置、口令、数据库无法读取或库版本过高时返回错误。
    pub fn open_app_database_read_only_with_credentials(
        paths: &AppPaths,
        credentials: &dyn SecretStore,
    ) -> AppResult<Self> {
        let encryption_enabled = paths.settings_file().exists()
            && AppConfig::load_from_paths(paths)?
                .database_encryption
                .enabled;
        let db_path = paths.database_file();
        if encryption_enabled && !Self::sqlcipher_available() {
            return Err(sqlcipher_unavailable_error());
        }
        if !encryption_enabled || Self::looks_like_plaintext_sqlite(&db_path) {
            return Self::open_read_only(db_path);
        }
        let target = CredentialTarget::new(uuid::Uuid::nil(), CredentialKind::DbPassphrase);
        let passphrase = credentials.get_secret(&target)?.ok_or_else(|| {
            AppError::validation(
                "DATABASE_PASSPHRASE_MISSING",
                "database encryption is enabled but the passphrase is not configured",
            )
        })?;
        Self::open_read_only_encrypted(db_path, &passphrase)
    }
}
