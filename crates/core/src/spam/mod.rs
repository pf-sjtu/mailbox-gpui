#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::AccountId;
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::collections::HashMap;

mod eval;
#[allow(unused_imports)]
pub(crate) use eval::*;
pub use eval::{
    email_domain, evaluate_sender, normalize_email, parse_spam_signals, tokenize_for_bayes,
};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    BayesLabel, BayesTokenCounts, SenderFilter, SenderFilterKind, SenderFilterScope,
    SenderListDecision, SpamSignals,
};
#[cfg(test)]
mod tests;
