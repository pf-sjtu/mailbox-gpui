//! 应用配置目录下的数据库与 blob 路径测试。

use mailbox_core::AppPaths;
use mailbox_storage::{BlobStore, MailboxStore};

#[test]
fn opens_database_and_blob_store_from_app_paths() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());

    let _store = MailboxStore::open_app_database(&paths).expect("app database opens");
    let blob_store = BlobStore::open_app_blobs(&paths).expect("app blob store opens");

    assert!(paths.database_file().exists());
    assert!(paths.blob_dir().exists());
    assert_eq!(blob_store.root(), paths.blob_dir());
}
