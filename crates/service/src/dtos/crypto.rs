// crypto 领域的 DTO 定义，从 dtos.rs 拆出。
// 通过 `use crate::*` 继承 main.rs 的顶层 use（与 dtos 父模块的 `use super::*` 等效路径）。
#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

/// 加密密钥新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct CryptoKeyUpsertRequestDto {
    /// 密钥标识。
    pub key_id: Option<String>,
    /// 账户标识。
    pub account_id: String,
    /// 发信身份标识。
    pub identity_id: Option<String>,
    /// 联系人标识。
    pub contact_id: Option<String>,
    /// 邮件地址。
    pub email: String,
    /// 类型。
    pub kind: String,
    /// 指纹。
    pub fingerprint: String,
    /// 显示名称。
    pub display_name: Option<String>,
    /// 时间下界（Unix 秒）。
    pub not_before_epoch_secs: Option<i64>,
    /// 时间上界（Unix 秒）。
    pub not_after_epoch_secs: Option<i64>,
    /// 是否可以签名。
    pub can_sign: Option<bool>,
    /// 是否可以加密。
    pub can_encrypt: Option<bool>,
    /// 是否包含私有密钥。
    pub has_private_key: Option<bool>,
    /// 信任等级。
    pub trust_level: Option<String>,
    /// 公开材料引用。
    pub public_material_ref: Option<String>,
    /// 私有材料引用。
    pub private_material_ref: Option<String>,
    /// 修订版本。
    pub rev: Option<i64>,
}

/// 加密密钥列表请求参数。
#[derive(Debug, Deserialize)]
pub struct CryptoKeyListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 加密密钥信任请求参数。
#[derive(Debug, Deserialize)]
pub struct CryptoKeyTrustRequestDto {
    /// 密钥标识。
    pub key_id: String,
    /// 信任等级。
    pub trust_level: String,
}

/// 邮件安全扫描请求参数。
#[derive(Debug, Deserialize)]
pub struct MailSecurityScanRequestDto {
    /// HTML。
    pub html: String,
}

/// 邮件安全扫描数据。
#[derive(Debug, Serialize)]
pub struct MailSecurityScanDto {
    /// 远端资源列表。
    pub remote_resources: Vec<RemoteResourceCandidateDto>,
    /// 追踪像素数量。
    pub tracking_pixel_count: usize,
    /// 可疑链接列表。
    pub suspicious_links: Vec<SuspiciousLinkFindingDto>,
    /// 是否检测到钓鱼风险。
    pub has_phishing_risk: bool,
}

/// 远端资源候选数据。
#[derive(Debug, Serialize)]
pub struct RemoteResourceCandidateDto {
    /// 类型。
    pub kind: String,
    /// URL。
    pub url: String,
    /// 是否被阻止。
    pub blocked: bool,
    /// 追踪像素。
    pub tracking_pixel: bool,
}

/// 可疑链接发现项数据。
#[derive(Debug, Serialize)]
pub struct SuspiciousLinkFindingDto {
    /// 展示文案。
    pub display_text: String,
    /// 链接目标。
    pub href: String,
    /// 目标主机。
    pub target_host: Option<String>,
    /// 原因列表。
    pub reasons: Vec<String>,
}

/// 加密密钥数据。
#[derive(Debug, Serialize)]
pub struct CryptoKeyDto {
    /// 密钥标识。
    pub key_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 发信身份标识。
    pub identity_id: Option<String>,
    /// 联系人标识。
    pub contact_id: Option<String>,
    /// 邮件地址。
    pub email: String,
    /// 类型。
    pub kind: String,
    /// 指纹。
    pub fingerprint: String,
    /// 显示名称。
    pub display_name: Option<String>,
    /// 时间下界（Unix 秒）。
    pub not_before_epoch_secs: Option<i64>,
    /// 时间上界（Unix 秒）。
    pub not_after_epoch_secs: Option<i64>,
    /// 是否可以签名。
    pub can_sign: bool,
    /// 是否可以加密。
    pub can_encrypt: bool,
    /// 是否包含私有密钥。
    pub has_private_key: bool,
    /// 信任等级。
    pub trust_level: String,
    /// 公开材料引用。
    pub public_material_ref: Option<String>,
    /// 私有材料引用。
    pub private_material_ref: Option<String>,
    /// 修订版本。
    pub rev: i64,
}

impl CryptoKeyUpsertRequestDto {
    pub(crate) fn into_record(self) -> Result<CryptoKeyRecord, String> {
        Ok(CryptoKeyRecord {
            id: self
                .key_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_else(Uuid::new_v4),
            account_id: Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?,
            identity_id: self
                .identity_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?,
            contact_id: self
                .contact_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?,
            email: self.email,
            kind: parse_crypto_key_kind(&self.kind)?,
            fingerprint: self.fingerprint,
            display_name: self.display_name,
            not_before_epoch_secs: self.not_before_epoch_secs,
            not_after_epoch_secs: self.not_after_epoch_secs,
            can_sign: self.can_sign.unwrap_or(false),
            can_encrypt: self.can_encrypt.unwrap_or(false),
            has_private_key: self.has_private_key.unwrap_or(false),
            trust_level: self
                .trust_level
                .as_deref()
                .map(parse_crypto_trust_level)
                .transpose()?
                .unwrap_or(CryptoTrustLevel::Unverified),
            public_material_ref: self.public_material_ref,
            private_material_ref: self.private_material_ref,
            rev: self.rev.unwrap_or(1),
        })
    }
}

impl CryptoKeyDto {
    pub(crate) fn from_record(record: CryptoKeyRecord) -> Self {
        Self {
            key_id: record.id.to_string(),
            account_id: record.account_id.to_string(),
            identity_id: record.identity_id.map(|id| id.to_string()),
            contact_id: record.contact_id.map(|id| id.to_string()),
            email: record.email,
            kind: record.kind.as_str().to_owned(),
            fingerprint: record.fingerprint,
            display_name: record.display_name,
            not_before_epoch_secs: record.not_before_epoch_secs,
            not_after_epoch_secs: record.not_after_epoch_secs,
            can_sign: record.can_sign,
            can_encrypt: record.can_encrypt,
            has_private_key: record.has_private_key,
            trust_level: record.trust_level.as_str().to_owned(),
            public_material_ref: record.public_material_ref,
            private_material_ref: record.private_material_ref,
            rev: record.rev,
        }
    }
}

impl MailSecurityScanDto {
    pub(crate) fn from_result(result: MailSecurityScanResult) -> Self {
        Self {
            remote_resources: result
                .remote_resources
                .into_iter()
                .map(RemoteResourceCandidateDto::from_candidate)
                .collect(),
            tracking_pixel_count: result.tracking_pixel_count,
            suspicious_links: result
                .suspicious_links
                .into_iter()
                .map(SuspiciousLinkFindingDto::from_finding)
                .collect(),
            has_phishing_risk: result.has_phishing_risk,
        }
    }
}

impl RemoteResourceCandidateDto {
    pub(crate) fn from_candidate(candidate: RemoteResourceCandidate) -> Self {
        Self {
            kind: crate::message::remote_resource_kind_as_str(candidate.kind).to_owned(),
            url: candidate.url,
            blocked: candidate.blocked,
            tracking_pixel: candidate.tracking_pixel,
        }
    }
}

impl SuspiciousLinkFindingDto {
    pub(crate) fn from_finding(finding: SuspiciousLinkFinding) -> Self {
        Self {
            display_text: finding.display_text,
            href: finding.href,
            target_host: finding.target_host,
            reasons: finding
                .reasons
                .into_iter()
                .map(|reason| suspicious_link_reason_as_str(reason).to_owned())
                .collect(),
        }
    }
}
