use super::*;

/// blob 文件魔数：AES-256-GCM 密文（`MBX1` + 12 字节 nonce + ciphertext+tag）。
pub(crate) const BLOB_MAGIC: &[u8; 4] = b"MBX1";

/// blob Zstd 压缩魔数（5 字节头 + level 3 zstd frame）。
pub(crate) const BLOB_ZSTD_MAGIC: &[u8; 5] = b"MBXZ\x01";

pub(super) const BLOB_NONCE_LEN: usize = 12;
const BLOB_ZSTD_LEVEL: i32 = 3;
const BLOB_ZSTD_MIN_BYTES: usize = 64;

pub(crate) fn compress_blob_bytes(plaintext: &[u8]) -> AppResult<Vec<u8>> {
    if plaintext.len() < BLOB_ZSTD_MIN_BYTES {
        return Ok(plaintext.to_vec());
    }
    let compressed =
        zstd::bulk::compress(plaintext, BLOB_ZSTD_LEVEL).map_err(|error| AppError::Storage {
            code: "BLOB_COMPRESS_FAILED".to_owned(),
            message: format!("failed to compress blob: {error}"),
            retryable: false,
        })?;
    if BLOB_ZSTD_MAGIC.len() + compressed.len() >= plaintext.len() {
        return Ok(plaintext.to_vec());
    }
    let mut out = Vec::with_capacity(BLOB_ZSTD_MAGIC.len() + compressed.len());
    out.extend_from_slice(BLOB_ZSTD_MAGIC);
    out.extend_from_slice(&compressed);
    Ok(out)
}

pub(crate) fn decompress_blob_bytes(payload: Vec<u8>) -> AppResult<Vec<u8>> {
    let Some(frame) = payload.strip_prefix(BLOB_ZSTD_MAGIC) else {
        return Ok(payload);
    };
    zstd::stream::decode_all(std::io::Cursor::new(frame)).map_err(|error| AppError::Storage {
        code: "BLOB_DECOMPRESS_FAILED".to_owned(),
        message: format!("failed to decompress blob: {error}"),
        retryable: false,
    })
}

pub(crate) fn encrypt_blob_bytes(key: [u8; 32], plaintext: &[u8]) -> AppResult<Vec<u8>> {
    use aes_gcm::aead::{Aead, Generate, Key, KeyInit};
    use aes_gcm::aes::cipher::consts::U12;
    use aes_gcm::{Aes256Gcm, Nonce};
    let key = Key::<Aes256Gcm>::from(key);
    let cipher = Aes256Gcm::new(&key);
    let nonce = Nonce::<U12>::generate();
    let ciphertext = cipher
        .encrypt(&nonce, plaintext)
        .map_err(|_| AppError::Storage {
            code: "BLOB_ENCRYPT_FAILED".to_owned(),
            message: "failed to encrypt blob".to_owned(),
            retryable: false,
        })?;
    let mut out = Vec::with_capacity(BLOB_MAGIC.len() + BLOB_NONCE_LEN + ciphertext.len());
    out.extend_from_slice(BLOB_MAGIC);
    out.extend_from_slice(nonce.as_slice());
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

pub(crate) fn decrypt_blob_bytes(key: [u8; 32], packed: &[u8]) -> AppResult<Vec<u8>> {
    use aes_gcm::aead::{Aead, Key, KeyInit};
    use aes_gcm::aes::cipher::consts::U12;
    use aes_gcm::{Aes256Gcm, Nonce};
    if packed.len() < BLOB_MAGIC.len() + BLOB_NONCE_LEN || !packed.starts_with(BLOB_MAGIC) {
        return Err(AppError::Storage {
            code: "BLOB_CIPHERTEXT_INVALID".to_owned(),
            message: "encrypted blob is truncated or missing magic".to_owned(),
            retryable: false,
        });
    }
    let nonce_arr: [u8; BLOB_NONCE_LEN] = packed
        [BLOB_MAGIC.len()..BLOB_MAGIC.len() + BLOB_NONCE_LEN]
        .try_into()
        .map_err(|_| AppError::Storage {
            code: "BLOB_CIPHERTEXT_INVALID".to_owned(),
            message: "encrypted blob nonce is truncated".to_owned(),
            retryable: false,
        })?;
    let ciphertext = &packed[BLOB_MAGIC.len() + BLOB_NONCE_LEN..];
    let key = Key::<Aes256Gcm>::from(key);
    let cipher = Aes256Gcm::new(&key);
    let nonce = Nonce::<U12>::from(nonce_arr);
    cipher
        .decrypt(&nonce, ciphertext)
        .map_err(|_| AppError::Storage {
            code: "BLOB_DECRYPT_FAILED".to_owned(),
            message: "failed to decrypt blob".to_owned(),
            retryable: false,
        })
}

pub(crate) fn read_limited_compressed_stream(
    file: fs::File,
    max_bytes: usize,
) -> AppResult<Vec<u8>> {
    use std::io::Read;
    if max_bytes == 0 {
        return Ok(Vec::new());
    }
    let decoder = zstd::stream::Decoder::new(file).map_err(|error| AppError::Storage {
        code: "BLOB_DECOMPRESS_FAILED".to_owned(),
        message: format!("failed to init blob decompressor: {error}"),
        retryable: false,
    })?;
    let mut out = Vec::new();
    decoder
        .take(max_bytes as u64)
        .read_to_end(&mut out)
        .map_err(|error| AppError::Storage {
            code: "BLOB_DECOMPRESS_FAILED".to_owned(),
            message: format!("failed to decompress blob prefix: {error}"),
            retryable: false,
        })?;
    Ok(out)
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> AppResult<()> {
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .map_or_else(|| "blob".into(), |name| name.to_string_lossy()),
        uuid::Uuid::new_v4()
    );
    let tmp = path.with_file_name(tmp_name);
    fs::write(&tmp, bytes).map_err(|error| io_storage_error(&error))?;
    fs::rename(&tmp, path).map_err(|error| {
        let _ = fs::remove_file(&tmp);
        io_storage_error(&error)
    })
}

pub(crate) fn visit_blob_files(
    root: &Path,
    visit: &mut impl FnMut(&Path) -> AppResult<()>,
) -> AppResult<()> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io_storage_error(&error)),
        };
        for entry in entries {
            let entry = entry.map_err(|error| io_storage_error(&error))?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|error| io_storage_error(&error))?;
            if file_type.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_some_and(|ext| ext == "tmp") {
                continue;
            }
            visit(&path)?;
        }
    }
    Ok(())
}

pub(crate) fn prune_empty_parents(mut current: Option<&Path>, root: &Path) -> AppResult<()> {
    while let Some(path) = current {
        if path == root {
            break;
        }
        match fs::remove_dir(path) {
            Ok(()) => current = path.parent(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => current = path.parent(),
            Err(error) if error.kind() == std::io::ErrorKind::DirectoryNotEmpty => break,
            Err(error) => return Err(io_storage_error(&error)),
        }
    }
    Ok(())
}

/// 在途计数表只做单步增减，持锁线程 panic 后数据仍一致：中毒时恢复继续使用，
/// 否则计数永不回落（blob 无法回收）且后续写入全部失败直到重启。
pub(crate) fn lock_recovering<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod poison_tests {
    use super::*;

    #[test]
    fn poisoned_inflight_lock_still_tracks_and_releases_guards() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = BlobStore::open(dir.path()).expect("blob store");
        let blob_ref = store
            .put_message_body(uuid::Uuid::new_v4(), b"body")
            .expect("put");
        // 模拟持锁线程 panic 毒化在途计数表。
        let guard = store.acquire_inflight_guard(&blob_ref).expect("guard");
        let shared = std::sync::Arc::clone(&guard.inflight);
        let _ = std::thread::spawn(move || {
            let _held = shared.lock().expect("lock");
            panic!("poison inflight registry");
        })
        .join();
        assert!(guard.inflight.is_poisoned());

        // 在途期间 delete 必须跳过；guard 释放后计数回落，delete 真正删除。
        store
            .delete_refs(std::slice::from_ref(&blob_ref))
            .expect("skip");
        assert!(store.read(&blob_ref).is_ok());
        drop(guard);
        let second = store.acquire_inflight_guard(&blob_ref).expect("re-acquire");
        drop(second);
        store
            .delete_refs(std::slice::from_ref(&blob_ref))
            .expect("delete");
        assert!(store.read(&blob_ref).is_err());
    }

    #[test]
    fn zstd_compresses_plaintext_and_encrypted_blobs_with_legacy_compat() {
        let dir = tempfile::tempdir().expect("temp dir");
        let key = derive_blob_key("test-passphrase");
        let sample = "MIME-Version: 1.0\r\nContent-Type: text/plain\r\n\r\n"
            .repeat(80)
            .into_bytes();

        // 1. 明文写入自动带 MBXZ\x01 魔数且显著压缩
        let plain_store = BlobStore::open(dir.path()).expect("plain store");
        let plain_id = uuid::Uuid::new_v4();
        let plain_ref = plain_store
            .put_message_body(plain_id, &sample)
            .expect("put plain");
        let on_disk_plain = fs::read(dir.path().join(&plain_ref)).expect("raw plain");
        assert!(on_disk_plain.starts_with(BLOB_ZSTD_MAGIC));
        assert!(on_disk_plain.len() < sample.len() / 4);
        assert_eq!(plain_store.read(&plain_ref).expect("read plain"), sample);
        assert_eq!(
            plain_store
                .read_limited(&plain_ref, 32)
                .expect("read_limited plain"),
            sample[..32]
        );

        // 2. 加密写入先压缩再加密（外层 MBX1，体积仍远小于原始明文）
        let enc_store = BlobStore::open_with_key(dir.path(), key).expect("enc store");
        let enc_id = uuid::Uuid::new_v4();
        let enc_ref = enc_store
            .put_attachment(enc_id, "report.txt", &sample)
            .expect("put enc");
        let on_disk_enc = fs::read(dir.path().join(&enc_ref)).expect("raw enc");
        assert!(on_disk_enc.starts_with(BLOB_MAGIC));
        assert!(on_disk_enc.len() < sample.len() / 4);
        assert_eq!(enc_store.read(&enc_ref).expect("read enc"), sample);
        assert_eq!(
            enc_store
                .read_limited(&enc_ref, 40)
                .expect("read_limited enc"),
            sample[..40]
        );

        // 3. 兼容历史未压缩明文与历史未压缩密文
        let legacy_plain_ref = "legacy/plain.emlpart";
        let legacy_plain_path = dir.path().join(legacy_plain_ref);
        fs::create_dir_all(legacy_plain_path.parent().expect("parent")).expect("mkdir");
        fs::write(&legacy_plain_path, &sample).expect("write legacy plain");
        assert_eq!(
            plain_store
                .read(legacy_plain_ref)
                .expect("read legacy plain"),
            sample
        );
        assert_eq!(
            plain_store
                .read_limited(legacy_plain_ref, 24)
                .expect("read_limited legacy plain"),
            sample[..24]
        );

        let legacy_enc_ref = "legacy/enc.emlpart";
        let legacy_enc_bytes = encrypt_blob_bytes(key, &sample).expect("legacy enc");
        fs::write(dir.path().join(legacy_enc_ref), legacy_enc_bytes).expect("write legacy enc");
        assert_eq!(
            enc_store.read(legacy_enc_ref).expect("read legacy enc"),
            sample
        );
        assert_eq!(
            enc_store
                .read_limited(legacy_enc_ref, 24)
                .expect("read_limited legacy enc"),
            sample[..24]
        );
    }

    #[test]
    fn streamed_blobs_preserve_full_plain_and_zstd_content_and_hold_gc_guard() {
        use std::io::Read as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let store = BlobStore::open(dir.path()).expect("store");
        for data in [b"legacy plaintext".to_vec(), vec![b'a'; 80_000]] {
            let reference = "body.bin";
            fs::write(
                dir.path().join(reference),
                compress_blob_bytes(&data).expect("encode"),
            )
            .expect("fixture");
            let mut stream = store
                .open_read_stream(reference)
                .expect("open")
                .expect("not encrypted");
            store
                .delete_refs(&[reference.to_owned()])
                .expect("guarded GC");
            let mut copied = Vec::new();
            stream.read_to_end(&mut copied).expect("complete read");
            assert_eq!(copied, data);
            assert!(
                store
                    .read_complete_bounded(reference, data.len() - 1)
                    .is_err()
            );
            assert_eq!(
                store.read_complete_bounded(reference, data.len()).unwrap(),
                data
            );
            drop(stream);
            store
                .delete_refs(&[reference.to_owned()])
                .expect("released GC");
        }
    }

    #[test]
    fn encrypted_blobs_decline_stream_and_decode_only_within_compatibility_budget() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = BlobStore::open_with_key(dir.path(), [9; 32]).expect("store");
        let data = vec![b'a'; 80_000];
        let reference = "encrypted.bin";
        let payload = compress_blob_bytes(&data).expect("encode");
        fs::write(
            dir.path().join(reference),
            encrypt_blob_bytes([9; 32], &payload).unwrap(),
        )
        .expect("fixture");
        assert!(store.open_read_stream(reference).expect("open").is_none());
        assert!(
            store
                .read_complete_bounded(reference, data.len() - 1)
                .is_err()
        );
        assert_eq!(
            store.read_complete_bounded(reference, data.len()).unwrap(),
            data
        );
    }
}
