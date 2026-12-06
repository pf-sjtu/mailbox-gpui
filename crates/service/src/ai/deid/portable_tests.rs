use super::{Bundle, FILES, MAGIC, lower_hex};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

fn unsigned_arm64_gui() -> Vec<u8> {
    let mut bytes = vec![0_u8; 512];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60..64].copy_from_slice(&64_u32.to_le_bytes());
    bytes[64..68].copy_from_slice(b"PE\0\0");
    bytes[68..70].copy_from_slice(&0xAA64_u16.to_le_bytes());
    bytes[70..72].copy_from_slice(&1_u16.to_le_bytes());
    bytes[84..86].copy_from_slice(&112_u16.to_le_bytes());
    bytes[88..90].copy_from_slice(&0x020B_u16.to_le_bytes());
    bytes[156..158].copy_from_slice(&2_u16.to_le_bytes());
    bytes[216..220].copy_from_slice(&256_u32.to_le_bytes());
    bytes[220..224].copy_from_slice(&256_u32.to_le_bytes());
    bytes
}

fn append_bundle(mut bytes: Vec<u8>) -> Vec<u8> {
    append_payload(&mut bytes, |name| format!("fixture/{name}").into_bytes());
    bytes
}

fn append_payload(bytes: &mut Vec<u8>, content: impl Fn(&str) -> Vec<u8>) {
    let files = FILES
        .lines()
        .map(|name| {
            let data = content(name);
            serde_json::json!({
                "path": name,
                "size": data.len(),
                "sha256": lower_hex(&Sha256::digest(&data)),
            })
        })
        .collect::<Vec<_>>();
    let index = serde_json::to_vec(&serde_json::json!({"format": 1, "files": files})).unwrap();
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&u32::try_from(index.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(&index);
    for name in FILES.lines() {
        bytes.extend_from_slice(&content(name));
    }
}

fn prepare(exe: &Path, cache: &Path) -> std::io::Result<std::path::PathBuf> {
    Bundle::open(exe)?
        .expect("发现内嵌单文件载荷")
        .materialize(cache)
}

#[test]
fn unbundled_gui_pe_has_no_portable_payload() {
    let folder = tempfile::tempdir().unwrap();
    let exe = folder.path().join("mailbox-app.exe");
    fs::write(&exe, unsigned_arm64_gui()).unwrap();
    assert!(Bundle::open(&exe).unwrap().is_none());
}

#[test]
fn portable_payload_is_published_once_for_concurrent_readers() {
    let folder = tempfile::tempdir().unwrap();
    let exe = folder.path().join("mailbox-app.exe");
    let cache = folder.path().join("cache");
    fs::write(&exe, append_bundle(unsigned_arm64_gui())).unwrap();
    let server = std::thread::scope(|scope| {
        let parallel = scope.spawn(|| prepare(&exe, &cache).unwrap());
        let server = prepare(&exe, &cache).unwrap();
        assert_eq!(server, parallel.join().unwrap());
        server
    });
    assert_eq!(1, fs::read_dir(&cache).unwrap().count());
    for name in FILES.lines() {
        assert_eq!(
            fs::read_to_string(server.parent().unwrap().join(name)).unwrap(),
            format!("fixture/{name}")
        );
    }
    assert_eq!(prepare(&exe, &cache).unwrap(), server);
}

#[test]
fn portable_runtime_repairs_missing_and_modified_cached_files() {
    let folder = tempfile::tempdir().unwrap();
    let exe = folder.path().join("mailbox-app.exe");
    let cache = folder.path().join("cache");
    fs::write(&exe, append_bundle(unsigned_arm64_gui())).unwrap();
    let server = prepare(&exe, &cache).unwrap();
    let root = server.parent().unwrap();
    let missing = root.join("models").join("manifest.json");
    let untouched = root.join("models").join("tokenizer.json");
    let untouched_before = fs::metadata(&untouched).unwrap().modified().unwrap();
    let mut wrong_server = fs::read(&server).unwrap();
    wrong_server[0] ^= 1;
    fs::write(&server, wrong_server).unwrap();
    fs::remove_file(&missing).unwrap();

    assert_eq!(prepare(&exe, &cache).unwrap(), server);
    assert_eq!(
        fs::read_to_string(&server).unwrap(),
        "fixture/deid-server.exe"
    );
    assert_eq!(
        fs::read_to_string(missing).unwrap(),
        "fixture/models/manifest.json"
    );
    assert_eq!(
        fs::metadata(untouched).unwrap().modified().unwrap(),
        untouched_before
    );
}

#[test]
fn portable_payload_checks_boundaries_and_hashes_before_publishing() {
    let folder = tempfile::tempdir().unwrap();
    let exe = folder.path().join("mailbox-app.exe");
    let cache = folder.path().join("cache");
    let mut bytes = append_bundle(unsigned_arm64_gui());
    fs::write(&exe, &bytes[..513]).unwrap();
    assert!(Bundle::open(&exe).is_err(), "标记被截断");
    fs::write(&exe, &bytes[..bytes.len() - 1]).unwrap();
    assert!(Bundle::open(&exe).is_err(), "载荷长度不符");
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&exe, bytes).unwrap();
    assert!(prepare(&exe, &cache).is_err(), "载荷摘要不符");
    assert_eq!(0, fs::read_dir(&cache).unwrap().count());
}

#[test]
fn cache_repair_rejects_tampered_source_before_replacing_a_file() {
    let folder = tempfile::tempdir().unwrap();
    let exe = folder.path().join("mailbox-app.exe");
    let cache = folder.path().join("cache");
    let mut bytes = append_bundle(unsigned_arm64_gui());
    fs::write(&exe, &bytes).unwrap();
    let root = prepare(&exe, &cache).unwrap();
    let damaged = root.parent().unwrap().join(FILES.lines().last().unwrap());
    fs::write(&damaged, b"old").unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&exe, bytes).unwrap();

    assert!(prepare(&exe, &cache).is_err());
    assert_eq!(fs::read(damaged).unwrap(), b"old");
}

#[cfg(windows)]
#[test]
fn deployment_resolution_honors_explicit_path_and_unbundled_sidecars() {
    use super::super::managed_proc::locate_deid_server_for_executable;

    let folder = tempfile::tempdir().unwrap();
    let exe = folder.path().join("moved Mailbox.exe");
    let explicit = folder.path().join("explicit server.exe");
    let nested = folder.path().join("deid").join("deid-server.exe");
    let adjacent = folder.path().join("deid-server.exe");
    fs::write(&exe, unsigned_arm64_gui()).unwrap();
    fs::create_dir(nested.parent().unwrap()).unwrap();
    for server in [&explicit, &nested, &adjacent] {
        fs::write(server, b"fixture").unwrap();
    }
    let mut deid = mailbox_core::DeidConfig {
        server_path: Some(explicit.to_str().unwrap().to_owned()),
        ..mailbox_core::DeidConfig::default()
    };
    assert_eq!(
        locate_deid_server_for_executable(&deid, || panic!("显式路径不需要定位程序")).unwrap(),
        explicit
    );
    fs::remove_file(explicit).unwrap();
    assert!(locate_deid_server_for_executable(&deid, || Ok(exe.clone())).is_err());
    deid.server_path = None;
    assert_eq!(
        locate_deid_server_for_executable(&deid, || Ok(exe.clone())).unwrap(),
        nested
    );
    fs::remove_file(nested).unwrap();
    assert_eq!(
        locate_deid_server_for_executable(&deid, || Ok(exe)).unwrap(),
        adjacent
    );
}

#[cfg(windows)]
#[test]
fn offline_policy_uses_bundled_manifest_and_respects_explicit_override() {
    use super::super::session::offline_expected_policy_for_executable;
    use super::MODEL_MANIFEST;

    let folder = tempfile::tempdir().unwrap();
    let exe = folder.path().join("moved Mailbox.exe");
    let mut bytes = unsigned_arm64_gui();
    let manifest = br#"{"model_version":"embedded"}"#;
    append_payload(&mut bytes, |name| {
        if name == MODEL_MANIFEST {
            manifest.to_vec()
        } else {
            name.as_bytes().to_vec()
        }
    });
    fs::write(&exe, &bytes).unwrap();
    let sibling = folder.path().join("models").join("manifest.json");
    fs::create_dir(sibling.parent().unwrap()).unwrap();
    fs::write(&sibling, br#"{"model_version":"legacy"}"#).unwrap();
    let mut config = mailbox_core::DeidConfig::default();
    assert_eq!(
        offline_expected_policy_for_executable(&config, Some(&exe)).as_deref(),
        Some("rules2+embedded+merge1")
    );

    let start = bytes
        .windows(manifest.len())
        .position(|part| part == manifest)
        .unwrap();
    bytes[start] ^= 1;
    fs::write(&exe, &bytes).unwrap();
    assert!(offline_expected_policy_for_executable(&config, Some(&exe)).is_none());

    config.server_path = Some(
        folder
            .path()
            .join("external.exe")
            .to_str()
            .unwrap()
            .to_owned(),
    );
    assert_eq!(
        offline_expected_policy_for_executable(&config, Some(&exe)).as_deref(),
        Some("rules2+legacy+merge1")
    );
}
