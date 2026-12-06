#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use async_native_tls::{TlsConnector, TlsStream};
pub(crate) use mailbox_core::{AppError, AppResult};
pub(crate) use std::time::Duration;
pub(crate) use tokio::io::{AsyncReadExt, AsyncWriteExt};
pub(crate) use tokio::net::TcpStream;

mod client;
pub use client::ManageSieveClient;
#[allow(unused_imports)]
pub(crate) use client::*;
mod deployment;
mod errors;
#[allow(unused_imports)]
pub(crate) use errors::*;
mod parse;
#[allow(unused_imports)]
pub(crate) use parse::*;
pub use parse::{
    checkscript_command, parse_capabilities, parse_response_status, putscript_command,
    setactive_command,
};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    MANAGESIEVE_PORT, ManageSieveActivation, ManageSieveCapabilities, ManageSieveConfig,
    ManageSieveDeployment, ManageSieveScript, ManageSieveStatus,
};
#[cfg(test)]
mod tests;
