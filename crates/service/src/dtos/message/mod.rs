#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]

pub use compose::{
    ComposeAddressDto, ComposeAddressOutputDto, ComposeAttachmentDto, ComposeBulkSingleDraftDto,
    ComposeBulkSinglePlanDto, ComposeBulkSinglePlanRequestDto, ComposeCancelScheduledDto,
    ComposeCancelScheduledRequestDto, ComposeEditDto, ComposeListScheduledRequestDto,
    ComposeSaveDraftDto, ComposeScheduleDto, ComposeScheduleRequestDto, ComposeScheduledSendDto,
    ComposeSendDto, ComposeSendRequestDto, MessageIdRequestDto,
};
pub use list::{
    MessageEnvelopeDto, MessageListFolderRequestDto, MessageListItemDto, MessageListPageDto,
    MessageListPageRequestDto, MessageListRequestDto, MessageListThreadRequestDto,
    SearchFiltersDto, SearchHighlightSpanDto, SearchQueryRequestDto, SearchQuickFilter,
    SearchResultDto,
};
pub use ops::{
    MessageBatchActionDto, MessageBatchFailureDto, MessageBatchRequestDto, MessageBatchResultDto,
    MessageCopyRequestDto, MessageMoveRequestDto, MessageOperationDto, MessageRecallCapabilityDto,
    MessageRecallRequestDto, MessageRecallResultDto, MessageUpdateFlagsRequestDto, RelaySendDto,
};

#[allow(unused_imports)]
pub(crate) use super::*;

mod compose;
pub(crate) use compose::*;
mod list;
mod ops;
