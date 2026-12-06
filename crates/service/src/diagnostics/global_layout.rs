//! 原生布局诊断的隔离校验、合成邮件夹具和回执。

use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

/// 布局诊断的启动参数。
pub const MODE: &str = "--diagnostic-global-layout";
/// 桌面宿主尚未接管诊断参数时的提示。
pub const NATIVE_LAYOUT_REQUIRED: &str = "GLOBAL_LAYOUT_GPUI_REQUIRED: 请用 GPUI 原生布局诊断验收";
/// 布局诊断回执文件名。
pub const RECEIPT: &str = "layout-receipt.json";

/// 加载布局验收所用的合成邮件和设置响应。
///
/// # Errors
///
/// 内嵌 JSON 夹具无法解析时返回错误。
pub fn load_fixture() -> Result<HashMap<String, Value>, serde_json::Error> {
    serde_json::from_str(include_str!("global_layout_commands.json"))
}

/// 布局验收请求。
#[derive(Debug)]
pub struct Request {
    /// 隔离资料目录。
    pub profile: PathBuf,
    /// 预期逻辑宽度。
    pub width: u32,
    /// 界面语言。
    pub locale: &'static str,
}

impl Request {
    /// 解析隔离原生验收的显式参数。
    ///
    /// # Errors
    ///
    /// 缺少观测模式、目录或支持的尺寸和语言时返回错误。
    pub fn parse(args: &[String]) -> Result<Self, String> {
        if !args.iter().any(|arg| arg == "--observe-runtime") {
            return Err("GLOBAL_LAYOUT_OBSERVATION_REQUIRED".into());
        }
        let argument = |prefix: &str| args.iter().find_map(|arg| arg.strip_prefix(prefix));
        let profile = argument("--layout-profile=")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .ok_or("GLOBAL_LAYOUT_PROFILE_REQUIRED")?;
        let width = argument("--layout-width=")
            .and_then(|value| value.parse::<u32>().ok())
            .filter(|value| (360..=1600).contains(value))
            .ok_or("GLOBAL_LAYOUT_WIDTH_INVALID")?;
        let locale = match argument("--layout-locale=") {
            Some("zh-CN") => "zh-CN",
            Some("en-US") => "en-US",
            _ => return Err("GLOBAL_LAYOUT_LOCALE_INVALID".into()),
        };
        Ok(Self {
            profile,
            width,
            locale,
        })
    }
}

/// 验证请求目录与预期资料目录一致，且尚未写入内容。
///
/// # Errors
///
/// 目录无法解析、身份不匹配或目录已有内容时返回错误。
pub fn checked_profile(requested: &Path, expected: &Path) -> Result<PathBuf, String> {
    let canonical = |path: &Path| {
        fs::canonicalize(path).map_err(|_| "GLOBAL_LAYOUT_PROFILE_MISSING".to_owned())
    };
    let profile = canonical(requested)?;
    if profile != canonical(expected)? {
        return Err("GLOBAL_LAYOUT_PROFILE_MISMATCH".into());
    }
    if fs::read_dir(&profile)
        .map_err(|_| "GLOBAL_LAYOUT_PROFILE_UNREADABLE")?
        .next()
        .is_some()
    {
        return Err("GLOBAL_LAYOUT_PROFILE_NOT_EMPTY".into());
    }
    Ok(profile)
}

/// 原生窗口报告的像素尺寸和缩放。
pub struct NativeMeasurement {
    /// 系统缩放比例。
    pub scale: f64,
    /// 可用像素宽度。
    pub client_width: u32,
    /// 可用像素高度。
    pub client_height: u32,
}

/// 验证原生窗口尺寸并写入一份独占回执。
///
/// # Errors
///
/// 回执超限、无法编码或输出文件无法独占创建时返回错误标识。
pub fn write_receipt(
    output: &Path,
    measurement: &NativeMeasurement,
    probe: &Value,
    width: u32,
    locale: &str,
) -> Result<bool, &'static str> {
    let NativeMeasurement {
        scale,
        client_width,
        client_height,
    } = *measurement;
    let width_matches = (f64::from(client_width) / scale - f64::from(width)).abs() <= 1.0;
    let passed = probe.get("passed").and_then(Value::as_bool) == Some(true)
        && (scale - 1.5).abs() < 0.001
        && width_matches;
    let receipt = json!({
        "passed": passed,
        "packaged_window": true,
        "locale": locale,
        "requested_width": width,
        "native": {
            "scale_factor": scale,
            "client_width": client_width,
            "client_height": client_height,
            "width_matches": width_matches,
        },
        "probe": probe,
    });
    let bytes = serde_json::to_vec(&receipt).map_err(|_| "GLOBAL_LAYOUT_RECEIPT_INVALID")?;
    if bytes.len() > 65_536 {
        return Err("GLOBAL_LAYOUT_RECEIPT_TOO_LARGE");
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .map_err(|_| "GLOBAL_LAYOUT_RECEIPT_WRITE_FAILED")?;
    std::io::Write::write_all(&mut file, &bytes)
        .map_err(|_| "GLOBAL_LAYOUT_RECEIPT_WRITE_FAILED")?;
    Ok(passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_observation_accepts_supported_sizes_and_languages() {
        let mut args = [
            "--observe-runtime",
            "--layout-profile=test profile",
            "--layout-width=390",
            "--layout-locale=en-US",
        ]
        .map(String::from);
        let request = Request::parse(&args).unwrap();
        assert_eq!(request.width, 390);
        assert_eq!(request.locale, "en-US");
        assert!(Request::parse(&args[1..]).is_err());
        args[2] = "--layout-width=320".into();
        assert!(Request::parse(&args).is_err());
    }

    #[test]
    fn never_uses_a_different_or_nonempty_mailbox_profile() {
        let profile = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        assert!(checked_profile(profile.path(), other.path()).is_err());
        assert!(checked_profile(profile.path(), profile.path()).is_ok());
        fs::write(profile.path().join("settings.json"), b"{}").unwrap();
        assert!(checked_profile(profile.path(), profile.path()).is_err());
    }
}
