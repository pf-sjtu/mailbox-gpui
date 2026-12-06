#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]

pub use requests::{
    AccountConfigRequestDto, AccountPrepareAddRequestDto, AccountProxyClearRequestDto,
    AccountProxyGetRequestDto, AccountProxySetRequestDto, AccountRemoveRequestDto,
    AccountReorderRequestDto, AccountSetStatusRequestDto, AccountUpdateProfileRequestDto,
    AccountValidatePreparedRequestDto, IdentityDeleteRequestDto, IdentityListRequestDto,
    IdentityUpsertRequestDto, OAuthBeginRequestDto, OAuthExchangeCodeRequestDto,
    OAuthRefreshRequestDto, SignatureListRequestDto, SignatureUpsertRequestDto,
    TemplateListRequestDto, TemplateRenderRequestDto, TemplateUpsertRequestDto,
};
pub use responses::{
    AccountDto, AccountPrepareAddDto, AccountProxyDto, AccountRemoveDto, AccountResolvedConfigDto,
    AccountValidatePreparedDto, IdentityDto, MailServerDto, OAuthBeginDto, OAuthTokenWriteDto,
    SignatureDto, TemplateDto, TemplateRenderDto,
};

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::*;

mod requests;
mod responses;
