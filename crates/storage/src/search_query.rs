use crate::*;

/// 搜索文本之外的界面快筛，与搜索文本内的条件取交集。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchQuickFilter {
    /// 所有。
    #[default]
    All,
    /// 未读。
    Unread,
    /// 星标。
    Starred,
    /// 有附件。
    Attachment,
}

/// 高级搜索查询。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvancedSearchQuery {
    /// 普通全文关键词（空格 AND；字面量 `OR` 连接相邻词）。
    pub text: String,
    /// 引号短语（额外 AND 约束，参与高亮）。
    pub phrases: Vec<String>,
    /// 解析器保留的正向条件顺序，含引号短语及 OR。
    pub ordered_terms: Vec<SearchMatchTerm>,
    /// 排除的全文词（FTS `NOT` / 兜底过滤）。
    pub exclude_terms: Vec<String>,
    /// 必须相邻的排除短语。
    pub exclude_phrases: Vec<String>,
    /// 限定账户。
    pub account_id: Option<mailbox_core::AccountId>,
    /// 限定文件夹。
    pub folder_id: Option<mailbox_core::FolderId>,
    /// 账户名称范围。
    pub account_names: Vec<String>,
    /// 文件夹名称范围。
    pub folder_names: Vec<String>,
    /// 各个可见文件夹范围解析出的稳定文件夹 ID 集合。
    pub folder_display_scopes: Vec<Vec<mailbox_core::FolderId>>,
    /// 查询中被忽略的条件。
    pub diagnostics: Vec<SearchDiagnostic>,
    /// 发件人显示名或地址包含。
    pub from: Option<String>,
    /// 排除发件人（`-from:`）。
    pub exclude_from: Option<String>,
    /// 主题包含。
    pub subject: Option<String>,
    /// 收件人（依赖 FTS `recipients` 索引，历史可能不全）。
    pub to: Option<String>,
    /// 附件名包含（`filename:`）。
    pub filename: Option<String>,
    /// 是否含附件。
    pub has_attachment: Option<bool>,
    /// 是否未读。
    pub unread: Option<bool>,
    /// 是否星标。
    pub flagged: Option<bool>,
    /// 界面快筛。
    pub quick: SearchQuickFilter,
    /// 生效的邮件分类。
    pub category: Option<String>,
    /// 尚未到期的稍后提醒，使用首页查询时刻。
    pub snoozed_after: Option<i64>,
    /// 本地入库时间下界，ISO-8601 字符串。
    pub created_after: Option<String>,
    /// 本地入库时间上界，ISO-8601 字符串。
    pub created_before: Option<String>,
    /// 邮件时间下界（`date_epoch`，来自 `after:` / `newer_than:`）。
    pub date_after_epoch: Option<i64>,
    /// 邮件时间上界（`date_epoch`，来自 `before:` / `older_than:`）。
    pub date_before_epoch: Option<i64>,
    /// 排序方式。
    pub sort: SearchSort,
}

impl Default for AdvancedSearchQuery {
    fn default() -> Self {
        Self {
            text: String::new(),
            phrases: Vec::new(),
            ordered_terms: Vec::new(),
            exclude_terms: Vec::new(),
            exclude_phrases: Vec::new(),
            account_id: None,
            folder_id: None,
            account_names: Vec::new(),
            folder_names: Vec::new(),
            folder_display_scopes: Vec::new(),
            diagnostics: Vec::new(),
            from: None,
            exclude_from: None,
            subject: None,
            to: None,
            filename: None,
            has_attachment: None,
            unread: None,
            flagged: None,
            quick: SearchQuickFilter::All,
            category: None,
            snoozed_after: None,
            created_after: None,
            created_before: None,
            date_after_epoch: None,
            date_before_epoch: None,
            sort: SearchSort::CreatedDesc,
        }
    }
}

impl AdvancedSearchQuery {
    /// 是否依赖保留词项位置的索引。
    #[must_use]
    pub fn uses_search_positions(&self) -> bool {
        !self.phrases.is_empty()
            || !self.exclude_phrases.is_empty()
            || self
                .exclude_terms
                .iter()
                .any(|term| is_literal_search_term(term))
            || self.ordered_terms.iter().any(|term| match term {
                SearchMatchTerm::Word(SearchWord::Term(term)) => is_literal_search_term(term),
                SearchMatchTerm::Word(SearchWord::Phrase(_)) => true,
                SearchMatchTerm::Or => false,
            })
    }

    /// 相关度排序依赖整个 FTS 数据快照，时间排序可跨新增提交按游标续读。
    #[must_use]
    pub fn ranked_by_relevance(&self) -> bool {
        self.sort == SearchSort::Relevance && !build_advanced_fts_match_query(self).is_empty()
    }

    pub(crate) fn has_structured_filters(&self) -> bool {
        self.account_id.is_some()
            || self.folder_id.is_some()
            || !self.account_names.is_empty()
            || !self.folder_names.is_empty()
            || !self.folder_display_scopes.is_empty()
            || self
                .from
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            || self
                .exclude_from
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            || self
                .subject
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            || self
                .to
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            || self
                .filename
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            || self.has_attachment.is_some()
            || self.unread.is_some()
            || self.flagged.is_some()
            || self.quick != SearchQuickFilter::All
            || self.category.is_some()
            || self.snoozed_after.is_some()
            || self
                .created_after
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            || self
                .created_before
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            || self.date_after_epoch.is_some()
            || self.date_before_epoch.is_some()
            || !self.phrases.is_empty()
            || !self.exclude_terms.is_empty()
            || !self.exclude_phrases.is_empty()
    }

    /// 用于全文 MATCH / 高亮的全部正向关键词（含短语）。
    #[must_use]
    pub fn positive_text_blob(&self) -> String {
        let mut parts = Vec::new();
        if !self.text.trim().is_empty() {
            parts.push(self.text.trim().to_owned());
        }
        for phrase in &self.phrases {
            if !phrase.trim().is_empty() {
                parts.push(phrase.trim().to_owned());
            }
        }
        parts.join(" ")
    }
}

/// 去掉字段值两侧的引号（支持 `subject:"月度 报销"`）。
#[must_use]
pub fn unquote_search_value(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let mut characters = trimmed[1..trimmed.len() - 1].chars().peekable();
        let mut value = String::new();
        while let Some(character) = characters.next() {
            if matches!(character, '"' | '\\') && characters.peek() == Some(&character) {
                characters.next();
            }
            value.push(character);
        }
        value
    } else {
        trimmed.to_owned()
    }
}

/// 编码独立条件值，在引号内双写字面引号及反斜杠。
#[must_use]
pub fn quote_search_value(value: &str) -> String {
    quote_if_needed(value, false)
}

mod ast;
mod parse;
mod syntax;
pub use ast::*;
pub use syntax::*;

#[cfg(test)]
mod ast_tests;

/// 按空白拆分，保留 `"..."` 短语为一个 token。
#[must_use]
pub fn split_search_tokens(input: &str) -> Vec<String> {
    search_tokens(input)
        .map(|(token, _)| token.to_owned())
        .collect()
}

fn search_tokens(mut input: &str) -> impl Iterator<Item = (&str, bool)> {
    let mut tokens = Vec::new();
    // 优先认出靠右的闭合引号，避免前面的残缺片段借用下一个条件的开始引号。
    loop {
        input = input.trim_end();
        if input.is_empty() {
            break;
        }
        if let Some(before_close) = input.strip_suffix('"')
            && let Some(start) = quoted_value_start(before_close)
        {
            tokens.push((&input[start..], false));
            input = &input[..start];
            continue;
        }
        let word = last_search_word(input);
        let unclosed = word
            .split_once('"')
            .is_some_and(|(prefix, _)| quote_prefix(prefix));
        tokens.push((word, unclosed));
        input = &input[..input.len() - word.len()];
    }
    tokens.into_iter().rev()
}

fn last_search_word(input: &str) -> &str {
    input
        .rsplit_once(char::is_whitespace)
        .map_or(input, |(_, word)| word)
}

fn quote_prefix(prefix: &str) -> bool {
    matches!(prefix, "" | "-") || prefix.ends_with(':')
}

fn quoted_value_start(input: &str) -> Option<usize> {
    let mut quotes = input.rmatch_indices('"').peekable();
    while let Some((index, _)) = quotes.next() {
        if quotes
            .peek()
            .is_some_and(|&(previous, _)| previous + 1 == index)
        {
            quotes.next();
        } else {
            let prefix = last_search_word(&input[..index]);
            return quote_prefix(prefix).then_some(index - prefix.len());
        }
    }
    None
}

/// 解析 `7d` / `2w` / `3m` / `1y` 为秒数。
#[must_use]
pub fn parse_relative_duration_secs(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.len() < 2 {
        return None;
    }
    let (unit_index, unit) = value.char_indices().next_back()?;
    let num_part = &value[..unit_index];
    let amount: i64 = num_part.parse().ok()?;
    if amount <= 0 {
        return None;
    }
    let multiplier = match unit {
        'd' | 'D' => 86_400,
        'w' | 'W' => 86_400 * 7,
        'm' | 'M' => 86_400 * 30,
        'y' | 'Y' => 86_400 * 365,
        _ => return None,
    };
    amount.checked_mul(multiplier)
}

/// 解析 `YYYY-MM-DD` 为 UTC 日界 epoch。`end_of_day` 为 true 时取当天 23:59:59。
#[must_use]
pub fn parse_search_date_boundary(value: &str, end_of_day: bool) -> Option<i64> {
    let value = value.trim();
    if value.len() != 10
        || value.as_bytes().get(4) != Some(&b'-')
        || value.as_bytes().get(7) != Some(&b'-')
    {
        return None;
    }
    let mut parts = value.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => return None,
    };
    if parts.next().is_some() || year < 1 || !(1..=days_in_month).contains(&day) {
        return None;
    }
    let day_start = days_from_civil(year, month, day)? * 86_400;
    Some(if end_of_day {
        day_start + 86_400 - 1
    } else {
        day_start
    })
}

/// Howard Hinnant civil-from-days 逆运算：公历日 → 相对 Unix epoch 的天数。
fn days_from_civil(year: i32, month: u32, day: u32) -> Option<i64> {
    if day == 0 || day > 31 || month == 0 || month > 12 {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = u32::try_from(y - era * 400).ok()?;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(i64::from(era) * 146_097 + i64::from(doe) - 719_468)
}
