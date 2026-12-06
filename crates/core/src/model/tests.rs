#[cfg(test)]
mod proxy_tests {
    use super::super::*;

    pub(crate) fn proxy(kind: ProxyKind, username: Option<&str>) -> AccountProxyConfig {
        AccountProxyConfig {
            account_id: uuid::Uuid::nil(),
            kind,
            host: "proxy.example.com".to_owned(),
            port: 1080,
            username: username.map(ToOwned::to_owned),
        }
    }

    #[test]
    pub(crate) fn builds_socks5_url_without_auth() {
        let url = proxy(ProxyKind::Socks5, None).proxy_url(None);
        assert_eq!(url, "socks5://proxy.example.com:1080");
    }

    #[test]
    pub(crate) fn builds_http_url_with_encoded_credentials() {
        let url = proxy(ProxyKind::Http, Some("user@corp")).proxy_url(Some("p:w/d"));
        assert_eq!(url, "http://user%40corp:p%3Aw%2Fd@proxy.example.com:1080");
    }

    #[test]
    pub(crate) fn omits_password_when_absent() {
        let url = proxy(ProxyKind::Http, Some("user")).proxy_url(None);
        assert_eq!(url, "http://user@proxy.example.com:1080");
    }

    #[test]
    pub(crate) fn percent_encodes_non_ascii_credentials_byte_wise() {
        // 中文密码每字节按 %XX 编码，不得因 `byte as char` 损坏 UTF-8。
        let url = proxy(ProxyKind::Socks5, Some("u")).proxy_url(Some("密"));
        // "密" UTF-8 = E5 AF 86
        assert_eq!(url, "socks5://u:%E5%AF%86@proxy.example.com:1080");
    }
}
