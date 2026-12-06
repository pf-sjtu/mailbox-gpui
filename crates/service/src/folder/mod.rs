#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#![allow(clippy::too_many_lines, clippy::too_many_arguments)]

pub use commands::{
    folder_create, folder_delete, folder_list, folder_move, folder_rename, folder_set_color,
    folder_set_subscription, folder_unread_counts, folder_upsert,
};
pub use misc::folder_set_special_use;
pub use saved_search::{saved_search_delete, saved_search_list, saved_search_upsert};
pub use spam::{
    junk_cleanup, mail_spam_signals, message_mark_not_junk, sender_filter_delete,
    sender_filter_list, sender_filter_upsert, spam_bayes_classify, spam_bayes_train,
};

#[allow(unused_imports)]
pub(crate) use super::*;

mod commands;
#[allow(unused_imports)]
pub(crate) use commands::*;
mod misc;
#[allow(unused_imports)]
pub(crate) use misc::*;
mod move_ops;
#[allow(unused_imports)]
pub(crate) use move_ops::*;
mod ops;
mod roles;
pub use roles::folder_set_empty_role;
#[cfg(test)]
pub(crate) use roles::set_empty_role;
pub(crate) use roles::{folder_role, is_system_folder};
pub mod presentation;
#[allow(unused_imports)]
pub(crate) use ops::*;
mod saved_search;
#[allow(unused_imports)]
pub(crate) use saved_search::*;
mod spam;
#[allow(unused_imports)]
pub(crate) use spam::*;
#[cfg(test)]
mod tests;
