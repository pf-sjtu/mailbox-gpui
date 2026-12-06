use super::{
    search_sql::{build_fts_match_query_for_layout, exclusion_expressions},
    *,
};

pub(crate) fn build_advanced_search_sql(
    query: &AdvancedSearchQuery,
    fts_query: &str,
    fallback: Option<&str>,
    layout: SearchIndexLayout,
    limit: u32,
    offset: u32,
    after: Option<SearchPageCursor>,
) -> (String, Vec<Value>) {
    let needs_fts_join = !fts_query.is_empty() && fallback.is_none();
    let mut sql = String::from(
        "
        SELECT messages.id, messages.account_id, messages.folder_id,
            messages.from_display_name, messages.from_address,
            messages.subject, messages.snippet, messages.seen,
            messages.flagged, messages.pinned, messages.has_attachment,
            messages.date_epoch,
        ",
    );
    let date_key = "COALESCE(messages.date_epoch, CAST(strftime('%s', messages.created_at) AS INTEGER), -9223372036854775808)";
    sql.push_str(if needs_fts_join {
        "search_hits.rank, "
    } else {
        "0.0, "
    });
    sql.push_str(date_key);
    sql.push_str(", messages.rowid, ");
    let text_key = query.sort.text_sql("messages");
    sql.push_str(text_key.as_deref().unwrap_or("NULL"));
    sql.push(' ');
    let (source, mut params) = search_source(query, fts_query, fallback, layout, true);
    sql.push_str("FROM ");
    sql.push_str(&source);
    sql.push(' ');
    let (mut clauses, filter_params) = advanced_search_clauses(query, fts_query, fallback, layout);
    params.extend(filter_params);
    let relevance = query.sort == SearchSort::Relevance && needs_fts_join;
    let ascending = query.sort == SearchSort::CreatedAsc;
    if let Some(after) = after {
        let direction = if ascending { ">" } else { "<" };
        let date_boundary = format!("({date_key}, messages.rowid) {direction} (?, ?)");
        if relevance {
            clauses.push(format!(
                "(search_hits.rank > ? OR (search_hits.rank = ? AND {date_boundary}))"
            ));
            let rank = f64::from_bits(after.rank_bits);
            params.extend([Value::Real(rank), Value::Real(rank)]);
        } else if let Some(text_key) = &text_key {
            clauses.push(format!(
                "({text_key} > ? OR ({text_key} = ? AND {date_boundary}))"
            ));
            let text = after.text_key.unwrap_or_default();
            params.extend([Value::Text(text.clone()), Value::Text(text)]);
        } else {
            clauses.push(date_boundary);
        }
        params.extend([Value::Integer(after.epoch), Value::Integer(after.rowid)]);
    }
    if !clauses.is_empty() {
        sql.push_str("WHERE ");
        sql.push_str(&clauses.join(" AND "));
        sql.push(' ');
    }
    // 列表时间与排序统一优先 date_epoch（邮件 Date/INTERNALDATE），避免入库 created_at 冒充邮件时间。
    // date_key 为固定 SQL 片段，不含用户输入。
    sql.push_str("ORDER BY ");
    if relevance {
        sql.push_str("search_hits.rank ASC, ");
    }
    if let Some(text_key) = &text_key {
        sql.push_str(text_key);
        sql.push_str(" ASC, ");
    }
    sql.push_str(date_key);
    let order = if ascending { " ASC" } else { " DESC" };
    sql.push_str(order);
    sql.push_str(", messages.rowid");
    sql.push_str(order);
    sql.push_str(" LIMIT ?");
    params.push(Value::Integer(i64::from(limit)));
    if offset > 0 {
        sql.push_str(" OFFSET ?");
        params.push(Value::Integer(i64::from(offset)));
    }
    (sql, params)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchIndexLayout {
    Legacy,
    Migrating,
    Current,
}

fn search_hits(
    current: &str,
    legacy: Option<String>,
    layout: SearchIndexLayout,
    rank: bool,
) -> (String, Vec<Value>) {
    let columns = if rank { "rowid,rank" } else { "rowid" };
    let current_sql = format!("SELECT {columns} FROM search_index WHERE search_index MATCH ?");
    let mut params = vec![Value::Text(current.to_owned())];
    if layout == SearchIndexLayout::Migrating {
        params.push(Value::Text(legacy.unwrap_or_else(|| current.to_owned())));
        return (
            format!(
                "{current_sql} UNION ALL SELECT {columns} FROM search_index_legacy WHERE search_index_legacy MATCH ?"
            ),
            params,
        );
    }
    (current_sql, params)
}

pub(crate) fn search_source(
    query: &AdvancedSearchQuery,
    fts_query: &str,
    fallback: Option<&str>,
    layout: SearchIndexLayout,
    rank: bool,
) -> (String, Vec<Value>) {
    if fts_query.is_empty() || fallback.is_some() {
        return ("messages".to_owned(), Vec::new());
    }
    let legacy = (layout == SearchIndexLayout::Migrating && query.uses_search_positions())
        .then(|| build_fts_match_query_for_layout(query, true));
    let (hits, params) = search_hits(fts_query, legacy, layout, rank);
    (
        format!(
            "({hits}) search_hits JOIN search_message_rows r ON r.fts_rowid=search_hits.rowid
             JOIN messages ON messages.id=r.message_id"
        ),
        params,
    )
}

pub(crate) fn advanced_search_clauses(
    query: &AdvancedSearchQuery,
    fts_query: &str,
    fallback: Option<&str>,
    layout: SearchIndexLayout,
) -> (Vec<String>, Vec<Value>) {
    let mut clauses = Vec::new();
    let mut params = Vec::<Value>::new();
    if let Some(normalized) = fallback {
        for token in normalized.split_whitespace() {
            let pattern = contains_like_pattern(token);
            clauses.push("(messages.subject LIKE ? ESCAPE '\\' OR messages.snippet LIKE ? ESCAPE '\\' OR messages.from_address LIKE ? ESCAPE '\\' OR IFNULL(messages.from_display_name, '') LIKE ? ESCAPE '\\')".to_owned());
            params.extend(std::iter::repeat_n(Value::Text(pattern), 4));
        }
    }
    if fts_query.is_empty() || fallback.is_some() {
        for (expr, legacy) in
            exclusion_expressions(query, false).zip(exclusion_expressions(query, true))
        {
            let (hits, values) = search_hits(&expr, Some(legacy), layout, false);
            clauses.push(format!("messages.id NOT IN (
                SELECT r.message_id FROM ({hits}) hit JOIN search_message_rows r ON r.fts_rowid=hit.rowid
            )"));
            params.extend(values);
        }
        if fallback.is_some() {
            for term in &query.exclude_terms {
                clauses.push("(messages.subject NOT LIKE ? ESCAPE '\\' AND messages.snippet NOT LIKE ? ESCAPE '\\')".to_owned());
                let pattern = Value::Text(contains_like_pattern(term));
                params.extend([pattern.clone(), pattern]);
            }
        }
    }
    push_scope_clauses(query, &mut clauses, &mut params);
    push_field_clauses(query, &mut clauses, &mut params);
    push_state_clauses(query, &mut clauses, &mut params);
    push_created_range_clauses(query, &mut clauses, &mut params);
    push_date_epoch_clauses(query, &mut clauses, &mut params);
    (clauses, params)
}
