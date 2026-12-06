#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::{
    AppError, AppResult, MailServerPreset, ProtocolKind, ResolvedMailProviderConfig, SocketSecurity,
};
pub(crate) use hickory_resolver::{
    TokioResolver,
    net::NetError,
    proto::rr::{Name, RData},
};
pub(crate) use serde::Deserialize;
pub(crate) use std::time::Duration;

mod autoconfig;
#[allow(unused_imports)]
pub(crate) use autoconfig::*;
pub use autoconfig::{fetch_mozilla_autoconfig, mozilla_autoconfig_urls, parse_mozilla_autoconfig};
mod autodiscover;
#[allow(unused_imports)]
pub(crate) use autodiscover::*;
pub use autodiscover::{
    fetch_microsoft_autodiscover, microsoft_autodiscover_urls, parse_microsoft_autodiscover,
};
mod dns;
#[allow(unused_imports)]
pub(crate) use dns::*;
pub use dns::{fetch_mx_records, fetch_srv_records, resolve_from_srv_records};
mod http;
#[allow(unused_imports)]
pub(crate) use http::*;
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{MxRecord, SrvRecord, SrvService};
#[cfg(test)]
mod tests;
