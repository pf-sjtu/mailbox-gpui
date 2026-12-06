use super::*;

/// 撰写地址数据。
#[derive(Debug, Serialize, Deserialize)]
pub struct ComposeAddressDto {
    /// 显示名称。
    pub display_name: Option<String>,
    /// 地址。
    pub address: String,
}

/// 撰写编辑元数据（版本化）：记录引用块与用户正文的分离状态。
/// `text_body` 恒为最终发送正文；草稿快照按本字段恢复编辑状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeEditDto {
    /// 版本。
    pub version: u32,
    /// 是否包含引用文本。
    pub include_quoted_text: bool,
    /// 保留在回复正文后的引用内容。
    pub quoted_suffix: String,
    /// 发信身份标识。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<Uuid>,
}

/// 撰写发送请求参数。
#[derive(Debug, Deserialize)]
pub struct ComposeSendRequestDto {
    /// 同一编辑意图重试复用；新意图允许刻意重发相同内容。
    #[serde(default)]
    pub send_intent_id: Option<String>,
    /// 仅显式核对未送达后恢复同内容历史待核验记录；不可覆盖活动发送。
    #[serde(default)]
    pub confirm_previous_not_sent: bool,
    /// 只读检查持久发送状态，不得取得发送资格或调用发送 HTTP。
    #[serde(default)]
    pub check_intent_only: bool,
    /// 账户标识。
    pub account_id: String,
    /// 发信身份标识。
    pub identity_id: Option<String>,
    /// 缺省保持旧调用语义；编辑器草稿存原始正文，发送时才组装身份签名。
    #[serde(default)]
    pub apply_signature: Option<bool>,
    /// 收件人。
    pub to: Vec<ComposeAddressDto>,
    /// 抄送。
    #[serde(default)]
    pub cc: Vec<ComposeAddressDto>,
    /// 密送。
    #[serde(default)]
    pub bcc: Vec<ComposeAddressDto>,
    /// 主题。
    pub subject: String,
    /// 纯文本正文。
    pub text_body: String,
    /// HTML 正文。
    pub html_body: Option<String>,
    /// `attachments`。
    #[serde(default)]
    pub attachments: Vec<ComposeAttachmentDto>,
    /// 是否请求已读回执。
    #[serde(default)]
    pub request_read_receipt: bool,
    /// 已有本地草稿 ID；合法且属于本账户 Drafts 时原地更新，避免自动保存堆出多封。
    #[serde(default)]
    pub draft_message_id: Option<String>,
    /// 可选撰写编辑元数据；仅存草稿快照，发送路径仍以 `text_body` 为准。
    #[serde(default)]
    pub compose_edit: Option<ComposeEditDto>,
}

/// 撰写附件数据。
#[derive(Debug, Deserialize)]
pub struct ComposeAttachmentDto {
    /// 文件名。
    pub filename: String,
    /// MIME类型。
    pub mime_type: String,
    /// Base64 编码的内容。
    pub content_base64: Option<String>,
    /// 附件暂存标识。
    pub staged_id: Option<Uuid>,
}

/// 撰写发送数据。
#[derive(Debug, Serialize)]
pub struct ComposeSendDto {
    /// 邮件标识。
    pub message_id: String,
    /// 已保存已发送邮件标识。
    pub saved_sent_message_id: Option<String>,
    /// 回执标识。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt_id: Option<String>,
    /// 已发送副本错误信息。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_copy_error: Option<String>,
}

/// 撰写保存草稿数据。
#[derive(Debug, Serialize)]
pub struct ComposeSaveDraftDto {
    /// 草稿邮件标识。
    pub draft_message_id: String,
    /// 入队同步操作标识。
    pub queued_sync_operation_id: Option<String>,
}

/// 撰写计划请求参数。
#[derive(Debug, Deserialize)]
pub struct ComposeScheduleRequestDto {
    /// 草稿。
    #[serde(flatten)]
    pub draft: ComposeSendRequestDto,
    /// 计划发送时间（Unix 秒）。
    pub scheduled_at_epoch_secs: i64,
}

/// 撰写计划数据。
#[derive(Debug, Serialize)]
pub struct ComposeScheduleDto {
    /// 定时发送标识。
    pub scheduled_send_id: String,
    /// 草稿邮件标识。
    pub draft_message_id: String,
}

/// 撰写列表定时请求参数。
#[derive(Debug, Deserialize)]
pub struct ComposeListScheduledRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 定时发送记录（只读诊断/展示）：暴露持久化的调度状态与失败原因。
#[derive(Debug, Serialize)]
pub struct ComposeScheduledSendDto {
    /// 定时发送标识。
    pub scheduled_send_id: String,
    /// 草稿邮件标识。
    pub draft_message_id: String,
    /// 计划发送时间（Unix 秒）。
    pub scheduled_at_epoch_secs: i64,
    /// 状态。
    pub status: String,
    /// 最近错误信息。
    pub last_error: Option<String>,
    /// 远端邮件标识。
    pub remote_message_id: Option<String>,
}

/// 撰写取消定时请求参数。
#[derive(Debug, Deserialize)]
pub struct ComposeCancelScheduledRequestDto {
    /// 定时发送标识。
    pub scheduled_send_id: String,
}

/// 撰写取消定时数据。
#[derive(Debug, Serialize)]
pub struct ComposeCancelScheduledDto {
    /// 定时发送标识。
    pub scheduled_send_id: String,
    /// 状态。
    pub status: String,
}

/// 撰写逐个收件人的批量计划请求参数。
#[derive(Debug, Deserialize)]
pub struct ComposeBulkSinglePlanRequestDto {
    /// 草稿。
    #[serde(flatten)]
    pub draft: ComposeSendRequestDto,
}

/// 撰写逐个收件人的批量计划数据。
#[derive(Debug, Serialize)]
pub struct ComposeBulkSinglePlanDto {
    /// 草稿。
    pub drafts: Vec<ComposeBulkSingleDraftDto>,
}

/// 撰写逐个收件人的批量草稿数据。
#[derive(Debug, Serialize)]
pub struct ComposeBulkSingleDraftDto {
    /// 收件人。
    pub to: ComposeAddressOutputDto,
    /// 主题。
    pub subject: String,
    /// 纯文本正文。
    pub text_body: String,
    /// HTML 正文。
    pub html_body: Option<String>,
    /// 附件数量。
    pub attachment_count: usize,
    /// 是否请求已读回执。
    pub request_read_receipt: bool,
}

/// 撰写地址输出数据。
#[derive(Debug, Serialize)]
pub struct ComposeAddressOutputDto {
    /// 显示名称。
    pub display_name: Option<String>,
    /// 地址。
    pub address: String,
}

/// 邮件标识请求参数。
#[derive(Debug, Deserialize)]
pub struct MessageIdRequestDto {
    /// 邮件标识。
    pub message_id: String,
}

impl ComposeBulkSingleDraftDto {
    pub(crate) fn from_outbound(draft: OutboundMessage) -> Self {
        let to = draft
            .to
            .into_iter()
            .next()
            .expect("bulk single-recipient draft always has one recipient");
        Self {
            to: ComposeAddressOutputDto {
                display_name: to.display_name,
                address: to.address,
            },
            subject: draft.subject,
            text_body: draft.text_body,
            html_body: draft.html_body,
            attachment_count: draft.attachments.len(),
            request_read_receipt: draft.request_read_receipt,
        }
    }
}

impl ComposeAddressDto {
    pub(crate) fn into_email(self) -> EmailAddress {
        EmailAddress {
            display_name: self.display_name,
            address: self.address,
        }
    }

    pub(crate) fn from_email(email: EmailAddress) -> Self {
        Self {
            display_name: email.display_name,
            address: email.address,
        }
    }
}

impl ComposeSendRequestDto {
    pub(crate) fn into_outbound_message(
        self,
        account: &Account,
        identity: &Identity,
    ) -> Result<OutboundMessage, String> {
        let from = identity.reply_to.clone().unwrap_or_else(|| EmailAddress {
            display_name: Some(identity.display_name.clone()),
            address: account.email.clone(),
        });
        let attachments = self
            .attachments
            .into_iter()
            .map(ComposeAttachmentDto::into_outbound_attachment)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(OutboundMessage {
            from,
            to: self
                .to
                .into_iter()
                .map(ComposeAddressDto::into_email)
                .collect(),
            cc: self
                .cc
                .into_iter()
                .map(ComposeAddressDto::into_email)
                .collect(),
            bcc: self
                .bcc
                .into_iter()
                .map(ComposeAddressDto::into_email)
                .collect(),
            subject: self.subject,
            text_body: self.text_body,
            html_body: self.html_body,
            attachments,
            request_read_receipt: self.request_read_receipt,
            extra_headers: Vec::new(),
        })
    }
}

impl ComposeAttachmentDto {
    pub(crate) fn into_outbound_attachment(self) -> Result<OutboundAttachment, String> {
        let content = match (self.staged_id, self.content_base64) {
            (Some(id), None) => crate::message::compose_attachment::read_completed(id)
                .map_err(|error| error.to_string())?,
            (None, Some(encoded)) => BASE64_STANDARD.decode(encoded).map_err(|error| {
                format!("attachment {} is not valid base64: {error}", self.filename)
            })?,
            _ => {
                return Err(
                    "COMPOSE_ATTACHMENT_SOURCE_INVALID: 附件必须指定唯一数据来源".to_owned(),
                );
            }
        };
        Ok(OutboundAttachment {
            filename: self.filename,
            mime_type: self.mime_type,
            content,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DraftSaveReceipt {
    pub(crate) draft_message_id: Uuid,
    pub(crate) queued_sync_operation_id: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScheduleDraftSendReceipt {
    pub(crate) scheduled_send_id: Uuid,
    pub(crate) draft_message_id: Uuid,
}
