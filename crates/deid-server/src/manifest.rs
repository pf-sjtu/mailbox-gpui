//! `manifest.json` 完整性校验：逐文件 sha256 比对，篡改即拒绝启动。

use std::collections::BTreeMap;
use std::path::Path;

use std::fmt::Write as _;

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// manifest.json 结构（`tools/deid-model` 产物）。
#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    /// 模型版本串。
    #[serde(default)]
    pub model_version: String,
    /// 要求的 ORT 版本（仅记录，不强制）。
    #[serde(default)]
    pub ort_version: Option<String>,
    /// 文件名 → sha256（hex）。
    #[serde(default)]
    pub files: BTreeMap<String, String>,
}

/// 校验 `dir/manifest.json` 及其中列出的所有文件。
///
/// # Errors
///
/// manifest 缺失/损坏、文件缺失或哈希不匹配时报错。
pub fn verify_manifest(dir: &Path) -> Result<Manifest, String> {
    let manifest_path = dir.join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("读取 {} 失败: {e}", manifest_path.display()))?;
    let manifest: Manifest =
        serde_json::from_str(&text).map_err(|e| format!("manifest.json 解析失败: {e}"))?;
    if manifest.files.is_empty() {
        return Err("manifest.json 未列出任何文件".to_owned());
    }
    for (name, expected) in &manifest.files {
        let path = dir.join(name);
        let bytes = std::fs::read(&path).map_err(|e| format!("读取模型文件 {name} 失败: {e}"))?;
        let actual = hex_sha256(&bytes);
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "文件 {name} sha256 不匹配（manifest 校验失败，疑似篡改）"
            ));
        }
    }
    Ok(manifest)
}

/// sha256 → 小写 hex。
#[must_use]
pub fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("model_128.onnx"), b"fake-onnx").unwrap();
        std::fs::write(dir.path().join("tokenizer.json"), b"{}").unwrap();
        let manifest = serde_json::json!({
            "model_version": "fake-v1",
            "files": {
                "model_128.onnx": hex_sha256(b"fake-onnx"),
                "tokenizer.json": hex_sha256(b"{}"),
            }
        });
        std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
        dir
    }

    #[test]
    fn valid_manifest_passes() {
        let dir = fixture_dir();
        let m = verify_manifest(dir.path()).unwrap();
        assert_eq!(m.model_version, "fake-v1");
    }

    #[test]
    fn tampered_file_fails() {
        let dir = fixture_dir();
        std::fs::write(dir.path().join("model_128.onnx"), b"evil").unwrap();
        let err = verify_manifest(dir.path()).unwrap_err();
        assert!(err.contains("sha256"), "{err}");
    }

    #[test]
    fn missing_manifest_fails() {
        let dir = tempfile::tempdir().unwrap();
        assert!(verify_manifest(dir.path()).is_err());
    }

    #[test]
    fn sha256_known_vector() {
        // NIST 已知向量：sha256("abc")
        assert_eq!(
            hex_sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
