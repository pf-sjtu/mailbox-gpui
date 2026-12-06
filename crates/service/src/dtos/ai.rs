// ai 领域的 DTO 定义，从 dtos.rs 拆出。
// 通过 `use crate::*` 继承 main.rs 的顶层 use（与 dtos 父模块的 `use super::*` 等效路径）。
#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

#[derive(Debug, Clone)]
pub(crate) struct AiJobRecord {
    pub(crate) job_id: Uuid,
    pub(crate) status: AiJobStatus,
    pub(crate) feature: String,
    pub(crate) message_id: Option<Uuid>,
    pub(crate) thread_id: Option<Uuid>,
    pub(crate) result: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) truncated: bool,
    /// 运行中进度文案，如 `batch 2/4`。
    pub(crate) progress: Option<String>,
    /// 脱敏模式：`applied`（脱敏启用）/ `off`（未脱敏）/ `None`（未知，如配置读取失败）。
    /// 任务开始运行时写入（见 `set_ai_job_running`）。
    pub(crate) deid: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AiJobStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

/// AI生成摘要邮件请求参数。
#[derive(Debug, Deserialize)]
pub struct AiSummarizeMessageRequestDto {
    /// 邮件标识。
    pub message_id: String,
}

/// AI生成摘要会话请求参数。
#[derive(Debug, Deserialize)]
pub struct AiSummarizeThreadRequestDto {
    /// 会话标识。
    pub thread_id: String,
}

/// AI草稿回复请求参数。
#[derive(Debug, Deserialize)]
pub struct AiDraftReplyRequestDto {
    /// 邮件标识。
    pub message_id: Option<String>,
    /// 提示词。
    pub prompt: String,
    /// 语气。
    pub tone: Option<String>,
}

/// AI任务开始数据。
#[derive(Debug, Serialize)]
pub struct AiJobStartDto {
    /// 任务标识。
    pub job_id: String,
    /// 状态。
    pub status: String,
}

/// AI任务请求参数。
#[derive(Debug, Deserialize)]
pub struct AiJobRequestDto {
    /// 任务标识。
    pub job_id: String,
}

/// AI收件箱摘要开始请求参数。
#[derive(Debug, Deserialize)]
pub struct AiInboxSummaryStartRequestDto {
    /// 强制重新生成（忽略进行中去重）。
    #[serde(default)]
    pub force: bool,
    /// 未读窗口起点（本地日历「今天 00:00 − 7 天」的 epoch 秒）；缺省由后端按 UTC 近似。
    pub week_start_epoch: Option<i64>,
    /// 24h 窗口起点（通常 now−24h）；集合 B 为该时刻起 inbox 全部邮件。
    pub read_since_epoch: Option<i64>,
    /// 本地相对 UTC 的秒偏移（前端 `-getTimezoneOffset()*60`），用于格式化 `YYMMDD-HH:mm:ss`。
    pub utc_offset_secs: Option<i64>,
}

/// AI任务状态。
#[derive(Debug, Serialize)]
pub struct AiJobStatusDto {
    /// 任务标识。
    pub job_id: String,
    /// 状态。
    pub status: String,
    /// 功能。
    pub feature: String,
    /// 邮件标识。
    pub message_id: Option<String>,
    /// 会话标识。
    pub thread_id: Option<String>,
    /// 结果。
    pub result: Option<String>,
    /// 错误信息。
    pub error: Option<String>,
    /// 是否已截断。
    pub truncated: bool,
    /// 进度。
    pub progress: Option<String>,
    /// 脱敏模式徽标：`applied` / `off` / `null`（向后兼容，旧版本无此字段）。
    pub deid: Option<String>,
}

/// 磁盘缓存 + 现算新鲜度，供中栏首屏。
#[derive(Debug, Serialize)]
pub struct AiInboxSummaryCachedDto {
    /// 结果报告。
    pub report: serde_json::Value,
    /// 是否新鲜。
    pub is_fresh: bool,
    /// 是否生成中。
    pub is_generating: bool,
    /// 活动任务标识。
    pub active_job_id: Option<String>,
}

/// AI 自动分级流水线配置（与 `mailbox_core::AiTriageConfig` 同形，独立 DTO 便于 IPC 演进）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTriageConfigDto {
    /// 是否自动下载启用。
    pub auto_download_enabled: bool,
    /// 是否自动摘要启用。
    pub auto_summary_enabled: bool,
    /// 范围覆盖的天数。
    pub scope_days: u32,
    /// 正文处理的并发上限。
    pub body_concurrency: u32,
    /// 模型调用的并发上限。
    pub llm_concurrency: u32,
    /// 清理阈值。
    pub cleanup_threshold: u8,
    /// 保留加分。
    pub keep_bonus: u8,
    /// 是否显示重要度时卡片。
    pub show_importance_on_cards: bool,
    /// 是否显示已删除文件夹未读角标。
    pub show_trash_unread_badge: bool,
}

/// AI分诊状态。
#[derive(Debug, Clone, Serialize)]
pub struct AiTriageStatusDto {
    /// 是否运行中。
    pub running: bool,
    /// 待处理正文。
    pub pending_bodies: u32,
    /// 待处理摘要。
    pub pending_summaries: u32,
    /// 失败。
    pub failed: u32,
    /// 最近轮时间（Unix 秒）。
    pub last_round_epoch: Option<i64>,
}

/// Jev（System One）先验评分配置与状态（IPC 投影，不含 key 明文）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JevConfigSetRequestDto {
    /// 是否启用。
    pub enabled: bool,
    /// 协议。
    pub protocol: String,
    /// `base`URL。
    pub base_url: String,
    /// 模型。
    pub model: String,
    /// 模拟模型。
    #[serde(default)]
    pub emulation_model: Option<String>,
    /// 超时（秒）。
    pub timeout_secs: u64,
    /// 输入字符数上限。
    pub max_input_chars: usize,
    /// 每批最多处理的条目数。
    pub batch_size: u32,
    /// `concurrency`。
    pub concurrency: u32,
    /// 最大每轮。
    pub max_per_round: u32,
    /// 扫描间隔（秒）。
    pub sweep_interval_secs: u64,
    /// 模型服务的 API 密钥。
    #[serde(default)]
    pub api_key: Option<String>,
    /// 是否清除API密钥。
    #[serde(default)]
    pub clear_api_key: Option<bool>,
    /// 确认知悉隐私提示。
    #[serde(default)]
    pub acknowledge_privacy_notice: Option<bool>,
}

impl JevConfigSetRequestDto {
    /// 数值域收敛：批量/并发 1..=8、上限 1..=2000、字符上限 1k..=200k。
    pub(crate) fn clamp(&mut self) {
        self.batch_size = self.batch_size.clamp(1, 8);
        self.concurrency = self.concurrency.clamp(1, 8);
        self.max_per_round = self.max_per_round.clamp(1, 2_000);
        self.max_input_chars = self.max_input_chars.clamp(1_000, 200_000);
        self.timeout_secs = self.timeout_secs.clamp(1, 300);
        self.sweep_interval_secs = self.sweep_interval_secs.clamp(30, 3_600);
    }

    pub(crate) fn into_config(self) -> mailbox_core::JevConfig {
        mailbox_core::JevConfig {
            enabled: self.enabled,
            protocol: self.protocol,
            base_url: self.base_url,
            model: self.model,
            emulation_model: self.emulation_model,
            timeout_secs: self.timeout_secs,
            max_input_chars: self.max_input_chars,
            batch_size: self.batch_size,
            concurrency: self.concurrency,
            max_per_round: self.max_per_round,
            sweep_interval_secs: self.sweep_interval_secs,
        }
    }
}

/// Jev配置状态。
#[derive(Debug, Serialize)]
pub struct JevConfigStatusDto {
    /// 是否启用。
    pub enabled: bool,
    /// 协议。
    pub protocol: String,
    /// `base`URL。
    pub base_url: String,
    /// 模型。
    pub model: String,
    /// 模拟模型。
    pub emulation_model: Option<String>,
    /// 超时（秒）。
    pub timeout_secs: u64,
    /// 输入字符数上限。
    pub max_input_chars: usize,
    /// 每批最多处理的条目数。
    pub batch_size: u32,
    /// `concurrency`。
    pub concurrency: u32,
    /// 最大每轮。
    pub max_per_round: u32,
    /// 扫描间隔（秒）。
    pub sweep_interval_secs: u64,
    /// 是否包含模型服务的 API 密钥。
    pub has_api_key: bool,
    /// 是否隐私提示已确认。
    pub privacy_notice_acknowledged: bool,
    /// 内置默认网关（前端「恢复默认」用）。
    pub default_base_url: String,
    /// 默认模型。
    pub default_model: String,
    /// 内置备用网关（免费额度失效时一键切换）。
    pub alternate_base_url: String,
    /// 备用模型。
    pub alternate_model: String,
}

/// Jev 连通性测试结果。
#[derive(Debug, Serialize)]
pub struct JevTestDto {
    /// 是否成功。
    pub ok: bool,
    /// 「验证码邮件」样本的实测档位（预期接近 0）。
    pub sample_level: Option<u8>,
    /// 「对账单」样本的实测档位（预期明显更高，用于确认能区分档位）。
    pub statement_level: Option<u8>,
    /// 未校准的模拟通道会置 true。
    pub emulated: bool,
    /// 端点。
    pub endpoint: String,
    /// 错误信息。
    pub error: Option<String>,
}

/// Jev 流水线状态。
#[derive(Debug, Serialize)]
pub struct JevStatusDto {
    /// 是否启用。
    pub enabled: bool,
    /// 是否运行中。
    pub running: bool,
    /// 待处理。
    pub pending: u32,
    /// 已评分信封。
    pub graded_envelope: u32,
    /// 已评分正文。
    pub graded_body: u32,
    /// 最近轮时间（Unix 秒）。
    pub last_round_epoch: Option<i64>,
    /// 网关限流暂停的剩余秒数（0 = 未暂停）。
    pub rate_limited_seconds: i64,
    /// 最近一轮执行结果 `(写入, 跳过, 失败)`。
    pub last_written: u32,
    /// 最近已跳过。
    pub last_skipped: u32,
    /// 最近失败。
    pub last_failed: u32,
}

/// 单封邮件的 AI 总结与重要度（`message_ai_summaries` 的 IPC 投影）。
#[derive(Debug, Clone, Serialize)]
pub struct MessageAiSummaryDto {
    /// 邮件标识。
    pub message_id: String,
    /// 状态。
    pub status: String,
    /// 摘要。
    pub summary: String,
    /// 有效重要度（raw + 保留加分，clamp 0..=5）。
    pub importance: Option<u8>,
    /// LLM 原始评分。
    pub raw_importance: Option<u8>,
    /// 是否已经评分。
    pub reviewed: bool,
    /// 是否已截断。
    pub truncated: bool,
    /// 模型。
    pub model: Option<String>,
    /// 评分来源：`jev_envelope` / `jev_body` / `llm`（历史行 `None` 视为 `llm`）。
    pub grade_source: Option<String>,
    /// 更新时间（Unix 秒）。
    pub updated_at_epoch: i64,
    /// 错误信息。
    pub error: Option<String>,
    /// 该邮件是否在流水线范围（Inbox + 日期在 scope 内 + `ImapSmtp` 账户）。
    pub in_scope: bool,
}

/// AI清理候选项请求参数。
#[derive(Debug, Deserialize)]
pub struct AiCleanupCandidatesRequestDto {
    /// 阈值。
    pub threshold: Option<u8>,
    /// 上限。
    pub limit: Option<u32>,
}

/// AI清理候选数据。
#[derive(Debug, Serialize)]
pub struct AiCleanupCandidateDto {
    /// 邮件。
    pub message: MessageEnvelopeDto,
    /// 重要度。
    pub importance: u8,
    /// 摘要。
    pub summary: String,
}

/// AI邮件摘要请求参数。
#[derive(Debug, Deserialize)]
pub struct AiMessageSummaryRequestDto {
    /// 邮件标识。
    pub message_id: String,
}

impl AiTriageConfigDto {
    pub(crate) fn from_config(config: &mailbox_core::AiTriageConfig) -> Self {
        Self {
            auto_download_enabled: config.auto_download_enabled,
            auto_summary_enabled: config.auto_summary_enabled,
            scope_days: config.scope_days,
            body_concurrency: config.body_concurrency,
            llm_concurrency: config.llm_concurrency,
            cleanup_threshold: config.cleanup_threshold,
            keep_bonus: config.keep_bonus,
            show_importance_on_cards: config.show_importance_on_cards,
            show_trash_unread_badge: config.show_trash_unread_badge,
        }
    }

    /// 数值域收敛：`scope_days` 1..=3650、并发 1..=8、`cleanup_threshold`/`keep_bonus` 0..=5。
    pub(crate) fn clamped(mut self) -> Self {
        self.scope_days = self.scope_days.clamp(1, 3650);
        self.body_concurrency = self.body_concurrency.clamp(1, 8);
        self.llm_concurrency = self.llm_concurrency.clamp(1, 8);
        self.cleanup_threshold = self.cleanup_threshold.min(5);
        self.keep_bonus = self.keep_bonus.min(5);
        self
    }

    pub(crate) fn into_config(self) -> mailbox_core::AiTriageConfig {
        mailbox_core::AiTriageConfig {
            auto_download_enabled: self.auto_download_enabled,
            auto_summary_enabled: self.auto_summary_enabled,
            scope_days: self.scope_days,
            body_concurrency: self.body_concurrency,
            llm_concurrency: self.llm_concurrency,
            cleanup_threshold: self.cleanup_threshold,
            keep_bonus: self.keep_bonus,
            show_importance_on_cards: self.show_importance_on_cards,
            show_trash_unread_badge: self.show_trash_unread_badge,
        }
    }
}

impl AiJobStatus {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

impl AiJobStatusDto {
    pub(crate) fn from_record(record: &AiJobRecord) -> Self {
        Self {
            job_id: record.job_id.to_string(),
            status: record.status.as_str().to_owned(),
            feature: record.feature.clone(),
            message_id: record.message_id.map(|id| id.to_string()),
            thread_id: record.thread_id.map(|id| id.to_string()),
            result: record.result.clone(),
            error: record.error.clone(),
            truncated: record.truncated,
            progress: record.progress.clone(),
            deid: record.deid.clone(),
        }
    }
}

// ── 本地脱敏网关（ai-deid-gateway）IPC DTO ──────────────────────────

/// `deid_config_get` / `deid_config_set` 返回的脱敏配置状态。
/// `reachable`/`npu_active` 等探测字段仅在 `enabled=true` 时填充（未启用不连服务）。
#[derive(Debug, Serialize)]
pub struct DeidConfigStatusDto {
    /// 是否启用。
    pub enabled: bool,
    /// `base`URL。
    pub base_url: String,
    /// 超时（秒）。
    pub timeout_secs: u64,
    /// `categories`。
    pub categories: Vec<String>,
    /// 最小评分。
    pub min_score: String,
    /// 是否允许降级。
    pub allow_degraded: bool,
    /// keyring 中是否已存脱敏 token（不回显内容）。
    pub has_token: bool,
    /// 是否可达。
    pub reachable: Option<bool>,
    /// 是否NPU活动。
    pub npu_active: Option<bool>,
    /// 是否以降级模式执行。
    pub degraded: Option<bool>,
    /// 模型版本。
    pub model_version: Option<String>,
    /// 策略版本。
    pub policy_version: Option<String>,
    /// 协议版本。
    pub protocol_version: Option<String>,
    /// 探测失败的 `"CODE: message"`（如 `DEID_UNAVAILABLE`）。
    pub error: Option<String>,
}

/// `deid_config_set` / `deid_config_test` 请求；`None` 字段保持现状。
/// `token` 写 keyring（app-level `deid_token` target），`clear_token=true` 时清除。
#[derive(Debug, Deserialize)]
pub struct DeidConfigSetRequestDto {
    /// 是否启用。
    pub enabled: bool,
    /// `base`URL。
    pub base_url: Option<String>,
    /// 超时（秒）。
    pub timeout_secs: Option<u64>,
    /// `categories`。
    pub categories: Option<Vec<String>>,
    /// 最小评分。
    pub min_score: Option<String>,
    /// 是否允许降级。
    pub allow_degraded: Option<bool>,
    /// 令牌。
    pub token: Option<String>,
    /// 是否清除令牌。
    pub clear_token: Option<bool>,
}

/// `deid_config_test` 结果（health + 合成样本 detect）。
#[derive(Debug, Serialize)]
pub struct DeidConfigTestDto {
    /// 是否成功。
    pub ok: bool,
    /// 是否可达。
    pub reachable: bool,
    /// 等待预算耗尽仍不就绪：服务仍在预热/自愈，前端应提示稍后重试而非报失败。
    pub warming_up: bool,
    /// 是否NPU活动。
    pub npu_active: Option<bool>,
    /// 是否以降级模式执行。
    pub degraded: Option<bool>,
    /// 模型版本。
    pub model_version: Option<String>,
    /// 策略版本。
    pub policy_version: Option<String>,
    /// 协议版本。
    pub protocol_version: Option<String>,
    /// 合成样本识别出的实体数。
    pub detected_entities: u32,
    /// 邮件。
    pub message: String,
}

/// `deid_token_set` 请求。
#[derive(Debug, Deserialize)]
pub struct DeidTokenSetRequestDto {
    /// 令牌。
    pub token: String,
}

/// `deid_token_set` / `deid_token_clear` 返回。
#[derive(Debug, Serialize)]
pub struct DeidTokenStatusDto {
    /// 是否包含令牌。
    pub has_token: bool,
}
