// system 领域的 DTO 定义，从 dtos.rs 拆出。
// 通过 `use crate::*` 继承 main.rs 的顶层 use（与 dtos 父模块的 `use super::*` 等效路径）。
#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

/// 应用配置数据。
#[derive(Debug, Serialize)]
pub struct AppConfigDto {
    /// 是否AI启用。
    pub ai_enabled: bool,
    /// 模型模型。
    pub llm_model: Option<String>,
    /// 是否临时邮箱已配置。
    pub temp_mail_configured: bool,
    /// 是否数据库加密启用。
    pub database_encryption_enabled: bool,
}

/// 应用应用接口清单数据。
#[derive(Debug, Serialize)]
pub struct AppBridgeManifestDto {
    /// 命令列表。
    pub commands: Vec<&'static str>,
    /// 事件列表。
    pub events: Vec<&'static str>,
    /// 结构化错误的示例。
    pub error_shape: AppCommandErrorDto,
    /// 领域对象到服务 DTO 的映射说明。
    pub dto_boundary_note: String,
}

/// 应用命令错误信息数据。
#[derive(Debug, Serialize)]
pub struct AppCommandErrorDto {
    /// 代码。
    pub code: String,
    /// 分类。
    pub category: String,
    /// 邮件。
    pub message: String,
    /// 是否允许重试。
    pub retryable: bool,
}

/// 数据库加密状态。
#[derive(Debug, Serialize)]
pub struct DatabaseEncryptionStatusDto {
    /// 是否启用。
    pub enabled: bool,
    /// `是否SQLCipher可用`。
    pub sqlcipher_available: bool,
    /// 口令已配置。
    pub passphrase_configured: bool,
    /// 数据库格式。
    pub database_format: &'static str,
    /// 明文Blob。
    pub plaintext_blobs: usize,
    /// 加密后的Blob。
    pub encrypted_blobs: usize,
    /// 是否加密新Blob。
    pub encrypt_new_blobs: bool,
}

/// 数据库加密设置请求参数。
#[derive(Debug, Deserialize)]
pub struct DatabaseEncryptionSetRequestDto {
    /// 是否启用。
    pub enabled: bool,
    /// 口令。
    pub passphrase: Option<String>,
}

/// 应用锁状态。
#[derive(Debug, Serialize)]
pub struct AppLockStatusDto {
    /// 是否启用。
    pub enabled: bool,
    /// 是否已锁定。
    pub locked: bool,
    /// 口令已配置。
    pub passphrase_configured: bool,
    /// 自动锁超时（秒）。
    pub auto_lock_timeout_secs: Option<u64>,
    /// 失败尝试次数。
    pub failed_attempts: u32,
    /// 最大失败尝试次数。
    pub max_failed_attempts: u32,
}

/// 应用锁设置请求参数。
#[derive(Debug, Deserialize)]
pub struct AppLockSetRequestDto {
    /// 是否启用。
    pub enabled: bool,
    /// 设密时传新口令，关闭时传当前口令。已解锁且已有口令时可留空，仅更新策略。
    pub passphrase: Option<String>,
    /// 自动锁超时（秒）。
    pub auto_lock_timeout_secs: Option<u64>,
    /// 最大失败尝试次数。
    pub max_failed_attempts: Option<u32>,
}

/// 应用锁解锁请求参数。
#[derive(Debug, Deserialize)]
pub struct AppLockUnlockRequestDto {
    /// 口令。
    pub passphrase: String,
}

/// 模型配置状态。
#[derive(Debug, Serialize)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "IPC status DTO intentionally exposes independent UI flags"
)]
pub struct LlmConfigStatusDto {
    /// 是否启用。
    pub enabled: bool,
    /// 是否隐私提示已确认。
    pub privacy_notice_acknowledged: bool,
    /// `base`URL。
    pub base_url: Option<String>,
    /// 模型。
    pub model: Option<String>,
    /// 最大 token 数。
    pub max_tokens: u32,
    /// 模型采样温度。
    pub temperature: String,
    /// 超时（秒）。
    pub timeout_secs: u64,
    /// 生成摘要最大输入字符数。
    pub summarize_max_input_chars: usize,
    /// 是否包含模型服务的 API 密钥。
    pub has_api_key: bool,
    /// 是否需要模型服务的 API 密钥。
    pub requires_api_key: bool,
}

/// 模型配置设置请求参数。
#[derive(Debug, Deserialize)]
pub struct LlmConfigSetRequestDto {
    /// 是否启用。
    pub enabled: bool,
    /// `base`URL。
    pub base_url: Option<String>,
    /// 模型。
    pub model: Option<String>,
    /// 最大 token 数。
    pub max_tokens: u32,
    /// 模型采样温度。
    pub temperature: String,
    /// 超时（秒）。
    pub timeout_secs: u64,
    /// 生成摘要最大输入字符数。
    pub summarize_max_input_chars: usize,
    /// 模型服务的 API 密钥。
    pub api_key: Option<String>,
    /// 是否清除API密钥。
    pub clear_api_key: Option<bool>,
    /// 是否测试连接。
    pub test_connection: Option<bool>,
    /// 确认知悉隐私提示。
    pub acknowledge_privacy_notice: Option<bool>,
}

/// 模型配置测试数据。
#[derive(Debug, Serialize)]
pub struct LlmConfigTestDto {
    /// 是否成功。
    pub ok: bool,
    /// 端点。
    pub endpoint: String,
    /// 模型。
    pub model: String,
    /// 邮件。
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct AppLockRuntimeState {
    pub(crate) locked: bool,
    pub(crate) model_lock_epoch: u64,
    pub(crate) failed_attempts: u32,
    pub(crate) last_activity_epoch_secs: Option<i64>,
}

/// 会话摘要数据。
#[derive(Debug, Serialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct ThreadSummaryDto {
    /// 会话标识。
    pub thread_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 主题。
    pub subject: String,
    /// 邮件数量。
    pub message_count: u32,
    /// 最新邮件标识。
    pub latest_message_id: String,
    /// 最新文件夹标识。
    pub latest_folder_id: String,
    /// 最新片段。
    pub latest_snippet: String,
    /// 未读数量。
    pub unread_count: u32,
    /// 是否包含附件。
    pub has_attachment: bool,
    /// 是否已固定。
    pub pinned: bool,
    /// 会话组内最大 AI 有效重要度；无总结时为 None。
    pub importance: Option<u8>,
}

/// 打开外部URL请求参数。
#[derive(Debug, Deserialize)]
pub struct OpenExternalUrlRequestDto {
    /// URL。
    pub url: String,
}

impl AppCommandErrorDto {
    pub(crate) fn from_app_error(error: AppError) -> Self {
        match error {
            AppError::Network {
                code,
                message,
                retryable,
            } => Self {
                code,
                category: "network".to_owned(),
                message,
                retryable,
            },
            AppError::Auth {
                code,
                message,
                retryable,
            } => Self {
                code,
                category: "auth".to_owned(),
                message,
                retryable,
            },
            AppError::Validation { code, message } => Self {
                code,
                category: "validation".to_owned(),
                message,
                retryable: false,
            },
            AppError::Storage {
                code,
                message,
                retryable,
            } => Self {
                code,
                category: "storage".to_owned(),
                message,
                retryable,
            },
            AppError::NotFound { code, message } => Self {
                code,
                category: "not_found".to_owned(),
                message,
                retryable: false,
            },
            AppError::Internal {
                code,
                message,
                retryable,
            } => Self {
                code,
                category: "internal".to_owned(),
                message,
                retryable,
            },
        }
    }
}

impl ThreadSummaryDto {
    pub(crate) fn from_summary(summary: mailbox_core::ThreadSummary) -> Self {
        Self {
            thread_id: summary.thread_id.to_string(),
            account_id: summary.account_id.to_string(),
            subject: summary.subject,
            message_count: summary.message_count,
            latest_message_id: summary.latest_message_id.to_string(),
            latest_folder_id: summary.latest_folder_id.to_string(),
            latest_snippet: summary.latest_snippet,
            unread_count: summary.unread_count,
            has_attachment: summary.has_attachment,
            pinned: summary.pinned,
            importance: None,
        }
    }
}
