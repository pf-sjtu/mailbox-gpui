//! 安全凭据 target 与系统 keyring 访问抽象。

use crate::{APP_NAME, AccountId, AppError, AppResult, CredentialKind};
/// keyring 服务名。
pub const KEYRING_SERVICE: &str = APP_NAME;

/// 指向单个账号凭据的稳定 target。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialTarget {
    account_id: AccountId,
    kind: CredentialKind,
}

impl CredentialTarget {
    /// 构造账号凭据 target。
    #[must_use]
    pub const fn new(account_id: AccountId, kind: CredentialKind) -> Self {
        Self { account_id, kind }
    }

    /// 账号 ID。
    #[must_use]
    pub const fn account_id(&self) -> AccountId {
        self.account_id
    }

    /// 凭据种类。
    #[must_use]
    pub const fn kind(&self) -> CredentialKind {
        self.kind
    }

    /// 与 Windows Credential Manager 脚本一致的规范 target。
    #[must_use]
    pub fn canonical_name(&self) -> String {
        format!(
            "{KEYRING_SERVICE}/{}/{}",
            self.account_id,
            self.kind.as_target_part()
        )
    }
}

/// 凭据安全存储接口。实现方不得把 secret 写入 DB/settings/log。
pub trait SecretStore {
    /// 写入或覆盖 secret。
    ///
    /// # Errors
    ///
    /// 当系统 keyring 不可用或拒绝写入时返回错误。
    fn set_secret(&self, target: &CredentialTarget, secret: &str) -> AppResult<()>;

    /// 读取 secret；不存在时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 当系统 keyring 不可用或读取失败时返回错误。
    fn get_secret(&self, target: &CredentialTarget) -> AppResult<Option<String>>;

    /// 删除 secret；不存在时返回 `Ok(false)`。
    ///
    /// # Errors
    ///
    /// 当系统 keyring 不可用或删除失败时返回错误。
    fn delete_secret(&self, target: &CredentialTarget) -> AppResult<bool>;

    /// 同步锁定凭据读取和关联写入之间的区间。默认实现供进程内存储使用。
    ///
    /// # Errors
    /// 实现无法取得其存储锁时返回错误，回调不会执行。
    fn with_exclusive<T>(&self, operation: impl FnOnce() -> T) -> AppResult<T>
    where
        Self: Sized,
    {
        Ok(operation())
    }
}

/// 使用 OS 原生 keyring 的凭据存储。
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeCredentialStore;

impl SecretStore for NativeCredentialStore {
    fn set_secret(&self, target: &CredentialTarget, secret: &str) -> AppResult<()> {
        mailbox_keyring::set(&target.canonical_name(), secret)
            .map_err(|error| keyring_error(&error))
    }

    fn get_secret(&self, target: &CredentialTarget) -> AppResult<Option<String>> {
        mailbox_keyring::get(&target.canonical_name()).map_err(|error| keyring_error(&error))
    }

    fn delete_secret(&self, target: &CredentialTarget) -> AppResult<bool> {
        mailbox_keyring::delete(&target.canonical_name()).map_err(|error| keyring_error(&error))
    }

    fn with_exclusive<T>(&self, operation: impl FnOnce() -> T) -> AppResult<T> {
        mailbox_keyring::with_exclusive(operation).map_err(|error| keyring_error(&error))
    }
}

/// 是否可直接写入单条 Windows 凭据（按 UTF-16 码元计长）。
#[must_use]
pub fn secret_fits_windows_keyring(secret: &str) -> bool {
    secret.encode_utf16().count() <= mailbox_keyring::MAX_UTF16_UNITS
}

/// 将 secret 按 UTF-16 码元边界切成多段（每段 ≤ `max_units`）。
#[must_use]
pub fn chunk_secret(secret: &str, max_units: usize) -> Vec<String> {
    mailbox_keyring::split_secret(secret, max_units)
}

fn keyring_error(error: &mailbox_keyring::Error) -> AppError {
    if matches!(error, mailbox_keyring::Error::Unsupported) {
        return AppError::Internal {
            code: "KEYRING_STORE_UNSUPPORTED".to_owned(),
            message: "NativeCredentialStore is currently implemented for Windows only".to_owned(),
            retryable: false,
        };
    }
    let code = match error {
        mailbox_keyring::Error::InvalidChunks => "KEYRING_CHUNK_INVALID",
        mailbox_keyring::Error::MissingChunk { .. } => "KEYRING_CHUNK_MISSING",
        _ => "KEYRING_ERROR",
    };
    AppError::Auth {
        code: code.to_owned(),
        message: error.to_string(),
        retryable: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn credential_target_matches_existing_windows_script_target() {
        let account_id =
            Uuid::parse_str("11111111-2222-3333-4444-555555555555").expect("uuid parses");
        let target = CredentialTarget::new(account_id, CredentialKind::ImapPassword);

        assert_eq!(
            target.canonical_name(),
            "mailbox/11111111-2222-3333-4444-555555555555/imap_password"
        );
    }

    #[test]
    fn temp_email_jwt_has_stable_keyring_kind() {
        assert_eq!(
            CredentialKind::TempEmailJwt.as_target_part(),
            "temp_email_jwt"
        );
    }

    #[test]
    fn proxy_password_has_stable_keyring_kind() {
        assert_eq!(
            CredentialKind::ProxyPassword.as_target_part(),
            "proxy_password"
        );
    }

    #[test]
    fn deid_token_has_stable_keyring_kind() {
        assert_eq!(CredentialKind::DeidToken.as_target_part(), "deid_token");
        // app-level nil UUID target，与 settings 约定的 mailbox/<nil-uuid>/deid_token 一致。
        let target = CredentialTarget::new(uuid::Uuid::nil(), CredentialKind::DeidToken);
        assert_eq!(
            target.canonical_name(),
            "mailbox/00000000-0000-0000-0000-000000000000/deid_token"
        );
    }

    #[test]
    fn short_secret_fits_windows_keyring() {
        assert!(secret_fits_windows_keyring("short-password"));
        assert!(secret_fits_windows_keyring(&"a".repeat(1200)));
        assert!(!secret_fits_windows_keyring(&"a".repeat(1201)));
    }

    #[test]
    fn chunk_secret_splits_on_utf16_budget() {
        let secret = "a".repeat(2500);
        let chunks = chunk_secret(&secret, 1200);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 1200);
        assert_eq!(chunks[1].len(), 1200);
        assert_eq!(chunks[2].len(), 100);
        assert_eq!(chunks.concat(), secret);
    }

    #[test]
    fn microsoft_style_long_token_needs_chunking() {
        // 模拟超长 access token（>2560），与 AAD 实际 JWT/artifact 体量同量级
        let token = format!("eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.{}", "A".repeat(3000));
        assert!(!secret_fits_windows_keyring(&token));
        let chunks = chunk_secret(&token, mailbox_keyring::MAX_UTF16_UNITS);
        assert!(chunks.len() >= 2);
        assert_eq!(chunks.concat(), token);
        for chunk in &chunks {
            assert!(secret_fits_windows_keyring(chunk));
        }
    }

    #[test]
    fn b5b_keyring_errors_keep_recovery_codes_and_never_retry_automatically() {
        use mailbox_keyring::Error;
        let unsupported = keyring_error(&Error::Unsupported);
        assert!(
            matches!(unsupported, AppError::Internal { code, retryable: false, .. }
            if code == "KEYRING_STORE_UNSUPPORTED")
        );
        for (cause, expected) in [
            (Error::InvalidChunks, "KEYRING_CHUNK_INVALID"),
            (
                Error::MissingChunk { index: 2, count: 3 },
                "KEYRING_CHUNK_MISSING",
            ),
            (Error::System("fixture".to_owned()), "KEYRING_ERROR"),
        ] {
            let mapped = keyring_error(&cause);
            assert!(
                matches!(mapped, AppError::Auth { code, retryable: false, .. } if code == expected)
            );
        }
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn unsupported_platform_reads_empty_and_writes_fail_closed() {
        let target = CredentialTarget::new(Uuid::new_v4(), CredentialKind::ImapPassword);
        let store = NativeCredentialStore;
        assert_eq!(store.get_secret(&target).expect("read"), None);
        assert!(!store.delete_secret(&target).expect("delete"));
        let error = store
            .set_secret(&target, "secret")
            .expect_err("write must fail");
        assert!(error.to_string().contains("KEYRING_STORE_UNSUPPORTED"));
    }
}
