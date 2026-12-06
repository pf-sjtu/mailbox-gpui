use super::journal::Intent;
use super::*;

/// 终态幂等凭证不保存账户身份、连接配置或凭据。
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CompletedReceipt {
    pub(super) version: u8,
    pub(super) account_id: Uuid,
    pub(super) id: Uuid,
    pub(super) kind: String,
    pub(super) phase: String,
}

impl CompletedReceipt {
    pub(super) fn from_intent(intent: &Intent) -> Self {
        Self {
            version: intent.version,
            account_id: intent.account.id,
            id: intent.id,
            kind: intent.kind.clone(),
            phase: intent.phase.clone(),
        }
    }

    pub(super) fn valid(&self, account: Uuid, id: Uuid) -> bool {
        self.version == 1
            && self.account_id == account
            && self.id == id
            && self.id != account
            && matches!(self.kind.as_str(), "password" | "oauth")
            && matches!(
                self.phase.as_str(),
                "committed" | "aborted" | "aborted_recoverable"
            )
    }
}

// 仅投影旧 receipt 的终态字段；其余账户/服务器内容不进入可执行 Intent。
#[derive(serde::Deserialize)]
pub(super) struct LegacyReceipt {
    version: u8,
    id: Uuid,
    account: LegacyAccount,
    kind: String,
    phase: String,
}

#[derive(serde::Deserialize)]
struct LegacyAccount {
    id: Uuid,
}

impl From<LegacyReceipt> for CompletedReceipt {
    fn from(receipt: LegacyReceipt) -> Self {
        Self {
            version: receipt.version,
            account_id: receipt.account.id,
            id: receipt.id,
            kind: receipt.kind,
            phase: receipt.phase,
        }
    }
}

pub(super) enum ResolvedRecord {
    Pending(Box<Intent>),
    Completed(CompletedReceipt),
}
