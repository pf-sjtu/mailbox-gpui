#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::AccountId;
pub(crate) use serde::{Deserialize, Serialize};

mod eval;
#[allow(unused_imports)]
pub(crate) use eval::*;
pub use eval::{
    RuleOutcome, apply_rules, apply_rules_with_headers, condition_matches, evaluate_forward,
    evaluate_vacation, is_system_mail, rule_matches, trace_rules,
};
mod headers;
#[allow(unused_imports)]
pub(crate) use headers::*;
pub use headers::{addresses_from_rfc822_header, parse_rfc822_headers};
mod sieve;
#[allow(unused_imports)]
pub(crate) use sieve::*;
pub use sieve::{compile_rule_to_sieve, compile_rules_to_sieve};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    ConditionField, ConditionOp, DEFAULT_MAX_FORWARD_HOPS, FORWARD_MARKER_HEADER, ForwardDecision,
    ForwardStatus, ForwardTarget, MailRule, MessageMatchContext, RuleAction, RuleActionKind,
    RuleCondition, RuleMatchKind, VacationDecision,
};
#[cfg(test)]
mod tests;
