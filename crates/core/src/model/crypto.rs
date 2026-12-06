use super::*;

/// 邮件加密密钥类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CryptoKeyKind {
    /// S/MIME 证书。
    SmimeCertificate,
    /// `OpenPGP` 公钥。
    PgpPublicKey,
    /// `OpenPGP` 私钥。
    PgpPrivateKey,
}

impl CryptoKeyKind {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SmimeCertificate => "smime_certificate",
            Self::PgpPublicKey => "pgp_public_key",
            Self::PgpPrivateKey => "pgp_private_key",
        }
    }

    /// 从稳定字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "smime_certificate" => Some(Self::SmimeCertificate),
            "pgp_public_key" => Some(Self::PgpPublicKey),
            "pgp_private_key" => Some(Self::PgpPrivateKey),
            _ => None,
        }
    }
}

/// 邮件加密密钥信任级别。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CryptoTrustLevel {
    /// 未验证。
    Unverified,
    /// 用户或企业策略信任。
    Trusted,
    /// 明确不信任。
    Distrusted,
}

impl CryptoTrustLevel {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unverified => "unverified",
            Self::Trusted => "trusted",
            Self::Distrusted => "distrusted",
        }
    }

    /// 从稳定字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "unverified" => Some(Self::Unverified),
            "trusted" => Some(Self::Trusted),
            "distrusted" => Some(Self::Distrusted),
            _ => None,
        }
    }
}

/// S/MIME/OpenPGP 密钥或证书的本地元数据。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CryptoKeyRecord {
    /// 密钥记录 ID。
    pub id: CryptoKeyId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 可选发信身份。
    pub identity_id: Option<IdentityId>,
    /// 可选联系人。
    pub contact_id: Option<ContactId>,
    /// 绑定邮箱地址。
    pub email: String,
    /// 密钥类型。
    pub kind: CryptoKeyKind,
    /// 指纹或证书摘要。
    pub fingerprint: String,
    /// 展示名称。
    pub display_name: Option<String>,
    /// 生效时间。
    pub not_before_epoch_secs: Option<i64>,
    /// 失效时间。
    pub not_after_epoch_secs: Option<i64>,
    /// 是否可签名。
    pub can_sign: bool,
    /// 是否可加密。
    pub can_encrypt: bool,
    /// 是否包含私钥材料。
    pub has_private_key: bool,
    /// 信任级别。
    pub trust_level: CryptoTrustLevel,
    /// 公钥/证书材料 blob 引用。
    pub public_material_ref: Option<String>,
    /// 私钥材料 blob 引用；私钥保护口令不得写入该字段。
    pub private_material_ref: Option<String>,
    /// 本地修订号。
    pub rev: i64,
}
