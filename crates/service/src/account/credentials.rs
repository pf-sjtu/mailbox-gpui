use super::*;

pub(crate) const ACCOUNT_CREDENTIAL_KINDS: [CredentialKind; 11] = [
    CredentialKind::ImapPassword,
    CredentialKind::SmtpPassword,
    CredentialKind::OAuthRefresh,
    CredentialKind::OAuthRefreshBlock,
    CredentialKind::OAuthAccess,
    CredentialKind::DbPassphrase,
    CredentialKind::AppLock,
    CredentialKind::LlmApiKey,
    CredentialKind::TempEmailJwt,
    CredentialKind::ProxyPassword,
    CredentialKind::JevApiKey,
];
