//! 生成只读的本地 HTML，供系统关联的浏览器打开。

use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::PathBuf,
    sync::Mutex,
};

use gpui_kit::App;
use uuid::Uuid;

use super::source::sanitize;

const CSP: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; object-src 'none';";
static PREVIEWS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// 净化正文并独占创建随机名称的临时预览文件。
///
/// # Errors
/// 文件无法创建、写入或登记时返回错误。
pub fn export_safe_browser_preview(raw_html: &str, title: &str) -> Result<PathBuf, String> {
    export_safe_browser_preview_if(raw_html, title, || true)
}

pub(crate) fn export_safe_browser_preview_if(
    raw_html: &str,
    title: &str,
    permitted: impl FnOnce() -> bool,
) -> Result<PathBuf, String> {
    let body = sanitize(raw_html, true);
    let title = title
        .chars()
        .take(512)
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let path = std::env::temp_dir().join(format!("mailbox-preview-{}.html", Uuid::new_v4()));
    let mut pending = PREVIEWS.lock().map_err(|error| error.to_string())?;
    if !permitted() {
        return Err("APP_LOCKED".to_owned());
    }
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)
        .map_err(|error| error.to_string())?;
    let result = write!(
        file,
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"{CSP}\"><meta name=\"referrer\" content=\"no-referrer\"><title>{title}</title><style>body{{font:14px/1.6 system-ui,sans-serif;max-width:80ch;margin:2rem auto;padding:0 1rem;overflow-wrap:anywhere}}table{{display:block;overflow:auto;border-collapse:collapse}}td,th{{border:1px solid #ccc;padding:.4rem}}img{{max-width:100%}}pre{{overflow:auto}}blockquote{{border-inline-start:2px solid #ccc;padding-inline-start:1rem}}</style></head><body>{body}</body></html>"
    );
    drop(file);
    if let Err(error) = result {
        if fs::remove_file(&path).is_err() {
            pending.push(path);
        }
        return Err(error.to_string());
    }
    pending.push(path.clone());
    Ok(path)
}

/// 导出并通过 GPUI 平台接口交给默认浏览器。
///
/// # Errors
/// 文件写入失败或无法转换为本地文件 URL 时返回错误。
pub fn open_safe_browser_preview(raw_html: &str, title: &str, cx: &App) -> Result<PathBuf, String> {
    mailbox_service::network_policy::require_network_access().map_err(|error| error.to_string())?;
    let path = export_safe_browser_preview(raw_html, title)?;
    let url =
        url::Url::from_file_path(&path).map_err(|()| "Invalid preview file URL".to_owned())?;
    cx.open_url(url.as_str());
    Ok(path)
}

/// 清理本进程导出的预览。在应用锁定和退出时调用。
///
/// # Errors
/// 有文件未能删除时返回首个错误并留待下次重试。
pub fn cleanup_safe_previews() -> Result<(), String> {
    let mut pending = PREVIEWS.lock().map_err(|error| error.to_string())?;
    let mut first_error = None;
    pending.retain(|path| match fs::remove_file(path) {
        Ok(()) => false,
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(error) => {
            first_error.get_or_insert_with(|| error.to_string());
            true
        }
    });
    first_error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::export_safe_browser_preview_if;

    #[test]
    fn lock_during_sanitization_refuses_to_export_preview() {
        assert_eq!(
            export_safe_browser_preview_if("<p>Private message</p>", "Private title", || false),
            Err("APP_LOCKED".to_owned())
        );
    }
}
