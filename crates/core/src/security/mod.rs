#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::net::IpAddr;

mod analyze;
#[allow(unused_imports)]
pub(crate) use analyze::*;
mod html;
#[allow(unused_imports)]
pub(crate) use html::*;
mod scan;
pub use scan::scan_mail_html_security;
#[allow(unused_imports)]
pub(crate) use scan::*;
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    MailSecurityScanResult, RemoteResourceCandidate, RemoteResourceKind, SuspiciousLinkFinding,
    SuspiciousLinkReason,
};
#[cfg(test)]
mod tests;
