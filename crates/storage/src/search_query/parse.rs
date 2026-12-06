use super::{
    SearchAst, SearchDate, SearchField, SearchFlag, SearchScope, SearchToken, SearchWord,
    UnknownSearch, parse_quoted_search_values, search_tokens, unquote_search_value,
};

impl SearchAst {
    /// 将查询文本解析成有序条件，保留诊断和重复项。
    #[must_use]
    pub fn parse(input: &str) -> Self {
        Self::from_lexemes(&search_tokens(input).collect::<Vec<_>>())
    }

    /// 替换补全正在编辑的最后一个词，其他条件仍由同一个解析器读入。
    #[must_use]
    pub fn complete(input: &str, completion: &str) -> Self {
        let mut lexemes = search_tokens(input).collect::<Vec<_>>();
        lexemes.pop();
        let mut ast = Self::from_lexemes(&lexemes);
        ast.tokens.extend(Self::parse(completion).tokens);
        ast
    }

    fn from_lexemes(lexemes: &[(&str, bool)]) -> Self {
        let mut tokens = Vec::new();
        let mut rest = lexemes;
        while let Some((&(raw, unclosed), tail)) = rest.split_first() {
            rest = tail;
            if raw.eq_ignore_ascii_case("OR")
                && let Some(&(right, false)) = rest.first()
                && let SearchToken::Word(word) = parse_token(right, false)
            {
                match tokens.last_mut() {
                    Some(SearchToken::Or { more, .. }) => {
                        more.push(word);
                        rest = &rest[1..];
                        continue;
                    }
                    Some(last @ SearchToken::Word(_)) => {
                        let SearchToken::Word(left) = std::mem::replace(last, SearchToken::OrJoin)
                        else {
                            unreachable!()
                        };
                        *last = SearchToken::Or {
                            left,
                            right: word,
                            more: Vec::new(),
                        };
                        rest = &rest[1..];
                        continue;
                    }
                    _ => {}
                }
            }
            tokens.push(parse_token(raw, unclosed));
        }
        Self { tokens }
    }
}

impl SearchWord {
    /// 表单的全文字段只接受字面词和引号短语。
    #[must_use]
    pub fn parse_list(input: &str) -> Vec<Self> {
        search_tokens(input)
            .map(|(raw, unclosed)| {
                if unclosed {
                    Self::Term(raw.to_owned())
                } else if super::ascii_prefix_term(raw).is_some() {
                    // 搜索栏允许前缀运算符，表单只接收字面输入。
                    Self::Phrase(raw.to_owned())
                } else {
                    word(raw)
                }
            })
            .collect()
    }
}

fn parse_token(raw: &str, unclosed: bool) -> SearchToken {
    if unclosed {
        return SearchToken::Unknown {
            raw: UnknownSearch::UnclosedQuote(raw.to_owned()),
        };
    }
    if let Some((key, value)) = encoded_parts(raw) {
        let value = unquote_search_value(value);
        match key {
            "~word" => return SearchToken::Word(SearchWord::Term(value)),
            "~exclude" => return SearchToken::Exclude(SearchWord::Term(value)),
            "~unclosed" => {
                return SearchToken::Unknown {
                    raw: UnknownSearch::UnclosedQuote(value),
                };
            }
            "~or" if value == "OR" => return SearchToken::OrJoin,
            "~unknown" => {
                if let Some(values) = parse_quoted_search_values(&value)
                    && let Ok([key, value]) = <[_; 2]>::try_from(values)
                {
                    return SearchToken::Unknown {
                        raw: UnknownSearch::Condition { key, value },
                    };
                }
            }
            "~in" | "~account" => {
                if let Some(values) = parse_quoted_search_values(&value) {
                    let scope = if key == "~in" {
                        SearchScope::In
                    } else {
                        SearchScope::Account
                    };
                    return SearchToken::Scope(scope, values);
                }
            }
            _ => {}
        }
    }
    let excluded = raw.strip_prefix('-').filter(|rest| !rest.is_empty());
    let bare = excluded.unwrap_or(raw);
    if is_quoted(bare) {
        return if excluded.is_some() {
            SearchToken::Exclude(word(bare))
        } else {
            SearchToken::Word(word(bare))
        };
    }
    if let Some((key, value)) = condition_parts(raw) {
        return parse_condition(key, unquote_search_value(value));
    }
    if excluded.is_some() {
        SearchToken::Exclude(word(bare))
    } else if bare.eq_ignore_ascii_case("OR") {
        SearchToken::OrJoin
    } else {
        SearchToken::Word(word(bare))
    }
}

fn is_quoted(raw: &str) -> bool {
    raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"')
}

fn word(raw: &str) -> SearchWord {
    if is_quoted(raw) {
        SearchWord::Phrase(unquote_search_value(raw))
    } else {
        SearchWord::Term(raw.to_owned())
    }
}

pub(super) fn encoded_parts(raw: &str) -> Option<(&str, &str)> {
    let (key, value) = raw.split_once(':')?;
    (matches!(
        key,
        "~word" | "~exclude" | "~unclosed" | "~or" | "~in" | "~account" | "~unknown"
    ) && is_quoted(value))
    .then_some((key, value))
}

pub(super) fn condition_parts(raw: &str) -> Option<(&str, &str)> {
    let (key, value) = raw.split_once(':')?;
    is_condition_key(key).then_some((key, value))
}

pub(super) fn is_condition_key(key: &str) -> bool {
    let letters = key.trim_start_matches('-');
    !letters.is_empty()
        && letters
            .chars()
            .all(|ch| ch.is_ascii_alphabetic() || ch == '_')
}

pub(super) fn parse_condition(key: &str, value: String) -> SearchToken {
    let lower = key.to_ascii_lowercase();
    let negated = lower.starts_with('-');
    if let Some(name) = SearchField::from_key(lower.strip_prefix('-').unwrap_or(&lower)) {
        SearchToken::Field {
            name,
            value,
            negated,
        }
    } else if let Some(name) = SearchDate::from_key(&lower) {
        SearchToken::DateBound(name, value)
    } else if let Some(name) = SearchScope::from_key(&lower) {
        SearchToken::Scope(name, vec![value])
    } else if let Some((flag, state)) = SearchFlag::from_condition(&lower, &value) {
        SearchToken::Flag(flag, state)
    } else {
        SearchToken::Unknown {
            raw: UnknownSearch::Condition {
                key: key.to_owned(),
                value,
            },
        }
    }
}
