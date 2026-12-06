#![allow(clippy::wildcard_imports)]
use super::*;
use mailbox_backends::FlagPatch;
use mailbox_core::{Account, AccountStatus, AppPaths, AuthType, Folder, ProtocolKind, SpecialUse};
use std::sync::Mutex;

mod support;
pub(crate) use support::*;
mod backend_tests;
mod move_outcome_tests;
mod reconcile_tests;
mod sync_tests;
