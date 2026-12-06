use super::{search_fts, search_position_repair};
use crate::*;

impl MailboxStore {
    /// 搜索邮件，返回命中的 message id。
    ///
    /// # Errors
    ///
    /// 当 FTS5 查询失败时返回 `AppError::Storage`。
    pub fn search_messages(&self, query: &str) -> AppResult<Vec<mailbox_core::MessageId>> {
        let timer = mailbox_core::Timer::start();
        let normalized = tokenize_search_query(query);
        if normalized.is_empty() {
            timer.record("search.simple", true);
            return Ok(Vec::new());
        }
        let result = (|| -> AppResult<Vec<mailbox_core::MessageId>> {
            let layout = self.search_index_layout()?;
            let (source, params) = search_source(
                &AdvancedSearchQuery::default(),
                &normalized,
                None,
                layout,
                false,
            );
            let sql = format!(
                "SELECT messages.id FROM {source}
                 ORDER BY COALESCE(messages.date_epoch, unixepoch(messages.created_at)) DESC,
                          messages.rowid DESC"
            );
            let mut statement = self
                .conn
                .prepare_cached(&sql)
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map(params_from_iter(params.iter()), |row| {
                    parse_uuid_column(row, 0)
                })
                .map_err(|error| storage_error(&error))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| storage_error(&error))
        })();
        timer.record("search.simple", result.is_ok());
        result
    }

    /// 搜索邮件并返回分页信封、命中字段与高亮片段。
    ///
    /// # Errors
    ///
    /// 当 FTS5 查询或信封读取失败时返回 `AppError::Storage`。
    pub fn search_message_results(
        &self,
        query: &str,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<SearchMessageResult>> {
        let advanced = AdvancedSearchQuery {
            text: query.to_owned(),
            ..AdvancedSearchQuery::default()
        };
        self.search_message_results_advanced(&advanced, limit, offset)
    }

    /// 执行高级搜索并返回分页信封、命中字段与高亮片段。
    ///
    /// # Errors
    ///
    /// 当 SQL/FTS5 查询或信封读取失败时返回 `AppError::Storage`。
    pub fn search_message_results_advanced(
        &self,
        query: &AdvancedSearchQuery,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<SearchMessageResult>> {
        self.search_message_results_window(query, limit, offset, None)
    }

    /// 使用当前排序的稳定续页位置，避免深页 OFFSET。
    ///
    /// # Errors
    ///
    /// 当 SQL/FTS5 查询或信封读取失败时返回存储错误。
    pub fn search_message_results_after(
        &self,
        query: &AdvancedSearchQuery,
        limit: u32,
        after: Option<SearchPageCursor>,
    ) -> AppResult<Vec<SearchMessageResult>> {
        self.search_message_results_window(query, limit, 0, after)
    }

    /// 计算主查询的命中数，不执行相关度排序。
    pub fn count_search_messages(&self, query: &AdvancedSearchQuery) -> AppResult<u64> {
        let fts = build_advanced_fts_match_query(query);
        let layout = self.search_index_layout()?;
        let fallback = self.search_fallback(query, &fts, None, layout)?;
        self.count_search_plan(query, &fts, fallback.as_deref(), false, layout)
    }

    fn search_index_layout(&self) -> AppResult<SearchIndexLayout> {
        if self.schema_version()? < 54 {
            return Ok(SearchIndexLayout::Legacy);
        }
        let migrating = self.conn.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM startup_repair_progress WHERE kind=?1 AND completed=0)"
        ).and_then(|mut statement| statement.query_row([search_position_repair::KIND], |row| row.get::<_, bool>(0)))
         .map_err(|error| storage_error(&error))?;
        Ok(if migrating {
            SearchIndexLayout::Migrating
        } else {
            SearchIndexLayout::Current
        })
    }

    fn count_search_plan(
        &self,
        query: &AdvancedSearchQuery,
        fts: &str,
        fallback: Option<&str>,
        exists: bool,
        layout: SearchIndexLayout,
    ) -> AppResult<u64> {
        if fts.is_empty() && !query.has_structured_filters() {
            return Ok(0);
        }
        let (table, mut params) = search_source(query, fts, fallback, layout, false);
        let (clauses, filter_params) = advanced_search_clauses(query, fts, fallback, layout);
        params.extend(filter_params);
        let filter = if clauses.is_empty() {
            "1".to_owned()
        } else {
            clauses.join(" AND ")
        };
        let sql = if exists {
            format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE {filter})")
        } else {
            format!("SELECT COUNT(*) FROM {table} WHERE {filter}")
        };
        self.conn
            .query_row(&sql, params_from_iter(params.iter()), |row| row.get(0))
            .map_err(|error| storage_error(&error))
    }

    fn search_fallback(
        &self,
        query: &AdvancedSearchQuery,
        fts: &str,
        after: Option<&SearchPageCursor>,
        layout: SearchIndexLayout,
    ) -> AppResult<Option<String>> {
        if fts.is_empty()
            || query.to.is_some()
            || query.filename.is_some()
            || query.uses_search_positions()
            || query
                .text
                .split_whitespace()
                .any(|term| term.eq_ignore_ascii_case("OR"))
        {
            return Ok(None);
        }
        let normalized = tokenize_search_query(&query.text);
        if normalized.is_empty()
            || normalized.split_whitespace().any(|token| {
                token.ends_with('*')
                    || token.chars().count() < 2
                    || token.eq_ignore_ascii_case("NOT")
            })
        {
            return Ok(None);
        }
        let fallback = if let Some(cursor) = after {
            cursor.fallback
        } else {
            // 快筛只收窄同一次搜索的结果，不改变全文查询选用的索引。
            let mut base = query.clone();
            base.quick = crate::SearchQuickFilter::All;
            base.category = None;
            base.snoozed_after = None;
            self.count_search_plan(&base, fts, None, true, layout)? == 0
        };
        Ok(fallback.then_some(normalized))
    }

    /// 搜索专用连接的提交版本，供相关度页识别全文库发生变化。
    ///
    /// # Errors
    ///
    /// 当 `SQLite` 拒绝读取 `PRAGMA` 时返回存储错误。
    pub fn search_data_version(&self) -> AppResult<i64> {
        self.conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .map_err(|error| storage_error(&error))
    }

    fn search_message_results_window(
        &self,
        query: &AdvancedSearchQuery,
        limit: u32,
        offset: u32,
        after: Option<SearchPageCursor>,
    ) -> AppResult<Vec<SearchMessageResult>> {
        let timer = mailbox_core::Timer::start();
        // 注意：漏索引补齐已移出搜索热路径，见 reindex_missing_search_from_envelopes + app 启动后台任务。
        let positive_blob = query.positive_text_blob();
        let normalized = tokenize_search_query(&positive_blob);
        if limit == 0 {
            timer.record("search.advanced", true);
            return Ok(Vec::new());
        }
        let has_text =
            !normalized.is_empty() || !query.phrases.is_empty() || !query.ordered_terms.is_empty();
        if !has_text && !query.has_structured_filters() {
            timer.record("search.advanced", true);
            return Ok(Vec::new());
        }
        let fts_query = build_advanced_fts_match_query(query);
        let layout = self.search_index_layout()?;
        let fallback = self.search_fallback(query, &fts_query, after.as_ref(), layout)?;
        let (sql, params) = build_advanced_search_sql(
            query,
            &fts_query,
            fallback.as_deref(),
            layout,
            limit,
            offset,
            after,
        );
        let mut statement = self.conn.prepare_cached(&sql).map_err(|error| {
            let _ = timer.record("search.advanced", false);
            storage_error(&error)
        })?;
        let rows = statement
            .query_map(params_from_iter(params.iter()), |row| {
                let rank: f64 = row.get(12)?;
                let key = SearchPageCursor {
                    fallback: fallback.is_some(),
                    rank_bits: rank.to_bits(),
                    text_key: row.get(15)?,
                    epoch: row.get(13)?,
                    rowid: row.get(14)?,
                };
                Ok((message_envelope_from_row(row)?, rank, key))
            })
            .map_err(|error| {
                let _ = timer.record("search.advanced", false);
                storage_error(&error)
            })?;

        let rows = rows.collect::<Result<Vec<_>, _>>().map_err(|error| {
            let _ = timer.record("search.advanced", false);
            storage_error(&error)
        })?;

        let mut results = Vec::new();
        let query_terms = highlight_terms(&positive_blob);
        let mut hit_fields_by_id = HashMap::new();
        if has_text && fallback.is_none() {
            let ids = rows
                .iter()
                .map(|(envelope, _, _)| envelope.id)
                .collect::<Vec<_>>();
            for chunk in ids.chunks(250) {
                hit_fields_by_id.extend(self.search_hit_fields_from_index_rows(
                    chunk,
                    &normalized,
                    layout,
                )?);
            }
        }
        for (mut envelope, rank, key) in rows {
            let hit_fields = if fallback.is_some() {
                Some(vec![SearchHitField::Subject, SearchHitField::Body])
            } else {
                hit_fields_by_id
                    .remove(&envelope.id)
                    .unwrap_or_else(|| Some(Vec::new()))
            };
            let snippet_highlight = hit_fields.as_ref().map_or_else(Vec::new, |_| {
                highlight_text(&envelope.snippet, &query_terms)
            });
            if hit_fields.is_none() {
                envelope.snippet.clear();
            }
            results.push(SearchMessageResult {
                subject_highlight: highlight_text(&envelope.subject, &query_terms),
                snippet_highlight,
                envelope,
                rank,
                cursor: Some(key),
                hit_fields: hit_fields.unwrap_or_default(),
            });
        }
        timer.record("search.advanced", true);
        Ok(results)
    }

    /// 批量解析一页搜索结果的命中字段：一次 `message_id IN (...)` 取回索引文本，内存比对。
    fn search_hit_fields_from_index_rows(
        &self,
        message_ids: &[mailbox_core::MessageId],
        normalized_query: &str,
        layout: SearchIndexLayout,
    ) -> AppResult<HashMap<mailbox_core::MessageId, Option<Vec<SearchHitField>>>> {
        let tokens: Vec<_> = normalized_query
            .split_whitespace()
            .filter(|token| !token.eq_ignore_ascii_case("OR") && !token.eq_ignore_ascii_case("NOT"))
            .map(|token| token.strip_suffix('*').unwrap_or(token))
            .filter(|token| !token.is_empty())
            .collect();
        let (ascii, other): (Vec<_>, _) = tokens
            .iter()
            .copied()
            .partition(|token| token.bytes().all(|byte| byte.is_ascii_alphanumeric()));
        let ascii: Vec<_> = ascii.into_iter().map(str::to_ascii_lowercase).collect();
        if tokens.is_empty() || message_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let placeholders = message_ids
            .iter()
            .enumerate()
            .map(|(index, _)| format!("?{}", index + 1))
            .collect::<Vec<_>>()
            .join(", ");
        let (cols, join) = match layout {
            SearchIndexLayout::Legacy => (
                "NULL, i.subject, i.body, i.sender, i.recipients, i.attachment_name",
                "JOIN search_index i ON i.rowid=r.fts_rowid",
            ),
            SearchIndexLayout::Migrating => (search_fts::COLUMNS_SQL, search_fts::LEGACY_JOIN),
            SearchIndexLayout::Current => ("r.payload, NULL, NULL, NULL, NULL, NULL", ""),
        };
        let sql = format!(
            "SELECT r.message_id, {cols} FROM search_message_rows r {join}
                           WHERE r.message_id IN ({placeholders})"
        );
        let mut statement = self
            .conn
            .prepare_cached(&sql)
            .map_err(|error| storage_error(&error))?;
        let params: Vec<String> = message_ids.iter().map(ToString::to_string).collect();
        let mut rows = statement
            .query(params_from_iter(params.iter()))
            .map_err(|error| storage_error(&error))?;
        let mut out = HashMap::new();
        let mut decoder = search_fts::IndexDecoder::default();
        while let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            let message_id = parse_uuid_column(row, 0).map_err(|error| storage_error(&error))?;
            let columns = match decoder.columns(row, 1) {
                Ok(columns) => columns,
                Err(error) if search_fts::is_payload_error(&error) => {
                    self.search_damage.schedule(message_id);
                    out.insert(message_id, None);
                    continue;
                }
                Err(error) => return Err(storage_error(&error)),
            };
            let fields = [
                SearchHitField::Subject,
                SearchHitField::Body,
                SearchHitField::Sender,
                SearchHitField::Recipients,
                SearchHitField::AttachmentName,
            ];
            let mut hits = Vec::new();
            for (field, content) in fields.into_iter().zip(columns) {
                let matched = other.iter().any(|token| content.contains(token))
                    || (!ascii.is_empty() && {
                        let lower = content.to_ascii_lowercase();
                        ascii.iter().any(|token| lower.contains(token))
                    });
                if matched {
                    hits.push(field);
                }
            }
            out.insert(message_id, Some(hits));
        }
        Ok(out)
    }
}
