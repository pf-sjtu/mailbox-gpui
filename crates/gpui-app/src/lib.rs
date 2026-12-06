//! Mailbox 原生客户端。
#![forbid(unsafe_code)]

pub mod actions;
pub mod html_view;
pub mod i18n;
pub mod state;
pub mod theme;
#[cfg(windows)]
pub mod tray_host;
pub mod views;

#[cfg(feature = "ui-harness")]
mod harness;
#[cfg(feature = "ui-harness")]
pub use harness::run_ui_scenario;
