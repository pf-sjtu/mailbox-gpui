#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::too_many_arguments)]

pub use commands::{
    account_list, account_remove, account_reorder, account_set_status, account_update_profile,
};
pub use identity_cmds::{
    identity_delete, identity_list, identity_upsert, signature_list, signature_upsert,
    template_list, template_render, template_upsert,
};
pub use journal_commands::{
    AccountOnboardingDto, AccountOnboardingRequestDto, account_onboarding_abort,
    account_onboarding_list, account_onboarding_resume,
};
pub use oauth_cmds::{oauth_begin_auth, oauth_exchange_code, oauth_refresh_access};
pub use prepare::{account_prepare_add, account_resolve_config, account_validate_prepared};
pub use proxy::{account_proxy_clear, account_proxy_get, account_proxy_set};

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use mailbox_backends::{EwsAuth, EwsClient, EwsConnectionConfig};
#[allow(unused_imports)]
pub(crate) use {credential::*, identity::*, oauth::*, parse::*};

// account 子模块（helper 按子领域拆分，命令留在本文件）
mod credential;
mod identity;
mod oauth;
mod parse;

mod commands;
#[allow(unused_imports)]
pub(crate) use commands::*;
mod credentials;
#[allow(unused_imports)]
pub(crate) use credentials::*;
mod identity_cmds;
#[allow(unused_imports)]
pub(crate) use identity_cmds::*;
mod oauth_cmds;
#[allow(unused_imports)]
pub(crate) use oauth_cmds::*;
mod prepare;
#[allow(unused_imports)]
pub(crate) use prepare::*;
mod proxy;
#[allow(unused_imports)]
pub(crate) use proxy::*;
mod remove;
#[allow(unused_imports)]
pub(crate) use remove::*;
mod journal;
mod journal_commands;
mod journal_io;
mod journal_receipt;
mod journal_secrets;
pub(crate) use journal::{
    begin_oauth_onboarding, begin_oauth_refresh, finish_oauth_onboarding,
    oauth_refresh_was_not_sent, settle_oauth_failure,
};
#[cfg(test)]
mod journal_tests;
#[cfg(test)]
mod tests;
