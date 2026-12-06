use super::{CHOICES, FIELDS, OTHER};
use mailbox_service::{
    SearchAst, SearchDate, SearchField, SearchFlag, SearchScope, SearchToken, SearchWord,
    parse_quoted_search_values, quote_if_needed,
};

const STATUS: usize = FIELDS.len();
const CONTROL_COUNT: usize = STATUS + CHOICES.len();

#[derive(Default)]
pub(super) struct Parts {
    pub(super) fields: [String; FIELDS.len()],
    pub(super) statuses: [usize; CHOICES.len()],
    source: SearchAst,
    initial_fields: [String; FIELDS.len()],
    initial_statuses: [usize; CHOICES.len()],
}

impl Parts {
    pub(super) fn from_query(query: &str) -> Self {
        let source = SearchAst::parse(query);
        let has_split_or = source.tokens.contains(&SearchToken::OrJoin);
        let mut parts = Self::default();
        let mut displayed = [const { Vec::new() }; FIELDS.len()];
        let mut scopes = [Vec::new(), Vec::new()];
        for token in &source.tokens {
            let index = owner(token, has_split_or);
            match (index, token) {
                (OTHER, _) => displayed[OTHER].push(token.serialize()),
                (3, SearchToken::Word(word)) | (4, SearchToken::Exclude(word)) => {
                    displayed[index].push(match word {
                        SearchWord::Term(value) => value.clone(),
                        SearchWord::Phrase(value) => quote_if_needed(value, true),
                    });
                }
                (8 | 9, SearchToken::Scope(_, values)) => {
                    scopes[index - 8].extend(values.iter().cloned());
                }
                (_, SearchToken::Field { value, .. } | SearchToken::DateBound(_, value)) => {
                    parts.fields[index].clone_from(value);
                }
                (_, SearchToken::Flag(_, enabled)) => {
                    parts.statuses[index - STATUS] = if *enabled { 1 } else { 2 };
                }
                _ => {}
            }
        }
        for index in [3, 4, OTHER] {
            parts.fields[index] = displayed[index].join(" ");
        }
        for (index, values) in scopes.into_iter().enumerate() {
            parts.fields[index + 8] = match values.as_slice() {
                [value]
                    if !value.trim().is_empty() && parse_quoted_search_values(value).is_none() =>
                {
                    value.clone()
                }
                _ => values
                    .iter()
                    .map(|value| quote_if_needed(value, true))
                    .collect::<Vec<_>>()
                    .join(" "),
            };
        }
        parts.initial_fields.clone_from(&parts.fields);
        parts.initial_statuses = parts.statuses;
        parts.source = source;
        parts
    }

    pub(super) fn query(&self) -> String {
        self.ast().serialize()
    }

    fn ast(&self) -> SearchAst {
        let mut edits: [Option<Vec<SearchToken>>; CONTROL_COUNT] = std::array::from_fn(|index| {
            if index < STATUS {
                let value = &self.fields[index];
                (value != &self.initial_fields[index]).then(|| field_tokens(index, value))
            } else {
                let index = index - STATUS;
                let choice = self.statuses[index];
                (choice != self.initial_statuses[index]).then(|| status_tokens(index, choice))
            }
        });
        let has_split_or = self.source.tokens.contains(&SearchToken::OrJoin);
        let mut tokens = Vec::new();
        for token in &self.source.tokens {
            if let Some(replacements) = &mut edits[owner(token, has_split_or)] {
                tokens.append(replacements);
            } else {
                tokens.push(token.clone());
            }
        }
        // 新条件无原位置时，采用面板规范示例的字段、状态、日期与范围顺序。
        for index in [
            0,
            1,
            2,
            3,
            4,
            5,
            STATUS,
            STATUS + 1,
            STATUS + 2,
            6,
            7,
            8,
            9,
            OTHER,
        ] {
            if let Some(replacements) = edits[index].take() {
                tokens.extend(replacements);
            }
        }
        SearchAst { tokens }
    }
}

fn owner(token: &SearchToken, has_split_or: bool) -> usize {
    if token.diagnostic().is_some() {
        return OTHER;
    }
    match token {
        SearchToken::Word(_) if !has_split_or => 3,
        SearchToken::Exclude(_) => 4,
        SearchToken::Field {
            name,
            negated: false,
            ..
        } => match name {
            SearchField::From => 0,
            SearchField::To => 1,
            SearchField::Subject => 2,
            SearchField::Filename => 5,
        },
        SearchToken::DateBound(date, _) => 6 + usize::from(date.is_before()),
        SearchToken::Scope(scope, _) => 8 + usize::from(*scope == SearchScope::In),
        SearchToken::Flag(flag, _) => STATUS + flag_index(*flag),
        _ => OTHER,
    }
}

fn field_tokens(index: usize, value: &str) -> Vec<SearchToken> {
    if value.is_empty() {
        return Vec::new();
    }
    let field = |name| SearchToken::Field {
        name,
        value: value.to_owned(),
        negated: false,
    };
    match index {
        0 => vec![field(SearchField::From)],
        1 => vec![field(SearchField::To)],
        2 => vec![field(SearchField::Subject)],
        3 => SearchWord::parse_list(value)
            .into_iter()
            .map(SearchToken::Word)
            .collect(),
        4 => SearchWord::parse_list(value)
            .into_iter()
            .map(SearchToken::Exclude)
            .collect(),
        5 => vec![field(SearchField::Filename)],
        6 | 7 => vec![SearchToken::DateBound(
            SearchDate::for_value(index == 7, value),
            value.to_owned(),
        )],
        8 | 9 => {
            let scope = if index == 8 {
                SearchScope::Account
            } else {
                SearchScope::In
            };
            let values =
                parse_quoted_search_values(value).unwrap_or_else(|| vec![value.to_owned()]);
            values
                .into_iter()
                .map(|value| SearchToken::Scope(scope, vec![value]))
                .collect()
        }
        OTHER => SearchAst::parse(value).tokens,
        _ => unreachable!("表单字段下标超出范围"),
    }
}

const FLAGS: [SearchFlag; 3] = [
    SearchFlag::Attachment,
    SearchFlag::Unread,
    SearchFlag::Starred,
];

fn flag_index(flag: SearchFlag) -> usize {
    match flag {
        SearchFlag::Attachment => 0,
        SearchFlag::Unread => 1,
        SearchFlag::Starred => 2,
    }
}

fn status_tokens(index: usize, choice: usize) -> Vec<SearchToken> {
    if choice == 0 {
        Vec::new()
    } else {
        vec![SearchToken::Flag(FLAGS[index], choice == 1)]
    }
}

#[cfg(test)]
mod properties;
#[cfg(test)]
mod tests;
