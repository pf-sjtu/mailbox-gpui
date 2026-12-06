use super::*;

const BLOB_KEY_INFO: &[u8] = b"mailbox-blob-aes256-gcm-v1";
const EWS_REPAIR_PREFIX: &str = "ews-repair-";

fn require_file_budget(file: &fs::File, limit: usize) -> AppResult<()> {
    let length = file
        .metadata()
        .map_err(|error| io_storage_error(&error))?
        .len();
    if length > u64::try_from(limit).unwrap_or(u64::MAX) {
        return Err(AppError::validation(
            "BLOB_READ_LIMIT",
            "正文超过安全解析上限",
        ));
    }
    Ok(())
}

fn require_zstd_frame_budget(header: &[u8], limit: usize) -> AppResult<()> {
    if let Ok(Some(length)) = zstd::zstd_safe::get_frame_content_size(header)
        && length > u64::try_from(limit).unwrap_or(u64::MAX)
    {
        return Err(AppError::validation(
            "BLOB_READ_LIMIT",
            "正文超过安全解析上限",
        ));
    }
    Ok(())
}

fn read_blob_magic(file: &mut fs::File, magic: &mut [u8]) -> AppResult<usize> {
    use std::io::Read;

    let mut length = 0;
    while length < magic.len() {
        let count = file
            .read(&mut magic[length..])
            .map_err(|error| io_storage_error(&error))?;
        if count == 0 {
            break;
        }
        length += count;
    }
    Ok(length)
}

/// 从数据库主口令派生 blob 文件密钥。
#[must_use]
pub fn derive_blob_key(passphrase: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(BLOB_KEY_INFO);
    hasher.update([0u8]);
    hasher.update(passphrase.as_bytes());
    hasher.finalize().into()
}

/// 文件系统 blob 存储。
pub struct BlobStore {
    root: PathBuf,
    key: Option<[u8; 32]>,
    encrypt_writes: bool,
    inflight: Arc<Mutex<HashMap<String, usize>>>,
}

struct ProtectedBlobReader {
    reader: Box<dyn std::io::Read + Send>,
    _guard: BlobInFlightGuard,
}

impl std::io::Read for ProtectedBlobReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.reader.read(out)
    }
}

/// Blob 在写入到数据库引用落定期间的保护令牌；drop 后方可被 GC 删除。
pub struct BlobInFlightGuard {
    blob_ref: String,
    pub(super) inflight: Arc<Mutex<HashMap<String, usize>>>,
}

impl Drop for BlobInFlightGuard {
    fn drop(&mut self) {
        let mut refs = lock_recovering(&self.inflight);
        if let Some(count) = refs.get_mut(&self.blob_ref) {
            *count -= 1;
            if *count == 0 {
                refs.remove(&self.blob_ref);
            }
        }
    }
}

impl BlobStore {
    /// 打开或创建 blob 根目录（不加密；测试与迁移入口）。
    ///
    /// # Errors
    ///
    /// 当目录创建失败时返回 `AppError::Storage`。
    pub fn open(root: impl AsRef<Path>) -> AppResult<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root).map_err(|error| io_storage_error(&error))?;
        let inflight = shared_inflight(&root);
        Ok(Self {
            root,
            key: None,
            encrypt_writes: false,
            inflight,
        })
    }

    /// 打开带 `AES-GCM` 密钥的 blob 目录；新写入加密，已有明文仍可读。
    ///
    /// # Errors
    ///
    /// 当目录创建失败时返回 `AppError::Storage`。
    pub fn open_with_key(root: impl AsRef<Path>, key: [u8; 32]) -> AppResult<Self> {
        Self::open_with_key_mode(root, key, true)
    }

    /// 打开带密钥的 blob 目录，但新写入保持明文（关闭加密后读残留密文）。
    ///
    /// # Errors
    ///
    /// 当目录创建失败时返回 `AppError::Storage`。
    pub fn open_decrypting(root: impl AsRef<Path>, key: [u8; 32]) -> AppResult<Self> {
        Self::open_with_key_mode(root, key, false)
    }

    fn open_with_key_mode(
        root: impl AsRef<Path>,
        key: [u8; 32],
        encrypt_writes: bool,
    ) -> AppResult<Self> {
        let mut store = Self::open(root)?;
        store.key = Some(key);
        store.encrypt_writes = encrypt_writes;
        Ok(store)
    }

    /// 从 `~/.config/mailbox/blobs` 打开。
    ///
    /// 加密开关打开且有主口令时新写入密文；无论开关如何，明文文件始终可读，
    /// 有口令时也可读残留 `MBX1` 密文。
    ///
    /// # Errors
    ///
    /// 目录创建失败时返回错误。
    pub fn open_app_blobs(paths: &AppPaths) -> AppResult<Self> {
        Self::open_app_blobs_with_credentials(paths, &AppSecretStore)
    }

    /// 按应用加密配置打开 blob 目录，主口令由调用方提供的凭据存储读取。
    ///
    /// # Errors
    ///
    /// 配置、口令无法读取，或目录无法创建时返回错误。
    pub fn open_app_blobs_with_credentials(
        paths: &AppPaths,
        credentials: &dyn SecretStore,
    ) -> AppResult<Self> {
        let encryption_enabled = if paths.settings_file().exists() {
            AppConfig::load_from_paths(paths)?
                .database_encryption
                .enabled
        } else {
            false
        };
        let target = CredentialTarget::new(uuid::Uuid::nil(), CredentialKind::DbPassphrase);
        if encryption_enabled && !crate::MailboxStore::sqlcipher_available() {
            return Err(sqlcipher_unavailable_error());
        }
        let passphrase = credentials
            .get_secret(&target)?
            .filter(|value| !value.trim().is_empty());
        match (encryption_enabled, passphrase) {
            (true, Some(passphrase)) => {
                Self::open_with_key_mode(paths.blob_dir(), derive_blob_key(&passphrase), true)
            }
            (true, None) => Err(AppError::validation(
                "BLOB_PASSPHRASE_MISSING",
                "database encryption is enabled but the passphrase is not configured",
            )),
            (false, Some(passphrase)) => {
                Self::open_with_key_mode(paths.blob_dir(), derive_blob_key(&passphrase), false)
            }
            (false, None) => Self::open(paths.blob_dir()),
        }
    }

    /// blob 根目录。
    #[must_use]
    pub fn root(&self) -> PathBuf {
        self.root.clone()
    }

    /// 按文件头统计现有 blob 的明文和加密文件数，不读取文件内容。
    ///
    /// # Errors
    ///
    /// 无法遍历目录或读取文件头时返回存储错误。
    pub fn encryption_inventory(root: &Path) -> AppResult<(usize, usize)> {
        use std::io::Read;
        let mut plaintext = 0;
        let mut encrypted = 0;
        visit_blob_files(root, &mut |path| {
            let mut header = [0; BLOB_MAGIC.len()];
            let file = match fs::File::open(path) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(io_storage_error(&error)),
            };
            let mut file = file;
            match file.read_exact(&mut header) {
                Ok(()) if header == *BLOB_MAGIC => encrypted += 1,
                Ok(()) => plaintext += 1,
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => plaintext += 1,
                Err(error) => return Err(io_storage_error(&error)),
            }
            Ok(())
        })?;
        Ok((plaintext, encrypted))
    }

    /// 将目录内已有文件转为密文（`encrypt=true`）或明文（`encrypt=false`）。
    ///
    /// # Errors
    ///
    /// 缺密钥、读写失败或密文损坏时返回错误。
    pub fn migrate_encryption(&self, encrypt: bool) -> AppResult<usize> {
        let Some(key) = self.key else {
            if encrypt {
                return Err(AppError::validation(
                    "BLOB_KEY_MISSING",
                    "cannot encrypt blobs without a derived key",
                ));
            }
            return Ok(0);
        };
        let mut changed = 0usize;
        visit_blob_files(&self.root, &mut |path| {
            let bytes = fs::read(path).map_err(|error| io_storage_error(&error))?;
            let next = if encrypt {
                if bytes.starts_with(BLOB_MAGIC) {
                    return Ok(());
                }
                let compressed = if bytes.starts_with(BLOB_ZSTD_MAGIC) {
                    bytes
                } else {
                    compress_blob_bytes(&bytes)?
                };
                encrypt_blob_bytes(key, &compressed)?
            } else {
                if !bytes.starts_with(BLOB_MAGIC) {
                    return Ok(());
                }
                decrypt_blob_bytes(key, &bytes)?
            };
            atomic_write(path, &next)?;
            changed += 1;
            Ok(())
        })?;
        Ok(changed)
    }

    /// 写入邮件正文 blob，返回稳定相对引用。
    ///
    /// # Errors
    ///
    /// 当目录或文件写入失败时返回 `AppError::Storage`。
    pub fn put_message_body(
        &self,
        message_id: mailbox_core::MessageId,
        bytes: &[u8],
    ) -> AppResult<String> {
        self.put_blob(
            &["messages", &message_id.to_string()],
            "body.emlpart",
            bytes,
        )
    }

    /// 写入独立的预取候选。调用方在 `SQLite` 决定是否采用前须持有返回的 GC 保护。
    ///
    /// # Errors
    /// 当目录、GC 保护或文件写入失败时返回错误。
    pub fn put_prefetched_message_body(
        &self,
        message_id: mailbox_core::MessageId,
        bytes: &[u8],
    ) -> AppResult<(String, BlobInFlightGuard)> {
        self.put_versioned_message_body(message_id, "prefetch-", bytes)
    }

    /// 保存从 Exchange 回源取得的原始 MIME，并保留其可识别的来源。
    ///
    /// # Errors
    /// 当目录、GC 保护或文件写入失败时返回错误。
    pub fn put_repaired_ews_mime(
        &self,
        message_id: mailbox_core::MessageId,
        bytes: &[u8],
    ) -> AppResult<(String, BlobInFlightGuard)> {
        self.put_versioned_message_body(message_id, EWS_REPAIR_PREFIX, bytes)
    }

    /// 判断正文引用是否来自已发布的 Exchange 编码修复。
    #[must_use]
    pub fn is_repaired_ews_mime(reference: &str) -> bool {
        reference
            .rsplit_once('/')
            .is_some_and(|(_, name)| name.starts_with(EWS_REPAIR_PREFIX))
    }

    fn put_versioned_message_body(
        &self,
        message_id: mailbox_core::MessageId,
        prefix: &str,
        bytes: &[u8],
    ) -> AppResult<(String, BlobInFlightGuard)> {
        let message = message_id.to_string();
        let name = format!("{prefix}{}.emlpart", uuid::Uuid::new_v4().simple());
        let guard = self.acquire_inflight_guard(&format!("messages/{message}/{name}"))?;
        let reference = self.put_blob(&["messages", &message], &name, bytes)?;
        Ok((reference, guard))
    }

    /// 写入附件 blob，返回稳定相对引用。
    ///
    /// # Errors
    ///
    /// 当目录或文件写入失败时返回 `AppError::Storage`。
    pub fn put_attachment(
        &self,
        message_id: mailbox_core::MessageId,
        filename: &str,
        bytes: &[u8],
    ) -> AppResult<String> {
        let safe_name = sanitize_filename(filename);
        self.put_blob(
            &["messages", &message_id.to_string(), "attachments"],
            &safe_name,
            bytes,
        )
    }

    /// 读取 blob（自动兼容 `MBX1` 密文、`MBXZ\x01` 压缩块与历史未压缩明文）。
    ///
    /// # Errors
    ///
    /// 当引用非法、缺少解密密钥、文件读取或解压失败时返回错误。
    pub fn read(&self, blob_ref: &str) -> AppResult<Vec<u8>> {
        let path = self.resolve_ref(blob_ref)?;
        let bytes = fs::read(&path).map_err(|error| io_storage_error(&error))?;
        let inner = match (self.key, bytes.starts_with(BLOB_MAGIC)) {
            (Some(key), true) => decrypt_blob_bytes(key, &bytes)?,
            (_, false) => bytes,
            (None, true) => {
                return Err(AppError::validation(
                    "BLOB_ENCRYPTED",
                    "blob is encrypted but no decryption key is configured",
                ));
            }
        };
        decompress_blob_bytes(inner)
    }

    /// 检查独立发布的明文正文是否仍存在并返回文件标记。
    /// 固定引用和密文必须通过实际内容或解密结果核对。
    ///
    /// # Errors
    /// 匹配的版本化引用无法读取文件或元数据时返回存储错误。
    pub fn versioned_plain_body_stamp(
        &self,
        blob_ref: &str,
    ) -> AppResult<Option<(u64, std::time::SystemTime)>> {
        use std::io::{ErrorKind, Read};

        let Some((directory, filename)) = blob_ref
            .strip_prefix("messages/")
            .and_then(|tail| tail.split_once('/'))
        else {
            return Ok(None);
        };
        let Some(generation) = filename
            .strip_prefix("prefetch-")
            .or_else(|| filename.strip_prefix(EWS_REPAIR_PREFIX))
            .and_then(|name| name.strip_suffix(".emlpart"))
        else {
            return Ok(None);
        };
        if generation.len() != 32
            || uuid::Uuid::parse_str(generation).is_err()
            || directory.len() != 36
            || uuid::Uuid::parse_str(directory).is_err()
        {
            return Ok(None);
        }
        let path = self.resolve_ref(blob_ref)?;
        let mut file = fs::File::open(path).map_err(|error| io_storage_error(&error))?;
        let metadata = file.metadata().map_err(|error| io_storage_error(&error))?;
        let mut prefix = [0; BLOB_MAGIC.len()];
        match file.read_exact(&mut prefix) {
            Ok(()) if prefix == *BLOB_MAGIC => return Ok(None),
            Err(error) if error.kind() != ErrorKind::UnexpectedEof => {
                return Err(io_storage_error(&error));
            }
            _ => {}
        }
        let modified = metadata
            .modified()
            .map_err(|error| io_storage_error(&error))?;
        Ok(Some((metadata.len(), modified)))
    }

    /// 打开明文或 Zstd 正文流，持有 GC 保护直到流被释放。
    /// 整块认证的 MBX1 密文返回 None，由调用方选择有界完整读取。
    ///
    /// # Errors
    ///
    /// 当引用非法、文件打开或解压初始化失败时返回存储错误。
    pub fn open_read_stream(
        &self,
        blob_ref: &str,
    ) -> AppResult<Option<impl std::io::Read + Send + use<>>> {
        self.open_read_stream_with_budget(blob_ref, None, |_| Ok(None))
    }

    /// 打开可用于附件流式保存的正文流。启用 `SQLCipher` 时，旧 `MBX1` 密文也支持。
    /// 整段密文通过认证后才返回读取器。`check` 在认证期间可停止读取。
    ///
    /// # Errors
    ///
    /// 文件读取失败、密钥缺失、密文超过预算、认证失败或调用方取消时返回错误。
    pub fn open_verified_read_stream(
        &self,
        blob_ref: &str,
        max_ciphertext_bytes: u64,
        check: &mut dyn FnMut() -> AppResult<()>,
    ) -> AppResult<Option<impl std::io::Read + Send + use<>>> {
        self.open_read_stream_with_budget(blob_ref, None, |file| {
            #[cfg(feature = "sqlcipher")]
            return self
                .verified_ciphertext(file, max_ciphertext_bytes, check)
                .map(Some);
            #[cfg(not(feature = "sqlcipher"))]
            {
                let _ = (file, max_ciphertext_bytes, check);
                Ok(None)
            }
        })
    }

    fn open_read_stream_with_budget(
        &self,
        blob_ref: &str,
        raw_limit: Option<usize>,
        encrypted: impl FnOnce(fs::File) -> AppResult<Option<Box<dyn std::io::Read + Send>>>,
    ) -> AppResult<Option<ProtectedBlobReader>> {
        use std::io::{BufRead, Read, Seek, SeekFrom};

        let guard = self.acquire_inflight_guard(blob_ref)?;
        let path = self.resolve_ref(blob_ref)?;
        let mut file = fs::File::open(path).map_err(|error| io_storage_error(&error))?;
        let mut magic = [0_u8; BLOB_ZSTD_MAGIC.len()];
        let length = read_blob_magic(&mut file, &mut magic)?;
        if magic[..length].starts_with(BLOB_MAGIC) {
            return encrypted(file).map(|reader| {
                reader.map(|reader| ProtectedBlobReader {
                    reader,
                    _guard: guard,
                })
            });
        }
        let reader: Box<dyn Read + Send> = if length == magic.len() && &magic == BLOB_ZSTD_MAGIC {
            let mut decoder =
                zstd::stream::Decoder::new(file).map_err(|error| io_storage_error(&error))?;
            if let Some(limit) = raw_limit {
                require_zstd_frame_budget(
                    decoder
                        .get_mut()
                        .fill_buf()
                        .map_err(|error| io_storage_error(&error))?,
                    limit,
                )?;
            }
            Box::new(decoder)
        } else {
            if let Some(limit) = raw_limit {
                require_file_budget(&file, limit)?;
            }
            file.seek(SeekFrom::Start(0))
                .map_err(|error| io_storage_error(&error))?;
            Box::new(file)
        };
        Ok(Some(ProtectedBlobReader {
            reader,
            _guard: guard,
        }))
    }

    #[cfg(feature = "sqlcipher")]
    fn verified_ciphertext(
        &self,
        file: fs::File,
        max_ciphertext_bytes: u64,
        check: &mut dyn FnMut() -> AppResult<()>,
    ) -> AppResult<Box<dyn std::io::Read + Send>> {
        use std::io::{BufRead, BufReader};

        let key = self
            .key
            .ok_or_else(|| AppError::validation("BLOB_ENCRYPTED", "无法读取加密正文"))?;
        let mut reader = BufReader::new(super::blob_cipher_stream::VerifiedBlobReader::open(
            file,
            key,
            max_ciphertext_bytes,
            check,
        )?);
        if reader
            .fill_buf()
            .map_err(|error| io_storage_error(&error))?
            .starts_with(BLOB_ZSTD_MAGIC)
        {
            reader.consume(BLOB_ZSTD_MAGIC.len());
            let decoder = zstd::stream::Decoder::with_buffer(reader)
                .map_err(|error| io_storage_error(&error))?;
            Ok(Box::new(decoder))
        } else {
            Ok(Box::new(reader))
        }
    }

    /// 兼容旧 MIME 的完整有界读取，超过上限明确报错，永远不会返回截断正文。
    ///
    /// # Errors
    ///
    /// 当读取、解密、解压失败或压缩前后任何一端超额时返回错误。
    pub fn read_complete_bounded(&self, blob_ref: &str, limit: usize) -> AppResult<Vec<u8>> {
        fn collect(reader: impl std::io::Read, limit: usize) -> AppResult<Vec<u8>> {
            use std::io::Read as _;
            let mut bytes = Vec::new();
            reader
                .take((limit as u64).saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(|error| io_storage_error(&error))?;
            if bytes.len() > limit {
                return Err(AppError::validation(
                    "BLOB_READ_LIMIT",
                    "正文超过安全解析上限",
                ));
            }
            Ok(bytes)
        }
        if let Some(reader) =
            self.open_read_stream_with_budget(blob_ref, Some(limit), |_| Ok(None))?
        {
            return collect(reader, limit);
        }
        let _guard = self.acquire_inflight_guard(blob_ref)?;
        let path = self.resolve_ref(blob_ref)?;
        let file = fs::File::open(path).map_err(|error| io_storage_error(&error))?;
        // 从实际消费的同一文件句柄预检，避免超额文件先分配整块缓冲。
        // collect 的 limit+1 仍保留，以拒绝预检后增长的文件。
        require_file_budget(&file, limit.saturating_add(64))?;
        let ciphertext = collect(file, limit.saturating_add(64))?;
        let key = self
            .key
            .ok_or_else(|| AppError::validation("BLOB_ENCRYPTED", "无法读取加密正文"))?;
        let inner = decrypt_blob_bytes(key, &ciphertext)?;
        if let Some(frame) = inner.strip_prefix(BLOB_ZSTD_MAGIC) {
            require_zstd_frame_budget(frame, limit)?;
            let decoder =
                zstd::stream::Decoder::new(frame).map_err(|error| io_storage_error(&error))?;
            collect(decoder, limit)
        } else if inner.len() > limit {
            Err(AppError::validation(
                "BLOB_READ_LIMIT",
                "正文超过安全解析上限",
            ))
        } else {
            Ok(inner)
        }
    }

    /// 读取 blob 的前 `max_bytes` 字节（供 AI 输入等有界消费方）。
    ///
    /// 明文 blob 按文件流截断；Zstd 压缩块流式解压前 `max_bytes` 字节；
    /// 启用 `SQLCipher` 时，旧 `MBX1` 整段认证后只重放所需前缀。
    ///
    /// # Errors
    ///
    /// 当引用非法或文件读取/解压失败时返回 `AppError::Storage`。
    pub fn read_limited(&self, blob_ref: &str, max_bytes: usize) -> AppResult<Vec<u8>> {
        use std::io::Read;
        let _guard = self.acquire_inflight_guard(blob_ref)?;
        let path = self.resolve_ref(blob_ref)?;
        let mut file = fs::File::open(&path).map_err(|error| io_storage_error(&error))?;
        let mut magic = [0_u8; BLOB_ZSTD_MAGIC.len()];
        let magic_len = read_blob_magic(&mut file, &mut magic)?;
        let head = &magic[..magic_len];
        if head.starts_with(BLOB_MAGIC) {
            #[cfg(feature = "sqlcipher")]
            {
                let reader = self.verified_ciphertext(file, u64::MAX, &mut || Ok(()))?;
                let mut out = Vec::new();
                reader
                    .take(max_bytes as u64)
                    .read_to_end(&mut out)
                    .map_err(|error| io_storage_error(&error))?;
                return Ok(out);
            }
            #[cfg(not(feature = "sqlcipher"))]
            {
                let bytes = self.read(blob_ref)?;
                return Ok(bytes[..bytes.len().min(max_bytes)].to_vec());
            }
        }
        if head == BLOB_ZSTD_MAGIC {
            return read_limited_compressed_stream(file, max_bytes);
        }
        let keep = head.len().min(max_bytes);
        let mut out = head[..keep].to_vec();
        if out.len() < max_bytes {
            file.take((max_bytes - out.len()) as u64)
                .read_to_end(&mut out)
                .map_err(|error| io_storage_error(&error))?;
        }
        Ok(out)
    }

    /// 删除一组 blob 引用；不存在的文件视为已清理。
    ///
    /// # Errors
    ///
    /// 当引用非法或文件删除失败时返回错误。
    pub fn delete_refs(&self, blob_refs: &[String]) -> AppResult<()> {
        for blob_ref in blob_refs {
            self.delete_ref_checked(blob_ref, None)?;
        }
        Ok(())
    }

    /// 仅删除早于截止时间且未被在途操作保护的文件；实际删除才返回 `true`。
    ///
    /// 文件年龄检查与删除共享在途引用锁，防止选出旧候选后误删重新写入的文件。
    ///
    /// # Errors
    ///
    /// 当引用非法或文件删除失败时返回错误。
    pub fn delete_ref_if_old(
        &self,
        blob_ref: &str,
        cutoff: std::time::SystemTime,
    ) -> AppResult<bool> {
        self.delete_ref_checked(blob_ref, Some(cutoff))
    }

    fn delete_ref_checked(
        &self,
        blob_ref: &str,
        cutoff: Option<std::time::SystemTime>,
    ) -> AppResult<bool> {
        let inflight = lock_recovering(&self.inflight);
        if inflight.contains_key(blob_ref) {
            return Ok(false);
        }
        let path = self.resolve_ref(blob_ref)?;
        if let Some(cutoff) = cutoff
            && !fs::metadata(&path)
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified <= cutoff)
        {
            return Ok(false);
        }
        match fs::remove_file(&path) {
            Ok(()) => {
                prune_empty_parents(path.parent(), &self.root)?;
                Ok(true)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(io_storage_error(&error)),
        }
    }

    fn put_blob(&self, parts: &[&str], filename: &str, bytes: &[u8]) -> AppResult<String> {
        let mut dir = self.root.clone();
        for part in parts {
            dir.push(part);
        }
        fs::create_dir_all(&dir).map_err(|error| io_storage_error(&error))?;
        let path = dir.join(filename);
        let blob_ref = path
            .strip_prefix(&self.root)
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .map_err(|error| AppError::Storage {
                code: "BLOB_REF_ERROR".to_owned(),
                message: error.to_string(),
                retryable: false,
            })?;
        let _guard = self.acquire_inflight_guard(&blob_ref)?;
        let compressed = compress_blob_bytes(bytes)?;
        let payload = if self.encrypt_writes {
            let Some(key) = self.key else {
                return Err(AppError::validation(
                    "BLOB_KEY_MISSING",
                    "cannot encrypt blob writes without a derived key",
                ));
            };
            encrypt_blob_bytes(key, &compressed)?
        } else {
            compressed
        };
        atomic_write(&path, &payload)?;
        Ok(blob_ref)
    }

    /// 显式保护 ref，供调用方覆盖“put 成功到 `SQLite` 引用提交”整个生命周期。
    #[allow(clippy::missing_errors_doc)]
    pub fn acquire_inflight_guard(&self, blob_ref: &str) -> AppResult<BlobInFlightGuard> {
        self.resolve_ref(blob_ref)?;
        let mut refs = lock_recovering(&self.inflight);
        *refs.entry(blob_ref.to_owned()).or_insert(0) += 1;
        Ok(BlobInFlightGuard {
            blob_ref: blob_ref.to_owned(),
            inflight: Arc::clone(&self.inflight),
        })
    }

    fn resolve_ref(&self, blob_ref: &str) -> AppResult<PathBuf> {
        if blob_ref.contains("..") || Path::new(blob_ref).is_absolute() {
            return Err(AppError::validation(
                "INVALID_BLOB_REF",
                "blob ref must be a relative path without parent traversal",
            ));
        }
        Ok(self.root.join(blob_ref))
    }
}

type InflightRefs = Arc<Mutex<HashMap<String, usize>>>;
type WeakInflightRefs = Weak<Mutex<HashMap<String, usize>>>;
type InflightRegistry = Mutex<HashMap<PathBuf, WeakInflightRefs>>;

static BLOB_INFLIGHT_REGISTRY: OnceLock<InflightRegistry> = OnceLock::new();

fn shared_inflight(root: &Path) -> InflightRefs {
    let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let registry = BLOB_INFLIGHT_REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    let mut registry = lock_recovering(registry);
    if let Some(existing) = registry.get(&canonical).and_then(Weak::upgrade) {
        return existing;
    }
    let refs = Arc::new(Mutex::new(HashMap::new()));
    registry.insert(canonical, Arc::downgrade(&refs));
    refs
}
