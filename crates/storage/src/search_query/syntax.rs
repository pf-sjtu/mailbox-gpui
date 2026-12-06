use super::{
    AdvancedSearchQuery, SearchAst, SearchField, SearchFlag, SearchToken, SearchWord,
    UnknownSearch, current_unix_epoch_secs,
};

/// 解析、提示和输入补全共用的运算符定义。
pub struct SearchOperator {
    /// 运算符的查询键。
    pub key: &'static str,
    /// 帮助中的分组键。
    pub group: &'static str,
    /// 可以直接执行的示例。
    pub example: &'static str,
    /// 输入补全的可用值。
    pub values: &'static [&'static str],
}

macro_rules! operator {
    ($key:literal, $group:literal, $example:literal $(, $value:literal)*) => {
        SearchOperator { key: $key, group: $group, example: $example, values: &[$($value),*] }
    };
}

/// 解析、文案和补全使用的运算符。
pub const SEARCH_OPERATORS: &[SearchOperator] = &[
    operator!("word", "keyword", "alpha"),
    operator!("phrase", "keyword", "\"release notes\""),
    operator!("exclude", "keyword", "-draft"),
    operator!("OR", "keyword", "alpha OR beta"),
    operator!("from", "people", "from:wangdz"),
    operator!("-from", "people", "-from:newsletter"),
    operator!("to", "people", "to:team"),
    operator!("subject", "content", "subject:\"weekly report\""),
    operator!("filename", "content", "filename:notes.pdf"),
    operator!(
        "has",
        "status",
        "has:attachment",
        "attachment",
        "no-attachment"
    ),
    operator!(
        "is",
        "status",
        "is:unread newer_than:7d",
        "unread",
        "read",
        "starred",
        "unstarred"
    ),
    operator!("after", "time", "after:2024-01-01"),
    operator!("before", "time", "before:2024-06-30"),
    operator!("newer_than", "time", "newer_than:7d"),
    operator!("older_than", "time", "older_than:1m"),
    operator!("in", "scope", "in:\"Sent Items\""),
    operator!("account", "scope", "account:work"),
];

/// 被忽略的查询条件。
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum SearchDiagnostic {
    /// 未识别的运算符。
    UnknownOperator(String),
    /// 无法解析的日期或时间跨度。
    InvalidDate(String),
    /// 为空或不支持的值。
    InvalidValue(String),
    /// 只忽略未闭合引号所在的空白分隔片段。
    UnclosedQuote(String),
}

/// 已解码的正向 FTS 条件，OR 连接相邻的可搜索项。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SearchMatchTerm {
    /// 普通词或短语。
    Word(SearchWord),
    /// 与前项组成备选条件。
    Or,
}

/// 以当前时刻为基准解析高级查询。
#[must_use]
pub fn parse_advanced_search_syntax(input: &str) -> AdvancedSearchQuery {
    parse_advanced_search_at(input, current_unix_epoch_secs().unwrap_or(0))
}

/// 固定相对日期的参考时刻，使搜索续页保持同一时间范围。
#[must_use]
pub fn parse_advanced_search_at(input: &str, now: i64) -> AdvancedSearchQuery {
    SearchAst::parse(input).to_query(now)
}

impl SearchToken {
    /// 返回该节点自身的错误，供面板显示在其他条件中。
    #[must_use]
    pub fn diagnostic(&self) -> Option<SearchDiagnostic> {
        match self {
            Self::Unknown {
                raw: UnknownSearch::UnclosedQuote(raw),
            } => Some(SearchDiagnostic::UnclosedQuote(raw.clone())),
            Self::Unknown {
                raw: UnknownSearch::Condition { key, .. },
            } if key.eq_ignore_ascii_case("is") || key.eq_ignore_ascii_case("has") => {
                Some(SearchDiagnostic::InvalidValue(key.to_ascii_lowercase()))
            }
            Self::Unknown {
                raw: UnknownSearch::Condition { key, .. },
            } => Some(SearchDiagnostic::UnknownOperator(key.clone())),
            Self::Field {
                name,
                negated: true,
                ..
            } if *name != SearchField::From => Some(SearchDiagnostic::UnknownOperator(format!(
                "-{}",
                name.key()
            ))),
            Self::Field {
                name,
                value,
                negated,
            } if value.is_empty() => {
                let prefix = if *negated { "-" } else { "" };
                Some(SearchDiagnostic::InvalidValue(format!(
                    "{prefix}{}",
                    name.key()
                )))
            }
            Self::DateBound(date, value) if date.epoch(value, 0).is_none() => {
                Some(SearchDiagnostic::InvalidDate(date.key().into()))
            }
            Self::Scope(scope, values) if values.as_slice() == [""] => {
                Some(SearchDiagnostic::InvalidValue(scope.key().into()))
            }
            _ => None,
        }
    }
}

impl SearchAst {
    /// 将 AST 投影为现有 SQL 查询参数，日期跨度以调用方的参考时刻为准。
    #[must_use]
    pub fn to_query(&self, now: i64) -> AdvancedSearchQuery {
        let mut query = AdvancedSearchQuery::default();
        for token in &self.tokens {
            if let Some(diagnostic) = token.diagnostic() {
                query.diagnostics.push(diagnostic);
                continue;
            }
            match token {
                SearchToken::Word(word) => push_word(&mut query, word),
                SearchToken::Exclude(SearchWord::Term(term)) => {
                    query.exclude_terms.push(term.clone());
                }
                SearchToken::Exclude(SearchWord::Phrase(phrase)) if !phrase.is_empty() => {
                    query.exclude_phrases.push(phrase.clone());
                }
                SearchToken::Or { left, right, more } => {
                    push_word(&mut query, left);
                    for word in std::iter::once(right).chain(more) {
                        query.ordered_terms.push(SearchMatchTerm::Or);
                        push_word(&mut query, word);
                    }
                }
                SearchToken::OrJoin => query.ordered_terms.push(SearchMatchTerm::Or),
                SearchToken::Field {
                    name,
                    value,
                    negated,
                } => {
                    let field = match (name, negated) {
                        (SearchField::From, true) => &mut query.exclude_from,
                        (SearchField::From, false) => &mut query.from,
                        (SearchField::To, _) => &mut query.to,
                        (SearchField::Subject, _) => &mut query.subject,
                        (SearchField::Filename, _) => &mut query.filename,
                    };
                    *field = Some(value.clone());
                }
                SearchToken::Flag(flag, state) => {
                    let field = match flag {
                        SearchFlag::Attachment => &mut query.has_attachment,
                        SearchFlag::Unread => &mut query.unread,
                        SearchFlag::Starred => &mut query.flagged,
                    };
                    *field = Some(*state);
                }
                SearchToken::DateBound(date, value) => {
                    let field = if date.is_before() {
                        &mut query.date_before_epoch
                    } else {
                        &mut query.date_after_epoch
                    };
                    *field = date.epoch(value, now);
                }
                SearchToken::Scope(scope, values) => {
                    let names = match scope {
                        super::SearchScope::In => &mut query.folder_names,
                        super::SearchScope::Account => &mut query.account_names,
                    };
                    for value in values {
                        if value.is_empty() {
                            query
                                .diagnostics
                                .push(SearchDiagnostic::InvalidValue(scope.key().into()));
                        } else {
                            names.push(value.clone());
                        }
                    }
                }
                SearchToken::Exclude(_) | SearchToken::Unknown { .. } => {}
            }
        }

        let mut text_terms = Vec::new();
        for term in &query.ordered_terms {
            match term {
                SearchMatchTerm::Word(SearchWord::Term(word)) => text_terms.push(word.as_str()),
                SearchMatchTerm::Or if text_terms.last().is_some_and(|last| *last != "OR") => {
                    text_terms.push("OR");
                }
                _ => {}
            }
        }
        if text_terms.last() == Some(&"OR") {
            text_terms.pop();
        }
        query.text = text_terms.join(" ");
        query
    }
}

fn push_word(query: &mut AdvancedSearchQuery, word: &SearchWord) {
    if let SearchWord::Phrase(phrase) = word {
        if phrase.is_empty() {
            return;
        }
        query.phrases.push(phrase.clone());
    }
    query
        .ordered_terms
        .push(SearchMatchTerm::Word(word.clone()));
}
