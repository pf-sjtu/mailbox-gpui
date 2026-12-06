//! 原始文件预检不得改变完整读取的边界、密文认证及压缩兼容。
use mailbox_core::AppError;
use mailbox_storage::BlobStore;

fn error_code(error: AppError) -> String {
    match error {
        AppError::Validation { code, .. } | AppError::Storage { code, .. } => code,
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn raw_budget_preserves_empty_exact_and_over_limit_semantics() {
    let dir = tempfile::tempdir().unwrap();
    let store = BlobStore::open(dir.path()).unwrap();
    std::fs::write(dir.path().join("raw"), b"12345").unwrap();
    assert_eq!(store.read_complete_bounded("raw", 5).unwrap(), b"12345");
    for limit in [0, 4] {
        assert_eq!(
            error_code(store.read_complete_bounded("raw", limit).unwrap_err()),
            "BLOB_READ_LIMIT"
        );
    }
    std::fs::write(dir.path().join("empty"), b"").unwrap();
    assert!(store.read_complete_bounded("empty", 0).unwrap().is_empty());
    store.delete_refs(&["raw".into()]).unwrap();
    assert!(
        !dir.path().join("raw").exists(),
        "failed read releases GC guard"
    );
}

#[test]
fn ciphertext_budget_keeps_64_byte_allowance_and_authenticates_in_budget() {
    let dir = tempfile::tempdir().unwrap();
    let store = BlobStore::open_with_key(dir.path(), [7; 32]).unwrap();
    let mut invalid = b"MBX1".to_vec();
    invalid.resize(65, 0);
    std::fs::write(dir.path().join("cipher"), &invalid).unwrap();
    assert_eq!(
        error_code(store.read_complete_bounded("cipher", 0).unwrap_err()),
        "BLOB_READ_LIMIT"
    );
    invalid.pop();
    std::fs::write(dir.path().join("cipher"), invalid).unwrap();
    assert_eq!(
        error_code(store.read_complete_bounded("cipher", 0).unwrap_err()),
        "BLOB_DECRYPT_FAILED"
    );
}

#[test]
fn compressed_and_encrypted_compressed_output_stays_bounded() {
    let data = vec![b'x'; 80_000];
    let dir = tempfile::tempdir().unwrap();
    for (name, store) in [
        ("plain", BlobStore::open(dir.path()).unwrap()),
        (
            "cipher",
            BlobStore::open_with_key(dir.path(), [7; 32]).unwrap(),
        ),
    ] {
        let reference = store
            .put_attachment(uuid::Uuid::new_v4(), name, &data)
            .unwrap();
        assert_eq!(
            store.read_complete_bounded(&reference, data.len()).unwrap(),
            data
        );
        assert_eq!(
            error_code(
                store
                    .read_complete_bounded(&reference, data.len() - 1)
                    .unwrap_err()
            ),
            "BLOB_READ_LIMIT"
        );
    }
}

#[test]
fn known_oversized_zstd_header_rejects_before_truncated_payload_decode() {
    let dir = tempfile::tempdir().unwrap();
    let store = BlobStore::open(dir.path()).unwrap();
    let compressed = zstd::bulk::compress(&vec![b'x'; 80_000], 3).unwrap();
    let header = &compressed[..12];
    assert_eq!(
        zstd::zstd_safe::get_frame_content_size(header).unwrap(),
        Some(80_000)
    );
    let mut packed = b"MBXZ\x01".to_vec();
    packed.extend_from_slice(header);
    std::fs::write(dir.path().join("truncated"), packed).unwrap();
    assert_eq!(
        error_code(store.read_complete_bounded("truncated", 100).unwrap_err()),
        "BLOB_READ_LIMIT"
    );
}

#[test]
fn unknown_length_and_concatenated_zstd_keep_actual_output_budget() {
    let dir = tempfile::tempdir().unwrap();
    let store = BlobStore::open(dir.path()).unwrap();
    let unknown = zstd::stream::encode_all(&b"unknown length"[..], 3).unwrap();
    assert_eq!(
        zstd::zstd_safe::get_frame_content_size(&unknown).unwrap(),
        None
    );
    let mut packed = b"MBXZ\x01".to_vec();
    packed.extend_from_slice(&unknown);
    std::fs::write(dir.path().join("unknown"), packed).unwrap();
    assert_eq!(
        store.read_complete_bounded("unknown", 14).unwrap(),
        b"unknown length"
    );
    assert_eq!(
        error_code(store.read_complete_bounded("unknown", 13).unwrap_err()),
        "BLOB_READ_LIMIT"
    );
    let mut packed = b"MBXZ\x01".to_vec();
    for _ in 0..2 {
        packed.extend(zstd::bulk::compress(b"12345", 3).unwrap());
    }
    std::fs::write(dir.path().join("concat"), packed).unwrap();
    assert_eq!(
        store.read_complete_bounded("concat", 10).unwrap(),
        b"1234512345"
    );
    assert_eq!(
        error_code(store.read_complete_bounded("concat", 9).unwrap_err()),
        "BLOB_READ_LIMIT"
    );
}
