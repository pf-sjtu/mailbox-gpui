//! 旧 `MBX1` 认证读取的兼容性与跨遍篡改回归。
#![cfg(feature = "sqlcipher")]

use mailbox_core::AppError;
use mailbox_storage::BlobStore;
use std::io::{Read, Seek, SeekFrom, Write};

fn code(error: &AppError) -> &str {
    match error {
        AppError::Validation { code, .. } | AppError::Storage { code, .. } => code,
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn verifies_old_mbx1_before_returning_a_stream() {
    let root = tempfile::tempdir().unwrap();
    let store = BlobStore::open_with_key(root.path(), [17; 32]).unwrap();
    for data in [Vec::new(), vec![42], vec![b'a'; 140_000]] {
        let reference = store.put_message_body(uuid::Uuid::new_v4(), &data).unwrap();
        let mut reader = store
            .open_verified_read_stream(&reference, u64::MAX, &mut || Ok(()))
            .unwrap()
            .unwrap();
        let mut actual = Vec::new();
        reader.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, data);
        drop(reader);

        let path = root.path().join(&reference);
        let mut packed = std::fs::read(&path).unwrap();
        *packed.last_mut().unwrap() ^= 1;
        std::fs::write(&path, packed).unwrap();
        let result = store.open_verified_read_stream(&reference, u64::MAX, &mut || Ok(()));
        assert!(matches!(result, Err(error) if code(&error) == "BLOB_DECRYPT_FAILED"));
        assert!(store.read_limited(&reference, 1).is_err());
    }
}

#[test]
fn changed_ciphertext_chunk_never_reaches_the_reader() {
    let root = tempfile::tempdir().unwrap();
    let store = BlobStore::open_with_key(root.path(), [17; 32]).unwrap();
    let mut state = 0x8a17_13fb_6612_0a55_u64;
    let data: Vec<u8> = (0..24_000)
        .flat_map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()
        })
        .collect();
    let reference = store.put_message_body(uuid::Uuid::new_v4(), &data).unwrap();
    let path = root.path().join(&reference);
    assert_eq!(
        std::fs::metadata(&path).unwrap().len(),
        data.len() as u64 + 32
    );
    let mut reader = store
        .open_verified_read_stream(&reference, u64::MAX, &mut || Ok(()))
        .unwrap()
        .unwrap();
    store.delete_refs(std::slice::from_ref(&reference)).unwrap();
    assert!(path.exists());

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let offset = 16 + 80_000;
    file.seek(SeekFrom::Start(offset)).unwrap();
    let mut changed = [0];
    file.read_exact(&mut changed).unwrap();
    changed[0] ^= 1;
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.write_all(&changed).unwrap();
    file.sync_all().unwrap();
    let mut actual = Vec::new();
    assert_eq!(
        reader.read_to_end(&mut actual).unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    assert!(!actual.is_empty() && actual.len() < 80_000);
    assert_eq!(actual, data[..actual.len()]);
    drop((reader, file));
    store.delete_refs(&[reference]).unwrap();
    assert!(!path.exists());
}

#[test]
fn cancellation_during_authentication_releases_gc_protection() {
    let root = tempfile::tempdir().unwrap();
    let store = BlobStore::open_with_key(root.path(), [17; 32]).unwrap();
    let reference = store
        .put_message_body(uuid::Uuid::new_v4(), b"body")
        .unwrap();
    let mut checks = 0;
    let result = store.open_verified_read_stream(&reference, u64::MAX, &mut || {
        checks += 1;
        if checks >= 2 {
            Err(AppError::validation("TEST_CANCELLED", "fixture stop"))
        } else {
            Ok(())
        }
    });
    assert!(matches!(result, Err(error) if code(&error) == "TEST_CANCELLED"));
    store.delete_refs(std::slice::from_ref(&reference)).unwrap();
    assert!(!root.path().join(reference).exists());
}

#[test]
fn ciphertext_budget_and_full_replay_check_the_complete_frame() {
    let root = tempfile::tempdir().unwrap();
    let store = BlobStore::open_with_key(root.path(), [17; 32]).unwrap();
    let data = b"body";
    let reference = store.put_message_body(uuid::Uuid::new_v4(), data).unwrap();
    let over = store.open_verified_read_stream(&reference, 3, &mut || Ok(()));
    assert!(matches!(over, Err(error) if code(&error) == "BLOB_READ_LIMIT"));
    let path = root.path().join(&reference);
    let original = std::fs::read(&path).unwrap();
    let mut nonce_changed = original.clone();
    nonce_changed[4] ^= 1;
    let mut trailing = original.clone();
    trailing.push(0);
    for changed in [nonce_changed, trailing] {
        std::fs::write(&path, &original).unwrap();
        let mut reader = store
            .open_verified_read_stream(&reference, 4, &mut || Ok(()))
            .unwrap()
            .unwrap();
        std::fs::write(&path, changed).unwrap();
        let mut actual = Vec::new();
        assert_eq!(
            reader.read_to_end(&mut actual).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        assert_eq!(actual, data);
        assert!(reader.read(&mut [0]).is_err());
    }
}
