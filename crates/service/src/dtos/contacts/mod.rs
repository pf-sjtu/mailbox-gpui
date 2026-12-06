#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]

pub use requests::{
    ContactAddSenderRequestDto, ContactEnterpriseImportRequestDto, ContactGroupExpandRequestDto,
    ContactGroupIdRequestDto, ContactGroupListRequestDto, ContactGroupMembersRequestDto,
    ContactGroupUpsertRequestDto, ContactIdRequestDto, ContactListRequestDto,
    ContactUpsertRequestDto, ContactVcardExportRequestDto, ContactVcardImportRequestDto,
    RecipientAutocompleteRequestDto, RecipientCryptoCapabilityRequestDto,
};
pub use responses::{
    ContactDto, ContactEmailDto, ContactGroupDto, ContactGroupExpansionDto, ContactGroupMemberDto,
    ContactImportResultDto, ContactPhoneDto, ContactVcardExportDto,
    RecipientAutocompleteSuggestionDto,
};

#[allow(unused_imports)]
pub(crate) use super::*;

mod requests;
mod responses;
