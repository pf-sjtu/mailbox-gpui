use super::{
    parse_relative_duration_secs, parse_search_date_boundary, search_tokens, unquote_search_value,
};

/// 文本框和高级面板共用的有序搜索语法树。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SearchAst {
    /// 按输入顺序排列的条件。
    pub tokens: Vec<SearchToken>,
}

/// 普通词和短语，也是 OR 组中的候选项。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SearchWord {
    /// 普通全文词。
    Term(String),
    /// 保留相邻关系的短语。
    Phrase(String),
}

/// 高级查询中的单个条件。值已解码，保留字面引号、反斜杠及空白。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SearchToken {
    /// 正向全文词或短语。
    Word(SearchWord),
    /// 排除全文词或短语。
    Exclude(SearchWord),
    /// 连续的 OR 候选项，至少两个。
    Or {
        /// 第一个候选项。
        left: SearchWord,
        /// 第二个候选项。
        right: SearchWord,
        /// 后续候选项。
        more: Vec<SearchWord>,
    },
    /// 原文中独立或跨越结构化条件的 OR。
    OrJoin,
    /// 按信封字段过滤。
    Field {
        /// 字段名。
        name: SearchField,
        /// 已解码的值。
        value: String,
        /// 是否排除该字段值。
        negated: bool,
    },
    /// 附件、已读或星标状态。
    Flag(SearchFlag, bool),
    /// 日期边界，保留绝对日期或相对时长。
    DateBound(SearchDate, String),
    /// 一个或多个文件夹名称或账户名称。
    Scope(SearchScope, Vec<String>),
    /// 无效或无法识别的输入。
    Unknown {
        /// 诊断所需的内容。
        raw: UnknownSearch,
    },
}

/// 需要保留的无法识别的查询内容。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UnknownSearch {
    /// 未闭合引号的诊断文本。
    UnclosedQuote(String),
    /// 未知运算符或不支持的状态值。
    Condition {
        /// 原运算符，保留大小写用于诊断。
        key: String,
        /// 已解码的条件值。
        value: String,
    },
}

macro_rules! operator_keys {
    ($name:ident { $($variant:ident => $key:literal),+ $(,)? }) => {
        #[doc = "高级搜索运算符。"]
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum $name {
            $(#[doc = concat!("`", $key, "`")] $variant),+
        }
        impl $name {
            pub(super) fn from_key(key: &str) -> Option<Self> {
                match key {
                    $($key => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub(super) fn key(self) -> &'static str {
                match self {
                    $(Self::$variant => $key),+
                }
            }
        }
    };
}

operator_keys!(SearchField {
    From => "from", To => "to", Subject => "subject", Filename => "filename",
});
operator_keys!(SearchDate {
    After => "after", Before => "before", NewerThan => "newer_than", OlderThan => "older_than",
});
operator_keys!(SearchScope { In => "in", Account => "account" });

/// 高级搜索状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchFlag {
    /// 有附件。
    Attachment,
    /// 未读。
    Unread,
    /// 星标。
    Starred,
}

impl SearchFlag {
    const SPELLINGS: [(Self, &str, &str, &str); 3] = [
        (Self::Attachment, "has", "attachment", "no-attachment"),
        (Self::Unread, "is", "unread", "read"),
        (Self::Starred, "is", "starred", "unstarred"),
    ];

    pub(super) fn from_condition(key: &str, value: &str) -> Option<(Self, bool)> {
        if key == "is" {
            match value.to_ascii_lowercase().as_str() {
                "flagged" => return Some((Self::Starred, true)),
                "unflagged" => return Some((Self::Starred, false)),
                _ => {}
            }
        }
        Self::SPELLINGS
            .iter()
            .find_map(|&(flag, operator, yes, no)| {
                (key == operator)
                    .then(|| {
                        if value.eq_ignore_ascii_case(yes) {
                            Some((flag, true))
                        } else if value.eq_ignore_ascii_case(no) {
                            Some((flag, false))
                        } else {
                            None
                        }
                    })
                    .flatten()
            })
    }

    fn condition(self, state: bool) -> (&'static str, &'static str) {
        let (_, key, yes, no) = Self::SPELLINGS[self as usize];
        (key, if state { yes } else { no })
    }
}

impl SearchDate {
    /// 从表单值选择绝对日期运算符或相对时间运算符。
    #[must_use]
    pub fn for_value(before: bool, value: &str) -> Self {
        match (before, parse_relative_duration_secs(value).is_some()) {
            (false, false) => Self::After,
            (true, false) => Self::Before,
            (false, true) => Self::NewerThan,
            (true, true) => Self::OlderThan,
        }
    }

    /// 该运算符表示上界。
    #[must_use]
    pub fn is_before(self) -> bool {
        matches!(self, Self::Before | Self::OlderThan)
    }

    pub(super) fn epoch(self, value: &str, now: i64) -> Option<i64> {
        match self {
            Self::After | Self::Before => parse_search_date_boundary(value, self.is_before()),
            Self::NewerThan | Self::OlderThan => {
                parse_relative_duration_secs(value).map(|seconds| now.saturating_sub(seconds))
            }
        }
    }
}

/// 按同一套规则编码字段值、全文项及诊断数据。
#[must_use]
pub fn quote_if_needed(value: &str, force: bool) -> String {
    if force || value.contains(['"', '\\']) || value.contains(char::is_whitespace) {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

/// 将完整的引号值列表解码。单项列表和多项列表采用同一规则。
#[must_use]
pub fn parse_quoted_search_values(input: &str) -> Option<Vec<String>> {
    search_tokens(input)
        .map(|(token, unclosed)| {
            (!unclosed && token.len() >= 2 && token.starts_with('"') && token.ends_with('"'))
                .then(|| unquote_search_value(token))
        })
        .collect()
}

impl SearchWord {
    /// 序列化面板里的词或短语，省略排除条件的前缀。
    #[must_use]
    pub fn serialize(&self) -> String {
        self.encode(false)
    }

    fn encode(&self, excluded: bool) -> String {
        let prefix = if excluded { "-" } else { "" };
        match self {
            Self::Phrase(value) => format!("{prefix}{}", quote_if_needed(value, true)),
            Self::Term(value) => {
                if value.is_empty()
                    || value.starts_with('-')
                    || value.eq_ignore_ascii_case("OR")
                    || super::parse::condition_parts(value).is_some()
                    || super::parse::encoded_parts(value).is_some()
                    || value.contains(['"', '\\'])
                    || value.contains(char::is_whitespace)
                {
                    let key = if excluded { "~exclude" } else { "~word" };
                    format!("{key}:{}", quote_if_needed(value, true))
                } else {
                    format!("{prefix}{}", quote_if_needed(value, false))
                }
            }
        }
    }
}

impl SearchAst {
    /// 逐节点生成规范查询文本。
    #[must_use]
    pub fn serialize(&self) -> String {
        self.tokens
            .iter()
            .map(SearchToken::serialize)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl SearchToken {
    /// 生成单个语法节点的规范文本。
    #[must_use]
    pub fn serialize(&self) -> String {
        let condition = |key, value| format!("{key}:{}", quote_if_needed(value, false));
        match self {
            Self::Word(word) => word.serialize(),
            Self::Exclude(word) => word.encode(true),
            Self::Or { left, right, more } => std::iter::once(left)
                .chain(std::iter::once(right))
                .chain(more)
                .map(SearchWord::serialize)
                .collect::<Vec<_>>()
                .join(" OR "),
            Self::OrJoin => format!("~or:{}", quote_if_needed("OR", true)),
            Self::Field {
                name,
                value,
                negated,
            } => {
                let prefix = if *negated { "-" } else { "" };
                format!("{prefix}{}", condition(name.key(), value))
            }
            Self::Flag(flag, state) => {
                let (key, value) = flag.condition(*state);
                condition(key, value)
            }
            Self::DateBound(date, value) => condition(date.key(), value),
            Self::Scope(scope, values) => match values.as_slice() {
                [value] => condition(scope.key(), value),
                values => {
                    let list = values
                        .iter()
                        .map(|value| quote_if_needed(value, true))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("~{}:{}", scope.key(), quote_if_needed(&list, true))
                }
            },
            Self::Unknown {
                raw: UnknownSearch::UnclosedQuote(raw),
            } => {
                format!("~unclosed:{}", quote_if_needed(raw, true))
            }
            Self::Unknown {
                raw: UnknownSearch::Condition { key, value },
            } => {
                if super::parse::is_condition_key(key)
                    && matches!(
                        super::parse::parse_condition(key, value.clone()),
                        Self::Unknown { .. }
                    )
                {
                    condition(key, value)
                } else {
                    let pair = format!(
                        "{} {}",
                        quote_if_needed(key, true),
                        quote_if_needed(value, true)
                    );
                    format!("~unknown:{}", quote_if_needed(&pair, true))
                }
            }
        }
    }
}
