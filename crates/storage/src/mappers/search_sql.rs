use super::*;

pub(crate) fn score_recipient_candidate(
    query: &str,
    display_name: Option<&str>,
    address: &str,
    source: ContactSource,
    vip: bool,
    saved_contact: bool,
) -> Option<(bool, f64)> {
    let display_name = display_name.unwrap_or_default().to_ascii_lowercase();
    let address_lower = address.to_ascii_lowercase();
    let local_part = address_lower.split('@').next().unwrap_or_default();
    let prefix_match = display_name.starts_with(query)
        || address_lower.starts_with(query)
        || local_part.starts_with(query);
    let substring_match =
        display_name.contains(query) || address_lower.contains(query) || local_part.contains(query);
    if !prefix_match && !substring_match {
        return None;
    }
    let source_score = match source {
        ContactSource::Enterprise => 160.0,
        ContactSource::Manual => 140.0,
        ContactSource::Imported => 100.0,
        ContactSource::AutoFromMail => 60.0,
    };
    let score = if prefix_match { 10_000.0 } else { 1_000.0 }
        + if saved_contact { 500.0 } else { 0.0 }
        + if vip { 300.0 } else { 0.0 }
        + source_score;
    Some((prefix_match, score))
}

/// 将分词结果转为 FTS5 MATCH 串：多词 AND；纯中文多字 token 附加前缀匹配。
///
/// 例：`下周 发票` → `下周 OR 下周* 发票 OR 发票*`（FTS 空格为 AND）。
#[must_use]
pub(crate) fn build_fts_match_query(normalized: &str) -> String {
    normalized
        .split_whitespace()
        .filter(|token| !token.is_empty() && !token.eq_ignore_ascii_case("OR"))
        .map(expand_fts_token)
        .collect::<Vec<_>>()
        .join(" ")
}

/// 由高级查询构造完整 FTS5 MATCH 表达式（含 OR 组、短语、列过滤、NOT 排除）。
///
/// 列过滤使用 FTS5 `column : token` 语法，合并为**单次** MATCH。
#[must_use]
pub(crate) fn build_advanced_fts_match_query(query: &AdvancedSearchQuery) -> String {
    build_fts_match_query_for_layout(query, false)
}

pub(super) fn build_fts_match_query_for_layout(
    query: &AdvancedSearchQuery,
    legacy_lists: bool,
) -> String {
    let mut parts = Vec::new();

    // 普通词默认 AND，OR 只连接相邻的项。
    let mut alternatives = Vec::new();
    let mut join = false;
    let words: Vec<Option<(bool, &str)>> = if query.ordered_terms.is_empty() {
        query
            .text
            .split_whitespace()
            .map(|word| (!word.eq_ignore_ascii_case("OR")).then_some((false, word)))
            .collect()
    } else {
        query
            .ordered_terms
            .iter()
            .map(|term| match term {
                crate::SearchMatchTerm::Or => None,
                crate::SearchMatchTerm::Word(crate::SearchWord::Term(word)) => {
                    Some((false, word.as_str()))
                }
                crate::SearchMatchTerm::Word(crate::SearchWord::Phrase(phrase)) => {
                    Some((true, phrase.as_str()))
                }
            })
            .collect()
    };
    for word in words {
        let Some((phrase, word)) = word else {
            join = !alternatives.is_empty();
            continue;
        };
        let expr = if phrase {
            fts_phrase(word, legacy_lists)
        } else if query.ordered_terms.is_empty()
            && word.starts_with('"')
            && word.ends_with('"')
            && word.len() > 1
        {
            fts_phrase(&crate::unquote_search_value(word), legacy_lists)
        } else {
            fts_term(word, legacy_lists)
        };
        if expr.is_empty() {
            continue;
        }
        if !join && !alternatives.is_empty() {
            parts.push(wrap_fts_group(&alternatives.join(" OR ")));
            alternatives.clear();
        }
        alternatives.push(wrap_fts_group(&expr));
        join = false;
    }
    if !alternatives.is_empty() {
        parts.push(wrap_fts_group(&alternatives.join(" OR ")));
    }
    if query.ordered_terms.is_empty() {
        parts.extend(
            query
                .phrases
                .iter()
                .map(|phrase| fts_phrase(phrase, legacy_lists))
                .filter(|expr| !expr.is_empty()),
        );
    }

    if let Some(to) = non_empty(query.to.as_deref()) {
        let normalized = tokenize_search_query(to);
        let expr = build_fts_column_match("recipients", &normalized);
        if !expr.is_empty() {
            parts.push(expr);
        }
    }
    if let Some(filename) = non_empty(query.filename.as_deref()) {
        let normalized = tokenize_search_query(filename);
        let expr = build_fts_column_match("attachment_name", &normalized);
        if !expr.is_empty() {
            parts.push(expr);
        }
    }

    let mut match_expr = parts.join(" AND ");
    if !match_expr.is_empty() {
        // FTS5 NOT binds more strongly than AND, so apply it to the entire positive expression.
        for expr in exclusion_expressions(query, legacy_lists) {
            match_expr = format!("({match_expr}) NOT ({expr})");
        }
    }
    match_expr
}

fn fts_phrase(phrase: &str, legacy_lists: bool) -> String {
    let normalized = tokenize_search_positions(phrase);
    if normalized.is_empty() {
        return String::new();
    }
    // 旧收件人和附件列没有元素边界，待搬迁补齐前只搜索单值列。
    if legacy_lists {
        format!("{{subject body sender}} : \"{normalized}\"")
    } else {
        format!("\"{normalized}\"")
    }
}

fn fts_term(term: &str, legacy_lists: bool) -> String {
    if is_literal_search_term(term) {
        fts_phrase(term, legacy_lists)
    } else {
        build_fts_match_query(&tokenize_search_query(term))
    }
}

pub(super) fn exclusion_expressions(
    query: &AdvancedSearchQuery,
    legacy_lists: bool,
) -> impl Iterator<Item = String> + '_ {
    query
        .exclude_terms
        .iter()
        .map(move |term| fts_term(term, legacy_lists))
        .chain(
            query
                .exclude_phrases
                .iter()
                .map(move |phrase| fts_phrase(phrase, legacy_lists)),
        )
        .filter(|expr| !expr.is_empty())
}

fn wrap_fts_group(expr: &str) -> String {
    if expr.contains(' ') {
        format!("({expr})")
    } else {
        expr.to_owned()
    }
}

/// FTS5 列过滤：`column : tok1 tok2`（AND）。
fn build_fts_column_match(column: &str, normalized: &str) -> String {
    let tokens: Vec<String> = normalized
        .split_whitespace()
        .filter(|token| !token.is_empty() && !token.eq_ignore_ascii_case("OR"))
        .map(expand_fts_token)
        .collect();
    if tokens.is_empty() {
        return String::new();
    }
    // 单列多 token：column : (t1 t2)
    format!("{column} : ({})", tokens.join(" "))
}

fn expand_fts_token(token: &str) -> String {
    let stem = token.strip_suffix('*').unwrap_or(token);
    if stem.chars().count() >= 2 && stem.chars().all(is_cjk_unified) {
        format!("{stem} OR {stem}*")
    } else {
        token.to_owned()
    }
}

pub(crate) fn push_scope_clauses(
    query: &AdvancedSearchQuery,
    clauses: &mut Vec<String>,
    params: &mut Vec<Value>,
) {
    if let Some(account_id) = query.account_id {
        clauses.push("messages.account_id = ?".to_owned());
        params.push(Value::Text(account_id.to_string()));
    }
    if let Some(folder_id) = query.folder_id {
        clauses.push("messages.folder_id = ?".to_owned());
        params.push(Value::Text(folder_id.to_string()));
    }
    for value in &query.account_names {
        clauses.push("messages.account_id IN (
            SELECT id FROM accounts WHERE email = ? COLLATE NOCASE OR display_name = ? COLLATE NOCASE
               OR substr(email, 1, instr(email, '@') - 1) = ? COLLATE NOCASE
        )".to_owned());
        params.extend([value, value, value].map(|value| Value::Text(value.clone())));
    }
    for ids in &query.folder_display_scopes {
        if ids.is_empty() {
            clauses.push("0".to_owned());
        } else {
            let placeholders = vec!["?"; ids.len()].join(", ");
            clauses.push(format!("messages.folder_id IN ({placeholders})"));
            params.extend(ids.iter().map(|id| Value::Text(id.to_string())));
        }
    }
    for value in &query.folder_names {
        clauses.push(
            "messages.folder_id IN (
            SELECT id FROM folders WHERE name = ? COLLATE NOCASE OR path = ? COLLATE NOCASE
        )"
            .to_owned(),
        );
        params.extend([value, value].map(|value| Value::Text(value.clone())));
    }
}

pub(crate) fn push_field_clauses(
    query: &AdvancedSearchQuery,
    clauses: &mut Vec<String>,
    params: &mut Vec<Value>,
) {
    if let Some(from) = non_empty(query.from.as_deref()) {
        clauses.push(
            "(messages.from_display_name LIKE ? ESCAPE '\\' OR messages.from_address LIKE ? ESCAPE '\\')"
                .to_owned(),
        );
        let pattern = contains_like_pattern(from);
        params.push(Value::Text(pattern.clone()));
        params.push(Value::Text(pattern));
    }
    if let Some(exclude_from) = non_empty(query.exclude_from.as_deref()) {
        clauses.push(
            "(IFNULL(messages.from_display_name, '') NOT LIKE ? ESCAPE '\\' AND messages.from_address NOT LIKE ? ESCAPE '\\')"
                .to_owned(),
        );
        let pattern = contains_like_pattern(exclude_from);
        params.push(Value::Text(pattern.clone()));
        params.push(Value::Text(pattern));
    }
    if let Some(subject) = non_empty(query.subject.as_deref()) {
        clauses.push("messages.subject LIKE ? ESCAPE '\\'".to_owned());
        params.push(Value::Text(contains_like_pattern(subject)));
    }
}

pub(crate) fn push_date_epoch_clauses(
    query: &AdvancedSearchQuery,
    clauses: &mut Vec<String>,
    params: &mut Vec<Value>,
) {
    for (bound, direction) in [
        (query.date_after_epoch, ">="),
        (query.date_before_epoch, "<="),
    ] {
        if let Some(value) = bound {
            // 独立的原生日期范围让 SQLite 可用已有 date_epoch 索引；旧信封继续回退入库时间。
            clauses.push(format!(
                "(messages.date_epoch {direction} ? OR
                  (messages.date_epoch IS NULL
                    AND CAST(strftime('%s', messages.created_at) AS INTEGER) {direction} ?))"
            ));
            params.extend([Value::Integer(value), Value::Integer(value)]);
        }
    }
}

pub(crate) fn push_state_clauses(
    query: &AdvancedSearchQuery,
    clauses: &mut Vec<String>,
    params: &mut Vec<Value>,
) {
    use crate::search_query::SearchQuickFilter;

    let quick = match query.quick {
        SearchQuickFilter::All => None,
        SearchQuickFilter::Unread => Some("messages.seen = 0"),
        SearchQuickFilter::Starred => Some("messages.flagged = 1"),
        SearchQuickFilter::Attachment => Some("messages.has_attachment = 1"),
    };
    clauses.extend(quick.map(str::to_owned));
    if let Some(category) = &query.category {
        clauses.push(
            "COALESCE(messages.category_override, messages.category_bucket, (
            SELECT summary.category_bucket FROM message_ai_summaries AS summary
            WHERE summary.message_id = messages.id
        )) = ?"
                .to_owned(),
        );
        params.push(Value::Text(category.clone()));
    }
    if let Some(epoch) = query.snoozed_after {
        clauses.push("messages.snoozed_until_epoch > ?".to_owned());
        params.push(Value::Integer(epoch));
    }
    if let Some(has_attachment) = query.has_attachment {
        clauses.push("messages.has_attachment = ?".to_owned());
        params.push(Value::Integer(sqlite_bool(has_attachment)));
    }
    if let Some(unread) = query.unread {
        clauses.push("messages.seen = ?".to_owned());
        params.push(Value::Integer(sqlite_bool(!unread)));
    }
    if let Some(flagged) = query.flagged {
        clauses.push("messages.flagged = ?".to_owned());
        params.push(Value::Integer(sqlite_bool(flagged)));
    }
}

pub(crate) fn push_created_range_clauses(
    query: &AdvancedSearchQuery,
    clauses: &mut Vec<String>,
    params: &mut Vec<Value>,
) {
    if let Some(created_after) = non_empty(query.created_after.as_deref()) {
        clauses.push("messages.created_at >= ?".to_owned());
        params.push(Value::Text(created_after.to_owned()));
    }
    if let Some(created_before) = non_empty(query.created_before.as_deref()) {
        clauses.push("messages.created_at <= ?".to_owned());
        params.push(Value::Text(created_before.to_owned()));
    }
}
