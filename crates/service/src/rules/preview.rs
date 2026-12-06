use super::*;

/// 规则预览步骤。
#[derive(Debug, Serialize)]
pub struct RulePreviewStep {
    /// 名称。
    pub name: String,
    /// `outcome`。
    pub outcome: mailbox_core::RuleOutcome,
    /// 字段。
    pub fields: Vec<String>,
    /// 是否停止之后匹配。
    pub stops_after_match: bool,
}

/// 规则预览明细。
#[derive(Debug, Serialize)]
pub struct RulePreviewDetails {
    /// 邮件邮件头可用。
    pub mail_headers_available: bool,
    /// 步骤。
    pub steps: Vec<RulePreviewStep>,
    /// `actions`。
    pub actions: Vec<RulesPreviewActionDto>,
}

/// 在某封邮件上预览（dry-run）规则命中后的动作序列，不实际执行。
///
/// 上下文取自本地信封，To/Cc/头在已缓存 RFC822 正文时从 blob 解析。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn rules_preview(
    request: RulesPreviewRequestDto,
) -> Result<Vec<RulesPreviewActionDto>, String> {
    let RulesPreviewRequestDto { message_id } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    preview_rules_with_store(&store, &paths, message_id)
}

pub(crate) fn preview_rules_with_store(
    store: &MailboxStore,
    paths: &AppPaths,
    message_id: Uuid,
) -> Result<Vec<RulesPreviewActionDto>, String> {
    Ok(preview_details_with_store(store, paths, message_id)?.actions)
}

/// 预览明细规则。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn rules_preview_details(
    request: RulesPreviewRequestDto,
) -> Result<RulePreviewDetails, String> {
    require_app_unlocked()?;
    let message_id = Uuid::parse_str(&request.message_id).map_err(|error| error.to_string())?;
    crate::platform::spawn_blocking(move || {
        require_app_unlocked()?;
        let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
        let store = open_mailbox_store_for_command(&paths)?;
        preview_details_with_store(&store, &paths, message_id)
    })
    .await
    .map_err(|_| "RULE_PREVIEW_WORKER_UNAVAILABLE".to_owned())?
}

fn preview_details_with_store(
    store: &MailboxStore,
    paths: &AppPaths,
    message_id: Uuid,
) -> Result<RulePreviewDetails, String> {
    let message = store
        .message_envelope(message_id)
        .map_err(|error| error.to_string())?;
    let rules = store
        .list_mail_rules(message.account_id)
        .map_err(|error| error.to_string())?;
    let blobs = BlobStore::open_app_blobs(paths).ok();
    let (ctx, mail_headers_available) = message_match_context(store, blobs.as_ref(), &message);
    let trace = mailbox_core::trace_rules(&rules, &ctx, mail_headers_available);
    let mut steps = Vec::with_capacity(trace.len());
    let mut actions = Vec::new();
    for (rule, outcome) in trace {
        steps.push(RulePreviewStep {
            name: rule.name.clone(),
            outcome,
            fields: rule
                .conditions
                .iter()
                .map(|condition| condition.field.as_storage())
                .collect(),
            stops_after_match: rule.stop_after_match
                || rule
                    .actions
                    .iter()
                    .any(|action| action.kind == mailbox_core::RuleActionKind::Stop),
        });
        if outcome == mailbox_core::RuleOutcome::Matched {
            actions.extend(
                rule.actions
                    .iter()
                    .filter(|action| action.kind != mailbox_core::RuleActionKind::Stop)
                    .map(|action| RulesPreviewActionDto {
                        kind: action.kind.as_str().to_owned(),
                        argument: action.argument.clone(),
                    }),
            );
        }
    }
    require_app_unlocked()?;
    Ok(RulePreviewDetails {
        mail_headers_available,
        steps,
        actions,
    })
}
