use super::*;

/// 应用目录名。
pub const APP_NAME: &str = "mailbox";
pub(crate) const SETTINGS_FILE: &str = "settings.json";
pub(crate) const DATABASE_FILE: &str = "mailbox.sqlite";
pub(crate) const BLOB_DIR: &str = "blobs";

/// 同一进程内 settings.json 的 read-modify-write 串行锁。
///
/// 配置服务是应用内所有 writer 的唯一入口；临时文件同目录落盘后再替换，
/// 因此写入失败时旧配置保持不变。
pub(crate) static CONFIG_UPDATE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// 应用持久化路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub(crate) config_dir: PathBuf,
}

impl AppPaths {
    /// 从 home 目录构造 `~/.config/mailbox` 路径。
    #[must_use]
    pub fn from_home_dir(home_dir: impl AsRef<Path>) -> Self {
        Self::from_config_dir(home_dir.as_ref().join(".config").join(APP_NAME))
    }

    /// 从已确定的配置目录构造路径集合。
    #[must_use]
    pub fn from_config_dir(config_dir: impl AsRef<Path>) -> Self {
        Self {
            config_dir: config_dir.as_ref().to_path_buf(),
        }
    }

    /// 从当前用户目录构造默认路径集合。
    ///
    /// # Errors
    ///
    /// 当无法解析用户 home 目录时返回 `AppError::Validation`。
    pub fn default_paths() -> AppResult<Self> {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .ok_or_else(|| {
                AppError::validation(
                    "HOME_NOT_FOUND",
                    "USERPROFILE/HOME is required to locate ~/.config/mailbox",
                )
            })?;
        Ok(Self::from_home_dir(PathBuf::from(home)))
    }

    /// 配置目录。
    #[must_use]
    pub fn config_dir(&self) -> PathBuf {
        self.config_dir.clone()
    }

    /// 设置文件路径。
    #[must_use]
    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join(SETTINGS_FILE)
    }

    /// `SQLite` 数据库路径。
    #[must_use]
    pub fn database_file(&self) -> PathBuf {
        self.config_dir.join(DATABASE_FILE)
    }

    /// blob 根目录路径。
    #[must_use]
    pub fn blob_dir(&self) -> PathBuf {
        self.config_dir.join(BLOB_DIR)
    }

    /// 确保配置目录存在。
    ///
    /// # Errors
    ///
    /// 当目录创建失败时返回 `AppError::Storage`。
    pub fn ensure_config_dir(&self) -> AppResult<()> {
        fs::create_dir_all(&self.config_dir).map_err(|error| config_io_error(&error))
    }
}
