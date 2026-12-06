use super::*;
use super::{journal, journal_io as io};

#[cfg(test)]
#[path = "journal_command_tests.rs"]
mod tests;

/// 账户账户配置流程数据。
#[derive(serde::Serialize)]
pub struct AccountOnboardingDto {
    /// 账户标识。
    pub account_id: String,
    /// 意图标识。
    pub intent_id: String,
    /// 类型。
    pub kind: String,
    /// 阶段。
    pub phase: String,
    /// 是否可以恢复。
    pub can_resume: bool,
    /// 是否可以中止。
    pub can_abort: bool,
    /// 邮件。
    pub message: String,
}

/// 账户账户配置流程请求参数。
#[derive(serde::Deserialize)]
pub struct AccountOnboardingRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 意图标识。
    pub intent_id: String,
}

impl AccountOnboardingDto {
    fn from_intent(intent: &journal::Intent) -> Self {
        Self::from_fields(
            intent.account.id,
            intent.id,
            &intent.kind,
            &intent.phase,
            true,
        )
    }

    fn from_fields(account: Uuid, id: Uuid, kind: &str, phase: &str, pending: bool) -> Self {
        let oauth_staging = kind == "oauth" && phase == "staging";
        Self {
            account_id: account.to_string(),
            intent_id: id.to_string(),
            kind: kind.to_owned(),
            phase: phase.to_owned(),
            can_resume: pending && phase != "oauth_network" && !oauth_staging,
            can_abort: pending,
            message: match phase {
                "committed" => "账户接入已完成；凭据和账户配置已保存",
                "aborted" => "已中止接入并保全旧凭据；已有账户和邮件未删除",
                "aborted_recoverable" => "已中止接入；无法撤销远端授权或 token 轮换，已收到的 token 已保留，请重新验证或授权",
                "oauth_network" => "OAuth 网络结果未知，无法证明 token 未轮换；中止后需重新授权，已收到的 token 会保全",
                "staging" if oauth_staging => "OAuth 凭据暂存未完成，授权请求尚未发出；请中止后重试",
                "aborting" => "中止尚未完成；继续将完成中止，不会重新激活此接入",
                _ => "账户接入尚未完成；继续会复核账户与凭据是否变化，中止不会删除已有账户和邮件",
            }
            .into(),
        }
    }
}

/// 列出账户账户配置流程。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn account_onboarding_list() -> Result<Vec<AccountOnboardingDto>, String> {
    require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|_| "ACCOUNT_ONBOARDING_PATH_FAILED")?;
    let _guard = io::guard();
    let dir = io::directory(&paths);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut pending = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|_| "ACCOUNT_ONBOARDING_READ_FAILED")? {
        let path = entry.map_err(|_| "ACCOUNT_ONBOARDING_READ_FAILED")?.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(account) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| Uuid::parse_str(stem).ok())
        else {
            continue;
        };
        if let Some(intent) = io::load(&paths, account)? {
            pending.push(AccountOnboardingDto::from_intent(&intent));
        }
    }
    Ok(pending)
}

/// 账户账户配置流程恢复。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn account_onboarding_resume(
    request: AccountOnboardingRequestDto,
) -> Result<AccountOnboardingDto, String> {
    process(request, false).await
}

/// 账户账户配置流程中止。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn account_onboarding_abort(
    request: AccountOnboardingRequestDto,
) -> Result<AccountOnboardingDto, String> {
    process(request, true).await
}

async fn process(
    request: AccountOnboardingRequestDto,
    abort: bool,
) -> Result<AccountOnboardingDto, String> {
    require_app_unlocked()?;
    let account = Uuid::parse_str(&request.account_id).map_err(|_| "ACCOUNT_ID_INVALID")?;
    let id = Uuid::parse_str(&request.intent_id).map_err(|_| "ACCOUNT_INTENT_INVALID")?;
    let background = crate::runtime::acquire_account(account).await?;
    let foreground = crate::runtime::acquire_account_foreground(account).await?;
    crate::platform::spawn_blocking(move || {
        let (_background, _foreground) = (background, foreground);
        require_app_unlocked()?;
        let paths = AppPaths::default_paths().map_err(|_| "ACCOUNT_ONBOARDING_PATH_FAILED")?;
        let store = open_mailbox_store_for_command(&paths)?;
        let _guard = io::guard();
        let receipt = journal::handle(&store, &paths, &AppSecretStore, account, id, abort)?;
        Ok(AccountOnboardingDto::from_fields(
            receipt.account_id,
            receipt.id,
            &receipt.kind,
            &receipt.phase,
            false,
        ))
    })
    .await
    .map_err(|_| "ACCOUNT_ONBOARDING_WORKER_FAILED")?
}
