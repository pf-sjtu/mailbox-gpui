//! 进程内服务的请求、响应和事件载荷。

// DTO（数据传输对象）汇总模块。
// 各领域 DTO 按子文件组织，本文件作为 mod 根重导出全部 DTO。
#![allow(clippy::wildcard_imports)]

pub use account::{
    AccountConfigRequestDto, AccountDto, AccountPrepareAddDto, AccountPrepareAddRequestDto,
    AccountProxyClearRequestDto, AccountProxyDto, AccountProxyGetRequestDto,
    AccountProxySetRequestDto, AccountRemoveDto, AccountRemoveRequestDto, AccountReorderRequestDto,
    AccountResolvedConfigDto, AccountSetStatusRequestDto, AccountUpdateProfileRequestDto,
    AccountValidatePreparedDto, AccountValidatePreparedRequestDto, IdentityDeleteRequestDto,
    IdentityDto, IdentityListRequestDto, IdentityUpsertRequestDto, MailServerDto, OAuthBeginDto,
    OAuthBeginRequestDto, OAuthExchangeCodeRequestDto, OAuthRefreshRequestDto, OAuthTokenWriteDto,
    SignatureDto, SignatureListRequestDto, SignatureUpsertRequestDto, TemplateDto,
    TemplateListRequestDto, TemplateRenderDto, TemplateRenderRequestDto, TemplateUpsertRequestDto,
};
pub use ai::{
    AiCleanupCandidateDto, AiCleanupCandidatesRequestDto, AiDraftReplyRequestDto,
    AiInboxSummaryCachedDto, AiInboxSummaryStartRequestDto, AiJobRequestDto, AiJobStartDto,
    AiJobStatusDto, AiMessageSummaryRequestDto, AiSummarizeMessageRequestDto,
    AiSummarizeThreadRequestDto, AiTriageConfigDto, AiTriageStatusDto, DeidConfigSetRequestDto,
    DeidConfigStatusDto, DeidConfigTestDto, DeidTokenSetRequestDto, DeidTokenStatusDto,
    JevConfigSetRequestDto, JevConfigStatusDto, JevStatusDto, JevTestDto, MessageAiSummaryDto,
};
pub use calendar::{
    CalendarEventDto, CalendarEventIdRequestDto, CalendarEventListRequestDto,
    CalendarEventUpsertRequestDto, CalendarInviteHandleRequestDto, CalendarInviteResultDto,
    CalendarReminderDto, CalendarReminderDueRequestDto, CalendarReminderIdRequestDto,
    CalendarSyncConflictDto, CalendarSyncConflictListRequestDto,
    CalendarSyncConflictRecordRequestDto, CalendarSyncConflictResolveRequestDto,
    CalendarSyncOperationDoneRequestDto, CalendarSyncOperationDto,
    CalendarSyncOperationEnqueueRequestDto, CalendarSyncOperationListRequestDto,
    CalendarSyncStateDto, CalendarSyncStateGetRequestDto, CalendarSyncStateUpsertRequestDto,
};
pub use contacts::{
    ContactAddSenderRequestDto, ContactDto, ContactEmailDto, ContactEnterpriseImportRequestDto,
    ContactGroupDto, ContactGroupExpandRequestDto, ContactGroupExpansionDto,
    ContactGroupIdRequestDto, ContactGroupListRequestDto, ContactGroupMemberDto,
    ContactGroupMembersRequestDto, ContactGroupUpsertRequestDto, ContactIdRequestDto,
    ContactImportResultDto, ContactListRequestDto, ContactPhoneDto, ContactUpsertRequestDto,
    ContactVcardExportDto, ContactVcardExportRequestDto, ContactVcardImportRequestDto,
    RecipientAutocompleteRequestDto, RecipientAutocompleteSuggestionDto,
    RecipientCryptoCapabilityRequestDto,
};
pub use crypto::{
    CryptoKeyDto, CryptoKeyListRequestDto, CryptoKeyTrustRequestDto, CryptoKeyUpsertRequestDto,
    MailSecurityScanDto, MailSecurityScanRequestDto, RemoteResourceCandidateDto,
    SuspiciousLinkFindingDto,
};
pub use folder::{
    FolderCreateRequestDto, FolderDeleteRequestDto, FolderDto, FolderListRequestDto,
    FolderMoveRequestDto, FolderOperationDto, FolderRenameRequestDto, FolderSetColorRequestDto,
    FolderSetSpecialUseRequestDto, FolderSetSubscriptionRequestDto, FolderUnreadDto,
    FolderUpsertRequestDto, JunkCleanupRequestDto, MarkNotJunkRequestDto,
    SavedSearchDeleteRequestDto, SavedSearchDto, SavedSearchUpsertRequestDto,
    SenderFilterDeleteRequestDto, SenderFilterDto, SenderFilterListRequestDto,
    SenderFilterUpsertRequestDto, SpamClassifyDto, SpamClassifyRequestDto, SpamSignalsDto,
    SpamSignalsRequestDto, SpamTrainRequestDto,
};
pub use message::{
    ComposeAddressDto, ComposeAddressOutputDto, ComposeAttachmentDto, ComposeBulkSingleDraftDto,
    ComposeBulkSinglePlanDto, ComposeBulkSinglePlanRequestDto, ComposeCancelScheduledDto,
    ComposeCancelScheduledRequestDto, ComposeEditDto, ComposeListScheduledRequestDto,
    ComposeSaveDraftDto, ComposeScheduleDto, ComposeScheduleRequestDto, ComposeScheduledSendDto,
    ComposeSendDto, ComposeSendRequestDto, MessageBatchActionDto, MessageBatchFailureDto,
    MessageBatchRequestDto, MessageBatchResultDto, MessageCopyRequestDto, MessageEnvelopeDto,
    MessageIdRequestDto, MessageListFolderRequestDto, MessageListItemDto, MessageListPageDto,
    MessageListPageRequestDto, MessageListRequestDto, MessageListThreadRequestDto,
    MessageMoveRequestDto, MessageOperationDto, MessageRecallCapabilityDto,
    MessageRecallRequestDto, MessageRecallResultDto, MessageUpdateFlagsRequestDto, RelaySendDto,
    SearchFiltersDto, SearchHighlightSpanDto, SearchQueryRequestDto, SearchQuickFilter,
    SearchResultDto,
};
pub use notifications::{
    DoNotDisturbActiveDto, DoNotDisturbActiveRequestDto, DoNotDisturbScheduleDto,
    MailNotificationDeliveredRequestDto, NewMailNotificationCandidateRequestDto,
    NewMailNotificationDecisionDto, NewMailNotificationDecisionRequestDto, NewMailNotificationDto,
    NewMailToastSummaryDto, NewMailToastSummaryRequestDto, NotificationPreferenceClearRequestDto,
    NotificationPreferenceDto, NotificationPreferenceEffectiveRequestDto,
    NotificationPreferenceListRequestDto, NotificationPreferenceUpsertRequestDto,
};
pub use rules::{
    ForwardTargetDeleteRequestDto, ForwardTargetDto, ForwardTargetListRequestDto,
    ForwardTargetUpsertRequestDto, MailRuleActionDto, MailRuleActionOutDto, MailRuleConditionDto,
    MailRuleConditionOutDto, MailRuleDeleteRequestDto, MailRuleDto, MailRuleListRequestDto,
    MailRuleUpsertRequestDto, RuleForwardSendRequestDto, RulesPreviewActionDto,
    RulesPreviewRequestDto, SieveCompileDto, SieveCompileRequestDto, SieveDeployDto,
    SieveDeployRequestDto, SieveDeploySnapshotDto, SieveDiffDto, SieveRestoreRequestDto,
    VacationCheckRequestDto, VacationReplySendRequestDto,
};
pub use system::{
    AppBridgeManifestDto, AppCommandErrorDto, AppConfigDto, AppLockSetRequestDto, AppLockStatusDto,
    AppLockUnlockRequestDto, DatabaseEncryptionSetRequestDto, DatabaseEncryptionStatusDto,
    LlmConfigSetRequestDto, LlmConfigStatusDto, LlmConfigTestDto, OpenExternalUrlRequestDto,
    ThreadSummaryDto,
};
pub use task::{
    TaskCompleteRequestDto, TaskDto, TaskFromMessageRequestDto, TaskIdRequestDto,
    TaskListRequestDto, TaskUpsertRequestDto,
};
pub use tempmail::{
    TempMailAddressDto, TempMailAddressSearchRequestDto, TempMailAddressSearchResultDto,
    TempMailAdoptAddressRequestDto, TempMailAiExtractDto, TempMailConfigSetRequestDto,
    TempMailConfigStatusDto, TempMailCreateRequestDto, TempMailDeleteRequestDto,
    TempMailFetchRequestDto, TempMailMessageDetailDto, TempMailMessageDetailRequestDto,
    TempMailMessageDto, TempMailPinAddressRequestDto, TempMailPinAddressResultDto,
    TempMailPinRequestDto, TempMailPinResultDto, TempMailSendRequestDto, TempMailSendResultDto,
    TempMailSendboxRequestDto, TempMailSentDto, TempMailSettingsDto, TempMailSettingsRequestDto,
};

mod account;
mod ai;
mod calendar;
mod contacts;
mod crypto;
mod folder;
mod message;
mod notifications;
mod rules;
mod system;
mod task;
mod tempmail;

// 重导出所有子模块的 DTO，保持 `dtos::*` 在 crate root 可达。
#[allow(unused_imports, clippy::wildcard_imports)]
pub(crate) use {
    account::*, ai::*, calendar::*, contacts::*, crypto::*, folder::*, message::*,
    notifications::*, rules::*, system::*, task::*, tempmail::*,
};
