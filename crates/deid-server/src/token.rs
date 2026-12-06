//! Bearer token 解析：keyring / file / env 三种来源。
//!
//! keyring 使用与 mailbox 主程序相同的原生凭据存储和分片协议。

use crate::config::TokenSource;

/// app-level deid token 的 keyring target（与 mailbox `CredentialTarget` 约定一致）。
pub const DEID_TOKEN_TARGET: &str = "mailbox/00000000-0000-0000-0000-000000000000/deid_token";

/// 按配置解析 token。
///
/// # Errors
///
/// 任何来源读不到 token 都报错——鉴权是硬要求，启动方应 fail-closed。
pub fn resolve_token(source: &TokenSource) -> Result<String, String> {
    let token = match source {
        TokenSource::Keyring => read_keyring()?,
        TokenSource::File(path) => std::fs::read_to_string(path)
            .map_err(|e| format!("读取 token 文件 {} 失败: {e}", path.display()))?,
        TokenSource::Env(var) => {
            std::env::var(var).map_err(|_| format!("环境变量 {var} 未设置或为空"))?
        }
    };
    let token = token.trim().to_owned();
    if token.is_empty() {
        return Err("token 来源解析得到空字符串".to_owned());
    }
    Ok(token)
}

/// 独立运行自举：keyring 无 token 时生成随机 token 写入共享 target。
/// mailbox-app 与其他应用读同一 target，双方任意先启动皆可配对。
///
/// # Errors
///
/// keyring 读写失败时报错。
pub fn ensure_keyring_token() -> Result<String, String> {
    mailbox_keyring::with_exclusive(|| {
        if let Some(token) = mailbox_keyring::get(DEID_TOKEN_TARGET)? {
            return Ok(token);
        }
        let token = generate_token();
        mailbox_keyring::set(DEID_TOKEN_TARGET, &token)?;
        Ok(token)
    })
    .and_then(std::convert::identity)
    .map_err(|error| error.to_string())
}

/// 生成 `deid-<32hex>` 随机 token。
#[must_use]
fn generate_token() -> String {
    use std::fmt::Write as _;

    let bytes: [u8; 16] = rand::random();
    let mut hex = String::with_capacity(37);
    hex.push_str("deid-");
    for b in bytes {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

fn read_keyring() -> Result<String, String> {
    mailbox_keyring::get(DEID_TOKEN_TARGET)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "系统凭据库中没有脱敏服务令牌".to_owned())
}
