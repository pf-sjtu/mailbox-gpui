#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use mailbox_core::{AppError, AppResult, ProxyKind};
pub(crate) use std::time::Duration;
pub(crate) use tokio::io::{AsyncReadExt, AsyncWriteExt};
pub(crate) use tokio::net::TcpStream;

mod errors;
#[allow(unused_imports)]
pub(crate) use errors::*;
mod http;
#[allow(unused_imports)]
pub(crate) use http::*;
pub use http::{http_connect_request, parse_http_connect_status};
mod socks5;
#[allow(unused_imports)]
pub(crate) use socks5::*;
pub use socks5::{
    Socks5Method, parse_socks5_method_reply, socks5_bound_address_len, socks5_connect_request,
    socks5_greeting, socks5_userpass_request, validate_socks5_connect_reply,
};
mod target;
#[allow(unused_imports)]
pub(crate) use target::*;
pub use target::{ProxyTunnelTarget, connect_target};
#[cfg(test)]
mod tests;
