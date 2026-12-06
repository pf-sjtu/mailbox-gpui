#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::too_many_arguments)]

pub use apply::{
    RulesApplyInboxRecentDto, RulesApplyInboxRecentRequestDto, rules_apply_inbox_recent,
};
pub use forward::{
    forward_target_delete, forward_target_list, forward_target_upsert, rule_forward_send,
    vacation_check, vacation_reply_send,
};
pub use preview::{RulePreviewDetails, RulePreviewStep, rules_preview, rules_preview_details};
pub use sieve::{
    mail_rule_delete, mail_rule_list, mail_rule_upsert, sieve_compile, sieve_deploy, sieve_diff,
    sieve_list_scripts, sieve_restore,
};

#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use super::*;
#[allow(unused_imports)]
pub(crate) use {relay::*, rule_impl::*};

// rules 子模块（helper 按子领域拆分，命令留在本文件）
mod relay;
mod rule_impl;

mod apply;
pub use apply::rule_apply_inbox_recent;
#[allow(unused_imports)]
pub(crate) use apply::*;
mod pre_notify;
#[allow(unused_imports)]
pub(crate) use pre_notify::*;
mod forward;
#[allow(unused_imports)]
pub(crate) use forward::*;
mod preview;
#[allow(unused_imports)]
pub(crate) use preview::*;
mod sieve;
#[allow(unused_imports)]
pub(crate) use sieve::*;
