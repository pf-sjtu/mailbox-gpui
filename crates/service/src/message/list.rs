use super::*;

/// 批量补充列表项重要度和空摘要所需的附件名。
fn fill_envelope_metadata(
    store: &MailboxStore,
    dtos: &mut [MessageEnvelopeDto],
) -> mailbox_core::AppResult<()> {
    let ids: Vec<mailbox_core::MessageId> = dtos
        .iter()
        .filter_map(|dto| Uuid::parse_str(&dto.message_id).ok())
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let map = store.importance_by_message_ids(&ids)?;
    fill_preview_attachments(store, dtos.iter_mut())?;
    for dto in dtos.iter_mut() {
        if let Ok(id) = Uuid::parse_str(&dto.message_id) {
            dto.importance = map.get(&id).copied();
        }
    }
    Ok(())
}

fn fill_preview_attachments<'a>(
    store: &MailboxStore,
    dtos: impl Iterator<Item = &'a mut MessageEnvelopeDto>,
) -> mailbox_core::AppResult<()> {
    let candidates: Vec<_> = dtos
        .filter(|dto| {
            dto.has_attachment
                && (dto.snippet.trim().is_empty() || dto.snippet.trim() == dto.subject.trim())
        })
        .collect();
    let ids: Vec<_> = candidates
        .iter()
        .map(|dto| dto.message_id.as_str())
        .collect();
    let mut names = store.first_attachment_names(&ids)?;
    for dto in candidates {
        dto.first_attachment_name = names.remove(&dto.message_id);
    }
    Ok(())
}

/// 会话项用组内最大有效重要度（一次聚合查询）。
fn fill_thread_importance(
    store: &MailboxStore,
    dtos: &mut [ThreadSummaryDto],
) -> mailbox_core::AppResult<()> {
    let ids: Vec<mailbox_core::ThreadId> = dtos
        .iter()
        .filter_map(|dto| Uuid::parse_str(&dto.thread_id).ok())
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let map = store.max_importance_by_thread_ids(&ids)?;
    for dto in dtos.iter_mut() {
        if let Ok(id) = Uuid::parse_str(&dto.thread_id) {
            dto.importance = map.get(&id).copied();
        }
    }
    Ok(())
}

const MAX_LIST_PAGE: u32 = 250;

/// 列出统一收件箱。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn message_list_unified_inbox(
    request: MessageListRequestDto,
) -> Result<Vec<MessageEnvelopeDto>, String> {
    crate::require_app_unlocked()?;
    let now = crate::runtime::now();
    let category = request.category;
    let dtos = crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| {
            let mut dtos: Vec<_> = store
                .list_unified_inbox_envelopes_filtered(
                    request.limit.min(MAX_LIST_PAGE),
                    request.offset,
                    category.as_deref(),
                    now,
                )?
                .into_iter()
                .map(MessageEnvelopeDto::from_envelope)
                .collect();
            fill_envelope_metadata(store, &mut dtos)?;
            Ok(dtos)
        })
        .await
        .map_err(|error| error.to_string())?;
    crate::require_app_unlocked()?;
    Ok(dtos)
}

/// 列出文件夹。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn message_list_folder(
    request: MessageListFolderRequestDto,
) -> Result<Vec<MessageListItemDto>, String> {
    crate::require_app_unlocked()?;
    let MessageListFolderRequestDto {
        folder_id,
        limit,
        offset,
        mode,
        include_descendants,
        category,
    } = request;
    let folder_id = Uuid::parse_str(&folder_id).map_err(|error| error.to_string())?;
    let mode =
        ThreadingMode::parse(&mode).ok_or_else(|| format!("unknown message list mode: {mode}"))?;
    let now = crate::runtime::now();
    let items = crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| {
            let folder_ids = if include_descendants {
                store.folder_ids_with_descendants(folder_id)?
            } else {
                vec![folder_id]
            };
            let items = match mode {
                ThreadingMode::Flat => {
                    let mut dtos: Vec<_> = store
                        .list_message_envelopes_by_folders_filtered(
                            &folder_ids,
                            limit.min(MAX_LIST_PAGE),
                            offset,
                            category.as_deref(),
                            now,
                        )?
                        .into_iter()
                        .map(MessageEnvelopeDto::from_envelope)
                        .collect();
                    fill_envelope_metadata(store, &mut dtos)?;
                    dtos.into_iter().map(MessageListItemDto::Message).collect()
                }
                // conversation 暂仍按根夹摘要；多夹会话归并后续再扩
                ThreadingMode::Conversation => {
                    let mut dtos: Vec<_> = store
                        .list_thread_summaries_by_folder(
                            folder_id,
                            limit.min(MAX_LIST_PAGE),
                            offset,
                        )?
                        .into_iter()
                        .map(ThreadSummaryDto::from_summary)
                        .collect();
                    fill_thread_importance(store, &mut dtos)?;
                    dtos.into_iter().map(MessageListItemDto::Thread).collect()
                }
            };
            Ok(items)
        })
        .await
        .map_err(|error| error.to_string())?;
    crate::require_app_unlocked()?;
    Ok(items)
}

/// 列出会话。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn message_list_thread(
    request: MessageListThreadRequestDto,
) -> Result<Vec<MessageEnvelopeDto>, String> {
    crate::require_app_unlocked()?;
    let MessageListThreadRequestDto {
        thread_id,
        limit,
        offset,
    } = request;
    let thread_id = Uuid::parse_str(&thread_id).map_err(|error| error.to_string())?;
    let dtos = crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| {
            let mut envelopes = store.list_thread_messages(thread_id, limit, offset)?;
            store.enrich_message_envelopes(&mut envelopes)?;
            let mut dtos: Vec<_> = envelopes
                .into_iter()
                .map(MessageEnvelopeDto::from_envelope)
                .collect();
            fill_envelope_metadata(store, &mut dtos)?;
            Ok(dtos)
        })
        .await
        .map_err(|error| error.to_string())?;
    crate::require_app_unlocked()?;
    Ok(dtos)
}

#[derive(Deserialize, Serialize)]
struct SearchContinuation {
    query_key: u64,
    data_version: Option<i64>,
    rank_bits: u64,
    #[serde(default)]
    fallback: bool,
    text_key: Option<String>,
    epoch: i64,
    rowid: i64,
    reference_epoch: i64,
}

fn search_scope_key(query: &mailbox_storage::AdvancedSearchQuery) -> u64 {
    use std::hash::{BuildHasher, RandomState};
    static STATE: std::sync::LazyLock<RandomState> = std::sync::LazyLock::new(RandomState::new);
    STATE.hash_one(format!("{query:?}"))
}

/// 按条件搜索本地邮件。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn search_query(request: SearchQueryRequestDto) -> Result<Vec<SearchResultDto>, String> {
    search_query_inner(request, MAX_LIST_PAGE)
        .await
        .map(|(rows, _)| rows)
}

/// 重读原生窗口已加载的连续搜索范围，使用一次排序查询。
///
/// # Errors
///
/// 应用锁定、请求或游标无效、搜索存储读取失败时返回错误。
pub async fn search_query_window(
    request: SearchQueryRequestDto,
) -> Result<Vec<SearchResultDto>, String> {
    search_query_window_with_coverage(request)
        .await
        .map(|(rows, _)| rows)
}

/// 重读连续搜索范围，同时返回短语位置覆盖是否不完整。
///
/// # Errors
///
/// 应用锁定、请求或游标无效、搜索存储读取失败时返回错误。
pub async fn search_query_window_with_coverage(
    request: SearchQueryRequestDto,
) -> Result<(Vec<SearchResultDto>, bool), String> {
    search_query_inner(request, u32::MAX).await
}

async fn search_query_inner(
    request: SearchQueryRequestDto,
    max_limit: u32,
) -> Result<(Vec<SearchResultDto>, bool), String> {
    crate::require_app_unlocked()?;
    let SearchQueryRequestDto {
        query,
        limit,
        offset,
        account_id,
        folder_id,
        sort,
        created_after,
        created_before,
        cursor_mode,
        after,
        filters,
    } = request;
    let continuation = after
        .as_deref()
        .map(serde_json::from_str::<SearchContinuation>)
        .transpose()
        .map_err(|_| "SEARCH_CURSOR_INVALID".to_owned())?;
    let reference_epoch = continuation
        .as_ref()
        .map_or_else(crate::runtime::now, |cursor| cursor.reference_epoch);
    let mut search = mailbox_storage::parse_advanced_search_at(&query, reference_epoch);
    search.account_id = account_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    search.folder_id = folder_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    search.sort = sort
        .as_deref()
        .map(parse_search_sort)
        .transpose()?
        .unwrap_or(SearchSort::CreatedDesc);
    search.created_after = created_after;
    search.created_before = created_before;
    search.quick = filters.quick;
    search.category = filters.category;
    search.snoozed_after = filters.snoozed.then_some(reference_epoch);
    let scope_key = search_scope_key(&search);
    if continuation.as_ref().is_some_and(|cursor| {
        !cursor_mode
            || offset != 0
            || cursor.query_key != scope_key
            || !f64::from_bits(cursor.rank_bits).is_finite()
    }) {
        return Err("SEARCH_CURSOR_INVALID".to_owned());
    }
    let queued = mailbox_core::Timer::start();
    let database = crate::database::service()
        .map_err(|_| "SEARCH_UNAVAILABLE: 无法打开搜索数据库".to_owned())?;
    let results = database
        .read_search(move |store| {
            queued.record("search.reader_queue", true);
            crate::require_app_unlocked()
                .map_err(|_| mailbox_core::AppError::validation("APP_LOCKED", "应用已锁定"))?;
            super::search::resolve_visible_folder_scopes(store, &mut search)?;
            let requires_positions = search.uses_search_positions();
            // 在查询前读覆盖状态。若后台同时完成修复，旧结果仍保留提示。
            let positions_incomplete = requires_positions && store.search_positions_incomplete()?;
            let version = (cursor_mode && (requires_positions || search.ranked_by_relevance()))
                .then(|| store.search_data_version())
                .transpose()?;
            let continuing = continuation.is_some();
            if continuation
                .as_ref()
                .is_some_and(|cursor| cursor.data_version != version)
            {
                return Err(mailbox_core::AppError::validation(
                    "SEARCH_RESULTS_CHANGED",
                    "搜索结果已更新，请重新搜索",
                ));
            }
            let limit = limit.min(max_limit);
            let rows = if cursor_mode && offset == 0 {
                let after = continuation.map(|cursor| mailbox_storage::SearchPageCursor {
                    fallback: cursor.fallback,
                    rank_bits: cursor.rank_bits,
                    text_key: cursor.text_key,
                    epoch: cursor.epoch,
                    rowid: cursor.rowid,
                });
                store.search_message_results_after(&search, limit, after)?
            } else {
                store.search_message_results_advanced(&search, limit, offset)?
            };
            if continuing
                && let Some(expected) = version
                && store.search_data_version()? != expected
            {
                return Err(mailbox_core::AppError::validation(
                    "SEARCH_RESULTS_CHANGED",
                    "搜索结果已更新，请重新搜索",
                ));
            }
            let mut results: Vec<_> = rows
                .into_iter()
                .map(|row| {
                    let key = row.cursor.clone();
                    let mut dto = SearchResultDto::from_result(row);
                    if let Some(key) = key.filter(|_| cursor_mode) {
                        dto.continuation = serde_json::to_string(&SearchContinuation {
                            query_key: scope_key,
                            data_version: version,
                            rank_bits: key.rank_bits,
                            fallback: key.fallback,
                            text_key: key.text_key,
                            epoch: key.epoch,
                            rowid: key.rowid,
                            reference_epoch,
                        })
                        .ok();
                    }
                    dto
                })
                .collect();
            let loaded = u64::try_from(results.len()).unwrap_or(u64::MAX);
            if cursor_mode
                && !continuing
                && let Some(first) = results.first_mut()
            {
                first.total_matches = Some(store.count_search_messages(&search)?.max(loaded));
            }
            for chunk in results.chunks_mut(MAX_LIST_PAGE as usize) {
                let ids: Vec<_> = chunk
                    .iter()
                    .filter_map(|result| Uuid::parse_str(&result.message.message_id).ok())
                    .collect();
                let importance = store.importance_by_message_ids(&ids)?;
                fill_preview_attachments(
                    store,
                    chunk.iter_mut().map(|result| &mut result.message),
                )?;
                for result in chunk {
                    if let Ok(id) = Uuid::parse_str(&result.message.message_id) {
                        result.message.importance = importance.get(&id).copied();
                    }
                }
            }
            Ok((results, positions_incomplete))
        })
        .await
        .map_err(|error| match &error {
            mailbox_core::AppError::Validation { code, .. }
                if matches!(code.as_str(), "SEARCH_RESULTS_CHANGED" | "APP_LOCKED") =>
            {
                error.to_string()
            }
            _ => "SEARCH_UNAVAILABLE: 无法读取搜索结果".to_owned(),
        })?;
    if database.has_search_damage() && !crate::runtime::is_observation_mode() {
        crate::maintenance::wake_maintenance();
    }
    crate::require_app_unlocked()?;
    Ok(results)
}
/// 列出分页。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn message_list_page(
    request: MessageListPageRequestDto,
) -> Result<MessageListPageDto, String> {
    message_list_page_inner(request, MAX_LIST_PAGE).await
}

/// 重读原生窗口已加载的连续列表范围，使用一次排序查询。
///
/// # Errors
///
/// 应用锁定、请求或游标无效、列表存储读取失败时返回错误。
pub async fn message_list_window(
    request: MessageListPageRequestDto,
) -> Result<MessageListPageDto, String> {
    message_list_page_inner(request, u32::MAX - 1).await
}

async fn message_list_page_inner(
    request: MessageListPageRequestDto,
    max_limit: u32,
) -> Result<MessageListPageDto, String> {
    crate::require_app_unlocked()?;
    let folder_id = request
        .folder_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    let account_ids = request
        .account_ids
        .as_deref()
        .map(|ids| {
            ids.iter()
                .map(|id| Uuid::parse_str(id))
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()
        .map_err(|error| error.to_string())?;
    let sort = request
        .sort
        .as_deref()
        .map(parse_search_sort)
        .transpose()?
        .unwrap_or_default();
    if sort == SearchSort::Relevance {
        return Err("Relevance is available only for search results.".to_owned());
    }
    let default = sort == SearchSort::CreatedDesc;
    let parse_default = |cursor: Option<&str>| {
        cursor
            .map(serde_json::from_str::<mailbox_storage::MailListCursor>)
            .transpose()
            .map_err(|error| error.to_string())
    };
    let parse_sorted = |cursor: Option<&str>| {
        cursor
            .map(serde_json::from_str::<mailbox_storage::SortedMailCursor>)
            .transpose()
            .map_err(|error| error.to_string())
    };
    let bounds = if default {
        (
            parse_default(request.after.as_deref())?,
            parse_default(request.through.as_deref())?,
        )
    } else {
        (None, None)
    };
    let sorted_bounds = if default {
        (None, None)
    } else {
        (
            parse_sorted(request.after.as_deref())?,
            parse_sorted(request.through.as_deref())?,
        )
    };
    let queued = mailbox_core::Timer::start();
    let page = crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| {
            queued.record("list.page.reader_queue", true);
            let sql = mailbox_core::Timer::start();
            let folders = if let Some(id) = folder_id {
                Some(store.folder_ids_with_descendants(id)?)
            } else if let Some(accounts) = account_ids {
                Some(store.inbox_folder_ids_for_accounts(&accounts)?)
            } else {
                None
            };
            let limit = request.limit.clamp(1, max_limit);
            let now = crate::runtime::now();
            let category = request.category.as_deref();
            let rows = if default {
                store
                    .list_mail_page(
                        folders.as_deref(),
                        category,
                        now,
                        bounds.0,
                        bounds.1,
                        limit + 1,
                    )
                    .map(|rows| {
                        rows.into_iter()
                            .map(|(key, row)| (format!("[{},{},{}]", key.0, key.1, key.2), row))
                            .collect::<Vec<_>>()
                    })
            } else {
                store
                    .list_sorted_mail_page(
                        folders.as_deref(),
                        category,
                        now,
                        sort,
                        sorted_bounds,
                        limit + 1,
                    )
                    .and_then(|rows| {
                        rows.into_iter()
                            .map(|(key, row)| {
                                let key = serde_json::to_string(&key).map_err(|error| {
                                    mailbox_core::AppError::validation(
                                        "LIST_CURSOR",
                                        error.to_string(),
                                    )
                                })?;
                                Ok((key, row))
                            })
                            .collect()
                    })
            };
            sql.record("list.page.sql", rows.is_ok());
            let mut rows = rows?;
            let has_more = rows.len() > limit as usize;
            rows.truncate(limit as usize);
            let (cursors, rows): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
            let last_cursor = cursors.last().cloned();
            let mut items: Vec<_> = rows
                .into_iter()
                .map(MessageEnvelopeDto::from_envelope)
                .collect();
            for chunk in items.chunks_mut(MAX_LIST_PAGE as usize) {
                fill_envelope_metadata(store, chunk)?;
            }
            Ok(MessageListPageDto {
                items,
                cursors,
                last_cursor,
                has_more,
            })
        })
        .await
        .map_err(|error| error.to_string())?;
    crate::require_app_unlocked()?;
    Ok(page)
}
