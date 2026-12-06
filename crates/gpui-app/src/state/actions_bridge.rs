//! 只在 Tokio 调度池执行真实服务。同步 API 走阻塞线程池。

use super::{MailQuery, MailScope, QuickFilter};
use mailbox_service::{
    account::account_list,
    dtos::{
        AccountDto, FolderDto, FolderListRequestDto, MessageEnvelopeDto, MessageListPageRequestDto,
        SavedSearchDto, SearchFiltersDto, SearchQueryRequestDto, SearchQuickFilter,
    },
    folder::{folder_list, folder_unread_counts, saved_search_list},
    message::{message_list_window, search_query_window_with_coverage},
    platform::AppHost,
};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
};
use tokio::task::JoinHandle;

/// 供主外壳和后续工作区共享的原生服务调度器。
#[derive(Clone)]
pub struct ServiceContext {
    host: AppHost,
    observe_only: bool,
}

impl ServiceContext {
    /// 用同一个后台运行时和窗口宿主构造上下文。
    #[must_use]
    pub const fn new(host: AppHost, observe_only: bool) -> Self {
        Self { host, observe_only }
    }

    /// 取得需要宿主或窗口句柄的后端 API 上下文。
    #[must_use]
    pub const fn host(&self) -> &AppHost {
        &self.host
    }

    /// 观察模式下禁止 GUI 触发发送或邮件写入。
    #[must_use]
    pub const fn observe_only(&self) -> bool {
        self.observe_only
    }

    /// 在共享多线程运行时执行异步服务。
    pub fn run<T: Send + 'static>(
        &self,
        task: impl Future<Output = T> + Send + 'static,
    ) -> JoinHandle<T> {
        self.host.runtime_handle().spawn(task)
    }

    /// 将同步磁盘、凭据或系统 API 交给后台阻塞线程。
    pub fn blocking<T: Send + 'static>(
        &self,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> JoinHandle<T> {
        self.host.runtime_handle().spawn_blocking(task)
    }
}

pub(crate) struct NavigationSnapshot {
    pub accounts: Vec<AccountDto>,
    pub folders: HashMap<String, Vec<FolderDto>>,
    pub unread: HashMap<String, u64>,
    pub saved: Vec<SavedSearchDto>,
    pub warning: Option<String>,
}

pub(crate) async fn navigation() -> Result<NavigationSnapshot, String> {
    let (accounts, saved) = tokio::join!(account_list(), saved_search_list());
    let accounts = accounts?;
    let mut folders = HashMap::new();
    let mut unread = HashMap::new();
    let mut warning = None;
    for account in &accounts {
        let request = || FolderListRequestDto {
            account_id: account.account_id.clone(),
        };
        let (list, counts) = tokio::join!(folder_list(request()), folder_unread_counts(request()));
        match list {
            Ok(list) => {
                folders.insert(account.account_id.clone(), list);
            }
            Err(error) => {
                warning = Some(error);
            }
        }
        match counts {
            Ok(counts) => unread.extend(
                counts
                    .into_iter()
                    .map(|row| (row.folder_id, u64::from(row.unread))),
            ),
            Err(error) => {
                warning = Some(error);
            }
        }
    }
    let saved = saved.unwrap_or_else(|error| {
        warning = Some(error);
        Vec::new()
    });
    Ok(NavigationSnapshot {
        accounts,
        folders,
        unread,
        saved,
        warning,
    })
}

pub(crate) const PAGE_SIZE: u32 = 80;

#[derive(Clone)]
pub(crate) enum PageCursor {
    Key(String),
}

pub(crate) struct MailPage {
    pub rows: Vec<MessageEnvelopeDto>,
    pub next: Option<PageCursor>,
    pub total: Option<u64>,
    pub legacy_fallback: bool,
    pub positions_incomplete: bool,
}

pub(crate) async fn mail_page(
    query: MailQuery,
    accounts: Vec<String>,
    cursor: Option<PageCursor>,
    sort: mailbox_service::SearchSort,
    limit: u32,
) -> Result<MailPage, String> {
    let (folder_id, account_id) = match &query.scope {
        MailScope::Folder(id) => (Some(id.clone()), None),
        MailScope::Saved(id) => (None, id.clone()),
        _ => (None, None),
    };
    if let Some(text) = query.search_text() {
        let first_page = cursor.is_none();
        let (rows, positions_incomplete) =
            search_query_window_with_coverage(SearchQueryRequestDto {
                query: text.to_owned(),
                limit,
                offset: 0,
                account_id,
                folder_id,
                sort: Some(sort.key().to_owned()),
                created_after: None,
                created_before: None,
                cursor_mode: true,
                after: cursor.map(|PageCursor::Key(key)| key),
                filters: SearchFiltersDto {
                    quick: match query.quick {
                        QuickFilter::All => SearchQuickFilter::All,
                        QuickFilter::Unread => SearchQuickFilter::Unread,
                        QuickFilter::Starred => SearchQuickFilter::Starred,
                        QuickFilter::Attachment => SearchQuickFilter::Attachment,
                    },
                    category: query.category.map(str::to_owned),
                    snoozed: query.scope == MailScope::Snoozed,
                },
            })
            .await?;
        let next = if rows.len() == limit as usize {
            rows.last()
                .and_then(|row| row.continuation.clone())
                .map(PageCursor::Key)
        } else {
            None
        };
        let total = first_page.then(|| rows.first().and_then(|row| row.total_matches).unwrap_or(0));
        let legacy_fallback = rows.first().is_some_and(|row| row.legacy_fallback);
        return Ok(MailPage {
            rows: rows.into_iter().map(|row| row.message).collect(),
            next,
            total,
            legacy_fallback,
            positions_incomplete,
        });
    }
    let snoozed = query.scope == MailScope::Snoozed;
    let page = message_list_window(MessageListPageRequestDto {
        sort: Some(sort.key().to_owned()),
        folder_id,
        account_ids: (query.scope == MailScope::Inbox).then_some(accounts),
        limit,
        category: if snoozed {
            Some("snoozed".to_owned())
        } else {
            query.category.map(str::to_owned)
        },
        after: if let Some(PageCursor::Key(key)) = cursor {
            Some(key)
        } else {
            None
        },
        through: None,
    })
    .await?;
    Ok(MailPage {
        rows: page.items,
        total: None,
        legacy_fallback: false,
        positions_incomplete: false,
        next: if page.has_more {
            page.last_cursor.map(PageCursor::Key)
        } else {
            None
        },
    })
}

// 整段刷新采用数据库的新顺序和新游标。跨提交续页遇到重复时重读窗口。
pub(crate) fn apply_mail_page(
    rows: &mut Vec<MessageEnvelopeDto>,
    incoming: Vec<MessageEnvelopeDto>,
    append: bool,
) -> bool {
    if !append {
        *rows = incoming;
        return true;
    }
    let ids: HashSet<_> = rows.iter().map(|row| row.message_id.as_str()).collect();
    if incoming
        .iter()
        .any(|row| ids.contains(row.message_id.as_str()))
    {
        return false;
    }
    rows.extend(incoming);
    true
}

#[cfg(test)]
mod tests {
    use super::{MessageEnvelopeDto, apply_mail_page};
    use crate::state::QuickFilter;

    fn row(id: &str, snippet: &str) -> MessageEnvelopeDto {
        MessageEnvelopeDto {
            first_attachment_name: None,
            message_id: id.to_owned(),
            account_id: String::new(),
            folder_id: String::new(),
            thread_id: None,
            from_display_name: None,
            from_address: String::new(),
            subject: String::new(),
            snippet: snippet.to_owned(),
            seen: false,
            flagged: false,
            pinned: false,
            has_attachment: false,
            date_epoch: None,
            importance: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            snoozed_until_epoch: None,
            is_vip: false,
        }
    }

    #[test]
    fn refresh_replaces_all_loaded_pages_and_rejects_a_duplicate_continuation() {
        let mut displayed = vec![
            row("first", "old"),
            row("removed", "old"),
            row("history", "old"),
        ];
        assert!(apply_mail_page(
            &mut displayed,
            vec![
                row("new", "new"),
                row("history", "fresh"),
                row("first", "moved"),
            ],
            false
        ));
        assert_eq!(
            displayed
                .iter()
                .map(|row| row.message_id.as_str())
                .collect::<Vec<_>>(),
            ["new", "history", "first"]
        );
        assert!(!apply_mail_page(
            &mut displayed,
            vec![row("first", "duplicate")],
            true
        ));
        assert!(apply_mail_page(
            &mut displayed,
            vec![row("more", "new")],
            true
        ));
        assert_eq!(displayed.len(), 4);
        assert_eq!(displayed[1].snippet, "fresh");
    }

    #[test]
    fn quick_filters_use_independent_message_flags() {
        let mut row = row("subject", "attachment star");
        for bits in 0..8 {
            row.seen = bits & 1 != 0;
            row.flagged = bits & 2 != 0;
            row.has_attachment = bits & 4 != 0;
            assert!(QuickFilter::All.matches(&row));
            assert_eq!(QuickFilter::Unread.matches(&row), !row.seen);
            assert_eq!(QuickFilter::Starred.matches(&row), row.flagged);
            assert_eq!(QuickFilter::Attachment.matches(&row), row.has_attachment);
        }
    }
}
