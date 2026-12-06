use super::*;

/// 解析 `DOMAIN\user` / `user@upn` / 纯用户名为 NTLM (domain, user)。
#[must_use]
pub fn split_ntlm_identity(username: &str) -> (String, String) {
    let trimmed = username.trim();
    if let Some((domain, user)) = trimmed.split_once('\\') {
        return (domain.to_owned(), user.to_owned());
    }
    if let Some((user, domain)) = trimmed.split_once('@') {
        // UPN：domain 用 DNS 后缀，user 用本地部分（与常见 on-prem 兼容）
        return (domain.to_owned(), user.to_owned());
    }
    (String::new(), trimmed.to_owned())
}

/// 从多个 WWW-Authenticate 头中提取 NTLM Type2 base64。
pub(crate) fn extract_ntlm_challenge<'a>(
    headers: impl IntoIterator<Item = &'a HeaderValue>,
) -> Option<String> {
    for value in headers {
        let Ok(text) = value.to_str() else {
            continue;
        };
        // 可能 "NTLM <b64>" 或 "Negotiate, NTLM <b64>"
        for part in text.split([',', '\n']) {
            let part = part.trim();
            let rest = part
                .strip_prefix("NTLM ")
                .or_else(|| part.strip_prefix("Ntlm "))
                .or_else(|| part.strip_prefix("ntlm "));
            if let Some(b64) = rest.map(str::trim).filter(|s| !s.is_empty()) {
                return Some(b64.to_owned());
            }
        }
    }
    None
}
