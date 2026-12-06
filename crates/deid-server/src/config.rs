//! TOML 配置与 token 来源解析。

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// 默认空闲自动退出时间（15 分钟）。
pub const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 900;

/// 默認加載的桶：只用最小桶 128。
///
/// 依據（本機實測，`tools/deid-model` eval + 長文本拼接集）：
/// 長文本由 `chunk_text` 切片並保留 32 token 重疊，單 128 桶的實體級
/// recall 與三桶一致，但常駐內存從 ~3.6GB 降到 ~1.3GB。
pub const DEFAULT_BUCKETS: [usize; 1] = [128];

/// 服务配置（`--config <path>` 加载的 TOML）。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 绑定地址；仅允许回环。
    pub bind: String,
    /// 监听端口。
    pub port: u16,
    /// token 来源：`keyring` | `file:<path>` | `env:<VAR>`。
    pub token_source: String,
    /// 模型目录（含 manifest.json）；缺省/不存在 → degraded 仅规则层。
    pub model_dir: Option<PathBuf>,
    /// 模型文件名后缀：`"_int8"` → 加载 `model_{bucket}_int8.onnx`，
    /// `""` → `model_{bucket}.onnx`。定案为 fp32（int8 QDQ 在 HTP 上未融合
    /// 逐算子 Q/DQ，p95 约 8 倍劣化），默认 `""`。
    pub model_suffix: String,
    /// 要加载的桶长集合（升序，如 `[128]`）；缺省 = [`DEFAULT_BUCKETS`]（只 128）。
    ///
    /// 少一个桶就少一份 fp32 BERT-base 权重常驻（每桶约 1.1GB）；
    /// 单桶 `[128]` 实测召回无损（长文本靠 32 token 重叠跨片合并），
    /// 故默认只加载最小桶。
    pub buckets: Option<Vec<usize>>,
    /// onnxruntime.dll 路径；缺省取 `<exe>/ort/onnxruntime.dll`。
    pub ort_dylib_path: Option<PathBuf>,
    /// QNN HTP backend（QnnHtp.dll）路径；缺省取 ort dylib 同目录。
    pub qnn_backend_path: Option<PathBuf>,
    /// NPU 门禁：true 时存在 CPU 回退/无 NER 即拒绝启动。
    pub require_npu: bool,
    /// 默认 `min_score`。
    pub min_score: f32,
    /// 无在途有效 detect，且距最后有效推理完成的空闲退出秒数（默认 900s，0 禁用）。
    pub idle_timeout_secs: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1".to_owned(),
            port: 8765,
            token_source: "keyring".to_owned(),
            model_dir: None,
            model_suffix: String::new(),
            buckets: Some(DEFAULT_BUCKETS.to_vec()),
            ort_dylib_path: None,
            qnn_backend_path: None,
            require_npu: true,
            min_score: 0.5,
            idle_timeout_secs: DEFAULT_IDLE_TIMEOUT_SECS,
        }
    }
}

impl Config {
    /// 从 TOML 文件加载。
    ///
    /// # Errors
    ///
    /// 读取或解析失败时报错。
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("读取配置 {} 失败: {e}", path.display()))?;
        toml::from_str(&text).map_err(|e| format!("解析配置 {} 失败: {e}", path.display()))
    }

    /// 无 `--config` 的独立运行默认配置：模型取 `<exe>/models`（须含
    /// manifest.json 才启用 NER），ort/QNN 取 `<exe>/ort/`，token 走 keyring。
    /// 双击 `deid-server.exe` 即可运行，无需任何配置文件。
    #[must_use]
    pub fn for_standalone() -> Self {
        let mut cfg = Self::default();
        if let Some(exe_dir) = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
        {
            let models = exe_dir.join("models");
            if models.join("manifest.json").is_file() {
                cfg.model_dir = Some(models);
            }
        }
        cfg
    }

    /// 解析 ort dylib 路径：配置值 > `<exe>/ort/onnxruntime.dll`。
    #[must_use]
    pub fn ort_dylib(&self) -> PathBuf {
        if let Some(p) = &self.ort_dylib_path {
            return p.clone();
        }
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|d| d.join("ort").join("onnxruntime.dll")))
            .unwrap_or_else(|| PathBuf::from("ort/onnxruntime.dll"))
    }

    /// 解析 QNN backend 路径：配置值 > ort dylib 同目录 `QnnHtp.dll`。
    #[must_use]
    pub fn qnn_backend(&self) -> PathBuf {
        if let Some(p) = &self.qnn_backend_path {
            return p.clone();
        }
        self.ort_dylib()
            .parent()
            .map_or_else(|| PathBuf::from("QnnHtp.dll"), |d| d.join("QnnHtp.dll"))
    }
}

/// token 来源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenSource {
    /// 从 Windows Credential Manager 读 app-level deid token。
    Keyring,
    /// 从文件读取。
    File(PathBuf),
    /// 从环境变量读取。
    Env(String),
}

impl TokenSource {
    /// 解析 `token_source` 配置串。
    ///
    /// # Errors
    ///
    /// 形态不识别时报错。
    pub fn parse(s: &str) -> Result<Self, String> {
        if s == "keyring" {
            return Ok(Self::Keyring);
        }
        if let Some(path) = s.strip_prefix("file:") {
            return Ok(Self::File(PathBuf::from(path)));
        }
        if let Some(var) = s.strip_prefix("env:") {
            if var.is_empty() {
                return Err("env: 需要变量名".to_owned());
            }
            return Ok(Self::Env(var.to_owned()));
        }
        Err(format!(
            "无法识别的 token_source: {s:?}（支持 keyring / file:<path> / env:<VAR>）"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_source_parse() {
        assert_eq!(TokenSource::parse("keyring").unwrap(), TokenSource::Keyring);
        assert_eq!(
            TokenSource::parse("file:C:/t/tok.txt").unwrap(),
            TokenSource::File(PathBuf::from("C:/t/tok.txt"))
        );
        assert_eq!(
            TokenSource::parse("env:DEID_TOKEN").unwrap(),
            TokenSource::Env("DEID_TOKEN".to_owned())
        );
        assert!(TokenSource::parse("env:").is_err());
        assert!(TokenSource::parse("literal-token").is_err());
    }

    #[test]
    fn config_defaults() {
        let cfg: Config = toml::from_str("").unwrap();
        assert_eq!(cfg.port, 8765);
        assert!(cfg.require_npu);
        assert_eq!(cfg.token_source, "keyring");
    }
}
